-- 0006_automod_hit.sql
-- Rolling-window automod hit tracking.
-- Persists per-user rule hits so threshold/window checks survive worker
-- restarts and are not limited to a single tick cycle. Pruned by the worker.
CREATE TABLE automod_hit (
    id       INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id INTEGER NOT NULL REFERENCES server(guild_id) ON DELETE CASCADE,
    rule_id  INTEGER NOT NULL REFERENCES automod_rule(id) ON DELETE CASCADE,
    user_id  INTEGER NOT NULL,
    hit_at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now'))
);
CREATE INDEX idx_automod_hit_window ON automod_hit (guild_id, rule_id, user_id, hit_at);