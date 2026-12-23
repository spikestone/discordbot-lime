//! Moderation repository: cases, warnings, and the audit log.

use sqlx::SqlitePool;

use shared::error::Result;

/// A moderation case row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ModCase {
    /// Case id.
    pub id: i64,
    /// Guild scope.
    pub guild_id: i64,
    /// One of `ban`, `kick`, `timeout`, `warn`, `note`.
    pub case_type: String,
    /// Target user snowflake.
    pub target_user_id: i64,
    /// Moderator snowflake.
    pub mod_user_id: i64,
    /// Reason text.
    pub reason: Option<String>,
    /// 0 when lifted/revoked.
    pub active: i64,
    /// ISO-8601 expiry (timeouts only).
    pub expires_at: Option<String>,
    /// ISO-8601 creation time.
    pub created_at: String,
}

/// A warning row (joined view for `/warns`).
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct WarnRow {
    /// Warning id.
    pub id: i64,
    /// Owning case id.
    pub case_id: i64,
    /// Reason text.
    pub reason: Option<String>,
    /// Moderator snowflake.
    pub mod_user_id: i64,
    /// ISO-8601 creation time.
    pub created_at: String,
}

/// A moderation-log entry.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ModLogEntry {
    /// Log id.
    pub id: i64,
    /// Related case (if any).
    pub case_id: Option<i64>,
    /// Event type, e.g. `message_delete`.
    pub event_type: String,
    /// JSON details.
    pub details: String,
    /// ISO-8601 time.
    pub created_at: String,
}

/// Moderation configuration row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ModerationConfig {
    /// Guild scope.
    pub guild_id: i64,
    /// Anti-spam on/off.
    pub antispam_enabled: i64,
    /// Max messages per interval.
    pub antispam_max_msgs: i64,
    /// Sliding window in seconds.
    pub antispam_interval_s: i64,
    /// Anti-raid on/off.
    pub antiraid_enabled: i64,
    /// Minimum Discord account age in days.
    pub min_account_age_days: i64,
    /// Max joins per hour before action.
    pub max_joins_per_hour: i64,
    /// JSON array of allowed link domains.
    pub link_whitelist: String,
    /// `warn` | `timeout` | `kick` | `ban` | `none`.
    pub autoaction: String,
}

/// Ensures a moderation_config row exists (defaults applied).
pub async fn ensure_config(pool: &SqlitePool, guild_id: i64) -> Result<()> {
    sqlx::query("INSERT OR IGNORE INTO moderation_config (guild_id) VALUES (?1)")
        .bind(guild_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Loads the moderation config, creating defaults when missing.
pub async fn get_config(pool: &SqlitePool, guild_id: i64) -> Result<ModerationConfig> {
    ensure_config(pool, guild_id).await?;
    let row = sqlx::query_as::<_, ModerationConfig>(
        "SELECT * FROM moderation_config WHERE guild_id = ?1",
    )
    .bind(guild_id)
    .fetch_one(pool)
    .await?;
    Ok(row)
}

/// Updates selected moderation config fields (None = keep).
#[allow(clippy::too_many_arguments)]
pub async fn update_config(
    pool: &SqlitePool,
    guild_id: i64,
    antispam_enabled: Option<bool>,
    antispam_max_msgs: Option<i64>,
    antispam_interval_s: Option<i64>,
    antiraid_enabled: Option<bool>,
    min_account_age_days: Option<i64>,
    max_joins_per_hour: Option<i64>,
    link_whitelist: Option<&str>,
    autoaction: Option<&str>,
) -> Result<()> {
    ensure_config(pool, guild_id).await?;
    sqlx::query(
        "UPDATE moderation_config SET
            antispam_enabled = COALESCE(?2, antispam_enabled),
            antispam_max_msgs = COALESCE(?3, antispam_max_msgs),
            antispam_interval_s = COALESCE(?4, antispam_interval_s),
            antiraid_enabled = COALESCE(?5, antiraid_enabled),
            min_account_age_days = COALESCE(?6, min_account_age_days),
            max_joins_per_hour = COALESCE(?7, max_joins_per_hour),
            link_whitelist = COALESCE(?8, link_whitelist),
            autoaction = COALESCE(?9, autoaction)
         WHERE guild_id = ?1",
    )
    .bind(guild_id)
    .bind(antispam_enabled.map(i64::from))
    .bind(antispam_max_msgs)
    .bind(antispam_interval_s)
    .bind(antiraid_enabled.map(i64::from))
    .bind(min_account_age_days)
    .bind(max_joins_per_hour)
    .bind(link_whitelist)
    .bind(autoaction)
    .execute(pool)
    .await?;
    Ok(())
}
/// Creates a moderation case; returns its id.
pub async fn create_case(
    pool: &SqlitePool,
    guild_id: i64,
    case_type: &str,
    target_user_id: i64,
    mod_user_id: i64,
    reason: Option<&str>,
    expires_at: Option<&str>,
) -> Result<i64> {
    let res = sqlx::query(
        "INSERT INTO mod_case (guild_id, case_type, target_user_id, mod_user_id, reason, expires_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )
    .bind(guild_id)
    .bind(case_type)
    .bind(target_user_id)
    .bind(mod_user_id)
    .bind(reason)
    .bind(expires_at)
    .execute(pool)
    .await?;
    Ok(res.last_insert_rowid())
}

/// Deactivates a case (e.g. timeout ended, ban lifted).
pub async fn deactivate_case(pool: &SqlitePool, case_id: i64) -> Result<()> {
    sqlx::query("UPDATE mod_case SET active = 0 WHERE id = ?1")
        .bind(case_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Lists cases for a target user in a guild (newest first).
pub async fn list_cases_for_user(
    pool: &SqlitePool,
    guild_id: i64,
    target_user_id: i64,
    limit: i64,
) -> Result<Vec<ModCase>> {
    let rows = sqlx::query_as::<_, ModCase>(
        "SELECT * FROM mod_case
          WHERE guild_id = ?1 AND target_user_id = ?2
          ORDER BY id DESC LIMIT ?3",
    )
    .bind(guild_id)
    .bind(target_user_id)
    .bind(limit)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Records a warning linked to a case.
pub async fn add_warn(
    pool: &SqlitePool,
    guild_id: i64,
    case_id: i64,
    user_id: i64,
    mod_user_id: i64,
    reason: Option<&str>,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO warn (guild_id, case_id, user_id, mod_user_id, reason) VALUES (?1, ?2, ?3, ?4, ?5)",
    )
    .bind(guild_id)
    .bind(case_id)
    .bind(user_id)
    .bind(mod_user_id)
    .bind(reason)
    .execute(pool)
    .await?;
    Ok(())
}

/// Lists warnings for a user in a guild.
pub async fn list_warns(pool: &SqlitePool, guild_id: i64, user_id: i64) -> Result<Vec<WarnRow>> {
    let rows = sqlx::query_as::<_, WarnRow>(
        "SELECT id, case_id, reason, mod_user_id, created_at
           FROM warn WHERE guild_id = ?1 AND user_id = ?2 ORDER BY id DESC",
    )
    .bind(guild_id)
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Counts warnings of a user.
pub async fn count_warns(pool: &SqlitePool, guild_id: i64, user_id: i64) -> Result<i64> {
    let row: (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM warn WHERE guild_id = ?1 AND user_id = ?2")
            .bind(guild_id)
            .bind(user_id)
            .fetch_one(pool)
            .await?;
    Ok(row.0)
}

/// Deletes all warnings of a user (e.g. after appeal).
pub async fn clear_warns(pool: &SqlitePool, guild_id: i64, user_id: i64) -> Result<u64> {
    let res = sqlx::query("DELETE FROM warn WHERE guild_id = ?1 AND user_id = ?2")
        .bind(guild_id)
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(res.rows_affected())
}

/// Appends an audit-log entry.
pub async fn add_log(
    pool: &SqlitePool,
    guild_id: i64,
    case_id: Option<i64>,
    event_type: &str,
    details: serde_json::Value,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO mod_log (guild_id, case_id, event_type, details) VALUES (?1, ?2, ?3, ?4)",
    )
    .bind(guild_id)
    .bind(case_id)
    .bind(event_type)
    .bind(details.to_string())
    .execute(pool)
    .await?;
    Ok(())
}

/// Lists recent audit-log entries of a guild.
pub async fn list_log(pool: &SqlitePool, guild_id: i64, limit: i64) -> Result<Vec<ModLogEntry>> {
    let rows = sqlx::query_as::<_, ModLogEntry>(
        "SELECT * FROM mod_log WHERE guild_id = ?1 ORDER BY id DESC LIMIT ?2",
    )
    .bind(guild_id)
    .bind(limit)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// A rule-based auto-mod filter (`automod_rule` row).
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct AutomodRule {
    /// Rule id.
    pub id: i64,
    /// Guild scope.
    pub guild_id: i64,
    /// `word` | `invite`.
    pub rule_type: String,
    /// Hits within the window that trigger the action.
    pub threshold: i64,
    /// Time window in seconds.
    pub window_s: i64,
    /// `warn` | `timeout` | `kick` | `ban` | `none`.
    pub action: String,
    /// Rule-specific JSON, e.g. `{"words": ["foo", "bar"]}`.
    pub config: String,
    /// 1 = active, 0 = disabled.
    pub enabled: i64,
}

/// Creates an auto-mod rule and returns its id.
pub async fn create_automod_rule(
    pool: &SqlitePool,
    guild_id: i64,
    rule_type: &str,
    threshold: i64,
    window_s: i64,
    action: &str,
    config_json: &str,
) -> Result<i64> {
    let res = sqlx::query(
        "INSERT INTO automod_rule (guild_id, rule_type, threshold, window_s, action, config)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )
    .bind(guild_id)
    .bind(rule_type)
    .bind(threshold)
    .bind(window_s)
    .bind(action)
    .bind(config_json)
    .execute(pool)
    .await?;
    Ok(res.last_insert_rowid())
}

/// Lists all auto-mod rules of a guild.
pub async fn list_automod_rules(pool: &SqlitePool, guild_id: i64) -> Result<Vec<AutomodRule>> {
    let rows = sqlx::query_as::<_, AutomodRule>(
        "SELECT * FROM automod_rule WHERE guild_id = ?1 ORDER BY id",
    )
    .bind(guild_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Deletes an auto-mod rule. Returns true when a row was removed.
pub async fn delete_automod_rule(pool: &SqlitePool, guild_id: i64, id: i64) -> Result<bool> {
    let res = sqlx::query("DELETE FROM automod_rule WHERE guild_id = ?1 AND id = ?2")
        .bind(guild_id)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(res.rows_affected() > 0)
}
/// Records one automod rule hit for a user (rolling-window tracking).
///
/// Persisted so threshold checks survive worker restarts and are not
/// limited to a single tick cycle. `hit_at` defaults to now.
pub async fn record_automod_hit(
    pool: &SqlitePool,
    guild_id: i64,
    rule_id: i64,
    user_id: i64,
) -> Result<i64> {
    let res =
        sqlx::query("INSERT INTO automod_hit (guild_id, rule_id, user_id) VALUES (?1, ?2, ?3)")
            .bind(guild_id)
            .bind(rule_id)
            .bind(user_id)
            .execute(pool)
            .await?;
    Ok(res.last_insert_rowid())
}

/// Counts a user's hits for one rule within the last `window_s` seconds.
pub async fn count_automod_hits(
    pool: &SqlitePool,
    guild_id: i64,
    rule_id: i64,
    user_id: i64,
    window_s: i64,
) -> Result<i64> {
    let row: (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM automod_hit
          WHERE guild_id = ?1 AND rule_id = ?2 AND user_id = ?3
            AND hit_at >= datetime('now', ?4)",
    )
    .bind(guild_id)
    .bind(rule_id)
    .bind(user_id)
    .bind(format!("-{window_s} seconds"))
    .fetch_one(pool)
    .await?;
    Ok(row.0)
}

/// Deletes automod hits older than `window_s` seconds. Returns rows removed.
pub async fn prune_automod_hits(pool: &SqlitePool, window_s: i64) -> Result<u64> {
    let res = sqlx::query("DELETE FROM automod_hit WHERE hit_at < datetime('now', ?1)")
        .bind(format!("-{window_s} seconds"))
        .execute(pool)
        .await?;
    Ok(res.rows_affected())
}
/// Counts active moderation cases of a guild (stats collector).
pub async fn count_cases(pool: &SqlitePool, guild_id: i64) -> Result<i64> {
    let row: (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM mod_case WHERE guild_id = ?1 AND active = 1")
            .bind(guild_id)
            .fetch_one(pool)
            .await?;
    Ok(row.0)
}
