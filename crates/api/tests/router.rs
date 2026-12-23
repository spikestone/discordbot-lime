//! Router-level integration tests for the HTTP API.
//!
//! Exercises the real axum router (via `tower::ServiceExt::oneshot`) against
//! an in-memory SQLite database: auth (401/403), permission gates, the
//! bot-owner bypass, the automod-rule lifecycle and 404 handling.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use sqlx::SqlitePool;
use tower::ServiceExt;

/// Runs an async test body on a current-thread runtime.
///
/// `#[tokio::test]` cannot be used in this crate: the workspace dependency
/// named `core` shadows the builtin `core` crate that tokio's test macro
/// references in its expansion (`core::pin`, `core::future`, ...).
fn run_test(future: impl std::future::Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(future);
}

/// Builds a minimal in-memory [`shared::config::Config`].
fn test_config(bot_owners: &[u64]) -> shared::config::Config {
    shared::config::Config {
        database_url: secrecy::SecretString::new("sqlite::memory:".into()),
        discord_token: secrecy::SecretString::new("test-token".into()),
        dashboard_bind: "127.0.0.1:0".parse().expect("bind"),
        oauth2_client_id: None,
        oauth2_client_secret: None,
        oauth2_redirect_uri: "http://127.0.0.1:8080/api/v1/auth/callback".into(),
        encryption_key: None,
        bot_owner_ids: bot_owners.to_vec(),
        backup_dir: "data/backups".into(),
        backup_keep: 14,
        log_level: "info".into(),
        privileged_intents: false,
    }
}

/// Migrated pool + app state, optionally with registered guilds.
async fn test_state(bot_owners: &[u64], guilds: &[i64]) -> (SqlitePool, api::AppState) {
    let pool = db::create_pool("sqlite::memory:").await.expect("pool");
    db::run_migrations(&pool).await.expect("migrations");
    db::rbac::seed(&pool).await.expect("rbac seed");
    for guild_id in guilds {
        db::servers::register_guild(&pool, *guild_id)
            .await
            .expect("register guild");
    }
    let state = api::build_state(Arc::new(pool.clone()), "test", test_config(bot_owners));
    (pool, state)
}

/// Registers a dashboard user + session and returns the cookie header value.
async fn cookie_for(pool: &SqlitePool, discord_id: i64, name: &str) -> String {
    let user_id = db::users::upsert_from_discord(pool, discord_id, name, None)
        .await
        .expect("user");
    let token = db::sessions::create(pool, user_id, None)
        .await
        .expect("session");
    format!("dlb_session={token}")
}

/// Assigns the seeded "Global Admin" role (id 1) for a guild.
async fn grant_guild_admin(pool: &SqlitePool, discord_id: i64, guild_id: i64) {
    let user_id = db::users::get_by_discord_id(pool, discord_id)
        .await
        .expect("find user")
        .map(|u| u.id)
        .expect("user exists");
    db::rbac::assign_role(pool, user_id, 1, guild_id)
        .await
        .expect("assign admin");
}

/// Assigns a custom per-guild role with the given permissions.
async fn grant_permissions(pool: &SqlitePool, discord_id: i64, guild_id: i64, perms: &[&str]) {
    let user_id = db::users::get_by_discord_id(pool, discord_id)
        .await
        .expect("find user")
        .map(|u| u.id)
        .expect("user exists");
    let role_id = db::rbac::create_role(pool, Some(guild_id), "Custom", None)
        .await
        .expect("create role");
    let perms: Vec<String> = perms.iter().map(|p| (*p).to_string()).collect();
    db::rbac::set_role_permissions(pool, role_id, &perms)
        .await
        .expect("set perms");
    db::rbac::assign_role(pool, user_id, role_id, guild_id)
        .await
        .expect("assign role");
}

fn request(
    method: &str,
    uri: &str,
    cookie: Option<&str>,
    body: Option<serde_json::Value>,
) -> Request<Body> {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    match body {
        Some(json) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json.to_string()))
            .expect("request"),
        None => builder.body(Body::empty()).expect("request"),
    }
}

/// Deserializes a JSON response body.
async fn json_of(response: axum::response::Response) -> serde_json::Value {
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .expect("body");
    serde_json::from_slice(&bytes).expect("json body")
}

async fn unauthenticated_requests_and_unknown_routes_impl() {
    let (_pool, state) = test_state(&[], &[1]).await;
    let app = api::router(state);

    // Probes are public.
    let resp = app
        .clone()
        .oneshot(request("GET", "/healthz", None, None))
        .await
        .expect("healthz");
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(json_of(resp).await["status"], "ok");

    let resp = app
        .clone()
        .oneshot(request("GET", "/api/v1/health", None, None))
        .await
        .expect("api health");
    assert_eq!(resp.status(), StatusCode::OK);
    let body = json_of(resp).await;
    assert_eq!(body["database"], "ok");
    assert_eq!(body["version"], "test");

    // Protected routes reject missing/garbage sessions with 401.
    for path in ["/api/v1/auth/me", "/api/v1/moderation/rules?guild_id=1"] {
        let resp = app
            .clone()
            .oneshot(request("GET", path, None, None))
            .await
            .expect("unauthenticated");
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "{path}");
    }
    let resp = app
        .clone()
        .oneshot(request(
            "GET",
            "/api/v1/auth/me",
            Some("dlb_session=bogus"),
            None,
        ))
        .await
        .expect("bogus session");
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    // Unknown API routes hit the 404 fallback.
    let resp = app
        .oneshot(request("GET", "/api/v1/does-not-exist", None, None))
        .await
        .expect("404");
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    assert_eq!(json_of(resp).await["error"], "not found");
}

#[test]
fn unauthenticated_requests_and_unknown_routes() {
    run_test(unauthenticated_requests_and_unknown_routes_impl());
}

async fn automod_rule_lifecycle_and_isolation_impl() {
    let (pool, state) = test_state(&[], &[1, 2]).await;
    let app = api::router(state);

    let admin_cookie = cookie_for(&pool, 1000, "admin").await;
    grant_guild_admin(&pool, 1000, 1).await;
    // A user with view+manage rights in guild 1 only.
    let mod_cookie = cookie_for(&pool, 2000, "mod").await;
    grant_permissions(&pool, 2000, 1, &["moderation.view", "moderation.manage"]).await;
    // View-only user in guild 1.
    let viewer_cookie = cookie_for(&pool, 3000, "viewer").await;
    grant_permissions(&pool, 3000, 1, &["moderation.view"]).await;

    // Empty list for the admin.
    let resp = app
        .clone()
        .oneshot(request(
            "GET",
            "/api/v1/moderation/rules?guild_id=1",
            Some(&admin_cookie),
            None,
        ))
        .await
        .expect("list");
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        json_of(resp).await["rules"]
            .as_array()
            .expect("array")
            .len(),
        0
    );

    // View-only user may read but not write.
    let resp = app
        .clone()
        .oneshot(request(
            "GET",
            "/api/v1/moderation/rules?guild_id=1",
            Some(&viewer_cookie),
            None,
        ))
        .await
        .expect("list viewer");
    assert_eq!(resp.status(), StatusCode::OK);
    let resp = app
        .clone()
        .oneshot(request(
            "POST",
            "/api/v1/moderation/rules",
            Some(&viewer_cookie),
            Some(serde_json::json!({
                "guild_id": 1, "rule_type": "word", "words": ["foo"]
            })),
        ))
        .await
        .expect("create viewer");
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // Validation: bad rule_type, bad action, missing words, bad threshold.
    for body in [
        serde_json::json!({"guild_id": 1, "rule_type": "regex", "words": ["x"]}),
        serde_json::json!({"guild_id": 1, "rule_type": "word", "action": "yeet", "words": ["x"]}),
        serde_json::json!({"guild_id": 1, "rule_type": "word", "words": []}),
        serde_json::json!({"guild_id": 1, "rule_type": "word", "threshold": 0, "words": ["x"]}),
    ] {
        let resp = app
            .clone()
            .oneshot(request(
                "POST",
                "/api/v1/moderation/rules",
                Some(&mod_cookie),
                Some(body),
            ))
            .await
            .expect("invalid create");
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    // Valid creation (defaults: threshold 1, window 60s, action warn).
    let resp = app
        .clone()
        .oneshot(request(
            "POST",
            "/api/v1/moderation/rules",
            Some(&mod_cookie),
            Some(serde_json::json!({
                "guild_id": 1, "rule_type": "word", "words": ["foo", "bar"], "action": "timeout"
            })),
        ))
        .await
        .expect("create");
    assert_eq!(resp.status(), StatusCode::CREATED);
    let rule_id = json_of(resp).await["rule_id"].as_i64().expect("rule id");

    // Invite rule without words is fine.
    let resp = app
        .clone()
        .oneshot(request(
            "POST",
            "/api/v1/moderation/rules",
            Some(&mod_cookie),
            Some(serde_json::json!({"guild_id": 1, "rule_type": "invite"})),
        ))
        .await
        .expect("create invite");
    assert_eq!(resp.status(), StatusCode::CREATED);

    // Listing shows both rules with parsed config.
    let resp = app
        .clone()
        .oneshot(request(
            "GET",
            "/api/v1/moderation/rules?guild_id=1",
            Some(&admin_cookie),
            None,
        ))
        .await
        .expect("list");
    let rules = json_of(resp).await["rules"]
        .as_array()
        .expect("rules")
        .clone();
    assert_eq!(rules.len(), 2);
    assert_eq!(rules[0]["threshold"], 1);
    assert_eq!(rules[0]["window_s"], 60);
    assert_eq!(rules[0]["action"], "timeout");
    assert_eq!(
        rules[0]["config"]["words"],
        serde_json::json!(["foo", "bar"])
    );
    assert_eq!(rules[1]["rule_type"], "invite");
    assert_eq!(rules[1]["enabled"], true);

    // Cross-guild isolation: guild 2 sees nothing and cannot delete guild 1's rules.
    let resp = app
        .clone()
        .oneshot(request(
            "GET",
            "/api/v1/moderation/rules?guild_id=2",
            Some(&admin_cookie),
            None,
        ))
        .await
        .expect("list guild 2");
    assert_eq!(
        json_of(resp).await["rules"]
            .as_array()
            .expect("array")
            .len(),
        0
    );
    let resp = app
        .clone()
        .oneshot(request(
            "DELETE",
            &format!("/api/v1/moderation/rules?guild_id=2&rule_id={rule_id}"),
            Some(&admin_cookie),
            None,
        ))
        .await
        .expect("cross-guild delete");
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    // Delete works within the right guild; repeat delete is 404.
    let resp = app
        .clone()
        .oneshot(request(
            "DELETE",
            &format!("/api/v1/moderation/rules?guild_id=1&rule_id={rule_id}"),
            Some(&mod_cookie),
            None,
        ))
        .await
        .expect("delete");
    assert_eq!(resp.status(), StatusCode::OK);
    let resp = app
        .clone()
        .oneshot(request(
            "DELETE",
            &format!("/api/v1/moderation/rules?guild_id=1&rule_id={rule_id}"),
            Some(&mod_cookie),
            None,
        ))
        .await
        .expect("delete again");
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    // Deleting an unknown id is also 404.
    let resp = app
        .oneshot(request(
            "DELETE",
            "/api/v1/moderation/rules?guild_id=1&rule_id=999999",
            Some(&mod_cookie),
            None,
        ))
        .await
        .expect("delete unknown");
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

#[test]
fn automod_rule_lifecycle_and_isolation() {
    run_test(automod_rule_lifecycle_and_isolation_impl());
}

async fn bot_owner_bypasses_permission_gates_impl() {
    let (pool, state) = test_state(&[9999], &[1]).await;
    let app = api::router(state);

    // Bot owner without any assigned roles still passes every gate.
    let owner_cookie = cookie_for(&pool, 9999, "owner").await;
    let resp = app
        .clone()
        .oneshot(request(
            "GET",
            "/api/v1/moderation/rules?guild_id=1",
            Some(&owner_cookie),
            None,
        ))
        .await
        .expect("owner list");
    assert_eq!(resp.status(), StatusCode::OK);
    let resp = app
        .clone()
        .oneshot(request(
            "POST",
            "/api/v1/moderation/rules",
            Some(&owner_cookie),
            Some(serde_json::json!({"guild_id": 1, "rule_type": "invite"})),
        ))
        .await
        .expect("owner create");
    assert_eq!(resp.status(), StatusCode::CREATED);

    // The bot-owner-only role endpoint works for the owner...
    let resp = app
        .clone()
        .oneshot(request(
            "POST",
            "/api/v1/roles",
            Some(&owner_cookie),
            Some(serde_json::json!({"guild_id": 1, "name": "Owner Role", "permissions": ["tickets.view"]})),
        ))
        .await
        .expect("owner create role");
    assert_eq!(resp.status(), StatusCode::CREATED);

    // ...but a regular admin user is rejected (users.manage requires bot owner).
    let admin_cookie = cookie_for(&pool, 1000, "admin").await;
    grant_guild_admin(&pool, 1000, 1).await;
    let resp = app
        .oneshot(request(
            "POST",
            "/api/v1/roles",
            Some(&admin_cookie),
            Some(serde_json::json!({"guild_id": 1, "name": "Nope", "permissions": []})),
        ))
        .await
        .expect("admin create role");
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
}

#[test]
fn bot_owner_bypasses_permission_gates() {
    run_test(bot_owner_bypasses_permission_gates_impl());
}
