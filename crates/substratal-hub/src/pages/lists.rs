//! The admin and developer collections, as live tables (live_table.rs):
//! ROL-01 Roles, AUD-01 Audit log, KEY-01 API keys, APL-01 Applications.
//! Columns follow each screen's elements in linux/SCREENS.md; actions are
//! shown only when Capabilities allow them.

use std::rc::Rc;

use substratal_core::capabilities::perm;
use substratal_core::screens::Screen;

use super::live_table::{Kind, TableSpec, col, page, wide};
use crate::shell::Shell;

/// ROL-01: platform and app roles. Seed roles are read-only; creating one needs `roles.manage`.
pub fn roles(shell: &Rc<Shell>, screen: &'static Screen) -> gtk::Widget {
    let caps = shell.ctx.caps.borrow().clone();
    page(
        shell,
        screen,
        TableSpec {
            path: "roles".into(),
            query: vec![],
            search_param: None,
            search_placeholder: "",
            columns: vec![
                wide("Role", "/name", Kind::Text),
                col("Scope", "/scope", Kind::Text),
                col("Seed", "/seed", Kind::Flag),
                col("People", "/assignment_count", Kind::Text),
                col("ID", "/id", Kind::Mono),
            ],
            row_route: Some("/admin/roles/{key}"),
            row_key: "id",
            primary: caps
                .can_manage_roles()
                .then_some(("New role", "/admin/roles/new")),
            empty: "No roles",
        },
    )
}

/// AUD-01: newest first; search by action (e.g. `api_key.rotated`).
pub fn audit(shell: &Rc<Shell>, screen: &'static Screen) -> gtk::Widget {
    page(
        shell,
        screen,
        TableSpec {
            path: "audit-events".into(),
            query: vec![],
            search_param: Some("action"),
            search_placeholder: "Filter by action, such as user.suspended",
            columns: vec![
                col("When", "/timestamp", Kind::Time),
                wide("Action", "/action", Kind::Mono),
                col("Actor", "/actor/type + /actor/id", Kind::Text),
                col("Target", "/target/type + /target/id", Kind::Text),
                col("Request", "/request_id", Kind::Mono),
            ],
            row_route: Some("/admin/audit/{key}"),
            row_key: "id",
            primary: None,
            empty: "No audit events match",
        },
    )
}

/// KEY-01: service and agent credentials. Only the hint of a secret is ever shown.
pub fn api_keys(shell: &Rc<Shell>, screen: &'static Screen) -> gtk::Widget {
    let caps = shell.ctx.caps.borrow().clone();
    page(
        shell,
        screen,
        TableSpec {
            path: "api-keys".into(),
            query: vec![],
            search_param: Some("q"),
            search_placeholder: "Search keys by name or key_ ID",
            columns: vec![
                wide("Name", "/name", Kind::Text),
                col("Mode", "/mode", Kind::Text),
                col("Scope", "/scope", Kind::Text),
                col("Use", "/intended_use", Kind::Text),
                col("Secret", "/secret_hint", Kind::Mono),
                col("Last used", "/last_used_at", Kind::Time),
                col("Expires", "/expires_at", Kind::Time),
            ],
            row_route: Some("/dev/keys/{key}"),
            row_key: "id",
            primary: (caps.owns_app() || caps.has(perm::API_KEYS_MANAGE))
                .then_some(("New key", "/dev/keys/new")),
            empty: "No API keys yet",
        },
    )
}

/// APL-01: staff with `applications.manage` see every app; owners see their own.
pub fn applications(shell: &Rc<Shell>, screen: &'static Screen) -> gtk::Widget {
    let caps = shell.ctx.caps.borrow().clone();
    let staff = caps.has(perm::APPLICATIONS_MANAGE);
    page(
        shell,
        screen,
        TableSpec {
            path: "applications".into(),
            query: if staff {
                vec![]
            } else {
                vec![("owned".into(), "true".into())]
            },
            search_param: Some("q"),
            search_placeholder: "Search applications",
            columns: vec![
                wide("Application", "/name", Kind::Text),
                col("Review", "/review_status", Kind::Status),
                col("Tier", "/access_tier", Kind::Text),
                col("Visibility", "/visibility", Kind::Text),
                col("People", "/holder_count", Kind::Text),
                col("ID", "/id", Kind::Mono),
            ],
            row_route: Some("/dev/apps/{key}"),
            row_key: "id",
            primary: Some(("Register app", "/dev/apps/new")),
            empty: "No applications yet",
        },
    )
}
