-- Ticket escalation: a ticket participant asks the support team (or admins)
-- for help. An escalation stays open until someone resolves it; the row
-- doubles as an audit trail (who, when, why).
CREATE TABLE ticket_escalation (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    ticket_id    INTEGER NOT NULL REFERENCES ticket(id) ON DELETE CASCADE,
    guild_id     INTEGER NOT NULL REFERENCES server(guild_id) ON DELETE CASCADE,
    escalated_by INTEGER NOT NULL,
    reason       TEXT NOT NULL,
    status       TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'resolved')),
    resolved_by  INTEGER,
    resolved_at  TEXT,
    created_at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now'))
);
CREATE INDEX idx_ticket_escalation_guild_status ON ticket_escalation(guild_id, status);
CREATE INDEX idx_ticket_escalation_ticket ON ticket_escalation(ticket_id);