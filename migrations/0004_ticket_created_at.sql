-- Ticket created_at: required by the auto-close heuristic
-- (tickets::list_auto_close_candidates filters on t.created_at).
ALTER TABLE ticket ADD COLUMN created_at TEXT NOT NULL
    DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now'));