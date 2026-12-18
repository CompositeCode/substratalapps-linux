//! Screens. Hand-built screens are listed in [`build`]; everything else
//! renders from the spec through [`scaffold`].

mod account;
mod home;
mod inbox;
mod key_create;
mod lists;
mod live_table;
mod scaffold;
mod settings;
mod user_detail;
mod users;

use std::rc::Rc;

use substratal_core::screens::Screen;

use crate::shell::Shell;

pub fn build(
    shell: &Rc<Shell>,
    screen: &'static Screen,
    params: &[(String, String)],
) -> gtk::Widget {
    let param = |name: &str| {
        params
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    };
    match screen.id.as_str() {
        "USR-03" | "USR-04" | "ROL-04" | "ACX-01" | "NTF-05" => match param("userId") {
            Some(id) => user_detail::page_for(shell, screen, id),
            None => scaffold::page(shell, screen),
        },
        "USR-01" => users::page(shell, screen),
        "APP-01" => home::page(shell, screen),
        "NTF-01" => inbox::page(shell, screen),
        "SET-01" => settings::page(shell, screen),
        "ACC-01" => account::page(shell, screen),
        "ROL-01" => lists::roles(shell, screen),
        "AUD-01" => lists::audit(shell, screen),
        "KEY-01" => lists::api_keys(shell, screen),
        // KEY-02 is a dialog over the key list.
        "KEY-02" => {
            let list = lists::api_keys(shell, substratal_core::screens::get("KEY-01").unwrap());
            if !shell.ctx.is_preview() {
                key_create::present(shell);
            }
            list
        }
        "APL-01" => lists::applications(shell, screen),
        _ => scaffold::page(shell, screen),
    }
}

/// Hand-built screens reuse the scaffold's header for consistency.
pub(crate) use scaffold::{content as scaffold_content, page as scaffold_page};
