//! Background workers: scheduled jobs and event consumers.
//!
//! Phase 2 provides the crate skeleton. Cron jobs (backups, giveaways,
//! auto-close) are added in later phases.

/// Returns the crate name and version.
#[must_use]
pub fn crate_info() -> (&'static str, &'static str) {
    (env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn crate_info_is_stable() {
        let (name, _) = super::crate_info();
        assert_eq!(name, "workers");
    }
}
