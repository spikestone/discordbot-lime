//! RBAC routes: roles, permissions, user management.

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use serde::Deserialize;
use serde_json::json;

use crate::auth::{AuthUser, GuildQuery};
use crate::state::AppState;
use shared::error::AppError;

/// GET /api/v1/roles?guild_id= — roles visible for a guild.
pub async fn list_roles(
    State(state): State<AppState>,
    _user: AuthUser,
    Query(q): Query<GuildQuery>,
) -> shared::error::Result<impl IntoResponse> {
    let roles = db::rbac::list_roles(&state.pool, Some(q.guild_id)).await?;
    Ok(Json(json!({ "roles": roles.iter().map(|r| json!({
        "id": r.id,
        "guild_id": r.guild_id,
        "name": r.name,
        "permissions": r.permissions,
    })).collect::<Vec<_>>() })))
}

/// Body of role mutation endpoints.
#[derive(Debug, Deserialize)]
pub struct RoleBody {
    /// Guild scope (snowflake: string or number).
    #[serde(deserialize_with = "super::i64_flex")]
    pub guild_id: i64,
    /// Role name.
    pub name: String,
    /// Permission keys.
    #[serde(default)]
    pub permissions: Vec<String>,
}

/// POST /api/v1/roles — create a role.
pub async fn create_role(
    State(state): State<AppState>,
    user: AuthUser,
    axum::Json(body): axum::Json<RoleBody>,
) -> shared::error::Result<impl IntoResponse> {
    if !user.is_bot_owner {
        return Err(AppError::Forbidden(
            "users.manage requires bot owner".into(),
        ));
    }
    let id = db::rbac::create_role(&state.pool, Some(body.guild_id), &body.name, None).await?;
    db::rbac::set_role_permissions(&state.pool, id, &body.permissions).await?;
    Ok((StatusCode::CREATED, Json(json!({ "role_id": id }))))
}

/// DELETE /api/v1/roles?role_id= — delete a role.
pub async fn delete_role(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<RoleIdQuery>,
) -> shared::error::Result<impl IntoResponse> {
    if !user.is_bot_owner {
        return Err(AppError::Forbidden(
            "users.manage requires bot owner".into(),
        ));
    }
    db::rbac::delete_role(&state.pool, q.role_id).await?;
    Ok((StatusCode::OK, Json(json!({ "status": "deleted" }))))
}

/// Query for role deletion.
#[derive(Debug, Deserialize)]
pub struct RoleIdQuery {
    /// Role id.
    pub role_id: i64,
}

/// Body of user-role assignment endpoints.
#[derive(Debug, Deserialize)]
pub struct AssignBody {
    /// Guild scope (snowflake: string or number).
    #[serde(deserialize_with = "super::i64_flex")]
    pub guild_id: i64,
    /// Target dashboard user.
    pub user_id: i64,
    /// Role to assign/remove.
    pub role_id: i64,
}

/// POST /api/v1/roles/assign — grant a role.
pub async fn assign(
    State(state): State<AppState>,
    user: AuthUser,
    axum::Json(body): axum::Json<AssignBody>,
) -> shared::error::Result<impl IntoResponse> {
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, body.guild_id).await?;
    if !user.has("users.manage", &perms) {
        return Err(AppError::Forbidden("missing permission".into()));
    }
    db::rbac::assign_role(&state.pool, body.user_id, body.role_id, body.guild_id).await?;
    Ok((StatusCode::OK, Json(json!({ "status": "assigned" }))))
}

/// POST /api/v1/roles/unassign — revoke a role.
pub async fn unassign(
    State(state): State<AppState>,
    user: AuthUser,
    axum::Json(body): axum::Json<AssignBody>,
) -> shared::error::Result<impl IntoResponse> {
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, body.guild_id).await?;
    if !user.has("users.manage", &perms) {
        return Err(AppError::Forbidden("missing permission".into()));
    }
    db::rbac::unassign_role(&state.pool, body.user_id, body.role_id, body.guild_id).await?;
    Ok((StatusCode::OK, Json(json!({ "status": "unassigned" }))))
}

/// GET /api/v1/roles/users?guild_id= — user↔role overview.
pub async fn list_users(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<GuildQuery>,
) -> shared::error::Result<impl IntoResponse> {
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, q.guild_id).await?;
    if !user.has("users.manage", &perms) {
        return Err(AppError::Forbidden("missing permission".into()));
    }
    let rows = db::rbac::list_user_roles(&state.pool, q.guild_id).await?;
    Ok(Json(
        json!({ "assignments": rows.iter().map(|(uid, rid, uname, rname)| json!({
        "user_id": uid,
        "role_id": rid,
        "username": uname,
        "role_name": rname,
    })).collect::<Vec<_>>() }),
    ))
}

/// GET /api/v1/auth/permissions?guild_id= — effective permissions of the
/// caller in a guild (drives dashboard UI gating; bot owners get the full
/// bypass via [`AuthUser::has`], but here they see the raw granted list).
pub async fn my_permissions(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<GuildQuery>,
) -> shared::error::Result<impl IntoResponse> {
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, q.guild_id).await?;
    Ok(Json(json!({ "permissions": perms })))
}

/// GET /api/v1/users?guild_id= — dashboard user directory.
///
/// Requires `users.manage` (bot owners bypass); powers the role-assignment
/// UI which needs to pick target users.
pub async fn list_dashboard_users(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<GuildQuery>,
) -> shared::error::Result<impl IntoResponse> {
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, q.guild_id).await?;
    if !user.has("users.manage", &perms) {
        return Err(AppError::Forbidden("missing permission".into()));
    }
    let rows = db::users::list_all(&state.pool).await?;
    Ok(Json(json!({ "users": rows.iter().map(|u| json!({
        "user_id": u.id,
        "discord_user_id": u.discord_user_id,
        "username": u.username,
        "created_at": u.created_at,
    })).collect::<Vec<_>>() })))
}
