//! NTF-01 Inbox: every notification sent to the person, from every app and
//! from Substratal itself, for 90 days. Mark all as read uses `before`, so
//! items arriving meanwhile stay unread.

use std::rc::Rc;

use adw::prelude::*;
use substratal_core::screens::Screen;

use super::live_table::{Kind, TableSpec, col, error_line, page as table, wide};
use crate::runtime;
use crate::shell::Shell;

pub fn page(shell: &Rc<Shell>, screen: &'static Screen) -> gtk::Widget {
    let list = table(
        shell,
        screen,
        TableSpec {
            path: "users/me/notifications".into(),
            query: vec![],
            search_param: None,
            search_placeholder: "",
            columns: vec![
                col("When", "/created_at", Kind::Time),
                col("From", "/application_id + /source", Kind::Text),
                wide("Notification", "/title", Kind::Text),
                col("State", "/state", Kind::Status),
            ],
            row_route: Some("/inbox/{key}"),
            row_key: "id",
            primary: None,
            empty: "You're all caught up",
        },
    );
    if shell.ctx.is_preview() {
        return list;
    }
    let mark = gtk::Button::builder()
        .label("Mark All as Read")
        .halign(gtk::Align::End)
        .margin_top(12)
        .margin_end(16)
        .build();
    let s = shell.clone();
    mark.connect_clicked(move |b| {
        b.set_sensitive(false);
        let api = s.ctx.api.clone();
        let now = substratal_core::time::now();
        let s2 = s.clone();
        runtime::spawn(
            async move { api.mark_all_read(&now).await },
            move |r| match r {
                Ok(()) => {
                    s2.set_unread(0);
                    s2.navigate("/inbox");
                }
                Err(e) => s2.toast(&error_line(&e)),
            },
        );
    });
    let b = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .build();
    b.append(&mark);
    b.append(&list);
    b.upcast()
}
