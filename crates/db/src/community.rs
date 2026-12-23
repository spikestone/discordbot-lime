//! Community repository: XP, giveaways, polls, reaction roles, autoroles,
//! welcome messages, and temporary voice channels.

use sqlx::SqlitePool;

use shared::error::Result;

/// XP profile row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct XpProfile {
    /// Guild scope.
    pub guild_id: i64,
    /// User snowflake.
    pub user_id: i64,
    /// Total XP.
    pub xp: i64,
    /// Current level.
    pub level: i64,
    /// ISO-8601 of last XP gain (cooldown tracking).
    pub last_gain_at: Option<String>,
}

/// XP configuration row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct XpConfig {
    /// Guild scope.
    pub guild_id: i64,
    /// XP system on/off.
    pub enabled: i64,
    /// Minimum XP per message.
    pub xp_min: i64,
    /// Maximum XP per message.
    pub xp_max: i64,
    /// Cooldown between gains in seconds.
    pub cooldown_s: i64,
    /// Voice XP on/off.
    pub voice_xp_enabled: i64,
    /// JSON level-reward config.
    pub level_reward_config: String,
}

/// XP levels use a simple quadratic curve: `xp_for_level(n) = 5n² + 100n`.
#[must_use]
pub fn xp_for_level(level: i64) -> i64 {
    5 * level * level + 100 * level
}

/// Computes the level for a total XP amount.
#[must_use]
pub fn level_for_xp(xp: i64) -> i64 {
    let mut level = 0i64;
    while level < 1_000 && xp >= xp_for_level(level + 1) {
        level += 1;
    }
    level
}

/// Ensures the XP config row exists (defaults applied).
pub async fn ensure_xp(pool: &SqlitePool, guild_id: i64) -> Result<()> {
    sqlx::query("INSERT OR IGNORE INTO xp_config (guild_id) VALUES (?1)")
        .bind(guild_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Loads XP config (defaults when missing).
pub async fn get_xp_config(pool: &SqlitePool, guild_id: i64) -> Result<XpConfig> {
    ensure_xp(pool, guild_id).await?;
    let row = sqlx::query_as::<_, XpConfig>("SELECT * FROM xp_config WHERE guild_id = ?1")
        .bind(guild_id)
        .fetch_one(pool)
        .await?;
    Ok(row)
}

/// Updates XP config fields (None = keep).
#[allow(clippy::too_many_arguments)]
pub async fn update_xp_config(
    pool: &SqlitePool,
    guild_id: i64,
    enabled: Option<bool>,
    xp_min: Option<i64>,
    xp_max: Option<i64>,
    cooldown_s: Option<i64>,
    voice_xp_enabled: Option<bool>,
) -> Result<()> {
    ensure_xp(pool, guild_id).await?;
    sqlx::query(
        "UPDATE xp_config SET
            enabled = COALESCE(?2, enabled),
            xp_min = COALESCE(?3, xp_min),
            xp_max = COALESCE(?4, xp_max),
            cooldown_s = COALESCE(?5, cooldown_s),
            voice_xp_enabled = COALESCE(?6, voice_xp_enabled)
         WHERE guild_id = ?1",
    )
    .bind(guild_id)
    .bind(enabled.map(i64::from))
    .bind(xp_min)
    .bind(xp_max)
    .bind(cooldown_s)
    .bind(voice_xp_enabled.map(i64::from))
    .execute(pool)
    .await?;
    Ok(())
}

/// Adds XP to a user profile and returns (new_xp, new_level, leveled_up).
pub async fn add_xp(
    pool: &SqlitePool,
    guild_id: i64,
    user_id: i64,
    amount: i64,
) -> Result<(i64, i64, bool)> {
    sqlx::query(
        "INSERT INTO xp_profile (guild_id, user_id, xp, level, last_gain_at)
         VALUES (?1, ?2, ?3, 0, strftime('%Y-%m-%dT%H:%M:%SZ','now'))
         ON CONFLICT (guild_id, user_id) DO UPDATE SET
            xp = xp + excluded.xp,
            last_gain_at = excluded.last_gain_at",
    )
    .bind(guild_id)
    .bind(user_id)
    .bind(amount)
    .execute(pool)
    .await?;
    let row: (i64, i64) =
        sqlx::query_as("SELECT xp, level FROM xp_profile WHERE guild_id = ?1 AND user_id = ?2")
            .bind(guild_id)
            .bind(user_id)
            .fetch_one(pool)
            .await?;
    let new_level = level_for_xp(row.0);
    if new_level != row.1 {
        sqlx::query("UPDATE xp_profile SET level = ?3 WHERE guild_id = ?1 AND user_id = ?2")
            .bind(guild_id)
            .bind(user_id)
            .bind(new_level)
            .execute(pool)
            .await?;
    }
    Ok((row.0, new_level, new_level > row.1))
}
/// Loads a user's XP profile.
pub async fn get_xp_profile(
    pool: &SqlitePool,
    guild_id: i64,
    user_id: i64,
) -> Result<Option<XpProfile>> {
    let row = sqlx::query_as::<_, XpProfile>(
        "SELECT * FROM xp_profile WHERE guild_id = ?1 AND user_id = ?2",
    )
    .bind(guild_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

/// Top XP users of a guild.
pub async fn xp_leaderboard(
    pool: &SqlitePool,
    guild_id: i64,
    limit: i64,
) -> Result<Vec<XpProfile>> {
    let rows = sqlx::query_as::<_, XpProfile>(
        "SELECT * FROM xp_profile WHERE guild_id = ?1 ORDER BY xp DESC LIMIT ?2",
    )
    .bind(guild_id)
    .bind(limit)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Sets XP for a user directly (dashboard administration).
pub async fn set_xp(pool: &SqlitePool, guild_id: i64, user_id: i64, xp: i64) -> Result<()> {
    let level = level_for_xp(xp);
    sqlx::query(
        "INSERT INTO xp_profile (guild_id, user_id, xp, level) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (guild_id, user_id) DO UPDATE SET xp = excluded.xp, level = excluded.level",
    )
    .bind(guild_id)
    .bind(user_id)
    .bind(xp)
    .bind(level)
    .execute(pool)
    .await?;
    Ok(())
}

/// Adds or updates a level-reward role.
pub async fn add_role_reward(
    pool: &SqlitePool,
    guild_id: i64,
    level: i64,
    role_id: i64,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO role_reward (guild_id, level, role_id) VALUES (?1, ?2, ?3)
         ON CONFLICT (guild_id, level) DO UPDATE SET role_id = excluded.role_id",
    )
    .bind(guild_id)
    .bind(level)
    .bind(role_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Lists level rewards of a guild.
pub async fn list_role_rewards(pool: &SqlitePool, guild_id: i64) -> Result<Vec<(i64, i64)>> {
    let rows: Vec<(i64, i64)> =
        sqlx::query_as("SELECT level, role_id FROM role_reward WHERE guild_id = ?1 ORDER BY level")
            .bind(guild_id)
            .fetch_all(pool)
            .await?;
    Ok(rows)
}

/// Removes a level reward.
pub async fn remove_role_reward(pool: &SqlitePool, guild_id: i64, level: i64) -> Result<()> {
    sqlx::query("DELETE FROM role_reward WHERE guild_id = ?1 AND level = ?2")
        .bind(guild_id)
        .bind(level)
        .execute(pool)
        .await?;
    Ok(())
}

/// A giveaway row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Giveaway {
    /// Giveaway id.
    pub id: i64,
    /// Guild scope.
    pub guild_id: i64,
    /// Announcement channel.
    pub channel_id: i64,
    /// Discord message id of the announcement.
    pub message_id: Option<i64>,
    /// Prize description.
    pub prize: String,
    /// Number of winners to draw.
    pub winners_count: i64,
    /// ISO-8601 end time.
    pub ends_at: String,
    /// `active` | `ended` | `cancelled`.
    pub status: String,
    /// Creator snowflake.
    pub creator_id: i64,
    /// JSON array of winner ids once drawn.
    pub winner_ids: Option<String>,
}

/// A poll row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Poll {
    /// Poll id.
    pub id: i64,
    /// Guild scope.
    pub guild_id: i64,
    /// Channel.
    pub channel_id: i64,
    /// Discord message id.
    pub message_id: Option<i64>,
    /// Question text.
    pub question: String,
    /// JSON array of option texts.
    pub options: String,
    /// ISO-8601 end time (optional).
    pub ends_at: Option<String>,
    /// `active` | `ended` | `cancelled`.
    pub status: String,
    /// Creator snowflake.
    pub creator_id: i64,
    /// 1 = anonymous votes.
    pub anonymous: i64,
}

/// Creates a giveaway; returns its id.
#[allow(clippy::too_many_arguments)]
pub async fn create_giveaway(
    pool: &SqlitePool,
    guild_id: i64,
    channel_id: i64,
    prize: &str,
    winners_count: i64,
    ends_at: &str,
    creator_id: i64,
) -> Result<i64> {
    let res = sqlx::query(
        "INSERT INTO giveaway (guild_id, channel_id, prize, winners_count, ends_at, creator_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )
    .bind(guild_id)
    .bind(channel_id)
    .bind(prize)
    .bind(winners_count)
    .bind(ends_at)
    .bind(creator_id)
    .execute(pool)
    .await?;
    Ok(res.last_insert_rowid())
}

/// Stores the announcement message id of a giveaway.
pub async fn set_giveaway_message(pool: &SqlitePool, id: i64, message_id: i64) -> Result<()> {
    sqlx::query("UPDATE giveaway SET message_id = ?2 WHERE id = ?1")
        .bind(id)
        .bind(message_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Loads a giveaway.
pub async fn get_giveaway(pool: &SqlitePool, id: i64) -> Result<Option<Giveaway>> {
    let row = sqlx::query_as::<_, Giveaway>("SELECT * FROM giveaway WHERE id = ?1")
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(row)
}

/// Lists giveaways due for ending (active, ends_at <= now).
pub async fn list_ended_giveaways(pool: &SqlitePool) -> Result<Vec<Giveaway>> {
    let rows = sqlx::query_as::<_, Giveaway>(
        "SELECT * FROM giveaway
          WHERE status = 'active'
            AND ends_at <= strftime('%Y-%m-%dT%H:%M:%SZ','now')",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Lists active giveaways of a guild.
pub async fn list_active_giveaways(pool: &SqlitePool, guild_id: i64) -> Result<Vec<Giveaway>> {
    let rows = sqlx::query_as::<_, Giveaway>(
        "SELECT * FROM giveaway WHERE guild_id = ?1 AND status = 'active' ORDER BY id",
    )
    .bind(guild_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Enters a user into a giveaway (idempotent).
pub async fn enter_giveaway(pool: &SqlitePool, giveaway_id: i64, user_id: i64) -> Result<()> {
    sqlx::query("INSERT OR IGNORE INTO giveaway_entry (giveaway_id, user_id) VALUES (?1, ?2)")
        .bind(giveaway_id)
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Draws `count` random winners from the entries.
pub async fn draw_winners(pool: &SqlitePool, giveaway_id: i64, count: i64) -> Result<Vec<i64>> {
    let entries: Vec<(i64,)> =
        sqlx::query_as("SELECT user_id FROM giveaway_entry WHERE giveaway_id = ?1")
            .bind(giveaway_id)
            .fetch_all(pool)
            .await?;
    let ids: Vec<i64> = entries.into_iter().map(|(u,)| u).collect();
    // Fisher-Yates with CSPRNG-backed index selection.
    let mut winners = Vec::new();
    let mut pool_ids = ids;
    while !pool_ids.is_empty() && (winners.len() as i64) < count {
        let idx = (shared::crypto::random_token(4)?
            .as_bytes()
            .iter()
            .fold(0u64, |acc, &b| {
                acc.wrapping_mul(31).wrapping_add(u64::from(b))
            }))
            % (pool_ids.len() as u64);
        winners.push(pool_ids.remove(idx as usize));
    }
    Ok(winners)
}

/// Finalizes a giveaway with its winners and status.
pub async fn finalize_giveaway(
    pool: &SqlitePool,
    id: i64,
    status: &str,
    winner_ids: Option<&serde_json::Value>,
) -> Result<()> {
    sqlx::query("UPDATE giveaway SET status = ?2, winner_ids = ?3 WHERE id = ?1")
        .bind(id)
        .bind(status)
        .bind(winner_ids.map(serde_json::Value::to_string))
        .execute(pool)
        .await?;
    Ok(())
}

/// Creates a poll; returns its id.
#[allow(clippy::too_many_arguments)]
pub async fn create_poll(
    pool: &SqlitePool,
    guild_id: i64,
    channel_id: i64,
    question: &str,
    options: &serde_json::Value,
    ends_at: Option<&str>,
    creator_id: i64,
    anonymous: bool,
) -> Result<i64> {
    let res = sqlx::query(
        "INSERT INTO poll (guild_id, channel_id, question, options, ends_at, creator_id, anonymous)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )
    .bind(guild_id)
    .bind(channel_id)
    .bind(question)
    .bind(options.to_string())
    .bind(ends_at)
    .bind(creator_id)
    .bind(i64::from(anonymous))
    .execute(pool)
    .await?;
    Ok(res.last_insert_rowid())
}

/// Stores the poll message id.
pub async fn set_poll_message(pool: &SqlitePool, id: i64, message_id: i64) -> Result<()> {
    sqlx::query("UPDATE poll SET message_id = ?2 WHERE id = ?1")
        .bind(id)
        .bind(message_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Loads a poll.
pub async fn get_poll(pool: &SqlitePool, id: i64) -> Result<Option<Poll>> {
    let row = sqlx::query_as::<_, Poll>("SELECT * FROM poll WHERE id = ?1")
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(row)
}

/// Lists active polls of a guild.
pub async fn list_active_polls(pool: &SqlitePool, guild_id: i64) -> Result<Vec<Poll>> {
    let rows = sqlx::query_as::<_, Poll>(
        "SELECT * FROM poll WHERE guild_id = ?1 AND status = 'active' ORDER BY id",
    )
    .bind(guild_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Lists active polls whose end time has passed (all guilds).
pub async fn list_expired_polls(pool: &SqlitePool) -> Result<Vec<Poll>> {
    let rows = sqlx::query_as::<_, Poll>(
        "SELECT * FROM poll
          WHERE status = 'active'
            AND ends_at IS NOT NULL
            AND ends_at <= strftime('%Y-%m-%dT%H:%M:%SZ','now')",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Records (or replaces) a vote.
pub async fn vote(pool: &SqlitePool, poll_id: i64, user_id: i64, option_index: i64) -> Result<()> {
    sqlx::query(
        "INSERT INTO poll_vote (poll_id, user_id, option_index) VALUES (?1, ?2, ?3)
         ON CONFLICT (poll_id, user_id) DO UPDATE SET option_index = excluded.option_index",
    )
    .bind(poll_id)
    .bind(user_id)
    .bind(option_index)
    .execute(pool)
    .await?;
    Ok(())
}

/// Vote counts per option index.
pub async fn poll_results(pool: &SqlitePool, poll_id: i64) -> Result<Vec<(i64, i64)>> {
    let rows: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT option_index, COUNT(*) FROM poll_vote WHERE poll_id = ?1 GROUP BY option_index",
    )
    .bind(poll_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Sets a poll's status.
pub async fn set_poll_status(pool: &SqlitePool, id: i64, status: &str) -> Result<()> {
    sqlx::query("UPDATE poll SET status = ?2 WHERE id = ?1")
        .bind(id)
        .bind(status)
        .execute(pool)
        .await?;
    Ok(())
}

/// Adds a reaction-role mapping.
pub async fn add_reaction_role(
    pool: &SqlitePool,
    guild_id: i64,
    message_id: i64,
    emoji: &str,
    role_id: i64,
) -> Result<()> {
    sqlx::query(
        "INSERT OR REPLACE INTO reaction_role (guild_id, message_id, emoji, role_id)
         VALUES (?1, ?2, ?3, ?4)",
    )
    .bind(guild_id)
    .bind(message_id)
    .bind(emoji)
    .bind(role_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Lists reaction-role mappings of a message.
pub async fn list_reaction_roles(
    pool: &SqlitePool,
    guild_id: i64,
    message_id: i64,
) -> Result<Vec<(String, i64)>> {
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT emoji, role_id FROM reaction_role WHERE guild_id = ?1 AND message_id = ?2",
    )
    .bind(guild_id)
    .bind(message_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Removes one reaction-role mapping.
pub async fn remove_reaction_role(
    pool: &SqlitePool,
    guild_id: i64,
    message_id: i64,
    emoji: &str,
) -> Result<()> {
    sqlx::query("DELETE FROM reaction_role WHERE guild_id = ?1 AND message_id = ?2 AND emoji = ?3")
        .bind(guild_id)
        .bind(message_id)
        .bind(emoji)
        .execute(pool)
        .await?;
    Ok(())
}

/// Adds an autorole.
pub async fn add_autorole(
    pool: &SqlitePool,
    guild_id: i64,
    role_id: i64,
    min_account_age_days: i64,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO autorole (guild_id, role_id, min_account_age_days) VALUES (?1, ?2, ?3)",
    )
    .bind(guild_id)
    .bind(role_id)
    .bind(min_account_age_days)
    .execute(pool)
    .await?;
    Ok(())
}

/// Lists enabled autoroles of a guild.
pub async fn list_autoroles(pool: &SqlitePool, guild_id: i64) -> Result<Vec<(i64, i64)>> {
    let rows: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT role_id, min_account_age_days FROM autorole
          WHERE guild_id = ?1 AND enabled = 1",
    )
    .bind(guild_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Removes an autorole.
pub async fn remove_autorole(pool: &SqlitePool, guild_id: i64, role_id: i64) -> Result<()> {
    sqlx::query("DELETE FROM autorole WHERE guild_id = ?1 AND role_id = ?2")
        .bind(guild_id)
        .bind(role_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Welcome configuration row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct WelcomeConfig {
    /// Guild scope.
    pub guild_id: i64,
    /// Target channel.
    pub channel_id: i64,
    /// On/off.
    pub enabled: i64,
    /// Message template (`%user%`, `%server%`, `%member_count%`).
    pub message: Option<String>,
    /// Optional role granted on join.
    pub auto_role_id: Option<i64>,
}

/// Saves the welcome configuration.
pub async fn set_welcome(
    pool: &SqlitePool,
    guild_id: i64,
    channel_id: i64,
    enabled: bool,
    message: Option<&str>,
    auto_role_id: Option<i64>,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO welcome_config (guild_id, channel_id, enabled, message, auto_role_id)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (guild_id) DO UPDATE SET
            channel_id = excluded.channel_id,
            enabled = excluded.enabled,
            message = excluded.message,
            auto_role_id = excluded.auto_role_id",
    )
    .bind(guild_id)
    .bind(channel_id)
    .bind(i64::from(enabled))
    .bind(message)
    .bind(auto_role_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Loads the welcome configuration.
pub async fn get_welcome(pool: &SqlitePool, guild_id: i64) -> Result<Option<WelcomeConfig>> {
    let row = sqlx::query_as::<_, WelcomeConfig>(
        "SELECT * FROM welcome_config WHERE guild_id = ?1 AND enabled = 1",
    )
    .bind(guild_id)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

/// Saves temporary-voice configuration.
///
/// `trigger_channel_id` is the voice channel that, when a member joins, makes
/// the bot spawn a temporary channel for that member; `None` disables the
/// trigger.
pub async fn set_voice_config(
    pool: &SqlitePool,
    guild_id: i64,
    trigger_channel_id: Option<i64>,
    template_name: &str,
    user_limit: i64,
    bitrate: i64,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO voice_channel_config (guild_id, trigger_channel_id, template_name, user_limit, bitrate)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (guild_id) DO UPDATE SET
            trigger_channel_id = excluded.trigger_channel_id,
            template_name = excluded.template_name,
            user_limit = excluded.user_limit,
            bitrate = excluded.bitrate",
    )
    .bind(guild_id)
    .bind(trigger_channel_id)
    .bind(template_name)
    .bind(user_limit)
    .bind(bitrate)
    .execute(pool)
    .await?;
    Ok(())
}

/// Loads temporary-voice configuration as
/// `(trigger_channel_id, template_name, user_limit, bitrate)`.
pub async fn get_voice_config(
    pool: &SqlitePool,
    guild_id: i64,
) -> Result<Option<(Option<i64>, String, i64, i64)>> {
    let row: Option<(Option<i64>, String, i64, i64)> = sqlx::query_as(
        "SELECT trigger_channel_id, template_name, user_limit, bitrate FROM voice_channel_config WHERE guild_id = ?1",
    )
    .bind(guild_id)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

/// Tracks a temporary voice channel owner.
pub async fn set_temp_voice(
    pool: &SqlitePool,
    channel_id: i64,
    guild_id: i64,
    owner_id: i64,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO temp_voice_state (channel_id, guild_id, owner_id) VALUES (?1, ?2, ?3)
         ON CONFLICT (channel_id) DO UPDATE SET owner_id = excluded.owner_id",
    )
    .bind(channel_id)
    .bind(guild_id)
    .bind(owner_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Forgets a temporary voice channel.
pub async fn clear_temp_voice(pool: &SqlitePool, channel_id: i64) -> Result<()> {
    sqlx::query("DELETE FROM temp_voice_state WHERE channel_id = ?1")
        .bind(channel_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Looks up the owner of a temporary voice channel.
pub async fn get_temp_voice_owner(pool: &SqlitePool, channel_id: i64) -> Result<Option<i64>> {
    let row: Option<(i64,)> =
        sqlx::query_as("SELECT owner_id FROM temp_voice_state WHERE channel_id = ?1")
            .bind(channel_id)
            .fetch_optional(pool)
            .await?;
    Ok(row.map(|(id,)| id))
}
/// Removes temporary-voice configuration for a guild.
pub async fn delete_voice_config(pool: &SqlitePool, guild_id: i64) -> Result<()> {
    sqlx::query("DELETE FROM voice_channel_config WHERE guild_id = ?1")
        .bind(guild_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Looks up the temporary voice channel owned by a user within a guild.
pub async fn find_temp_voice_by_owner(
    pool: &SqlitePool,
    guild_id: i64,
    owner_id: i64,
) -> Result<Option<i64>> {
    let row: Option<(i64,)> = sqlx::query_as(
        "SELECT channel_id FROM temp_voice_state WHERE guild_id = ?1 AND owner_id = ?2",
    )
    .bind(guild_id)
    .bind(owner_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|(id,)| id))
}
