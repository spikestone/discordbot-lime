# Technische Gesamtarchitektur

> Projekt: Multi-Guild Discord Bot mit Admin-Dashboard (Rust)
> Status: Phase 1 – Freigabe ausstehend
> Stand: 2026-12-21

## 1. Leitprinzipien

1. **Modularer Monolith** – ein kompiliertes Release-Binary, ein systemd-Dienst, kein Microservice-Overhead.
2. **Guild-Scope ist zwingend** – jeder Datenzugriff ist an eine `guild_id` gebunden; Cross-Guild-Zugriffe nur über den expliziten Besitzer-Pfad.
3. **Schichtgrenzen auf Compiler-Ebene** – Cargo-Workspace-Crates erzwingen Abhängigkeitsrichtungen.
4. **Kein blindes `.unwrap()`** im Produktivpfad – thiserror-Hierarchie, `Result` durchgängig, clippy `unwrap_used`/`expect_used` deny.
5. **Secrets niemals im Klartext** – `secrecy::SecretString`, AES-GCM-Verschlüsselung ruhesicher, Redaction im Logging.
6. **Jede Phase wird getestet und abgenommen**, bevor die nächste beginnt.

## 2. Systemübersicht

```
┌─────────────────────────── Single Binary (systemd) ───────────────────────────┐
│                                                                                │
│  ┌──────────────┐   ┌──────────────┐   ┌──────────────┐   ┌────────────────┐  │
│  │  bot         │   │  core        │   │  api (Axum)  │   │  workers       │  │
│  │  serenity +  │◄──│  Services    │──►│  REST + WS   │──►│  cron: Backups │  │
│  │  poise       │   │  (Business-  │   │  /api/v1     │   │  Giveaways     │  │
│  │  Shards,     │   │  Logic,      │   │  Auth(RBAC), │   │  Auto-Close,   │  │
│  │  Cmd/Comp.   │   │  Guild-Scope)│   │  API-Keys    │   │  Aggregation   │  │
│  └──────┬───────┘   └──────┬───────┘   └──────┬───────┘   └───────┬────────┘  │
│         └──────────────────┴──────────────────┴───────────────────┘            │
│                     shared (config, errors, types, event-bus)                  │
│                                 │ sqlx (SqlitePool, sqlx::migrate!())           │
└─────────────────────────────────┬──────────────────────────────────────────────┘
                                  │
                          ┌───────▼────────┐         ┌──────────────────────┐
                          │    SQLite      │◄────────│  React + Vite SPA    │
                          └────────────────┘  HTTP   │  (ausgeliefert von   │
                                     WS    /WS      │   Axum, LAN-only)     │
                                                     └──────────────────────┘
```

### Subsysteme

| Subsystem | Aufgabe | Kommunikation |
|---|---|---|
| **bot** | Discord-Verbindung (Serenity/Poise), Slash-Commands, Buttons, Select-Menüs, Modals, Events | ruft `core`-Services; publiziert Events |
| **core** | Gesamte Geschäftslogik: Moderation, Sicherheit, Tickets, Community, XP, Backup, Monitoring, RBAC, Notifications | Repositories (`db`), EventBus |
| **api** | REST `/api/v1`, WebSocket-Stream (Live-Logs, Status), OAuth2-Login, Session-Verwaltung, API-Key-Zugang | `core`, `db`, EventBus-Subscribe |
| **workers** | Zeitgesteuerte Jobs: Wochenbackup, Giveaway-Enden, Ticket-Auto-Close, Statistik-Aggregation | `core`, `db` |
| **server** | Binary-Einstieg: Config laden → DB-Pool → Migrations → Subsysteme starten → `tokio::signal` → geordneter Shutdown | koordiniert alles |
| **shared** | Config, Error-Typen, Discord-ID-Neuepen, GuildScope, EventBus, Utils | – |

## 3. Cargo-Workspace

```
shared ──► db ──► core ──► bot / api / workers ──► server
```

- `crates/shared` – keine inneren Projekt-Abhängigkeiten; Config (dotenvy + Validierung), `AppError` (thiserror), Secret-Wrapper, `GuildScope`, EventBus (tokio broadcast).
- `crates/db` – `SqlitePoolOptions`-Erzeugung, `sqlx::migrate!()`, Repositories **pro Domäne** (ein Modul pro Tabellenfamilie), Transaktions-Helpers. Kein Business-Code.
- `crates/core` – Services pro Fachdomäne. Akzeptiert `GuildScope` als ersten Parameter; kann damit nie eine guild-lose Query stellen.
- `crates/bot` – Poise-Framework, Command-Gruppen (`/mod`, `/ticket`, `/admin`, `/community`, `/setup`), Component-/Modal-Handler, Event-Listener. Dünner Layer über `core`.
- `crates/api` – Axum-Router, Middleware (Session, RBAC, API-Key, Rate-Limit via tower_governor, CSRF), WS-Endpunkte, utoipa/OpenAPI.
- `crates/workers` – tokio-cron-scheduler Jobs, EventBus-Konsumenten.
- `crates/server` – `main.rs`, Startup-Reihenfolge, Graceful Shutdown.

**Frontend:** `dashboard/` (React + Vite, TypeScript). Der Production-Build wird von `crates/server` als statische Dateien direkt ausgeliefert (ein Binary, ein Port, einfacher Betrieb im LAN). Dev-Modus: Vite-Devserver mit Proxy auf das Backend.

## 4. Verzeichnisstruktur

```
testcode/
├── Cargo.toml                  # Workspace-Root, [workspace.dependencies] für Versions-Pinning
├── .env.example                # Keine echten Secrets im Repository
├── rust-toolchain.toml
├── clippy.toml
├── docs/
│   ├── architecture.md         # dieses Dokument
│   ├── database.md             # Datenbankentwurf
│   ├── phases/                 # Phasenberichte
├── migrations/                 # sqlx-Migrationen (0001_init.sql, ...)
├── crates/
│   ├── shared/  db/  core/  bot/  api/  workers/  server/
├── dashboard/                  # React + Vite SPA
├── scripts/
│   ├── install.sh              # Phase 10
│   └── dev.sh
## 5. Datenfluss-Beispiele

### Slash-Command `/mod ban`
`poise`-Handler → `core::moderation::ban_user(guild_scope, target, reason)` → prüft Discord-Rechte → schreibt `mod_case` + `mod_log` → publiziert `ModerationEvent` → EventBus → API-WS-Broadcast (Live-Log) + Notifications-Worker (Mod-Log-Kanal, Dashboard-Benachrichtigung).

### Dashboard-Aktion (Modul-Konfiguration ändern)
Axum-Handler → Session aus Cookie → RBAC-Check `require_permission(guild, user, "config.write")` → `core`-Service → sqlx-Update → 200 OK; WebSocket sendet `config.changed` an alle verbundenen Clients des Guilds.

### Wochenbackup (Cron)
`workers` → `core::backup::create()` → SQLite-Backup via `VACUUM INTO '<ziel>'` (kontrollierter Subprozess/SQL-Kommando) → SHA-256 → Insert `backup`-Zeile → Erfolgs-/Fehlerbenachrichtigung (Discord + Dashboard).

## 6. Graceful Shutdown

1. `tokio::signal` (SIGTERM/ctrl_c) empfangen.
2. HTTP-Server: Listener stoppt, Requests werden gedraint.
3. Bot: `serenity::Client::shutdown()` – wartet laufende Handler ab.
4. Workers: keine neuen Jobs, laufende werden beendet.
5. `SqlitePool::close()` – Pool sauber geleert.
6. Exit-Code 0; systemd startet bei Fehlern neu (`Restart=on-failure`).

## 7. Konfiguration

- Quelle: `.env` (dev) bzw. `/etc/discord-bot/config.env` (Produktion), via `dotenvy` + Validierung in `shared::config::Config`.
- Pflicht: `DATABASE_URL`, `DISCORD_TOKEN` (beide als `secrecy::SecretString`, nie geloggt), `DASHBOARD_BIND_ADDR`, `OAUTH2_CLIENT_ID`, `OAUTH2_CLIENT_SECRET`, `ENCRYPTION_KEY` (AES-GCM, 32 Byte, Base64).
- Optional: `BOT_OWNER_IDS` (Discord-IDs), `LOG_LEVEL`, `RUST_LOG`, `DASHBOARD_DIR`.
- **Statisches Dashboard:** Die Axum-API liefert das Vanilla-JS-Frontend aus `dashboard/` (`index.html`, `app.js`, `i18n.js`, `app.css`) unter `http://<bind>/dashboard` aus (`tower-http::services::ServeDir`, kein Build-Schritt, öffentliche Auslieferung — Auth läuft über `/api/v1/auth/*`). Verzeichnisauflösung (`crates/api/src/lib.rs::dashboard_dir`): erst `DASHBOARD_DIR` (nützlich, wenn der Arbeitsplatz von der Checkouts liegt, z. B. bei systemd mit separatem Deploy-Verzeichnis), sonst `dashboard/` im Workspace-Wurzel. Existiert keins, wird `/dashboard` übersprungen (API-Betrieb ohne Frontend bleibt möglich).
- Keine fest eingebauten Zugangsdaten, keine Secrets im Git (`.gitignore` forciert `.env`).

## 8. Architektur-Entscheidungen (Kurzes ADR)

| # | Entscheidung | Begründung |
|---|---|---|
| 1 | Modularer Monolith, 7 Crates | Spec-Vorgabe; Schichtgrenzen via Compiler; kein Betriebs-Overhead |
| 2 | Redis wird **nicht** eingesetzt | Kein konkreter Nutzen bei Monolith + SQLite; In-Memory-Buckets genügen; Option bleibt offen |
| 3 | Frontend vom Axum-Binary ausliefern | Ein Binary, ein Port, trivialer systemd-Betrieb; kein nginx nötig |
| 4 | Modul-Konfiguration: `module`-Tabelle mit `config` (JSON als TEXT) + typisierte Kern-Spalten | JSON-TEXT für optionale Modul-Details (sparse Migrationen), typisierte Spalten für indexierte Kernwerte |
| 5 | Live-Logs primär per WebSocket; persistente System-Events (Security, Backup, Mod) in DB | Spec will Logs unbegrenzt, aber Log-Flut würde DB blähen |
| 6 | Session-Store serverseitig (DB) + signiertes HttpOnly-Cookie | Widerruf möglich; tower-sessions mit SQLx-Store als Kandidat, final in Phase 3 |
| 7 | tokio-cron-scheduler für alle zeitbasierten Jobs | bewährt, async, passt zum Stack |
| 8 | sqlx Offline-Modus (`.sqlx/`) für Compile-Checks | Builds/CI ohne Live-DB möglich |
| 9 | Snowflake-IDs als `INTEGER` (64-Bit), Zeitstempel als ISO-8601-`TEXT` (UTC) | SQLite-Integers sind 64-Bit → keine Präzisionsverluste; `strftime`-Defaults; UTC für Konsistenz |
| 10 | **SQLite** statt PostgreSQL (Entscheidung nach Phase 1) | LAN-/Single-Node-Betrieb ohne DB-Server; eine Datei als Backup/Restore-Unit (`VACUUM INTO`); weniger Betriebs-Overhead. WAL-Modus + `busy_timeout` für Nebenläufigkeit |