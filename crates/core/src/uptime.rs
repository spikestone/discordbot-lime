//! Uptime: records when the bot started and how often it restarted, so the
//! dashboard (`GET /api/v1/system/uptime`) can show the info even though the
//! bot itself is stateless across restarts.

use sqlx::SqlitePool;

use shared::error::Result;

/// Key under which the start timestamp is stored in `system_info`.
const STARTED_AT_KEY: &str = "uptime_started_at";
/// Key under which the restart counter is stored in `system_info`.
const RESTART_COUNT_KEY: &str = "uptime_restarts";

/// Records a start: stores the current UTC time and increments the restart
/// counter (the counter only grows when the process was restarted, never on
/// the very first start — detected via the missing previous timestamp).
pub async fn record_start(pool: &SqlitePool) -> Result<()> {
    let previous = db::system::get_system_info(pool, STARTED_AT_KEY).await?;
    if previous.is_some() {
        let count = db::system::get_system_info(pool, RESTART_COUNT_KEY)
            .await?
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(0);
        db::system::set_system_info(pool, RESTART_COUNT_KEY, &(count + 1).to_string()).await?;
    }
    db::system::set_system_info(pool, STARTED_AT_KEY, &chrono::Utc::now().to_rfc3339()).await?;
    Ok(())
}

/// Uptime snapshot for the dashboard.
#[derive(Debug, serde::Serialize)]
pub struct Uptime {
    /// ISO-8601 timestamp of the last start, when recorded.
    pub started_at: Option<String>,
    /// Seconds since that start (0 when unknown).
    pub seconds: i64,
    /// Human-friendly form like `3d 4h 12m`.
    pub human: String,
    /// Number of recorded restarts.
    pub restarts: i64,
}

/// Loads the uptime snapshot from `system_info`.
pub async fn get(pool: &SqlitePool) -> Result<Uptime> {
    let started_at = db::system::get_system_info(pool, STARTED_AT_KEY).await?;
    let restarts = db::system::get_system_info(pool, RESTART_COUNT_KEY)
        .await?
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);
    let seconds = started_at
        .as_deref()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|d| (chrono::Utc::now() - d.with_timezone(&chrono::Utc)).num_seconds())
        .filter(|s| *s >= 0)
        .unwrap_or(0);
    Ok(Uptime {
        human: format_human(seconds),
        started_at,
        seconds,
        restarts,
    })
}

/// Formats seconds as e.g. `3d 4h 12m` (omits leading zero units).
#[must_use]
pub fn format_human(total_seconds: i64) -> String {
    let days = total_seconds / 86_400;
    let hours = (total_seconds % 86_400) / 3_600;
    let minutes = (total_seconds % 3_600) / 60;
    let mut parts = Vec::new();
    if days > 0 {
        parts.push(format!("{days}d"));
    }
    if hours > 0 || days > 0 {
        parts.push(format!("{hours}h"));
    }
    parts.push(format!("{minutes}m"));
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    // Unwrapping is idiomatic in tests; production code stays lint-clean.
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    #[test]
    fn formats_seconds() {
        assert_eq!(super::format_human(59), "0m");
        assert_eq!(super::format_human(60 * 5), "5m");
        assert_eq!(super::format_human(3600 + 60), "1h 1m");
        assert_eq!(super::format_human(86_400 * 2 + 3600 + 60), "2d 1h 1m");
    }

    #[tokio::test]
    async fn records_and_reads_uptime() {
        let pool = db::create_pool("sqlite::memory:?cache=shared")
            .await
            .expect("pool");
        db::run_migrations(&pool).await.expect("migrations");
        super::record_start(&pool).await.expect("record_start");
        let u = super::get(&pool).await.expect("get");
        assert!(u.started_at.is_some());
        assert_eq!(u.restarts, 0);
        super::record_start(&pool).await.expect("record_start");
        let u = super::get(&pool).await.expect("get");
        assert_eq!(u.restarts, 1);
    }
}
