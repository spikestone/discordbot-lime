-- 0007_notification_outbox.sql
-- Outbox for worker -> Discord notification delivery.
-- Workers (no Discord context) enqueue messages; the bot drains the
-- outbox and sends them via the gateway. sent_at = NULL means pending.
CREATE TABLE discord_outbox (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    channel_id INTEGER NOT NULL,
    content    TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now')),
    sent_at    TEXT
);
CREATE INDEX idx_discord_outbox_pending ON discord_outbox (sent_at, id);