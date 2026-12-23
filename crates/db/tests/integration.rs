//! Integration tests for the database repository layer.
//!
//! Every test gets its own in-memory SQLite database (`db::create_pool` assigns a
//! unique shared-cache name per pool), runs the real migrations, and seeds the
//! RBAC defaults. Guild-scoped tables have a foreign key on `server(guild_id)`,
//! so tests register their guilds first via `servers::register_guild`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use sqlx::SqlitePool;

/// Creates a migrated pool with RBAC defaults and registers the given guilds.
async fn setup(guilds: &[i64]) -> SqlitePool {
    let pool = db::create_pool("sqlite::memory:")
        .await
        .expect("create pool");
    db::run_migrations(&pool).await.expect("run migrations");
    db::rbac::seed(&pool).await.expect("rbac seed");
    for guild_id in guilds {
        db::servers::register_guild(&pool, *guild_id)
            .await
            .expect("register guild");
    }
    pool
}

fn ts(offset_hours: i64) -> String {
    let when = chrono::Utc::now() + chrono::Duration::hours(offset_hours);
    when.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// Backdates a ticket's `created_at` so auto-close windows can be tested.
async fn backdate_ticket(pool: &SqlitePool, id: i64, hours: i64) {
    sqlx::query(
        "UPDATE ticket SET created_at = strftime('%Y-%m-%dT%H:%M:%SZ','now',?1) WHERE id = ?2",
    )
    .bind(format!("-{hours} hours"))
    .bind(id)
    .execute(pool)
    .await
    .expect("backdate ticket");
}

#[tokio::test]
async fn server_approval_flow() {
    let pool = setup(&[]).await;

    // A freshly joined guild starts out disabled (pending approval).
    db::servers::register_guild(&pool, 100)
        .await
        .expect("register");
    let guild = db::servers::get(&pool, 100)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(guild.enabled, 0);
    assert!(!db::servers::is_enabled(&pool, 100).await.expect("enabled"));
    assert!(db::servers::list_enabled(&pool)
        .await
        .expect("list enabled")
        .is_empty());
    assert_eq!(
        db::servers::list_all(&pool).await.expect("list all").len(),
        1
    );

    // Re-registering must not reset the row.
    db::servers::register_guild(&pool, 100)
        .await
        .expect("re-register");
    let guild = db::servers::get(&pool, 100)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(guild.enabled, 0);

    // Owner approval enables the guild and records the owner (FK -> dashboard_user).
    let owner = db::users::upsert_from_discord(&pool, 7, "owner", None)
        .await
        .expect("owner");
    db::servers::set_enabled(&pool, 100, true, Some(owner))
        .await
        .expect("enable");
    assert!(db::servers::is_enabled(&pool, 100).await.expect("enabled"));
    let guild = db::servers::get(&pool, 100)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(guild.enabled, 1);
    assert_eq!(guild.owner_dashboard_user_id, Some(owner));
    assert!(guild.enabled_at.is_some());

    // Operational settings stick.
    db::servers::set_maintenance(&pool, 100, true)
        .await
        .expect("maintenance");
    db::servers::set_language(&pool, 100, "en")
        .await
        .expect("language");
    db::servers::set_mod_log_channel(&pool, 100, Some(555))
        .await
        .expect("log channel");
    let guild = db::servers::get(&pool, 100)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(guild.maintenance_mode, 1);
    assert_eq!(guild.language, "en");
    assert_eq!(guild.mod_log_channel_id, Some(555));

    // Disabling keeps the row, removal deletes it.
    db::servers::set_enabled(&pool, 100, false, None)
        .await
        .expect("disable");
    assert!(!db::servers::is_enabled(&pool, 100).await.expect("enabled"));
    db::servers::remove(&pool, 100).await.expect("remove");
    assert!(db::servers::get(&pool, 100).await.expect("get").is_none());
}
#[tokio::test]
async fn automod_rule_crud_and_guild_isolation() {
    let pool = setup(&[1, 2]).await;

    let config = r#"{"words":["spam","link"]}"#.to_string();
    let id1 = db::moderation::create_automod_rule(&pool, 1, "word", 3, 60, "timeout", &config)
        .await
        .expect("create rule");
    db::moderation::create_automod_rule(&pool, 2, "invite", 1, 0, "warn", "{}")
        .await
        .expect("create rule 2");

    // Guild 1 sees only its own rule, with all fields intact.
    let rules = db::moderation::list_automod_rules(&pool, 1)
        .await
        .expect("list");
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].id, id1);
    assert_eq!(rules[0].rule_type, "word");
    assert_eq!(rules[0].threshold, 3);
    assert_eq!(rules[0].window_s, 60);
    assert_eq!(rules[0].action, "timeout");
    assert_eq!(rules[0].enabled, 1);
    assert!(rules[0].config.contains("spam"));

    // Cross-guild delete is rejected (guild_id is part of the WHERE clause).
    assert!(!db::moderation::delete_automod_rule(&pool, 2, id1)
        .await
        .expect("cross delete"));
    assert_eq!(
        db::moderation::list_automod_rules(&pool, 1)
            .await
            .expect("list")
            .len(),
        1
    );

    // Same-guild delete works and is idempotent.
    assert!(db::moderation::delete_automod_rule(&pool, 1, id1)
        .await
        .expect("delete"));
    assert!(!db::moderation::delete_automod_rule(&pool, 1, id1)
        .await
        .expect("re-delete"));
    assert!(db::moderation::list_automod_rules(&pool, 1)
        .await
        .expect("list")
        .is_empty());
    // The other guild's rule is untouched.
    assert_eq!(
        db::moderation::list_automod_rules(&pool, 2)
            .await
            .expect("list")
            .len(),
        1
    );
}

#[tokio::test]
async fn moderation_cases_warns_and_isolation() {
    let pool = setup(&[1, 2]).await;

    // Moderation config exists with schema defaults after ensure_config.
    db::moderation::ensure_config(&pool, 1)
        .await
        .expect("ensure config");
    let cfg = db::moderation::get_config(&pool, 1).await.expect("config");
    assert_eq!(cfg.guild_id, 1);
    assert_eq!(cfg.antispam_enabled, 1);
    db::moderation::update_config(
        &pool,
        1,
        Some(false),
        None,
        None,
        None,
        None,
        None,
        None,
        None,
    )
    .await
    .expect("update config");
    let cfg = db::moderation::get_config(&pool, 1).await.expect("config");
    assert_eq!(cfg.antispam_enabled, 0);

    // Cases and warns are strictly guild-scoped.
    let case = db::moderation::create_case(&pool, 1, "ban", 42, 7, Some("spam"), None)
        .await
        .expect("create case");
    db::moderation::add_warn(&pool, 1, case, 42, 7, Some("spam"))
        .await
        .expect("add warn");
    assert_eq!(
        db::moderation::count_warns(&pool, 1, 42)
            .await
            .expect("warns"),
        1
    );
    assert_eq!(
        db::moderation::count_warns(&pool, 2, 42)
            .await
            .expect("warns"),
        0
    );
    assert_eq!(
        db::moderation::list_cases_for_user(&pool, 1, 42, 50)
            .await
            .expect("cases")
            .len(),
        1
    );
    assert!(db::moderation::list_cases_for_user(&pool, 2, 42, 50)
        .await
        .expect("cases")
        .is_empty());
    assert!(db::moderation::list_warns(&pool, 2, 42)
        .await
        .expect("warns list")
        .is_empty());

    // Deactivation flips the flag without deleting the case.
    db::moderation::deactivate_case(&pool, case)
        .await
        .expect("deactivate");
    let cases = db::moderation::list_cases_for_user(&pool, 1, 42, 50)
        .await
        .expect("cases");
    assert_eq!(cases[0].active, 0);

    // Audit log is guild-scoped too.
    db::moderation::add_log(&pool, 1, Some(case), "ban", serde_json::json!({"x": 1}))
        .await
        .expect("add log");
    assert_eq!(
        db::moderation::list_log(&pool, 1, 10)
            .await
            .expect("log")
            .len(),
        1
    );
    assert!(db::moderation::list_log(&pool, 2, 10)
        .await
        .expect("log")
        .is_empty());

    // clear_warns removes exactly the targeted user's warns.
    assert_eq!(
        db::moderation::clear_warns(&pool, 1, 42)
            .await
            .expect("clear"),
        1
    );
    assert_eq!(
        db::moderation::count_warns(&pool, 1, 42)
            .await
            .expect("warns"),
        0
    );
}
#[tokio::test]
async fn ticket_lifecycle_and_auto_close() {
    let pool = setup(&[1, 2]).await;

    // Teams drive category-based access.
    let team = db::tickets::create_team(&pool, 1, "Support")
        .await
        .expect("team");
    db::tickets::add_team_member(&pool, team, 10)
        .await
        .expect("member");
    db::tickets::add_team_member(&pool, team, 11)
        .await
        .expect("member");
    assert_eq!(
        db::tickets::list_team_members(&pool, team)
            .await
            .expect("members"),
        vec![10, 11]
    );

    let category =
        db::tickets::create_category(&pool, 1, "Support", 1000, Some(team), Some("SUP"), Some(24))
            .await
            .expect("category");

    // Ticket numbers are per guild.
    let (t1, n1) = db::tickets::create_ticket(&pool, 1, category, 1001, 55, "Bug", "high")
        .await
        .expect("ticket 1");
    let (_t2, n2) = db::tickets::create_ticket(&pool, 1, category, 1002, 55, "Zweiter", "low")
        .await
        .expect("ticket 2");
    assert_eq!((n1, n2), (1, 2));

    let category2 = db::tickets::create_category(&pool, 2, "Support", 2000, None, None, None)
        .await
        .expect("category 2");
    let (_t3, n3) =
        db::tickets::create_ticket(&pool, 2, category2, 2001, 56, "Anderer Guild", "low")
            .await
            .expect("ticket 3");
    assert_eq!(n3, 1); // independent numbering in guild 2

    // Notes, messages and transcripts attach to the ticket.
    db::tickets::add_note(&pool, t1, 10, "Untersuchung läuft")
        .await
        .expect("note");
    let notes = db::tickets::list_notes(&pool, t1).await.expect("notes");
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].1, "Untersuchung läuft");

    db::tickets::add_message(&pool, t1, 55, "hallo", &ts(-30))
        .await
        .expect("message");
    assert_eq!(
        db::tickets::list_messages(&pool, t1)
            .await
            .expect("messages")
            .len(),
        1
    );

    db::tickets::add_transcript(&pool, t1, "html", "<html>t</html>", Some(10))
        .await
        .expect("transcript");
    let transcripts = db::tickets::list_transcripts(&pool, t1)
        .await
        .expect("transcripts");
    assert_eq!(transcripts.len(), 1);
    assert_eq!(transcripts[0].0, "html");
}
#[tokio::test]
async fn ticket_status_rating_escalation_and_auto_close() {
    let pool = setup(&[1, 2]).await;
    let category = db::tickets::create_category(&pool, 1, "Support", 1000, None, None, Some(24))
        .await
        .expect("category");
    let (t1, _) = db::tickets::create_ticket(&pool, 1, category, 1001, 55, "Bug", "high")
        .await
        .expect("ticket 1");
    let (t2, _) = db::tickets::create_ticket(&pool, 1, category, 1002, 55, "Zweiter", "low")
        .await
        .expect("ticket 2");

    // Claim flow sets status + audit fields.
    db::tickets::set_status(&pool, t1, "claimed", Some(10), None)
        .await
        .expect("claim");
    let ticket = db::tickets::get_ticket(&pool, t1)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(ticket.status, "claimed");
    assert_eq!(ticket.assigned_to, Some(10));
    assert!(ticket.claimed_at.is_some());

    // Ratings aggregate per guild.
    db::tickets::set_rating(&pool, t1, 5, Some("sehr gut"))
        .await
        .expect("rate 1");
    db::tickets::set_rating(&pool, t2, 3, None)
        .await
        .expect("rate 2");
    let (count, avg) = db::tickets::rating_summary(&pool, 1)
        .await
        .expect("summary");
    assert_eq!(count, 2);
    assert!((avg - 4.0).abs() < f64::EPSILON);
    assert_eq!(
        db::tickets::rating_summary(&pool, 2)
            .await
            .expect("summary"),
        (0, 0.0)
    );

    // Escalations: open -> resolved with audit trail.
    let esc = db::tickets::create_escalation(&pool, t1, 1, 10, "Kunde ungeduldig")
        .await
        .expect("escalation");
    let row = db::tickets::get_escalation(&pool, esc)
        .await
        .expect("get escalation")
        .expect("row");
    assert_eq!(row.status, "open");
    db::tickets::resolve_escalation(&pool, esc, 11)
        .await
        .expect("resolve");
    let row = db::tickets::get_escalation(&pool, esc)
        .await
        .expect("get escalation")
        .expect("row");
    assert_eq!(row.status, "resolved");
    assert_eq!(row.resolved_by, Some(11));
    assert_eq!(
        db::tickets::list_escalations(&pool, 1, Some("open"))
            .await
            .expect("open list")
            .len(),
        0
    );
    assert_eq!(
        db::tickets::list_escalations(&pool, 1, Some("resolved"))
            .await
            .expect("resolved list")
            .len(),
        1
    );

    // Close flow stamps closed_at and closed_by.
    db::tickets::set_status(&pool, t1, "closed", None, Some(11))
        .await
        .expect("close");
    let ticket = db::tickets::get_ticket(&pool, t1)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(ticket.status, "closed");
    assert_eq!(ticket.closed_by, Some(11));
    assert!(ticket.closed_at.is_some());

    // Auto-close candidates: stale + inactive, not closed, category has window.
    let auto_cat = db::tickets::create_category(&pool, 1, "Auto", 1003, None, None, Some(24))
        .await
        .expect("auto category");
    let (stale, _) = db::tickets::create_ticket(&pool, 1, auto_cat, 1004, 60, "veraltet", "low")
        .await
        .expect("stale ticket");
    let (fresh, _) = db::tickets::create_ticket(&pool, 1, auto_cat, 1005, 61, "aktiv", "low")
        .await
        .expect("fresh ticket");
    backdate_ticket(&pool, stale, 48).await;
    backdate_ticket(&pool, fresh, 48).await;
    db::tickets::add_message(&pool, stale, 60, "alt", &ts(-30))
        .await
        .expect("stale msg");
    db::tickets::add_message(&pool, fresh, 61, "neu", &ts(0))
        .await
        .expect("fresh msg");

    let candidates = db::tickets::list_auto_close_candidates(&pool)
        .await
        .expect("candidates");
    assert!(
        candidates.iter().any(|t| t.id == stale),
        "stale ticket should be a candidate"
    );
    assert!(
        !candidates.iter().any(|t| t.id == fresh),
        "recently active ticket must not close"
    );

    // Closing removes a ticket from the candidate list.
    db::tickets::set_status(&pool, stale, "closed", None, Some(10))
        .await
        .expect("close stale");
    let candidates = db::tickets::list_auto_close_candidates(&pool)
        .await
        .expect("candidates");
    assert!(!candidates.iter().any(|t| t.id == stale));
}
#[tokio::test]
async fn giveaway_flow() {
    let pool = setup(&[1, 2]).await;

    let gid = db::community::create_giveaway(&pool, 1, 2000, "Nitro", 2, &ts(1), 55)
        .await
        .expect("giveaway");

    // Duplicate entries are ignored (INSERT OR IGNORE).
    for user in [100, 101, 102, 100] {
        db::community::enter_giveaway(&pool, gid, user)
            .await
            .expect("enter");
    }
    assert_eq!(
        db::community::list_active_giveaways(&pool, 1)
            .await
            .expect("active")
            .len(),
        1
    );
    assert!(db::community::list_active_giveaways(&pool, 2)
        .await
        .expect("active 2")
        .is_empty());

    // Draws return unique participants, capped at the entry count.
    let winners = db::community::draw_winners(&pool, gid, 2)
        .await
        .expect("draw");
    assert_eq!(winners.len(), 2);
    assert_ne!(winners[0], winners[1]);
    for w in &winners {
        assert!(matches!(w, 100..=102));
    }
    let all = db::community::draw_winners(&pool, gid, 10)
        .await
        .expect("draw all");
    assert_eq!(all.len(), 3);

    // Finalizing stores the winners and deactivates the giveaway.
    db::community::finalize_giveaway(&pool, gid, "ended", Some(&serde_json::json!([100, 101])))
        .await
        .expect("finalize");
    let giveaway = db::community::get_giveaway(&pool, gid)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(giveaway.status, "ended");
    let stored: Vec<i64> = serde_json::from_str(giveaway.winner_ids.as_deref().expect("winners"))
        .expect("winners json");
    assert_eq!(stored, vec![100, 101]);
    assert!(db::community::list_active_giveaways(&pool, 1)
        .await
        .expect("active")
        .is_empty());

    // Expired-but-active giveaways surface in the ended list (worker picks them up).
    let past = db::community::create_giveaway(&pool, 1, 2001, "Steam Key", 1, &ts(-1), 55)
        .await
        .expect("past giveaway");
    let ended = db::community::list_ended_giveaways(&pool)
        .await
        .expect("ended");
    assert!(ended.iter().any(|g| g.id == past));
}

#[tokio::test]
async fn poll_flow() {
    let pool = setup(&[1, 2]).await;

    let pid = db::community::create_poll(
        &pool,
        1,
        3000,
        "Lieblingsfarbe?",
        &serde_json::json!(["rot", "blau", "gruen"]),
        Some(&ts(2)),
        55,
        false,
    )
    .await
    .expect("poll");

    let poll = db::community::get_poll(&pool, pid)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(poll.question, "Lieblingsfarbe?");
    assert_eq!(poll.status, "active");
    let options: Vec<String> = serde_json::from_str(&poll.options).expect("options json");
    assert_eq!(options.len(), 3);

    // Votes: later votes replace earlier ones per user (upsert).
    db::community::vote(&pool, pid, 100, 0)
        .await
        .expect("vote 1");
    db::community::vote(&pool, pid, 101, 1)
        .await
        .expect("vote 2");
    db::community::vote(&pool, pid, 102, 0)
        .await
        .expect("vote 3");
    db::community::vote(&pool, pid, 100, 2)
        .await
        .expect("revote");
    let mut results = db::community::poll_results(&pool, pid)
        .await
        .expect("results");
    results.sort();
    // 102 -> rot, 101 -> blau, 100 re-voted from rot to gruen.
    assert_eq!(results, vec![(0, 1), (1, 1), (2, 1)]);

    assert_eq!(
        db::community::list_active_polls(&pool, 1)
            .await
            .expect("active")
            .len(),
        1
    );
    assert!(db::community::list_active_polls(&pool, 2)
        .await
        .expect("active 2")
        .is_empty());

    // Expiry detection via ends_at.
    let expired = db::community::create_poll(
        &pool,
        1,
        3001,
        "Abgelaufen?",
        &serde_json::json!(["ja"]),
        Some(&ts(-1)),
        55,
        false,
    )
    .await
    .expect("expired poll");
    let list = db::community::list_expired_polls(&pool)
        .await
        .expect("expired");
    assert!(list.iter().any(|p| p.id == expired));
    assert!(!list.iter().any(|p| p.id == pid));

    // Ending a poll removes it from the expired list.
    db::community::set_poll_status(&pool, expired, "ended")
        .await
        .expect("end");
    let list = db::community::list_expired_polls(&pool)
        .await
        .expect("expired");
    assert!(!list.iter().any(|p| p.id == expired));
}
#[tokio::test]
async fn xp_curve_profiles_and_leaderboards() {
    // Curve: xp_for_level(n) = 5n^2 + 100n.
    assert_eq!(db::community::xp_for_level(0), 0);
    assert_eq!(db::community::xp_for_level(1), 105);
    assert_eq!(db::community::xp_for_level(2), 220);
    assert_eq!(db::community::level_for_xp(0), 0);
    assert_eq!(db::community::level_for_xp(104), 0);
    assert_eq!(db::community::level_for_xp(105), 1);
    assert_eq!(db::community::level_for_xp(219), 1);
    assert_eq!(db::community::level_for_xp(220), 2);

    let pool = setup(&[1, 2]).await;

    // Level-up detection on threshold crossing.
    let (xp, level, leveled) = db::community::add_xp(&pool, 1, 100, 105)
        .await
        .expect("xp 1");
    assert_eq!((xp, level, leveled), (105, 1, true));
    let (xp, level, leveled) = db::community::add_xp(&pool, 1, 100, 115)
        .await
        .expect("xp 2");
    assert_eq!((xp, level, leveled), (220, 2, true));
    let (xp, level, leveled) = db::community::add_xp(&pool, 1, 100, 0).await.expect("xp 3");
    assert_eq!((xp, level, leveled), (220, 2, false));

    let profile = db::community::get_xp_profile(&pool, 1, 100)
        .await
        .expect("profile")
        .expect("row");
    assert_eq!(profile.xp, 220);
    assert_eq!(profile.level, 2);

    // Direct XP override.
    db::community::set_xp(&pool, 1, 101, 500)
        .await
        .expect("set xp");
    let profile = db::community::get_xp_profile(&pool, 1, 101)
        .await
        .expect("profile")
        .expect("row");
    assert_eq!(profile.xp, 500);

    // Leaderboard is sorted by XP and guild-scoped.
    db::community::add_xp(&pool, 1, 102, 300)
        .await
        .expect("xp 4");
    let board = db::community::xp_leaderboard(&pool, 1, 10)
        .await
        .expect("board");
    assert_eq!(
        board.iter().map(|p| p.xp).collect::<Vec<_>>(),
        vec![500, 300, 220]
    );

    db::community::add_xp(&pool, 2, 100, 10)
        .await
        .expect("xp guild 2");
    let profile = db::community::get_xp_profile(&pool, 1, 100)
        .await
        .expect("profile")
        .expect("row");
    assert_eq!(profile.xp, 220, "guild 2 XP must not leak into guild 1");
    let board = db::community::xp_leaderboard(&pool, 2, 10)
        .await
        .expect("board 2");
    assert_eq!(board.len(), 1);
    assert_eq!(board[0].xp, 10);

    // Config bootstrap + schema defaults.
    db::community::ensure_xp(&pool, 1).await.expect("ensure xp");
    let cfg = db::community::get_xp_config(&pool, 1)
        .await
        .expect("config");
    assert_eq!(cfg.enabled, 1);
    assert_eq!(cfg.xp_min, 15);
    assert_eq!(cfg.xp_max, 25);
}

#[tokio::test]
async fn rbac_seed_scopes_and_roles() {
    let pool = setup(&[1, 2]).await;

    let user = db::users::upsert_from_discord(&pool, 4242, "tester", None)
        .await
        .expect("user");
    let other = db::users::upsert_from_discord(&pool, 4343, "other", None)
        .await
        .expect("other user");

    // Seed provides 12 permissions + global admin and viewer roles.
    assert_eq!(db::rbac::PERMISSIONS.len(), 12);
    let global_roles = db::rbac::list_roles(&pool, None)
        .await
        .expect("global roles");
    assert_eq!(global_roles.len(), 2);
    let admin_role = global_roles
        .iter()
        .find(|r| r.name == "Global Admin")
        .expect("admin role")
        .id;
    assert_eq!(admin_role, 1);

    // Without assignments the user has no permissions.
    assert!(db::rbac::permissions_for(&pool, user, 1)
        .await
        .expect("perms for")
        .is_empty());

    // The seeded admin role carries every permission.
    db::rbac::assign_role(&pool, user, admin_role, 1)
        .await
        .expect("assign admin");
    let perms = db::rbac::permissions_for(&pool, user, 1)
        .await
        .expect("perms for");
    assert_eq!(perms.len(), 12, "admin role must cover all permissions");

    // Guild-scoped roles only apply where they are assigned.
    let mod_role = db::rbac::create_role(&pool, Some(1), "Mod", None)
        .await
        .expect("create role");
    db::rbac::set_role_permissions(&pool, mod_role, &["moderation.view".to_string()])
        .await
        .expect("set permissions");
    db::rbac::assign_role(&pool, other, mod_role, 1)
        .await
        .expect("assign mod");
    assert_eq!(
        db::rbac::permissions_for(&pool, other, 1)
            .await
            .expect("perms mod"),
        vec!["moderation.view".to_string()]
    );
    assert!(db::rbac::permissions_for(&pool, other, 2)
        .await
        .expect("perms none")
        .is_empty());

    // Listing helpers: (user_id, role_id, username, role_name).
    let user_roles = db::rbac::list_user_roles(&pool, 1)
        .await
        .expect("user roles");
    assert!(user_roles
        .iter()
        .any(|(u, r, _, name)| *u == other && *r == mod_role && name == "Mod"));
    let guild_roles = db::rbac::list_roles(&pool, Some(1))
        .await
        .expect("roles guild");
    assert_eq!(guild_roles.len(), 3); // global admin + viewer + Mod

    // Unassignment revokes, role deletion removes.
    db::rbac::unassign_role(&pool, other, mod_role, 1)
        .await
        .expect("unassign");
    assert!(db::rbac::permissions_for(&pool, other, 1)
        .await
        .expect("perms after")
        .is_empty());
    db::rbac::delete_role(&pool, mod_role)
        .await
        .expect("delete role");
    let roles = db::rbac::list_roles(&pool, Some(1))
        .await
        .expect("roles after");
    assert!(!roles.iter().any(|r| r.id == mod_role));
}
#[tokio::test]
async fn session_lifecycle() {
    let pool = setup(&[]).await;
    let user = db::users::upsert_from_discord(&pool, 99, "alice", None)
        .await
        .expect("user");

    // Create -> validate -> revoke.
    let token = db::sessions::create(&pool, user, Some("127.0.0.1"))
        .await
        .expect("create");
    assert!(!token.is_empty());
    let session = db::sessions::validate(&pool, &token)
        .await
        .expect("validate")
        .expect("row");
    assert_eq!(session.user_id, user);
    assert_eq!(session.discord_user_id, 99);
    assert_eq!(session.username, "alice");

    assert!(db::sessions::validate(&pool, "bogus")
        .await
        .expect("bogus")
        .is_none());

    db::sessions::revoke(&pool, &token).await.expect("revoke");
    assert!(db::sessions::validate(&pool, &token)
        .await
        .expect("revoked")
        .is_none());

    // Purge removes revoked/expired sessions but leaves valid ones alone.
    let token2 = db::sessions::create(&pool, user, None)
        .await
        .expect("create 2");
    let purged = db::sessions::purge_expired(&pool).await.expect("purge");
    assert!(purged >= 1);
    assert!(db::sessions::validate(&pool, &token2)
        .await
        .expect("still valid")
        .is_some());
}

#[tokio::test]
async fn security_lockdown_whitelist_and_events() {
    let pool = setup(&[1, 2]).await;

    // Lockdown toggle with audit fields.
    assert!(!db::security::is_locked(&pool, 1).await.expect("locked"));
    db::security::set_lockdown(&pool, 1, true, Some(7), Some("Raid"))
        .await
        .expect("lockdown");
    assert!(db::security::is_locked(&pool, 1).await.expect("locked"));
    let state = db::security::get_lockdown(&pool, 1)
        .await
        .expect("get")
        .expect("row");
    assert_eq!(state.reason.as_deref(), Some("Raid"));
    assert_eq!(state.locked_by, Some(7));
    db::security::set_lockdown(&pool, 1, false, None, None)
        .await
        .expect("unlock");
    assert!(!db::security::is_locked(&pool, 1).await.expect("unlocked"));

    // Whitelist is guild-scoped.
    db::security::add_whitelist(&pool, 1, 100, Some(7))
        .await
        .expect("whitelist");
    assert!(db::security::is_whitelisted(&pool, 1, 100)
        .await
        .expect("wl"));
    assert!(!db::security::is_whitelisted(&pool, 2, 100)
        .await
        .expect("wl 2"));
    assert_eq!(
        db::security::list_whitelist(&pool, 1).await.expect("list"),
        vec![100]
    );
    db::security::remove_whitelist(&pool, 1, 100)
        .await
        .expect("remove");
    assert!(!db::security::is_whitelisted(&pool, 1, 100)
        .await
        .expect("wl gone"));

    // Security events feed the raid heuristic (newest first).
    for _ in 0..3 {
        db::security::record_event(
            &pool,
            1,
            "guild_join",
            Some(100),
            None,
            serde_json::json!({"age": 1}),
        )
        .await
        .expect("event");
    }
    db::security::record_event(
        &pool,
        1,
        "raid",
        None,
        Some("lockdown"),
        serde_json::json!({}),
    )
    .await
    .expect("raid event");
    assert_eq!(
        db::security::joins_last_hour(&pool, 1)
            .await
            .expect("joins"),
        3
    );
    assert_eq!(
        db::security::joins_last_hour(&pool, 2)
            .await
            .expect("joins 2"),
        0
    );
    let events = db::security::list_events(&pool, 1, 10)
        .await
        .expect("events");
    assert_eq!(events.len(), 4);
    assert_eq!(events[0].0, "raid");
    assert_eq!(events[1].0, "guild_join");
}
#[tokio::test]
async fn system_apikeys_backups_notifications_modules() {
    let pool = setup(&[1, 2]).await;

    // API keys: plaintext only on creation, hash-validated afterwards.
    let created =
        db::system::create_api_key(&pool, "ci", &["read".to_string()], None, None, Some(1))
            .await
            .expect("create key");
    assert!(created.plaintext.starts_with("dlb_"));
    let row = db::system::validate_api_key(&pool, &created.plaintext)
        .await
        .expect("validate")
        .expect("key");
    assert_eq!(row.id, created.id);
    assert!(db::system::validate_api_key(&pool, "dlb_wrong")
        .await
        .expect("wrong")
        .is_none());
    db::system::revoke_api_key(&pool, created.id)
        .await
        .expect("revoke");
    assert!(db::system::validate_api_key(&pool, &created.plaintext)
        .await
        .expect("revoked")
        .is_none());

    // Backup bookkeeping: running -> success/failed.
    let backup = db::system::record_backup(
        &pool,
        "backup-20260101-000000-manual.db",
        "abc",
        1024,
        "manual",
    )
    .await
    .expect("record backup");
    let list = db::system::list_backups(&pool, 10).await.expect("list");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].4, "running");
    db::system::finish_backup(&pool, backup, true, None)
        .await
        .expect("finish");
    let failed =
        db::system::record_backup(&pool, "backup-20260102-000000-auto.db", "def", 2048, "auto")
            .await
            .expect("record backup 2");
    db::system::finish_backup(&pool, failed, false, Some("boom"))
        .await
        .expect("fail");
    let list = db::system::list_backups(&pool, 10).await.expect("list");
    let statuses: Vec<&str> = list
        .iter()
        .map(|(_, _, _, _, status, _)| status.as_str())
        .collect();
    assert!(statuses.contains(&"success"));
    assert!(statuses.contains(&"failed"));

    // Notifications: guild filter also includes global (guild_id IS NULL) rows.
    db::system::notify(&pool, Some(1), "backup", "info", "Backup fertig", "ok")
        .await
        .expect("notify guild");
    db::system::notify(&pool, None, "monitoring", "warning", "Speicher", "niedrig")
        .await
        .expect("notify global");
    let all = db::system::list_notifications(&pool, None, 10)
        .await
        .expect("all");
    assert_eq!(all.len(), 2);
    let for_guild = db::system::list_notifications(&pool, Some(1), 10)
        .await
        .expect("guild");
    assert_eq!(
        for_guild.len(),
        2,
        "guild view includes global notifications"
    );
    // Tuple: (id, guild_id, kind, severity, title, message, read, created_at).
    let first_id = all[0].0;
    assert_eq!(all[0].6, 0);
    db::system::mark_notifications_read(&pool, &[first_id])
        .await
        .expect("mark read");
    let all = db::system::list_notifications(&pool, None, 10)
        .await
        .expect("all");
    assert!(all.iter().any(|n| n.0 == first_id && n.6 == 1));

    // Modules are guild-scoped: (module_key, enabled, config).
    db::system::set_module(&pool, 1, "tickets", true, &serde_json::json!({}))
        .await
        .expect("set module");
    let modules = db::system::list_modules(&pool, 1).await.expect("modules");
    assert_eq!(modules.len(), 1);
    assert_eq!(modules[0].0, "tickets");
    assert_eq!(modules[0].1, 1);
    assert!(db::system::list_modules(&pool, 2)
        .await
        .expect("modules 2")
        .is_empty());

    // Key/value store overwrites.
    db::system::set_system_info(&pool, "deploy_id", "42")
        .await
        .expect("set info");
    assert_eq!(
        db::system::get_system_info(&pool, "deploy_id")
            .await
            .expect("get")
            .as_deref(),
        Some("42")
    );
    db::system::set_system_info(&pool, "deploy_id", "43")
        .await
        .expect("set info 2");
    assert_eq!(
        db::system::get_system_info(&pool, "deploy_id")
            .await
            .expect("get")
            .as_deref(),
        Some("43")
    );
}

#[tokio::test]
async fn removing_a_guild_cascades_all_data() {
    let pool = setup(&[1]).await;

    // Populate several guild-scoped tables.
    db::moderation::create_automod_rule(&pool, 1, "word", 1, 60, "warn", "{}")
        .await
        .expect("rule");
    db::security::add_whitelist(&pool, 1, 100, None)
        .await
        .expect("whitelist");
    db::security::record_event(
        &pool,
        1,
        "guild_join",
        Some(100),
        None,
        serde_json::json!({}),
    )
    .await
    .expect("event");
    db::community::create_giveaway(&pool, 1, 2000, "Nitro", 1, &ts(1), 55)
        .await
        .expect("giveaway");
    db::tickets::create_category(&pool, 1, "Support", 1000, None, None, None)
        .await
        .expect("category");

    // FKs are enforced (foreign_keys pragma), so removal must cascade.
    db::servers::remove(&pool, 1).await.expect("remove");
    assert!(db::moderation::list_automod_rules(&pool, 1)
        .await
        .expect("rules")
        .is_empty());
    assert!(db::security::list_whitelist(&pool, 1)
        .await
        .expect("whitelist")
        .is_empty());
    assert!(db::security::list_events(&pool, 1, 10)
        .await
        .expect("events")
        .is_empty());
    assert!(db::community::list_active_giveaways(&pool, 1)
        .await
        .expect("giveaways")
        .is_empty());
    assert!(db::tickets::list_categories(&pool, 1)
        .await
        .expect("categories")
        .is_empty());
}
// ============================================================
// Phase-1 additions: server stats, automod hit window, discord outbox
// ============================================================

#[tokio::test]
async fn server_stat_snapshots_are_recorded_listed_and_pruned() {
    let pool = setup(&[1]).await;
    let counts = db::servers::StatCounts {
        member_count: 42,
        human_count: 40,
        channel_count: 12,
        role_count: 8,
        ticket_open: 3,
        case_count: 7,
    };

    // No snapshot yet.
    assert!(db::servers::latest_stat(&pool, 1)
        .await
        .expect("latest")
        .is_none());

    // Record three snapshots; backdate the two older ones (keep the newest fresh).
    let first = db::servers::record_stat(&pool, 1, &counts)
        .await
        .expect("stat 1");
    let mid = db::servers::record_stat(&pool, 1, &counts)
        .await
        .expect("stat 2");
    db::servers::record_stat(&pool, 1, &counts)
        .await
        .expect("stat 3");
    sqlx::query("UPDATE server_stat SET captured_at = '2020-01-01T00:00:00Z' WHERE id IN (?1, ?2)")
        .bind(first)
        .bind(mid)
        .execute(&pool)
        .await
        .expect("backdate");

    let stats = db::servers::list_stats(&pool, 1, 10).await.expect("list");
    assert_eq!(stats.len(), 3);
    assert_eq!(stats[0].member_count, 42);
    assert_eq!(stats[0].human_count, 40);
    assert_eq!(stats[0].ticket_open, 3);
    assert_eq!(stats[0].case_count, 7);

    let latest = db::servers::latest_stat(&pool, 1)
        .await
        .expect("latest")
        .expect("row");
    assert_eq!(latest.id, stats[0].id);
    assert!(latest.captured_at.as_str() > "2020-01-01T00:00:00Z");

    // Prune with cutoff 2026 and keep=1: both 2020 rows are candidates, but the
    // newest candidate is retained -> exactly one removed.
    let removed = db::servers::prune_stats(&pool, "2026-01-01T00:00:00Z", 1)
        .await
        .expect("prune");
    assert_eq!(removed, 1);
    assert_eq!(
        db::servers::list_stats(&pool, 1, 10)
            .await
            .expect("list")
            .len(),
        2
    );
}

#[tokio::test]
async fn automod_hit_window_tracking_and_pruning() {
    let pool = setup(&[1]).await;
    let rule_id = db::moderation::create_automod_rule(&pool, 1, "word", 3, 60, "warn", "{}")
        .await
        .expect("rule");

    // Empty window.
    assert_eq!(
        db::moderation::count_automod_hits(&pool, 1, rule_id, 555, 60)
            .await
            .expect("count"),
        0
    );

    // Two hits inside the window, one backdated hit outside it.
    db::moderation::record_automod_hit(&pool, 1, rule_id, 555)
        .await
        .expect("hit");
    db::moderation::record_automod_hit(&pool, 1, rule_id, 555)
        .await
        .expect("hit");
    let stale = db::moderation::record_automod_hit(&pool, 1, rule_id, 555)
        .await
        .expect("hit");
    sqlx::query("UPDATE automod_hit SET hit_at = datetime('now', '-2 hours') WHERE id = ?1")
        .bind(stale)
        .execute(&pool)
        .await
        .expect("backdate");

    assert_eq!(
        db::moderation::count_automod_hits(&pool, 1, rule_id, 555, 60)
            .await
            .expect("count"),
        2
    );
    // A wider window includes the stale hit.
    assert_eq!(
        db::moderation::count_automod_hits(&pool, 1, rule_id, 555, 7200)
            .await
            .expect("count"),
        3
    );
    // Other users/rules are unaffected.
    assert_eq!(
        db::moderation::count_automod_hits(&pool, 1, rule_id, 999, 60)
            .await
            .expect("count"),
        0
    );

    // Pruning with a 1-hour window removes only the stale hit.
    let removed = db::moderation::prune_automod_hits(&pool, 3600)
        .await
        .expect("prune");
    assert_eq!(removed, 1);
    assert_eq!(
        db::moderation::count_automod_hits(&pool, 1, rule_id, 555, 60)
            .await
            .expect("count"),
        2
    );

    // Deleting the rule cascades to its hits (FK ON DELETE CASCADE).
    db::moderation::delete_automod_rule(&pool, 1, rule_id)
        .await
        .expect("delete");
    let leftover: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM automod_hit")
        .fetch_one(&pool)
        .await
        .expect("count");
    assert_eq!(leftover.0, 0);
}

#[tokio::test]
async fn discord_outbox_lifecycle() {
    let pool = setup(&[1]).await;

    assert!(db::system::list_pending_outbox(&pool, 10)
        .await
        .expect("list")
        .is_empty());

    let id = db::system::enqueue_discord_message(&pool, 4242, "raid detected")
        .await
        .expect("enqueue");
    let pending = db::system::list_pending_outbox(&pool, 10)
        .await
        .expect("list");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].id, id);
    assert_eq!(pending[0].channel_id, 4242);
    assert_eq!(pending[0].content, "raid detected");
    assert!(pending[0].sent_at.is_none());

    // Sent messages leave the pending list.
    db::system::mark_outbox_sent(&pool, id).await.expect("sent");
    assert!(db::system::list_pending_outbox(&pool, 10)
        .await
        .expect("list")
        .is_empty());

    // Prune removes sent rows older than the cutoff.
    sqlx::query("UPDATE discord_outbox SET sent_at = '2020-01-01T00:00:00Z' WHERE id = ?1")
        .bind(id)
        .execute(&pool)
        .await
        .expect("backdate");
    let removed = db::system::prune_outbox(&pool, "2026-01-01T00:00:00Z")
        .await
        .expect("prune");
    assert_eq!(removed, 1);
}
