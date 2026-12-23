//! Monitoring: collects system metrics into the `system_info` table and
//! emits notifications on anomalies.

use sqlx::SqlitePool;
use tracing::warn;

use shared::error::Result;

/// One collected metric snapshot.
#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct Metrics {
    /// Resident set size of this process in KB (from /proc when available).
    pub process_rss_kb: Option<u64>,
    /// Total system memory in KB.
    pub mem_total_kb: Option<u64>,
    /// Available system memory in KB.
    pub mem_available_kb: Option<u64>,
    /// 1-minute load average × 100.
    pub load_1m: Option<u64>,
    /// Number of registered guilds.
    pub guild_count: i64,
    /// Number of enabled guilds.
    pub enabled_guild_count: i64,
    /// Open tickets across all guilds.
    pub open_tickets: i64,
    /// SQLite database size in bytes (file-backed only).
    pub db_size_bytes: Option<i64>,
}

/// Reads /proc-based metrics (Linux); all fields are best-effort.
#[must_use]
pub fn read_proc_metrics() -> Metrics {
    let mut m = Metrics::default();
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("VmRSS:") {
                m.process_rss_kb = rest.trim().trim_end_matches(" kB").parse().ok();
            }
        }
    }
    if let Ok(meminfo) = std::fs::read_to_string("/proc/meminfo") {
        for line in meminfo.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                m.mem_total_kb = rest.trim().trim_end_matches(" kB").trim().parse().ok();
            }
            if let Some(rest) = line.strip_prefix("MemAvailable:") {
                m.mem_available_kb = rest.trim().trim_end_matches(" kB").trim().parse().ok();
            }
        }
    }
    if let Ok(loadavg) = std::fs::read_to_string("/proc/loadavg") {
        if let Some(first) = loadavg.split(' ').next() {
            m.load_1m = first.parse::<f64>().ok().map(|f| (f * 100.0) as u64);
        }
    }
    m
}

/// Collects DB-side counts and stores the snapshot in `system_info`.
pub async fn collect(pool: &SqlitePool, database_url: &str) -> Result<Metrics> {
    let mut m = read_proc_metrics();

    m.guild_count = sqlx::query_as::<_, (i64,)>("SELECT COUNT(*) FROM server")
        .fetch_one(pool)
        .await
        .map(|(c,)| c)
        .unwrap_or_default();
    m.enabled_guild_count =
        sqlx::query_as::<_, (i64,)>("SELECT COUNT(*) FROM server WHERE enabled = 1")
            .fetch_one(pool)
            .await
            .map(|(c,)| c)
            .unwrap_or_default();
    m.open_tickets =
        sqlx::query_as::<_, (i64,)>("SELECT COUNT(*) FROM ticket WHERE status != 'closed'")
            .fetch_one(pool)
            .await
            .map(|(c,)| c)
            .unwrap_or_default();

    if let Some(path) = database_url
        .trim_start_matches("sqlite://")
        .split('?')
        .next()
        .filter(|p| !p.is_empty() && *p != ":memory:")
    {
        m.db_size_bytes = std::fs::metadata(path).map(|md| md.len() as i64).ok();
    }

    let json = serde_json::to_string(&m).unwrap_or_else(|_| "{}".to_string());
    db::system::set_system_info(pool, "metrics_latest", &json).await?;

    // Anomaly notifications (throttled by the caller's run interval).
    if let (Some(total), Some(avail)) = (m.mem_total_kb, m.mem_available_kb) {
        if total > 0 && (avail as f64 / total as f64) < 0.10 {
            warn!(available_kb = avail, total_kb = total, "low memory");
            db::system::notify(
                pool,
                None,
                "monitoring",
                "warning",
                "Low memory",
                &format!("Only {avail} kB of {total} kB memory available."),
            )
            .await?;
        }
    }

    // Backup retention: the backups_loop prunes periodically; here we only
    // record bookkeeping info so the dashboard can show the last run.
    if let Some(last) = db::system::get_system_info(pool, "backup_last").await? {
        if let Ok(last_dt) = chrono::DateTime::parse_from_rfc3339(&last) {
            let age_h = (chrono::Utc::now() - last_dt.with_timezone(&chrono::Utc)).num_hours();
            if age_h >= 6 {
                // Backups are overdue; the next scheduled run will prune.
                db::system::notify(
                    pool,
                    None,
                    "backup",
                    "info",
                    "Backup fällig",
                    &format!(
                        "Letztes Backup ist {age_h} h her — nächster Lauf bereinigt alte Dateien."
                    ),
                )
                .await?;
            }
        }
    }

    Ok(m)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    #[test]
    fn proc_metrics_do_not_panic() {
        let m = super::read_proc_metrics();
        // On Linux at least memory info should parse.
        let _ = m;
    }
}
