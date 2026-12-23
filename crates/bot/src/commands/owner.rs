//! Bot-owner commands: server approval for the pending-approval flow.

use shared::error::AppError;

use crate::{Context, Error};

/// Approves a pending server so the bot acts on it. Bot owners only.
#[poise::command(
    slash_command,
    prefix_command,
    description_localized("de", "Server für den Bot freischalten (nur Bot-Owner)"),
    description_localized("en-US", "Approve this server for the bot (bot owners only)")
)]
pub async fn approve(
    ctx: Context<'_>,
    #[description = "Server-ID (Standard: der aktuelle Server)"] guild_id: Option<String>,
) -> std::result::Result<(), Error> {
    if !ctx.data().config.is_bot_owner(ctx.author().id.get()) {
        return Err(AppError::Forbidden(
            "nur Bot-Owner darf Server freischalten".into(),
        ));
    }

    // Default to the current guild; an explicit id allows approving a server
    // the bot has not (seen yet) started in.
    let gid: i64 = match guild_id {
        Some(raw) => {
            let id = raw
                .trim()
                .parse::<u64>()
                .map_err(|_| AppError::NotFound(format!("ungültige Server-ID: {raw}")))?;
            i64::try_from(id)
                .map_err(|_| AppError::NotFound(format!("Server-ID zu groß: {raw}")))?
        }
        None => ctx
            .guild_id()
            .map(|g| i64::try_from(g.get()).unwrap_or(0))
            .ok_or_else(|| {
                AppError::NotFound(
                    "guild_id angeben oder den Command in einem Server nutzen".into(),
                )
            })?,
    };

    // Register is idempotent, so approving a guild the bot has not seen yet
    // still works.
    db::servers::register_guild(&ctx.data().pool, gid).await?;
    db::servers::set_enabled(&ctx.data().pool, gid, true, None).await?;
    tracing::info!(guild_id = gid, "guild approved via /approve");

    ctx.say(format!("✅ Server `{gid}` wurde freigeschaltet."))
        .await
        .map_err(|e| AppError::subsystem("bot-approve", e))?;
    Ok(())
}
