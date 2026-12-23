//! Community commands: XP rank/leaderboard, giveaways, polls.

use poise::serenity_prelude as serenity;

use crate::{Context, Error};
use shared::error::AppError;

/// Emoji used to enter giveaways (shared with the event handler).
pub const GIVEAWAY_EMOJI: &str = "🎉";

fn guild_id(ctx: &Context<'_>) -> Result<i64, Error> {
    ctx.guild_id()
        .map(|g| i64::try_from(g.get()).unwrap_or(0))
        .ok_or_else(|| AppError::Forbidden("this command only works in servers".into()))
}

/// Shows your XP rank and level.
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    description_localized("de", "XP-Rang anzeigen"),
    description_localized("en-US", "Show XP rank")
)]
pub async fn rank(
    ctx: Context<'_>,
    #[description = "Nutzer / user"] user: Option<serenity::User>,
) -> Result<(), Error> {
    let gid = guild_id(&ctx)?;
    let target = user
        .as_ref()
        .map(|u| u.id.get())
        .unwrap_or_else(|| ctx.author().id.get());
    let profile =
        db::community::get_xp_profile(&ctx.data().pool, gid, i64::try_from(target).unwrap_or(0))
            .await?;
    let text = match profile {
        Some(p) => format!("**Level {}** — {} XP", p.level, p.xp),
        None => "Noch keine XP erfasst. Schreibe ein paar Nachrichten!".to_string(),
    };
    ctx.say(text)
        .await
        .map_err(|e| AppError::subsystem("bot-rank", e))?;
    Ok(())
}

/// Shows the XP leaderboard.
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    description_localized("de", "XP-Bestenliste anzeigen"),
    description_localized("en-US", "Show the XP leaderboard")
)]
pub async fn leaderboard(ctx: Context<'_>) -> Result<(), Error> {
    let gid = guild_id(&ctx)?;
    let rows = db::community::xp_leaderboard(&ctx.data().pool, gid, 10).await?;
    if rows.is_empty() {
        ctx.say("Die Bestenliste ist noch leer.")
            .await
            .map_err(|e| AppError::subsystem("bot-leaderboard", e))?;
        return Ok(());
    }
    let mut text = String::from("**XP-Bestenliste**\n");
    for (i, row) in rows.iter().enumerate() {
        text.push_str(&format!(
            "{}. <@{}> — Level {} ({} XP)\n",
            i + 1,
            row.user_id,
            row.level,
            row.xp
        ));
    }
    ctx.say(text)
        .await
        .map_err(|e| AppError::subsystem("bot-leaderboard", e))?;
    Ok(())
}

/// Starts a giveaway.
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "MODERATE_MEMBERS",
    description_localized("de", "Gewinnspiel starten"),
    description_localized("en-US", "Start a giveaway")
)]
pub async fn giveaway(
    ctx: Context<'_>,
    #[description = "Preis / prize"] prize: String,
    #[description = "Dauer in Stunden / duration in hours"] hours: i64,
    #[description = "Anzahl Gewinner / winner count"] winners: Option<i64>,
) -> Result<(), Error> {
    let gid = guild_id(&ctx)?;
    if !(1..=8760).contains(&hours) {
        return Err(AppError::Config("hours must be between 1 and 8760".into()));
    }
    let winners_count = winners.unwrap_or(1).clamp(1, 20);
    let ends_at = (chrono::Utc::now() + chrono::Duration::hours(hours))
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string();
    let id = db::community::create_giveaway(
        &ctx.data().pool,
        gid,
        ctx.channel_id().get() as i64,
        &prize,
        winners_count,
        &ends_at,
        i64::try_from(ctx.author().id.get()).unwrap_or(0),
    )
    .await?;
    let msg = ctx
        .say(format!(
            "🎉 **Gewinnspiel #{id}**: **{prize}**\n<@{}> gewinnt {winners_count}x — \
             melde dich mit 🎉 unter <t:{}:R>!",
            ctx.author().id,
            ends_at
        ))
        .await
        .map_err(|e| AppError::subsystem("bot-giveaway", e))?;
    let sent = msg
        .message()
        .await
        .map_err(|e| AppError::subsystem("bot-giveaway", e))?;
    db::community::set_giveaway_message(
        &ctx.data().pool,
        id,
        i64::try_from(sent.id.get()).unwrap_or(0),
    )
    .await?;
    let _ = sent
        .react(
            ctx.http(),
            serenity::ReactionType::Unicode(GIVEAWAY_EMOJI.to_string()),
        )
        .await;
    Ok(())
}

/// Creates a poll.
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    description_localized("de", "Umfrage erstellen"),
    description_localized("en-US", "Create a poll")
)]
pub async fn poll(
    ctx: Context<'_>,
    #[description = "Frage / question"] question: String,
    #[description = "Optionen mit | getrennt / options separated by |"] options: String,
) -> Result<(), Error> {
    let gid = guild_id(&ctx)?;
    let opts: Vec<&str> = options
        .split('|')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if opts.len() < 2 || opts.len() > 10 {
        return Err(AppError::Config(
            "provide 2-10 options separated by |".into(),
        ));
    }
    let json = serde_json::Value::Array(
        opts.iter()
            .map(|o| serde_json::Value::String(o.to_string()))
            .collect(),
    );
    let id = db::community::create_poll(
        &ctx.data().pool,
        gid,
        ctx.channel_id().get() as i64,
        &question,
        &json,
        None,
        i64::try_from(ctx.author().id.get()).unwrap_or(0),
        false,
    )
    .await?;
    let mut text = format!("📊 **{question}**\n");
    for (i, o) in opts.iter().enumerate() {
        text.push_str(&format!("{} — {}\n", emoji_for(i + 1), o));
    }
    text.push_str("\nReagiere mit der passenden Zahl-Emoji, um abzustimmen!");
    let msg = ctx
        .say(text)
        .await
        .map_err(|e| AppError::subsystem("bot-poll", e))?;
    let sent = msg
        .message()
        .await
        .map_err(|e| AppError::subsystem("bot-poll", e))?;
    db::community::set_poll_message(
        &ctx.data().pool,
        id,
        i64::try_from(sent.id.get()).unwrap_or(0),
    )
    .await?;
    for (index, _) in opts.iter().enumerate() {
        let _ = sent
            .react(
                ctx.http(),
                serenity::ReactionType::Unicode(emoji_for(index + 1).to_string()),
            )
            .await;
    }
    Ok(())
}

/// Maps 1-9 to the numbered-emoji string Discord uses for poll voting.
pub(crate) fn emoji_for(n: usize) -> &'static str {
    match n {
        1 => "1️⃣",
        2 => "2️⃣",
        3 => "3️⃣",
        4 => "4️⃣",
        5 => "5️⃣",
        6 => "6️⃣",
        7 => "7️⃣",
        8 => "8️⃣",
        9 => "9️⃣",
        _ => "🔟",
    }
}
