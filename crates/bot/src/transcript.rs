//! Ticket transcript generation.
//!
//! When a ticket closes, [`generate_and_post`] renders the captured messages
//! ([`db::tickets::list_messages`]) into Markdown, stores it in
//! `ticket_transcript` and posts it to the guild's mod-log channel. The
//! renderer is a pure function so it can be unit-tested without Discord.

use poise::serenity_prelude as serenity;
use shared::error::Result;
use sqlx::SqlitePool;

use db::tickets::Ticket;

/// Renders a ticket transcript as Markdown.
///
/// `messages` are `(author_id, content, timestamp)` tuples in chronological
/// order.
pub fn render_markdown(ticket: &Ticket, messages: &[(i64, String, String)]) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "# Ticket #{} — {}\n\n",
        ticket.number, ticket.subject
    ));
    out.push_str(&format!("- **Status:** {}\n", ticket.status));
    out.push_str(&format!("- **Priorität:** {}\n", ticket.priority));
    out.push_str(&format!("- **Ersteller:** <@{}>\n", ticket.creator_id));
    if let Some(assignee) = ticket.assigned_to {
        out.push_str(&format!("- **Betreut von:** <@{assignee}>\n"));
    }
    out.push_str(&format!("- **Nachrichten:** {}\n", messages.len()));
    out.push_str("\n---\n\n");
    for (author, content, ts) in messages {
        out.push_str(&format!("**<@{author}>** *( {ts} )*\n"));
        out.push_str(content);
        out.push_str("\n\n");
    }
    out
}

/// Generates the transcript for `ticket`, stores it and posts it to the
/// guild's mod-log channel (if configured). Never fails the close flow:
/// delivery errors are ignored, only DB errors bubble up.
pub async fn generate_and_post(
    pool: &SqlitePool,
    http: &serenity::Http,
    ticket: &Ticket,
    generated_by: Option<i64>,
) -> Result<()> {
    let messages = db::tickets::list_messages(pool, ticket.id).await?;
    let markdown = render_markdown(ticket, &messages);
    db::tickets::add_transcript(pool, ticket.id, "markdown", &markdown, generated_by).await?;
    if let Some(server) = db::servers::get(pool, ticket.guild_id).await? {
        if let Some(mod_log) = server.mod_log_channel_id {
            let filename = format!("ticket-{}-{}.md", ticket.guild_id, ticket.number);
            let msg = serenity::CreateMessage::new()
                .content(format!(
                    "📄 Transkript von Ticket #{} (<@{}>)",
                    ticket.number, ticket.creator_id
                ))
                .files(vec![serenity::CreateAttachment::bytes(
                    markdown.into_bytes(),
                    filename,
                )]);
            let _ = serenity::ChannelId::new(u64::try_from(mod_log).unwrap_or(0))
                .send_message(http, msg)
                .await;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_ticket() -> Ticket {
        Ticket {
            id: 1,
            guild_id: 42,
            category_id: 7,
            number: 12,
            channel_id: 100,
            creator_id: 11,
            status: "closed".into(),
            priority: "high".into(),
            assigned_to: Some(22),
            subject: "Login-Problem".into(),
            claimed_at: None,
            closed_at: None,
            closed_by: None,
            rating: None,
            rating_comment: None,
        }
    }

    #[test]
    fn transcript_contains_header_and_messages() {
        let ticket = sample_ticket();
        let messages = vec![
            (
                11i64,
                "Hi, ich kann mich nicht einloggen.".to_string(),
                "2026-12-23T10:00:00Z".to_string(),
            ),
            (
                22i64,
                "Willst du eine zurücksetzen?".to_string(),
                "2026-12-23T10:05:00Z".to_string(),
            ),
        ];
        let md = render_markdown(&ticket, &messages);
        assert!(md.contains("# Ticket #12 — Login-Problem"));
        assert!(md.contains("**Priorität:** high"));
        assert!(md.contains("**Betreut von:** <@22>"));
        assert!(
            md.contains("**<@11>** *( 2026-12-23T10:00:00Z )*\nHi, ich kann mich nicht einloggen.")
        );
        assert!(md.contains("**Nachrichten:** 2"));
    }

    #[test]
    fn transcript_handles_empty_message_list() {
        let ticket = sample_ticket();
        let md = render_markdown(&ticket, &[]);
        assert!(md.contains("**Nachrichten:** 0"));
        assert!(!md.contains("**<@"));
    }
}
