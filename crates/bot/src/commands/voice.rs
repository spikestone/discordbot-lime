//! Setup command for temporary voice channels: configure the trigger channel,
//! the channel-name template, the user limit and the bitrate.

use poise::serenity_prelude as serenity;

use crate::{Context, Error};
use shared::error::AppError;

fn guild_id(ctx: &Context<'_>) -> Result<i64, Error> {
    ctx.guild_id()
        .map(|g| i64::try_from(g.get()).unwrap_or(0))
        .ok_or_else(|| AppError::Forbidden("this command only works in servers".into()))
}

/// Configures temporary voice channels for this guild.
///
/// When a member joins the configured trigger channel, the bot creates a voice
/// channel named after the template and moves the member into it. The channel
/// is deleted again once it has emptied out.
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "ADMINISTRATOR",
    description_localized("de", "Temporäre Voice-Kanäle konfigurieren"),
    description_localized("en-US", "Configure temporary voice channels")
)]
#[allow(clippy::too_many_arguments)]
pub async fn voice(
    ctx: Context<'_>,
    #[description = "Aktion: set / show / off"] action: Option<String>,
    #[description = "Trigger-Kanal (Voice), beitreten => neuer Kanal"] trigger_channel: Option<
        serenity::GuildChannel,
    >,
    #[description = "Kanalname-Vorlage (%user%)"] template: Option<String>,
    #[description = "Max. Nutzer (0 = unbegrenzt)"] user_limit: Option<i64>,
    #[description = "Bitrate in Bit/s (8000-384000)"] bitrate: Option<i64>,
) -> Result<(), Error> {
    let gid = guild_id(&ctx)?;
    let action = action
        .unwrap_or_else(|| "show".to_string())
        .to_ascii_lowercase();
    match action.as_str() {
        "show" => match db::community::get_voice_config(&ctx.data().pool, gid).await? {
            Some((trigger, template, limit, rate)) => {
                let text = format!(
                    "**Temporäre Voice-Kanäle**\n\
                     - Trigger: {}\n\
                     - Vorlage: {template}\n\
                     - Limit: {}\n\
                     - Bitrate: {rate}",
                    trigger
                        .map(|c| format!("<#{c}>"))
                        .unwrap_or_else(|| "—".to_string()),
                    if limit == 0 {
                        "unbegrenzt".to_string()
                    } else {
                        limit.to_string()
                    },
                );
                ctx.say(text)
                    .await
                    .map_err(|e| AppError::subsystem("bot-voice", e))?;
            }
            None => {
                ctx.say("Temporäre Voice-Kanäle sind nicht konfiguriert. Nutze `/voice set ...`.")
                    .await
                    .map_err(|e| AppError::subsystem("bot-voice", e))?;
            }
        },
        "off" => {
            db::community::delete_voice_config(&ctx.data().pool, gid).await?;
            ctx.say("Temporäre Voice-Kanäle wurden deaktiviert.")
                .await
                .map_err(|e| AppError::subsystem("bot-voice", e))?;
        }
        "set" => {
            let Some(channel) = trigger_channel else {
                return Err(AppError::Config(
                    "Die Aktion `set` benötigt einen Trigger-Kanal.".into(),
                ));
            };
            if !matches!(
                channel.kind,
                serenity::ChannelType::Voice | serenity::ChannelType::Stage
            ) {
                return Err(AppError::Config(
                    "Der Trigger-Kanal muss ein Voice- oder Stage-Kanal sein.".into(),
                ));
            }
            let template = template.unwrap_or_else(|| "🔊 %user%".to_string());
            let limit = user_limit.unwrap_or(0).max(0);
            let rate = bitrate.unwrap_or(64_000).clamp(8_000, 384_000);
            db::community::set_voice_config(
                &ctx.data().pool,
                gid,
                Some(i64::try_from(channel.id.get()).unwrap_or(0)),
                &template,
                limit,
                rate,
            )
            .await?;
            ctx.say(format!(
                "Temporäre Voice-Kanäle aktiviert. Trigger: <#{}>.",
                channel.id.get()
            ))
            .await
            .map_err(|e| AppError::subsystem("bot-voice", e))?;
        }
        other => {
            return Err(AppError::Config(format!(
                "unsupported action '{other}' (set|show|off)"
            )));
        }
    }
    Ok(())
}
