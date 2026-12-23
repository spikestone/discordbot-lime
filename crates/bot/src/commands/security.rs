//! Security commands: lockdown and whitelist management.

use poise::serenity_prelude as serenity;

use crate::{Context, Error};
use shared::error::AppError;

fn guild_id(ctx: &Context<'_>) -> Result<i64, Error> {
    ctx.guild_id()
        .map(|g| i64::try_from(g.get()).unwrap_or(0))
        .ok_or_else(|| AppError::Forbidden("this command only works in servers".into()))
}

fn author_id(ctx: &Context<'_>) -> i64 {
    i64::try_from(ctx.author().id.get()).unwrap_or(0)
}

/// Toggles the guild lockdown (read-only mode for everyone but staff).
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "ADMINISTRATOR",
    description_localized("de", "Lockdown ein/ausschalten"),
    description_localized("en-US", "Toggle the guild lockdown")
)]
pub async fn lockdown(
    ctx: Context<'_>,
    #[description = "On or off / ein oder aus"] enabled: bool,
    #[description = "Grund / reason"] reason: Option<String>,
) -> Result<(), Error> {
    let gid = guild_id(&ctx)?;
    db::security::set_lockdown(
        &ctx.data().pool,
        gid,
        enabled,
        Some(author_id(&ctx)),
        reason.as_deref(),
    )
    .await?;
    db::security::record_event(
        &ctx.data().pool,
        gid,
        if enabled {
            "lockdown_on"
        } else {
            "lockdown_off"
        },
        Some(author_id(&ctx)),
        Some(if enabled { "locked" } else { "unlocked" }),
        serde_json::json!({ "reason": reason }),
    )
    .await?;
    let state = if enabled {
        "🔒 **Lockdown AKTIVIERT**"
    } else {
        "🔓 **Lockdown aufgehoben**"
    };
    ctx.say(format!(
        "{state}{}\n{}",
        reason
            .as_deref()
            .map(|r| format!("\nGrund: {r}"))
            .unwrap_or_default(),
        if enabled {
            "Whitelistete Nutzer dürfen weiterhin schreiben."
        } else {
            "Der Server ist wieder normal nutzbar."
        }
    ))
    .await
    .map_err(|e| AppError::subsystem("bot-lockdown", e))?;
    Ok(())
}

/// Shows the current lockdown status.
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    description_localized("de", "Lockdown-Status anzeigen"),
    description_localized("en-US", "Show lockdown status")
)]
pub async fn lockdown_status(ctx: Context<'_>) -> Result<(), Error> {
    let gid = guild_id(&ctx)?;
    let locked = db::security::is_locked(&ctx.data().pool, gid).await?;
    let wl = db::security::list_whitelist(&ctx.data().pool, gid).await?;
    let text = if locked {
        format!(
            "🔒 Lockdown ist **aktiv**.\nWhitelist ({}): {}",
            wl.len(),
            if wl.is_empty() {
                "—".to_string()
            } else {
                wl.iter()
                    .map(|id| format!("<@{id}>"))
                    .collect::<Vec<_>>()
                    .join(", ")
            }
        )
    } else {
        "🔓 Lockdown ist **inaktiv**.".to_string()
    };
    ctx.say(text)
        .await
        .map_err(|e| AppError::subsystem("bot-lockdown-status", e))?;
    Ok(())
}

/// Manages the lockdown whitelist.
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "ADMINISTRATOR",
    description_localized("de", "Lockdown-Whitelist verwalten"),
    description_localized("en-US", "Manage the lockdown whitelist")
)]
pub async fn whitelist(
    ctx: Context<'_>,
    #[description = "add | remove | list"] action: String,
    #[description = "Nutzer (für add/remove) / user for add/remove"] user: Option<serenity::User>,
) -> Result<(), Error> {
    let gid = guild_id(&ctx)?;
    match action.to_ascii_lowercase().as_str() {
        "add" => {
            let Some(u) = user else {
                return Err(AppError::Config("specify a user for 'add'".into()));
            };
            db::security::add_whitelist(
                &ctx.data().pool,
                gid,
                i64::try_from(u.id.get()).unwrap_or(0),
                Some(author_id(&ctx)),
            )
            .await?;
            ctx.say(format!("<@{}> wurde zur Whitelist hinzugefügt.", u.id))
                .await
                .map_err(|e| AppError::subsystem("bot-whitelist", e))?;
        }
        "remove" => {
            let Some(u) = user else {
                return Err(AppError::Config("specify a user for 'remove'".into()));
            };
            db::security::remove_whitelist(
                &ctx.data().pool,
                gid,
                i64::try_from(u.id.get()).unwrap_or(0),
            )
            .await?;
            ctx.say(format!("<@{}> wurde von der Whitelist entfernt.", u.id))
                .await
                .map_err(|e| AppError::subsystem("bot-whitelist", e))?;
        }
        "list" => {
            let wl = db::security::list_whitelist(&ctx.data().pool, gid).await?;
            let text = if wl.is_empty() {
                "Die Whitelist ist leer.".to_string()
            } else {
                format!(
                    "**Whitelist**:\n{}",
                    wl.iter()
                        .map(|id| format!("- <@{id}>"))
                        .collect::<Vec<_>>()
                        .join("\n")
                )
            };
            ctx.say(text)
                .await
                .map_err(|e| AppError::subsystem("bot-whitelist", e))?;
        }
        other => {
            return Err(AppError::Config(format!(
                "unknown action '{other}' (use add, remove or list)"
            )));
        }
    }
    Ok(())
}
