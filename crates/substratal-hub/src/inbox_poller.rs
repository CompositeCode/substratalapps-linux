//! Notifications without push (linux/PLATFORM-SPEC §4a): Linux desktops have
//! no push service the API supports, so while the app runs it polls
//! `unread-count` every 60 s, updates the Inbox badge, and raises a desktop
//! notification (`GNotification`) for each new unread item. The first poll
//! only sets the baseline, so opening the app doesn't replay old items.

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};
use serde_json::Value;

use crate::runtime;
use crate::shell::Shell;

const INTERVAL_SECS: u32 = 60;
/// Never raise more than this many notifications from one poll.
const MAX_PER_POLL: u64 = 5;

pub fn start(shell: &Rc<Shell>) {
    if shell.ctx.is_preview() || !shell.ctx.caps.borrow().flag("notifications") {
        return;
    }
    let last: Rc<Cell<Option<u64>>> = Rc::default();
    let weak = Rc::downgrade(shell);
    let tick = move || {
        let Some(s) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        poll(&s, last.clone());
        glib::ControlFlow::Continue
    };
    let first = tick.clone();
    first();
    glib::timeout_add_seconds_local(INTERVAL_SECS, tick);
}

fn poll(shell: &Rc<Shell>, last: Rc<Cell<Option<u64>>>) {
    let api = shell.ctx.api.clone();
    let s = shell.clone();
    runtime::spawn(async move { api.unread_count().await }, move |r| {
        let Ok(n) = r else {
            // Offline, rate-limited or signed out: try again next tick.
            return;
        };
        s.set_unread(n);
        let previous = last.replace(Some(n));
        if let Some(prev) = previous
            && n > prev
        {
            notify_new(&s, (n - prev).min(MAX_PER_POLL));
        }
    });
}

fn notify_new(shell: &Rc<Shell>, count: u64) {
    let api = shell.ctx.api.clone();
    let Some(app) = shell.window.application() else {
        return;
    };
    runtime::spawn(
        async move {
            api.list_page(
                "users/me/notifications",
                &[("state".into(), "unread".into())],
                None,
                count as u32,
            )
            .await
        },
        move |r| {
            let Ok(page) = r else { return };
            for n in page.data {
                let s = |k: &str| n.get(k).and_then(Value::as_str).unwrap_or_default();
                let note = gio::Notification::new(s("title"));
                note.set_body(Some(s("body")));
                if s("category").starts_with("security.") {
                    note.set_priority(gio::NotificationPriority::Urgent);
                }
                // Clicking opens the notification in the app (NTF-02).
                note.set_default_action_and_target_value(
                    "app.open-route",
                    Some(&format!("/inbox/{}", s("id")).to_variant()),
                );
                app.send_notification(Some(s("id")), &note);
            }
        },
    );
}
