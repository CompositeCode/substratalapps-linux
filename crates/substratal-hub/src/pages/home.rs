//! APP-01 Home — My Apps: every app the person can see, joined with their
//! resolved access, as tile grids (`GtkFlowBox` of `.card`s in an
//! `AdwClamp`). Active tiles launch (APP-03); others open App info (APP-02).

use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use serde_json::Value;
use substratal_core::access;
use substratal_core::models::Plan;
use substratal_core::screens::Screen;

use super::live_table::error_line;
use crate::shell::Shell;
use crate::{runtime, widgets};

pub fn page(shell: &Rc<Shell>, screen: &'static Screen) -> gtk::Widget {
    if shell.ctx.is_preview() {
        return super::scaffold_page(shell, screen);
    }
    let column = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(18)
        .margin_top(18)
        .margin_bottom(24)
        .margin_start(16)
        .margin_end(16)
        .build();

    if let Some(me) = shell.ctx.me.borrow().as_ref()
        && !me.email_verified
    {
        let banner = adw::Banner::builder()
            .title("Verify your email to keep your account secure.")
            .revealed(true)
            .build();
        column.append(&banner);
    }

    let search = gtk::SearchEntry::builder()
        .placeholder_text("Search your apps")
        .build();
    column.append(&search);
    let status = gtk::Label::builder().label("Loading…").xalign(0.0).build();
    status.add_css_class("dim-label");
    column.append(&status);
    let sections = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(24)
        .build();
    column.append(&sections);

    let api = shell.ctx.api.clone();
    let plan = shell
        .ctx
        .me
        .borrow()
        .as_ref()
        .map(|m| m.plan)
        .unwrap_or(Plan::Free);
    let s = shell.clone();
    runtime::spawn(
        async move {
            let inactive = [("include_inactive".to_string(), "true".to_string())];
            let (apps, ents) = tokio::join!(
                api.list_page("applications", &[], None, 100),
                api.list_page("users/me/entitlements", &inactive, None, 100),
            );
            Ok::<_, substratal_core::Error>((apps?.data, ents?.data))
        },
        move |r| match r {
            Ok((apps, ents)) => {
                status.set_visible(false);
                render(&s, &sections, &search, apps, ents, plan);
            }
            Err(e) => status.set_label(&error_line(&e)),
        },
    );

    let clamp = adw::Clamp::builder()
        .maximum_size(1100)
        .child(&column)
        .build();
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&clamp)
        .build()
        .upcast()
}

struct Tile {
    id: String,
    name: String,
    description: String,
    status: &'static str,
    helper: &'static str,
}

fn render(
    shell: &Rc<Shell>,
    sections: &gtk::Box,
    search: &gtk::SearchEntry,
    apps: Vec<Value>,
    ents: Vec<Value>,
    plan: Plan,
) {
    let now = substratal_core::time::now();
    let mut by_app: HashMap<&str, Vec<&Value>> = HashMap::new();
    for e in &ents {
        if let Some(a) = e.get("application_id").and_then(Value::as_str) {
            by_app.entry(a).or_default().push(e);
        }
    }
    let (mut yours, mut standard, mut available) = (Vec::new(), Vec::new(), Vec::new());
    let mut past = 0;
    for app in &apps {
        let s = |k: &str| app.get(k).and_then(Value::as_str).unwrap_or_default();
        if s("visibility") == "internal" {
            continue; // e.g. app_hub itself
        }
        let paths = by_app.get(s("id")).cloned().unwrap_or_default();
        let status = access::resolve(&paths, &now);
        let tile = Tile {
            id: s("id").into(),
            name: s("name").into(),
            description: s("description").into(),
            status,
            helper: access::active_source(&paths)
                .map(access::source_label)
                .unwrap_or_default(),
        };
        match status {
            "revoked" | "expired" => past += 1,
            "none" if s("access_tier") == "standard" && plan == Plan::Free => standard.push(tile),
            "none" => available.push(tile),
            _ => yours.push(tile),
        }
    }
    yours.sort_by_key(|t| t.name.to_lowercase());

    let mut grids = Vec::new();
    for (title, tiles) in [
        ("Your apps", yours),
        ("Included with Standard", standard),
        ("Available", available),
    ] {
        if tiles.is_empty() {
            continue;
        }
        let heading = gtk::Label::builder().label(title).xalign(0.0).build();
        heading.add_css_class("heading");
        sections.append(&heading);
        let flow = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .max_children_per_line(4)
            .min_children_per_line(1)
            .column_spacing(12)
            .row_spacing(12)
            .homogeneous(true)
            .build();
        for t in tiles {
            flow.append(&tile(shell, t));
        }
        sections.append(&flow);
        grids.push(flow);
    }
    if past > 0 {
        let row = adw::ActionRow::builder()
            .title("Past apps")
            .subtitle(format!("{past} you no longer have"))
            .activatable(true)
            .action_name("win.navigate")
            .action_target(&"/apps/past".to_variant())
            .build();
        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .build();
        list.add_css_class("boxed-list");
        list.append(&row);
        sections.append(&list);
    }
    if grids.is_empty() && past == 0 {
        sections.append(&widgets::status_page(
            "view-app-grid-symbolic",
            "No apps yet",
            "Apps you can use will appear here.",
        ));
    }

    // Client-side search on name and description.
    search.connect_search_changed(move |e| {
        let q = e.text().to_lowercase();
        for flow in &grids {
            let q = q.clone();
            flow.set_filter_func(move |child| {
                q.is_empty() || child.widget_name().to_lowercase().contains(&q)
            });
        }
    });
}

fn tile(shell: &Rc<Shell>, t: Tile) -> gtk::Widget {
    let b = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(8)
        .build();
    b.add_css_class("app-tile");
    let top = gtk::Box::builder().spacing(10).build();
    top.append(
        &gtk::Image::builder()
            .icon_name("application-x-executable-symbolic")
            .pixel_size(32)
            .build(),
    );
    let name = gtk::Label::builder()
        .label(&t.name)
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    name.add_css_class("heading");
    top.append(&name);
    b.append(&top);
    if t.status != "none" {
        b.append(&widgets::status_badge(t.status));
    }
    let helper = if t.helper.is_empty() {
        t.description.as_str()
    } else {
        t.helper
    };
    let sub = gtk::Label::builder()
        .label(helper)
        .xalign(0.0)
        .wrap(true)
        .lines(2)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    sub.add_css_class("dim-label");
    b.append(&sub);

    let button = gtk::Button::builder().child(&b).build();
    button.add_css_class("card");
    button.set_widget_name(&format!("{} {}", t.name, t.description));
    let s = shell.clone();
    let (id, active) = (t.id.clone(), t.status == "active");
    button.connect_clicked(move |btn| {
        if !active {
            s.navigate(&format!("/apps/{id}"));
            return;
        }
        // APP-03: mint a 5-minute app token and hand it to the app.
        btn.set_sensitive(false);
        let api = s.ctx.api.clone();
        let (s2, btn2, id2) = (s.clone(), btn.clone(), id.clone());
        runtime::spawn(async move { api.launch_url(&id2).await }, move |r| {
            btn2.set_sensitive(true);
            match r {
                Ok(url) => s2.open_uri(&url),
                Err(e) => s2.toast(&error_line(&e)),
            }
        });
    });
    button.upcast()
}
