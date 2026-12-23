//! Ticket commands: panel setup, closing, and access management.
//!
//! Button interactions (`ticket_open:<category_id>`) are handled centrally in
//! [`crate::events`] because poise 0.7 does not expose interactive-component
//! commands; the panel posted by [`setup`] uses matching custom ids.

use poise::serenity_prelude as serenity;

use crate::{Context, Error};
use shared::error::AppError;

fn guild_id(ctx: &Context<'_>) -> Result<i64, Error> {
    ctx.guild_id()
        .map(|g| i64::try_from(g.get()).unwrap_or(0))
        .ok_or_else(|| AppError::Forbidden("this command only works in servers".into()))
}

/// Custom-id prefixes shared with the event handler.
pub const OPEN_PREFIX: &str = "ticket_open:";
/// Custom-id prefix for the per-ticket claim button.
pub const CLAIM_PREFIX: &str = "ticket_claim:";
/// Custom-id prefix for the per-ticket close button.
pub const CLOSE_PREFIX: &str = "ticket_close:";

/// Sets up a ticket panel in the current channel.
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "ADMINISTRATOR",
    description_localized("de", "Ticket-Panel einrichten"),
    description_localized("en-US", "Set up a ticket panel")
)]
pub async fn setup(
    ctx: Context<'_>,
    #[description = "Kategoriename / category name"] name: String,
    #[description = "Kanal-Präfix / channel prefix"] prefix: Option<String>,
) -> Result<(), Error> {
    let gid = guild_id(&ctx)?;
    let category_id = db::tickets::create_category(
        &ctx.data().pool,
        gid,
        &name,
        i64::try_from(ctx.channel_id().get()).unwrap_or(0),
        None,
        prefix.as_deref(),
        None,
    )
    .await?;
    let button = serenity::CreateButton::new(format!("{OPEN_PREFIX}{category_id}"))
        .label("Ticket öffnen")
        .style(serenity::ButtonStyle::Primary)
        .emoji(serenity::ReactionType::Unicode("🎫".into()));
    serenity::ChannelId::new(ctx.channel_id().get())
        .send_message(
            ctx.http(),
            serenity::CreateMessage::new()
                .content(format!(
                    "**{name}**\nKlicke auf die Schaltfläche, um ein Ticket zu eröffnen."
                ))
                .components(vec![serenity::CreateActionRow::Buttons(vec![button])]),
        )
        .await
        .map_err(|e| AppError::subsystem("bot-ticket-setup", e))?;
    ctx.say(format!("Panel eingerichtet (Kategorie #{category_id})."))
        .await
        .map_err(|e| AppError::subsystem("bot-ticket-setup", e))?;
    Ok(())
}

/// Closes the current ticket channel.
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    description_localized("de", "Aktuelles Ticket schließen"),
    description_localized("en-US", "Close the current ticket")
)]
pub async fn close(ctx: Context<'_>) -> Result<(), Error> {
    let channel_id = i64::try_from(ctx.channel_id().get()).unwrap_or(0);
    let Some(ticket) = db::tickets::get_ticket_by_channel(&ctx.data().pool, channel_id).await?
    else {
        return Err(AppError::NotFound("this channel is not a ticket".into()));
    };
    db::tickets::set_status(
        &ctx.data().pool,
        ticket.id,
        "closed",
        None,
        Some(i64::try_from(ctx.author().id.get()).unwrap_or(0)),
    )
    .await?;
    ctx.say("Ticket wird geschlossen…")
        .await
        .map_err(|e| AppError::subsystem("bot-ticket-close", e))?;
    if let Some(channel) = ctx.guild_channel().await {
        let _ = channel.delete(ctx.http()).await;
    }
    Ok(())
}

/// Grants a user access to the current ticket.
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    description_localized("de", "Nutzer zum Ticket hinzufügen"),
    description_localized("en-US", "Add a user to the ticket")
)]
pub async fn add(
    ctx: Context<'_>,
    #[description = "Nutzer / user"] user: serenity::User,
) -> Result<(), Error> {
    let channel_id = i64::try_from(ctx.channel_id().get()).unwrap_or(0);
    let Some(ticket) = db::tickets::get_ticket_by_channel(&ctx.data().pool, channel_id).await?
    else {
        return Err(AppError::NotFound("this channel is not a ticket".into()));
    };
    let overwrite = serenity::PermissionOverwrite {
        allow: serenity::Permissions::VIEW_CHANNEL | serenity::Permissions::SEND_MESSAGES,
        deny: serenity::Permissions::empty(),
        kind: serenity::PermissionOverwriteType::Member(serenity::UserId::new(user.id.get())),
    };
    serenity::ChannelId::new(u64::try_from(ticket.channel_id).unwrap_or(0))
        .create_permission(&ctx.http(), overwrite)
        .await
        .map_err(|e| AppError::subsystem("bot-ticket-add", e))?;
    ctx.say(format!("<@{}> hat jetzt Zugriff auf das Ticket.", user.id))
        .await
        .map_err(|e| AppError::subsystem("bot-ticket-add", e))?;
    Ok(())
}

/// Removes a user's access to the current ticket.
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    description_localized("de", "Nutzer vom Ticket entfernen"),
    description_localized("en-US", "Remove a user from the ticket")
)]
pub async fn remove(
    ctx: Context<'_>,
    #[description = "Nutzer / user"] user: serenity::User,
) -> Result<(), Error> {
    let channel_id = i64::try_from(ctx.channel_id().get()).unwrap_or(0);
    let Some(ticket) = db::tickets::get_ticket_by_channel(&ctx.data().pool, channel_id).await?
    else {
        return Err(AppError::NotFound("this channel is not a ticket".into()));
    };
    let overwrite = serenity::PermissionOverwrite {
        allow: serenity::Permissions::empty(),
        deny: serenity::Permissions::VIEW_CHANNEL,
        kind: serenity::PermissionOverwriteType::Member(serenity::UserId::new(user.id.get())),
    };
    serenity::ChannelId::new(u64::try_from(ticket.channel_id).unwrap_or(0))
        .create_permission(&ctx.http(), overwrite)
        .await
        .map_err(|e| AppError::subsystem("bot-ticket-remove", e))?;
    ctx.say(format!("<@{}> wurde vom Ticket entfernt.", user.id))
        .await
        .map_err(|e| AppError::subsystem("bot-ticket-remove", e))?;
    Ok(())
}
