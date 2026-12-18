//! Contract tests against a real Platform API, usually the API repo's local
//! devserver (`make up migrate seed run`). Skipped unless
//! `SUBSTRATAL_CONTRACT_API` is set. The signed-in part also needs
//! `SUBSTRATAL_CONTRACT_EMAIL` and `SUBSTRATAL_CONTRACT_PASSWORD` (a
//! superadmin without two-factor, as `make seed` creates).
//!
//!   SUBSTRATAL_CONTRACT_API=http://localhost:8080 cargo test -p substratal-core --test contract
//!
//! Every call goes through the app's real client, so this checks the
//! version header, the error envelope and the response shapes the app
//! decodes against the server, not against a stub.

use substratal_core::models::LoginOutcome;
use substratal_core::secrets::SecretStore;
use substratal_core::{ApiClient, Environment};

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

fn client() -> Option<ApiClient> {
    let base = env("SUBSTRATAL_CONTRACT_API")?;
    Some(
        ApiClient::new(
            Environment::parse(&base),
            SecretStore::memory(),
            "Substratal-Linux/contract-test",
            "en-US",
        )
        .unwrap(),
    )
}

#[tokio::test]
async fn health_and_errors_without_a_session() {
    let Some(api) = client() else {
        eprintln!("SUBSTRATAL_CONTRACT_API not set; skipping");
        return;
    };
    assert_eq!(api.health().await.unwrap().status, "ok");
    // A versioned request without a token: the envelope must decode to 401.
    let err = api
        .login("nobody@example.invalid", "wrong-password")
        .await
        .unwrap_err();
    assert_eq!(err.status(), Some(401), "{err}");
    assert_eq!(err.code(), Some("invalid_credentials"));
    assert!(
        err.request_id().is_some(),
        "every error carries X-Request-Id"
    );
}

#[tokio::test]
async fn signed_in_screens_decode() {
    let (Some(api), Some(email), Some(password)) = (
        client(),
        env("SUBSTRATAL_CONTRACT_EMAIL"),
        env("SUBSTRATAL_CONTRACT_PASSWORD"),
    ) else {
        eprintln!("contract credentials not set; skipping");
        return;
    };
    match api.login(&email, &password).await.unwrap() {
        LoginOutcome::Session(_) => {}
        LoginOutcome::MfaRequired(_) => {
            panic!("use an account without two-factor for contract tests")
        }
    }
    let (me, caps) = api.capabilities().await.unwrap();
    assert_eq!(me.email.to_lowercase(), email.to_lowercase());
    api.unread_count().await.unwrap();

    if me.mfa_enrollment_required {
        // Staff MFA is enforced: admin endpoints must refuse until enrollment.
        let err = api.list_users(None, None, 5).await.unwrap_err();
        assert_eq!(err.code(), Some("mfa_enrollment_required"), "{err}");
        return;
    }
    assert!(
        caps.can_list_users(),
        "the seeded superadmin can list users"
    );
    let users = api.list_users(None, None, 5).await.unwrap();
    assert!(
        users
            .data
            .iter()
            .any(|u| u.email.eq_ignore_ascii_case(&email))
    );
    // Every live table and Home decode their pages.
    for path in [
        "roles",
        "audit-events",
        "api-keys",
        "applications",
        "users/me/entitlements",
        "users/me/notifications",
    ] {
        let page = api
            .list_page(path, &[], None, 5)
            .await
            .unwrap_or_else(|e| panic!("{path}: {e}"));
        assert!(page.page.total.is_some(), "{path}: include=total honoured");
    }
    let detail = api.user(&me.id).await.unwrap();
    assert!(detail.etag.is_some(), "single resources carry an ETag");
}
