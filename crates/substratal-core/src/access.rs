//! "Is the app on for this person?" — resolving one access status from the
//! several entitlements (paths) a person can hold for one Application
//! (APP-01 notes; the API's resolved_entitlement_status).
//!
//! If any path is active (and has started) the app is Active. Otherwise the
//! precedence is scheduled > disabled > expired > revoked > none.

use serde_json::Value;

/// Resolved status for one app, as a key into status-semantics.json.
pub fn resolve(paths: &[&Value], now_rfc3339: &str) -> &'static str {
    let mut best = 0;
    for p in paths {
        let status = p.get("status").and_then(Value::as_str).unwrap_or("");
        let starts = p.get("starts_at").and_then(Value::as_str);
        let rank = match status {
            // RFC 3339 UTC strings of the same shape compare correctly as text.
            "active" if starts.is_some_and(|s| s > now_rfc3339) => 4,
            "active" => 5,
            "disabled" => 3,
            "expired" => 2,
            "revoked" => 1,
            _ => 0,
        };
        best = best.max(rank);
    }
    match best {
        5 => "active",
        4 => "scheduled",
        3 => "disabled",
        2 => "expired",
        1 => "revoked",
        _ => "none",
    }
}

/// The source of the path that makes an app active, for the tile's helper
/// text (`free`, `subscription`, `admin_grant`, …).
pub fn active_source<'a>(paths: &[&'a Value]) -> Option<&'a str> {
    paths
        .iter()
        .find(|p| p.get("status").and_then(Value::as_str) == Some("active"))
        .and_then(|p| p.get("source").and_then(Value::as_str))
}

/// Tile helper text by source (COPY-AND-STATES).
pub fn source_label(source: &str) -> &'static str {
    match source {
        "free" => "Free",
        "subscription" => "Standard",
        "org_seat" => "Through your organization",
        "trial" => "Trial",
        "purchase" => "Purchased",
        "admin_grant" => "Granted by an administrator",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: &str = "2026-12-17T12:00:00Z";

    #[test]
    fn any_active_path_wins() {
        let a = json!({"status": "revoked"});
        let b = json!({"status": "active", "source": "subscription"});
        assert_eq!(resolve(&[&a, &b], NOW), "active");
        assert_eq!(active_source(&[&a, &b]), Some("subscription"));
    }

    #[test]
    fn future_start_is_scheduled_and_precedence_holds() {
        let later = json!({"status": "active", "starts_at": "2027-01-01T00:00:00Z"});
        let off = json!({"status": "disabled"});
        assert_eq!(resolve(&[&off, &later], NOW), "scheduled");
        let exp = json!({"status": "expired"});
        let rev = json!({"status": "revoked"});
        assert_eq!(resolve(&[&rev, &exp], NOW), "expired");
        assert_eq!(resolve(&[&rev, &off], NOW), "disabled");
        assert_eq!(resolve(&[], NOW), "none");
    }
}
