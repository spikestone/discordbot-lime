//! Server management routes (enable/disable, approval, isolation).

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use serde_json::json;
use tracing::info;

use crate::auth::{AuthUser, GuildQuery};
use crate::state::AppState;

/// GET /api/v1/servers — visible guilds; owners see all, users see enabled.
pub async fn list(State(state): State<AppState>, user: AuthUser) -> impl IntoResponse {
    let rows = db::servers::list_all(&state.pool).await.unwrap_or_default();
    let out: Vec<_> = rows
        .iter()
        .filter(|g| user.is_bot_owner || g.enabled == 1)
        .map(|g| {
            json!({
                // Snowflake as string: JS drops precision above 2^53-1.
                "guild_id": g.guild_id.to_string(),
                "enabled": g.enabled == 1,
                "language": g.language,
                "maintenance_mode": g.maintenance_mode == 1,
                "mod_log_channel_id": g.mod_log_channel_id,
                "owner_dashboard_user_id": g.owner_dashboard_user_id,
                "created_at": g.created_at,
            })
        })
        .collect();
    Json(json!({ "servers": out }))
}

/// GET /api/v1/servers/status?guild_id= — single-guild status.
pub async fn status(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<GuildQuery>,
) -> shared::error::Result<impl IntoResponse> {
    if !user.is_bot_owner
        && !db::servers::is_enabled(&state.pool, q.guild_id)
            .await
            .unwrap_or(false)
    {
        return Err(shared::error::AppError::NotFound(
            "guild not enabled".into(),
        ));
    }
    match db::servers::get(&state.pool, q.guild_id).await {
        Ok(Some(g)) => Ok(Json(json!({
            // Snowflake as string: JS drops precision above 2^53-1.
            "guild_id": g.guild_id.to_string(),
            "enabled": g.enabled == 1,
            "maintenance_mode": g.maintenance_mode == 1,
            "language": g.language,
        }))),
        Ok(None) => Err(shared::error::AppError::NotFound("guild unknown".into())),
        Err(e) => Err(e),
    }
}

/// POST /api/v1/servers/approve — bot owner activates a pending guild.
pub async fn approve(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<GuildQuery>,
) -> shared::error::Result<impl IntoResponse> {
    if !user.is_bot_owner {
        return Err(shared::error::AppError::Forbidden("bot owner only".into()));
    }
    db::servers::set_enabled(&state.pool, q.guild_id, true, Some(user.user_id)).await?;
    db::moderation::ensure_config(&state.pool, q.guild_id).await?;
    info!(guild_id = q.guild_id, by = user.user_id, "guild approved");
    Ok((StatusCode::OK, Json(json!({ "status": "approved" }))))
}

/// POST /api/v1/servers/disable — bot owner disables a guild.
pub async fn disable(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<GuildQuery>,
) -> shared::error::Result<impl IntoResponse> {
    if !user.is_bot_owner {
        return Err(shared::error::AppError::Forbidden("bot owner only".into()));
    }
    db::servers::set_enabled(&state.pool, q.guild_id, false, None).await?;
    Ok((StatusCode::OK, Json(json!({ "status": "disabled" }))))
}

/// POST /api/v1/servers/maintenance — toggles maintenance mode.
pub async fn maintenance(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<GuildQuery>,
) -> shared::error::Result<impl IntoResponse> {
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, q.guild_id).await?;
    if !user.has("server.manage", &perms) {
        return Err(shared::error::AppError::Forbidden(
            "missing permission".into(),
        ));
    }
    let current = db::servers::get(&state.pool, q.guild_id).await?;
    let next = current.map(|g| g.maintenance_mode == 0).unwrap_or(false);
    db::servers::set_maintenance(&state.pool, q.guild_id, next).await?;
    Ok((StatusCode::OK, Json(json!({ "maintenance_mode": next }))))
}
