//! Discord OAuth2 login, session cookies, and RBAC extraction.

use axum::extract::{FromRequestParts, State};
use axum::http::header::{HeaderMap, SET_COOKIE};
use axum::http::request::Parts;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use axum::Json;
use secrecy::ExposeSecret;
use serde::Deserialize;
use serde_json::json;
use tracing::{info, warn};

use crate::state::AppState;
use shared::error::{AppError, Result};

/// Cookie name carrying the session token.
pub const SESSION_COOKIE: &str = "dlb_session";
/// Session lifetime in seconds (matches `db::sessions`).
const SESSION_MAX_AGE: i64 = 24 * 3600;

/// The authenticated dashboard user attached to a request.
#[derive(Debug, Clone)]
pub struct AuthUser {
    /// Internal dashboard user id.
    pub user_id: i64,
    /// Discord snowflake.
    pub discord_user_id: i64,
    /// Discord username.
    pub username: String,
    /// True for ids listed in `BOT_OWNER_IDS` (global super-admins).
    pub is_bot_owner: bool,
}

impl AuthUser {
    /// Checks a single permission; bot owners bypass all checks.
    #[must_use]
    pub fn has(&self, permission: &str, granted: &[String]) -> bool {
        self.is_bot_owner || granted.iter().any(|k| k == permission)
    }
}

/// Query params for guild-scoped routes.
#[derive(Debug, Deserialize)]
pub struct GuildQuery {
    /// Target guild id.
    pub guild_id: i64,
}

/// Extracts the session user from the cookie; 401 when missing/invalid.
impl FromRequestParts<AppState> for AuthUser {
    type Rejection = (StatusCode, Json<serde_json::Value>);

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> std::result::Result<Self, Self::Rejection> {
        let token = match read_session_cookie(&parts.headers) {
            Some(t) => t,
            None => return Err(unauthorized()),
        };
        let session = db::sessions::validate(&state.pool, &token)
            .await
            .map_err(|_| unauthorized())?;
        let Some(session) = session else {
            return Err(unauthorized());
        };
        Ok(AuthUser {
            user_id: session.user_id,
            discord_user_id: session.discord_user_id,
            username: session.username,
            is_bot_owner: state.config.is_bot_owner(session.discord_user_id as u64),
        })
    }
}

fn unauthorized() -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({ "error": "authentication required" })),
    )
}

/// Reads the session token from the Cookie header.
fn read_session_cookie(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(axum::http::header::COOKIE)?.to_str().ok()?;
    for pair in raw.split(';') {
        let mut it = pair.splitn(2, '=');
        if let (Some(name), Some(val)) = (it.next(), it.next()) {
            if name.trim() == SESSION_COOKIE && !val.trim().is_empty() {
                return Some(val.trim().to_string());
            }
        }
    }
    None
}

/// Builds the Set-Cookie header value for a session.
fn session_cookie(token: &str, max_age: i64) -> String {
    format!("{SESSION_COOKIE}={token}; Path=/; Max-Age={max_age}; HttpOnly; SameSite=Lax")
}

/// OAuth2 token endpoint response (subset).
#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: String,
}

/// Discord user object (subset).
#[derive(Debug, Deserialize)]
struct DiscordUser {
    id: String,
    username: String,
    avatar: Option<String>,
}

/// GET /api/v1/auth/login — redirects to Discord's authorize page.
pub async fn login(State(state): State<AppState>) -> Response {
    let Some(client_id) = state.config.oauth2_client_id.clone() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "OAuth2 is not configured (OAUTH2_CLIENT_ID missing)" })),
        )
            .into_response();
    };
    let csrf = match shared::crypto::random_token(16) {
        Ok(t) => t,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "could not generate state" })),
            )
                .into_response();
        }
    };
    let cookie = format!("dlb_oauth_state={csrf}; Path=/; Max-Age=600; HttpOnly; SameSite=Lax");
    let url = format!(
        "https://discord.com/oauth2/authorize?client_id={client_id}&scope=identify&response_type=code&state={csrf}&redirect_uri={}",
        urlencoding(&state.config.oauth2_redirect_uri)
    );
    ([(SET_COOKIE, cookie)], Redirect::to(&url)).into_response()
}

/// GET /api/v1/auth/callback — exchanges the code and creates a session.
pub async fn callback(
    State(state): State<AppState>,
    axum::extract::RawQuery(query): axum::extract::RawQuery,
    headers: HeaderMap,
) -> Response {
    let params: std::collections::HashMap<String, String> = query
        .unwrap_or_default()
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(k, v)| (k.to_string(), urldecode(v)))
        .collect();

    // CSRF state check against the cookie set at /login.
    let state_cookie = headers
        .get(axum::http::header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            v.split(';')
                .filter_map(|p| p.split_once('='))
                .find(|(k, _)| k.trim() == "dlb_oauth_state")
                .map(|(_, val)| val.trim().to_string())
        });
    match (&params.get("state"), &state_cookie) {
        (Some(got), Some(expected)) if *got == expected => {}
        _ => {
            warn!("oauth callback: state mismatch");
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "invalid OAuth state" })),
            )
                .into_response();
        }
    }
    let Some(code) = params.get("code") else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "missing code" })),
        )
            .into_response();
    };

    match complete_login(&state, code).await {
        Ok(token) => {
            let cookie = session_cookie(&token, SESSION_MAX_AGE);
            ([(SET_COOKIE, cookie)], Redirect::to("/dashboard")).into_response()
        }
        Err(e) => {
            warn!(error = %e, "oauth login failed");
            (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "error": "login failed" })),
            )
                .into_response()
        }
    }
}

/// Exchanges the authorization code and upserts the dashboard user.
async fn complete_login(state: &AppState, code: &str) -> Result<String> {
    let client_id = state
        .config
        .oauth2_client_id
        .clone()
        .ok_or_else(|| AppError::Config("OAuth2 not configured".to_string()))?;
    let client_secret = state
        .config
        .oauth2_client_secret
        .clone()
        .ok_or_else(|| AppError::Config("OAuth2 secret not configured".to_string()))?;

    let client = reqwest::Client::new();
    let token: TokenResponse = client
        .post("https://discord.com/api/oauth2/token")
        .form(&[
            ("client_id", client_id.as_str()),
            ("client_secret", client_secret.expose_secret()),
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", state.config.oauth2_redirect_uri.as_str()),
        ])
        .send()
        .await
        .map_err(|e| AppError::subsystem("oauth-token", e))?
        .error_for_status()
        .map_err(|e| AppError::subsystem("oauth-token", e))?
        .json()
        .await
        .map_err(|e| AppError::subsystem("oauth-token", e))?;

    let user: DiscordUser = client
        .get("https://discord.com/api/users/@me")
        .bearer_auth(&token.access_token)
        .send()
        .await
        .map_err(|e| AppError::subsystem("oauth-user", e))?
        .error_for_status()
        .map_err(|e| AppError::subsystem("oauth-user", e))?
        .json()
        .await
        .map_err(|e| AppError::subsystem("oauth-user", e))?;

    let discord_user_id: i64 = user
        .id
        .parse()
        .map_err(|_| AppError::Config("discord user id not numeric".to_string()))?;

    let user_id = db::users::upsert_from_discord(
        &state.pool,
        discord_user_id,
        &user.username,
        user.avatar.as_deref(),
    )
    .await?;
    let session = db::sessions::create(&state.pool, user_id, None).await?;
    info!(user_id, "dashboard login");
    Ok(session)
}

/// POST /api/v1/auth/logout — revokes the current session.
pub async fn logout(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    if let Some(token) = read_session_cookie(&headers) {
        let _ = db::sessions::revoke(&state.pool, &token).await;
    }
    (
        [(
            SET_COOKIE,
            format!("{SESSION_COOKIE}=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax"),
        )],
        Json(json!({ "status": "ok" })),
    )
}

/// GET /api/v1/auth/me — current user + effective permissions.
pub async fn me(State(state): State<AppState>, user: AuthUser) -> impl IntoResponse {
    let guilds = db::servers::list_all(&state.pool).await.unwrap_or_default();
    Json(json!({
        "user_id": user.user_id,
        "discord_user_id": user.discord_user_id,
        "username": user.username,
        "is_bot_owner": user.is_bot_owner,
        "guilds": guilds.iter().map(|g| json!({
            // Snowflake as string: JS drops precision above 2^53-1.
            "guild_id": g.guild_id.to_string(),
            "enabled": g.enabled == 1,
            "language": g.language,
            "maintenance_mode": g.maintenance_mode == 1,
        })).collect::<Vec<_>>(),
    }))
}

/// Minimal percent-encoding for redirect URIs.
fn urlencoding(s: &str) -> String {
    shared::crypto::urlencoding(s)
}

/// Minimal percent-decoding for query values.
fn urldecode(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '%' {
            let hex: String = it.by_ref().take(2).collect();
            if let Ok(byte) = u8::from_str_radix(&hex, 16) {
                out.push(byte as char);
            }
        } else if c == '+' {
            out.push(' ');
        } else {
            out.push(c);
        }
    }
    out
}
