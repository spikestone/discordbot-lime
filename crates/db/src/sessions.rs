//! Session repository: opaque session tokens hashed at rest (SHA-256),
//! so a database leak does not yield usable sessions.

use sqlx::SqlitePool;
use tracing::info;

use shared::error::Result;

/// Session lifetime in hours.
const SESSION_TTL_HOURS: i64 = 24;

/// The user a validated session belongs to.
#[derive(Debug, Clone)]
pub struct SessionUser {
    /// Internal dashboard user id.
    pub user_id: i64,
    /// Discord snowflake.
    pub discord_user_id: i64,
    /// Discord username.
    pub username: String,
}

/// Creates a session for `user_id`; returns the raw token to hand to the
/// browser (only its SHA-256 hash is stored).
pub async fn create(pool: &SqlitePool, user_id: i64, ip: Option<&str>) -> Result<String> {
    let token = shared::crypto::random_token(32)?;
    let hash = shared::crypto::sha256_hex(token.as_bytes());
    let expires = (chrono::Utc::now() + chrono::Duration::hours(SESSION_TTL_HOURS))
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string();
    sqlx::query("INSERT INTO session (id, user_id, expires_at, ip) VALUES (?1, ?2, ?3, ?4)")
        .bind(hash)
        .bind(user_id)
        .bind(expires)
        .bind(ip)
        .execute(pool)
        .await?;
    info!(user_id, "session created");
    Ok(token)
}

/// Validates a raw token and returns its user, or `None` when invalid,
/// expired, or revoked.
pub async fn validate(pool: &SqlitePool, token: &str) -> Result<Option<SessionUser>> {
    let hash = shared::crypto::sha256_hex(token.as_bytes());
    let row: Option<(i64, i64, String)> = sqlx::query_as(
        "SELECT s.user_id, u.discord_user_id, u.username
           FROM session s
           JOIN dashboard_user u ON u.id = s.user_id
          WHERE s.id = ?1
            AND s.revoked_at IS NULL
            AND s.expires_at > strftime('%Y-%m-%dT%H:%M:%SZ','now')",
    )
    .bind(hash)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|(user_id, discord_user_id, username)| SessionUser {
        user_id,
        discord_user_id,
        username,
    }))
}

/// Revokes a single session by raw token.
pub async fn revoke(pool: &SqlitePool, token: &str) -> Result<()> {
    let hash = shared::crypto::sha256_hex(token.as_bytes());
    sqlx::query(
        "UPDATE session SET revoked_at = strftime('%Y-%m-%dT%H:%M:%SZ','now') WHERE id = ?1",
    )
    .bind(hash)
    .execute(pool)
    .await?;
    Ok(())
}

/// Revokes all sessions of a user (e.g. after password/2FA change).
pub async fn revoke_all_for_user(pool: &SqlitePool, user_id: i64) -> Result<()> {
    sqlx::query(
        "UPDATE session SET revoked_at = strftime('%Y-%m-%dT%H:%M:%SZ','now')
          WHERE user_id = ?1 AND revoked_at IS NULL",
    )
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Deletes expired/revoked sessions (maintenance job).
pub async fn purge_expired(pool: &SqlitePool) -> Result<u64> {
    let res = sqlx::query(
        "DELETE FROM session
          WHERE revoked_at IS NOT NULL
             OR expires_at <= strftime('%Y-%m-%dT%H:%M:%SZ','now')",
    )
    .execute(pool)
    .await?;
    Ok(res.rows_affected())
}
