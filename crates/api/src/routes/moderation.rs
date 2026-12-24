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
    /// Guild scope (snowflake: string or number).
    #[serde(deserialize_with = "super::i64_flex")]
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

/// GET /api/v1/moderation/rules?guild_id= — auto-mod rules of a guild.
pub async fn list_rules(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<GuildQuery>,
) -> shared::error::Result<impl IntoResponse> {
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, q.guild_id).await?;
    if !user.has("moderation.view", &perms) {
        return Err(AppError::Forbidden("missing permission".into()));
    }
    let rules = db::moderation::list_automod_rules(&state.pool, q.guild_id).await?;
    Ok(Json(json!({ "rules": rules.iter().map(|r| json!({
        "id": r.id,
        "rule_type": r.rule_type,
        "threshold": r.threshold,
        "window_s": r.window_s,
        "action": r.action,
        "config": serde_json::from_str::<serde_json::Value>(&r.config).unwrap_or_default(),
        "enabled": r.enabled == 1,
    })).collect::<Vec<_>>() })))
}

/// Valid rule types (mirrors the bot's `/automod add` command, plus the
/// `raid` rule type the bot's auto-lockdown gate evaluates on member joins).
const RULE_TYPES: &[&str] = &["word", "invite", "raid"];
/// Valid auto-actions (mirrors the bot's `/automod add` command).
const RULE_ACTIONS: &[&str] = &["warn", "timeout", "kick", "ban", "none"];

/// Body of rule creation.
#[derive(Debug, Deserialize)]
pub struct RuleBody {
    /// Guild scope (snowflake: string or number).
    #[serde(deserialize_with = "super::i64_flex")]
    pub guild_id: i64,
    /// `word` or `invite`.
    pub rule_type: String,
    /// Hits within the window that trigger the action.
    #[serde(default = "default_threshold")]
    pub threshold: i64,
    /// Time window in seconds.
    #[serde(default = "default_window")]
    pub window_s: i64,
    /// `warn` | `timeout` | `kick` | `ban` | `none`.
    #[serde(default = "default_rule_action")]
    pub action: String,
    /// Filter terms (required for `word` rules, ignored for `invite`).
    #[serde(default)]
    pub words: Vec<String>,
}

fn default_threshold() -> i64 {
    1
}

fn default_window() -> i64 {
    60
}

fn default_rule_action() -> String {
    "warn".to_string()
}

/// POST /api/v1/moderation/rules — create an auto-mod rule.
pub async fn create_rule(
    State(state): State<AppState>,
    user: AuthUser,
    axum::Json(body): axum::Json<RuleBody>,
) -> shared::error::Result<impl IntoResponse> {
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, body.guild_id).await?;
    if !user.has("moderation.manage", &perms) {
        return Err(AppError::Forbidden("missing permission".into()));
    }
    if !RULE_TYPES.contains(&body.rule_type.as_str()) {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "rule_type must be 'word', 'invite' or 'raid'" })),
        ));
    }
    if !RULE_ACTIONS.contains(&body.action.as_str()) {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "action must be one of warn | timeout | kick | ban | none" })),
        ));
    }
    if body.threshold < 1 || body.window_s < 1 {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "threshold and window_s must be >= 1" })),
        ));
    }
    if body.rule_type == "word" && body.words.is_empty() {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "word rules need at least one word" })),
        ));
    }
    let config = serde_json::to_string(&json!({ "words": body.words }))
        .map_err(|e| AppError::subsystem("automod-rule-config", e))?;
    let id = db::moderation::create_automod_rule(
        &state.pool,
        body.guild_id,
        &body.rule_type,
        body.threshold,
        body.window_s,
        &body.action,
        &config,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(json!({ "rule_id": id }))))
}

/// Query for rule deletion.
#[derive(Debug, Deserialize)]
pub struct RuleIdQuery {
    /// Guild scope.
    pub guild_id: i64,
    /// Rule id.
    pub rule_id: i64,
}

/// DELETE /api/v1/moderation/rules?guild_id=&rule_id= — delete an auto-mod rule.
pub async fn delete_rule(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<RuleIdQuery>,
) -> shared::error::Result<impl IntoResponse> {
    let perms = db::rbac::permissions_for(&state.pool, user.user_id, q.guild_id).await?;
    if !user.has("moderation.manage", &perms) {
        return Err(AppError::Forbidden("missing permission".into()));
    }
    let removed = db::moderation::delete_automod_rule(&state.pool, q.guild_id, q.rule_id).await?;
    if !removed {
        return Err(AppError::NotFound("rule not found".into()));
    }
    Ok((StatusCode::OK, Json(json!({ "status": "deleted" }))))
}
