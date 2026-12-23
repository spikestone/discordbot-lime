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
    crate::transcript::generate_and_post(
        &ctx.data().pool,
        ctx.http(),
        &ticket,
        Some(i64::try_from(ctx.author().id.get()).unwrap_or(0)),
    )
    .await?;
    let lang = crate::events::guild_language(
        &ctx.data().pool,
        i64::try_from(ctx.guild_id().map_or(0, |g| g.get())).unwrap_or(0),
    )
    .await;
    ctx.say(shared::i18n::t(&lang, "ticket_closing"))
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

/// Loads the ticket of the current channel and the caller's user id.
async fn current_ticket(ctx: &Context<'_>) -> Result<(db::tickets::Ticket, i64), Error> {
    let channel_id = i64::try_from(ctx.channel_id().get()).unwrap_or(0);
    let Some(ticket) = db::tickets::get_ticket_by_channel(&ctx.data().pool, channel_id).await?
    else {
        return Err(AppError::NotFound("this channel is not a ticket".into()));
    };
    let uid = i64::try_from(ctx.author().id.get()).unwrap_or(0);
    Ok((ticket, uid))
}

/// Sets the priority of the current ticket.
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    description_localized("de", "Ticket-Priorität setzen"),
    description_localized("en-US", "Set the ticket priority")
)]
pub async fn priority(
    ctx: Context<'_>,
    #[description = "low | medium | high | urgent"] level: String,
) -> Result<(), Error> {
    const LEVELS: &[&str] = &["low", "medium", "high", "urgent"];
    let level = level.to_ascii_lowercase();
    if !LEVELS.contains(&level.as_str()) {
        return Err(AppError::Config(format!(
            "unknown level '{level}' (use {})",
            LEVELS.join(", ")
        )));
    }
    let (ticket, uid) = current_ticket(&ctx).await?;
    let is_admin = ctx
        .author_member()
        .await
        .and_then(|m| m.permissions)
        .is_some_and(|p| p.contains(serenity::Permissions::ADMINISTRATOR));
    if !crate::events::ticket_may_act(&ctx.data().pool, &ticket, uid, is_admin).await? {
        return Err(AppError::Forbidden(
            "only the creator or the support team may change the priority".into(),
        ));
    }
    db::tickets::set_priority(&ctx.data().pool, ticket.id, &level).await?;
    ctx.say(format!(
        "Priorität des Tickets #{} gesetzt: **{level}**.",
        ticket.number
    ))
    .await
    .map_err(|e| AppError::subsystem("bot-ticket-priority", e))?;
    Ok(())
}

/// Adds or lists internal team notes of the current ticket.
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    description_localized("de", "Interne Team-Notiz hinzufügen oder anzeigen"),
    description_localized("en-US", "Add or list an internal team note")
)]
pub async fn note(
    ctx: Context<'_>,
    #[description = "leer lassen für Liste / leave empty to list"] content: Option<String>,
) -> Result<(), Error> {
    let (ticket, uid) = current_ticket(&ctx).await?;
    let is_admin = ctx
        .author_member()
        .await
        .and_then(|m| m.permissions)
        .is_some_and(|p| p.contains(serenity::Permissions::ADMINISTRATOR));
    // Notes are internal: the ticket creator is excluded on purpose, so we
    // check team/admin membership directly instead of `ticket_may_act`.
    let in_team = match db::tickets::list_categories(&ctx.data().pool, ticket.guild_id)
        .await?
        .into_iter()
        .find(|c| c.id == ticket.category_id)
        .and_then(|c| c.team_id)
    {
        Some(tid) => db::tickets::list_team_members(&ctx.data().pool, tid)
            .await?
            .contains(&uid),
        None => false,
    };
    if !is_admin && !in_team {
        return Err(AppError::Forbidden(
            "only the support team may use ticket notes".into(),
        ));
    }
    match content {
        Some(text) if !text.trim().is_empty() => {
            db::tickets::add_note(&ctx.data().pool, ticket.id, uid, text.trim()).await?;
            ctx.say("Interne Notiz gespeichert.")
                .await
                .map_err(|e| AppError::subsystem("bot-ticket-note", e))?;
        }
        _ => {
            let notes = db::tickets::list_notes(&ctx.data().pool, ticket.id).await?;
            if notes.is_empty() {
                ctx.say("Keine internen Notizen.")
                    .await
                    .map_err(|e| AppError::subsystem("bot-ticket-note", e))?;
            } else {
                let lines: Vec<String> = notes
                    .iter()
                    .map(|(author, text, ts)| format!("• <@{author}> ({ts}): {text}"))
                    .collect();
                ctx.say(format!("**Interne Notizen**\n{}", lines.join("\n")))
                    .await
                    .map_err(|e| AppError::subsystem("bot-ticket-note", e))?;
            }
        }
    }
    Ok(())
}
/// Subcommand group: manage ticket support teams (`ticket_team`).
#[poise::command(
    slash_command,
    prefix_command,
    subcommands("team_create", "team_add", "team_remove", "team_list"),
    rename = "team",
    guild_only,
    required_permissions = "ADMINISTRATOR",
    description_localized("de", "Ticket-Teams verwalten"),
    description_localized("en-US", "Manage ticket teams")
)]
pub async fn team(ctx: Context<'_>) -> Result<(), Error> {
    let _ = ctx;
    Ok(())
}

/// Looks up a team of the current guild by (case-insensitive) name.
async fn find_team(ctx: &Context<'_>, name: &str) -> Result<db::tickets::Team, Error> {
    let gid = ctx
        .guild_id()
        .map(|g| i64::try_from(g.get()).unwrap_or(0))
        .ok_or_else(|| AppError::Forbidden("this command only works in servers".into()))?;
    db::tickets::list_teams(&ctx.data().pool, gid)
        .await?
        .into_iter()
        .find(|t| t.name.eq_ignore_ascii_case(name))
        .ok_or_else(|| AppError::NotFound(format!("no team named '{name}'")))
}

/// Creates a new support team.
#[poise::command(
    slash_command,
    prefix_command,
    rename = "create",
    description_localized("de", "Neues Ticket-Team anlegen"),
    description_localized("en-US", "Create a new ticket team")
)]
pub async fn team_create(
    ctx: Context<'_>,
    #[description = "Team-Name"] name: String,
) -> Result<(), Error> {
    let gid = ctx
        .guild_id()
        .map(|g| i64::try_from(g.get()).unwrap_or(0))
        .ok_or_else(|| AppError::Forbidden("this command only works in servers".into()))?;
    let existing = db::tickets::list_teams(&ctx.data().pool, gid).await?;
    if existing.iter().any(|t| t.name.eq_ignore_ascii_case(&name)) {
        return Err(AppError::Config(format!(
            "a team named '{name}' already exists"
        )));
    }
    let id = db::tickets::create_team(&ctx.data().pool, gid, name.trim()).await?;
    ctx.say(format!("Team **{}** angelegt (ID {id}).", name.trim()))
        .await
        .map_err(|e| AppError::subsystem("bot-ticket-team-create", e))?;
    Ok(())
}

/// Adds a user to a support team.
#[poise::command(
    slash_command,
    prefix_command,
    rename = "add",
    description_localized("de", "Nutzer zu einem Ticket-Team hinzufügen"),
    description_localized("en-US", "Add a user to a ticket team")
)]
pub async fn team_add(
    ctx: Context<'_>,
    #[description = "Team-Name"] team: String,
    #[description = "Nutzer / user"] user: serenity::User,
) -> Result<(), Error> {
    let t = find_team(&ctx, &team).await?;
    db::tickets::add_team_member(
        &ctx.data().pool,
        t.id,
        i64::try_from(user.id.get()).unwrap_or(0),
    )
    .await?;
    ctx.say(format!(
        "<@{}> wurde zum Team **{}** hinzugefügt.",
        user.id, t.name
    ))
    .await
    .map_err(|e| AppError::subsystem("bot-ticket-team-add", e))?;
    Ok(())
}

/// Removes a user from a support team.
#[poise::command(
    slash_command,
    prefix_command,
    rename = "remove",
    description_localized("de", "Nutzer aus einem Ticket-Team entfernen"),
    description_localized("en-US", "Remove a user from a ticket team")
)]
pub async fn team_remove(
    ctx: Context<'_>,
    #[description = "Team-Name"] team: String,
    #[description = "Nutzer / user"] user: serenity::User,
) -> Result<(), Error> {
    let t = find_team(&ctx, &team).await?;
    db::tickets::remove_team_member(
        &ctx.data().pool,
        t.id,
        i64::try_from(user.id.get()).unwrap_or(0),
    )
    .await?;
    ctx.say(format!(
        "<@{}> wurde aus Team **{}** entfernt.",
        user.id, t.name
    ))
    .await
    .map_err(|e| AppError::subsystem("bot-ticket-team-remove", e))?;
    Ok(())
}

/// Lists all teams with their members.
#[poise::command(
    slash_command,
    prefix_command,
    rename = "list",
    description_localized("de", "Alle Ticket-Teams auflisten"),
    description_localized("en-US", "List all ticket teams")
)]
pub async fn team_list(ctx: Context<'_>) -> Result<(), Error> {
    let gid = ctx
        .guild_id()
        .map(|g| i64::try_from(g.get()).unwrap_or(0))
        .ok_or_else(|| AppError::Forbidden("this command only works in servers".into()))?;
    let teams = db::tickets::list_teams(&ctx.data().pool, gid).await?;
    if teams.is_empty() {
        ctx.say("Keine Ticket-Teams konfiguriert.")
            .await
            .map_err(|e| AppError::subsystem("bot-ticket-team-list", e))?;
        return Ok(());
    }
    let mut lines = vec!["**Ticket-Teams**".to_string()];
    for t in &teams {
        let members = db::tickets::list_team_members(&ctx.data().pool, t.id).await?;
        let names = members
            .iter()
            .map(|m| format!("<@{m}>"))
            .collect::<Vec<_>>()
            .join(", ");
        let names = if names.is_empty() {
            "—".to_string()
        } else {
            names
        };
        lines.push(format!("• **{}**: {names}", t.name));
    }
    ctx.say(lines.join("\n"))
        .await
        .map_err(|e| AppError::subsystem("bot-ticket-team-list", e))?;
    Ok(())
}

/// Subcommand group: escalate tickets to the support team (`ticket_escalation`).
#[poise::command(
    slash_command,
    prefix_command,
    subcommands("esc_create", "esc_list", "esc_resolve"),
    rename = "escalate",
    guild_only,
    description_localized("de", "Ticket-Eskalationen verwalten"),
    description_localized("en-US", "Manage ticket escalations")
)]
pub async fn escalate(ctx: Context<'_>) -> Result<(), Error> {
    let _ = ctx;
    Ok(())
}

/// True when the caller is a guild admin or a member of any ticket team.
async fn is_support(ctx: &Context<'_>) -> Result<bool, Error> {
    let gid = guild_id(ctx)?;
    let uid = i64::try_from(ctx.author().id.get()).unwrap_or(0);
    let is_admin = ctx
        .author_member()
        .await
        .and_then(|m| m.permissions)
        .is_some_and(|p| p.contains(serenity::Permissions::ADMINISTRATOR));
    if is_admin {
        return Ok(true);
    }
    for team in db::tickets::list_teams(&ctx.data().pool, gid).await? {
        if db::tickets::list_team_members(&ctx.data().pool, team.id)
            .await?
            .contains(&uid)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Sends a notice to the guild's mod-log channel (best effort).
async fn log_escalation(ctx: &Context<'_>, gid: i64, text: &str) {
    let Ok(Some(server)) = db::servers::get(&ctx.data().pool, gid).await else {
        return;
    };
    let Some(channel_id) = server.mod_log_channel_id else {
        return;
    };
    let _ = serenity::ChannelId::new(u64::try_from(channel_id).unwrap_or(0))
        .send_message(ctx.http(), serenity::CreateMessage::new().content(text))
        .await;
}

/// Escalates the current ticket to the support team.
#[poise::command(
    slash_command,
    prefix_command,
    rename = "create",
    description_localized("de", "Aktuelles Ticket eskalieren"),
    description_localized("en-US", "Escalate the current ticket")
)]
pub async fn esc_create(
    ctx: Context<'_>,
    #[description = "Grund / reason"] reason: Option<String>,
) -> Result<(), Error> {
    let (ticket, uid) = current_ticket(&ctx).await?;
    if ticket.status == "closed" {
        return Err(AppError::Config("this ticket is closed".into()));
    }
    let is_admin = ctx
        .author_member()
        .await
        .and_then(|m| m.permissions)
        .is_some_and(|p| p.contains(serenity::Permissions::ADMINISTRATOR));
    if !crate::events::ticket_may_act(&ctx.data().pool, &ticket, uid, is_admin).await? {
        return Err(AppError::Forbidden(
            "only the creator or the support team may escalate".into(),
        ));
    }
    let reason = reason
        .as_deref()
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .unwrap_or("Kein Grund angegeben");
    let id =
        db::tickets::create_escalation(&ctx.data().pool, ticket.id, ticket.guild_id, uid, reason)
            .await?;
    // Ping the assigned moderator and the category's support team (deduped).
    let mut mentions: Vec<String> = Vec::new();
    if let Some(assignee) = ticket.assigned_to.filter(|a| *a != uid) {
        mentions.push(format!("<@{assignee}>"));
    }
    if let Some(team_id) = db::tickets::list_categories(&ctx.data().pool, ticket.guild_id)
        .await?
        .into_iter()
        .find(|c| c.id == ticket.category_id)
        .and_then(|c| c.team_id)
    {
        for member in db::tickets::list_team_members(&ctx.data().pool, team_id).await? {
            if member != uid {
                let mention = format!("<@{member}>");
                if !mentions.contains(&mention) {
                    mentions.push(mention);
                }
            }
        }
    }
    let ping = if mentions.is_empty() {
        String::new()
    } else {
        format!("{} ", mentions.join(" "))
    };
    ctx.say(format!(
        "🚨 {ping}Ticket #{} von <@{uid}> eskaliert (Eskalation #{id}): {reason}",
        ticket.number
    ))
    .await
    .map_err(|e| AppError::subsystem("bot-ticket-escalate", e))?;
    log_escalation(
        &ctx,
        ticket.guild_id,
        &format!(
            "🚨 Ticket #{} eskaliert von <@{uid}>: {reason}",
            ticket.number
        ),
    )
    .await;
    Ok(())
}
/// Lists the open escalations of the guild.
#[poise::command(
    slash_command,
    prefix_command,
    rename = "list",
    description_localized("de", "Offene Eskalationen anzeigen"),
    description_localized("en-US", "List open escalations")
)]
pub async fn esc_list(ctx: Context<'_>) -> Result<(), Error> {
    if !is_support(&ctx).await? {
        return Err(AppError::Forbidden(
            "only the support team may list escalations".into(),
        ));
    }
    let gid = guild_id(&ctx)?;
    let escs = db::tickets::list_escalations(&ctx.data().pool, gid, Some("open")).await?;
    if escs.is_empty() {
        ctx.say("Keine offenen Eskalationen.")
            .await
            .map_err(|e| AppError::subsystem("bot-ticket-escalate-list", e))?;
        return Ok(());
    }
    let mut lines = vec!["**Offene Eskalationen**".to_string()];
    for e in &escs {
        let number = db::tickets::get_ticket(&ctx.data().pool, e.ticket_id)
            .await?
            .map(|t| t.number)
            .unwrap_or(0);
        lines.push(format!(
            "• #{} (Ticket #{number}, <@{}>, {}): {}",
            e.id, e.escalated_by, e.created_at, e.reason
        ));
    }
    ctx.say(lines.join("\n"))
        .await
        .map_err(|e| AppError::subsystem("bot-ticket-escalate-list", e))?;
    Ok(())
}

/// Marks an escalation resolved and announces it in the ticket channel.
#[poise::command(
    slash_command,
    prefix_command,
    rename = "resolve",
    description_localized("de", "Eskalation als gelöst markieren"),
    description_localized("en-US", "Mark an escalation resolved")
)]
pub async fn esc_resolve(
    ctx: Context<'_>,
    #[description = "Eskalations-ID"] escalation_id: i64,
) -> Result<(), Error> {
    let gid = guild_id(&ctx)?;
    let Some(esc) = db::tickets::get_escalation(&ctx.data().pool, escalation_id).await? else {
        return Err(AppError::NotFound("escalation not found".into()));
    };
    if esc.guild_id != gid {
        return Err(AppError::Forbidden(
            "this escalation belongs to another server".into(),
        ));
    }
    if esc.status != "open" {
        return Err(AppError::Config(
            "this escalation is already resolved".into(),
        ));
    }
    if !is_support(&ctx).await? {
        return Err(AppError::Forbidden(
            "only the support team may resolve escalations".into(),
        ));
    }
    let uid = i64::try_from(ctx.author().id.get()).unwrap_or(0);
    db::tickets::resolve_escalation(&ctx.data().pool, esc.id, uid).await?;
    // Best-effort announcement inside the ticket channel.
    if let Some(ticket) = db::tickets::get_ticket(&ctx.data().pool, esc.ticket_id).await? {
        let _ = serenity::ChannelId::new(u64::try_from(ticket.channel_id).unwrap_or(0))
            .send_message(
                ctx.http(),
                serenity::CreateMessage::new().content(format!(
                    "✅ Eskalation #{} von <@{uid}> als gelöst markiert.",
                    esc.id
                )),
            )
            .await;
    }
    ctx.say(format!("Eskalation #{} als gelöst markiert.", esc.id))
        .await
        .map_err(|e| AppError::subsystem("bot-ticket-escalate-resolve", e))?;
    Ok(())
}

/// Modal for rating the current ticket (1-5 stars + optional comment).
#[derive(Debug, poise::Modal)]
#[name = "Ticket bewerten"]
struct RateModal {
    #[name = "Sterne (1-5)"]
    #[placeholder = "z. B. 5"]
    #[min_length = 1]
    #[max_length = 1]
    stars: String,
    #[name = "Kommentar"]
    #[paragraph]
    comment: Option<String>,
}

/// Rates the current ticket via a modal (ticket creator only).
#[poise::command(
    slash_command,
    guild_only,
    description_localized("de", "Ticket bewerten (1-5 Sterne)"),
    description_localized("en-US", "Rate the ticket (1-5 stars)")
)]
pub async fn rate(ctx: poise::ApplicationContext<'_, crate::Data, Error>) -> Result<(), Error> {
    use poise::Modal as _;

    let channel_id = i64::try_from(ctx.channel_id().get()).unwrap_or(0);
    let Some(ticket) = db::tickets::get_ticket_by_channel(&ctx.data().pool, channel_id).await?
    else {
        return Err(AppError::NotFound("this channel is not a ticket".into()));
    };
    // Only the ticket creator rates the support experience.
    let uid = i64::try_from(ctx.author().id.get()).unwrap_or(0);
    if uid != ticket.creator_id {
        return Err(AppError::Forbidden(
            "only the ticket creator may rate it".into(),
        ));
    }
    // The modal must be the first response to the interaction, so every check
    // happens before showing it.
    let Some(data) = RateModal::execute(ctx)
        .await
        .map_err(|e| AppError::subsystem("bot-ticket-rate", e))?
    else {
        // User did not submit in time; nothing to do.
        return Ok(());
    };
    let stars: i64 = data
        .stars
        .trim()
        .parse()
        .map_err(|_| AppError::Config("rating must be a number between 1 and 5".into()))?;
    if !(1..=5).contains(&stars) {
        return Err(AppError::Config("rating must be between 1 and 5".into()));
    }
    let comment = data
        .comment
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty());
    db::tickets::set_rating(&ctx.data().pool, ticket.id, stars, comment).await?;
    ctx.send(
        poise::CreateReply::default().content(format!("Danke für die Bewertung: {stars}/5 ★")),
    )
    .await
    .map_err(|e| AppError::subsystem("bot-ticket-rate", e))?;
    Ok(())
}
