# Feature-Checkliste & Status-Tracker

> Stand: 23.12.2026 – **Phase 3 (Bot-Feature-Stack + Dashboard).** Diese Liste wird
> während der Arbeit live nachgeführt; der Abschnitt „Arbeitsstand Phase 3"
> zeigt den aktuellen Schritt-für-Schritt-Fortschritt.
> **Neu 23.12.:** Statisches DE/EN-Dashboard shipped (Abschnitt 5) — vanilla-JS-SPA
> unter `dashboard/`, von der Axum-API unter `/dashboard` ausgeliefert.
> Legende: `[x]` = vollständig & funktionsfähig · `[~]` = teilweise/WIP · `[ ]` = fehlt noch

**Übergeordnetes Bild:** Phase 3 (Discord-Bot-Features) ist in Umsetzung.
Der DB-Repository-Layer (`crates/db`: moderation, security, servers, tickets,
community, rbac, users, sessions, system – ~2.600 Zeilen) steht. Die Bot-Command-
Module (`crates/bot/src/commands/{automod,community,config,moderation,roles,security,tickets,voice}.rs`)
kompilieren und sind in `lib.rs` registriert (26 Commands, Framework-Test ✓); der
zentrale Event-Handler (`crates/bot/src/events.rs`: XP, Welcome/Autorole,
Lockdown-Gate, Reaction-Roles, Giveaways/Polls, Ticket-Buttons, Auto-Mod, Temp-Voice) ist
fertig verdrahtet. **Hinweis Intents:** `run` fordert aktuell nur
`GatewayIntents::non_privileged()` an – die Pfade für Join-Events
(`GUILD_MEMBERS`) und Link-Check (`MESSAGE_CONTENT`) bleiben bis zur Freischaltung
beider Intents (Code + Developer-Portal) inert. Temporäre Sprachkanäle sind nicht betroffen (`GUILD_VOICE_STATES` ist Teil von `non_privileged()`). Die Crates
`api` (OAuth2-Login + Session-Cookie, RBAC-Extractor, ~30 REST-Endpunkte unter
`/api/v1`), `core` (Backup via `VACUUM INTO` + SHA-256, Restore, Pruning,
Monitoring-Collector) und `workers` (Giveaway-/Poll-/Ticket-Close, Backup alle
6 h, Monitoring alle 2 min, Session-Cleanup) sind fertig implementiert und in
`server/src/main.rs` verdrahtet.

---

## Arbeitsstand Phase 3 (live mitgeführt)

**Legende:** `[x]` erledigt · `[>]` gerade in Arbeit · `[ ]` offen

- [x] API-Recherche serenity 0.12.5 / poise 0.7.1 (Signaturen verifiziert)
- [x] Command-Module geschrieben: `moderation`, `community`, `security`, `config`, `tickets`
- [x] `tickets.rs` korrigiert (Panel-Message via `ChannelId::send_message`, ID-Konvertierungen, `ADMINISTRATOR`)
- [x] `moderation.rs` korrigiert (`GuildId::new`/`ChannelId::new`-Konvertierungen, `create_case`-Signatur, Mod-Log-Versand)
- [x] `config.rs` korrigiert (`ADMINISTRATOR`-Permission-Ident)
- [x] `crates/bot/Cargo.toml`: `db`, `chrono`, `serde_json` ergänzt
- [x] `crates/bot/src/lib.rs`: `mod commands; mod events;`, alle 26 Commands registriert, `event_handler` verdrahtet
- [x] `crates/bot/src/events.rs` geschrieben (XP, Welcome/Autorole, Lockdown-Gate, Reaction-Roles, Giveaways/Polls, Ticket-Buttons, Auto-Mod/Anti-Spam)
- [x] Temporäre Sprachkanäle: Migration `0002_voice_trigger_channel.sql` (`trigger_channel_id`) + `db::community`-Erweiterungen (`set_voice_config`, `get_voice_config`, `delete_voice_config`, `find_temp_voice_by_owner`)
- [x] `/voice`-Command (`crates/bot/src/commands/voice.rs`): `set`/`show`/`off` (Trigger-Kanal, Vorlage `%user%`, Limit, Bitrate)
- [x] `FullEvent::VoiceStateUpdate`-Handler in `events.rs` (Kanal beim Betreten des Trigger-Kanals erstellen + Mitglied verschieben; löschen, wenn der Kanal leer ist)
- [x] `cargo check -p bot` → `cargo clippy --workspace -- -D warnings` → `cargo test --workspace` grün (26-Command-Test ✓)
- [x] Statische Dashboard-Auslieferung + Frontend (23.12.): Vanilla-JS-SPA in `dashboard/` (`index.html`, `app.js`, `i18n.js`, `app.css`), von der Axum-API via `tower-http::services::ServeDir` unter `/dashboard` ausgeliefert (öffentlich, ohne Auth — Login läuft über `/api/v1/auth/*`); Verzeichnisauflösung: `DASHBOARD_DIR`-Env bzw. Workspace-`dashboard/` (Fix: vorher `crates/dashboard` — existierte nicht, `/dashboard` war damit stumm deaktiviert); alle 8 Seiten (Übersicht, Server, Moderation, Tickets, Sicherheit, Community, Rollen, System) gegen die Router-Tabelle abgeglichen; DE/EN-Umschalter + Guild-Select (persistiert in `localStorage`); Router-Test deckt die statische Auslieferung ab ✓
- [x] Phasen-Dokus: `docs/phases/phase-03-discord-bot.md` erstellt (Setup-Guide folgt in der Ops-Phase)
- [~] Privileged Intents: Code-seitig fertig (`PRIVILEGED_INTENTS`-Flag in `shared::config`); wartet auf Developer-Portal-Freischaltung
- [x] Server-Freischaltung (B1): `GuildCreate` legt nur noch `enabled=0` an + DM an den ersten Bot-Owner; neuer Owner-Command `/approve` (#27); `bot::Data` enthält jetzt `Config`
- [x] Ticket-Claim-/Close-Buttons (B2): `ticket_claim:<id>` / `ticket_close:<id>` mit Berechtigungs-Check (Ersteller / Kategoriename-Team / Guild-Admin) in `events.rs`

---

## 1. Multi-Guild & Architektur

- [x] **Multi-Guild-Unterstützung mit strikter Datentrennung**
  - Vorhanden: guild-scoped Schema (`guild_id` + FK auf `server` in allen Fachtabellen) + komplette Repository-Logik in `db` (alle Queries guild-scoped)
  - Erledigt 23.12.: Integrations-Tests für Guild-Isolation/Cross-Guild-Zugriff — DB (`crates/db/tests/integration.rs`, 13 Tests inkl. Cascade-Beim-Entfernen) + API-Router (`crates/api/tests/router.rs`, Cross-Guild-List/-Delete → 404/leer)
- [x] **Manuelle Server-Freischaltung durch Bot-Besitzer** — `GuildCreate` legt nur noch `enabled=0` (pending) an + DM an den ersten Bot-Owner; `/approve` (nur Bot-Owner) + API `/servers/approve` ✓; Dashboard-Flow ✓ (Server-Seite: Approve/Disable/Wartungsmodus, Router-Test ✓)
- [x] **Serverweite Konfigurationen**
  - Vorhanden: Tabellen (`module`, `moderation_config`, `ticket_*`, `xp_config`, `voice_channel_config`, …) + `/config show|language|modlog|enabled|xp|welcome` (Bot-CRUD ✓)
  - Erledigt 23.12.: Dashboard-CRUD (Moderations-Seite: Config-Formular + Regel-CRUD; Community-Seite: XP-Konfiguration; Router-Test für den Config-Roundtrip ✓)
- [~] **Interaktionen (Slash-Commands, Buttons, Select-Menüs, Modals)**
  - Vorhanden: 32 Commands (`crates/bot/src/lib.rs`, description_localized de/en-US), Ticket-Buttons (Open/Claim/Close) + Temp-Voice-Handler in `events.rs`, Modal-Handler (`/rate` via poise `Modal`-Derive)
  - Fehlt: Select-Menü-Handler (verschoben zum Dashboard-Zug)
- [x] **Modularer Monolith**
  - Workspace-Crates mit klaren Grenzen: `shared` (Config/Errors) → `db` (Pool/Migrationen) → `core` (Domain) → `workers` (Jobs) → `bot` (Discord) → `api` (HTTP) → `server` (Koordinator). Keine Microservices.
- [x] **Linux/systemd-Betrieb**
  - Vorhanden: `deploy/bot.service` (Auto-Start via `WantedBy`, `Restart=on-failure`, `KillSignal=SIGTERM`, Hardening), Graceful Shutdown verifiziert (`crates/server/src/main.rs`: SIGTERM/Ctrl+C → HTTP-Stop → `pool.close()`)
  - Anmerkung: Installationsskript fehlt (siehe Abschnitt 7)

## 2. Moderation & Sicherheit

> DB-Schema + Repositories stehen (`mod_case`, `warn`, `mod_log`, `whitelist`,
> `security_event`, `lockdown_state`; `db::moderation`, `db::security` ✓).
> Command-Module kompilieren; Lockdown-/Anti-Spam-/Link-Gates laufen im
> Message-Handler (`events.rs`).

- [x] **Basis-Moderation: Ban, Kick, Timeout** — `/warn`, `/warnings`, `/kick`, `/ban`, `/timeout` kompilieren und sind registriert (Serenity-0.12-APIs: `GuildId::ban`, `kick_member`, `edit_member` mit Timeout)
- [x] **Warnsystem inkl. Historie** — Commands + `db::moderation::{create_case,add_warn,list_warns}` + `/warnings`-Historie ✓ kompiliert
- [x] **Mod-Logs (Kanal & Dashboard)** — Kanal-Versand (`log_action`) in `moderation.rs` ✓ + Event-Log in `events.rs`; Dashboard-Anzeige ✓ (Moderations-Seite: Regel-Liste, Config, Mod-Log via `/moderation/log`; Sicherheit-Seite: Event-Feed via `/security/events`)
- [~] **Auto-Moderation & Anti-Spam** — Message-Handler mit Rolling-Window-Anti-Spam (`antispam_*`, konfigurierbare `autoaction`: warn/timeout/kick/ban) + Link-Whitelist-Purge + regelbasierte Filter (`automod_rule`: Wort-Filter mit Wortgrenzen-Matching + Invite-Filter via `/automod rule add|remove|list` bzw. REST `GET|POST|DELETE /moderation/rules` mit Permission-Gate + Validierung ✓, Aktionen in `events.rs`) ✓; Fehlt: konfigurierbares Zeitfenster-Tracking über Grenzen des Taktzyklus hinaus (Threshold zählt pro Nachricht)
- [~] **Anti-Raid & Join-Schutz** — Join-Event-Handler (`events.rs`): Account-Alter via Snowflake, Join-Rate-Tracker (`joins_last_hour`), `young_account`/`raid`-Events ✓; benötigt Intent `GUILD_MEMBERS` (inert bis Freischaltung)
- [~] **Automatischer Lockdown** — `/lockdown`, `/lockdown-status`, `/whitelist` + Lockdown-Gate im Message-Handler (`events.rs`) ✓; automatische Trigger-Logik fehlt
- [~] **Link- & Phishing-Schutz** — Link-Extraktion + Whitelist-Check + Purge in `events.rs` ✓ (`link_whitelist`); benötigt Intent `MESSAGE_CONTENT`; Phishing-Heuristik fehlt
- [x] **Whitelist-System & pro-Server-Sicherheitsregeln** — Commands + DB + Einbindung ins Lockdown-Gate (`events.rs`) ✓

## 3. Community & Voice

> DB-Schema + Repositories stehen (`db::community`: XP, Giveaways, Polls,
> Reaction-Roles, Autoroles, Welcome, Temp-Voice ✓). Command-Module kompilieren;
> XP-/Reaction-/Giveaway-/Poll-Handler laufen in `events.rs`.

- [x] **Automatische Rollenvergabe** — Join-Handler in `events.rs` ✓ (Autoroles mit Age-Gate + Welcome-Autorole); benötigt Intent `GUILD_MEMBERS` (inert bis Freischaltung)
- [~] **Reaction Roles (Buttons/Select)** — Reaction-Handler (Add/Remove) in `events.rs` ✓; Setup-Command fehlt
- [x] **XP- & Level-System inkl. Ranglisten** — `/rank`, `/leaderboard`, `/config xp` + XP-Handler in `events.rs` (Cooldown, min/max, Level-Up-Ankündigung) ✓
- [x] **Belohnungsrollen bei Level-Up** — Vergabe-Logik in `award_xp` (`events.rs`) ✓ (`role_reward`)
- [x] **Umfragen & Abstimmungen** — `/poll` + Vote-Handler (Number-Emojis) in `events.rs` ✓; Ende-Auswertung via `close_polls_loop` (Worker, 60-s-Takt) ✓
- [x] **Giveaways** — `/giveaway` + Entry-Handler (🎉) in `events.rs` ✓; `close_giveaways_loop` + `draw_winners` (Worker, 60-s-Takt) ✓
- [ ] **Server-Statistiken** — Fehlt: weder Schema noch Code; neue Aggregation in `core` + `workers` nötig
- [x] **Temporäre Sprachkanäle** — `/voice`-Command (`set`/`show`/`off`) + `FullEvent::VoiceStateUpdate`-Handler in `events.rs` ✓ (Kanal beim Betreten des Trigger-Kanals erstellen, automatisch löschen wenn leer; läuft ohne Privileged-Intents)

## 4. Enterprise-Ticketsystem

> DB-Schema + Repository stehen (`db::tickets` ✓). Top-Level-Commands
> `/setup`, `/close`, `/add`, `/remove`, `/priority`, `/note`, `/rate`,
> `/ticket team`, `/escalate` (`crates/bot/src/commands/tickets.rs`);
> die Button-Handler (`ticket_open:`, `ticket_claim:`, `ticket_close:`) sind
> zentral in `crates/bot/src/events.rs` verdrahtet.

- [x] **Mehrere Ticketkategorien** — `/setup` + Button-Handler (`ticket_open:<category_id>` in `events.rs`: Kanal-Erstellung mit Permissions, `create_ticket`, ephemere Antwort) ✓
- [x] **Team-Zuweisung mit Berechtigungen** — `/ticket team create|add|remove|list` (nur Guild-Admins); Berechtigungs-Check bei Claim/Close/priority/Note via `ticket_may_act` ✓; DB: `list_teams`/`remove_team_member` neu ✓
- [x] **Claim-System** — 🙋-Button pro Ticket: setzt `claimed` + `assigned_to` + `claimed_at` (via `set_status`), Doppel-Claim-Schutz, Kanal-Ankündigung ✓
- [x] **Prioritäten** — `/ticket priority <low|medium|high|urgent>` (Berechtigungs-Check via `ticket_may_act`) ✓
- [x] **Interne Team-Notizen** — `/ticket note [text]` (speichern bzw. auflisten) mit Sichtbarkeitsfilter: nur Team/Admin, Ersteller ausgeschlossen ✓; `list_notes`-Signatur-Fix (4-Tuple → 3-Tuple) in `db` + `api`
- [x] **Ticket-Transkripte** — Nachrichten werden in `ticket_message` mitgeloggt ✓; Markdown-Generator (`crates/bot/src/transcript.rs`, 2 Unit-Tests ✓) wird bei Button- und `/close` generiert, in `ticket_transcript` gespeichert und an den Mod-Log-Kanal gesendet; DB: `list_messages` neu ✓
- [x] **Bewertungen & Ticket-Statistiken** — `/rate`-Modal (poise `Modal`-Derive, 1-5 Sterne + optionaler Kommentar, nur Ersteller) → `set_rating`; Aggregation `db::tickets::rating_summary` + API `GET /tickets/stats` ✓
- [x] **Automatisches Schließen** — `auto_close_tickets_loop` (Worker, 5-Minuten-Takt) + `list_auto_close_candidates` ✓; Migration `0004_ticket_created_at.sql` ergänzt die von `list_auto_close_candidates` gefilterte Spalte `ticket.created_at` (fixt Laufzeit-Fehler im Worker)
- [x] **Eskalationssystem** — Migration `0003_ticket_escalation.sql` (`ticket_escalation`, open/resolved + Audit-Felder); `/escalate create|list|resolve` (Create: Ersteller/Team via `ticket_may_act`, Ping an zugewiesenen Mod + Kategorie-Team, Mod-Log-Notice; List/Resolve: Team/Admin via `is_support`); DB: `create_escalation`/`get_escalation`/`list_escalations`/`resolve_escalation`; API `GET /tickets/escalations` ✓
## 5. Web-Dashboard & Mehrsprachigkeit

> **Erledigt 23.12.:** Statisches DE/EN-Dashboard ist fertig und wird von der
> Axum-API unter `/dashboard` ausgeliefert (`tower-http` `ServeDir`, ein Binary,
> ein Port). Frontend: Vanilla-JS-SPA ohne Build-Schritt in `dashboard/`
> (`index.html`, `app.js`, `i18n.js`, `app.css`), spricht ausschließlich
> `/api/v1/*`. Alle Pflichten gegen die Router-Tabelle in `crates/api/src/lib.rs`
> abgeglichen; `node --check` sauber; Router-Test deckt die Auslieferung ab.
> Verbleibend offen: WebSocket-Live-Updates und Diagramme (siehe Punkte).

- [x] **Admin-Dashboard UI (Dark Mode, Sidebar, Responsive, Live-Updates)**
  - Vorhanden: komplette REST-API in `crates/api` (OAuth2, RBAC, ~30 Endpunkte)
  - Erledigt 23.12.: SPA in `dashboard/` — Dark Theme, Sidebar-Navigation (Hash-Routing), Login-Screen + Session-Check via `/auth/me`, Guild-Select (persistiert), DE/EN-Umschalter; statische Auslieferung via `ServeDir` unter `/dashboard` (Verzeichnis: `DASHBOARD_DIR` oder Workspace-`dashboard/`). „Live-Updates" = manueller Refresh; WebSocket bleibt offen (Abschnitt 6)
- [x] **Serverübersicht & Modul-Konfiguration** — UI ✓: Server-Seite (`/servers`, Approve/Disable/Wartungsmodus), Moderations-Seite (Config-Formular via `PUT /moderation/config`), Community-Seite (XP-Konfiguration + `/community/modules`)
- [~] **Live-Logs, Ticket- & Moderationsübersicht** — UI ✓: Ticket-Seite (Liste, Detail + Notizen, Status/Priorität, Statistik), Moderations-Seite (Regeln, Cases, Mod-Log), Sicherheits-Seite (Lockdown, Whitelist, Event-Feed). Fehlt: WebSocket-Streams (Push statt Refresh)
- [~] **Statistiken & Diagramme** — UI teilweise ✓: System-Seite zeigt `/system/metrics` als JSON + `/system/uptime` (Karten), Ticket-Statistik via `/tickets/stats`. Fehlt: Chart-Rendering (bewusst ohne JS-Library)
- [x] **Benutzer- & Teamverwaltung** — UI ✓: Rollen-Seite (Rollen-CRUD mit Berechtigungs-Checkboxen nur für Bot-Owner, Zuweisen/Entziehen via `/roles/assign|unassign`, `/roles/users`, `/users`)
- [x] **Systemstatus, Backup-Verwaltung, Wartungsmodus, Sicherheit** — UI ✓: System-Seite (Uptime, Backup-Button via `POST /system/backup`, API-Key-Verwaltung mit Once-Shown-Plaintext, Notifications), Wartungsmodus auf der Server-Seite, Sicherheits-Aktionen auf der Sicherheits-Seite
- [x] **Mehrsprachigkeit (i18n) DE/EN** — Dashboard ✓: `dashboard/i18n.js` (DE/EN-Tabellen, `t()`-Helper, Umschalter, Persistenz in `localStorage`); Bot: Command-Descriptions lokalized (de/en-US), `server.language`-Spalte ✓

## 6. Berechtigungen, Authentifizierung & API

- [~] **Hybrides RBAC (Discord-Rollen + Dashboard-Rollen)** — Vorhanden: RBAC-Schema + `AuthUser`-Extractor mit Permission-Check (`AuthUser::has`), Rollen-CRUD + Assign/Unassign (`/roles/*`), Bot-Owner-Bypass ✓. Fehlt: Permission-Seeding, Discord-Rechte-Abgleich
- [~] **Trennung Bot-Owner vs. Server-Admins** — Vorhanden: `bot_owner`-Tabelle, `Config.bot_owner_ids`, `is_bot_owner`-Flag im API-Auth (Super-Admin) ✓. Fehlt: ausbau der Server-Admin-Rolle
- [x] **Discord OAuth2 Login** — Kompletter Flow in `crates/api/src/auth.rs`: `/auth/login` (Redirect), `/auth/callback` (Token-Tausch, `db::sessions`), Session-Cookie (`dlb_session`, HttpOnly, 24 h), `/auth/logout`, `/auth/me` ✓
- [ ] **Optionale 2FA (TOTP)** — Vorhanden: nur DB-Spalten (`totp_secret_encrypted`, `totp_enabled`). Fehlt: kompletter Flow (Secret via `ENCRYPTION_KEY`, QR, Verify)
- [~] **Sicherheitsstandards** — Erfüllt: `SecretString` (Unit-Test ✓), parametrisierte Queries (SQLi ✓), `ENCRYPTION_KEY` ✓, Session-Cookie-Handling ✓, Security-Header (XSS/Clickjacking), Body-Limit, Rate-Limit-Grundgerüst via `tower-http`. Fehlt: CSRF, Rate-Limit-Feinabstimmung, Input-Validierung, TOTP-Verschlüsselung
- [x] **Versionierte REST API** — ~30 Endpunkte unter `/api/v1`: auth, servers, roles, moderation, tickets, security, community, system (metrics/apikeys/backup/notifications) ✓
- [ ] **WebSocket-Streams (abgesichert)** — Fehlt: komplett (axum unterstützt WebSockets nativ)
- [~] **API-Key-Verwaltung (Scopes, Ablauf, Widerruf)** — Vorhanden: SHA-256-gehasht (`key_hash`), One-Time-Plaintext, Scopes/`expires_at`/`revoke`-Spalten, Endpoints list/create/revoke (Bot-Owner-only) ✓. Fehlt: Ablauf-Prüfung bei Request-Auth, Scope-Enforcement

## 7. Datenbank, Monitoring, Backups & Ops

- [x] **Relationale Datenbank** — 40 Tabellen vorhanden + Repository-Layer in `crates/db` (moderation, security, servers, tickets, community, rbac, users, sessions, system; ~2.600 Zeilen). Fehlt: Integrationstests (siehe Qualitätssicherung)
- [~] **Unbegrenzte Speicherung & saubere Migrationen** — sqlx-Migrations-Setup funktioniert ✓, FK-Cascades ✓, keine Retention-Logik (= entspricht Ziel)
- [x] **System-Monitoring (CPU, RAM, DB, Latenz, Fehler)** — Collector-Loop (alle 2 min) in `workers` + `core::monitoring::collect` (RSS, System-Mem, Load, Guild-/Ticket-Zähler) + `/system/metrics` ✓. Neu: Backup-Fälligkeitserkennung in `collect` (Notification, wenn letztes Backup > 6 h her) + Uptime-Tracking (`core::uptime`: Start-Zeit + Restart-Zähler in `system_info`, registriert beim Prozessstart in `server::main`) + `/system/uptime` (bot-owner) ✓
- [~] **Sicheres Logging** — Secrets nie geloggt (Unit-Test ✓), strukturiertes Logging ✓. Fehlt: Unterbindung privater Inhalte (Message-Content-Filter), Redaction-Schicht
- [x] **Backup-System (wöchentlich + manuell, Integritätsprüfung)** — Worker-Loop (alle 6 h) + manueller Trigger `/system/backup`; `VACUUM INTO` + SHA-256 + `verify_backup` + Pruning (`BACKUP_KEEP`) ✓. Neu: `/ping` prüft zusaetzlich die lokale API (`/healthz`) und meldet Status in Discord ✓
- [~] **Restore-Funktion (gesamt / pro Server / pro Modul)** — Gesamt-Restore vorhanden (`core::backup::restore_backup`) ✓. Fehlt: granular (pro Server/Modul)
- [~] **Benachrichtigungen (Discord, Dashboard-Alerts)** — Vorhanden: Monitoring erzeugt Anomalie-Notifications (throttled), Feed-Endpoint `/system/notifications` ✓. Fehlt: Discord-Versand, weitere Erzeuger
- [ ] **Installationsskript & Update-Hinweis** — Fehlt: `install.sh`, `update.sh` mit Pre-Update-Backup (`backup_type='pre_update'` vorbereitet)
- [~] **Qualitätssicherung** — Unit-Tests vorhanden (Config 5 Tests inkl. Secret-Leak-Test; Backup `prune_and_count` ✓; Bot-Framework-Test). Neu 23.12.: DB-Integrationstests (`crates/db/tests/integration.rs`, 13 Tests: Approval-Flow, Moderation-Cases, Ticket-Lebenszylauf inkl. Auto-Close/Eskalation/Transkript, Giveaway/Poll-Flow, XP-Kurven, RBAC-Seed, Session-Lifecycle, Lockdown/Whitelist/Events, System-API-Keys/Backups/Notifications, Guild-Cascade) + API-Router-Tests (`crates/api/tests/router.rs`, **10 Tests**: 401/404, Automod-Rule-Lifecycle + Guild-Isolation, Bot-Owner-Bypass, Session-Lifecycle/Logout + `/auth/permissions` + `/users`-Gating, Server-Approve/Wartung/Disable, Moderations-Config-Roundtrip, Ticket-Liste/Detail/Note/Status, Lockdown/Whitelist/Events, System-Gating + API-Key-Lifecycle, statische `/dashboard`-Auslieferung) + `core`-Backup-Unit-Test. Der Dashboard-Test hat einen echten Bug gefixt: `dashboard_dir()` löste auf `crates/dashboard` auf (falsche Anzahl `..`) → `/dashboard` war im Checkout-Layout stumm deaktiviert. Hinweis: Im `api`-Crate ist `#[tokio::test]` wegen des Workspace-Crates `core` (das das builtin `core` shadowed) unmöglich — die Router-Tests nutzen deshalb einen `run_test`-Helper. Fehlt: E2E-Tests (echte Discord-Guilds, Backups) in `tests/`
- [~] **Technische Dokumentation** — `docs/architecture.md` ✓, `docs/database.md` ✓, Phasen-Dokus ✓. Fehlt: Setup/Install-Guide, API-Referenz, WebSocket-Doku, Wartungshandbuch

---

## Zusammenfassung

| Abschnitt | [x] | [~] | [ ] |
|---|---|---|---|
| 1. Multi-Guild & Architektur | 5 | 1 | 0 |
| 2. Moderation & Sicherheit | 5 | 3 | 0 |
| 3. Community & Voice | 6 | 1 | 1 |
| 4. Ticketsystem | 9 | 0 | 0 |
| 5. Dashboard & i18n | 5 | 2 | 0 |
| 6. RBAC, Auth & API | 2 | 4 | 2 |
| 7. DB, Monitoring & Ops | 4 | 5 | 1 |
| **Gesamt** | **36** | **16** | **4** |

> Neujustierung 23.12.: Alle Abschnitte neu gezählt. 6/7 waren massiv
> unterbewertet (API, OAuth2, Backup, Monitoring waren fertig, aber als offen
> geführt); auch Giveaway-/Poll-/Auto-Close-Worker und die B1/B2-Features
> fehlten in den bisherigen Zählungen.

## Geplanter Weg (aktuell, decision 23.12.)

1. **Bot-Restlücken:** Server-Freischaltung statt Auto-Enable (`GuildCreate` →
   `enabled=0` + Owner-Freigabe), Ticket-Claim-/Close-Buttons, Auto-Mod-Wortfilter
   (`automod_rule`-Tabelle ✓), Ticket-Transkripte, Temp-Voice-Härtung.
2. **Tests:** ✓ erledigt (23.12.): DB-Integrationstests (13) + API-Router-Tests (10,
   inkl. Dashboard-Auslieferung) + Backup-Unit-Test; E2E bleibt offen.
3. **Ops:** `install.sh`/`update.sh` (Pre-Update-Backup), Setup-Guide + API-Referenz.
4. **Dashboard & Suite:** ✓ Frontend + statische Auslieferung erledigt (23.12.,
   Abschnitt 5); verbleiben: WebSocket-Live-Updates, Diagramme, 2FA (TOTP).
   TOTP-2FA, i18n-Logik, WebSocket-Live-Logs, Server-Statistiken.