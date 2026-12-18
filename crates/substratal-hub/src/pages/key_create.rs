//! KEY-02 Create API key and KEY-03 Secret reveal.
//!
//! The Idempotency-Key is made when the form opens, so a retry (network
//! error, or after step-up for a platform-scoped key) can't create twice.
//! The secret exists only in memory and on screen: it's never logged,
//! persisted or cached, and the clipboard is cleared after 60 s.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use serde_json::{Value, json};
use substratal_core::api::{Request, new_idempotency_key};
use substratal_core::capabilities::perm;

use super::live_table::error_line;
use crate::shell::Shell;
use crate::{runtime, step_up};

const EXPIRY_DAYS: [(&str, Option<i64>); 4] = [
    ("Never", None),
    ("In 30 days", Some(30)),
    ("In 90 days", Some(90)),
    ("In 365 days", Some(365)),
];

/// The form's submit action; held weakly by itself so step-up can retry it.
type Submit = Rc<dyn Fn()>;

pub fn present(shell: &Rc<Shell>) {
    let caps = shell.ctx.caps.borrow().clone();
    let platform_ok = caps.has(perm::API_KEYS_MANAGE);
    // Scope choices: platform (api_keys.manage) and each app the person owns.
    let mut scopes: Vec<String> = Vec::new();
    if platform_ok {
        scopes.push("platform".into());
    }
    scopes.extend(caps.owned_apps.iter().cloned());
    if scopes.is_empty() {
        shell.toast("You need api_keys.manage, or to own an app, to create keys");
        return;
    }

    let dialog = adw::Dialog::builder()
        .title("Create API key")
        .content_width(520)
        .content_height(640)
        .build();
    let idempotency_key = new_idempotency_key();

    let page = adw::PreferencesPage::new();
    let basics = adw::PreferencesGroup::new();
    let name = adw::EntryRow::builder().title("Name").build();
    basics.add(&name);
    let scope_model = gtk::StringList::new(&scopes.iter().map(String::as_str).collect::<Vec<_>>());
    let scope = adw::ComboRow::builder()
        .title("Scope")
        .model(&scope_model)
        .build();
    basics.add(&scope);
    let mode = adw::ComboRow::builder()
        .title("Mode")
        .subtitle("Fixed once the key is created")
        .model(&gtk::StringList::new(&["test", "live"]))
        .build();
    basics.add(&mode);
    let agent = adw::SwitchRow::builder()
        .title("Used by an AI agent")
        .subtitle("Agents default to blocking destructive operations")
        .build();
    basics.add(&agent);
    let restrict = adw::SwitchRow::builder()
        .title("Block destructive operations")
        .build();
    basics.add(&restrict);
    agent.connect_active_notify(glib::clone!(
        #[weak]
        restrict,
        move |a| restrict.set_active(a.is_active())
    ));
    let expires = adw::ComboRow::builder()
        .title("Expires")
        .model(&gtk::StringList::new(
            &EXPIRY_DAYS.iter().map(|(l, _)| *l).collect::<Vec<_>>(),
        ))
        .build();
    basics.add(&expires);
    page.add(&basics);

    let perms_group = adw::PreferencesGroup::builder()
        .title("Permissions")
        .description("Only permissions you hold can be given to a key.")
        .build();
    page.add(&perms_group);
    let checks: Rc<RefCell<Vec<(String, adw::SwitchRow)>>> = Rc::default();

    let error = gtk::Label::builder()
        .wrap(true)
        .visible(false)
        .xalign(0.0)
        .build();
    error.add_css_class("error");
    let errors = adw::PreferencesGroup::new();
    errors.add(&error);
    page.add(&errors);

    // Load the permissions for the chosen scope.
    let load_perms: Rc<dyn Fn()> = {
        let (api, scope, scopes, perms_group, checks, held) = (
            shell.ctx.api.clone(),
            scope.clone(),
            scopes.clone(),
            perms_group.clone(),
            checks.clone(),
            caps.permissions.clone(),
        );
        Rc::new(move || {
            for (_, row) in checks.borrow_mut().drain(..) {
                perms_group.remove(&row);
            }
            let platform = scopes[scope.selected() as usize] == "platform";
            let q = if platform { "platform" } else { "application" };
            let api = api.clone();
            let (perms_group, checks, held) = (perms_group.clone(), checks.clone(), held.clone());
            runtime::spawn(
                async move {
                    api.list_page("permissions", &[("scope".into(), q.into())], None, 100)
                        .await
                },
                move |r| {
                    let Ok(page) = r else { return };
                    for p in page.data {
                        let key = p
                            .get("key")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        let row = adw::SwitchRow::builder()
                            .title(&key)
                            .subtitle(glib::markup_escape_text(
                                p.get("description")
                                    .and_then(Value::as_str)
                                    .unwrap_or_default(),
                            ))
                            .build();
                        // Platform keys can't exceed the creator's permissions.
                        row.set_sensitive(!platform || held.contains(&key));
                        perms_group.add(&row);
                        checks.borrow_mut().push((key, row));
                    }
                },
            );
        })
    };
    let lp = load_perms.clone();
    scope.connect_selected_notify(move |_| lp());
    load_perms();

    let create = gtk::Button::builder().label("Create").build();
    create.add_css_class("suggested-action");
    let cancel = gtk::Button::builder().label("Cancel").build();
    let header = adw::HeaderBar::builder()
        .show_end_title_buttons(false)
        .show_start_title_buttons(false)
        .build();
    header.pack_start(&cancel);
    header.pack_end(&create);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&page));
    dialog.set_child(Some(&view));
    cancel.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            dialog.close();
        }
    ));
    name.connect_changed(glib::clone!(
        #[weak]
        create,
        move |n| create.set_sensitive(!n.text().trim().is_empty())
    ));
    create.set_sensitive(false);

    let submit: Rc<RefCell<Option<Submit>>> = Rc::default();
    let s = shell.clone();
    let weak_submit = Rc::downgrade(&submit);
    let (create_btn, form) = (create.clone(), dialog.clone());
    *submit.borrow_mut() = Some(Rc::new(move || {
        let selected: Vec<String> = checks
            .borrow()
            .iter()
            .filter(|(_, r)| r.is_active())
            .map(|(k, _)| k.clone())
            .collect();
        let days = EXPIRY_DAYS[expires.selected() as usize].1;
        let mut body = json!({
            "name": name.text().trim(),
            "scope": scopes[scope.selected() as usize],
            "mode": if mode.selected() == 1 { "live" } else { "test" },
            "intended_use": if agent.is_active() { "agent" } else { "service" },
            "restrict_destructive": restrict.is_active(),
            "permissions": selected,
        });
        if let Some(d) = days {
            let at =
                std::time::SystemTime::now() + std::time::Duration::from_secs(d as u64 * 86_400);
            body["expires_at"] = json!(rfc3339(at));
        }
        create_btn.set_sensitive(false);
        error.set_visible(false);
        let req = Request::post("api-keys")
            .idempotency_key(idempotency_key.clone())
            .json(&body);
        let api = s.ctx.api.clone();
        let (s2, dialog, error, create, weak_submit) = (
            s.clone(),
            form.clone(),
            error.clone(),
            create_btn.clone(),
            weak_submit.clone(),
        );
        runtime::spawn(async move { api.execute::<Value>(req).await }, move |r| {
            create.set_sensitive(true);
            match r {
                Ok(resp) => {
                    dialog.close();
                    let key = resp.data;
                    let secret = key
                        .get("secret")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    let id = key
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    reveal(&s2, secret, id);
                }
                Err(e) if e.needs_step_up() => {
                    if let Some(again) = weak_submit.upgrade().and_then(|c| c.borrow().clone()) {
                        step_up::prompt(&s2, move || again());
                    }
                }
                Err(e) => {
                    error.set_label(&error_line(&e));
                    error.set_visible(true);
                }
            }
        });
    }));
    let s_ref = submit.clone();
    create.connect_clicked(move |_| {
        if let Some(f) = s_ref.borrow().clone() {
            f();
        }
    });
    // Keep the closure alive as long as the dialog.
    dialog.connect_closed(move |_| drop(submit.borrow_mut().take()));
    dialog.present(Some(&shell.window));
}

/// KEY-03: the secret, shown once. The dialog can't be dismissed until the
/// person confirms they've saved it.
fn reveal(shell: &Rc<Shell>, secret: String, key_id: String) {
    let dialog = adw::Dialog::builder()
        .title("Save your secret")
        .content_width(480)
        .can_close(false)
        .build();
    let b = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(18)
        .margin_top(18)
        .margin_bottom(18)
        .margin_start(18)
        .margin_end(18)
        .build();
    let intro = gtk::Label::builder()
        .label("This is the only time the secret is shown. Store it in your secret manager now.")
        .wrap(true)
        .xalign(0.0)
        .build();
    b.append(&intro);
    let label = gtk::Label::builder()
        .label(&secret)
        .selectable(true)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::Char)
        .xalign(0.0)
        .build();
    label.add_css_class("monospace");
    label.add_css_class("card");
    b.append(&label);
    let copy = gtk::Button::builder()
        .label("Copy")
        .halign(gtk::Align::Start)
        .build();
    b.append(&copy);
    let ack = gtk::CheckButton::builder()
        .label("I've saved the secret")
        .build();
    b.append(&ack);
    let done = gtk::Button::builder()
        .label("Done")
        .sensitive(false)
        .build();
    done.add_css_class("suggested-action");
    done.add_css_class("pill");
    done.set_halign(gtk::Align::End);
    b.append(&done);
    ack.connect_toggled(glib::clone!(
        #[weak]
        done,
        move |a| done.set_sensitive(a.is_active())
    ));
    let s = shell.clone();
    let secret_for_copy = secret.clone();
    copy.connect_clicked(move |_| {
        copy_and_clear(&secret_for_copy);
        s.toast("Copied. The clipboard clears in 60 seconds.");
    });
    let s = shell.clone();
    done.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            dialog.set_can_close(true);
            dialog.close();
            s.navigate(&format!("/dev/keys/{key_id}"));
        }
    ));
    let view = adw::ToolbarView::new();
    view.add_top_bar(
        &adw::HeaderBar::builder()
            .show_end_title_buttons(false)
            .build(),
    );
    view.set_content(Some(&b));
    dialog.set_child(Some(&view));
    dialog.present(Some(&shell.window));
}

/// Copies to the clipboard and clears it after 60 s if it still holds the secret.
fn copy_and_clear(secret: &str) {
    let Some(display) = gtk::gdk::Display::default() else {
        return;
    };
    let clipboard = display.clipboard();
    clipboard.set_text(secret);
    let secret = secret.to_string();
    glib::timeout_add_seconds_local_once(60, move || {
        let clipboard = clipboard.clone();
        glib::spawn_future_local(async move {
            if let Ok(Some(current)) = clipboard.read_text_future().await
                && current.as_str() == secret
            {
                clipboard.set_text("");
            }
        });
    });
}

/// RFC 3339 in UTC for `expires_at`, without a date crate.
fn rfc3339(t: std::time::SystemTime) -> String {
    let secs = t
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3_600,
        rem % 3_600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn rfc3339_dates() {
        assert_eq!(rfc3339(UNIX_EPOCH), "1970-01-01T00:00:00Z");
        assert_eq!(
            rfc3339(UNIX_EPOCH + Duration::from_secs(1_798_761_600)),
            "2027-01-01T00:00:00Z"
        );
        assert_eq!(
            rfc3339(UNIX_EPOCH + Duration::from_secs(951_825_600 + 3_661)),
            "2000-02-29T13:01:01Z"
        );
    }
}
