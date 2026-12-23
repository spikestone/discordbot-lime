//! Shared building blocks: configuration, error types, and common utilities.
//!
//! This crate has no dependencies on other project crates and forms the
//! foundation layer of the workspace.

pub mod config;
pub mod crypto;
pub mod error;
pub mod i18n;
pub mod phishing;

pub use config::Config;
pub use error::{AppError, Result};
