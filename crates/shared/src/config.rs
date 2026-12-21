//! Application configuration loaded from environment variables.
//!
//! Secrets are wrapped in [`secrecy::SecretString`] so they are never
//! accidentally printed or logged.

use std::env;
use std::net::SocketAddr;
use std::str::FromStr;

use secrecy::{ExposeSecret, SecretString};

use crate::error::{AppError, Result};

/// Fully validated application configuration.
#[derive(Debug, Clone)]
pub struct Config {
    /// SQLite database URL (e.g. `sqlite://data/bot.db`; file is created on demand).
    pub database_url: SecretString,
    /// Discord bot token.
    pub discord_token: SecretString,
    /// Address the dashboard/API server binds to (LAN only).
    pub dashboard_bind: SocketAddr,
    /// Optional: OAuth2 client id for Discord login.
    pub oauth2_client_id: Option<String>,
    /// Optional: OAuth2 client secret for Discord login.
    pub oauth2_client_secret: Option<SecretString>,
    /// Optional: AES-GCM key (base64, 32 bytes) for encrypted secrets at rest.
    pub encryption_key: Option<SecretString>,
    /// Comma-separated Discord user ids of global bot owners.
    pub bot_owner_ids: Vec<u64>,
    /// Log level filter (RUST_LOG style).
    pub log_level: String,
}

impl Config {
    /// Loads configuration from the process environment.
    ///
    /// Call [`dotenvy::dotenv`] beforehand if a `.env` file should be used.
    pub fn from_env() -> Result<Self> {
        Self::from_env_source(|key| env::var(key).ok())
    }

    /// Testable core: reads configuration through the given lookup function.
    fn from_env_source<F>(lookup: F) -> Result<Self>
    where
        F: Fn(&str) -> Option<String>,
    {
        let get = |key: &str| -> Result<SecretString> {
            lookup(key)
                .filter(|v| !v.trim().is_empty())
                .map(SecretString::new)
                .ok_or_else(|| {
                    AppError::Config(format!("missing required environment variable {key}"))
                })
        };
        let get_opt = |key: &str| lookup(key).filter(|v| !v.trim().is_empty());

        let database_url = get("DATABASE_URL")?;
        let discord_token = get("DISCORD_TOKEN")?;

        let dashboard_bind =
            get_opt("DASHBOARD_BIND").unwrap_or_else(|| "0.0.0.0:8080".to_string());
        let dashboard_bind = SocketAddr::from_str(&dashboard_bind).map_err(|e| {
            AppError::Config(format!("invalid DASHBOARD_BIND '{dashboard_bind}': {e}"))
        })?;

        let bot_owner_ids = get_opt("BOT_OWNER_IDS")
            .map(|v| {
                v.split(',')
                    .filter_map(|s| s.trim().parse::<u64>().ok())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        Ok(Config {
            database_url,
            discord_token,
            dashboard_bind,
            oauth2_client_id: get_opt("OAUTH2_CLIENT_ID"),
            oauth2_client_secret: get_opt("OAUTH2_CLIENT_SECRET").map(SecretString::new),
            encryption_key: get_opt("ENCRYPTION_KEY").map(SecretString::new),
            bot_owner_ids,
            log_level: get_opt("LOG_LEVEL").unwrap_or_else(|| "info".to_string()),
        })
    }

    /// Exposes the database URL for sqlx (use sparingly, never log).
    pub fn database_url_exposed(&self) -> String {
        self.database_url.expose_secret().clone()
    }
}

#[cfg(test)]
mod tests {
    // Unwrapping is idiomatic in tests; production code stays lint-clean.
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use std::collections::HashMap;

    fn full_env() -> HashMap<String, String> {
        HashMap::from([
            (
                "DATABASE_URL".to_string(),
                "sqlite://data/test.db".to_string(),
            ),
            ("DISCORD_TOKEN".to_string(), "token".to_string()),
        ])
    }

    #[test]
    fn minimal_config_loads_with_defaults() {
        let env = full_env();
        let cfg = Config::from_env_source(|k| env.get(k).cloned()).expect("should load");
        assert_eq!(cfg.dashboard_bind.to_string(), "0.0.0.0:8080");
        assert!(cfg.bot_owner_ids.is_empty());
        assert_eq!(cfg.log_level, "info");
    }

    #[test]
    fn missing_required_var_fails() {
        let cfg = Config::from_env_source(|_| None);
        assert!(cfg.is_err());
        let msg = cfg.err().map(|e| e.to_string()).unwrap_or_default();
        assert!(msg.contains("DATABASE_URL"));
    }

    #[test]
    fn invalid_bind_address_fails() {
        let mut env = full_env();
        env.insert("DASHBOARD_BIND".to_string(), "not-an-address".to_string());
        let cfg = Config::from_env_source(|k| env.get(k).cloned());
        assert!(cfg.is_err());
    }

    #[test]
    fn owner_ids_are_parsed() {
        let mut env = full_env();
        env.insert("BOT_OWNER_IDS".to_string(), "111, 222 ,x, 333".to_string());
        let cfg = Config::from_env_source(|k| env.get(k).cloned()).expect("should load");
        assert_eq!(cfg.bot_owner_ids, vec![111, 222, 333]);
    }

    #[test]
    fn secrets_are_not_disclosed_by_debug() {
        let mut env = full_env();
        env.insert(
            "DISCORD_TOKEN".to_string(),
            "SECRET-TOKEN-VALUE".to_string(),
        );
        let cfg = Config::from_env_source(|k| env.get(k).cloned()).expect("should load");
        let debug = format!("{cfg:?}");
        // Neither the secret values nor the credentials may appear in Debug output.
        assert!(!debug.contains("sqlite://data/test.db"));
        assert!(!debug.contains("SECRET-TOKEN-VALUE"));
    }
}
