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

async fn session_lifecycle_users_and_permissions_impl() {
    let (pool, state) = test_state(&[9999], &[1]).await;
    let app = api::router(state);

    let cookie = cookie_for(&pool, 1000, "alice").await;

    // /auth/me returns the profile plus the visible guild list.
    let resp = app
        .clone()
        .oneshot(request("GET", "/api/v1/auth/me", Some(&cookie), None))
        .await
        .expect("me");
    assert_eq!(resp.status(), StatusCode::OK);
    let body = json_of(resp).await;
    assert_eq!(body["username"], "alice");
    assert_eq!(body["is_bot_owner"], false);
    assert_eq!(body["guilds"].as_array().expect("guilds").len(), 1);

    // /auth/permissions reflects assigned roles.
    grant_permissions(&pool, 1000, 1, &["tickets.view", "security.view"]).await;
    let resp = app
        .clone()
        .oneshot(request(
            "GET",
            "/api/v1/auth/permissions?guild_id=1",
            Some(&cookie),
            None,
        ))
        .await
        .expect("permissions");
    assert_eq!(resp.status(), StatusCode::OK);
    let perms = json_of(resp).await["permissions"]
        .as_array()
        .expect("perms")
        .clone();
    assert!(perms.contains(&serde_json::json!("tickets.view")));
    assert!(perms.contains(&serde_json::json!("security.view")));

    // /users requires users.manage: plain user 403, bot owner 200.
    let resp = app
        .clone()
        .oneshot(request(
            "GET",
            "/api/v1/users?guild_id=1",
            Some(&cookie),
            None,
        ))
        .await
        .expect("users forbidden");
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let owner_cookie = cookie_for(&pool, 9999, "owner").await;
    let resp = app
        .clone()
        .oneshot(request(
            "GET",
            "/api/v1/users?guild_id=1",
            Some(&owner_cookie),
            None,
        ))
        .await
        .expect("users owner");
    assert_eq!(resp.status(), StatusCode::OK);
    let users = json_of(resp).await["users"]
        .as_array()
        .expect("users")
        .clone();
    assert!(users.iter().any(|u| u["username"] == "alice"));

    // Logout revokes the session: the same cookie stops working.
    let resp = app
        .clone()
        .oneshot(request("POST", "/api/v1/auth/logout", Some(&cookie), None))
        .await
        .expect("logout");
    assert_eq!(resp.status(), StatusCode::OK);
    let resp = app
        .oneshot(request("GET", "/api/v1/auth/me", Some(&cookie), None))
        .await
        .expect("me after logout");
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[test]
fn session_lifecycle_users_and_permissions() {
    run_test(session_lifecycle_users_and_permissions_impl());
}

async fn server_approve_maintenance_disable_impl() {
    let (pool, state) = test_state(&[9999], &[1]).await;
    let app = api::router(state);

    let owner_cookie = cookie_for(&pool, 9999, "owner").await;
    let mod_cookie = cookie_for(&pool, 2000, "mod").await;
    grant_permissions(&pool, 2000, 1, &["server.manage"]).await;

    // Only the bot owner may approve/disable; a plain user gets 403.
    let resp = app
        .clone()
        .oneshot(request(
            "POST",
            "/api/v1/servers/approve?guild_id=1",
            Some(&mod_cookie),
            None,
        ))
        .await
        .expect("approve forbidden");
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    let resp = app
        .clone()
        .oneshot(request(
            "POST",
            "/api/v1/servers/approve?guild_id=1",
            Some(&owner_cookie),
            None,
        ))
        .await
        .expect("approve");
    assert_eq!(resp.status(), StatusCode::OK);

    // The guild now shows as enabled.
    let resp = app
        .clone()
        .oneshot(request("GET", "/api/v1/servers", Some(&owner_cookie), None))
        .await
        .expect("list");
    let servers = json_of(resp).await["servers"]
        .as_array()
        .expect("servers")
        .clone();
    assert_eq!(servers.len(), 1);
    // Guild ids are serialized as strings (snowflake-safe).
    assert_eq!(servers[0]["guild_id"], serde_json::json!("1"));
    assert_eq!(servers[0]["enabled"], true);

    // server.manage toggles maintenance mode (true, then back to false).
    let resp = app
        .clone()
        .oneshot(request(
            "POST",
            "/api/v1/servers/maintenance?guild_id=1",
            Some(&mod_cookie),
            None,
        ))
        .await
        .expect("maintenance on");
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(json_of(resp).await["maintenance_mode"], true);
    let resp = app
        .clone()
        .oneshot(request(
            "POST",
            "/api/v1/servers/maintenance?guild_id=1",
            Some(&mod_cookie),
            None,
        ))
        .await
        .expect("maintenance off");
    assert_eq!(json_of(resp).await["maintenance_mode"], false);

    // Owner disables the guild again.
    let resp = app
        .oneshot(request(
            "POST",
            "/api/v1/servers/disable?guild_id=1",
            Some(&owner_cookie),
            None,
        ))
        .await
        .expect("disable");
    assert_eq!(resp.status(), StatusCode::OK);
}

#[test]
fn server_approve_maintenance_disable() {
    run_test(server_approve_maintenance_disable_impl());
}

async fn moderation_config_roundtrip_impl() {
    let (_pool, state) = test_state(&[], &[1]).await;
    let app = api::router(state);

    let mod_cookie = cookie_for(&_pool, 2000, "mod").await;
    grant_permissions(&_pool, 2000, 1, &["moderation.view", "moderation.manage"]).await;
    let viewer_cookie = cookie_for(&_pool, 3000, "viewer").await;
    grant_permissions(&_pool, 3000, 1, &["moderation.view"]).await;

    // Defaults exist even before any update.
    let resp = app
        .clone()
        .oneshot(request(
            "GET",
            "/api/v1/moderation/config?guild_id=1",
            Some(&viewer_cookie),
            None,
        ))
        .await
        .expect("get config");
    assert_eq!(resp.status(), StatusCode::OK);
    let body = json_of(resp).await;
    assert!(body["antispam_enabled"].is_boolean());
    assert!(body["autoaction"].is_string());

    // View-only users may not write.
    let resp = app
        .clone()
        .oneshot(request(
            "PUT",
            "/api/v1/moderation/config",
            Some(&viewer_cookie),
            Some(serde_json::json!({"guild_id": 1, "antispam_max_msgs": 99})),
        ))
        .await
        .expect("put viewer");
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // Managers can update; the values round-trip.
    let resp = app
        .clone()
        .oneshot(request(
            "PUT",
            "/api/v1/moderation/config",
            Some(&mod_cookie),
            Some(serde_json::json!({
                "guild_id": 1,
                "antispam_enabled": true,
                "antispam_max_msgs": 7,
                "antispam_interval_s": 30,
                "antiraid_enabled": true,
                "min_account_age_days": 3,
                "max_joins_per_hour": 5,
                "link_whitelist": "[\"example.com\"]",
                "autoaction": "timeout",
            })),
        ))
        .await
        .expect("put config");
    assert_eq!(resp.status(), StatusCode::OK);

    let resp = app
        .oneshot(request(
            "GET",
            "/api/v1/moderation/config?guild_id=1",
            Some(&mod_cookie),
            None,
        ))
        .await
        .expect("get updated");
    let body = json_of(resp).await;
    assert_eq!(body["antispam_enabled"], true);
    assert_eq!(body["antispam_max_msgs"], 7);
    assert_eq!(body["antispam_interval_s"], 30);
    assert_eq!(body["antiraid_enabled"], true);
    assert_eq!(body["min_account_age_days"], 3);
    assert_eq!(body["max_joins_per_hour"], 5);
    assert_eq!(body["link_whitelist"], "[\"example.com\"]");
    assert_eq!(body["autoaction"], "timeout");
}

#[test]
fn moderation_config_roundtrip() {
    run_test(moderation_config_roundtrip_impl());
}

/// Snowflake ids must survive the JSON round-trip intact.
///
/// Discord guild ids exceed JavaScript's `Number.MAX_SAFE_INTEGER`; when the
/// API serialized them as JSON numbers the dashboard silently rounded them
/// (…243532 → …243500) and every guild-scoped write then failed with an
/// SQLite FOREIGN KEY violation. Responses therefore emit guild ids as
/// strings, and request bodies accept both strings and numbers.
async fn snowflake_id_precision_impl() {
    // A realistic snowflake, far above 2^53-1.
    let guild_id: i64 = 1_389_327_630_859_243_532;
    let (_pool, state) = test_state(&[4000], &[guild_id]).await;
    let app = api::router(state);

    // Bot owner: sees all guilds and bypasses permission gates.
    let cookie = cookie_for(&_pool, 4000, "owner").await;

    // /auth/me and /servers must echo the guild id as a string.
    let resp = app
        .clone()
        .oneshot(request("GET", "/api/v1/auth/me", Some(&cookie), None))
        .await
        .expect("me");
    assert_eq!(resp.status(), StatusCode::OK);
    let body = json_of(resp).await;
    assert_eq!(
        body["guilds"][0]["guild_id"],
        serde_json::json!(guild_id.to_string()),
        "auth/me must serialize guild ids as strings"
    );

    let resp = app
        .clone()
        .oneshot(request("GET", "/api/v1/servers", Some(&cookie), None))
        .await
        .expect("servers");
    assert_eq!(resp.status(), StatusCode::OK);
    let body = json_of(resp).await;
    assert_eq!(
        body["servers"][0]["guild_id"],
        serde_json::json!(guild_id.to_string()),
        "servers list must serialize guild ids as strings"
    );

    // Config GET with the exact id passes the foreign key.
    let resp = app
        .clone()
        .oneshot(request(
            "GET",
            &format!("/api/v1/moderation/config?guild_id={guild_id}"),
            Some(&cookie),
            None,
        ))
        .await
        .expect("config get");
    assert_eq!(resp.status(), StatusCode::OK);

    // PUT bodies may carry the id as a string (dashboard) …
    let resp = app
        .clone()
        .oneshot(request(
            "PUT",
            "/api/v1/moderation/config",
            Some(&cookie),
            Some(serde_json::json!({
                "guild_id": guild_id.to_string(),
                "antispam_max_msgs": 11,
            })),
        ))
        .await
        .expect("put string id");
    assert_eq!(resp.status(), StatusCode::OK);

    // … and as a number (plain API clients).
    let resp = app
        .clone()
        .oneshot(request(
            "PUT",
            "/api/v1/moderation/config",
            Some(&cookie),
            Some(serde_json::json!({
                "guild_id": guild_id,
                "antispam_max_msgs": 12,
            })),
        ))
        .await
        .expect("put number id");
    assert_eq!(resp.status(), StatusCode::OK);

    let resp = app
        .oneshot(request(
            "GET",
            &format!("/api/v1/moderation/config?guild_id={guild_id}"),
            Some(&cookie),
            None,
        ))
        .await
        .expect("config final");
    let body = json_of(resp).await;
    assert_eq!(body["antispam_max_msgs"], 12);
}

#[test]
fn snowflake_id_precision() {
    run_test(snowflake_id_precision_impl());
}

async fn ticket_detail_status_note_impl() {
    let (pool, state) = test_state(&[], &[1]).await;
    let app = api::router(state);

    let manager_cookie = cookie_for(&pool, 2000, "manager").await;
    grant_permissions(&pool, 2000, 1, &["tickets.view", "tickets.manage"]).await;
    let viewer_cookie = cookie_for(&pool, 3000, "viewer").await;
    grant_permissions(&pool, 3000, 1, &["tickets.view"]).await;

    // Seed a category + ticket directly in the DB.
    let category_id = db::tickets::create_category(&pool, 1, "Support", 500, None, None, None)
        .await
        .expect("category");
    let (ticket_id, number) =
        db::tickets::create_ticket(&pool, 1, category_id, 501, 4000, "Login broken", "high")
            .await
            .expect("ticket");
    assert_eq!(number, 1);

    // List shows the ticket with the expected shape.
    let resp = app
        .clone()
        .oneshot(request(
            "GET",
            "/api/v1/tickets?guild_id=1",
            Some(&viewer_cookie),
            None,
        ))
        .await
        .expect("list");
    assert_eq!(resp.status(), StatusCode::OK);
    let tickets = json_of(resp).await["tickets"]
        .as_array()
        .expect("tickets")
        .clone();
    assert_eq!(tickets.len(), 1);
    assert_eq!(tickets[0]["id"], ticket_id);
    assert_eq!(tickets[0]["creator_id"], 4000);
    assert_eq!(tickets[0]["status"], "open");

    // Detail includes notes (initially empty).
    let resp = app
        .clone()
        .oneshot(request(
            "GET",
            &format!("/api/v1/tickets/detail?ticket_id={ticket_id}"),
            Some(&viewer_cookie),
            None,
        ))
        .await
        .expect("detail");
    assert_eq!(resp.status(), StatusCode::OK);
    let detail = json_of(resp).await;
    assert_eq!(detail["subject"], "Login broken");
    assert_eq!(detail["notes"].as_array().expect("notes").len(), 0);

    // View-only users may not mutate.
    let resp = app
        .clone()
        .oneshot(request(
            "POST",
            "/api/v1/tickets/note",
            Some(&viewer_cookie),
            Some(serde_json::json!({"ticket_id": ticket_id, "content": "nope"})),
        ))
        .await
        .expect("note viewer");
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // Managers add a note and close the ticket.
    let resp = app
        .clone()
        .oneshot(request(
            "POST",
            "/api/v1/tickets/note",
            Some(&manager_cookie),
            Some(serde_json::json!({"ticket_id": ticket_id, "content": "looking into it"})),
        ))
        .await
        .expect("note");
    assert_eq!(resp.status(), StatusCode::CREATED);
    let resp = app
        .clone()
        .oneshot(request(
            "POST",
            "/api/v1/tickets/status",
            Some(&manager_cookie),
            Some(serde_json::json!({"ticket_id": ticket_id, "status": "closed"})),
        ))
        .await
        .expect("close");
    assert_eq!(resp.status(), StatusCode::OK);

    // Detail reflects both changes; invalid statuses are rejected.
    let resp = app
        .clone()
        .oneshot(request(
            "GET",
            &format!("/api/v1/tickets/detail?ticket_id={ticket_id}"),
            Some(&manager_cookie),
            None,
        ))
        .await
        .expect("detail after");
    let detail = json_of(resp).await;
    assert_eq!(detail["status"], "closed");
    let notes = detail["notes"].as_array().expect("notes").clone();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0]["content"], "looking into it");
    // Note: an invalid status currently surfaces as 500 because the handler
    // uses AppError::Config, which maps to INTERNAL_SERVER_ERROR.
    let resp = app
        .oneshot(request(
            "POST",
            "/api/v1/tickets/status",
            Some(&manager_cookie),
            Some(serde_json::json!({"ticket_id": ticket_id, "status": "bogus"})),
        ))
        .await
        .expect("bad status");
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
}

#[test]
fn ticket_detail_status_note() {
    run_test(ticket_detail_status_note_impl());
}

async fn security_lockdown_whitelist_impl() {
    let (pool, state) = test_state(&[], &[1]).await;
    let app = api::router(state);

    let sec_cookie = cookie_for(&pool, 2000, "sec").await;
    grant_permissions(&pool, 2000, 1, &["security.view", "security.manage"]).await;
    let viewer_cookie = cookie_for(&pool, 3000, "viewer").await;
    grant_permissions(&pool, 3000, 1, &["security.view"]).await;

    // Lockdown toggle shows up in the status.
    let resp = app
        .clone()
        .oneshot(request(
            "POST",
            "/api/v1/security/lockdown",
            Some(&sec_cookie),
            Some(serde_json::json!({"guild_id": 1, "locked": true, "reason": "raid"})),
        ))
        .await
        .expect("lock");
    assert_eq!(resp.status(), StatusCode::OK);
    let resp = app
        .clone()
        .oneshot(request(
            "GET",
            "/api/v1/security/status?guild_id=1",
            Some(&viewer_cookie),
            None,
        ))
        .await
        .expect("status");
    let body = json_of(resp).await;
    assert_eq!(body["locked"], true);
    assert_eq!(body["reason"], "raid");

    // Whitelist add/remove round-trips through the plain id array.
    let resp = app
        .clone()
        .oneshot(request(
            "POST",
            "/api/v1/security/whitelist",
            Some(&sec_cookie),
            Some(serde_json::json!({"guild_id": 1, "user_id": 555})),
        ))
        .await
        .expect("whitelist add");
    assert_eq!(resp.status(), StatusCode::OK);
    let resp = app
        .clone()
        .oneshot(request(
            "GET",
            "/api/v1/security/status?guild_id=1",
            Some(&sec_cookie),
            None,
        ))
        .await
        .expect("status 2");
    let whitelist = json_of(resp).await["whitelist"]
        .as_array()
        .expect("whitelist")
        .clone();
    // Whitelist snowflakes are serialized as strings.
    assert!(whitelist.contains(&serde_json::json!("555")));
    let resp = app
        .clone()
        .oneshot(request(
            "POST",
            "/api/v1/security/whitelist/remove",
            Some(&sec_cookie),
            Some(serde_json::json!({"guild_id": 1, "user_id": 555})),
        ))
        .await
        .expect("whitelist remove");
    assert_eq!(resp.status(), StatusCode::OK);

    // View-only users may not lock.
    let resp = app
        .clone()
        .oneshot(request(
            "POST",
            "/api/v1/security/lockdown",
            Some(&viewer_cookie),
            Some(serde_json::json!({"guild_id": 1, "locked": false})),
        ))
        .await
        .expect("lock viewer");
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // The event feed contains the lockdown event.
    let resp = app
        .oneshot(request(
            "GET",
            "/api/v1/security/events?guild_id=1",
            Some(&sec_cookie),
            None,
        ))
        .await
        .expect("events");
    let events = json_of(resp).await["events"]
        .as_array()
        .expect("events")
        .clone();
    assert!(events.iter().any(|e| e["event_type"] == "lockdown_start"));
}

#[test]
fn security_lockdown_whitelist() {
    run_test(security_lockdown_whitelist_impl());
}

async fn system_routes_gated_to_bot_owner_impl() {
    let (pool, state) = test_state(&[9999], &[1]).await;
    let app = api::router(state);

    let user_cookie = cookie_for(&pool, 1000, "alice").await;
    let owner_cookie = cookie_for(&pool, 9999, "owner").await;

    // All system endpoints are bot-owner-only.
    for path in [
        "/api/v1/system/uptime",
        "/api/v1/system/metrics",
        "/api/v1/system/apikeys",
        "/api/v1/system/notifications",
    ] {
        let resp = app
            .clone()
            .oneshot(request("GET", path, Some(&user_cookie), None))
            .await
            .expect("forbidden");
        assert_eq!(resp.status(), StatusCode::FORBIDDEN, "{path}");
    }

    // Owner sees uptime and notifications.
    let resp = app
        .clone()
        .oneshot(request(
            "GET",
            "/api/v1/system/uptime",
            Some(&owner_cookie),
            None,
        ))
        .await
        .expect("uptime");
    assert_eq!(resp.status(), StatusCode::OK);
    let body = json_of(resp).await;
    assert!(body["human"].is_string());
    assert!(body["restarts"].is_number());
    let resp = app
        .clone()
        .oneshot(request(
            "GET",
            "/api/v1/system/notifications",
            Some(&owner_cookie),
            None,
        ))
        .await
        .expect("notifications");
    assert_eq!(
        json_of(resp).await["notifications"]
            .as_array()
            .expect("notifications")
            .len(),
        0
    );

    // API-key lifecycle: create → list → revoke.
    let resp = app
        .clone()
        .oneshot(request(
            "POST",
            "/api/v1/system/apikeys",
            Some(&owner_cookie),
            Some(serde_json::json!({"name": "ci", "scopes": ["read"], "guild_id": null})),
        ))
        .await
        .expect("create key");
    assert_eq!(resp.status(), StatusCode::CREATED);
    let created = json_of(resp).await;
    assert!(created["key"].as_str().expect("key").len() > 8);
    let key_id = created["id"].as_i64().expect("id");

    let resp = app
        .clone()
        .oneshot(request(
            "GET",
            "/api/v1/system/apikeys",
            Some(&owner_cookie),
            None,
        ))
        .await
        .expect("list keys");
    let keys = json_of(resp).await["keys"]
        .as_array()
        .expect("keys")
        .clone();
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0]["name"], "ci");
    assert_eq!(keys[0]["scopes"], serde_json::json!(["read"]));
    assert!(keys[0]["revoked_at"].is_null());

    let resp = app
        .oneshot(request(
            "POST",
            &format!("/api/v1/system/apikeys/revoke?id={key_id}"),
            Some(&owner_cookie),
            None,
        ))
        .await
        .expect("revoke");
    assert_eq!(resp.status(), StatusCode::OK);
}

#[test]
fn system_routes_gated_to_bot_owner() {
    run_test(system_routes_gated_to_bot_owner_impl());
}

async fn dashboard_static_files_served_impl() {
    let (_pool, state) = test_state(&[], &[]).await;
    let app = api::router(state);

    // The SPA entry point is served without authentication.
    let resp = app
        .clone()
        .oneshot(request("GET", "/dashboard/index.html", None, None))
        .await
        .expect("index");
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), 256 * 1024)
        .await
        .expect("body");
    let html = String::from_utf8(bytes.to_vec()).expect("utf8");
    assert!(html.contains("discordbot-lime Dashboard"));
    assert!(html.contains("id=\"login-screen\""));

    // So are the JS/CSS assets.
    for asset in [
        "/dashboard/app.js",
        "/dashboard/i18n.js",
        "/dashboard/app.css",
    ] {
        let resp = app
            .clone()
            .oneshot(request("GET", asset, None, None))
            .await
            .expect("asset");
        assert_eq!(resp.status(), StatusCode::OK, "{asset}");
    }

    // The bare host URL redirects to the dashboard instead of 404ing.
    let resp = app
        .clone()
        .oneshot(request("GET", "/", None, None))
        .await
        .expect("root");
    assert_eq!(resp.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        resp.headers()
            .get(axum::http::header::LOCATION)
            .map(|v| v.as_bytes()),
        Some(&b"/dashboard"[..])
    );
}

#[test]
fn dashboard_static_files_served() {
    run_test(dashboard_static_files_served_impl());
}
