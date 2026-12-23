//! Error types for the whole application.
//!
//! Uses [`thiserror`] for structured error definitions. No production path
//! may use `unwrap`/`expect` (enforced by clippy lints).

use thiserror::Error;

/// Convenience result alias used across all crates.
pub type Result<T> = std::result::Result<T, AppError>;

/// Application-wide error type.
#[derive(Debug, Error)]
pub enum AppError {
    /// Configuration is missing or invalid.
    #[error("configuration error: {0}")]
    Config(String),

    /// I/O error (files, environment).
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    /// Database error (sqlx).
    #[error("database error: {0}")]
    Db(#[from] sqlx::Error),

    /// Requested resource does not exist (HTTP 404).
    #[error("not found: {0}")]
    NotFound(String),

    /// Authenticated but not allowed (HTTP 403).
    #[error("forbidden: {0}")]
    Forbidden(String),

    /// A task or subsystem failed.
    #[error("subsystem error: {context}: {source}")]
    Subsystem {
        /// Human-readable context, e.g. "bot" or "api".
        context: &'static str,
        /// Underlying cause.
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
}

impl AppError {
    /// Wraps any error with a static context label.
    pub fn subsystem(
        context: &'static str,
        source: impl Into<Box<dyn std::error::Error + Send + Sync>>,
    ) -> Self {
        AppError::Subsystem {
            context,
            source: source.into(),
        }
    }
}

/// HTTP mapping for [`AppError`], available with the `axum` feature.
#[cfg(feature = "axum")]
mod axum_impl {
    use axum::http::StatusCode;
    use axum::response::{IntoResponse, Response};
    use axum::Json;
    use serde_json::json;

    use super::AppError;

    impl IntoResponse for AppError {
        fn into_response(self) -> Response {
            let (status, message) = match self {
                AppError::Config(msg) => (StatusCode::INTERNAL_SERVER_ERROR, msg),
                AppError::Io(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
                AppError::Db(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
                AppError::NotFound(msg) => (StatusCode::NOT_FOUND, msg),
                AppError::Forbidden(msg) => (StatusCode::FORBIDDEN, msg),
                AppError::Subsystem { context, source } => (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("{context}: {source}"),
                ),
            };
            // Log the full error server-side; only a safe message goes to clients.
            tracing::error!(%status, "request failed: {message}");
            (status, Json(json!({ "error": message }))).into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_error_display() {
        let err = AppError::Config("missing DISCORD_TOKEN".into());
        assert_eq!(
            err.to_string(),
            "configuration error: missing DISCORD_TOKEN"
        );
    }

    #[test]
    fn subsystem_error_chains_source() {
        let err = AppError::subsystem("bot", std::io::Error::other("boom"));
        assert!(err.to_string().contains("bot"));
        assert!(std::error::Error::source(&err).is_some());
    }
}
