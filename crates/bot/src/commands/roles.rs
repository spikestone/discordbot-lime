//! Role management commands: reaction roles, auto roles and level rewards.
//!
//! These commands configure the feature tables that [`crate::events`] acts
//! on: reaction-role toggles, join auto roles (with account-age gate) and
//! level-up role rewards.

use poise::serenity_prelude as serenity;

use crate::{Context, Error};
use shared::error::AppError;

fn guild_id(ctx: &Context<'_>) -> Result<i64, Error> {
    ctx.guild_id()
        .map(|g| i64::try_from(g.get()).unwrap_or(0))
        .ok_or_else(|| AppError::Forbidden("this command only works in servers".into()))
}

/// Manages reaction roles, auto roles and level-up rewards.
///
/// Subcommands: `reaction`, `autorole`, `levelreward` (each with
/// `add`, `remove` and `list` actions).
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "ADMINISTRATOR",
    subcommands("reaction", "autorole", "levelreward"),
    description_localized("de", "Rollen-Funktionen verwalten"),
    description_localized("en-US", "Manage role features")
)]
pub async fn roles(_ctx: Context<'_>) -> Result<(), Error> {
    // Subcommands are always required, so this body never runs in practice;
    // it only satisfies the framework for the (unusable) slash root command.
    Err(AppError::Config(
        "use a subcommand: reaction, autorole or levelreward".into(),
    ))
}

/// Adds, removes or lists reaction-role mappings of a message.
#[poise::command(
    slash_command,
    prefix_command,
    description_localized("de", "Reaction-Role verwalten"),
    description_localized("en-US", "Manage a reaction role")
)]
pub async fn reaction(
    ctx: Context<'_>,
    #[description = "add | remove | list"] action: String,
    #[description = "Nachrichten-Link, Mention oder ID / message link, mention or ID"]
    message: Option<serenity::Message>,
    #[description = "Emoji (für add/remove)"] emoji: Option<String>,
    #[description = "Rolle (für add)"] role: Option<serenity::Role>,
) -> Result<(), Error> {
    let gid = guild_id(&ctx)?;
    match action.to_ascii_lowercase().as_str() {
        "add" => {
            let msg =
                message.ok_or_else(|| AppError::Config("specify a message for 'add'".into()))?;
            let emoji_str = emoji
                .as_deref()
                .map(str::trim)
                .filter(|e| !e.is_empty())
                .ok_or_else(|| AppError::Config("specify an emoji for 'add'".into()))?;
            let role = role.ok_or_else(|| AppError::Config("specify a role for 'add'".into()))?;
            let msg_id = i64::try_from(msg.id.get()).unwrap_or(0);
            let role_id = i64::try_from(role.id.get()).unwrap_or(0);
            db::community::add_reaction_role(&ctx.data().pool, gid, msg_id, emoji_str, role_id)
                .await?;
            ctx.say(format!(
                "Reaction-Role gespeichert: {emoji_str} → **{}** (Nachricht {msg_id}).",
                role.name
            ))
            .await
            .map_err(|e| AppError::subsystem("bot-roles-reaction-add", e))?;
        }
        "remove" => {
            let msg =
                message.ok_or_else(|| AppError::Config("specify a message for 'remove'".into()))?;
            let emoji_str = emoji
                .as_deref()
                .map(str::trim)
                .filter(|e| !e.is_empty())
                .ok_or_else(|| AppError::Config("specify an emoji for 'remove'".into()))?;
            let msg_id = i64::try_from(msg.id.get()).unwrap_or(0);
            db::community::remove_reaction_role(&ctx.data().pool, gid, msg_id, emoji_str).await?;
            ctx.say("Reaction-Role entfernt.")
                .await
                .map_err(|e| AppError::subsystem("bot-roles-reaction-remove", e))?;
        }
        "list" => {
            let msg =
                message.ok_or_else(|| AppError::Config("specify a message for 'list'".into()))?;
            let msg_id = i64::try_from(msg.id.get()).unwrap_or(0);
            let mappings =
                db::community::list_reaction_roles(&ctx.data().pool, gid, msg_id).await?;
            let text = if mappings.is_empty() {
                "Für diese Nachricht sind keine Reaction-Rollen hinterlegt.".to_string()
            } else {
                format!(
                    "**Reaction-Rollen** (Nachricht {msg_id}):\n{}",
                    mappings
                        .iter()
                        .map(|(emoji, role_id)| format!("- {emoji} → <@&{role_id}>"))
                        .collect::<Vec<_>>()
                        .join("\n")
                )
            };
            ctx.say(text)
                .await
                .map_err(|e| AppError::subsystem("bot-roles-reaction-list", e))?;
        }
        other => {
            return Err(AppError::Config(format!(
                "unknown action '{other}' (use add, remove or list)"
            )));
        }
    }
    Ok(())
}

/// Adds, removes or lists join auto roles.
#[poise::command(
    slash_command,
    prefix_command,
    description_localized("de", "Auto-Role verwalten"),
    description_localized("en-US", "Manage an auto role")
)]
pub async fn autorole(
    ctx: Context<'_>,
    #[description = "add | remove | list"] action: String,
    #[description = "Rolle (für add/remove)"] role: Option<serenity::Role>,
    #[description = "Mindest-Alter des Accounts in Tagen"] min_age_days: Option<i64>,
) -> Result<(), Error> {
    let gid = guild_id(&ctx)?;
    match action.to_ascii_lowercase().as_str() {
        "add" => {
            let role = role.ok_or_else(|| AppError::Config("specify a role for 'add'".into()))?;
            let age = min_age_days.unwrap_or(0).max(0);
            let role_id = i64::try_from(role.id.get()).unwrap_or(0);
            db::community::add_autorole(&ctx.data().pool, gid, role_id, age).await?;
            ctx.say(format!(
                "Auto-Role **{}** hinzugefügt (Mindest-Alter: {age} Tage).",
                role.name
            ))
            .await
            .map_err(|e| AppError::subsystem("bot-roles-autorole-add", e))?;
        }
        "remove" => {
            let role =
                role.ok_or_else(|| AppError::Config("specify a role for 'remove'".into()))?;
            let role_id = i64::try_from(role.id.get()).unwrap_or(0);
            db::community::remove_autorole(&ctx.data().pool, gid, role_id).await?;
            ctx.say("Auto-Role entfernt.")
                .await
                .map_err(|e| AppError::subsystem("bot-roles-autorole-remove", e))?;
        }
        "list" => {
            let roles = db::community::list_autoroles(&ctx.data().pool, gid).await?;
            let text = if roles.is_empty() {
                "Keine Auto-Rollen konfiguriert.".to_string()
            } else {
                format!(
                    "**Auto-Rollen**:\n{}",
                    roles
                        .iter()
                        .map(|(role_id, age)| format!(
                            "- <@&{role_id}> (Mindest-Alter: {age} Tage)"
                        ))
                        .collect::<Vec<_>>()
                        .join("\n")
                )
            };
            ctx.say(text)
                .await
                .map_err(|e| AppError::subsystem("bot-roles-autorole-list", e))?;
        }
        other => {
            return Err(AppError::Config(format!(
                "unknown action '{other}' (use add, remove or list)"
            )));
        }
    }
    Ok(())
}
/// Adds, removes or lists level-up role rewards.
#[poise::command(
    slash_command,
    prefix_command,
    description_localized("de", "Level-Belohnungs-Rolle verwalten"),
    description_localized("en-US", "Manage a level reward role")
)]
pub async fn levelreward(
    ctx: Context<'_>,
    #[description = "add | remove | list"] action: String,
    #[description = "Level (für add/remove)"] level: Option<i64>,
    #[description = "Rolle (für add)"] role: Option<serenity::Role>,
) -> Result<(), Error> {
    let gid = guild_id(&ctx)?;
    match action.to_ascii_lowercase().as_str() {
        "add" => {
            let level =
                level.ok_or_else(|| AppError::Config("specify a level for 'add'".into()))?;
            let role = role.ok_or_else(|| AppError::Config("specify a role for 'add'".into()))?;
            if level < 1 {
                return Err(AppError::Config("level must be >= 1".into()));
            }
            let role_id = i64::try_from(role.id.get()).unwrap_or(0);
            db::community::add_role_reward(&ctx.data().pool, gid, level, role_id).await?;
            ctx.say(format!(
                "Level-Belohnung gespeichert: Level {level} → **{}**.",
                role.name
            ))
            .await
            .map_err(|e| AppError::subsystem("bot-roles-levelreward-add", e))?;
        }
        "remove" => {
            let level =
                level.ok_or_else(|| AppError::Config("specify a level for 'remove'".into()))?;
            db::community::remove_role_reward(&ctx.data().pool, gid, level).await?;
            ctx.say(format!("Level-Belohnung für Level {level} entfernt."))
                .await
                .map_err(|e| AppError::subsystem("bot-roles-levelreward-remove", e))?;
        }
        "list" => {
            let rewards = db::community::list_role_rewards(&ctx.data().pool, gid).await?;
            let text = if rewards.is_empty() {
                "Keine Level-Belohnungen konfiguriert.".to_string()
            } else {
                format!(
                    "**Level-Belohnungen**:\n{}",
                    rewards
                        .iter()
                        .map(|(level, role_id)| format!("- Level {level} → <@&{role_id}>"))
                        .collect::<Vec<_>>()
                        .join("\n")
                )
            };
            ctx.say(text)
                .await
                .map_err(|e| AppError::subsystem("bot-roles-levelreward-list", e))?;
        }
        other => {
            return Err(AppError::Config(format!(
                "unknown action '{other}' (use add, remove or list)"
            )));
        }
    }
    Ok(())
}
