//! HTTP API and dashboard server built on axum.
//!
//! Provides:
//! - Discord OAuth2 login + opaque session cookies
//! - RBAC (global roles + per-guild roles, bot-owner super-admins)
//! - Versioned REST resources under `/api/v1/*`
//! - Health/readiness probes

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Json;
use axum::{middleware, Router};
use serde_json::json;
use sqlx::SqlitePool;
use tower_http::cors::CorsLayer;
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::services::ServeDir;
use tracing::info;

use crate::auth::AuthUser;
use crate::state::app_state;

pub use crate::state::AppState;

mod auth;
mod routes;
mod state;

/// Builds the axum router with all routes.
///
/// Besides `/api/v1/*` this serves the static single-page dashboard under
/// `/dashboard` (see [`dashboard_dir`]); when no dashboard directory exists
/// the route stays unmounted and startup continues unaffected.
pub fn router(state: AppState) -> Router {
    // Error responses never leak internals; log instead.
    let api = Router::new()
        .route("/auth/login", get(auth::login))
        .route("/auth/callback", get(auth::callback))
        .route("/auth/logout", post(auth::logout))
        .route("/auth/me", get(auth::me))
        .route("/auth/permissions", get(routes::rbac::my_permissions))
        .route("/servers", get(routes::servers::list))
        .route("/servers/status", get(routes::servers::status))
        .route("/servers/approve", post(routes::servers::approve))
        .route("/servers/disable", post(routes::servers::disable))
        .route("/servers/maintenance", post(routes::servers::maintenance))
        .route("/users", get(routes::rbac::list_dashboard_users))
        .route(
            "/roles",
            get(routes::rbac::list_roles)
                .post(routes::rbac::create_role)
                .delete(routes::rbac::delete_role),
        )
        .route("/roles/assign", post(routes::rbac::assign))
        .route("/roles/unassign", post(routes::rbac::unassign))
        .route("/roles/users", get(routes::rbac::list_users))
        .route("/moderation/cases", get(routes::moderation::list_cases))
        .route("/moderation/warns", get(routes::moderation::list_warns))
        .route("/moderation/log", get(routes::moderation::audit_log))
        .route(
            "/moderation/config",
            get(routes::moderation::get_config).put(routes::moderation::put_config),
        )
        .route(
            "/moderation/rules",
            get(routes::moderation::list_rules)
                .post(routes::moderation::create_rule)
                .delete(routes::moderation::delete_rule),
        )
        .route("/tickets", get(routes::tickets::list))
        .route("/tickets/detail", get(routes::tickets::detail))
        .route("/tickets/status", post(routes::tickets::set_status))
        .route("/tickets/note", post(routes::tickets::add_note))
        .route("/tickets/categories", get(routes::tickets::list_categories))
        .route(
            "/tickets/escalations",
            get(routes::tickets::list_escalations),
        )
        .route("/tickets/stats", get(routes::tickets::stats))
        .route("/security/status", get(routes::security::status))
        .route("/security/lockdown", post(routes::security::set_lockdown))
        .route("/security/whitelist", post(routes::security::add_whitelist))
        .route(
            "/security/whitelist/remove",
            post(routes::security::remove_whitelist),
        )
        .route("/security/events", get(routes::security::events))
        .route(
            "/community/xp",
            get(routes::community::xp).put(routes::community::put_xp),
        )
        .route("/community/modules", get(routes::community::modules))
        .route("/system/metrics", get(routes::system::metrics))
        .route("/system/uptime", get(routes::system::uptime))
        .route(
            "/system/apikeys",
            get(routes::system::list_api_keys).post(routes::system::create_api_key),
        )
        .route(
            "/system/apikeys/revoke",
            post(routes::system::revoke_api_key),
        )
        .route("/system/backup", post(routes::system::backup))
        .route("/system/notifications", get(routes::system::notifications))
        .fallback(|| async { (StatusCode::NOT_FOUND, Json(json!({ "error": "not found" }))) });

    // Static dashboard (single-page app) layered outside the `/api/v1` nest.
    let mut app = Router::new()
        .route("/healthz", get(healthz))
        .route("/api/v1/health", get(api_health))
        // Convenience: the bare host URL lands on the dashboard, not a 404.
        .route("/", get(root_redirect))
        .nest("/api/v1", api)
        .layer(RequestBodyLimitLayer::new(64 * 1024))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            security_headers,
        ))
        // LAN-only deployment; CORS stays permissive for the local dashboard.
        .layer(CorsLayer::permissive());

    match dashboard_dir() {
        Some(dir) => {
            info!(dir = %dir.display(), "serving static dashboard");
            app = app.nest_service("/dashboard", ServeDir::new(dir));
        }
        None => {
            info!("no dashboard directory found; /dashboard is disabled");
        }
    }

    app.with_state(state)
}

/// Resolves the dashboard asset directory.
///
/// Resolution order:
/// 1. `DASHBOARD_DIR` environment variable (useful for deployments where the
///    working directory differs from the source checkout),
/// 2. `dashboard/` at the workspace root (repo checkout layout: the manifest
///    lives in `crates/api`, so the frontend is two levels up).
///
/// Returns `None` when neither location exists, so a missing frontend never
/// breaks API-only deployments.
fn dashboard_dir() -> Option<std::path::PathBuf> {
    if let Ok(dir) = std::env::var("DASHBOARD_DIR") {
        let path = std::path::PathBuf::from(dir);
        if path.is_dir() {
            return Some(path);
        }
    }
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../dashboard");
    path.is_dir().then_some(path)
}

/// Adds security headers (XSS/clickjacking hardening) to every response.
async fn security_headers(
    State(state): State<AppState>,
    request: axum::http::Request<axum::body::Body>,
    next: middleware::Next,
) -> Response {
    use axum::http::HeaderValue;
    let _ = state;
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    headers.insert("x-frame-options", HeaderValue::from_static("DENY"));
    headers.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    headers.insert(
        "content-security-policy",
        HeaderValue::from_static(
            "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
             img-src 'self' https://cdn.discordapp.com",
        ),
    );
    response
}

/// Liveness probe: process is up.
async fn healthz() -> impl IntoResponse {
    (StatusCode::OK, Json(json!({ "status": "ok" })))
}

/// Redirects the bare host URL to the dashboard (which lives under `/dashboard`).
async fn root_redirect() -> impl IntoResponse {
    (
        StatusCode::SEE_OTHER,
        [(axum::http::header::LOCATION, "/dashboard")],
    )
}

/// Readiness probe: process is up AND the database answers.
async fn api_health(State(state): State<AppState>) -> impl IntoResponse {
    match db::ping(&state.pool).await {
        Ok(()) => (
            StatusCode::OK,
            Json(json!({ "status": "ok", "database": "ok", "version": state.version })),
        ),
        Err(_) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "status": "degraded", "database": "unreachable" })),
        ),
    }
}

/// Re-exported for the server binary.
pub fn build_state(
    pool: Arc<SqlitePool>,
    version: impl Into<String>,
    config: shared::config::Config,
) -> AppState {
    app_state(pool, version, config)
}

/// Ensures `AuthUser` is used so dead-code warnings stay off.
#[allow(dead_code)]
fn _assert_send(user: AuthUser) -> AuthUser {
    user
}
