//! Dashboard user repository (Discord identity, 2FA secret storage).

use sqlx::SqlitePool;

use shared::error::Result;

/// A row of the `dashboard_user` table.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct DashboardUser {
    /// Internal autoincrement id.
    pub id: i64,
    /// Discord snowflake.
    pub discord_user_id: i64,
    /// Discord username (display hint only).
    pub username: String,
    /// Discord avatar hash.
    pub avatar_hash: Option<String>,
    /// AES-GCM encrypted TOTP secret (base64 inside).
    pub totp_secret_encrypted: Option<Vec<u8>>,
    /// 1 = TOTP 2FA active.
    pub totp_enabled: i64,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
    /// ISO-8601 last login.
    pub last_login_at: Option<String>,
}

/// Inserts or refreshes a dashboard user from Discord OAuth data.
///
/// Returns the internal user id.
pub async fn upsert_from_discord(
    pool: &SqlitePool,
    discord_user_id: i64,
    username: &str,
    avatar_hash: Option<&str>,
) -> Result<i64> {
    let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    sqlx::query(
        "INSERT INTO dashboard_user (discord_user_id, username, avatar_hash, last_login_at)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (discord_user_id) DO UPDATE SET
             username = excluded.username,
             avatar_hash = COALESCE(excluded.avatar_hash, dashboard_user.avatar_hash),
             last_login_at = excluded.last_login_at",
    )
    .bind(discord_user_id)
    .bind(username)
    .bind(avatar_hash)
    .bind(now)
    .execute(pool)
    .await?;
    let row: (i64,) = sqlx::query_as("SELECT id FROM dashboard_user WHERE discord_user_id = ?1")
        .bind(discord_user_id)
        .fetch_one(pool)
        .await?;
    Ok(row.0)
}

/// Loads a dashboard user by internal id.
pub async fn get_by_id(pool: &SqlitePool, id: i64) -> Result<Option<DashboardUser>> {
    let row = sqlx::query_as::<_, DashboardUser>("SELECT * FROM dashboard_user WHERE id = ?1")
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(row)
}

/// Loads a dashboard user by Discord id.
pub async fn get_by_discord_id(
    pool: &SqlitePool,
    discord_user_id: i64,
) -> Result<Option<DashboardUser>> {
    let row = sqlx::query_as::<_, DashboardUser>(
        "SELECT * FROM dashboard_user WHERE discord_user_id = ?1",
    )
    .bind(discord_user_id)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

/// Lists all dashboard users (bot-owner view).
pub async fn list_all(pool: &SqlitePool) -> Result<Vec<DashboardUser>> {
    let rows = sqlx::query_as::<_, DashboardUser>("SELECT * FROM dashboard_user ORDER BY id")
        .fetch_all(pool)
        .await?;
    Ok(rows)
}

/// Stores the (already encrypted) TOTP secret and enables 2FA.
pub async fn set_totp_secret(
    pool: &SqlitePool,
    user_id: i64,
    secret_encrypted: &[u8],
    enabled: bool,
) -> Result<()> {
    sqlx::query(
        "UPDATE dashboard_user
            SET totp_secret_encrypted = ?2, totp_enabled = ?3
          WHERE id = ?1",
    )
    .bind(user_id)
    .bind(secret_encrypted)
    .bind(i64::from(enabled))
    .execute(pool)
    .await?;
    Ok(())
}

/// Deletes a dashboard user (and via FK their sessions/roles).
pub async fn delete(pool: &SqlitePool, user_id: i64) -> Result<()> {
    sqlx::query("DELETE FROM dashboard_user WHERE id = ?1")
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(())
}
