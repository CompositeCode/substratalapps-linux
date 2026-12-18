//! Step-up ("Confirm it's you", GLB-03): operations marked
//! `x-substratal-step-up` return `403 reauthentication_required` unless the
//! session proved a second factor in the last 10 minutes. Ask for a code,
//! call `POST /auth/reauthenticate`, then retry the original request.

use std::rc::Rc;

use adw::prelude::*;

use crate::runtime;
use crate::shell::Shell;

/// Asks for a 6-digit or recovery code, re-authenticates, then runs `retry`.
pub fn prompt(shell: &Rc<Shell>, retry: impl Fn() + 'static) {
    let dialog = adw::AlertDialog::builder()
        .heading("Confirm it's you")
        .body("Enter the 6-digit code from your authenticator app, or a recovery code.")
        .close_response("cancel")
        .default_response("confirm")
        .build();
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("confirm", "Confirm");
    dialog.set_response_appearance("confirm", adw::ResponseAppearance::Suggested);

    let group = adw::PreferencesGroup::new();
    let code = adw::EntryRow::builder()
        .title("Code")
        .input_purpose(gtk::InputPurpose::Digits)
        .activates_default(true)
        .build();
    group.add(&code);
    let error = gtk::Label::builder().wrap(true).visible(false).build();
    error.add_css_class("error");
    let b = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .build();
    b.append(&group);
    b.append(&error);
    dialog.set_extra_child(Some(&b));

    let retry = Rc::new(retry);
    let api = shell.ctx.api.clone();
    let s = shell.clone();
    dialog.connect_response(Some("confirm"), move |d, _| {
        let api = api.clone();
        let entered = code.text().to_string();
        let (retry, error, s) = (retry.clone(), error.clone(), s.clone());
        let d = d.clone();
        runtime::spawn(
            async move { api.reauthenticate(&entered).await },
            move |r| match r {
                Ok(_) => retry(),
                Err(e) => {
                    let msg = match &e {
                        substratal_core::Error::Api(a) => a.user_message(),
                        other => other.to_string(),
                    };
                    // Show the problem and ask again.
                    error.set_label(&msg);
                    error.set_visible(true);
                    d.present(Some(&s.window));
                }
            },
        );
    });
    dialog.present(Some(&shell.window));
}
