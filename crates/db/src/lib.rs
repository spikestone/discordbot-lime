//! Database layer: connection pool, sqlx migrations, and repositories.
//!
//! Repositories are plain async functions taking `&SqlitePool`; SQL is
//! runtime-checked (`sqlx::query`) so no `DATABASE_URL` is needed at
//! compile time. Guild-scoped data must always be filtered by `guild_id`
//! (guild isolation).

pub mod community;
pub mod moderation;
pub mod pool;
pub mod rbac;
pub mod security;
pub mod servers;
pub mod sessions;
pub mod system;
pub mod tickets;
pub mod users;

pub use pool::{create_pool, ping, run_migrations};
