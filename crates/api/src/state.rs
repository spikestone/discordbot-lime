//! Shared HTTP application state.

use std::sync::Arc;

use shared::config::Config;
use sqlx::SqlitePool;

/// Shared application state for the HTTP server.
#[derive(Clone)]
pub struct AppState {
    /// Database connection pool.
    pub pool: Arc<SqlitePool>,
    /// Application version string.
    pub version: String,
    /// Validated application configuration.
    pub config: Arc<Config>,
}

/// Convenience constructor for the shared state.
#[must_use]
pub fn app_state(pool: Arc<SqlitePool>, version: impl Into<String>, config: Config) -> AppState {
    AppState {
        pool,
        version: version.into(),
        config: Arc::new(config),
    }
}
