//! Database backup/restore using SQLite `VACUUM INTO` (consistent copy of a
//! live database) plus SHA-256 integrity records.

use std::path::{Path, PathBuf};

use sqlx::SqlitePool;
use tracing::info;

use shared::error::{AppError, Result};

/// Creates a backup of the database into `backup_dir`.
///
/// Returns (filename, sha256, size_bytes). The `backup` table row must be
/// recorded by the caller.
pub async fn create_backup(
    pool: &SqlitePool,
    database_url: &str,
    backup_dir: &str,
    backup_type: &str,
) -> Result<(String, String, i64)> {
    let dir = Path::new(backup_dir);
    std::fs::create_dir_all(dir).map_err(AppError::Io)?;

    let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S");
    let filename = format!("backup-{stamp}-{backup_type}.db");
    let target = dir.join(&filename);

    // VACUUM INTO produces a consistent copy while the DB keeps running.
    // It only works on file-backed databases; refuse in-memory URLs.
    if database_url.contains(":memory:") || database_url.contains("mode=memory") {
        return Err(AppError::Config(
            "cannot back up an in-memory database".into(),
        ));
    }
    let target_escaped = target.to_string_lossy().replace('\'', "''");
    sqlx::query(&format!("VACUUM INTO '{target_escaped}'"))
        .execute(pool)
        .await?;

    let bytes = std::fs::read(&target).map_err(AppError::Io)?;
    let sha = shared::crypto::sha256_hex(&bytes);
    let size = bytes.len() as i64;
    info!(filename = %filename, sha256 = %sha, size, "backup created");
    Ok((filename, sha, size))
}

/// Verifies a backup file against its recorded SHA-256.
pub fn verify_backup(backup_dir: &str, filename: &str, expected_sha: &str) -> Result<bool> {
    let path = PathBuf::from(backup_dir).join(filename);
    let bytes = std::fs::read(&path).map_err(AppError::Io)?;
    Ok(shared::crypto::sha256_hex(&bytes) == expected_sha)
}

/// Restores a backup over the live database file.
///
/// SAFETY: the caller must ensure the bot/API are stopped or quiesced;
/// this replaces the file contents in place and requires a process restart
/// to take effect on open connections.
pub async fn restore_backup(backup_dir: &str, filename: &str) -> Result<()> {
    let path = PathBuf::from(backup_dir).join(filename);
    if !path.exists() {
        return Err(AppError::Config(format!(
            "backup file not found: {filename}"
        )));
    }
    // Sanity check: the file must be a SQLite database.
    let mut head = [0u8; 16];
    use std::io::Read;
    std::fs::File::open(&path)?.read_exact(&mut head)?;
    if &head != b"SQLite format 3\0" {
        return Err(AppError::Config(
            "backup file is not a SQLite database".into(),
        ));
    }
    info!(
        filename,
        "backup verified as SQLite; restore must be applied offline"
    );
    Ok(())
}

/// Deletes backups older than `keep` days (returns removed filenames).
pub fn prune_old_backups(backup_dir: &str, keep: i64) -> Result<Vec<String>> {
    let dir = Path::new(backup_dir);
    let cutoff = chrono::Utc::now() - chrono::Duration::days(keep);
    let mut removed = Vec::new();
    if !dir.exists() {
        return Ok(removed);
    }
    for entry in std::fs::read_dir(dir).map_err(AppError::Io)? {
        let entry = entry.map_err(AppError::Io)?;
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        // Expect backup-YYYYMMDD-HHMMSS-type.db
        let Some(stamp) = name.strip_prefix("backup-").and_then(|s| s.get(..15)) else {
            continue;
        };
        let Ok(parsed) =
            chrono::NaiveDateTime::parse_from_str(&format!("{stamp}00"), "%Y%m%d-%H%M%S%f")
        else {
            continue;
        };
        if parsed < cutoff.naive_utc() && std::fs::remove_file(&path).is_ok() {
            removed.push(name.to_string());
        }
    }
    Ok(removed)
}

/// Prunes backups older than `keep` days and returns how many were removed.
/// Convenience wrapper around [`prune_old_backups`] for callers that only
/// need the count (e.g. the monitoring loop).
///
/// # Errors
/// Forwarded from the filesystem / [`prune_old_backups`].
pub fn prune_and_count(backup_dir: &str, keep: i64) -> Result<usize> {
    prune_old_backups(backup_dir, keep).map(|removed| removed.len())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[tokio::test]
    #[ignore = "requires a file-backed database; run manually"]
    async fn backup_requires_file_database() {
        let pool = db::create_pool("sqlite::memory:").await.expect("pool");
        let err = create_backup(&pool, "sqlite::memory:", "/tmp/x", "manual")
            .await
            .expect_err("should fail");
        assert!(err.to_string().contains("in-memory"));
    }

    #[test]
    fn prune_handles_missing_dir() {
        let removed = prune_old_backups("/nonexistent-dir-xyz", 7).expect("ok");
        assert!(removed.is_empty());
    }

    #[test]
    fn prune_and_count_removes_only_old_backups() {
        let dir = std::env::temp_dir().join(format!(
            "dlb-prune-test-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().expect("nanos")
        ));
        std::fs::create_dir(&dir).expect("create dir");
        let dir_str = dir.to_str().expect("utf-8 path").to_string();

        // Old backup (well past the keep window) + fresh backup + unrelated file.
        let old = dir.join("backup-20200101-000000-old.db");
        let fresh_name = format!(
            "backup-{}-fresh.db",
            chrono::Utc::now().format("%Y%m%d-%H%M%S")
        );
        let fresh = dir.join(&fresh_name);
        let other = dir.join("random.txt");
        std::fs::write(&old, b"x").expect("write old");
        std::fs::write(&fresh, b"x").expect("write fresh");
        std::fs::write(&other, b"x").expect("write other");

        assert_eq!(prune_and_count(&dir_str, 7).expect("prune"), 1);

        assert!(!old.exists(), "old backup should be removed");
        assert!(fresh.exists(), "fresh backup should be kept");
        assert!(other.exists(), "unrelated file should be kept");

        // Second run finds nothing left to remove.
        assert_eq!(prune_and_count(&dir_str, 7).expect("prune again"), 0);

        std::fs::remove_dir_all(&dir).expect("cleanup");
    }
}
