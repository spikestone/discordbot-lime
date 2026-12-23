//! Discord bot connection built on serenity + poise.
//!
//! Phase 3 wires the feature command modules ([`commands`]) and the central
//! gateway event handler ([`events`]) into the poise framework.

mod commands;
pub(crate) mod events;
pub(crate) mod transcript;

use std::sync::Arc;

use poise::serenity_prelude as serenity;
use sqlx::SqlitePool;
use tracing::info;

use shared::config::Config;
use shared::error::{AppError, Result};

/// Shared data available to all command handlers.
pub struct Data {
    /// Database connection pool.
    pub pool: Arc<SqlitePool>,
    /// Loaded configuration (bot-owner ids, feature flags, …).
    pub config: Arc<Config>,
}

/// Error type used by poise command handlers.
pub type Error = AppError;

/// Command context shorthand.
pub type Context<'a> = poise::Context<'a, Data, Error>;

/// Smoke-test command verifying the bot connection end to end, including
/// the local HTTP API.
#[poise::command(
    slash_command,
    description_localized("de", "Bot-Erreichbarkeit prüfen"),
    description_localized("en-US", "Check bot responsiveness")
)]
async fn ping(ctx: Context<'_>) -> std::result::Result<(), Error> {
    // Best-effort healthcheck of the API server; failures are reported but
    // never fail the command itself.
    let url = format!("http://{}/healthz", ctx.data().config.dashboard_bind);
    let health = async {
        let resp = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(3))
            .build()
            .map_err(|e| AppError::subsystem("bot-ping-client", e))?
            .get(&url)
            .send()
            .await
            .map_err(|e| AppError::subsystem("bot-ping", e))?;
        let status = resp.status();
        Ok::<bool, Error>(status.is_success())
    }
    .await;
    let text = match health {
        Ok(true) => "✅ API erreichbar".to_string(),
        Ok(false) => "⚠️ API antwortet mit Fehlerstatus".to_string(),
        Err(_) => "⚠️ API nicht erreichbar".to_string(),
    };
    ctx.say(format!("Pong! {text}"))
        .await
        .map_err(|e| AppError::subsystem("bot-ping", e))?;
    Ok(())
}

/// Builds the poise framework with all registered commands.
///
/// The database pool is captured by the setup closure and handed to every
/// command invocation via [`Data`].
#[must_use]
pub fn build_framework(
    pool: Arc<SqlitePool>,
    config: Arc<Config>,
) -> poise::Framework<Data, Error> {
    poise::Framework::builder()
        .options(poise::FrameworkOptions {
            commands: vec![
                ping(),
                commands::moderation::warn(),
                commands::moderation::warnings(),
                commands::moderation::kick(),
                commands::moderation::ban(),
                commands::moderation::timeout(),
                commands::community::rank(),
                commands::community::leaderboard(),
                commands::community::giveaway(),
                commands::community::poll(),
                commands::security::lockdown(),
                commands::security::lockdown_status(),
                commands::security::whitelist(),
                commands::roles::roles(),
                commands::automod::automod(),
                commands::config::show(),
                commands::config::language(),
                commands::config::modlog(),
                commands::config::enabled(),
                commands::config::xp(),
                commands::config::welcome(),
                commands::tickets::setup(),
                commands::tickets::close(),
                commands::tickets::add(),
                commands::tickets::remove(),
                commands::tickets::priority(),
                commands::tickets::note(),
                commands::tickets::team(),
                commands::tickets::rate(),
                commands::tickets::escalate(),
                commands::voice::voice(),
                commands::owner::approve(),
            ],
            event_handler: |ctx, event| Box::pin(events::handle(ctx, event)),
            ..Default::default()
        })
        .setup(move |ctx, _ready, framework| {
            let pool = Arc::clone(&pool);
            let config = Arc::clone(&config);
            Box::pin(async move {
                poise::builtins::register_globally(ctx, &framework.options().commands)
                    .await
                    .map_err(|e| AppError::subsystem("bot-commands", e))?;
                Ok(Data { pool, config })
            })
        })
        .build()
}

/// Connects to Discord and runs the bot until shutdown.
///
/// `privileged_intents` additionally requests `GUILD_MEMBERS` and
/// `MESSAGE_CONTENT`. These unlock welcome messages, auto roles, anti-raid
/// join monitoring and the link whitelist, but they **must** be approved for
/// the bot application in the Discord Developer Portal first; requesting an
/// unapproved privileged intent makes Discord reject the connection (error
/// 4014), so the flag defaults to `false`.
///
/// Intended to be spawned as a task; errors are returned for the caller
/// (the coordinator) to log and report, never silently swallowed.
pub async fn run(
    token: &str,
    pool: Arc<SqlitePool>,
    config: Arc<Config>,
    privileged_intents: bool,
) -> Result<()> {
    let mut intents = serenity::GatewayIntents::non_privileged();
    if privileged_intents {
        intents |=
            serenity::GatewayIntents::GUILD_MEMBERS | serenity::GatewayIntents::MESSAGE_CONTENT;
        info!("privileged intents enabled (GUILD_MEMBERS, MESSAGE_CONTENT)");
    } else {
        info!(
            "privileged intents disabled; welcome/auto-role/anti-raid/link-check \
             stay inert until PRIVILEGED_INTENTS=true and the Developer Portal \
             intents are approved"
        );
    }

    let mut client = serenity::ClientBuilder::new(token, intents)
        .framework(build_framework(pool, config))
        .await
        .map_err(|e| AppError::subsystem("bot-client", e))?;

    info!("connecting to discord");
    client
        .start()
        .await
        .map_err(|e| AppError::subsystem("bot", e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    // Unwrapping is idiomatic in tests; production code stays lint-clean.
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use sqlx::sqlite::SqlitePoolOptions;

    fn dummy_pool() -> Arc<SqlitePool> {
        // Pool construction is lazy; no connection is opened here.
        Arc::new(
            SqlitePoolOptions::new()
                .max_connections(1)
                .connect_lazy("sqlite::memory:")
                .expect("lazy pool builds without connecting"),
        )
    }

    fn dummy_config() -> Arc<Config> {
        // `Config::from_env` requires these two; values are irrelevant here.
        std::env::set_var("DATABASE_URL", "sqlite::memory:");
        std::env::set_var("DISCORD_TOKEN", "dummy-token");
        Arc::new(Config::from_env().expect("config builds from dummy env"))
    }

    #[tokio::test]
    async fn framework_builds_with_all_commands() {
        let framework = build_framework(dummy_pool(), dummy_config());
        let names: Vec<&str> = framework
            .options()
            .commands
            .iter()
            .map(|command| &command.name[..])
            .collect();
        assert_eq!(names.len(), 32);
        for expected in [
            "ping", "warn", "kick", "setup", "approve", "welcome", "roles", "automod", "voice",
            "escalate",
        ] {
            assert!(names.contains(&expected), "missing command: {expected}");
        }
    }
}
