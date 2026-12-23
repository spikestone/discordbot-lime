//! Security repository: lockdowns, whitelists, and security events.

use sqlx::SqlitePool;

use shared::error::Result;

/// Lockdown state row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Lockdown {
    /// Guild scope.
    pub guild_id: i64,
    /// 1 = locked down.
    pub locked: i64,
    /// ISO-8601 lock time.
    pub locked_at: Option<String>,
    /// Who locked it.
    pub locked_by: Option<i64>,
    /// Reason.
    pub reason: Option<String>,
}

/// Sets (or clears) the guild lockdown state.
pub async fn set_lockdown(
    pool: &SqlitePool,
    guild_id: i64,
    locked: bool,
    locked_by: Option<i64>,
    reason: Option<&str>,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO lockdown_state (guild_id, locked, locked_at, locked_by, reason)
         VALUES (?1, ?2, CASE WHEN ?2 = 1 THEN strftime('%Y-%m-%dT%H:%M:%SZ','now') END, ?3, ?4)
         ON CONFLICT (guild_id) DO UPDATE SET
            locked = excluded.locked,
            locked_at = CASE WHEN excluded.locked = 1 THEN excluded.locked_at ELSE NULL END,
            locked_by = excluded.locked_by,
            reason = excluded.reason",
    )
    .bind(guild_id)
    .bind(i64::from(locked))
    .bind(locked_by)
    .bind(reason)
    .execute(pool)
    .await?;
    Ok(())
}

/// Loads the lockdown state of a guild.
pub async fn get_lockdown(pool: &SqlitePool, guild_id: i64) -> Result<Option<Lockdown>> {
    let row = sqlx::query_as::<_, Lockdown>("SELECT * FROM lockdown_state WHERE guild_id = ?1")
        .bind(guild_id)
        .fetch_optional(pool)
        .await?;
    Ok(row)
}

/// True when the guild is currently locked down.
pub async fn is_locked(pool: &SqlitePool, guild_id: i64) -> Result<bool> {
    let row: Option<(i64,)> =
        sqlx::query_as("SELECT locked FROM lockdown_state WHERE guild_id = ?1 AND locked = 1")
            .bind(guild_id)
            .fetch_optional(pool)
            .await?;
    Ok(row.is_some())
}

/// Adds a user to the guild whitelist (exempt from lockdown/automod).
pub async fn add_whitelist(
    pool: &SqlitePool,
    guild_id: i64,
    user_id: i64,
    added_by: Option<i64>,
) -> Result<()> {
    sqlx::query(
        "INSERT OR IGNORE INTO whitelist (guild_id, user_id, added_by) VALUES (?1, ?2, ?3)",
    )
    .bind(guild_id)
    .bind(user_id)
    .bind(added_by)
    .execute(pool)
    .await?;
    Ok(())
}

/// Removes a user from the whitelist.
pub async fn remove_whitelist(pool: &SqlitePool, guild_id: i64, user_id: i64) -> Result<()> {
    sqlx::query("DELETE FROM whitelist WHERE guild_id = ?1 AND user_id = ?2")
        .bind(guild_id)
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// True when the user is whitelisted in the guild.
pub async fn is_whitelisted(pool: &SqlitePool, guild_id: i64, user_id: i64) -> Result<bool> {
    let row: Option<(i64,)> =
        sqlx::query_as("SELECT user_id FROM whitelist WHERE guild_id = ?1 AND user_id = ?2")
            .bind(guild_id)
            .bind(user_id)
            .fetch_optional(pool)
            .await?;
    Ok(row.is_some())
}

/// Lists whitelist entries of a guild.
pub async fn list_whitelist(pool: &SqlitePool, guild_id: i64) -> Result<Vec<i64>> {
    let rows: Vec<(i64,)> = sqlx::query_as("SELECT user_id FROM whitelist WHERE guild_id = ?1")
        .bind(guild_id)
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().map(|(u,)| u).collect())
}

/// Records a security event (raid detection, link purge, …).
pub async fn record_event(
    pool: &SqlitePool,
    guild_id: i64,
    event_type: &str,
    user_id: Option<i64>,
    action_taken: Option<&str>,
    details: serde_json::Value,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO security_event (guild_id, event_type, user_id, action_taken, details)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )
    .bind(guild_id)
    .bind(event_type)
    .bind(user_id)
    .bind(action_taken)
    .bind(details.to_string())
    .execute(pool)
    .await?;
    Ok(())
}

/// Lists recent security events of a guild.
#[allow(clippy::type_complexity)]
pub async fn list_events(
    pool: &SqlitePool,
    guild_id: i64,
    limit: i64,
) -> Result<Vec<(String, Option<i64>, Option<String>, String, String)>> {
    let rows: Vec<(String, Option<i64>, Option<String>, String, String)> = sqlx::query_as(
        "SELECT event_type, user_id, action_taken, details, created_at
           FROM security_event WHERE guild_id = ?1 ORDER BY id DESC LIMIT ?2",
    )
    .bind(guild_id)
    .bind(limit)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Counts guild joins in the last hour (anti-raid).
pub async fn joins_last_hour(pool: &SqlitePool, guild_id: i64) -> Result<i64> {
    let row: (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM security_event
          WHERE guild_id = ?1
            AND event_type IN ('guild_join', 'member_join', 'member_join_young')
            AND created_at > strftime('%Y-%m-%dT%H:%M:%SZ','now','-1 hour')",
    )
    .bind(guild_id)
    .fetch_one(pool)
    .await?;
    Ok(row.0)
}
/// Counts security events of one type since an ISO-8601 timestamp.
///
/// Used by the anti-raid auto-lockdown to compute the young-account ratio.
pub async fn count_events_since(
    pool: &SqlitePool,
    guild_id: i64,
    event_type: &str,
    since: &str,
) -> Result<i64> {
    let row: (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM security_event
          WHERE guild_id = ?1 AND event_type = ?2 AND created_at >= ?3",
    )
    .bind(guild_id)
    .bind(event_type)
    .bind(since)
    .fetch_one(pool)
    .await?;
    Ok(row.0)
}
