//! Central gateway event handler.
//!
//! - Guild registration on [`serenity::FullEvent::GuildCreate`]: new guilds
//!   start as *pending approval* (`enabled = 0`) and the first configured bot
//!   owner gets a DM; approval happens via `/approve` or the dashboard API.
//! - XP awarding with the guild's cooldown setting plus role rewards on
//!   level-up.
//! - Welcome messages, auto roles (with account-age gate) and join-rate raid
//!   monitoring on member join.
//! - Reaction-role assignment/revocation, giveaway entries (🎉) and poll
//!   votes (number emojis).
//! - Auto-mod driven by `moderation_config`: rolling-window anti-spam with
//!   configurable action, link-whitelist enforcement and lockdown gating.
//! - Ticket panel buttons (`ticket_open:<category_id>`) and the per-ticket
//!   claim/close buttons (`ticket_claim:<id>` / `ticket_close:<id>`), because
//!   poise 0.7 has no interactive-component commands.
//! - Temporary voice channels ([`serenity::FullEvent::VoiceStateUpdate`]):
//!   joining the configured trigger channel spawns a channel named after the
//!   member, and a temp channel that empties out is deleted again.
//!
//! `FullEvent::GuildMemberAddition` needs the privileged `GUILD_MEMBERS`
//! intent and the link check needs `MESSAGE_CONTENT`. `crate::run` requests
//! them only when `PRIVILEGED_INTENTS=true` (and they are approved in the
//! Discord Developer Portal); otherwise those paths stay inert.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use poise::serenity_prelude as serenity;
use shared::config::Config;
use shared::error::AppError;
use shared::{i18n, phishing};
use sqlx::SqlitePool;

use crate::commands::community::{emoji_for, GIVEAWAY_EMOJI};
use crate::commands::tickets::{CLAIM_PREFIX, CLOSE_PREFIX, OPEN_PREFIX};
use crate::{Data, Error};

/// Recent message timestamps per user for the anti-spam check.
static SPAM_HITS: Mutex<Vec<(u64, VecDeque<i64>)>> = Mutex::new(Vec::new());

/// Timeout applied to spam offenders, in seconds.
const SPAM_TIMEOUT_SECS: i64 = 60;

/// Accounts younger than this many days count towards the anti-raid ratio.
const RAID_YOUNG_AGE_DAYS: i64 = 7;

/// Poise framework context handed to [`handle`] for every gateway event.
type Fw<'a> = poise::FrameworkContext<'a, Data, Error>;

/// Routes one gateway event to the matching handler.
pub async fn handle(fw: Fw<'_>, event: &serenity::FullEvent) -> Result<(), Error> {
    let pool: &SqlitePool = &fw.user_data.pool;
    let http = &fw.serenity_context.http;
    match event {
        serenity::FullEvent::Ready { .. } => {
            tracing::info!("bot ready");
            Ok(())
        }
        serenity::FullEvent::GuildCreate { guild, .. } => {
            on_guild_create(pool, &fw.user_data.config, http, guild).await
        }
        serenity::FullEvent::GuildMemberAddition { new_member } => {
            on_member_join(pool, &fw.serenity_context.cache, http, new_member).await
        }
        serenity::FullEvent::Message { new_message } => on_message(pool, http, new_message).await,
        serenity::FullEvent::ReactionAdd { add_reaction } => {
            on_reaction(pool, http, add_reaction, false).await
        }
        serenity::FullEvent::ReactionRemove { removed_reaction } => {
            on_reaction(pool, http, removed_reaction, true).await
        }
        serenity::FullEvent::InteractionCreate {
            interaction: serenity::Interaction::Component(component),
        } => on_component(pool, http, component).await,
        serenity::FullEvent::VoiceStateUpdate { new, .. } => {
            on_voice_state(pool, &fw.serenity_context.cache, http, new).await
        }
        _ => Ok(()),
    }
}

/// Registers a newly joined guild as *pending approval* (`enabled = 0`) and
/// notifies the first configured bot owner, so it can be approved via
/// `/approve` or the dashboard API.
async fn on_guild_create(
    pool: &SqlitePool,
    config: &Arc<Config>,
    http: &serenity::Http,
    guild: &serenity::Guild,
) -> Result<(), Error> {
    let gid = i64::try_from(guild.id.get()).unwrap_or(0);
    db::servers::register_guild(pool, gid).await?;
    db::community::ensure_xp(pool, gid).await?;
    notify_pending_guild(config, http, guild).await;
    tracing::info!(guild_id = gid, name = %guild.name, "guild pending approval");
    Ok(())
}

/// DMs the first configured bot owner about a pending guild (best effort).
async fn notify_pending_guild(
    config: &Arc<Config>,
    http: &serenity::Http,
    guild: &serenity::Guild,
) {
    let Some(&owner) = config.bot_owner_ids.first() else {
        return;
    };
    let text = format!(
        "**Neuer Server wartet auf Freischaltung:** {} (`{}`)\n\
         Freischalten mit `/approve {}` oder über die Dashboard-API.",
        guild.name, guild.id, guild.id
    );
    match serenity::UserId::from(owner).create_dm_channel(http).await {
        Ok(channel) => {
            let msg = serenity::CreateMessage::new().content(text);
            if let Err(e) = channel.id.send_message(http, msg).await {
                tracing::warn!(error = %e, "could not DM bot owner about pending guild");
            }
        }
        Err(e) => tracing::warn!(error = %e, "could not open DM channel with bot owner"),
    }
}

/// Welcomes new members, grants auto roles and monitors the join rate.
async fn on_member_join(
    pool: &SqlitePool,
    cache: &serenity::Cache,
    http: &serenity::Http,
    member: &serenity::Member,
) -> Result<(), Error> {
    let gid = i64::try_from(member.guild_id.get()).unwrap_or(0);
    let uid = i64::try_from(member.user.id.get()).unwrap_or(0);
    let age_days = account_age_days(member.user.id.get());

    // Always record joins: `joins_last_hour` powers raid detection. The
    // event type encodes the young-account flag for the auto-lockdown ratio.
    let young = age_days < RAID_YOUNG_AGE_DAYS;
    let event_type = if young {
        "member_join_young"
    } else {
        "member_join"
    };
    db::security::record_event(
        pool,
        gid,
        event_type,
        Some(uid),
        None,
        serde_json::json!({
            "user": member.user.name,
            "age_days": age_days,
            "created_at": member.user.created_at().to_rfc3339(),
        }),
    )
    .await?;

    // Anti-raid: log young accounts and flag join-rate spikes.
    let mod_config = db::moderation::get_config(pool, gid).await?;
    if mod_config.antiraid_enabled == 1 {
        if mod_config.min_account_age_days > 0 && age_days < mod_config.min_account_age_days {
            db::security::record_event(
                pool,
                gid,
                "young_account",
                Some(uid),
                None,
                serde_json::json!({
                    "age_days": age_days,
                    "min_age_days": mod_config.min_account_age_days,
                }),
            )
            .await?;
        }
        if mod_config.max_joins_per_hour > 0 {
            let joins = db::security::joins_last_hour(pool, gid).await?;
            if joins >= mod_config.max_joins_per_hour {
                db::security::record_event(
                    pool,
                    gid,
                    "raid",
                    Some(uid),
                    Some("join-rate monitoring"),
                    serde_json::json!({ "joins_last_hour": joins }),
                )
                .await?;
            }
        }
    }

    // Auto-lockdown gate: a young-account-heavy join spike triggers it.
    check_auto_lockdown(pool, cache, http, member).await?;

    // Auto roles from the `autorole` table, gated by minimum account age.
    for (role_id, min_age_days) in db::community::list_autoroles(pool, gid).await? {
        let age_ok = min_age_days <= 0 || age_days >= min_age_days;
        if age_ok {
            let _ = http
                .add_member_role(
                    member.guild_id,
                    member.user.id,
                    serenity::RoleId::new(u64::try_from(role_id).unwrap_or(0)),
                    Some("auto role"),
                )
                .await;
        }
    }

    // Welcome message plus the welcome-config auto role.
    if let Some(config) = db::community::get_welcome(pool, gid).await? {
        if config.channel_id > 0 {
            let (server, count) = cache
                .guild(member.guild_id)
                .map(|g| (g.name.to_string(), g.member_count))
                .unwrap_or_default();
            let lang = guild_language(pool, gid).await;
            let text = config
                .message
                .unwrap_or_else(|| i18n::t(&lang, "welcome_default"))
                .replace("%user%", &format!("<@{}>", member.user.id))
                .replace("%server%", &server)
                .replace("%member_count%", &count.to_string());
            let _ = serenity::ChannelId::new(u64::try_from(config.channel_id).unwrap_or(0))
                .say(http, text)
                .await;
        }
        if let Some(role_id) = config.auto_role_id {
            let _ = http
                .add_member_role(
                    member.guild_id,
                    member.user.id,
                    serenity::RoleId::new(u64::try_from(role_id).unwrap_or(0)),
                    Some("welcome auto role"),
                )
                .await;
        }
    }
    Ok(())
}

/// Derives a Discord account age in days from the snowflake timestamp.
///
/// The user object does not expose the creation date, but the snowflake
/// encodes it as milliseconds since the Discord epoch (2015-01-01).
fn account_age_days(user_id: u64) -> i64 {
    const DISCORD_EPOCH_MS: i64 = 1_420_070_400_000;
    let created_ms = i64::try_from(user_id >> 22)
        .unwrap_or(0)
        .wrapping_add(DISCORD_EPOCH_MS);
    (Utc::now().timestamp_millis() - created_ms).div_euclid(86_400_000)
}

/// Enforces the lockdown, runs the auto-mod checks and awards XP.
/// Applies the configured action to a rule/filter violation: deletes the
/// message, records a `security_event` and executes warn/timeout/kick/ban.
/// The bot's own user id is used as the acting moderator so the audit trail
/// stays complete.
async fn apply_automod_action(
    pool: &SqlitePool,
    http: &serenity::Http,
    guild: serenity::GuildId,
    message: &serenity::Message,
    action: &str,
    rule_type: &str,
) -> Result<(), Error> {
    let _ = message.delete(http).await;
    let gid = i64::try_from(guild.get()).unwrap_or(0);
    let uid = i64::try_from(message.author.id.get()).unwrap_or(0);
    let bot_id = http
        .get_current_user()
        .await
        .map(|u| i64::try_from(u.id.get()).unwrap_or(0))
        .unwrap_or(0);
    let reason = format!("automod:{rule_type}");
    let case_id =
        db::moderation::create_case(pool, gid, "note", uid, bot_id, Some(&reason), None).await?;
    match action {
        "warn" => {
            db::moderation::add_warn(pool, gid, case_id, uid, bot_id, Some(&reason)).await?;
        }
        "timeout" => {
            let until = Utc::now() + chrono::Duration::seconds(SPAM_TIMEOUT_SECS);
            if let Ok(timestamp) = serenity::Timestamp::from_millis(until.timestamp_millis()) {
                let _ = http
                    .edit_member(
                        guild,
                        message.author.id,
                        &serenity::EditMember::new()
                            .disable_communication_until_datetime(timestamp),
                        Some(&reason),
                    )
                    .await;
            }
        }
        "kick" => {
            let _ = http
                .kick_member(guild, message.author.id, Some(&reason))
                .await;
        }
        "ban" => {
            let _ = guild
                .ban_with_reason(http, message.author.id, 0_u8, &reason)
                .await;
        }
        _ => {}
    }
    db::security::record_event(
        pool,
        gid,
        &format!("automod_{rule_type}"),
        Some(uid),
        Some(action),
        serde_json::json!({ "rule": rule_type, "case_id": case_id }),
    )
    .await?;
    Ok(())
}

/// Evaluates the rule-based filters (word list, invite links) against a new
/// message. Returns true when a violation was handled (caller should stop).
async fn check_automod_rules(
    pool: &SqlitePool,
    http: &serenity::Http,
    guild: serenity::GuildId,
    message: &serenity::Message,
) -> Result<bool, Error> {
    let gid = i64::try_from(guild.get()).unwrap_or(0);
    let rules = db::moderation::list_automod_rules(pool, gid).await?;
    let content = message.content.to_lowercase();
    for rule in rules
        .iter()
        // `raid` rules are evaluated on member joins, not on messages.
        .filter(|r| r.enabled == 1 && r.rule_type != "raid")
    {
        let config: serde_json::Value =
            serde_json::from_str(&rule.config).unwrap_or_else(|_| serde_json::json!({}));
        let hits: i64 = if rule.rule_type == "invite" {
            if content.contains("discord.gg/") || content.contains("discord.com/invite/") {
                1
            } else {
                0
            }
        } else {
            let words: Vec<String> = config
                .get("words")
                .and_then(serde_json::Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(serde_json::Value::as_str)
                        .map(str::to_lowercase)
                        .collect()
                })
                .unwrap_or_default();
            // Word-boundary-ish matching: the term must not be surrounded by
            // further word characters, so "art" does not match "party".
            words
                .iter()
                .filter(|w| {
                    !w.is_empty()
                        && content.match_indices(w.as_str()).any(|(idx, _)| {
                            let before_ok = content[..idx]
                                .chars()
                                .next_back()
                                .is_none_or(|c| !c.is_alphanumeric());
                            let after_ok = content[idx + w.len()..]
                                .chars()
                                .next()
                                .is_none_or(|c| !c.is_alphanumeric());
                            before_ok && after_ok
                        })
                })
                .count() as i64
        };
        if hits >= rule.threshold.max(1) {
            apply_automod_action(pool, http, guild, message, &rule.action, &rule.rule_type).await?;
            return Ok(true);
        }
    }
    Ok(false)
}

/// Resolves the guild's configured language (module config, else English).
/// Shared with the slash commands via [`crate::commands`].
pub(crate) async fn guild_language(pool: &SqlitePool, guild_id: i64) -> String {
    db::system::get_module_config(pool, guild_id, "language")
        .await
        .ok()
        .flatten()
        .and_then(|v| {
            v.get("locale")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| "en".to_string())
}

/// Anti-raid auto-lockdown gate for a freshly joined member.
///
/// Records nothing itself (the join is already logged by [`on_member_join`]);
/// instead it evaluates the guild's anti-raid rule after each join and — when
/// the one-hour join rate crosses the rule's threshold and at least half of
/// those joins are young accounts — engages the guild lockdown and posts an
/// alert in the guild's first text channel.
async fn check_auto_lockdown(
    pool: &SqlitePool,
    cache: &serenity::Cache,
    http: &serenity::Http,
    member: &serenity::Member,
) -> Result<(), Error> {
    let gid = member.guild_id.get();
    // The rule list is small; fetch it once per join.
    let rules = db::moderation::list_automod_rules(pool, i64::try_from(gid).unwrap_or(0)).await?;
    let Some(rule) = rules
        .iter()
        .find(|r| r.rule_type == "raid" && r.enabled == 1)
    else {
        return Ok(());
    };
    let one_hour_ago = (Utc::now() - chrono::Duration::hours(1)).to_rfc3339();
    let guild_i = i64::try_from(gid).unwrap_or(0);
    let joins = db::security::count_events_since(pool, guild_i, "member_join", &one_hour_ago)
        .await?
        + db::security::count_events_since(pool, guild_i, "member_join_young", &one_hour_ago)
            .await?;
    if joins < rule.threshold.max(1) {
        return Ok(());
    }
    let young_joins =
        db::security::count_events_since(pool, guild_i, "member_join_young", &one_hour_ago).await?;
    if (young_joins as f64) / (joins as f64) < 0.5 {
        return Ok(());
    }
    db::security::set_lockdown(pool, guild_i, true, None, Some("auto anti-raid")).await?;
    db::security::record_event(
        pool,
        guild_i,
        "lockdown_auto",
        None,
        Some("auto-lockdown engaged"),
        serde_json::json!({ "joins_last_hour": joins }),
    )
    .await?;
    let lang = guild_language(pool, guild_i).await;
    let text = i18n::t_with(
        &lang,
        "auto_lockdown_notice",
        &[
            ("joins", &joins.to_string()),
            (
                "ratio",
                &format!("{:.0}%", (young_joins as f64 / joins as f64) * 100.0),
            ),
        ],
    );
    // Post the alert in the guild's first text channel, when reachable.
    // The id is extracted up front so no cache reference is held across awaits
    // (that would make the future non-Send).
    let text_channel = cache.guild(member.guild_id).and_then(|g| {
        g.channels
            .iter()
            .find(|(_, ch)| ch.kind == serenity::ChannelType::Text)
            .map(|(id, _)| *id)
    });
    if let Some(id) = text_channel {
        let _ = id
            .send_message(http, serenity::CreateMessage::new().content(text))
            .await;
    }
    Ok(())
}

/// Enforces the lockdown, runs the auto-mod checks and awards XP.
async fn on_message(
    pool: &SqlitePool,
    http: &serenity::Http,
    message: &serenity::Message,
) -> Result<(), Error> {
    if message.author.bot {
        return Ok(());
    }
    let Some(guild) = message.guild_id else {
        return Ok(());
    };
    let gid = i64::try_from(guild.get()).unwrap_or(0);
    let uid = i64::try_from(message.author.id.get()).unwrap_or(0);

    // Lockdown: non-whitelisted members cannot post.
    if db::security::is_locked(pool, gid).await?
        && !db::security::is_whitelisted(pool, gid, uid).await?
    {
        let _ = message.delete(http).await;
        return Ok(());
    }

    // Ticket transcripts: log messages posted in open ticket channels.
    let ticket_channel = i64::try_from(message.channel_id.get()).unwrap_or(0);
    if let Some(ticket) = db::tickets::get_ticket_by_channel(pool, ticket_channel).await? {
        if ticket.status != "closed" {
            let _ = db::tickets::add_message(
                pool,
                ticket.id,
                uid,
                &message.content,
                &Utc::now().to_rfc3339(),
            )
            .await;
        }
    }

    // Phishing: delete high-confidence findings, log them and alert the channel.
    if !message.content.is_empty() {
        let lang = guild_language(pool, gid).await;
        for finding in phishing::inspect_text(&message.content) {
            if !finding.kind.is_threat() {
                continue;
            }
            let _ = message.delete(http).await;
            let _ = db::security::record_event(
                pool,
                gid,
                "phishing",
                Some(uid),
                Some(finding.kind.name()),
                serde_json::json!({
                    "host": finding.host,
                    "kind": finding.kind.name(),
                    "channel_id": i64::try_from(message.channel_id.get()).unwrap_or(0),
                }),
            )
            .await;
            let text = i18n::t_with(
                &lang,
                "phishing_detected",
                &[("host", &finding.host), ("kind", finding.kind.name())],
            );
            let _ = message
                .channel_id
                .send_message(http, serenity::CreateMessage::new().content(text))
                .await;
        }
    }

    let mod_config = db::moderation::get_config(pool, gid).await?;

    // Auto-mod: rule-based filters (word/invite) — needs MESSAGE_CONTENT.
    if !message.content.is_empty() && check_automod_rules(pool, http, guild, message).await? {
        return Ok(());
    }

    // Auto-mod: enforce the link whitelist (needs MESSAGE_CONTENT).
    if !message.content.is_empty() {
        let allowed: Vec<String> =
            serde_json::from_str(&mod_config.link_whitelist).unwrap_or_default();
        if !allowed.is_empty() {
            let violated = domains_in(&message.content).iter().any(|domain| {
                !allowed
                    .iter()
                    .any(|w| domain == w || domain.ends_with(&format!(".{w}")))
            });
            if violated {
                let _ = message.delete(http).await;
                let _ = db::security::record_event(
                    pool,
                    gid,
                    "link_purge",
                    Some(uid),
                    Some("deleted"),
                    serde_json::json!({
                        "channel_id": i64::try_from(message.channel_id.get()).unwrap_or(0),
                    }),
                )
                .await;
                return Ok(());
            }
        }
    }

    // Auto-mod: rolling-window anti-spam with the configured action.
    if mod_config.antispam_enabled == 1 {
        let now = Utc::now().timestamp();
        if spam_burst(
            message.author.id.get(),
            now,
            mod_config.antispam_max_msgs,
            mod_config.antispam_interval_s,
        ) {
            clear_spam(message.author.id.get());
            let action = mod_config.autoaction.as_str();
            if action == "timeout" {
                let until = Utc::now() + chrono::Duration::seconds(SPAM_TIMEOUT_SECS);
                if let Ok(timestamp) = serenity::Timestamp::from_millis(until.timestamp_millis()) {
                    let _ = http
                        .edit_member(
                            guild,
                            message.author.id,
                            &serenity::EditMember::new()
                                .disable_communication_until_datetime(timestamp),
                            Some("auto-mod: message burst"),
                        )
                        .await;
                }
            }
            let _ = db::security::record_event(
                pool,
                gid,
                "spam",
                Some(uid),
                Some(action),
                serde_json::json!({
                    "max_msgs": mod_config.antispam_max_msgs,
                    "interval_s": mod_config.antispam_interval_s,
                }),
            )
            .await;
            return Ok(());
        }
    }

    award_xp(pool, http, guild, message.author.id, message).await
}

/// Records a message timestamp and reports whether the burst limit is hit.
fn spam_burst(user: u64, now: i64, max_msgs: i64, interval_s: i64) -> bool {
    let Ok(mut guard) = SPAM_HITS.lock() else {
        return false;
    };
    let interval = interval_s.max(1);
    if guard.len() > 1_000 {
        guard.retain(|(_, hits)| hits.back().is_some_and(|t| now - *t <= interval));
    }
    let hits = match guard.iter().position(|(u, _)| *u == user) {
        Some(index) => &mut guard[index].1,
        None => {
            let index = guard.len();
            guard.push((user, VecDeque::new()));
            &mut guard[index].1
        }
    };
    hits.push_back(now);
    while hits.front().is_some_and(|t| now - *t > interval) {
        hits.pop_front();
    }
    hits.len() as i64 >= max_msgs.max(1)
}

/// Drops the burst history of a user after an action was applied.
fn clear_spam(user: u64) {
    if let Ok(mut guard) = SPAM_HITS.lock() {
        guard.retain(|(u, _)| *u != user);
    }
}

/// Extracts lowercase domains (without scheme and port) from plain text.
fn domains_in(content: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = content;
    while let Some(pos) = rest.find("://") {
        let after = &rest[pos + 3..];
        let domain: String = after
            .chars()
            .take_while(|c| !matches!(c, '/' | '?' | '#' | ' ' | '\n' | '\r' | '\t'))
            .collect();
        let domain = domain.split(':').next().unwrap_or_default().to_lowercase();
        if !domain.is_empty() {
            out.push(domain);
        }
        rest = after;
    }
    out
}

/// Awards XP with the guild's cooldown and grants role rewards on level-up.
async fn award_xp(
    pool: &SqlitePool,
    http: &serenity::Http,
    guild: serenity::GuildId,
    author: serenity::UserId,
    message: &serenity::Message,
) -> Result<(), Error> {
    let gid = i64::try_from(guild.get()).unwrap_or(0);
    let uid = i64::try_from(author.get()).unwrap_or(0);
    let config = db::community::get_xp_config(pool, gid).await?;
    if config.enabled == 0 {
        return Ok(());
    }
    if config.cooldown_s > 0 {
        let cooled_down = match db::community::get_xp_profile(pool, gid, uid).await? {
            Some(profile) => match profile
                .last_gain_at
                .as_deref()
                .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
            {
                Some(last) => {
                    (Utc::now() - last.with_timezone(&Utc)).num_seconds() >= config.cooldown_s
                }
                None => true,
            },
            None => true,
        };
        if !cooled_down {
            return Ok(());
        }
    }
    let gain = random_xp(config.xp_min, config.xp_max, message.id.get());
    let (_xp, level, leveled_up) = db::community::add_xp(pool, gid, uid, gain).await?;
    if leveled_up {
        for (reward_level, role_id) in db::community::list_role_rewards(pool, gid).await? {
            if reward_level == level {
                let _ = http
                    .add_member_role(
                        guild,
                        author,
                        serenity::RoleId::new(u64::try_from(role_id).unwrap_or(0)),
                        Some("level-up reward"),
                    )
                    .await;
            }
        }
    }
    Ok(())
}

/// Lightweight pseudo-random XP gain within `[min, max]`.
///
/// Uses the message snowflake mixed with clock nanoseconds as entropy so the
/// crate does not need a `rand` dependency; results still vary per message.
fn random_xp(min: i64, max: i64, seed_base: u64) -> i64 {
    if max <= min {
        return min;
    }
    let nanos = u64::from(Utc::now().timestamp_subsec_nanos());
    let seed = (seed_base ^ nanos.rotate_left(21)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let span = u64::try_from(max.saturating_sub(min).saturating_add(1)).unwrap_or(1);
    min + i64::try_from(seed % span).unwrap_or(0)
}

/// Handles reaction-role toggles, giveaway entries and poll votes.
///
/// `remove` selects the reaction-removal path, which only revokes roles.
async fn on_reaction(
    pool: &SqlitePool,
    http: &serenity::Http,
    reaction: &serenity::Reaction,
    remove: bool,
) -> Result<(), Error> {
    let Some(guild) = reaction.guild_id else {
        return Ok(());
    };
    let Some(user) = reaction.user_id else {
        return Ok(());
    };
    let serenity::ReactionType::Unicode(emoji) = &reaction.emoji else {
        return Ok(());
    };
    let gid = i64::try_from(guild.get()).unwrap_or(0);
    let uid = i64::try_from(user.get()).unwrap_or(0);
    let msg_id = i64::try_from(reaction.message_id.get()).unwrap_or(0);

    // Reaction roles: grant on reaction, revoke on removal.
    for (mapped, role_id) in db::community::list_reaction_roles(pool, gid, msg_id).await? {
        if mapped == *emoji {
            let result = if remove {
                http.remove_member_role(
                    guild,
                    user,
                    serenity::RoleId::new(u64::try_from(role_id).unwrap_or(0)),
                    Some("reaction role removed"),
                )
                .await
            } else {
                http.add_member_role(
                    guild,
                    user,
                    serenity::RoleId::new(u64::try_from(role_id).unwrap_or(0)),
                    Some("reaction role"),
                )
                .await
            };
            let _ = result;
        }
    }

    if remove {
        return Ok(());
    }

    // Giveaway entry via the configured giveaway emoji.
    if emoji == GIVEAWAY_EMOJI {
        for giveaway in db::community::list_active_giveaways(pool, gid).await? {
            if giveaway.message_id == Some(msg_id) {
                db::community::enter_giveaway(pool, giveaway.id, uid).await?;
                break;
            }
        }
        return Ok(());
    }

    // Poll votes: number emojis map to option indexes.
    for option in 1..=10usize {
        if emoji_for(option) != emoji {
            continue;
        }
        for poll in db::community::list_active_polls(pool, gid).await? {
            if poll.message_id == Some(msg_id) {
                db::community::vote(pool, poll.id, uid, i64::try_from(option - 1).unwrap_or(0))
                    .await?;
                break;
            }
        }
        break;
    }
    Ok(())
}

/// Handles ticket component interactions: panel buttons
/// (`ticket_open:<category_id>`) open a new ticket channel, while
/// `ticket_claim:<id>` / `ticket_close:<id>` act on an existing ticket from
/// inside its channel.
async fn on_component(
    pool: &SqlitePool,
    http: &serenity::Http,
    interaction: &serenity::ComponentInteraction,
) -> Result<(), Error> {
    let custom_id = &interaction.data.custom_id;
    if let Some(category_id) = custom_id
        .strip_prefix(OPEN_PREFIX)
        .and_then(|id| id.parse::<i64>().ok())
    {
        return open_ticket(pool, http, interaction, category_id).await;
    }
    if let Some(id) = custom_id
        .strip_prefix(CLAIM_PREFIX)
        .and_then(|id| id.parse::<i64>().ok())
    {
        return ticket_action(pool, http, interaction, "claim", id).await;
    }
    if let Some(id) = custom_id
        .strip_prefix(CLOSE_PREFIX)
        .and_then(|id| id.parse::<i64>().ok())
    {
        return ticket_action(pool, http, interaction, "close", id).await;
    }
    Ok(())
}

/// Opens a ticket channel from a `ticket_open:<category_id>` panel button.
async fn open_ticket(
    pool: &SqlitePool,
    http: &serenity::Http,
    interaction: &serenity::ComponentInteraction,
    category_id: i64,
) -> Result<(), Error> {
    let Some(guild) = interaction.guild_id else {
        return Ok(());
    };
    let gid = i64::try_from(guild.get()).unwrap_or(0);
    let uid = i64::try_from(interaction.user.id.get()).unwrap_or(0);
    let lang = guild_language(pool, gid).await;

    // One open ticket per category and user.
    let tickets = db::tickets::list_tickets(pool, gid, None, 500).await?;
    if let Some(existing) = tickets
        .iter()
        .find(|t| t.creator_id == uid && t.category_id == category_id && t.status != "closed")
    {
        return respond(
            http,
            interaction,
            &i18n::t_with(
                &lang,
                "ticket_exists",
                &[("channel", &existing.channel_id.to_string())],
            ),
        )
        .await;
    }

    let categories = db::tickets::list_categories(pool, gid).await?;
    let Some(category) = categories.iter().find(|c| c.id == category_id) else {
        return respond(http, interaction, &i18n::t(&lang, "ticket_unavailable")).await;
    };

    // Everyone denied, creator allowed; the bot keeps full access as creator.
    let everyone = serenity::PermissionOverwrite {
        allow: serenity::Permissions::empty(),
        deny: serenity::Permissions::VIEW_CHANNEL,
        kind: serenity::PermissionOverwriteType::Role(serenity::RoleId::new(guild.get())),
    };
    let creator = serenity::PermissionOverwrite {
        allow: serenity::Permissions::VIEW_CHANNEL
            | serenity::Permissions::SEND_MESSAGES
            | serenity::Permissions::READ_MESSAGE_HISTORY
            | serenity::Permissions::ATTACH_FILES
            | serenity::Permissions::EMBED_LINKS,
        deny: serenity::Permissions::empty(),
        kind: serenity::PermissionOverwriteType::Member(interaction.user.id),
    };

    let prefix = category.prefix.as_deref().unwrap_or("ticket");
    let name = channel_slug(&format!("{prefix}-{}", interaction.user.name));
    let mut channel = guild
        .create_channel(
            http,
            serenity::CreateChannel::new(name)
                .kind(serenity::ChannelType::Text)
                .permissions([everyone, creator])
                .audit_log_reason("ticket opening"),
        )
        .await
        .map_err(|e| AppError::subsystem("bot-ticket-open", e))?;

    let (ticket_id, number) = db::tickets::create_ticket(
        pool,
        gid,
        category_id,
        i64::try_from(channel.id.get()).unwrap_or(0),
        uid,
        &format!("Ticket aus {}", category.name),
        "medium",
    )
    .await?;

    // Best effort: rename the channel to the per-guild ticket number.
    let _ = channel
        .edit(
            http,
            serenity::EditChannel::new().name(channel_slug(&format!("{prefix}-{number:04}"))),
        )
        .await;

    let claim = serenity::CreateButton::new(format!("{CLAIM_PREFIX}{ticket_id}"))
        .label(i18n::t(&lang, "ticket_claim_label"))
        .style(serenity::ButtonStyle::Success)
        .emoji(serenity::ReactionType::Unicode("🙋".into()));
    let close = serenity::CreateButton::new(format!("{CLOSE_PREFIX}{ticket_id}"))
        .label(i18n::t(&lang, "ticket_close_label"))
        .style(serenity::ButtonStyle::Danger)
        .emoji(serenity::ReactionType::Unicode("🔒".into()));
    let _ = serenity::ChannelId::new(channel.id.get())
        .send_message(
            http,
            serenity::CreateMessage::new()
                .content(i18n::t_with(
                    &lang,
                    "ticket_welcome",
                    &[("user", &interaction.user.id.get().to_string())],
                ))
                .components(vec![serenity::CreateActionRow::Buttons(vec![claim, close])]),
        )
        .await;

    respond(
        http,
        interaction,
        &i18n::t_with(
            &lang,
            "ticket_created",
            &[("channel", &channel.id.get().to_string())],
        ),
    )
    .await
}

/// Handles `ticket_claim:<id>` and `ticket_close:<id>` button presses.
async fn ticket_action(
    pool: &SqlitePool,
    http: &serenity::Http,
    interaction: &serenity::ComponentInteraction,
    action: &str,
    ticket_id: i64,
) -> Result<(), Error> {
    let Some(ticket) = db::tickets::get_ticket(pool, ticket_id).await? else {
        let lang = guild_language(
            pool,
            i64::try_from(interaction.guild_id.map_or(0, |g| g.get())).unwrap_or(0),
        )
        .await;
        return respond(http, interaction, &i18n::t(&lang, "ticket_missing")).await;
    };
    let lang = guild_language(pool, ticket.guild_id).await;
    let chan_u64 = interaction.channel_id.get();
    let chan = i64::try_from(chan_u64).unwrap_or(0);
    if ticket.channel_id != chan {
        return respond(http, interaction, &i18n::t(&lang, "ticket_wrong_ticket")).await;
    }
    let uid = i64::try_from(interaction.user.id.get()).unwrap_or(0);
    let is_admin = interaction
        .member
        .as_ref()
        .and_then(|m| m.permissions)
        .is_some_and(|p| p.contains(serenity::Permissions::ADMINISTRATOR));
    if !ticket_may_act(pool, &ticket, uid, is_admin).await? {
        return respond(http, interaction, &i18n::t(&lang, "ticket_no_permission")).await;
    }
    if ticket.status == "closed" {
        return respond(http, interaction, &i18n::t(&lang, "ticket_already_closed")).await;
    }

    if action == "claim" {
        if ticket.status == "claimed" && ticket.assigned_to.is_some_and(|a| a != uid) {
            return respond(
                http,
                interaction,
                &i18n::t_with(
                    &lang,
                    "ticket_claimed_by_other",
                    &[("user", &ticket.assigned_to.unwrap_or(0).to_string())],
                ),
            )
            .await;
        }
        db::tickets::set_status(pool, ticket.id, "claimed", Some(uid), None).await?;
        let msg = serenity::CreateMessage::new().content(i18n::t_with(
            &lang,
            "ticket_claimed",
            &[("user", &uid.to_string())],
        ));
        let _ = serenity::ChannelId::new(chan_u64)
            .send_message(http, msg)
            .await;
        return respond(http, interaction, &i18n::t(&lang, "ticket_claim_done")).await;
    }

    // Close: mark closed, generate the transcript, announce, then remove the
    // channel.
    db::tickets::set_status(pool, ticket.id, "closed", None, Some(uid)).await?;
    crate::transcript::generate_and_post(pool, http, &ticket, Some(uid)).await?;
    let msg = serenity::CreateMessage::new().content(i18n::t(&lang, "ticket_closing"));
    let _ = serenity::ChannelId::new(chan_u64)
        .send_message(http, msg)
        .await;
    let _ = serenity::ChannelId::new(chan_u64).delete(http).await;
    respond(http, interaction, &i18n::t(&lang, "ticket_closed")).await
}

/// True when the user may claim/close the ticket: creator, guild admin, or a
/// member of the ticket category's support team. Shared with the ticket
/// commands via [`crate::commands::tickets`].
pub(crate) async fn ticket_may_act(
    pool: &SqlitePool,
    ticket: &db::tickets::Ticket,
    uid: i64,
    is_admin: bool,
) -> Result<bool, Error> {
    if uid == ticket.creator_id {
        return Ok(true);
    }
    if is_admin {
        return Ok(true);
    }
    let categories = db::tickets::list_categories(pool, ticket.guild_id).await?;
    let team_id = categories
        .iter()
        .find(|c| c.id == ticket.category_id)
        .and_then(|c| c.team_id);
    if let Some(team_id) = team_id {
        let members = db::tickets::list_team_members(pool, team_id).await?;
        if members.contains(&uid) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Sends an ephemeral acknowledgement for a component interaction.
async fn respond(
    http: &serenity::Http,
    interaction: &serenity::ComponentInteraction,
    text: &str,
) -> Result<(), Error> {
    interaction
        .create_response(
            http,
            serenity::CreateInteractionResponse::Message(
                serenity::CreateInteractionResponseMessage::new()
                    .content(text)
                    .ephemeral(true),
            ),
        )
        .await
        .map_err(|e| AppError::subsystem("bot-ticket-open", e))
}

/// Builds a Discord-safe channel-name slug from arbitrary text.
fn channel_slug(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(60));
    let mut last_dash = false;
    for ch in raw.chars().flat_map(char::to_lowercase) {
        if out.len() >= 60 {
            break;
        }
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            last_dash = false;
        } else if !out.is_empty() && !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        out.push_str("ticket");
    }
    out
}
/// Spawns a temporary voice channel when a member joins the configured trigger
/// channel, and deletes it again once it has emptied out.
///
/// The departing member is located through the `temp_voice_state` owner record
/// (serenity 0.12 does not expose the previous voice state), and the "is it
/// empty" check counts the cached voice states *excluding* the departing user,
/// so it stays correct regardless of whether the cache has already applied the
/// current event.
async fn on_voice_state(
    pool: &SqlitePool,
    cache: &serenity::Cache,
    http: &serenity::Http,
    vs: &serenity::VoiceState,
) -> Result<(), Error> {
    // Voice events only exist inside guilds.
    let Some(guild_id) = vs.guild_id else {
        return Ok(());
    };
    let gid = i64::try_from(guild_id.get()).unwrap_or(0);
    let uid = i64::try_from(vs.user_id.get()).unwrap_or(0);
    let current = vs.channel_id.map(|c| i64::try_from(c.get()).unwrap_or(0));

    // Only act on guilds that configured a trigger channel.
    let Some((trigger, template, user_limit, bitrate)) =
        db::community::get_voice_config(pool, gid).await?
    else {
        return Ok(());
    };
    let trigger = trigger.unwrap_or(0);
    if trigger == 0 {
        return Ok(());
    }

    // Clean up a temp channel the user has left and that is now empty. The
    // owner is always a real user (channels are only created for non-bots), so
    // no bot check is needed here.
    let mut owned = db::community::find_temp_voice_by_owner(pool, gid, uid).await?;
    if let Some(owned_id) = owned {
        if current != Some(owned_id) && is_voice_channel_empty(cache, guild_id, owned_id, uid) {
            if let Err(e) = serenity::ChannelId::new(owned_id as u64).delete(http).await {
                tracing::warn!(error = %e, owned_id, "failed to delete empty temp voice channel");
            }
            db::community::clear_temp_voice(pool, owned_id).await?;
            owned = None;
        }
    }

    // Spawn a temp channel when the user sits in the trigger channel and does
    // not already occupy one of their own.
    if current == Some(trigger) && owned.is_none() {
        // The name template and the bot check need the member; fetch it over
        // HTTP when the event did not carry it (common without GUILD_MEMBERS).
        let member = match vs.member.clone() {
            Some(m) => Some(m),
            None => guild_id.member(http, vs.user_id).await.ok(),
        };
        if member.as_ref().is_some_and(|m| m.user.bot) {
            return Ok(());
        }
        let display = member
            .as_ref()
            .map(|m| m.display_name().to_string())
            .unwrap_or_else(|| uid.to_string());

        let name = channel_slug(&template.replace("%user%", &display));
        let channel = guild_id
            .create_channel(
                http,
                serenity::CreateChannel::new(name)
                    .kind(serenity::ChannelType::Voice)
                    .user_limit(user_limit.max(0) as u32)
                    .bitrate(bitrate.clamp(8_000, 384_000) as u32)
                    .audit_log_reason("temporary voice channel"),
            )
            .await
            .map_err(|e| AppError::subsystem("bot-voice-create", e))?;

        let new_id = i64::try_from(channel.id.get()).unwrap_or(0);
        db::community::set_temp_voice(pool, new_id, gid, uid).await?;

        // Best effort: move the member into the freshly created channel.
        if let Err(e) = guild_id.move_member(http, vs.user_id, channel.id).await {
            tracing::warn!(error = %e, "failed to move member into temp voice channel");
        }
    }
    Ok(())
}

/// Returns `true` when no member other than `exclude_user` is connected to the
/// voice channel `channel_id`.
///
/// Falls back to `false` (keep the channel) when the guild is not cached, so a
/// channel that still has people in it is never deleted by accident.
fn is_voice_channel_empty(
    cache: &serenity::Cache,
    guild_id: serenity::GuildId,
    channel_id: i64,
    exclude_user: i64,
) -> bool {
    let Some(guild) = cache.guild(guild_id) else {
        return false;
    };
    let target = serenity::ChannelId::new(channel_id as u64);
    let exclude = serenity::UserId::new(exclude_user as u64);
    !guild
        .voice_states
        .values()
        .any(|state| state.channel_id == Some(target) && state.user_id != exclude)
}
