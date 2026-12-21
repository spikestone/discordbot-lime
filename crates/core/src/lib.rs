//! Core domain services and business logic.
//!
//! This crate holds the guild-scoped business logic (moderation, tickets,
//! community, security, backup, monitoring). Feature modules are added in
//! later phases; Phase 2 only establishes the crate boundary.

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
