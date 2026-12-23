//! System routes: health, metrics, API keys, backups, notifications.

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use serde::Deserialize;
use serde_json::json;

use crate::auth::AuthUser;
use crate::state::AppState;
use shared::error::AppError;

/// GET /api/v1/system/health — liveness probe (no auth).
#[allow(dead_code)]
pub async fn health(State(state): State<AppState>) -> impl IntoResponse {
    Json(json!({
        "status": "ok",
        "version": state.version,
        "db": "up",
    }))
}

/// GET /api/v1/system/uptime — uptime snapshot (bot owner only).
pub async fn uptime(
    State(state): State<AppState>,
    user: AuthUser,
) -> shared::error::Result<impl IntoResponse> {
    if !user.is_bot_owner {
        return Err(AppError::Forbidden("bot owner only".into()));
    }
    let u = core::uptime::get(&state.pool).await?;
    Ok(Json(json!({
        "started_at": u.started_at,
        "seconds": u.seconds,
        "human": u.human,
        "restarts": u.restarts,
    })))
}

/// GET /api/v1/system/metrics — latest monitoring snapshot.
pub async fn metrics(
    State(state): State<AppState>,
    user: AuthUser,
) -> shared::error::Result<impl IntoResponse> {
    if !user.is_bot_owner {
        return Err(AppError::Forbidden("bot owner only".into()));
    }
    let value = db::system::get_system_info(&state.pool, "metrics_latest").await?;
    match value {
        Some(v) => Ok(Json(
            serde_json::from_str::<serde_json::Value>(&v).unwrap_or(json!({})),
        )),
        None => Ok(Json(json!({ "status": "no data yet" }))),
    }
}

/// Body of API key creation.
#[derive(Debug, Deserialize)]
pub struct ApiKeyBody {
    /// Human-readable name.
    pub name: String,
    /// Permission scopes.
    #[serde(default)]
    pub scopes: Vec<String>,
    /// Optional guild restriction.
    #[serde(default)]
    pub guild_id: Option<i64>,
}

/// POST /api/v1/system/apikeys — create an API key (bot owner only).
pub async fn create_api_key(
    State(state): State<AppState>,
    user: AuthUser,
    axum::Json(body): axum::Json<ApiKeyBody>,
) -> shared::error::Result<impl IntoResponse> {
    if !user.is_bot_owner {
        return Err(AppError::Forbidden("bot owner only".into()));
    }
    let created = db::system::create_api_key(
        &state.pool,
        &body.name,
        &body.scopes,
        body.guild_id,
        None,
        Some(user.user_id),
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "id": created.id, "key": created.plaintext })),
    ))
}

/// GET /api/v1/system/apikeys — list keys (bot owner only).
pub async fn list_api_keys(
    State(state): State<AppState>,
    user: AuthUser,
) -> shared::error::Result<impl IntoResponse> {
    if !user.is_bot_owner {
        return Err(AppError::Forbidden("bot owner only".into()));
    }
    let rows = db::system::list_api_keys(&state.pool).await?;
    Ok(Json(json!({ "keys": rows.iter().map(|k| json!({
        "id": k.id,
        "name": k.name,
        "scopes": serde_json::from_str::<serde_json::Value>(&k.scopes).unwrap_or_default(),
        "guild_id": k.guild_id,
        "expires_at": k.expires_at,
        "revoked_at": k.revoked_at,
        "last_used_at": k.last_used_at,
        "created_at": k.created_at,
    })).collect::<Vec<_>>() })))
}

/// Query for key revocation.
#[derive(Debug, Deserialize)]
pub struct KeyQuery {
    /// Key id.
    pub id: i64,
}

/// POST /api/v1/system/apikeys/revoke — revoke a key.
pub async fn revoke_api_key(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<KeyQuery>,
) -> shared::error::Result<impl IntoResponse> {
    if !user.is_bot_owner {
        return Err(AppError::Forbidden("bot owner only".into()));
    }
    db::system::revoke_api_key(&state.pool, q.id).await?;
    Ok((StatusCode::OK, Json(json!({ "status": "revoked" }))))
}

/// POST /api/v1/system/backup — trigger a backup (bot owner only).
pub async fn backup(
    State(state): State<AppState>,
    user: AuthUser,
) -> shared::error::Result<impl IntoResponse> {
    if !user.is_bot_owner {
        return Err(AppError::Forbidden("bot owner only".into()));
    }
    let id = db::system::record_backup(&state.pool, "pending", "pending", 0, "manual").await?;
    match core::backup::create_backup(
        &state.pool,
        &state.config.database_url(),
        &state.config.backup_dir,
        "manual",
    )
    .await
    {
        Ok((filename, sha, size)) => {
            db::system::finish_backup(&state.pool, id, true, None).await?;
            sqlx::query(
                "UPDATE backup SET filename = ?2, sha256 = ?3, size_bytes = ?4 WHERE id = ?1",
            )
            .bind(id)
            .bind(filename.clone())
            .bind(sha.clone())
            .bind(size)
            .execute(&*state.pool)
            .await?;
            Ok((
                StatusCode::OK,
                Json(json!({ "id": id, "filename": filename, "sha256": sha })),
            ))
        }
        Err(e) => {
            let _ = db::system::finish_backup(&state.pool, id, false, Some(&e.to_string())).await;
            Err(e)
        }
    }
}

/// GET /api/v1/system/notifications — notification feed.
pub async fn notifications(
    State(state): State<AppState>,
    user: AuthUser,
) -> shared::error::Result<impl IntoResponse> {
    if !user.is_bot_owner {
        return Err(AppError::Forbidden("bot owner only".into()));
    }
    let rows = db::system::list_notifications(&state.pool, None, 50).await?;
    Ok(Json(
        json!({ "notifications": rows.iter().map(|(id, g, kind, sev, title, msg, read, created)| json!({
        "id": id,
        "guild_id": g,
        "kind": kind,
        "severity": sev,
        "title": title,
        "message": msg,
        "read": *read == 1,
        "created_at": created,
    })).collect::<Vec<_>>() }),
    ))
}
