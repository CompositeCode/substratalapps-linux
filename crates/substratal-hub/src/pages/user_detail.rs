//! USR-03 User — Overview, with its tabs: USR-04 Sessions, ROL-04 Roles,
//! ACX-01 Access and NTF-05 Notifications & devices. Each tab's route opens
//! this screen with that tab selected.

use std::rc::Rc;

use adw::prelude::*;
use substratal_core::models::User;
use substratal_core::screens::{self, Screen};

use super::live_table::{Kind, TableSpec, col, error_line, page, wide};
use crate::shell::Shell;
use crate::{runtime, widgets};

/// The tabs in order: (screen id, label).
const TABS: [(&str, &str); 5] = [
    ("USR-03", "Overview"),
    ("USR-04", "Sessions"),
    ("ROL-04", "Roles"),
    ("ACX-01", "Access"),
    ("NTF-05", "Notifications"),
];

pub fn page_for(shell: &Rc<Shell>, screen: &'static Screen, user_id: &str) -> gtk::Widget {
    if shell.ctx.is_preview() {
        return super::scaffold_page(shell, screen);
    }
    let column = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(18)
        .margin_top(18)
        .margin_bottom(18)
        .margin_start(16)
        .margin_end(16)
        .build();

    let header = adw::PreferencesGroup::new();
    let summary = adw::ActionRow::builder()
        .title("Loading…")
        .subtitle(user_id)
        .build();
    header.add(&summary);
    column.append(&header);

    let stack = gtk::Stack::builder()
        .transition_type(gtk::StackTransitionType::Crossfade)
        .vexpand(true)
        .build();
    let facts = adw::PreferencesGroup::new();
    stack.add_titled(&facts, Some("USR-03"), "Overview");
    for (id, label) in TABS.iter().skip(1) {
        stack.add_titled(&tab(shell, id, user_id), Some(id), label);
    }
    stack.set_visible_child_name(&screen.id);
    column.append(
        &gtk::StackSwitcher::builder()
            .stack(&stack)
            .halign(gtk::Align::Center)
            .build(),
    );
    column.append(&stack);

    let api = shell.ctx.api.clone();
    let id = user_id.to_string();
    runtime::spawn(async move { api.user(&id).await }, move |r| match r {
        Ok(resp) => fill(&summary, &facts, &resp.data),
        Err(e) => {
            summary.set_title("Couldn't load this user");
            summary.set_subtitle(&gtk::glib::markup_escape_text(&error_line(&e)));
        }
    });
    column.upcast()
}

fn fill(summary: &adw::ActionRow, facts: &adw::PreferencesGroup, u: &User) {
    summary.set_title(&gtk::glib::markup_escape_text(&u.email));
    summary.set_subtitle(&u.id);
    summary.add_suffix(&widgets::status_badge(u.status.key()));
    let yes_no = |b: bool| if b { "Yes" } else { "No" };
    let rows: [(&str, String); 6] = [
        ("Email verified", yes_no(u.email_verified).into()),
        ("Two-factor", yes_no(u.mfa_enabled).into()),
        ("Plan", format!("{:?}", u.plan)),
        ("Test mode", yes_no(u.test_mode).into()),
        (
            "Last sign-in",
            u.last_login_at.clone().unwrap_or_else(|| "Never".into()),
        ),
        ("Created", u.created_at.clone().unwrap_or_default()),
    ];
    for (title, value) in rows {
        let row = adw::ActionRow::builder().title(title).build();
        row.add_suffix(&gtk::Label::new(Some(&value)));
        facts.add(&row);
    }
    if u.mfa_enrollment_required {
        facts.add(
            &adw::ActionRow::builder()
                .title("Staff without two-factor")
                .subtitle(
                    "Their platform roles take effect once they turn on two-factor authentication.",
                )
                .build(),
        );
    }
}

fn tab(shell: &Rc<Shell>, id: &'static str, user_id: &str) -> gtk::Widget {
    let screen = screens::get(id).expect("tab screen in the registry");
    let spec = match id {
        "USR-04" => TableSpec {
            path: format!("users/{user_id}/sessions"),
            query: vec![],
            search_param: None,
            search_placeholder: "",
            columns: vec![
                col("Started", "/created_at", Kind::Time),
                col("Last seen", "/last_seen_at", Kind::Time),
                col("IP address", "/ip_address", Kind::Mono),
                wide("Device", "/user_agent", Kind::Text),
                col("This session", "/current", Kind::Flag),
            ],
            row_route: None,
            row_key: "id",
            primary: None,
            empty: "No active sessions",
        },
        "ROL-04" => TableSpec {
            path: format!("users/{user_id}/roles"),
            query: vec![],
            search_param: None,
            search_placeholder: "",
            columns: vec![
                wide("Role", "/role_id", Kind::Mono),
                col("Application", "/application_id", Kind::Mono),
                col("Implicit", "/implicit", Kind::Flag),
                col("Assigned", "/assigned_at", Kind::Time),
            ],
            row_route: Some("/admin/roles/{key}"),
            row_key: "role_id",
            primary: None,
            empty: "No roles assigned",
        },
        "ACX-01" => TableSpec {
            path: format!("users/{user_id}/entitlements"),
            query: vec![("include_inactive".into(), "true".into())],
            search_param: None,
            search_placeholder: "",
            columns: vec![
                wide("Application", "/application_id", Kind::Mono),
                col("Status", "/status", Kind::Status),
                col("Source", "/source", Kind::Text),
                col("Starts", "/starts_at", Kind::Time),
                col("Ends", "/ends_at", Kind::Time),
            ],
            row_route: None,
            row_key: "id",
            primary: None,
            empty: "No access to any app",
        },
        _ => return super::scaffold_content(shell, screen),
    };
    page(shell, screen, spec)
}
