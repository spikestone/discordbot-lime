//! Guild/server registry repository (server enablement + isolation).

use sqlx::SqlitePool;
use tracing::info;

use shared::error::Result;

/// A row of the `server` table.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ServerRow {
    /// Discord guild snowflake.
    pub guild_id: i64,
    /// 1 = bot active in this guild, 0 = pending approval.
    pub enabled: i64,
    /// Dashboard user id of the approving owner (if any).
    pub owner_dashboard_user_id: Option<i64>,
    /// `"de"` or `"en"`.
    pub language: String,
    /// 1 = maintenance mode (bot only answers admins).
    pub maintenance_mode: i64,
    /// Channel for moderation logs.
    pub mod_log_channel_id: Option<i64>,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
    /// ISO-8601 timestamp when the server was enabled.
    pub enabled_at: Option<String>,
}

/// Registers a guild on first sight, disabled until an owner approves it.
///
/// Idempotent: re-joining does not re-enable or reset an existing row.
pub async fn register_guild(pool: &SqlitePool, guild_id: i64) -> Result<()> {
    sqlx::query("INSERT OR IGNORE INTO server (guild_id, enabled) VALUES (?1, 0)")
        .bind(guild_id)
        .execute(pool)
        .await?;
    info!(guild_id, "guild registered (pending approval)");
    Ok(())
}

/// Enables or disables a guild.
pub async fn set_enabled(
    pool: &SqlitePool,
    guild_id: i64,
    enabled: bool,
    owner_dashboard_user_id: Option<i64>,
) -> Result<()> {
    let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    sqlx::query(
        "UPDATE server
            SET enabled = ?2,
                owner_dashboard_user_id = COALESCE(?3, owner_dashboard_user_id),
                enabled_at = CASE WHEN ?2 = 1 THEN ?4 ELSE enabled_at END
          WHERE guild_id = ?1",
    )
    .bind(guild_id)
    .bind(i64::from(enabled))
    .bind(owner_dashboard_user_id)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(())
}

/// Sets maintenance mode for a guild.
pub async fn set_maintenance(pool: &SqlitePool, guild_id: i64, enabled: bool) -> Result<()> {
    sqlx::query("UPDATE server SET maintenance_mode = ?2 WHERE guild_id = ?1")
        .bind(guild_id)
        .bind(i64::from(enabled))
        .execute(pool)
        .await?;
    Ok(())
}

/// Sets the moderation log channel.
pub async fn set_mod_log_channel(
    pool: &SqlitePool,
    guild_id: i64,
    channel_id: Option<i64>,
) -> Result<()> {
    sqlx::query("UPDATE server SET mod_log_channel_id = ?2 WHERE guild_id = ?1")
        .bind(guild_id)
        .bind(channel_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Sets the dashboard language of a guild.
pub async fn set_language(pool: &SqlitePool, guild_id: i64, language: &str) -> Result<()> {
    sqlx::query("UPDATE server SET language = ?2 WHERE guild_id = ?1")
        .bind(guild_id)
        .bind(language)
        .execute(pool)
        .await?;
    Ok(())
}

/// Returns one guild row, if known.
pub async fn get(pool: &SqlitePool, guild_id: i64) -> Result<Option<ServerRow>> {
    let row = sqlx::query_as::<_, ServerRow>("SELECT * FROM server WHERE guild_id = ?1")
        .bind(guild_id)
        .fetch_optional(pool)
        .await?;
    Ok(row)
}

/// Returns all guild rows (dashboard view).
pub async fn list_all(pool: &SqlitePool) -> Result<Vec<ServerRow>> {
    let rows = sqlx::query_as::<_, ServerRow>("SELECT * FROM server ORDER BY guild_id")
        .fetch_all(pool)
        .await?;
    Ok(rows)
}

/// Returns only enabled guilds (bot runtime view — guild isolation).
pub async fn list_enabled(pool: &SqlitePool) -> Result<Vec<ServerRow>> {
    let rows =
        sqlx::query_as::<_, ServerRow>("SELECT * FROM server WHERE enabled = 1 ORDER BY guild_id")
            .fetch_all(pool)
            .await?;
    Ok(rows)
}

/// Removes a guild and cascades to all guild-scoped rows.
pub async fn remove(pool: &SqlitePool, guild_id: i64) -> Result<()> {
    sqlx::query("DELETE FROM server WHERE guild_id = ?1")
        .bind(guild_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// True when the guild is registered AND enabled.
pub async fn is_enabled(pool: &SqlitePool, guild_id: i64) -> Result<bool> {
    let row: Option<(i64,)> =
        sqlx::query_as("SELECT enabled FROM server WHERE guild_id = ?1 AND enabled = 1")
            .bind(guild_id)
            .fetch_optional(pool)
            .await?;
    Ok(row.is_some())
}
