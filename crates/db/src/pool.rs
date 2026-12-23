//! SQLite pool creation and migration running.

use std::path::Path;
use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions};
use tracing::{info, warn};

use shared::error::{AppError, Result};

/// Creates a bounded SQLite connection pool.
///
/// The database file (if the URL points at one) is created on demand.
/// Foreign keys are enforced per connection and the busy timeout keeps
/// concurrent writers from failing immediately.
pub async fn create_pool(database_url: &str) -> Result<SqlitePool> {
    let mut options: SqliteConnectOptions = database_url
        .parse()
        .map_err(|e| AppError::Config(format!("invalid DATABASE_URL: {e}")))?;

    options = options
        .create_if_missing(true)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(10));

    // WAL and directory pre-creation only make sense for file-backed databases.
    if let Some(file) = sqlite_file_path(database_url) {
        options = options.journal_mode(SqliteJournalMode::Wal);
        if let Some(parent) = file.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)
                .map_err(|e| AppError::Config(format!("cannot create database directory: {e}")))?;
        }
    }

    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .min_connections(1)
        .acquire_timeout(Duration::from_secs(10))
        .idle_timeout(Duration::from_secs(600))
        .max_lifetime(Duration::from_secs(3600))
        .connect_with(options)
        .await
        .map_err(|e| AppError::subsystem("db", e))?;

    info!("database connection pool established");
    Ok(pool)
}

/// Extracts the file path of a file-backed `sqlite://` URL.
///
/// Returns `None` for in-memory databases (`sqlite::memory:`,
/// `sqlite::memory:?cache=shared`, `?mode=memory`, …) and bare URLs.
fn sqlite_file_path(database_url: &str) -> Option<&Path> {
    let path = database_url
        .trim_start_matches("sqlite://")
        .trim_start_matches("sqlite:")
        .split('?')
        .next()
        .filter(|p| !p.is_empty() && *p != ":memory:")?;
    // `?mode=memory` without an explicit path is in-memory as well.
    if database_url.contains("mode=memory") {
        return None;
    }
    Some(Path::new(path))
}

/// Runs all pending sqlx migrations (embedded via `sqlx::migrate!`).
pub async fn run_migrations(pool: &SqlitePool) -> Result<()> {
    let mut runner = sqlx::migrate!("../../migrations");
    runner.set_ignore_missing(true);
    runner
        .run(pool)
        .await
        .map_err(|e| AppError::subsystem("db-migrations", e))?;
    info!("database migrations applied");
    Ok(())
}

/// Simple connectivity check used by the health endpoint.
pub async fn ping(pool: &SqlitePool) -> Result<()> {
    sqlx::query("SELECT 1").execute(pool).await.map_err(|e| {
        warn!(error = %e, "database ping failed");
        AppError::subsystem("db-ping", e)
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    // Unwrapping is idiomatic in tests; production code stays lint-clean.
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[tokio::test]
    async fn invalid_url_is_rejected() {
        // Unknown `mode` value makes the SQLite URL parser fail.
        let result = create_pool("sqlite::memory:?mode=bogus").await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn migrations_apply_to_fresh_in_memory_database() {
        // Shared-cache in-memory DB so all pooled connections see one database.
        let pool = create_pool("sqlite::memory:?cache=shared")
            .await
            .expect("pool");
        run_migrations(&pool).await.expect("migrations");
        ping(&pool).await.expect("ping");

        // Sanity-check that representative tables from every section exist.
        for table in [
            "server",
            "dashboard_user",
            "session",
            "moderation_config",
            "mod_case",
            "ticket",
            "ticket_escalation",
            "xp_profile",
            "giveaway",
            "security_event",
            "api_key",
            "backup",
            "system_info",
        ] {
            let count: (i64,) = sqlx::query_as(&format!(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='{table}'"
            ))
            .fetch_one(&pool)
            .await
            .expect("query");
            assert_eq!(count.0, 1, "table {table} missing");
        }
    }
}
