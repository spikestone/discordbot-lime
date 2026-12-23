# Datenbankentwurf (SQLite)

> Status: finalisiert – maßgeblich ist `migrations/0001_init.sql` (SQLite-Dialekt)
> Konventionen: Discord-Snowflakes als `INTEGER` (SQLite-Integers sind 64-Bit),
> Zeitstempel als ISO-8601-`TEXT` in UTC (`strftime('%Y-%m-%dT%H:%M:%SZ','now')`-Defaults),
> Enums als `TEXT` + `CHECK`-Constraint,
> jede guild-spezifische Tabelle trägt `guild_id` mit Index,
> Löschverhalten: `CASCADE` nur wo child-Datensatz ohne Parent wertlos ist.
>
> **Typ-Mapping** (die Spaltenlisten unten nutzen die kompakte Ursprungsnotation;
> umgesetzt wurde): `BIGSERIAL` → `INTEGER PRIMARY KEY AUTOINCREMENT`,
> `BIGINT`/`SMALLINT` → `INTEGER`, `TIMESTAMPTZ` → `TEXT`, `BOOL` → `INTEGER` (0/1),
> `JSONB` → `TEXT`, `BYTEA` → `BLOB`, `UUID` → `BLOB`, `INET` → `TEXT`.

## 1. Entity-Übersicht

```
bot_owner ─┐
           ├──► server (guild_id PK, enabled) ─┬─ guild_config / module / moderation_config
dashboard_user ── dashboard_user_role ── dashboard_role ── dashboard_role_permission
                                               ├─ mod_case ── warn / mod_log
                                               ├─ ticket_category ── ticket ─┬─ ticket_note
                                               │        ▲                    ├─ ticket_transcript
                                               │   ticket_team ── ticket_team_member
                                               │        └── ticket ── ticket_message
                                               ├─ xp_profile / xp_config / role_reward
                                               ├─ giveaway ── giveaway_entry
                                               ├─ poll ── poll_vote
                                               ├─ reaction_role / autorole / welcome_config
                                               ├─ voice_channel_config / temp_voice_state
                                               ├─ automod_rule / whitelist / security_event
                                               └─ notification
system: api_key / backup / system_info / session
```

## 2. Tabellen im Detail

### 2.1 System & Authentifizierung

| Tabelle | Spalten | Hinweise |
|---|---|---|
| `bot_owner` | `discord_user_id BIGINT PK`, `username TEXT`, `created_at` | Globale Besitzer; strikt getrennt von Guild-Rollen |
| `dashboard_user` | `id BIGSERIAL PK`, `discord_user_id BIGINT UNIQUE`, `username`, `avatar_hash`, `totp_secret_encrypted BYTEA NULL`, `totp_enabled BOOL DEFAULT false`, `created_at`, `last_login_at` | TOTP-Secret AES-GCM-verschlüsselt |
| `session` | `id UUID PK`, `user_id FK`, `expires_at`, `revoked_at NULL`, `created_at`, `ip INET` | Serverseitig, Widerruf möglich |
| `dashboard_role` | `id BIGSERIAL PK`, `guild_id BIGINT NULL FK→server`, `name`, `description` | `guild_id NULL` = globale Dashboard-Rolle (nur für Besitzer) |
| `dashboard_permission` | `key TEXT PK`, `description` | z. B. `config.write`, `tickets.manage`, `mod.write`, `users.manage`, `backup.manage`, `security.manage`, `api_keys.manage` |
| `dashboard_role_permission` | `role_id FK`, `permission_key FK` (PK beides) | granular |
| `dashboard_user_role` | `user_id FK`, `role_id FK`, `guild_id BIGINT` (PK alle drei) | Rolle gilt pro Guild → Guild-Isolation |

### 2.2 Server & Konfiguration

| Tabelle | Spalten | Hinweise |
|---|---|---|
| `server` | `guild_id BIGINT PK`, `enabled BOOL DEFAULT false`, `owner_dashboard_user_id FK NULL`, `language TEXT CHECK IN ('de','en') DEFAULT 'de'`, `maintenance_mode BOOL DEFAULT false`, `mod_log_channel_id BIGINT NULL`, `created_at`, `enabled_at TIMESTAMPTZ NULL` | Ohne Freischaltung (`enabled=false`) keine Bot-Aktionen/Dashboard-Zugriffe für diesen Guild |
| `module` | `id BIGSERIAL PK`, `guild_id FK`, `module_key TEXT`, `enabled BOOL DEFAULT false`, `config JSONB DEFAULT '{}'`, `UNIQUE(guild_id, module_key)` | Modul-Schalter + modul-spezifische Einstellungen |
| `moderation_config` | `guild_id PK FK`, `antispam_enabled`, `antispam_max_msgs`, `antispam_interval_s`, `antiraid_enabled`, `min_account_age_days INT`, `max_joins_per_hour INT`, `link_whitelist JSONB`, `autoaction TEXT` | typisierte Kern-Spalten (indexiert/validiert) |
| `automod_rule` | `id BIGSERIAL`, `guild_id FK`, `rule_type TEXT`, `threshold INT`, `window_s INT`, `action TEXT`, `config JSONB`, `enabled` | individuelle Regeln pro Server |

### 2.3 Moderation

| Tabelle | Spalten | Hinweise |
|---|---|---|
| `mod_case` | `id BIGSERIAL`, `guild_id FK`, `case_type TEXT CHECK(ban/kick/timeout/warn/note)`, `target_user_id BIGINT`, `mod_user_id BIGINT`, `reason TEXT`, `active BOOL DEFAULT true`, `expires_at NULL` (Timeout), `created_at` | Index `(guild_id, target_user_id)`, `(guild_id, created_at)` |
| `warn` | `id BIGSERIAL`, `guild_id FK`, `case_id FK→mod_case`, `user_id`, `mod_user_id`, `reason`, `created_at` | |
| `mod_log` | `id BIGSERIAL`, `guild_id FK`, `case_id FK NULL`, `event_type TEXT`, `details JSONB`, `created_at` | |

### 2.4 Ticketsystem

| Tabelle | Spalten | Hinweise |
|---|---|---|
| `ticket_team` | `id BIGSERIAL`, `guild_id FK`, `name`, `description`, `UNIQUE(guild_id, name)` | |
| `ticket_team_member` | `team_id FK`, `user_id BIGINT`, PK beides | |
| `ticket_category` | `id BIGSERIAL`, `guild_id FK`, `name`, `channel_id BIGINT UNIQUE`, `team_id FK NULL`, `prefix TEXT`, `auto_close_hours INT NULL`, `UNIQUE(guild_id, name)` | |
| `ticket` | `id BIGSERIAL`, `guild_id FK`, `category_id FK`, `number INT`, `channel_id BIGINT UNIQUE`, `creator_id BIGINT`, `status TEXT CHECK(open/claimed/closed)`, `priority TEXT CHECK(low/medium/high/urgent)`, `assigned_to BIGINT NULL`, `subject TEXT`, `claimed_at`, `closed_at`, `closed_by`, `rating SMALLINT NULL CHECK 1..5`, `rating_comment`, `UNIQUE(guild_id, number)` | Nummer pro Guild fortlaufend |
| `ticket_note` | `id BIGSERIAL`, `ticket_id FK CASCADE`, `author_id`, `content TEXT`, `created_at` | interne Team-Notizen |
| `ticket_message` | `id BIGSERIAL`, `ticket_id FK CASCADE`, `author_id`, `content TEXT`, `attachments JSONB`, `timestamp` | Rohdaten für Transkript |
| `ticket_escalation` | `id BIGSERIAL`, `ticket_id FK CASCADE`, `guild_id FK`, `escalated_by`, `reason TEXT`, `status TEXT CHECK(open/resolved)`, `resolved_by NULL`, `resolved_at NULL`, `created_at` | Eskalations-Audit-Trail (wer, wann, warum) |
### 2.5 Community

| Tabelle | Spalten | Hinweise |
|---|---|---|
| `xp_config` | `guild_id PK FK`, `enabled`, `xp_min`, `xp_max`, `cooldown_s`, `voice_xp_enabled`, `level_reward_config JSONB` | |
| `xp_profile` | `guild_id`, `user_id`, `xp BIGINT`, `level INT`, `last_gain_at TIMESTAMPTZ`, PK `(guild_id, user_id)` | Cooldown verhindert Double-Dip |
| `role_reward` | `id`, `guild_id FK`, `level INT`, `role_id BIGINT`, `UNIQUE(guild_id, level)` | |
| `giveaway` | `id`, `guild_id FK`, `channel_id`, `message_id BIGINT NULL`, `prize TEXT`, `winners_count SMALLINT`, `ends_at`, `status TEXT CHECK(active/ended/cancelled)`, `creator_id`, `winner_ids JSONB NULL` | |
| `giveaway_entry` | `giveaway_id FK CASCADE`, `user_id`, PK beides | |
| `poll` | `id`, `guild_id FK`, `channel_id`, `message_id BIGINT NULL`, `question TEXT`, `options JSONB`, `ends_at NULL`, `status`, `creator_id`, `anonymous BOOL` | |
| `poll_vote` | `poll_id FK CASCADE`, `user_id`, `option_index SMALLINT`, PK `(poll_id, user_id)` | eine Stimme pro Nutzer |
| `reaction_role` | `id`, `guild_id FK`, `message_id`, `emoji TEXT`, `role_id`, `UNIQUE(guild_id, message_id, emoji)` | |
| `autorole` | `id`, `guild_id FK`, `role_id`, `min_account_age_days INT DEFAULT 0`, `enabled` | |
| `welcome_config` | `guild_id PK FK`, `channel_id`, `enabled`, `message TEXT`, `auto_role_id BIGINT NULL` | |
| `voice_channel_config` | `guild_id PK FK`, `template_name TEXT`, `user_limit INT`, `bitrate INT` | temporäre Sprachkanäle |
| `temp_voice_state` | `channel_id BIGINT PK`, `guild_id FK`, `owner_id BIGINT`, `created_at` | Laufzeit-Zustand |

### 2.6 Sicherheit

| Tabelle | Spalten | Hinweise |
|---|---|---|
| `whitelist` | `guild_id FK`, `user_id BIGINT`, `added_by`, PK beides | |
| `security_event` | `id BIGSERIAL`, `guild_id FK`, `event_type TEXT`, `user_id BIGINT NULL`, `action_taken TEXT`, `details JSONB`, `created_at` | persistent für Audit/Dashboard |
| `lockdown_state` | `guild_id PK FK`, `locked BOOL`, `locked_at NULL`, `locked_by BIGINT NULL`, `reason` | |

### 2.7 System

| Tabelle | Spalten | Hinweise |
|---|---|---|
| `api_key` | `id BIGSERIAL`, `name TEXT`, `key_hash TEXT UNIQUE`, `scopes JSONB`, `guild_id BIGINT NULL FK`, `expires_at NULL`, `revoked_at NULL`, `last_used_at NULL`, `created_by`, `created_at` | nie Klartext speichern; `guild_id NULL` nur Besitzer-Keys |
| `backup` | `id BIGSERIAL`, `filename TEXT UNIQUE`, `sha256 TEXT`, `size_bytes BIGINT`, `backup_type TEXT CHECK(auto/manual/pre_update)`, `status TEXT CHECK(running/success/failed)`, `error TEXT NULL`, `created_at` | |
| `notification` | `id BIGSERIAL`, `guild_id BIGINT NULL FK`, `kind TEXT`, `severity TEXT CHECK(info/warning/critical)`, `title`, `message TEXT`, `read BOOL DEFAULT false`, `created_at` | Dashboard-Benachrichtigungen |
| `system_info` | `key TEXT PK`, `value TEXT`, `updated_at` | Versionen, Metadaten |

## 3. Indizes & Constraints (Kernregeln)

- Alle guild-spezifischen Tabellen: `INDEX (guild_id, …)` passend zu Abfragen.
- `FOREIGN KEY (guild_id) REFERENCES server(guild_id) ON DELETE CASCADE` – Guild-Löschung räumt sauber auf.
- `CHECK`-Constraints für alle Status-/Typ-Felder (verhindert korrupte Enums).
- `UNIQUE`-Constraints: `(guild_id, number)` Tickets, `(guild_id, user_id)` XP, `(guild_id, name)` Kategorien/Teams.
- Transaktionen für Mehrschritt-Operationen (Ticket-Erstellung, Ban + Case + Log).
- Daten werden unbegrenzt gespeichert bis zum manuellen Löschen (Spec-Anforderung) – Retention-Konzept nur für `session` (Ablauf) und temporäre Zustände.