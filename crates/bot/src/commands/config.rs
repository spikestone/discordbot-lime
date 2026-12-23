//! Guild configuration commands: language, mod-log channel, enable/disable,
//! XP settings, welcome message.

use poise::serenity_prelude as serenity;

use crate::{Context, Error};
use shared::error::AppError;

fn guild_id(ctx: &Context<'_>) -> Result<i64, Error> {
    ctx.guild_id()
        .map(|g| i64::try_from(g.get()).unwrap_or(0))
        .ok_or_else(|| AppError::Forbidden("this command only works in servers".into()))
}

/// Shows the current guild configuration.
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    description_localized("de", "Server-Konfiguration anzeigen"),
    description_localized("en-US", "Show guild configuration")
)]
pub async fn show(ctx: Context<'_>) -> Result<(), Error> {
    let gid = guild_id(&ctx)?;
    let Some(server) = db::servers::get(&ctx.data().pool, gid).await? else {
        return Err(AppError::NotFound("server not registered".into()));
    };
    let xp = db::community::get_xp_config(&ctx.data().pool, gid).await?;
    let welcome = db::community::get_welcome(&ctx.data().pool, gid).await?;
    let text = format!(
        "**Server-Konfiguration**\n\
         - Aktiv: {}\n\
         - Sprache: {}\n\
         - Mod-Log: {}\n\
         - XP: {} ({}-{} XP, {}s Cooldown)\n\
         - Willkommensnachricht: {}",
        if server.enabled == 1 { "ja" } else { "nein" },
        server.language,
        server
            .mod_log_channel_id
            .map(|c| format!("<#{c}>"))
            .unwrap_or_else(|| "—".to_string()),
        if xp.enabled == 1 { "an" } else { "aus" },
        xp.xp_min,
        xp.xp_max,
        xp.cooldown_s,
        welcome
            .map(|w| format!("<#{}>", w.channel_id))
            .unwrap_or_else(|| "—".to_string()),
    );
    ctx.say(text)
        .await
        .map_err(|e| AppError::subsystem("bot-config-show", e))?;
    Ok(())
}

/// Sets the guild language.
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "ADMINISTRATOR",
    description_localized("de", "Sprache des Bots einstellen"),
    description_localized("en-US", "Set the bot language")
)]
pub async fn language(
    ctx: Context<'_>,
    #[description = "de oder en"] lang: String,
) -> Result<(), Error> {
    let gid = guild_id(&ctx)?;
    match lang.to_ascii_lowercase().as_str() {
        "de" | "en" => {}
        other => return Err(AppError::Config(format!("unsupported language '{other}'"))),
    }
    db::servers::set_language(&ctx.data().pool, gid, &lang.to_ascii_lowercase()).await?;
    ctx.say(format!("Sprache auf **{lang}** gesetzt."))
        .await
        .map_err(|e| AppError::subsystem("bot-config-language", e))?;
    Ok(())
}

/// Sets the mod-log channel.
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "ADMINISTRATOR",
    description_localized("de", "Mod-Log-Kanal festlegen"),
    description_localized("en-US", "Set the mod-log channel")
)]
pub async fn modlog(
    ctx: Context<'_>,
    #[description = "Kanal / channel"] channel: Option<serenity::GuildChannel>,
) -> Result<(), Error> {
    let gid = guild_id(&ctx)?;
    match channel {
        Some(c) => {
            db::servers::set_mod_log_channel(
                &ctx.data().pool,
                gid,
                Some(i64::try_from(c.id.get()).unwrap_or(0)),
            )
            .await?;
            ctx.say(format!("Mod-Log gesetzt: **{}**.", c.id))
                .await
                .map_err(|e| AppError::subsystem("bot-config-modlog", e))?;
        }
        None => {
            db::servers::set_mod_log_channel(&ctx.data().pool, gid, None).await?;
            ctx.say("Mod-Log deaktiviert.")
                .await
                .map_err(|e| AppError::subsystem("bot-config-modlog", e))?;
        }
    }
    Ok(())
}

/// Enables or disables the bot for this guild.
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "ADMINISTRATOR",
    description_localized("de", "Bot für diesen Server aktivieren/deaktivieren"),
    description_localized("en-US", "Enable or disable the bot for this server")
)]
pub async fn enabled(
    ctx: Context<'_>,
    #[description = "true = aktivieren / true = enable"] value: bool,
) -> Result<(), Error> {
    let gid = guild_id(&ctx)?;
    db::servers::register_guild(&ctx.data().pool, gid).await?;
    db::servers::set_enabled(
        &ctx.data().pool,
        gid,
        value,
        Some(i64::try_from(ctx.author().id.get()).unwrap_or(0)),
    )
    .await?;
    ctx.say(if value {
        "Bot wurde für diesen Server **aktiviert**."
    } else {
        "Bot wurde für diesen Server **deaktiviert**."
    })
    .await
    .map_err(|e| AppError::subsystem("bot-config-enabled", e))?;
    Ok(())
}

/// Configures XP settings for this guild.
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "ADMINISTRATOR",
    description_localized("de", "XP-Konfiguration anpassen"),
    description_localized("en-US", "Adjust XP configuration")
)]
pub async fn xp(
    ctx: Context<'_>,
    #[description = "XP-System ein/an"] enabled_opt: Option<bool>,
    #[description = "Mindest-XP pro Nachricht"] xp_min: Option<i64>,
    #[description = "Maximal-XP pro Nachricht"] xp_max: Option<i64>,
    #[description = "Cooldown in Sekunden"] cooldown_s: Option<i64>,
) -> Result<(), Error> {
    let gid = guild_id(&ctx)?;
    if let (Some(min), Some(max)) = (xp_min, xp_max) {
        if min < 0 || max < min {
            return Err(AppError::Config("xp_min must be >= 0 and <= xp_max".into()));
        }
    }
    if cooldown_s.is_some_and(|c| c < 0) {
        return Err(AppError::Config("cooldown_s must be >= 0".into()));
    }
    db::community::update_xp_config(
        &ctx.data().pool,
        gid,
        enabled_opt,
        xp_min,
        xp_max,
        cooldown_s,
        None,
    )
    .await?;
    ctx.say("XP-Konfiguration aktualisiert.")
        .await
        .map_err(|e| AppError::subsystem("bot-config-xp", e))?;
    Ok(())
}

/// Configures the welcome message.
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "ADMINISTRATOR",
    description_localized("de", "Willkommensnachricht konfigurieren"),
    description_localized("en-US", "Configure the welcome message")
)]
pub async fn welcome(
    ctx: Context<'_>,
    #[description = "Kanal / channel"] channel: serenity::GuildChannel,
    #[description = "Nachricht (%user%, %server%, %member_count%)"] message: Option<String>,
    #[description = "Rolle beim Beitreten"] auto_role: Option<serenity::Role>,
) -> Result<(), Error> {
    let gid = guild_id(&ctx)?;
    db::community::set_welcome(
        &ctx.data().pool,
        gid,
        i64::try_from(channel.id.get()).unwrap_or(0),
        true,
        message.as_deref(),
        auto_role
            .as_ref()
            .map(|r| i64::try_from(r.id.get()).unwrap_or(0)),
    )
    .await?;
    ctx.say("Willkommensnachricht gespeichert.")
        .await
        .map_err(|e| AppError::subsystem("bot-config-welcome", e))?;
    Ok(())
}
