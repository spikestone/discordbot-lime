//! System repository: API keys, backups, notifications, module config,
//! and key/value system info.

use sqlx::SqlitePool;

use shared::error::Result;

/// An API key row (hash only, never the plaintext).
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ApiKeyRow {
    /// Key id.
    pub id: i64,
    /// Human-readable name.
    pub name: String,
    /// SHA-256 hash of the key.
    pub key_hash: String,
    /// JSON array of scopes.
    pub scopes: String,
    /// Optional guild restriction.
    pub guild_id: Option<i64>,
    /// ISO-8601 expiry.
    pub expires_at: Option<String>,
    /// ISO-8601 revocation time.
    pub revoked_at: Option<String>,
    /// ISO-8601 last use.
    pub last_used_at: Option<String>,
    /// ISO-8601 creation time.
    pub created_at: String,
}

/// Result of creating an API key: the row plus the one-time plaintext.
pub struct CreatedApiKey {
    /// Database id.
    pub id: i64,
    /// Plaintext key (shown once).
    pub plaintext: String,
}

/// Creates an API key; returns id + one-time plaintext.
pub async fn create_api_key(
    pool: &SqlitePool,
    name: &str,
    scopes: &[String],
    guild_id: Option<i64>,
    expires_at: Option<&str>,
    created_by: Option<i64>,
) -> Result<CreatedApiKey> {
    let plaintext = format!("dlb_{}", shared::crypto::random_token(24)?);
    let hash = shared::crypto::sha256_hex(plaintext.as_bytes());
    let res = sqlx::query(
        "INSERT INTO api_key (name, key_hash, scopes, guild_id, expires_at, created_by)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )
    .bind(name)
    .bind(hash)
    .bind(
        serde_json::Value::Array(
            scopes
                .iter()
                .map(|s| serde_json::Value::String((*s).to_string()))
                .collect(),
        )
        .to_string(),
    )
    .bind(guild_id)
    .bind(expires_at)
    .bind(created_by)
    .execute(pool)
    .await?;
    Ok(CreatedApiKey {
        id: res.last_insert_rowid(),
        plaintext,
    })
}

/// Validates a plaintext key; returns the row when valid (not revoked/expired).
pub async fn validate_api_key(pool: &SqlitePool, plaintext: &str) -> Result<Option<ApiKeyRow>> {
    let hash = shared::crypto::sha256_hex(plaintext.as_bytes());
    let row = sqlx::query_as::<_, ApiKeyRow>(
        "SELECT * FROM api_key
          WHERE key_hash = ?1
            AND revoked_at IS NULL
            AND (expires_at IS NULL OR expires_at > strftime('%Y-%m-%dT%H:%M:%SZ','now'))",
    )
    .bind(hash)
    .fetch_optional(pool)
    .await?;
    if let Some(row) = &row {
        sqlx::query(
            "UPDATE api_key SET last_used_at = strftime('%Y-%m-%dT%H:%M:%SZ','now') WHERE id = ?1",
        )
        .bind(row.id)
        .execute(pool)
        .await?;
    }
    Ok(row)
}

/// Lists API keys (without plaintext).
pub async fn list_api_keys(pool: &SqlitePool) -> Result<Vec<ApiKeyRow>> {
    let rows = sqlx::query_as::<_, ApiKeyRow>("SELECT * FROM api_key ORDER BY id DESC")
        .fetch_all(pool)
        .await?;
    Ok(rows)
}

/// Revokes an API key.
pub async fn revoke_api_key(pool: &SqlitePool, id: i64) -> Result<()> {
    sqlx::query(
        "UPDATE api_key SET revoked_at = strftime('%Y-%m-%dT%H:%M:%SZ','now') WHERE id = ?1",
    )
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Deletes an API key row.
pub async fn delete_api_key(pool: &SqlitePool, id: i64) -> Result<()> {
    sqlx::query("DELETE FROM api_key WHERE id = ?1")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Records a backup run.
pub async fn record_backup(
    pool: &SqlitePool,
    filename: &str,
    sha256: &str,
    size_bytes: i64,
    backup_type: &str,
) -> Result<i64> {
    let res = sqlx::query(
        "INSERT INTO backup (filename, sha256, size_bytes, backup_type) VALUES (?1, ?2, ?3, ?4)",
    )
    .bind(filename)
    .bind(sha256)
    .bind(size_bytes)
    .bind(backup_type)
    .execute(pool)
    .await?;
    Ok(res.last_insert_rowid())
}

/// Marks a backup as success or failed.
pub async fn finish_backup(
    pool: &SqlitePool,
    id: i64,
    success: bool,
    error: Option<&str>,
) -> Result<()> {
    sqlx::query("UPDATE backup SET status = ?2, error = ?3 WHERE id = ?1")
        .bind(id)
        .bind(if success { "success" } else { "failed" })
        .bind(error)
        .execute(pool)
        .await?;
    Ok(())
}

/// Lists backups (newest first).
pub async fn list_backups(
    pool: &SqlitePool,
    limit: i64,
) -> Result<Vec<(String, String, i64, String, String, String)>> {
    let rows: Vec<(String, String, i64, String, String, String)> = sqlx::query_as(
        "SELECT filename, sha256, size_bytes, backup_type, status, created_at
           FROM backup ORDER BY id DESC LIMIT ?1",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Creates a notification.
pub async fn notify(
    pool: &SqlitePool,
    guild_id: Option<i64>,
    kind: &str,
    severity: &str,
    title: &str,
    message: &str,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO notification (guild_id, kind, severity, title, message) VALUES (?1, ?2, ?3, ?4, ?5)",
    )
    .bind(guild_id)
    .bind(kind)
    .bind(severity)
    .bind(title)
    .bind(message)
    .execute(pool)
    .await?;
    Ok(())
}

/// Lists recent notifications (optionally filtered by guild).
#[allow(clippy::type_complexity)]
pub async fn list_notifications(
    pool: &SqlitePool,
    guild_id: Option<i64>,
    limit: i64,
) -> Result<
    Vec<(
        i64,
        Option<i64>,
        String,
        String,
        String,
        String,
        i64,
        String,
    )>,
> {
    let rows: Vec<(
        i64,
        Option<i64>,
        String,
        String,
        String,
        String,
        i64,
        String,
    )> = match guild_id {
        Some(g) => {
            sqlx::query_as(
                "SELECT id, guild_id, kind, severity, title, message, read, created_at
               FROM notification WHERE guild_id = ?1 OR guild_id IS NULL
              ORDER BY id DESC LIMIT ?2",
            )
            .bind(g)
            .bind(limit)
            .fetch_all(pool)
            .await?
        }
        None => {
            sqlx::query_as(
                "SELECT id, guild_id, kind, severity, title, message, read, created_at
               FROM notification ORDER BY id DESC LIMIT ?1",
            )
            .bind(limit)
            .fetch_all(pool)
            .await?
        }
    };
    Ok(rows)
}

/// Marks notifications as read.
pub async fn mark_notifications_read(pool: &SqlitePool, ids: &[i64]) -> Result<()> {
    for id in ids {
        sqlx::query("UPDATE notification SET read = 1 WHERE id = ?1")
            .bind(id)
            .execute(pool)
            .await?;
    }
    Ok(())
}

/// Enables/disables a module for a guild and merges its JSON config.
pub async fn set_module(
    pool: &SqlitePool,
    guild_id: i64,
    module_key: &str,
    enabled: bool,
    config: &serde_json::Value,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO module (guild_id, module_key, enabled, config) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (guild_id, module_key) DO UPDATE SET
            enabled = excluded.enabled,
            config = excluded.config",
    )
    .bind(guild_id)
    .bind(module_key)
    .bind(i64::from(enabled))
    .bind(config.to_string())
    .execute(pool)
    .await?;
    Ok(())
}

/// Lists modules of a guild.
pub async fn list_modules(pool: &SqlitePool, guild_id: i64) -> Result<Vec<(String, i64, String)>> {
    let rows: Vec<(String, i64, String)> = sqlx::query_as(
        "SELECT module_key, enabled, config FROM module WHERE guild_id = ?1 ORDER BY module_key",
    )
    .bind(guild_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Stores a system key/value pair.
pub async fn set_system_info(pool: &SqlitePool, key: &str, value: &str) -> Result<()> {
    sqlx::query(
        "INSERT INTO system_info (key, value, updated_at)
         VALUES (?1, ?2, strftime('%Y-%m-%dT%H:%M:%SZ','now'))
         ON CONFLICT (key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
    )
    .bind(key)
    .bind(value)
    .execute(pool)
    .await?;
    Ok(())
}

/// Loads a system key/value pair.
pub async fn get_system_info(pool: &SqlitePool, key: &str) -> Result<Option<String>> {
    let row: Option<(String,)> = sqlx::query_as("SELECT value FROM system_info WHERE key = ?1")
        .bind(key)
        .fetch_optional(pool)
        .await?;
    Ok(row.map(|(v,)| v))
}
/// One pending/sent outbox row for Discord delivery.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct OutboxRow {
    /// Row id.
    pub id: i64,
    /// Target Discord channel.
    pub channel_id: i64,
    /// Message content.
    pub content: String,
    /// ISO-8601 enqueue time.
    pub created_at: String,
    /// ISO-8601 send time (NULL while pending).
    pub sent_at: Option<String>,
}

/// Enqueues a Discord message for delivery by the bot (worker side).
pub async fn enqueue_discord_message(
    pool: &SqlitePool,
    channel_id: i64,
    content: &str,
) -> Result<i64> {
    let res = sqlx::query("INSERT INTO discord_outbox (channel_id, content) VALUES (?1, ?2)")
        .bind(channel_id)
        .bind(content)
        .execute(pool)
        .await?;
    Ok(res.last_insert_rowid())
}

/// Lists pending outbox messages (oldest first).
pub async fn list_pending_outbox(pool: &SqlitePool, limit: i64) -> Result<Vec<OutboxRow>> {
    let rows = sqlx::query_as::<_, OutboxRow>(
        "SELECT * FROM discord_outbox WHERE sent_at IS NULL ORDER BY id LIMIT ?1",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Marks an outbox message as sent.
pub async fn mark_outbox_sent(pool: &SqlitePool, id: i64) -> Result<()> {
    sqlx::query(
        "UPDATE discord_outbox SET sent_at = strftime('%Y-%m-%dT%H:%M:%SZ','now') WHERE id = ?1",
    )
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Deletes sent outbox messages older than `before` (ISO-8601).
pub async fn prune_outbox(pool: &SqlitePool, before: &str) -> Result<u64> {
    let res = sqlx::query("DELETE FROM discord_outbox WHERE sent_at IS NOT NULL AND sent_at < ?1")
        .bind(before)
        .execute(pool)
        .await?;
    Ok(res.rows_affected())
}
/// Loads one module's JSON config, if the module row exists.
pub async fn get_module_config(
    pool: &SqlitePool,
    guild_id: i64,
    module_key: &str,
) -> Result<Option<serde_json::Value>> {
    let row: Option<(String,)> =
        sqlx::query_as("SELECT config FROM module WHERE guild_id = ?1 AND module_key = ?2")
            .bind(guild_id)
            .bind(module_key)
            .fetch_optional(pool)
            .await?;
    Ok(row.map(|(config,)| serde_json::from_str(&config).unwrap_or_default()))
}
