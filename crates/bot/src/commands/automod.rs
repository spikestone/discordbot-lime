//! Auto-moderation configuration command.
//!
//! Configures the `moderation_config` row that [`crate::events`] enforces:
//! rolling-window anti-spam (with a configurable action), anti-raid join
//! monitoring and the link whitelist.

use crate::{Context, Error};
use shared::error::AppError;

/// Allowed values for the `autoaction` column (see the `moderation_config`
/// CHECK constraint).
const ACTIONS: &[&str] = &["warn", "timeout", "kick", "ban", "none"];

fn guild_id(ctx: &Context<'_>) -> Result<i64, Error> {
    ctx.guild_id()
        .map(|g| i64::try_from(g.get()).unwrap_or(0))
        .ok_or_else(|| AppError::Forbidden("this command only works in servers".into()))
}

/// Shows or adjusts the auto-moderation settings for this guild.
///
/// Every option is optional; only the provided values are changed. Use
/// `/automod show` to inspect the current configuration.
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "ADMINISTRATOR",
    description_localized("de", "Auto-Moderation konfigurieren"),
    description_localized("en-US", "Configure auto-moderation")
)]
// Many optional slash options map 1:1 to command parameters; grouping them
// into a struct would obscure the per-option help text. Same rationale as the
// `#[allow(clippy::too_many_arguments)]` on the db config updaters.
#[allow(clippy::too_many_arguments)]
pub async fn automod(
    ctx: Context<'_>,
    #[description = "show | aktualisieren / update"] action: Option<String>,
    #[description = "Anti-Spam ein/an"] antispam_enabled: Option<bool>,
    #[description = "Max. Nachrichten im Fenster"] antispam_max_msgs: Option<i64>,
    #[description = "Zeitfenster in Sekunden"] antispam_interval_s: Option<i64>,
    #[description = "Anti-Raid ein/an"] antiraid_enabled: Option<bool>,
    #[description = "Mindest-Alter des Accounts in Tagen"] min_account_age_days: Option<i64>,
    #[description = "Max. Joins pro Stunde"] max_joins_per_hour: Option<i64>,
    #[description = "Erlaubte Domains, kommagetrennt / allowed domains, comma-separated"]
    link_whitelist: Option<String>,
    #[description = "Aktion: warn | timeout | kick | ban | none"] autoaction: Option<String>,
) -> Result<(), Error> {
    let gid = guild_id(&ctx)?;

    // Pure "show" mode: print the current configuration and stop.
    if action
        .as_deref()
        .is_some_and(|a| a.eq_ignore_ascii_case("show"))
    {
        let cfg = db::moderation::get_config(&ctx.data().pool, gid).await?;
        let allowed: Vec<String> = serde_json::from_str(&cfg.link_whitelist).unwrap_or_default();
        let text = format!(
            "**Auto-Moderation**\n\\\n- Anti-Spam: {} ({} Nachrichten / {}s)\n\\\n- Anti-Raid: {} (Mindest-Alter: {} Tage, max. {} Joins/h)\n\\\n- Link-Whitelist: {}\n\\\n- Auto-Aktion: {}",
            if cfg.antispam_enabled == 1 { "an" } else { "aus" },
            cfg.antispam_max_msgs,
            cfg.antispam_interval_s,
            if cfg.antiraid_enabled == 1 { "an" } else { "aus" },
            cfg.min_account_age_days,
            cfg.max_joins_per_hour,
            if allowed.is_empty() {
                "— (deaktiviert)".to_string()
            } else {
                allowed.join(", ")
            },
            cfg.autoaction,
        );
        ctx.say(text)
            .await
            .map_err(|e| AppError::subsystem("bot-automod-show", e))?;
        return Ok(());
    }

    // Validate the numeric options before touching the database.
    if antispam_max_msgs.is_some_and(|v| v < 1) {
        return Err(AppError::Config("antispam_max_msgs must be >= 1".into()));
    }
    if antispam_interval_s.is_some_and(|v| v < 1) {
        return Err(AppError::Config("antispam_interval_s must be >= 1".into()));
    }
    if min_account_age_days.is_some_and(|v| v < 0) {
        return Err(AppError::Config("min_account_age_days must be >= 0".into()));
    }
    if max_joins_per_hour.is_some_and(|v| v < 0) {
        return Err(AppError::Config("max_joins_per_hour must be >= 0".into()));
    }
    if let Some(act) = autoaction.as_deref() {
        if !ACTIONS.contains(&act.to_ascii_lowercase().as_str()) {
            return Err(AppError::Config(format!(
                "unknown autoaction '{act}' (use {})",
                ACTIONS.join(", ")
            )));
        }
    }

    // Convert the comma-separated domain list into the JSON array the event
    // handler expects (`serde_json::from_str::<Vec<String>>`).
    let whitelist_json = link_whitelist.as_deref().map(|raw| {
        let domains: Vec<String> = raw
            .split(',')
            .map(|d| {
                d.trim()
                    .trim_start_matches("https://")
                    .trim_start_matches("http://")
                    .to_lowercase()
            })
            .filter(|d| !d.is_empty())
            .collect();
        serde_json::to_string(&domains).unwrap_or_else(|_| "[]".to_string())
    });

    // `update_config` expects `Option<&str>`; lowercase the action first so the
    // stored value always matches the DB CHECK constraint.
    let autoaction_lc = autoaction.as_deref().map(str::to_ascii_lowercase);

    db::moderation::update_config(
        &ctx.data().pool,
        gid,
        antispam_enabled,
        antispam_max_msgs,
        antispam_interval_s,
        antiraid_enabled,
        min_account_age_days,
        max_joins_per_hour,
        whitelist_json.as_deref(),
        autoaction_lc.as_deref(),
    )
    .await?;

    ctx.say("Auto-Moderation aktualisiert. Mit `/automod show` kannst du das Ergebnis prüfen.")
        .await
        .map_err(|e| AppError::subsystem("bot-automod-update", e))?;
    Ok(())
}
