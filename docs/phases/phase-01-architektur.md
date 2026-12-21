# Phase-1-Bericht: Analyse und Architektur

> Datum: 2026-12-21 · Status: Abnahme ausstehend
> Keine produktiven Dateien geändert – nur Dokumentation.
>
> **Nachtrag (Phase 2):** Die in diesem Bericht genannten PostgreSQL-Annahmen
> (Stack-Zeile, Risiken 1/3, nächster Schritt 1) wurden später gekündigt:
> Das Projekt nutzt **SQLite** (siehe `docs/database.md` und ADR 10 in
> `docs/architecture.md`). Der Bericht bleibt als historischer Stand erhalten.

## Ergebnisse

- `docs/architecture.md` – Gesamtarchitektur, Workspace-Layout, Datenflüsse, Shutdown, Konfiguration, ADRs.
- `docs/database.md` – vollständiger Datenbankentwurf (28 Tabellen in 7 Domänen).

## Machbarkeit mit dem vorgegebenen Stack

Alle Anforderungen sind mit Rust + Tokio + Serenity/Poise + Axum + PostgreSQL/SQLx + React/Vite sinnvoll umsetzbar.
Besonders gut passt: Poise (Commands) + Serenity (Components) ergänzen sich; tracing-Layer → WebSocket-Stream ist ein bewährtes Muster; `sysinfo` liefert die geforderten Metriken.
**Redis wurde bewusst nicht eingesetzt** (kein konkreter Nutzen bei Monolith + PostgreSQL; Architektur hält die Option offen).

## Modulübersicht (Kurzfassung)

| Crate | Inhalt |
|---|---|
| `shared` | Config, Error-Typen (thiserror), GuildScope, EventBus, Secret-Wrapper |
| `db` | PgPool, Migrationen, Repositories pro Domäne |
| `core` | Moderation, Sicherheit, Tickets, Community/XP, Backup, Monitoring, RBAC, Notifications |
| `bot` | Poise-Commands, Component-/Modal-Handler, Events (dünn über core) |
| `api` | Axum REST `/api/v1`, WebSocket, OAuth2, Sessions, API-Keys, utoipa |
| `workers` | Cron: Backups, Giveaways, Auto-Close, Aggregation |
| `server` | Binary: Startup-Koordination, Graceful Shutdown |

## Technische Risiken

1. Rust-Toolchain und PostgreSQL sind auf dem Zielsystem noch nicht installiert (vor Phase 2 erledigen).
2. Serenity-/Poise-Versionskompatibilität muss vor Phase 2 fest verdrahtet werden (Poise 0.6.x ↔ serenity 0.12.x-Kandidat, bei Umsetzung verifizieren).
3. sqlx Compile-Time-Checks brauchen `.sqlx`-Offline-Modus oder Test-DB im Build.
4. Discord-API-Limits: Transkript-Paging, XP-Write-Bundling, Rate-Limits.
5. Anti-Raid/Anti-Spam-Heuristiken brauchen shard-/guild-aware Token-Buckets (Fehlklassifikationsrisiko).
6. Restore muss mehrstufig abgesichert sein (Dry-Run + explizite Bestätigung), sonst Datenverlustrisiko.

## Offene Anforderungen (Clarifications)

1. Bot-Besitzer: Anzahl und Identifikation (Discord-ID(s) in Config?)
2. 2FA: TOTP (Authenticator-App) gewünscht oder "optional später"?
3. Backup-Zielort und Retention (wie viele Backups?)
4. Transkriptformat: HTML, Markdown oder beides?
5. Bot-Nachrichten mehrsprachig (DE/EN) pro Server?
6. Bestehende externe API-Konsenten, die das API-Design vorwegnehmen sollten?
7. Separate Test-Datenbank auf dem Zielsystem für Integrationstests einrichtbar?

## Komplexitätseinschätzung

Umfang: groß. Kritische Pfade: (a) RBAC + Guild-Isolation (quer), (b) Ticketsystem (State-Machine mit Teams), (c) Echtzeit-Sicherheitsmodule, (d) Backup/Restore. Der modulare Monolith mit 7 Crates beherrschbar; Microservices wären kontraproduktiv.

## Nächster Schritt (nach Freigabe): Phase 2 – Grundsystem

1. Rust-Toolchain + PostgreSQL installieren/prüfen.
2. Cargo-Workspace mit 7 Crates + `workspace.dependencies`.
3. `.env.example`, `.gitignore`, `rust-toolchain.toml`, clippy-Konfiguration.
4. `shared::config` + Error-Typen (Gerüst, ohne Business-Logik).
5. Erste sqlx-Migration `0001_init` aus `docs/database.md`.
6. Axum-Grundgerüst mit `/healthz`, statisches Frontend-Platzhalter.
7. Serenity/Poise-Verbindung (connect only, keine Commands).
8. systemd-Unit-Entwurf.
9. `cargo fmt --check`, `cargo clippy` (Deny-Warnings), erster Unit-Test.