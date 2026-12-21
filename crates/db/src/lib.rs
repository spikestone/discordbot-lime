//! Database layer: connection pool and sqlx migrations.
//!
//! Repositories per domain are added in later phases. This crate contains
//! no business logic.

pub mod pool;

pub use pool::{create_pool, ping, run_migrations};
