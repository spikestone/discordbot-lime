//! Core domain services and business logic.
//!
//! Guild-scoped, Discord-independent business logic lives here:
//! backup/restore, monitoring, and moderation helpers. Discord interaction
//! happens in the `bot` crate; HTTP in the `api` crate.

pub mod backup;
pub mod monitoring;
pub mod uptime;

/// Returns the crate name and version (used by the health endpoint).
#[must_use]
pub fn crate_info() -> (&'static str, &'static str) {
    (env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn crate_info_is_stable() {
        let (name, version) = super::crate_info();
        assert_eq!(name, "core");
        assert!(!version.is_empty());
    }
}
