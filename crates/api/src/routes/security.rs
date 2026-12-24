//! Security routes: lockdown, whitelist, security events.

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use serde::Deserialize;
use serde_json::json;

use crate::auth::{AuthUser, GuildQuery};
use crate::state::AppState;
use shared::error::AppError;

/// GET /api/v1/security/status?guild_id= — lockdown + whitelist overview.
pub async fn status(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<GuildQuery>,
) -> shared::error::Result<impl IntoResponse> {
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, q.guild_id).await?;
    if !user.has("security.view", &perms) {
        return Err(AppError::Forbidden("missing permission".into()));
    }
    let lockdown = db::security::get_lockdown(&state.pool, q.guild_id).await?;
    let whitelist = db::security::list_whitelist(&state.pool, q.guild_id).await?;
    Ok(Json(json!({
        "locked": lockdown.as_ref().is_some_and(|l| l.locked == 1),
        "locked_at": lockdown.as_ref().and_then(|l| l.locked_at.clone()),
        "reason": lockdown.as_ref().and_then(|l| l.reason.clone()),
        // Snowflakes as strings: JS drops precision above 2^53-1.
        "whitelist": whitelist.iter().map(|u| u.to_string()).collect::<Vec<_>>(),
    })))
}

/// Body of lockdown mutations.
#[derive(Debug, Deserialize)]
pub struct LockdownBody {
    /// Guild scope (snowflake: string or number).
    #[serde(deserialize_with = "super::i64_flex")]
    pub guild_id: i64,
    /// Lock or unlock.
    pub locked: bool,
    /// Reason.
    #[serde(default)]
    pub reason: Option<String>,
}

/// POST /api/v1/security/lockdown — lock/unlock the guild.
pub async fn set_lockdown(
    State(state): State<AppState>,
    user: AuthUser,
    axum::Json(body): axum::Json<LockdownBody>,
) -> shared::error::Result<impl IntoResponse> {
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, body.guild_id).await?;
    if !user.has("security.manage", &perms) {
        return Err(AppError::Forbidden("missing permission".into()));
    }
    db::security::set_lockdown(
        &state.pool,
        body.guild_id,
        body.locked,
        Some(user.discord_user_id),
        body.reason.as_deref(),
    )
    .await?;
    db::security::record_event(
        &state.pool,
        body.guild_id,
        if body.locked {
            "lockdown_start"
        } else {
            "lockdown_end"
        },
        Some(user.discord_user_id),
        None,
        json!({ "reason": body.reason }),
    )
    .await?;
    Ok((StatusCode::OK, Json(json!({ "locked": body.locked }))))
}

/// Body of whitelist mutations.
#[derive(Debug, Deserialize)]
pub struct WhitelistBody {
    /// Guild scope (snowflake: string or number).
    #[serde(deserialize_with = "super::i64_flex")]
    pub guild_id: i64,
    /// Target user (Discord snowflake: string or number).
    #[serde(deserialize_with = "super::i64_flex")]
    pub user_id: i64,
}

/// POST /api/v1/security/whitelist — add to whitelist.
pub async fn add_whitelist(
    State(state): State<AppState>,
    user: AuthUser,
    axum::Json(body): axum::Json<WhitelistBody>,
) -> shared::error::Result<impl IntoResponse> {
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, body.guild_id).await?;
    if !user.has("security.manage", &perms) {
        return Err(AppError::Forbidden("missing permission".into()));
    }
    db::security::add_whitelist(
        &state.pool,
        body.guild_id,
        body.user_id,
        Some(user.discord_user_id),
    )
    .await?;
    Ok((StatusCode::OK, Json(json!({ "status": "whitelisted" }))))
}

/// POST /api/v1/security/whitelist/remove — remove from whitelist.
pub async fn remove_whitelist(
    State(state): State<AppState>,
    user: AuthUser,
    axum::Json(body): axum::Json<WhitelistBody>,
) -> shared::error::Result<impl IntoResponse> {
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, body.guild_id).await?;
    if !user.has("security.manage", &perms) {
        return Err(AppError::Forbidden("missing permission".into()));
    }
    db::security::remove_whitelist(&state.pool, body.guild_id, body.user_id).await?;
    Ok((StatusCode::OK, Json(json!({ "status": "removed" }))))
}

/// GET /api/v1/security/events?guild_id= — security event feed.
pub async fn events(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<GuildQuery>,
) -> shared::error::Result<impl IntoResponse> {
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, q.guild_id).await?;
    if !user.has("security.view", &perms) {
        return Err(AppError::Forbidden("missing permission".into()));
    }
    let rows = db::security::list_events(&state.pool, q.guild_id, 100).await?;
    Ok(Json(
        json!({ "events": rows.iter().map(|(t, u, a, d, c)| json!({
        "event_type": t,
        "user_id": u,
        "action_taken": a,
        "details": serde_json::from_str::<serde_json::Value>(d).unwrap_or_default(),
        "created_at": c,
    })).collect::<Vec<_>>() }),
    ))
}
