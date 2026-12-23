//! Scheduled background jobs: giveaway closing, poll closing, ticket
//! auto-close, backups, monitoring snapshots, and session cleanup.
//!
//! All jobs are DB-only; Discord-side reactions (editing giveaway
//! announcements etc.) happen through the shared DB state and the bot.

use std::sync::Arc;

use shared::config::Config;
use sqlx::SqlitePool;
use tokio::sync::watch;
use tracing::{error, info, warn};

/// Runs all worker loops until the shutdown signal fires.
pub async fn run(pool: Arc<SqlitePool>, config: Arc<Config>, mut shutdown: watch::Receiver<bool>) {
    info!("workers starting");

    let mut tasks = Vec::new();

    let jobs: Vec<(&str, tokio::task::JoinHandle<()>)> = vec![
        (
            "giveaways",
            tokio::spawn(close_giveaways_loop(Arc::clone(&pool), shutdown.clone())),
        ),
        (
            "polls",
            tokio::spawn(close_polls_loop(Arc::clone(&pool), shutdown.clone())),
        ),
        (
            "tickets",
            tokio::spawn(auto_close_tickets_loop(Arc::clone(&pool), shutdown.clone())),
        ),
        (
            "backups",
            tokio::spawn(backups_loop(
                Arc::clone(&pool),
                Arc::clone(&config),
                shutdown.clone(),
            )),
        ),
        (
            "monitoring",
            tokio::spawn(monitoring_loop(
                Arc::clone(&pool),
                Arc::clone(&config),
                shutdown.clone(),
            )),
        ),
        (
            "sessions",
            tokio::spawn(sessions_loop(Arc::clone(&pool), shutdown.clone())),
        ),
    ];
    tasks.extend(jobs.into_iter().map(|(_, t)| t));

    let _ = shutdown.changed().await;
    info!("workers shutdown signal received");
    for t in tasks {
        t.abort();
    }
    info!("workers stopped");
}

async fn close_giveaways_loop(pool: Arc<SqlitePool>, mut shutdown: watch::Receiver<bool>) {
    let mut ticker = tokio::time::interval(std::time::Duration::from_secs(60));
    loop {
        tokio::select! {
            _ = ticker.tick() => {
                if let Err(e) = close_giveaways_once(&pool).await {
                    error!(err = %e, "giveaway close failed");
                }
            }
            _ = shutdown.changed() => return,
        }
    }
}

/// Draws winners and finalizes all due giveaways.
pub async fn close_giveaways_once(pool: &SqlitePool) -> shared::error::Result<usize> {
    let due = db::community::list_ended_giveaways(pool).await?;
    let mut closed = 0;
    for g in due {
        let winners = db::community::draw_winners(pool, g.id, g.winners_count).await?;
        let json =
            serde_json::Value::Array(winners.into_iter().map(serde_json::Value::from).collect());
        db::community::finalize_giveaway(pool, g.id, "ended", Some(&json)).await?;
        info!(giveaway_id = g.id, "giveaway closed");
        closed += 1;
    }
    Ok(closed)
}

async fn close_polls_loop(pool: Arc<SqlitePool>, mut shutdown: watch::Receiver<bool>) {
    let mut ticker = tokio::time::interval(std::time::Duration::from_secs(60));
    loop {
        tokio::select! {
            _ = ticker.tick() => {
                match db::community::list_expired_polls(&pool).await {
                    Ok(due) => {
                        for p in due {
                            match db::community::set_poll_status(&pool, p.id, "ended").await {
                                Ok(()) => info!(poll_id = p.id, "poll closed"),
                                Err(e) => error!(err = %e, poll_id = p.id, "poll close failed"),
                            }
                        }
                    }
                    Err(e) => error!(err = %e, "poll scan failed"),
                }
            }
            _ = shutdown.changed() => return,
        }
    }
}

async fn auto_close_tickets_loop(pool: Arc<SqlitePool>, mut shutdown: watch::Receiver<bool>) {
    let mut ticker = tokio::time::interval(std::time::Duration::from_secs(300));
    loop {
        tokio::select! {
            _ = ticker.tick() => {
                match db::tickets::list_auto_close_candidates(&pool).await {
                    Ok(cands) => {
                        for t in cands {
                            match db::tickets::set_status(&pool, t.id, "closed", None, None).await {
                                Ok(()) => info!(ticket_id = t.id, "ticket auto-closed"),
                                Err(e) => error!(err = %e, ticket_id = t.id, "ticket auto-close failed"),
                            }
                        }
                    }
                    Err(e) => error!(err = %e, "ticket scan failed"),
                }
            }
            _ = shutdown.changed() => return,
        }
    }
}

async fn backups_loop(
    pool: Arc<SqlitePool>,
    config: Arc<Config>,
    mut shutdown: watch::Receiver<bool>,
) {
    // Backups run every 6 hours; pruning uses the configured retention.
    let mut ticker = tokio::time::interval(std::time::Duration::from_secs(6 * 3600));
    loop {
        tokio::select! {
            _ = ticker.tick() => {
                if let Err(e) = run_backup_once(&pool, &config).await {
                    error!(err = %e, "scheduled backup failed");
                }
                match core::backup::prune_old_backups(&config.backup_dir, config.backup_keep) {
                    Ok(removed) if !removed.is_empty() => {
                        info!(count = removed.len(), "old backups pruned");
                    }
                    Err(e) => warn!(err = %e, "backup prune failed"),
                    _ => {}
                }
            }
            _ = shutdown.changed() => return,
        }
    }
}

async fn monitoring_loop(
    pool: Arc<SqlitePool>,
    config: Arc<Config>,
    mut shutdown: watch::Receiver<bool>,
) {
    let mut ticker = tokio::time::interval(std::time::Duration::from_secs(120));
    loop {
        tokio::select! {
            _ = ticker.tick() => {
                if let Err(e) = core::monitoring::collect(&pool, config.database_url().as_str()).await {
                    error!(err = %e, "metrics collection failed");
                }
            }
            _ = shutdown.changed() => return,
        }
    }
}

async fn sessions_loop(pool: Arc<SqlitePool>, mut shutdown: watch::Receiver<bool>) {
    let mut ticker = tokio::time::interval(std::time::Duration::from_secs(3600));
    loop {
        tokio::select! {
            _ = ticker.tick() => {
                match db::sessions::purge_expired(&pool).await {
                    Ok(n) if n > 0 => info!(count = n, "expired sessions purged"),
                    Err(e) => error!(err = %e, "session purge failed"),
                    _ => {}
                }
            }
            _ = shutdown.changed() => return,
        }
    }
}

/// Creates one manual backup and records it (used by the API route).
pub async fn run_backup_once(pool: &SqlitePool, config: &Config) -> shared::error::Result<()> {
    let (filename, sha, size) = core::backup::create_backup(
        pool,
        config.database_url().as_str(),
        &config.backup_dir,
        "manual",
    )
    .await?;
    let id = db::system::record_backup(pool, &filename, &sha, size, "manual").await?;
    db::system::finish_backup(pool, id, true, None).await
}

/// Runs a single monitoring collection (used by tests and the API).
pub async fn collect_metrics(pool: &SqlitePool, config: &Config) -> shared::error::Result<()> {
    core::monitoring::collect(pool, config.database_url().as_str())
        .await
        .map(|_| ())
}
