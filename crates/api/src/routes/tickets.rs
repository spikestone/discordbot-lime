//! Ticket routes: list/read/config/notes/ratings.

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use serde::Deserialize;
use serde_json::json;

use crate::auth::{AuthUser, GuildQuery};
use crate::state::AppState;
use shared::error::AppError;

/// GET /api/v1/tickets?guild_id=&status= — ticket list.
pub async fn list(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<ListQuery>,
) -> shared::error::Result<impl IntoResponse> {
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, q.guild_id).await?;
    if !user.has("tickets.view", &perms) {
        return Err(AppError::Forbidden("missing permission".into()));
    }
    let tickets =
        db::tickets::list_tickets(&state.pool, q.guild_id, q.status.as_deref(), 100).await?;
    Ok(Json(json!({ "tickets": tickets.iter().map(|t| json!({
        "id": t.id,
        "number": t.number,
        "channel_id": t.channel_id,
        "creator_id": t.creator_id,
        "status": t.status,
        "priority": t.priority,
        "assigned_to": t.assigned_to,
        "subject": t.subject,
        "rating": t.rating,
        "created_at": t.claimed_at,
    })).collect::<Vec<_>>() })))
}

/// Ticket list query.
#[derive(Debug, Deserialize)]
pub struct ListQuery {
    /// Guild scope.
    pub guild_id: i64,
    /// Optional status filter.
    #[serde(default)]
    pub status: Option<String>,
}

/// GET /api/v1/tickets/detail?ticket_id= — one ticket with notes.
pub async fn detail(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<TicketQuery>,
) -> shared::error::Result<impl IntoResponse> {
    let Some(ticket) = db::tickets::get_ticket(&state.pool, q.ticket_id).await? else {
        return Err(AppError::NotFound("ticket not found".into()));
    };
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, ticket.guild_id).await?;
    if !user.has("tickets.view", &perms) {
        return Err(AppError::Forbidden("missing permission".into()));
    }
    let notes = db::tickets::list_notes(&state.pool, ticket.id).await?;
    Ok(Json(json!({
        "id": ticket.id,
        "number": ticket.number,
        "guild_id": ticket.guild_id,
        "channel_id": ticket.channel_id,
        "creator_id": ticket.creator_id,
        "status": ticket.status,
        "priority": ticket.priority,
        "assigned_to": ticket.assigned_to,
        "subject": ticket.subject,
        "rating": ticket.rating,
        "rating_comment": ticket.rating_comment,
        "notes": notes
            .iter()
            .map(|(a, c, t)| json!({
                "author_id": a, "content": c, "created_at": t,
            }))
            .collect::<Vec<_>>(),
    })))
}

/// Ticket id query.
#[derive(Debug, Deserialize)]
pub struct TicketQuery {
    /// Ticket id.
    pub ticket_id: i64,
}

/// Body for status/priority mutations.
#[derive(Debug, Deserialize)]
pub struct StatusBody {
    /// Ticket id.
    pub ticket_id: i64,
    /// New status (`open`|`claimed`|`closed`).
    pub status: Option<String>,
    /// New priority.
    #[serde(default)]
    pub priority: Option<String>,
}

/// POST /api/v1/tickets/status — change status/priority.
pub async fn set_status(
    State(state): State<AppState>,
    user: AuthUser,
    axum::Json(body): axum::Json<StatusBody>,
) -> shared::error::Result<impl IntoResponse> {
    let Some(ticket) = db::tickets::get_ticket(&state.pool, body.ticket_id).await? else {
        return Err(AppError::NotFound("ticket not found".into()));
    };
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, ticket.guild_id).await?;
    if !user.has("tickets.manage", &perms) {
        return Err(AppError::Forbidden("missing permission".into()));
    }
    if let Some(status) = &body.status {
        if !matches!(status.as_str(), "open" | "claimed" | "closed") {
            return Err(AppError::Config("invalid status".into()));
        }
        let closer = if status == "closed" {
            Some(user.user_id)
        } else {
            None
        };
        db::tickets::set_status(&state.pool, ticket.id, status, ticket.assigned_to, closer).await?;
    }
    if let Some(priority) = &body.priority {
        if !matches!(priority.as_str(), "low" | "medium" | "high" | "urgent") {
            return Err(AppError::Config("invalid priority".into()));
        }
        db::tickets::set_priority(&state.pool, ticket.id, priority).await?;
    }
    Ok((StatusCode::OK, Json(json!({ "status": "updated" }))))
}

/// Body for note creation.
#[derive(Debug, Deserialize)]
pub struct NoteBody {
    /// Ticket id.
    pub ticket_id: i64,
    /// Note text.
    pub content: String,
}

/// POST /api/v1/tickets/note — add internal note.
pub async fn add_note(
    State(state): State<AppState>,
    user: AuthUser,
    axum::Json(body): axum::Json<NoteBody>,
) -> shared::error::Result<impl IntoResponse> {
    let Some(ticket) = db::tickets::get_ticket(&state.pool, body.ticket_id).await? else {
        return Err(AppError::NotFound("ticket not found".into()));
    };
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, ticket.guild_id).await?;
    if !user.has("tickets.manage", &perms) {
        return Err(AppError::Forbidden("missing permission".into()));
    }
    db::tickets::add_note(&state.pool, ticket.id, user.discord_user_id, &body.content).await?;
    Ok((StatusCode::CREATED, Json(json!({ "status": "noted" }))))
}

/// GET /api/v1/tickets/categories?guild_id= — category list.
pub async fn list_categories(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<GuildQuery>,
) -> shared::error::Result<impl IntoResponse> {
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, q.guild_id).await?;
    if !user.has("tickets.manage", &perms) {
        return Err(AppError::Forbidden("missing permission".into()));
    }
    let cats = db::tickets::list_categories(&state.pool, q.guild_id).await?;
    Ok(Json(json!({ "categories": cats.iter().map(|c| json!({
        "id": c.id,
        "name": c.name,
        "channel_id": c.channel_id,
        "team_id": c.team_id,
        "prefix": c.prefix,
        "auto_close_hours": c.auto_close_hours,
    })).collect::<Vec<_>>() })))
}

/// GET /api/v1/tickets/escalations?guild_id=&status= — escalation list.
pub async fn list_escalations(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<EscalationQuery>,
) -> shared::error::Result<impl IntoResponse> {
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, q.guild_id).await?;
    if !user.has("tickets.view", &perms) {
        return Err(AppError::Forbidden("missing permission".into()));
    }
    let escs = db::tickets::list_escalations(&state.pool, q.guild_id, q.status.as_deref()).await?;
    Ok(Json(json!({ "escalations": escs.iter().map(|e| json!({
        "id": e.id,
        "ticket_id": e.ticket_id,
        "escalated_by": e.escalated_by,
        "reason": e.reason,
        "status": e.status,
        "resolved_by": e.resolved_by,
        "resolved_at": e.resolved_at,
        "created_at": e.created_at,
    })).collect::<Vec<_>>() })))
}

/// Escalation list query.
#[derive(Debug, Deserialize)]
pub struct EscalationQuery {
    /// Guild scope.
    pub guild_id: i64,
    /// Optional status filter (`open`|`resolved`).
    #[serde(default)]
    pub status: Option<String>,
}

/// GET /api/v1/tickets/stats?guild_id= — rating aggregation.
pub async fn stats(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<GuildQuery>,
) -> shared::error::Result<impl IntoResponse> {
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, q.guild_id).await?;
    if !user.has("tickets.view", &perms) {
        return Err(AppError::Forbidden("missing permission".into()));
    }
    let (rated, average) = db::tickets::rating_summary(&state.pool, q.guild_id).await?;
    Ok(Json(json!({
        "rated_tickets": rated,
        "average_rating": average,
    })))
}
