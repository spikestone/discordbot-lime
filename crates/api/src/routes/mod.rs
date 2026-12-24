//! REST route modules.

pub mod community;
pub mod moderation;
pub mod rbac;
pub mod security;
pub mod servers;
pub mod system;
pub mod tickets;

use serde::{Deserialize, Deserializer};

/// Deserializes an `i64` that may arrive as a JSON number *or* a JSON string.
///
/// Discord snowflakes exceed JavaScript's `Number.MAX_SAFE_INTEGER` (2^53-1),
/// so the dashboard receives ids as JSON strings and echoes them back
/// verbatim. Request bodies must therefore accept both encodings.
pub fn i64_flex<'de, D>(deserializer: D) -> Result<i64, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Id {
        /// Plain JSON integer.
        Number(i64),
        /// JSON string (dashboard round-trip of snowflake ids).
        Text(String),
    }
    match Id::deserialize(deserializer)? {
        Id::Number(n) => Ok(n),
        Id::Text(s) => s.trim().parse::<i64>().map_err(serde::de::Error::custom),
    }
}
