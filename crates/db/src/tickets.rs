//! Ticket repository: teams, categories, tickets, notes, messages,
//! transcripts, and ratings.

use sqlx::SqlitePool;

use shared::error::Result;

/// A ticket-category row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Category {
    /// Category id.
    pub id: i64,
    /// Guild scope.
    pub guild_id: i64,
    /// Display name.
    pub name: String,
    /// Panel channel this category is posted in.
    pub channel_id: i64,
    /// Optional support team.
    pub team_id: Option<i64>,
    /// Channel-name prefix for created tickets.
    pub prefix: Option<String>,
    /// Auto-close after N hours (None = never).
    pub auto_close_hours: Option<i64>,
}

/// A ticket row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Ticket {
    /// Ticket id.
    pub id: i64,
    /// Guild scope.
    pub guild_id: i64,
    /// Category.
    pub category_id: i64,
    /// Per-guild running number.
    pub number: i64,
    /// Ticket channel.
    pub channel_id: i64,
    /// Creator snowflake.
    pub creator_id: i64,
    /// `open` | `claimed` | `closed`.
    pub status: String,
    /// `low` | `medium` | `high` | `urgent`.
    pub priority: String,
    /// Assigned moderator snowflake.
    pub assigned_to: Option<i64>,
    /// Subject line.
    pub subject: String,
    /// ISO-8601 claim time.
    pub claimed_at: Option<String>,
    /// ISO-8601 close time.
    pub closed_at: Option<String>,
    /// Closer snowflake.
    pub closed_by: Option<i64>,
    /// 1-5 rating.
    pub rating: Option<i64>,
    /// Free-text rating comment.
    pub rating_comment: Option<String>,
}

/// Creates a ticket team.
pub async fn create_team(pool: &SqlitePool, guild_id: i64, name: &str) -> Result<i64> {
    let res = sqlx::query("INSERT INTO ticket_team (guild_id, name) VALUES (?1, ?2)")
        .bind(guild_id)
        .bind(name)
        .execute(pool)
        .await?;
    Ok(res.last_insert_rowid())
}

/// Adds a team member.
pub async fn add_team_member(pool: &SqlitePool, team_id: i64, user_id: i64) -> Result<()> {
    sqlx::query("INSERT OR IGNORE INTO ticket_team_member (team_id, user_id) VALUES (?1, ?2)")
        .bind(team_id)
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Lists team member ids.
pub async fn list_team_members(pool: &SqlitePool, team_id: i64) -> Result<Vec<i64>> {
    let rows: Vec<(i64,)> =
        sqlx::query_as("SELECT user_id FROM ticket_team_member WHERE team_id = ?1")
            .bind(team_id)
            .fetch_all(pool)
            .await?;
    Ok(rows.into_iter().map(|(u,)| u).collect())
}

/// A ticket-team row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Team {
    /// Team id.
    pub id: i64,
    /// Guild scope.
    pub guild_id: i64,
    /// Display name (unique per guild).
    pub name: String,
    /// Optional description.
    pub description: Option<String>,
}

/// Lists the teams of a guild.
pub async fn list_teams(pool: &SqlitePool, guild_id: i64) -> Result<Vec<Team>> {
    let rows = sqlx::query_as::<_, Team>(
        "SELECT id, guild_id, name, description FROM ticket_team WHERE guild_id = ?1 ORDER BY name",
    )
    .bind(guild_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Removes a user from a team.
pub async fn remove_team_member(pool: &SqlitePool, team_id: i64, user_id: i64) -> Result<()> {
    sqlx::query("DELETE FROM ticket_team_member WHERE team_id = ?1 AND user_id = ?2")
        .bind(team_id)
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Creates a ticket category; returns its id.
#[allow(clippy::too_many_arguments)]
pub async fn create_category(
    pool: &SqlitePool,
    guild_id: i64,
    name: &str,
    channel_id: i64,
    team_id: Option<i64>,
    prefix: Option<&str>,
    auto_close_hours: Option<i64>,
) -> Result<i64> {
    let res = sqlx::query(
        "INSERT INTO ticket_category (guild_id, name, channel_id, team_id, prefix, auto_close_hours)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )
    .bind(guild_id)
    .bind(name)
    .bind(channel_id)
    .bind(team_id)
    .bind(prefix)
    .bind(auto_close_hours)
    .execute(pool)
    .await?;
    Ok(res.last_insert_rowid())
}

/// Lists categories of a guild.
pub async fn list_categories(pool: &SqlitePool, guild_id: i64) -> Result<Vec<Category>> {
    let rows = sqlx::query_as::<_, Category>(
        "SELECT * FROM ticket_category WHERE guild_id = ?1 ORDER BY name",
    )
    .bind(guild_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Loads a category by panel channel id.
pub async fn get_category_by_channel(
    pool: &SqlitePool,
    channel_id: i64,
) -> Result<Option<Category>> {
    let row = sqlx::query_as::<_, Category>("SELECT * FROM ticket_category WHERE channel_id = ?1")
        .bind(channel_id)
        .fetch_optional(pool)
        .await?;
    Ok(row)
}

/// Removes a category.
pub async fn delete_category(pool: &SqlitePool, id: i64) -> Result<()> {
    sqlx::query("DELETE FROM ticket_category WHERE id = ?1")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Creates a ticket with the next per-guild number; returns (id, number).
pub async fn create_ticket(
    pool: &SqlitePool,
    guild_id: i64,
    category_id: i64,
    channel_id: i64,
    creator_id: i64,
    subject: &str,
    priority: &str,
) -> Result<(i64, i64)> {
    let mut tx = pool.begin().await?;
    let next: (i64,) =
        sqlx::query_as("SELECT COALESCE(MAX(number), 0) + 1 FROM ticket WHERE guild_id = ?1")
            .bind(guild_id)
            .fetch_one(&mut *tx)
            .await?;
    let res = sqlx::query(
        "INSERT INTO ticket (guild_id, category_id, number, channel_id, creator_id, subject, priority)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )
    .bind(guild_id)
    .bind(category_id)
    .bind(next.0)
    .bind(channel_id)
    .bind(creator_id)
    .bind(subject)
    .bind(priority)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok((res.last_insert_rowid(), next.0))
}

/// Loads a ticket by channel id.
pub async fn get_ticket_by_channel(pool: &SqlitePool, channel_id: i64) -> Result<Option<Ticket>> {
    let row = sqlx::query_as::<_, Ticket>("SELECT * FROM ticket WHERE channel_id = ?1")
        .bind(channel_id)
        .fetch_optional(pool)
        .await?;
    Ok(row)
}

/// Loads a ticket by id.
pub async fn get_ticket(pool: &SqlitePool, id: i64) -> Result<Option<Ticket>> {
    let row = sqlx::query_as::<_, Ticket>("SELECT * FROM ticket WHERE id = ?1")
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(row)
}

/// Lists tickets of a guild, newest first.
pub async fn list_tickets(
    pool: &SqlitePool,
    guild_id: i64,
    status: Option<&str>,
    limit: i64,
) -> Result<Vec<Ticket>> {
    let rows = match status {
        Some(s) => sqlx::query_as::<_, Ticket>(
            "SELECT * FROM ticket WHERE guild_id = ?1 AND status = ?2 ORDER BY id DESC LIMIT ?3",
        )
        .bind(guild_id)
        .bind(s)
        .bind(limit)
        .fetch_all(pool)
        .await?,
        None => {
            sqlx::query_as::<_, Ticket>(
                "SELECT * FROM ticket WHERE guild_id = ?1 ORDER BY id DESC LIMIT ?2",
            )
            .bind(guild_id)
            .bind(limit)
            .fetch_all(pool)
            .await?
        }
    };
    Ok(rows)
}

/// Updates ticket status with timestamps.
pub async fn set_status(
    pool: &SqlitePool,
    id: i64,
    status: &str,
    assigned_to: Option<i64>,
    closed_by: Option<i64>,
) -> Result<()> {
    sqlx::query(
        "UPDATE ticket SET
            status = ?2,
            assigned_to = COALESCE(?3, assigned_to),
            claimed_at = CASE WHEN ?2 = 'claimed' AND claimed_at IS NULL
                THEN strftime('%Y-%m-%dT%H:%M:%SZ','now') ELSE claimed_at END,
            closed_at = CASE WHEN ?2 = 'closed'
                THEN strftime('%Y-%m-%dT%H:%M:%SZ','now') ELSE closed_at END,
            closed_by = COALESCE(?4, closed_by)
         WHERE id = ?1",
    )
    .bind(id)
    .bind(status)
    .bind(assigned_to)
    .bind(closed_by)
    .execute(pool)
    .await?;
    Ok(())
}

/// Sets ticket priority.
pub async fn set_priority(pool: &SqlitePool, id: i64, priority: &str) -> Result<()> {
    sqlx::query("UPDATE ticket SET priority = ?2 WHERE id = ?1")
        .bind(id)
        .bind(priority)
        .execute(pool)
        .await?;
    Ok(())
}

/// Saves a rating.
pub async fn set_rating(
    pool: &SqlitePool,
    id: i64,
    rating: i64,
    comment: Option<&str>,
) -> Result<()> {
    sqlx::query("UPDATE ticket SET rating = ?2, rating_comment = ?3 WHERE id = ?1")
        .bind(id)
        .bind(rating)
        .bind(comment)
        .execute(pool)
        .await?;
    Ok(())
}

/// Adds an internal note.
pub async fn add_note(
    pool: &SqlitePool,
    ticket_id: i64,
    author_id: i64,
    content: &str,
) -> Result<()> {
    sqlx::query("INSERT INTO ticket_note (ticket_id, author_id, content) VALUES (?1, ?2, ?3)")
        .bind(ticket_id)
        .bind(author_id)
        .bind(content)
        .execute(pool)
        .await?;
    Ok(())
}

/// Lists notes of a ticket.
pub async fn list_notes(pool: &SqlitePool, ticket_id: i64) -> Result<Vec<(i64, String, String)>> {
    let rows: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT author_id, content, created_at FROM ticket_note WHERE ticket_id = ?1 ORDER BY id",
    )
    .bind(ticket_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Stores a captured ticket message.
pub async fn add_message(
    pool: &SqlitePool,
    ticket_id: i64,
    author_id: i64,
    content: &str,
    timestamp: &str,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO ticket_message (ticket_id, author_id, content, timestamp) VALUES (?1, ?2, ?3, ?4)",
    )
    .bind(ticket_id)
    .bind(author_id)
    .bind(content)
    .bind(timestamp)
    .execute(pool)
    .await?;
    Ok(())
}

/// Lists captured messages of a ticket in chronological order as
/// `(author_id, content, timestamp)` tuples.
pub async fn list_messages(
    pool: &SqlitePool,
    ticket_id: i64,
) -> Result<Vec<(i64, String, String)>> {
    let rows: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT author_id, content, timestamp FROM ticket_message WHERE ticket_id = ?1 ORDER BY id",
    )
    .bind(ticket_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Stores a generated transcript.
pub async fn add_transcript(
    pool: &SqlitePool,
    ticket_id: i64,
    format: &str,
    content: &str,
    generated_by: Option<i64>,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO ticket_transcript (ticket_id, format, content, generated_by) VALUES (?1, ?2, ?3, ?4)",
    )
    .bind(ticket_id)
    .bind(format)
    .bind(content)
    .bind(generated_by)
    .execute(pool)
    .await?;
    Ok(())
}

/// Lists transcripts of a ticket (newest first).
pub async fn list_transcripts(
    pool: &SqlitePool,
    ticket_id: i64,
) -> Result<Vec<(String, String, String)>> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT format, content, created_at FROM ticket_transcript WHERE ticket_id = ?1 ORDER BY id DESC",
    )
    .bind(ticket_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Aggregated rating statistics of a guild: number of rated tickets and the
/// average rating (0 when nothing was rated yet).
pub async fn rating_summary(pool: &SqlitePool, guild_id: i64) -> Result<(i64, f64)> {
    let row = sqlx::query_as::<_, (i64, Option<f64>)>(
        "SELECT COUNT(*), AVG(rating) FROM ticket WHERE guild_id = ?1 AND rating IS NOT NULL",
    )
    .bind(guild_id)
    .fetch_one(pool)
    .await?;
    Ok((row.0, row.1.unwrap_or(0.0)))
}

/// Tickets eligible for auto-close: open/claimed, category has auto_close_hours,
/// and no activity within the window.
pub async fn list_auto_close_candidates(pool: &SqlitePool) -> Result<Vec<Ticket>> {
    let rows = sqlx::query_as::<_, Ticket>(
        "SELECT t.* FROM ticket t
           JOIN ticket_category c ON c.id = t.category_id
          WHERE t.status != 'closed'
            AND c.auto_close_hours IS NOT NULL
            AND NOT EXISTS (
                SELECT 1 FROM ticket_message m
                 WHERE m.ticket_id = t.id
                   AND m.timestamp > strftime('%Y-%m-%dT%H:%M:%SZ','now', '-' || c.auto_close_hours || ' hours')
            )
            AND t.created_at <= strftime('%Y-%m-%dT%H:%M:%SZ','now', '-' || c.auto_close_hours || ' hours')",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// A ticket-escalation row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Escalation {
    /// Escalation id.
    pub id: i64,
    /// Ticket it belongs to.
    pub ticket_id: i64,
    /// Guild scope.
    pub guild_id: i64,
    /// Who escalated.
    pub escalated_by: i64,
    /// Why it was escalated.
    pub reason: String,
    /// `open` | `resolved`.
    pub status: String,
    /// Resolver snowflake.
    pub resolved_by: Option<i64>,
    /// ISO-8601 resolve time.
    pub resolved_at: Option<String>,
    /// ISO-8601 creation time.
    pub created_at: String,
}

/// Records a new escalation; returns its id.
pub async fn create_escalation(
    pool: &SqlitePool,
    ticket_id: i64,
    guild_id: i64,
    escalated_by: i64,
    reason: &str,
) -> Result<i64> {
    let res = sqlx::query(
        "INSERT INTO ticket_escalation (ticket_id, guild_id, escalated_by, reason)
         VALUES (?1, ?2, ?3, ?4)",
    )
    .bind(ticket_id)
    .bind(guild_id)
    .bind(escalated_by)
    .bind(reason)
    .execute(pool)
    .await?;
    Ok(res.last_insert_rowid())
}

/// Loads an escalation by id.
pub async fn get_escalation(pool: &SqlitePool, id: i64) -> Result<Option<Escalation>> {
    let row = sqlx::query_as::<_, Escalation>("SELECT * FROM ticket_escalation WHERE id = ?1")
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(row)
}

/// Lists escalations of a guild, newest first, optionally filtered by status.
pub async fn list_escalations(
    pool: &SqlitePool,
    guild_id: i64,
    status: Option<&str>,
) -> Result<Vec<Escalation>> {
    let rows = match status {
        Some(s) => sqlx::query_as::<_, Escalation>(
            "SELECT * FROM ticket_escalation WHERE guild_id = ?1 AND status = ?2 ORDER BY id DESC",
        )
        .bind(guild_id)
        .bind(s)
        .fetch_all(pool)
        .await?,
        None => {
            sqlx::query_as::<_, Escalation>(
                "SELECT * FROM ticket_escalation WHERE guild_id = ?1 ORDER BY id DESC",
            )
            .bind(guild_id)
            .fetch_all(pool)
            .await?
        }
    };
    Ok(rows)
}

/// Marks an escalation resolved (only touches rows that are still open).
pub async fn resolve_escalation(pool: &SqlitePool, id: i64, resolved_by: i64) -> Result<()> {
    sqlx::query(
        "UPDATE ticket_escalation
            SET status = 'resolved',
                resolved_by = ?2,
                resolved_at = strftime('%Y-%m-%dT%H:%M:%SZ','now')
          WHERE id = ?1 AND status = 'open'",
    )
    .bind(id)
    .bind(resolved_by)
    .execute(pool)
    .await?;
    Ok(())
}
