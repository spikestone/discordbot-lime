-- 0005_server_stats.sql
-- Periodic server statistics snapshots (dashboard charts + /servers/stats).
-- Written by the stats collector loop, one row per collection cycle per guild.
CREATE TABLE server_stat (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id      INTEGER NOT NULL REFERENCES server(guild_id) ON DELETE CASCADE,
    member_count  INTEGER NOT NULL DEFAULT 0,
    human_count   INTEGER NOT NULL DEFAULT 0,
    channel_count INTEGER NOT NULL DEFAULT 0,
    role_count    INTEGER NOT NULL DEFAULT 0,
    ticket_open   INTEGER NOT NULL DEFAULT 0,
    case_count    INTEGER NOT NULL DEFAULT 0,
    captured_at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now'))
);
CREATE INDEX idx_server_stat_guild_time ON server_stat (guild_id, captured_at);