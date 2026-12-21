# Phase-2-Bericht: Grundsystem

> Datum: 2026-12-21 · Status: Abnahme ausstehend
> Voraussetzung: Phase 1 (Architektur + Datenbankentwurf)

## Ergebnis

Lauffähiges Grundsystem als Cargo-Workspace mit 7 Crates, Datenbank-Schema
(SQLite) mit Migrationen, HTTP-Grundgerüst, Discord-Verbindungs-Pfad und
geordnetem Shutdown. Alle Tests grün, Clippy-Fmt sauber, Smoke-Test bestanden.

## Umgesetzte Bestandteile

### Workspace & Crates
- Root-`Cargo.toml` mit `[workspace.dependencies]` (Versions-Pinning),
  `rust-toolchain.toml`, shared Error-/Config-Typen (thiserror, secrecy).
- Crate-Graph: `shared → db → core → bot/api/workers → server`.
- `core`/`workers` bewusst als Dünnschicht-Gerüst (Crate-Grenzen stehen,
  Business-Module folgen in späteren Phasen).

### Datenbank: SQLite (Entscheidung nach Phase 1, ADR 10)
- **Kein DB-Server nötig** — eine Datei, `create_if_missing(true)`,
  Verzeichnis wird automatisch angelegt (systemd `StateDirectory=discord-bot`).
- Pool-Optionen (`crates/db/src/pool.rs`): `foreign_keys(true)` (SQLite erzwingt
  FKs nur mit diesem Pragma), `busy_timeout(10s)`, `max_connections(5)`,
  WAL-Journal-Modus für file-backed DBs.
- In-Memory-Erkennung per URL-Parsing, da `SqliteConnectOptions::in_memory`
  in sqlx 0.8 `pub(crate)` ist; Test-Pools nutzen `sqlite::memory:?cache=shared`.
- Migration `0001_init.sql`: **40 Tabellen** (unique), konvertiert aus dem
  PostgreSQL-Entwurf:
  | PostgreSQL | SQLite |
  |---|---|
  | `BIGSERIAL PRIMARY KEY` | `INTEGER PRIMARY KEY AUTOINCREMENT` |
  | `BIGINT`/`SMALLINT` (Snowflakes) | `INTEGER` (64-Bit, kein Präzisionsverlust) |
  | `TIMESTAMPTZ` | `TEXT` (ISO-8601 UTC, `strftime`-Defaults) |
  | `BOOLEAN` | `INTEGER` (0/1) |
  | `BYTEA` / `JSONB` | `BLOB` / `TEXT` |
  | `UUID` (Session-PK) | `BLOB` |
  | `INET` | `TEXT` |
- Backup-Pfad (Workers, später): `VACUUM INTO '<ziel>'` ersetzt `pg_dump` —
  konsistente Kopie einer laufenden DB.

### Konfiguration & Deployment
- `.env.example`: `DATABASE_URL=sqlite://data/discord-bot.db` (Pflicht-Config
  in `shared::config`, Secrets werden im Debug-Output maskiert).
- `deploy/bot.service`: keine PG-Dependency mehr, `StateDirectory=discord-bot`,
  `Restart=on-failure`.

### HTTP & Bot
- Axum-Router: `/healthz` (liveness) + `/api/v1/health` (liest DB via
  `SELECT 1`, meldet Version).
- Serenity/Poise-Verbindungs-Pfad (`crates/bot`): Verbindungsaufbau,
  Command-Registrierung folgt in Phase 3+.
- `server/src/main.rs`: expliziter tokio-Runtime-Build (Crate-Name `core`
  shadowed die `::core`-Pfade des `#[tokio::main]`-Makros), Startup-Reihenfolge
  Config → Pool → Migrationen → HTTP → Bot → Signal-Wait → Drain.

## Qualitätssicherung

| Gate | Ergebnis |
|---|---|
| `cargo build` | ✓ keine Fehler/Warnungen |
| `cargo test` | ✓ 14/14 (inkl. Integrationstest: Migrationen auf frischer In-Memory-DB, 12 repräsentative Tabellen in `sqlite_master`) |
| `cargo clippy --all-targets -- -D warnings` | ✓ sauber |
| `cargo fmt --check` | ✓ sauber |
| Smoke-Test | ✓ `/healthz` + `/api/v1/health` = 200; DB-Datei + `data/`-Verzeichnis auto-angelegt; SIGTERM → „shutdown complete", Exit sauber |
| DB-Verifikation | ✓ 42 Tabellen in `sqlite_master` (40 Schema + `_sqlx_migrations` + `sqlite_sequence`), Migration 1 = success, `PRAGMA integrity_check` = ok |

Smoke-Test-Beleg (Auszug):
```
{"database":"ok","status":"ok","version":"0.1.0"}  HTTP 200
2026-12-21T21:45:27Z INFO db::pool: database migrations applied
2026-12-21T21:45:28Z INFO discord_bot: shutdown complete
```

## Bekannte Einschränkungen

1. Dummy-Discord-Token → 401 beim HTTP-Bootstrap von Poise; erwartet, kein
   Blocker (Bot-Login-Isolation greift, API läuft weiter).
2. SQLite-`WRITEBUSY` bei extrem hoher Nebenläufigkeit möglich; mitigiert durch
   WAL + 10s `busy_timeout` + `max_connections(5)`.
3. Compile-Time-SQL-Checks (`.sqlx/` offline mode) noch nicht eingerichtet.

## Nächster Schritt: Phase 3 – Auth & Dashboard-Grundgerüst

1. OAuth2-Login (Discord) + Session-Store (`session`-Tabelle, HttpOnly-Cookie).
2. RBAC-Middleware (`dashboard_role`/`permission`/`user_role` sind im Schema).
3. Dashboard-Skeleton (React + Vite, statisch vom Axum-Binary ausgeliefert).
4. API-Key-Verwaltung (`api_key`-Tabelle) + Rate-Limit-Middleware.