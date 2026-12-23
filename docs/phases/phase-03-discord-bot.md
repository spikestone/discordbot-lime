# Phase-3-Bericht: Discord-Bot-Feature-Stack

> Datum: 2026-12-22 · Status: Abnahme ausstehend
> Voraussetzung: Phase 2 (Grundsystem)
> Hinweis: Ursprünglich als „Auth & Dashboard" geplant; umgesetzt wurde stattdessen
> zuerst der Bot-Feature-Stack (siehe die Status-Checkliste als liveen Tracker).

## Ergebnis

Der Bot-Feature-Stack ist implementiert, registriert und verdrahtet: **26
Slash-/Prefix-Commands** über acht Modul-Gruppen, ein zentraler
Gateway-Event-Handler (XP, Willkommens-/Auto-Rollen, Lockdown-Gate,
Reaction-Rollen, Giveaways/Polls, Ticket-Buttons, Auto-Mod/Anti-Spam) sowie
**temporäre Sprachkanäle**. Alle Tests grün, Clippy- und Fmt sauber. Commands und
Events nutzen den DB-Repository-Layer (`db::moderation`, `db::security`,
`db::community`, `db::tickets`).

## Umgesetzte Bestandteile

### Command-Module (`crates/bot/src/commands/`)

26 Commands, in `lib.rs::build_framework` registriert (Framework-Test ✓). Alle
Commands `guild_only` (außer `/ping`) mit `description_localized` (de/en-US) und
Berechtigungs-Gates (`required_permissions`).

| Modul | Commands |
|---|---|
| `lib.rs` | `/ping` |
| `moderation` | `/warn`, `/warnings`, `/kick`, `/ban`, `/timeout` |
| `community` | `/rank`, `/leaderboard`, `/giveaway`, `/poll` |
| `security` | `/lockdown`, `/lockdown-status`, `/whitelist` |
| `roles` | `/roles` (`reaction` \| `autorole` \| `levelreward`) |
| `automod` | `/automod` (Anti-Spam-, Anti-Raid-, Link-Whitelist-Konfig) |
| `config` | `/config` (`show` \| `language` \| `modlog` \| `enabled` \| `xp` \| `welcome`) |
| `tickets` | `/ticket` (`setup` \| `close` \| `add` \| `remove`) |
| `voice` | `/voice` (`set` \| `show` \| `off`) |

### Zentraler Event-Handler (`crates/bot/src/events.rs`)

- **XP & Level:** Cooldown, min/max-Gain, Level-Up-Ankündigung, Belohnungsrollen.
- **Member-Join:** Willkommens-Nachricht, Auto-Rollen (mit Account-Alter-Gate),
  Raid-/Jung-Account-Erkennung (Snowflake-Alter, Join-Rate-Fenster).
- **Auto-Mod:** Rolling-Window-Anti-Spam (konfigurierbare `autoaction`),
  Link-Whitelist-Purge, Lockdown-Gate.
- **Reaction-Roles:** Zuweisung/Entzug per Emoji-Reaction.
- **Giveaways/Polls:** Entry per 🎉, Vote per Number-Emoji.
- **Tickets:** Button-Handler `ticket_open:<category_id>` (Kanal-Erstellung mit
  Permission-Overwrites, `create_ticket`, ephemere Antwort).

### Temporäre Sprachkanäle (neu in dieser Phase)

- **Migration `0002_voice_trigger_channel.sql`:** `ALTER TABLE
  voice_channel_config ADD COLUMN trigger_channel_id INTEGER` (NULL = nicht
  konfiguriert); wird von `db::pool::run_migrations` automatisch erkannt.
- **DB-Layer (`db::community`):** `set_voice_config` / `get_voice_config`
  (inkl. `trigger_channel_id`), `delete_voice_config`, `find_temp_voice_by_owner`,
  `set_temp_voice` / `clear_temp_voice` (`temp_voice_state`).
- **`/voice`-Command:** `set` (Trigger-Kanal Voice/Stage, Vorlage `%user%`,
  User-Limit, Bitrate 8 000–384 000), `show`, `off`.
- **Event-Handler (`FullEvent::VoiceStateUpdate`):**
  - Tritt ein Member dem konfigurierten Trigger-Kanal bei und besitzt noch keinen
    Temp-Kanal → neuer Voice-Kanal (Name aus Vorlage via `channel_slug`), dann
    `GuildId::move_member` hinein und `set_temp_voice`.
  - Verlässt ein Member seinen Temp-Kanal und dieser ist leer → `ChannelId::delete`
    + `clear_temp_voice`.
  - **Robustheit:** serenity 0.12 liefert im Handler kein `old_state`; der
    Verlass-Weg findet den Kanal daher über die Owner-Zeile
    (`find_temp_voice_by_owner`). Die Leer-Prüfung zählt die Cache-Voice-States
    **ohne** den scheidenden Nutzer, womit die Cache-Aktualisierungsreihenfolge
    egal ist.
  - **Keine Privileged-Intents nötig:** `GUILD_VOICE_STATES` ist Teil von
    `GatewayIntents::non_privileged()`.

## Qualitätssicherung

| Gate | Ergebnis |
|---|---|
| `cargo build --workspace` | ✓ keine Fehler/Warnungen |
| `cargo clippy --all-targets -- -D warnings` | ✓ sauber |
| `cargo fmt --all --check` | ✓ sauber |
| `cargo test --workspace` | ✓ grün; u. a. Framework-Test (26 Commands) + Migrationstest (deckt `0002` ab) |

## Bekannte Einschränkungen

1. **Privileged Intents:** `run` fordert standardmäßig nur
   `GatewayIntents::non_privileged()` an. Join-Events (`GUILD_MEMBERS`) und
   Link-Check (`MESSAGE_CONTENT`) bleiben inert, bis `PRIVILEGED_INTENTS=true`
   **und** die Intents im Developer-Portal freigeschaltet sind (sonst connect
   Error 4014). Temporäre Sprachkanäle sind davon nicht betroffen.
2. **Temp-Voice-Leer-Prüfung** basiert auf dem Guild-Cache; die Owner-basierte
   Suche plus Nutzer-Ausschluss verhindert das versehentliche Löschen
   bevölkerter Kanäle, selbst bei kurzen Kanalwechseln.
3. **Giveaway-/Poll-Endauswertung** und **Ticket-Auto-Close** benötigen
   Worker-Jobs; `crates/workers` ist derzeit noch Hülle.

## Nächster Schritt

Auth & Dashboard-Grundgerüst (wie in Phase 2 geplant): OAuth2-Login,
Session-Store, RBAC-Middleware, statische Dashboard-Auslieferung (`tower-http`)
und API-Key-Verwaltung.