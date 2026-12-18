//! A live, paged `GtkColumnView` over any list endpoint (the spec's `table`
//! archetype): search, filter-free paging with "Load more", the total
//! count, row → detail route, and errors that show the request ID.
//!
//! Each screen supplies a [`TableSpec`]: the endpoint, its columns as JSON
//! pointers with a display kind, and where a row leads.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};
use serde_json::Value;
use substratal_core::screens::Screen;

use crate::shell::Shell;
use crate::{runtime, widgets};

const PAGE_SIZE: u32 = 50;

#[derive(Clone, Copy)]
pub enum Kind {
    Text,
    /// Monospace, selectable (ids, codes, actions).
    Mono,
    /// A StatusBadge for the value (status-semantics.json).
    Status,
    /// `true` → "Yes", anything else → "—".
    Flag,
    /// An ISO timestamp, shown as date and time (UTC).
    Time,
}

#[derive(Clone, Copy)]
pub struct Column {
    pub title: &'static str,
    /// JSON pointers into a row; the first present one wins. Two pointers
    /// joined with `+` are shown together ("type id").
    pub path: &'static str,
    pub kind: Kind,
    pub expand: bool,
}

pub const fn col(title: &'static str, path: &'static str, kind: Kind) -> Column {
    Column {
        title,
        path,
        kind,
        expand: false,
    }
}

pub const fn wide(title: &'static str, path: &'static str, kind: Kind) -> Column {
    Column {
        title,
        path,
        kind,
        expand: true,
    }
}

pub struct TableSpec {
    /// Endpoint path, e.g. `roles` or `users/usr_1/sessions`.
    pub path: String,
    /// Fixed query parameters.
    pub query: Vec<(String, String)>,
    /// Query parameter the search box fills, if the endpoint has one.
    pub search_param: Option<&'static str>,
    pub search_placeholder: &'static str,
    pub columns: Vec<Column>,
    /// Detail route for a row: `{key}` is replaced by the row's `row_key`
    /// field (usually `id`).
    pub row_route: Option<&'static str>,
    pub row_key: &'static str,
    /// Primary action: (label, route), already filtered by Capabilities.
    pub primary: Option<(&'static str, &'static str)>,
    pub empty: &'static str,
}

pub fn page(shell: &Rc<Shell>, screen: &'static Screen, spec: TableSpec) -> gtk::Widget {
    if shell.ctx.is_preview() {
        return super::scaffold_page(shell, screen);
    }
    let spec = Rc::new(spec);
    let store = gio::ListStore::new::<glib::BoxedAnyObject>();
    let selection = gtk::SingleSelection::builder()
        .model(&store)
        .autoselect(false)
        .build();
    let view = gtk::ColumnView::builder()
        .model(&selection)
        .show_row_separators(true)
        .vexpand(true)
        .build();
    view.add_css_class("data-table");
    for c in &spec.columns {
        add_column(&view, *c);
    }

    let toolbar = gtk::Box::builder().spacing(12).build();
    let search = gtk::SearchEntry::builder()
        .placeholder_text(spec.search_placeholder)
        .hexpand(true)
        .visible(spec.search_param.is_some())
        .build();
    toolbar.append(&search);
    if spec.search_param.is_none() {
        toolbar.append(&gtk::Box::builder().hexpand(true).build());
    }
    if let Some((label, route)) = spec.primary {
        let b = gtk::Button::builder()
            .label(label)
            .action_name("win.navigate")
            .action_target(&route.to_variant())
            .build();
        b.add_css_class("suggested-action");
        b.add_css_class("pill");
        toolbar.append(&b);
    }

    let empty = adw::StatusPage::builder()
        .icon_name("folder-documents-symbolic")
        .title(spec.empty)
        .visible(false)
        .vexpand(true)
        .build();
    empty.add_css_class("compact");
    let status = gtk::Label::builder().xalign(0.0).wrap(true).build();
    status.add_css_class("dim-label");
    let more = gtk::Button::builder()
        .label("Load more")
        .halign(gtk::Align::Center)
        .visible(false)
        .build();

    let cursor: Rc<RefCell<Option<String>>> = Rc::default();
    let load: Rc<dyn Fn(bool)> = {
        let (api, spec, store, more, status, search, cursor, empty, view) = (
            shell.ctx.api.clone(),
            spec.clone(),
            store.clone(),
            more.clone(),
            status.clone(),
            search.clone(),
            cursor.clone(),
            empty.clone(),
            view.clone(),
        );
        Rc::new(move |append: bool| {
            let mut query = spec.query.clone();
            if let Some(p) = spec.search_param {
                query.push((p.to_string(), search.text().trim().to_string()));
            }
            let c = if append {
                cursor.borrow().clone()
            } else {
                None
            };
            status.set_label("Loading…");
            let api = api.clone();
            let path = spec.path.clone();
            let (store, more, status, cursor, empty, view) = (
                store.clone(),
                more.clone(),
                status.clone(),
                cursor.clone(),
                empty.clone(),
                view.clone(),
            );
            runtime::spawn(
                async move { api.list_page(&path, &query, c.as_deref(), PAGE_SIZE).await },
                move |r| match r {
                    Ok(page) => {
                        if !append {
                            store.remove_all();
                        }
                        for row in page.data {
                            store.append(&glib::BoxedAnyObject::new(row));
                        }
                        *cursor.borrow_mut() = page.page.next_cursor;
                        more.set_visible(page.page.has_more);
                        let shown = store.n_items();
                        empty.set_visible(shown == 0);
                        view.set_visible(shown > 0);
                        status.set_label(&match page.page.total {
                            Some(t) if page.page.total_capped => {
                                format!("{shown} of more than {t}")
                            }
                            Some(t) => format!("{shown} of {t}"),
                            None => format!("{shown} shown"),
                        });
                    }
                    Err(e) => status.set_label(&error_line(&e)),
                },
            );
        })
    };
    let l = load.clone();
    search.connect_search_changed(move |_| l(false));
    let l = load.clone();
    more.connect_clicked(move |_| l(true));
    if let Some(route) = spec.row_route {
        let s = shell.clone();
        let key = spec.row_key;
        view.connect_activate(move |v, pos| {
            let Some(obj) = v
                .model()
                .and_then(|m| m.item(pos))
                .and_downcast::<glib::BoxedAnyObject>()
            else {
                return;
            };
            let id = obj
                .borrow::<Value>()
                .get(key)
                .and_then(Value::as_str)
                .map(str::to_string);
            if let Some(id) = id {
                s.navigate(&route.replace("{key}", &id));
            }
        });
    }
    load(false);

    let frame = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .child(&view)
        .build();
    frame.add_css_class("card");
    let column = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(18)
        .margin_bottom(18)
        .margin_start(16)
        .margin_end(16)
        .build();
    column.append(&toolbar);
    column.append(&frame);
    column.append(&empty);
    column.append(&status);
    column.append(&more);
    column.upcast()
}

/// The person-facing error with its code and request ID (the spec's
/// "Details" disclosure, inline).
pub fn error_line(e: &substratal_core::Error) -> String {
    match e {
        substratal_core::Error::Api(a) => format!(
            "{} ({} · request {})",
            a.user_message(),
            a.code,
            a.request_id.as_deref().unwrap_or("—")
        ),
        other => other.to_string(),
    }
}

/// The text for one cell.
pub fn cell_text(row: &Value, path: &str, kind: Kind) -> String {
    let parts: Vec<String> = path
        .split('+')
        .filter_map(|p| row.pointer(p.trim()))
        .filter(|v| !v.is_null())
        .map(|v| match v {
            Value::String(s) => s.clone(),
            Value::Bool(b) => b.to_string(),
            other => other.to_string(),
        })
        .collect();
    let text = parts.join(" ");
    match kind {
        Kind::Flag => {
            if text == "true" {
                "Yes".into()
            } else {
                "—".into()
            }
        }
        Kind::Time => {
            if text.is_empty() {
                "—".into()
            } else {
                text.replacen('T', " ", 1)
                    .trim_end_matches('Z')
                    .split('.')
                    .next()
                    .unwrap_or_default()
                    .to_string()
                    + " UTC"
            }
        }
        _ if text.is_empty() => "—".into(),
        _ => text,
    }
}

fn add_column(view: &gtk::ColumnView, c: Column) {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_bind(move |_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().unwrap();
        let Some(obj) = item.item().and_downcast::<glib::BoxedAnyObject>() else {
            return;
        };
        let row = obj.borrow::<Value>();
        let text = cell_text(&row, c.path, c.kind);
        let w: gtk::Widget = match c.kind {
            Kind::Status if text != "—" => widgets::status_badge(&text),
            _ => {
                let l = gtk::Label::builder()
                    .label(&text)
                    .xalign(0.0)
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .build();
                if matches!(c.kind, Kind::Mono) {
                    l.add_css_class("monospace");
                    l.set_selectable(true);
                }
                l.upcast()
            }
        };
        item.set_child(Some(&w));
    });
    view.append_column(
        &gtk::ColumnViewColumn::builder()
            .title(c.title)
            .factory(&factory)
            .expand(c.expand)
            .resizable(true)
            .build(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn cells_join_paths_and_format_kinds() {
        let row = json!({"actor": {"type": "user", "id": "usr_1"}, "seed": true,
            "timestamp": "2026-12-17T10:04:05.123Z", "n": 3, "gone": null});
        assert_eq!(
            cell_text(&row, "/actor/type + /actor/id", Kind::Text),
            "user usr_1"
        );
        assert_eq!(cell_text(&row, "/seed", Kind::Flag), "Yes");
        assert_eq!(cell_text(&row, "/missing", Kind::Flag), "—");
        assert_eq!(
            cell_text(&row, "/timestamp", Kind::Time),
            "2026-12-17 10:04:05 UTC"
        );
        assert_eq!(cell_text(&row, "/n", Kind::Text), "3");
        assert_eq!(cell_text(&row, "/gone", Kind::Text), "—");
    }
}
