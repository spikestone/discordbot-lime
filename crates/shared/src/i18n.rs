//! Minimal DE/EN localization for bot-facing messages.
//!
//! A static dictionary keeps the bot crate free of external i18n tooling.
//! Placeholders use the `%name%` syntax and are substituted via [`t_with`].
//! Unknown languages fall back to English; unknown keys render the key itself
//! so a missing translation is visible instead of silently blank.

/// Translation table: `(key, german, english)`.
const MESSAGES: &[(&str, &str, &str)] = &[
    (
        "welcome_default",
        "Willkommen %user% auf **%server%**! (%member_count% Mitglieder)",
        "Welcome %user% to **%server%**! (%member_count% members)",
    ),
    (
        "ticket_welcome",
        "Willkommen <@%user%>! Ein Support-Team-Mitglied meldet sich so schnell wie möglich. Beschreibe dein Anliegen bitte so detailliert wie möglich.",
        "Welcome <@%user%>! A support team member will respond as soon as possible. Please describe your issue as detailed as possible.",
    ),
    (
        "ticket_missing",
        "Dieses Ticket ist nicht (mehr) vorhanden.",
        "This ticket no longer exists.",
    ),
    (
        "ticket_claimed_by_other",
        "Wird bereits von <@%user%> betreut.",
        "Already being handled by <@%user%>.",
    ),
    (
        "ticket_claim_done",
        "Du hast das Ticket übernommen.",
        "You have claimed this ticket.",
    ),
    (
        "ticket_closing",
        "🔒 Ticket wird geschlossen…",
        "🔒 Closing ticket…",
    ),
    ("ticket_claim_label", "Übernehmen", "Claim"),
    ("ticket_close_label", "Schließen", "Close"),
    (
        "ticket_created",
        "Dein Ticket wurde erstellt: <#%channel%>.",
        "Your ticket was created: <#%channel%>.",
    ),
    (
        "ticket_exists",
        "Du hast bereits ein offenes Ticket: <#%channel%>.",
        "You already have an open ticket: <#%channel%>.",
    ),
    ("ticket_unavailable", "Diese Ticket-Kategorie ist nicht mehr verfügbar.", "This ticket category is no longer available."),
    ("ticket_wrong_ticket", "Dieser Button gehört zu einem anderen Ticket.", "This button belongs to a different ticket."),
    ("ticket_no_permission", "Nur der Ersteller oder berechtigte Team-Mitglieder dürfen das.", "Only the creator or authorized team members may do that."),
    ("ticket_already_closed", "Dieses Ticket ist bereits geschlossen.", "This ticket is already closed."),
    ("ticket_claimed", "🙋 Ticket von <@%user%> übernommen.", "🙋 Ticket claimed by <@%user%>."),
    ("ticket_closed", "Ticket wurde geschlossen.", "Ticket has been closed."),
    (
        "rolepanel_title",
        "Reagiere mit den Rollen unten",
        "Pick your roles below",
    ),
    (
        "rolepanel_description",
        "Wähle deine Rollen im Menü — erneut auswählen hebt die Rolle wieder auf.",
        "Select roles from the menu — selecting again removes the role.",
    ),
    ("rolepanel_placeholder", "Rollen wählen…", "Choose roles…"),
    (
        "rolepanel_setup_done",
        "Rollen-Panel veröffentlicht mit %count% Rollen.",
        "Role panel published with %count% roles.",
    ),
    (
        "rolepanel_added",
        "Rolle hinzugefügt: %role%.",
        "Role added: %role%.",
    ),
    (
        "rolepanel_removed",
        "Rolle entfernt: %role%.",
        "Role removed: %role%.",
    ),
    (
        "rolepanel_summary",
        "%added% Rolle(n) hinzugefügt, %removed% entfernt.",
        "%added% role(s) added, %removed% removed.",
    ),
    (
        "auto_lockdown_notice",
        "🚨 **Auto-Lockdown aktiviert:** %joins% Beitreten in der letzten Stunde, \
         %ratio% davon junge Accounts. Server ist bis zur manuelle Freigabe gesperrt.",
        "🚨 **Auto-lockdown engaged:** %joins% joins in the last hour, \
         %ratio% of them young accounts. Server is locked until manual review.",
    ),
    (
        "raid_notice",
        "⚠️ Raid-Verdacht: %joins% Beitritte in der letzten Stunde.",
        "⚠️ Raid suspected: %joins% joins in the last hour.",
    ),
    (
        "phishing_detected",
        "🎣 Phishing-Verdacht: `%host%` (%kind%) — Nachricht wurde gelöscht.",
        "🎣 Phishing suspected: `%host%` (%kind%) — message was deleted.",
    ),
];

/// Maps any locale string to the supported language code (`"de"` or `"en"`).
#[must_use]
pub fn normalize(language: &str) -> &'static str {
    if language.to_ascii_lowercase().starts_with("de") {
        "de"
    } else {
        "en"
    }
}

/// Returns the translation for `key`; unknown keys render as the key itself.
#[must_use]
pub fn t(language: &str, key: &str) -> String {
    let lang = normalize(language);
    MESSAGES
        .iter()
        .find(|(k, _, _)| *k == key)
        .map(|(_, de, en)| if lang == "de" { *de } else { *en })
        .map(str::to_string)
        .unwrap_or_else(|| key.to_string())
}

/// Returns the translation with `%name%` placeholders replaced by `args`.
#[must_use]
pub fn t_with(language: &str, key: &str, args: &[(&str, &str)]) -> String {
    let mut text = t(language, key);
    for (name, value) in args {
        text = text.replace(&format!("%{name}%"), value);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn german_and_english_variants() {
        assert!(t("de", "ticket_closed").contains("geschlossen"));
        assert!(t("en", "ticket_closed").contains("closed"));
    }

    #[test]
    fn unknown_language_falls_back_to_english() {
        assert_eq!(t("fr", "ticket_closed"), t("en", "ticket_closed"));
        assert_eq!(normalize("de-DE"), "de");
        assert_eq!(normalize("en-US"), "en");
        assert_eq!(normalize("xx"), "en");
    }

    #[test]
    fn unknown_key_renders_as_key() {
        assert_eq!(t("de", "does_not_exist"), "does_not_exist");
    }

    #[test]
    fn substitution_replaces_all_placeholders() {
        let text = t_with(
            "en",
            "rolepanel_summary",
            &[("added", "2"), ("removed", "1")],
        );
        assert_eq!(text, "2 role(s) added, 1 removed.");
        assert!(!text.contains('%'));
    }
}
