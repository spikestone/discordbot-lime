-- 0001_init.sql
-- Initial schema for the multi-guild Discord bot.
-- Conventions: Discord snowflakes as INTEGER, timestamps as TEXT,
-- enums as TEXT + CHECK constraints, guild-scoped tables carry guild_id.

-- ============================================================
-- Server & ownership
-- ============================================================

CREATE TABLE bot_owner (
    discord_user_id INTEGER PRIMARY KEY,
    username        TEXT NOT NULL,
    created_at      TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now'))
);

CREATE TABLE dashboard_user (
    id                    INTEGER PRIMARY KEY AUTOINCREMENT,
    discord_user_id       INTEGER NOT NULL UNIQUE,
    username              TEXT NOT NULL,
    avatar_hash           TEXT,
    totp_secret_encrypted BLOB,
    totp_enabled          INTEGER NOT NULL DEFAULT 0,
    created_at            TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now')),
    last_login_at         TEXT
);

CREATE TABLE server (
    guild_id                 INTEGER PRIMARY KEY,
    enabled                  INTEGER NOT NULL DEFAULT 0,
    owner_dashboard_user_id INTEGER REFERENCES dashboard_user(id) ON DELETE SET NULL,
    language                 TEXT NOT NULL DEFAULT 'de' CHECK (language IN ('de', 'en')),
    maintenance_mode         INTEGER NOT NULL DEFAULT 0,
    mod_log_channel_id       INTEGER,
    created_at               TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now')),
    enabled_at               TEXT
);

-- ============================================================
-- Dashboard RBAC
-- ============================================================

CREATE TABLE dashboard_permission (
    key         TEXT PRIMARY KEY,
    description TEXT NOT NULL
);

CREATE TABLE dashboard_role (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id    INTEGER REFERENCES server(guild_id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    description TEXT
);

CREATE TABLE dashboard_role_permission (
    role_id        INTEGER NOT NULL REFERENCES dashboard_role(id) ON DELETE CASCADE,
    permission_key TEXT NOT NULL REFERENCES dashboard_permission(key) ON DELETE CASCADE,
    PRIMARY KEY (role_id, permission_key)
);

CREATE TABLE dashboard_user_role (
    user_id  INTEGER NOT NULL REFERENCES dashboard_user(id) ON DELETE CASCADE,
    role_id  INTEGER NOT NULL REFERENCES dashboard_role(id) ON DELETE CASCADE,
    guild_id INTEGER NOT NULL REFERENCES server(guild_id) ON DELETE CASCADE,
    PRIMARY KEY (user_id, role_id, guild_id)
);

CREATE TABLE session (
    id         BLOB PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES dashboard_user(id) ON DELETE CASCADE,
    expires_at TEXT NOT NULL,
    revoked_at TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now')),
    ip         TEXT
);
CREATE INDEX idx_session_user ON session(user_id);

-- ============================================================
-- Module configuration
-- ============================================================

CREATE TABLE module (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id   INTEGER NOT NULL REFERENCES server(guild_id) ON DELETE CASCADE,
    module_key TEXT NOT NULL,
    enabled    INTEGER NOT NULL DEFAULT 0,
    config     TEXT NOT NULL DEFAULT '{}',
    UNIQUE (guild_id, module_key)
);

CREATE TABLE moderation_config (
    guild_id             INTEGER PRIMARY KEY REFERENCES server(guild_id) ON DELETE CASCADE,
    antispam_enabled     INTEGER NOT NULL DEFAULT 1,
    antispam_max_msgs    INTEGER NOT NULL DEFAULT 5,
    antispam_interval_s  INTEGER NOT NULL DEFAULT 5,
    antiraid_enabled     INTEGER NOT NULL DEFAULT 1,
    min_account_age_days INTEGER NOT NULL DEFAULT 0,
    max_joins_per_hour   INTEGER NOT NULL DEFAULT 10,
    link_whitelist       TEXT NOT NULL DEFAULT '[]',
    autoaction           TEXT NOT NULL DEFAULT 'warn'
        CHECK (autoaction IN ('warn', 'timeout', 'kick', 'ban', 'none'))
);

CREATE TABLE automod_rule (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id   INTEGER NOT NULL REFERENCES server(guild_id) ON DELETE CASCADE,
    rule_type  TEXT NOT NULL,
    threshold  INTEGER NOT NULL DEFAULT 1,
    window_s   INTEGER NOT NULL DEFAULT 60,
    action     TEXT NOT NULL DEFAULT 'warn',
    config     TEXT NOT NULL DEFAULT '{}',
    enabled    INTEGER NOT NULL DEFAULT 1
);
CREATE INDEX idx_automod_rule_guild ON automod_rule(guild_id);

-- ============================================================
-- Moderation
-- ============================================================

CREATE TABLE mod_case (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id       INTEGER NOT NULL REFERENCES server(guild_id) ON DELETE CASCADE,
    case_type      TEXT NOT NULL CHECK (case_type IN ('ban', 'kick', 'timeout', 'warn', 'note')),
    target_user_id INTEGER NOT NULL,
    mod_user_id    INTEGER NOT NULL,
    reason         TEXT,
    active         INTEGER NOT NULL DEFAULT 1,
    expires_at     TEXT,
    created_at     TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now'))
);
CREATE INDEX idx_mod_case_guild_target ON mod_case(guild_id, target_user_id);
CREATE INDEX idx_mod_case_guild_created ON mod_case(guild_id, created_at);

CREATE TABLE warn (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id     INTEGER NOT NULL REFERENCES server(guild_id) ON DELETE CASCADE,
    case_id      INTEGER NOT NULL REFERENCES mod_case(id) ON DELETE CASCADE,
    user_id      INTEGER NOT NULL,
    mod_user_id  INTEGER NOT NULL,
    reason       TEXT,
    created_at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now'))
);
CREATE INDEX idx_warn_guild_user ON warn(guild_id, user_id);

CREATE TABLE mod_log (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id   INTEGER NOT NULL REFERENCES server(guild_id) ON DELETE CASCADE,
    case_id    INTEGER REFERENCES mod_case(id) ON DELETE SET NULL,
    event_type TEXT NOT NULL,
    details    TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now'))
);
CREATE INDEX idx_mod_log_guild_created ON mod_log(guild_id, created_at);

-- ============================================================
-- Tickets
-- ============================================================

CREATE TABLE ticket_team (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id    INTEGER NOT NULL REFERENCES server(guild_id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    description TEXT,
    UNIQUE (guild_id, name)
);

CREATE TABLE ticket_team_member (
    team_id INTEGER NOT NULL REFERENCES ticket_team(id) ON DELETE CASCADE,
    user_id INTEGER NOT NULL,
    PRIMARY KEY (team_id, user_id)
);

CREATE TABLE ticket_category (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id         INTEGER NOT NULL REFERENCES server(guild_id) ON DELETE CASCADE,
    name             TEXT NOT NULL,
    channel_id       INTEGER NOT NULL UNIQUE,
    team_id          INTEGER REFERENCES ticket_team(id) ON DELETE SET NULL,
    prefix           TEXT,
    auto_close_hours INTEGER CHECK (auto_close_hours IS NULL OR auto_close_hours > 0),
    UNIQUE (guild_id, name)
);

CREATE TABLE ticket (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id       INTEGER NOT NULL REFERENCES server(guild_id) ON DELETE CASCADE,
    category_id    INTEGER NOT NULL REFERENCES ticket_category(id) ON DELETE RESTRICT,
    number         INTEGER NOT NULL,
    channel_id     INTEGER NOT NULL UNIQUE,
    creator_id     INTEGER NOT NULL,
    status         TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'claimed', 'closed')),
    priority       TEXT NOT NULL DEFAULT 'medium'
        CHECK (priority IN ('low', 'medium', 'high', 'urgent')),
    assigned_to    INTEGER,
    subject        TEXT NOT NULL,
    claimed_at     TEXT,
    closed_at      TEXT,
    closed_by      INTEGER,
    rating         INTEGER CHECK (rating IS NULL OR (rating BETWEEN 1 AND 5)),
    rating_comment TEXT,
    UNIQUE (guild_id, number)
);
CREATE INDEX idx_ticket_guild_status ON ticket(guild_id, status);

CREATE TABLE ticket_note (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    ticket_id  INTEGER NOT NULL REFERENCES ticket(id) ON DELETE CASCADE,
    author_id  INTEGER NOT NULL,
    content    TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now'))
);

CREATE TABLE ticket_message (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    ticket_id   INTEGER NOT NULL REFERENCES ticket(id) ON DELETE CASCADE,
    author_id   INTEGER NOT NULL,
    content     TEXT NOT NULL,
    attachments TEXT NOT NULL DEFAULT '[]',
    timestamp   TEXT NOT NULL
);
CREATE INDEX idx_ticket_message_ticket ON ticket_message(ticket_id);

CREATE TABLE ticket_transcript (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    ticket_id    INTEGER NOT NULL REFERENCES ticket(id) ON DELETE CASCADE,
    format       TEXT NOT NULL CHECK (format IN ('html', 'markdown')),
    content      TEXT NOT NULL,
    created_at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now')),
    generated_by INTEGER
);

-- ============================================================
-- Community
-- ============================================================

CREATE TABLE xp_config (
    guild_id            INTEGER PRIMARY KEY REFERENCES server(guild_id) ON DELETE CASCADE,
    enabled             INTEGER NOT NULL DEFAULT 1,
    xp_min              INTEGER NOT NULL DEFAULT 15,
    xp_max              INTEGER NOT NULL DEFAULT 25,
    cooldown_s          INTEGER NOT NULL DEFAULT 60,
    voice_xp_enabled    INTEGER NOT NULL DEFAULT 1,
    level_reward_config TEXT NOT NULL DEFAULT '[]'
);

CREATE TABLE xp_profile (
    guild_id     INTEGER NOT NULL REFERENCES server(guild_id) ON DELETE CASCADE,
    user_id      INTEGER NOT NULL,
    xp           INTEGER NOT NULL DEFAULT 0,
    level        INTEGER NOT NULL DEFAULT 0,
    last_gain_at TEXT,
    PRIMARY KEY (guild_id, user_id)
);

CREATE TABLE role_reward (
    id       INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id INTEGER NOT NULL REFERENCES server(guild_id) ON DELETE CASCADE,
    level    INTEGER NOT NULL,
    role_id  INTEGER NOT NULL,
    UNIQUE (guild_id, level)
);

CREATE TABLE giveaway (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id      INTEGER NOT NULL REFERENCES server(guild_id) ON DELETE CASCADE,
    channel_id    INTEGER NOT NULL,
    message_id    INTEGER,
    prize         TEXT NOT NULL,
    winners_count INTEGER NOT NULL DEFAULT 1 CHECK (winners_count > 0),
    ends_at       TEXT NOT NULL,
    status        TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'ended', 'cancelled')),
    creator_id    INTEGER NOT NULL,
    winner_ids    TEXT
);
CREATE INDEX idx_giveaway_guild_status ON giveaway(guild_id, status);

CREATE TABLE giveaway_entry (
    giveaway_id INTEGER NOT NULL REFERENCES giveaway(id) ON DELETE CASCADE,
    user_id     INTEGER NOT NULL,
    PRIMARY KEY (giveaway_id, user_id)
);

CREATE TABLE poll (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id    INTEGER NOT NULL REFERENCES server(guild_id) ON DELETE CASCADE,
    channel_id  INTEGER NOT NULL,
    message_id  INTEGER,
    question    TEXT NOT NULL,
    options     TEXT NOT NULL,
    ends_at     TEXT,
    status      TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'ended', 'cancelled')),
    creator_id  INTEGER NOT NULL,
    anonymous   INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE poll_vote (
    poll_id      INTEGER NOT NULL REFERENCES poll(id) ON DELETE CASCADE,
    user_id      INTEGER NOT NULL,
    option_index INTEGER NOT NULL,
    PRIMARY KEY (poll_id, user_id)
);

CREATE TABLE reaction_role (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id   INTEGER NOT NULL REFERENCES server(guild_id) ON DELETE CASCADE,
    message_id INTEGER NOT NULL,
    emoji      TEXT NOT NULL,
    role_id    INTEGER NOT NULL,
    UNIQUE (guild_id, message_id, emoji)
);

CREATE TABLE autorole (
    id                   INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id             INTEGER NOT NULL REFERENCES server(guild_id) ON DELETE CASCADE,
    role_id              INTEGER NOT NULL,
    min_account_age_days INTEGER NOT NULL DEFAULT 0,
    enabled              INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE welcome_config (
    guild_id     INTEGER PRIMARY KEY REFERENCES server(guild_id) ON DELETE CASCADE,
    channel_id   INTEGER NOT NULL,
    enabled      INTEGER NOT NULL DEFAULT 1,
    message      TEXT,
    auto_role_id INTEGER
);

CREATE TABLE voice_channel_config (
    guild_id      INTEGER PRIMARY KEY REFERENCES server(guild_id) ON DELETE CASCADE,
    template_name TEXT NOT NULL DEFAULT '🔊 %user%',
    user_limit    INTEGER NOT NULL DEFAULT 0 CHECK (user_limit >= 0),
    bitrate       INTEGER NOT NULL DEFAULT 64000
);

CREATE TABLE temp_voice_state (
    channel_id INTEGER PRIMARY KEY,
    guild_id   INTEGER NOT NULL REFERENCES server(guild_id) ON DELETE CASCADE,
    owner_id   INTEGER NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now'))
);

-- ============================================================
-- Security
-- ============================================================

CREATE TABLE whitelist (
    guild_id INTEGER NOT NULL REFERENCES server(guild_id) ON DELETE CASCADE,
    user_id  INTEGER NOT NULL,
    added_by INTEGER,
    PRIMARY KEY (guild_id, user_id)
);

CREATE TABLE security_event (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id     INTEGER NOT NULL REFERENCES server(guild_id) ON DELETE CASCADE,
    event_type   TEXT NOT NULL,
    user_id      INTEGER,
    action_taken TEXT,
    details      TEXT NOT NULL DEFAULT '{}',
    created_at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now'))
);
CREATE INDEX idx_security_event_guild ON security_event(guild_id, created_at);

CREATE TABLE lockdown_state (
    guild_id  INTEGER PRIMARY KEY REFERENCES server(guild_id) ON DELETE CASCADE,
    locked    INTEGER NOT NULL DEFAULT 0,
    locked_at TEXT,
    locked_by INTEGER,
    reason    TEXT
);

-- ============================================================
-- System
-- ============================================================

CREATE TABLE api_key (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    name        TEXT NOT NULL,
    key_hash    TEXT NOT NULL UNIQUE,
    scopes      TEXT NOT NULL DEFAULT '[]',
    guild_id    INTEGER REFERENCES server(guild_id) ON DELETE CASCADE,
    expires_at  TEXT,
    revoked_at  TEXT,
    last_used_at TEXT,
    created_by  INTEGER,
    created_at  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now'))
);

CREATE TABLE backup (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    filename    TEXT NOT NULL UNIQUE,
    sha256      TEXT NOT NULL,
    size_bytes  INTEGER NOT NULL,
    backup_type TEXT NOT NULL CHECK (backup_type IN ('auto', 'manual', 'pre_update')),
    status      TEXT NOT NULL DEFAULT 'running' CHECK (status IN ('running', 'success', 'failed')),
    error       TEXT,
    created_at  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now'))
);

CREATE TABLE notification (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    guild_id   INTEGER REFERENCES server(guild_id) ON DELETE CASCADE,
    kind       TEXT NOT NULL,
    severity   TEXT NOT NULL CHECK (severity IN ('info', 'warning', 'critical')),
    title      TEXT NOT NULL,
    message    TEXT NOT NULL,
    read       INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now'))
);
CREATE INDEX idx_notification_guild_read ON notification(guild_id, read);

CREATE TABLE system_info (
    key        TEXT PRIMARY KEY,
    value      TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now'))
);