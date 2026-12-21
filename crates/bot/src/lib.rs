//! Discord bot connection built on serenity + poise.
//!
//! Phase 2 provides the connection skeleton with a single `/ping` smoke-test
//! command. Feature commands (moderation, tickets, community) are added in
//! later phases.

use std::sync::Arc;

use poise::serenity_prelude as serenity;
use sqlx::SqlitePool;
use tracing::info;

use shared::error::{AppError, Result};

/// Shared data available to all command handlers.
pub struct Data {
    /// Database connection pool.
    pub pool: Arc<SqlitePool>,
}

/// Error type used by poise command handlers.
pub type Error = AppError;

/// Command context shorthand.
pub type Context<'a> = poise::Context<'a, Data, Error>;

/// Smoke-test command verifying the bot connection end to end.
#[poise::command(
    slash_command,
    description_localized("de", "Bot-Erreichbarkeit prüfen"),
    description_localized("en", "Check bot responsiveness")
)]
async fn ping(ctx: Context<'_>) -> std::result::Result<(), Error> {
    ctx.say("Pong!")
        .await
        .map_err(|e| AppError::subsystem("bot-ping", e))?;
    Ok(())
}

/// Builds the poise framework with all registered commands.
///
/// The database pool is captured by the setup closure and handed to every
/// command invocation via [`Data`].
#[must_use]
pub fn build_framework(pool: Arc<SqlitePool>) -> poise::Framework<Data, Error> {
    poise::Framework::builder()
        .options(poise::FrameworkOptions {
            commands: vec![ping()],
            ..Default::default()
        })
        .setup(move |ctx, _ready, framework| {
            let pool = Arc::clone(&pool);
            Box::pin(async move {
                poise::builtins::register_globally(ctx, &framework.options().commands)
                    .await
                    .map_err(|e| AppError::subsystem("bot-commands", e))?;
                Ok(Data { pool })
            })
        })
        .build()
}

/// Connects to Discord and runs the bot until shutdown.
///
/// Intended to be spawned as a task; errors are returned for the caller
/// (the coordinator) to log and report, never silently swallowed.
pub async fn run(token: &str, pool: Arc<SqlitePool>) -> Result<()> {
    let intents = serenity::GatewayIntents::non_privileged();

    let mut client = serenity::ClientBuilder::new(token, intents)
        .framework(build_framework(pool))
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

    #[tokio::test]
    async fn framework_builds_with_ping_command() {
        let framework = build_framework(dummy_pool());
        assert_eq!(framework.options().commands.len(), 1);
        assert_eq!(framework.options().commands[0].name, "ping");
    }
}
