//! Moderation routes: cases, warnings, audit log, config.

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use serde::Deserialize;
use serde_json::json;

use crate::auth::{AuthUser, GuildQuery};
use crate::state::AppState;
use shared::error::AppError;

/// GET /api/v1/moderation/cases?guild_id=&user_id= — cases of a user.
pub async fn list_cases(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<CaseQuery>,
) -> shared::error::Result<impl IntoResponse> {
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, q.guild_id).await?;
    if !user.has("moderation.view", &perms) {
        return Err(AppError::Forbidden("missing permission".into()));
    }
    let cases = db::moderation::list_cases_for_user(&state.pool, q.guild_id, q.user_id, 50).await?;
    Ok(Json(json!({ "cases": cases.iter().map(|c| json!({
        "id": c.id,
        "case_type": c.case_type,
        "target_user_id": c.target_user_id,
        "mod_user_id": c.mod_user_id,
        "reason": c.reason,
        "active": c.active == 1,
        "expires_at": c.expires_at,
        "created_at": c.created_at,
    })).collect::<Vec<_>>() })))
}

/// Query for case listing.
#[derive(Debug, Deserialize)]
pub struct CaseQuery {
    /// Guild scope.
    pub guild_id: i64,
    /// Target user.
    pub user_id: i64,
}

/// GET /api/v1/moderation/warns?guild_id=&user_id= — warnings of a user.
pub async fn list_warns(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<CaseQuery>,
) -> shared::error::Result<impl IntoResponse> {
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, q.guild_id).await?;
    if !user.has("moderation.view", &perms) {
        return Err(AppError::Forbidden("missing permission".into()));
    }
    let warns = db::moderation::list_warns(&state.pool, q.guild_id, q.user_id).await?;
    Ok(Json(json!({ "warns": warns.iter().map(|w| json!({
        "id": w.id,
        "case_id": w.case_id,
        "reason": w.reason,
        "mod_user_id": w.mod_user_id,
        "created_at": w.created_at,
    })).collect::<Vec<_>>() })))
}

/// GET /api/v1/moderation/log?guild_id= — audit log.
pub async fn audit_log(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<GuildQuery>,
) -> shared::error::Result<impl IntoResponse> {
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, q.guild_id).await?;
    if !user.has("moderation.view", &perms) {
        return Err(AppError::Forbidden("missing permission".into()));
    }
    let rows = db::moderation::list_log(&state.pool, q.guild_id, 100).await?;
    Ok(Json(json!({ "entries": rows.iter().map(|e| json!({
        "id": e.id,
        "case_id": e.case_id,
        "event_type": e.event_type,
        "details": serde_json::from_str::<serde_json::Value>(&e.details).unwrap_or_default(),
        "created_at": e.created_at,
    })).collect::<Vec<_>>() })))
}

/// Body of moderation config updates.
#[derive(Debug, Deserialize)]
pub struct ConfigBody {
    /// Guild scope.
    pub guild_id: i64,
    /// Anti-spam on/off.
    #[serde(default)]
    pub antispam_enabled: Option<bool>,
    /// Max messages per interval.
    #[serde(default)]
    pub antispam_max_msgs: Option<i64>,
    /// Sliding window seconds.
    #[serde(default)]
    pub antispam_interval_s: Option<i64>,
    /// Anti-raid on/off.
    #[serde(default)]
    pub antiraid_enabled: Option<bool>,
    /// Minimum account age in days.
    #[serde(default)]
    pub min_account_age_days: Option<i64>,
    /// Max joins per hour.
    #[serde(default)]
    pub max_joins_per_hour: Option<i64>,
    /// Allowed link domains (JSON array string).
    #[serde(default)]
    pub link_whitelist: Option<String>,
    /// Default auto-action.
    #[serde(default)]
    pub autoaction: Option<String>,
}

/// GET /api/v1/moderation/config?guild_id= — read config.
pub async fn get_config(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<GuildQuery>,
) -> shared::error::Result<impl IntoResponse> {
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, q.guild_id).await?;
    if !user.has("moderation.view", &perms) {
        return Err(AppError::Forbidden("missing permission".into()));
    }
    let cfg = db::moderation::get_config(&state.pool, q.guild_id).await?;
    Ok(Json(json!({
        "antispam_enabled": cfg.antispam_enabled == 1,
        "antispam_max_msgs": cfg.antispam_max_msgs,
        "antispam_interval_s": cfg.antispam_interval_s,
        "antiraid_enabled": cfg.antiraid_enabled == 1,
        "min_account_age_days": cfg.min_account_age_days,
        "max_joins_per_hour": cfg.max_joins_per_hour,
        "link_whitelist": cfg.link_whitelist,
        "autoaction": cfg.autoaction,
    })))
}

/// PUT /api/v1/moderation/config — update config.
pub async fn put_config(
    State(state): State<AppState>,
    user: AuthUser,
    axum::Json(body): axum::Json<ConfigBody>,
) -> shared::error::Result<impl IntoResponse> {
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, body.guild_id).await?;
    if !user.has("moderation.manage", &perms) {
        return Err(AppError::Forbidden("missing permission".into()));
    }
    db::moderation::update_config(
        &state.pool,
        body.guild_id,
        body.antispam_enabled,
        body.antispam_max_msgs,
        body.antispam_interval_s,
        body.antiraid_enabled,
        body.min_account_age_days,
        body.max_joins_per_hour,
        body.link_whitelist.as_deref(),
        body.autoaction.as_deref(),
    )
    .await?;
    Ok((StatusCode::OK, Json(json!({ "status": "updated" }))))
}
