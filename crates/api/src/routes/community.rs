//! Community routes: XP config/leaderboard and module overview.

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use serde::Deserialize;
use serde_json::json;

use crate::auth::{AuthUser, GuildQuery};
use crate::state::AppState;
use shared::error::AppError;

/// GET /api/v1/community/xp?guild_id= — XP config + top leaderboard.
pub async fn xp(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<GuildQuery>,
) -> shared::error::Result<impl IntoResponse> {
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, q.guild_id).await?;
    if !user.has("community.view", &perms) {
        return Err(AppError::Forbidden("missing permission".into()));
    }
    let cfg = db::community::get_xp_config(&state.pool, q.guild_id).await?;
    let top = db::community::xp_leaderboard(&state.pool, q.guild_id, 10).await?;
    Ok(Json(json!({
        "config": {
            "enabled": cfg.enabled == 1,
            "xp_min": cfg.xp_min,
            "xp_max": cfg.xp_max,
            "cooldown_s": cfg.cooldown_s,
            "voice_xp_enabled": cfg.voice_xp_enabled == 1,
        },
        "leaderboard": top.iter().map(|p| json!({
            "user_id": p.user_id, "xp": p.xp, "level": p.level,
        })).collect::<Vec<_>>(),
    })))
}

/// Body of XP config updates.
#[derive(Debug, Deserialize)]
pub struct XpBody {
    /// Guild scope (snowflake: string or number).
    #[serde(deserialize_with = "super::i64_flex")]
    pub guild_id: i64,
    /// XP system on/off.
    #[serde(default)]
    pub enabled: Option<bool>,
    /// Min XP per message.
    #[serde(default)]
    pub xp_min: Option<i64>,
    /// Max XP per message.
    #[serde(default)]
    pub xp_max: Option<i64>,
    /// Cooldown seconds.
    #[serde(default)]
    pub cooldown_s: Option<i64>,
    /// Voice XP on/off.
    #[serde(default)]
    pub voice_xp_enabled: Option<bool>,
}

/// PUT /api/v1/community/xp — update XP config.
pub async fn put_xp(
    State(state): State<AppState>,
    user: AuthUser,
    axum::Json(body): axum::Json<XpBody>,
) -> shared::error::Result<impl IntoResponse> {
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, body.guild_id).await?;
    if !user.has("community.manage", &perms) {
        return Err(AppError::Forbidden("missing permission".into()));
    }
    db::community::update_xp_config(
        &state.pool,
        body.guild_id,
        body.enabled,
        body.xp_min,
        body.xp_max,
        body.cooldown_s,
        body.voice_xp_enabled,
    )
    .await?;
    Ok((StatusCode::OK, Json(json!({ "status": "updated" }))))
}

/// GET /api/v1/community/modules?guild_id= — module overview.
pub async fn modules(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<GuildQuery>,
) -> shared::error::Result<impl IntoResponse> {
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, q.guild_id).await?;
    if !user.has("community.view", &perms) {
        return Err(AppError::Forbidden("missing permission".into()));
    }
    let rows = db::system::list_modules(&state.pool, q.guild_id).await?;
    Ok(Json(json!({ "modules": rows.iter().map(|(k, e, c)| json!({
        "key": k,
        "enabled": *e == 1,
        "config": serde_json::from_str::<serde_json::Value>(c).unwrap_or_default(),
    })).collect::<Vec<_>>() })))
}
