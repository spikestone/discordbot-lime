//! Moderation slash commands: warn, kick, ban, timeout.
//!
//! All actions are recorded in the `mod_case`/`warn` tables and echoed to
//! the configured mod-log channel.

use poise::serenity_prelude as serenity;

use crate::{Context, Error};
use shared::error::AppError;

/// Sends a notice to the guild's mod-log channel (best effort).
async fn log_action(ctx: &Context<'_>, text: &str) {
    let Some(guild_id) = ctx.guild_id().map(|g| i64::try_from(g.get()).unwrap_or(0)) else {
        return;
    };
    let Ok(Some(server)) = db::servers::get(&ctx.data().pool, guild_id).await else {
        return;
    };
    let Some(channel_id) = server.mod_log_channel_id else {
        return;
    };
    let _ = serenity::ChannelId::new(u64::try_from(channel_id).unwrap_or(0))
        .send_message(ctx.http(), serenity::CreateMessage::new().content(text))
        .await;
}

fn author_id(ctx: &Context<'_>) -> i64 {
    i64::try_from(ctx.author().id.get()).unwrap_or(0)
}

fn require_guild(ctx: &Context<'_>) -> Result<i64, Error> {
    ctx.guild_id()
        .map(|g| i64::try_from(g.get()).unwrap_or(0))
        .ok_or_else(|| AppError::Forbidden("this command only works in servers".into()))
}

/// Warns a user and records the case.
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "MODERATE_MEMBERS",
    description_localized("de", "Nutzer verwarnen"),
    description_localized("en-US", "Warn a user")
)]
pub async fn warn(
    ctx: Context<'_>,
    #[description = "Nutzer / user"] user: serenity::User,
    #[description = "Grund / reason"] reason: Option<String>,
) -> Result<(), Error> {
    let guild_id = require_guild(&ctx)?;
    let case_id = db::moderation::create_case(
        &ctx.data().pool,
        guild_id,
        "warn",
        i64::try_from(user.id.get()).unwrap_or(0),
        author_id(&ctx),
        reason.as_deref(),
        None,
    )
    .await?;
    db::moderation::add_warn(
        &ctx.data().pool,
        guild_id,
        case_id,
        i64::try_from(user.id.get()).unwrap_or(0),
        author_id(&ctx),
        reason.as_deref(),
    )
    .await?;
    log_action(
        &ctx,
        &format!(
            "**Warn** — {} von <@{}>: {}",
            user.tag(),
            author_id(&ctx),
            reason.as_deref().unwrap_or("-")
        ),
    )
    .await;
    ctx.say(format!(
        "**{}** wurde verwarnt (Fall #{case_id}).",
        user.tag()
    ))
    .await
    .map_err(|e| AppError::subsystem("bot-warn", e))?;
    Ok(())
}

/// Lists all warnings of a user.
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    description_localized("de", "Verwarnungen eines Nutzers anzeigen"),
    description_localized("en-US", "Show a user's warnings")
)]
pub async fn warnings(
    ctx: Context<'_>,
    #[description = "Nutzer / user"] user: serenity::User,
) -> Result<(), Error> {
    let guild_id = require_guild(&ctx)?;
    let warns = db::moderation::list_warns(
        &ctx.data().pool,
        guild_id,
        i64::try_from(user.id.get()).unwrap_or(0),
    )
    .await?;
    if warns.is_empty() {
        ctx.say(format!("**{}** hat keine Verwarnungen.", user.tag()))
            .await
            .map_err(|e| AppError::subsystem("bot-warnings", e))?;
        return Ok(());
    }
    let mut text = format!("**Verwarnungen von {}** ({}):\n", user.tag(), warns.len());
    for w in warns.iter().take(10) {
        text.push_str(&format!(
            "- #{} <t:{0}:R> — {}\n",
            iso_to_unix(&w.created_at),
            w.reason.as_deref().unwrap_or("-")
        ));
    }
    ctx.say(text)
        .await
        .map_err(|e| AppError::subsystem("bot-warnings", e))?;
    Ok(())
}

/// Kicks a user.
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "KICK_MEMBERS",
    description_localized("de", "Nutzer kick(en)"),
    description_localized("en-US", "Kick a user")
)]
pub async fn kick(
    ctx: Context<'_>,
    #[description = "Nutzer / user"] user: serenity::User,
    #[description = "Grund / reason"] reason: Option<String>,
) -> Result<(), Error> {
    let guild_id = require_guild(&ctx)?;
    ctx.http()
        .kick_member(
            serenity::GuildId::new(u64::try_from(guild_id).unwrap_or(0)),
            user.id,
            reason.as_deref(),
        )
        .await
        .map_err(|e| AppError::subsystem("bot-kick", e))?;
    db::moderation::create_case(
        &ctx.data().pool,
        guild_id,
        "kick",
        i64::try_from(user.id.get()).unwrap_or(0),
        author_id(&ctx),
        reason.as_deref(),
        None,
    )
    .await?;
    log_action(
        &ctx,
        &format!(
            "**Kick** — {} von <@{}>: {}",
            user.tag(),
            author_id(&ctx),
            reason.as_deref().unwrap_or("-")
        ),
    )
    .await;
    ctx.say(format!("**{}** wurde gekickt.", user.tag()))
        .await
        .map_err(|e| AppError::subsystem("bot-kick", e))?;
    Ok(())
}
/// Bans a user.
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "BAN_MEMBERS",
    description_localized("de", "Nutzer bannen"),
    description_localized("en-US", "Ban a user")
)]
pub async fn ban(
    ctx: Context<'_>,
    #[description = "Nutzer / user"] user: serenity::User,
    #[description = "Grund / reason"] reason: Option<String>,
    #[description = "Tage gelöschter Nachrichten (0-7) / days of deleted messages"]
    delete_messages_days: Option<i64>,
) -> Result<(), Error> {
    let guild_id = require_guild(&ctx)?;
    let days = u8::try_from(delete_messages_days.unwrap_or(0).clamp(0, 7)).unwrap_or(0);
    let guild = serenity::GuildId::new(u64::try_from(guild_id).unwrap_or(0));
    match reason.as_deref() {
        Some(reason) => guild
            .ban_with_reason(&ctx.http(), user.id, days, reason)
            .await
            .map_err(|e| AppError::subsystem("bot-ban", e))?,
        None => guild
            .ban(&ctx.http(), user.id, days)
            .await
            .map_err(|e| AppError::subsystem("bot-ban", e))?,
    }
    db::moderation::create_case(
        &ctx.data().pool,
        guild_id,
        "ban",
        i64::try_from(user.id.get()).unwrap_or(0),
        author_id(&ctx),
        reason.as_deref(),
        None,
    )
    .await?;
    log_action(
        &ctx,
        &format!(
            "**Ban** — {} von <@{}>: {}",
            user.tag(),
            author_id(&ctx),
            reason.as_deref().unwrap_or("-")
        ),
    )
    .await;
    ctx.say(format!("**{}** wurde gebannt.", user.tag()))
        .await
        .map_err(|e| AppError::subsystem("bot-ban", e))?;
    Ok(())
}

/// Times out a user.
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "MODERATE_MEMBERS",
    description_localized("de", "Nutzer stummschalten (Timeout)"),
    description_localized("en-US", "Time out a user")
)]
pub async fn timeout(
    ctx: Context<'_>,
    #[description = "Nutzer / user"] user: serenity::User,
    #[description = "Stunden / hours"] hours: i64,
    #[description = "Grund / reason"] reason: Option<String>,
) -> Result<(), Error> {
    let guild_id = require_guild(&ctx)?;
    if !(1..=40_320).contains(&hours) {
        return Err(AppError::Config("hours must be between 1 and 40320".into()));
    }
    let until = chrono::Utc::now() + chrono::Duration::hours(hours);
    let timestamp = serenity::Timestamp::from_millis(until.timestamp_millis())
        .map_err(|_| AppError::Config("invalid timeout timestamp".into()))?;
    ctx.http()
        .edit_member(
            serenity::GuildId::new(u64::try_from(guild_id).unwrap_or(0)),
            user.id,
            &serenity::EditMember::new().disable_communication_until_datetime(timestamp),
            reason.as_deref(),
        )
        .await
        .map_err(|e| AppError::subsystem("bot-timeout", e))?;
    let until_str = until.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    db::moderation::create_case(
        &ctx.data().pool,
        guild_id,
        "timeout",
        i64::try_from(user.id.get()).unwrap_or(0),
        author_id(&ctx),
        reason.as_deref(),
        Some(until_str.as_str()),
    )
    .await?;
    log_action(
        &ctx,
        &format!(
            "**Timeout** — {} für {hours}h von <@{}>: {}",
            user.tag(),
            author_id(&ctx),
            reason.as_deref().unwrap_or("-")
        ),
    )
    .await;
    ctx.say(format!(
        "**{}** wurde für {hours}h stummgeschaltet.",
        user.tag()
    ))
    .await
    .map_err(|e| AppError::subsystem("bot-timeout", e))?;
    Ok(())
}

/// Converts an ISO-8601 UTC timestamp to a unix timestamp for Discord `<t:>`.
fn iso_to_unix(iso: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(iso)
        .map(|d| d.timestamp())
        .unwrap_or_else(|_| {
            chrono::NaiveDateTime::parse_from_str(iso, "%Y-%m-%dT%H:%M:%SZ")
                .map(|d| d.and_utc().timestamp())
                .unwrap_or(0)
        })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    #[test]
    fn iso_to_unix_handles_both_formats() {
        assert!(super::iso_to_unix("2026-12-21T21:45:27Z") > 0);
        assert!(super::iso_to_unix("2026-12-21T21:45:27+00:00") > 0);
        assert_eq!(super::iso_to_unix("garbage"), 0);
    }
}
