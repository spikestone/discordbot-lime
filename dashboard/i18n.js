'use strict';

/* DE/EN UI strings for the dashboard.
 *
 * The bot's own message translations live in `crates/shared/src/i18n.rs`
 * (Rust side); the dashboard keeps its own table here so UI copy can be
 * tweaked without a Rust rebuild. Keys are flat strings. */

const I18N = {
  de: {
    // Navigation
    nav_overview: 'Übersicht',
    nav_servers: 'Server',
    nav_moderation: 'Moderation',
    nav_tickets: 'Tickets',
    nav_community: 'Community',
    nav_security: 'Sicherheit',
    nav_roles: 'Rollen & Benutzer',
    nav_system: 'System',

    // Login / session
    login_hint: 'Melde dich mit deinem Discord-Konto an, um das Dashboard zu nutzen.',
    login_button: 'Mit Discord anmelden',
    logout: 'Abmelden',
    owner: 'Inhaber',

    // Generic
    guild: 'Server',
    save: 'Speichern',
    create: 'Erstellen',
    add: 'Hinzufügen',
    remove: 'Entfernen',
    delete: 'Löschen',
    send: 'Senden',
    back: 'Zurück',
    loading: 'Laden…',
    no_data: 'Keine Daten',
    no_permission: 'Du hast keine Berechtigung für diesen Bereich.',
    no_guild: 'Kein Server ausgewählt — zuerst einen Server freischalten.',
    error: 'Fehler',
    saved: 'Gespeichert',
    actions: 'Aktionen',
    status: 'Status',
    enabled: 'Aktiv',
    disabled: 'Deaktiviert',
    pending: 'Ausstehend',
    maintenance: 'Wartung',
    language: 'Sprache',
    version: 'Version',
    time: 'Zeit',

    // Overview
    guilds: 'Server',
    open_tickets: 'Offene Tickets',
    lockdown_status: 'Lockdown',

    // Servers
    approve: 'Freischalten',
    disable: 'Deaktivieren',
    maintenance_toggle: 'Wartung umschalten',

    // Moderation
    mod_config_title: 'Konfiguration',
    antispam: 'Anti-Spam',
    antiraid: 'Anti-Raid',
    antispam_max_msgs: 'Max. Nachrichten',
    antispam_interval: 'Zeitfenster (s)',
    min_age: 'Min. Kontalter (Tage)',
    max_joins: 'Max. Beitritte/Std.',
    link_whitelist: 'Link-Whitelist (Domains, kommagetrennt)',
    autoaction: 'Auto-Aktion',
    rules_title: 'Automod-Regeln',
    rule_type: 'Typ',
    rule_words: 'Wörter (kommagetrennt)',
    rule_threshold: 'Schwelle',
    rule_window: 'Zeitfenster (s)',
    rule_action: 'Aktion',
    audit_title: 'Audit-Log',
    cases_title: 'Fälle & Verwarnungen',
    user_id: 'Benutzer-ID',
    look_up: 'Suchen',
    cases: 'Fälle',
    warns: 'Verwarnungen',
    reason: 'Grund',
    event: 'Ereignis',

    // Tickets
    filter_status: 'Status',
    all_statuses: 'Alle',
    st_open: 'Offen',
    st_claimed: 'In Bearbeitung',
    st_closed: 'Geschlossen',
    ticket: 'Ticket',
    subject: 'Betreff',
    priority: 'Priorität',
    rating: 'Bewertung',
    rating_comment: 'Bewertungskommentar',
    ticket_detail: 'Ticket-Detail',
    notes: 'Notizen',
    add_note: 'Interne Notiz…',
    set_status: 'Status setzen',
    close_ticket: 'Schließen',
    reopen_ticket: 'Wieder öffnen',
    stats_title: 'Statistiken',
    rated_tickets: 'Bewertete Tickets',
    average_rating: 'Ø Bewertung',
    escalations_title: 'Eskalationen',
    categories_title: 'Kategorien',
    category: 'Kategorie',

    // Community
    xp_title: 'XP-Konfiguration',
    xp_enabled: 'XP aktiv',
    xp_min: 'Min. XP',
    xp_max: 'Max. XP',
    xp_cooldown: 'Cooldown (s)',
    voice_xp: 'XP für Sprachchat',
    leaderboard_title: 'Rangliste',
    level: 'Stufe',
    xp: 'XP',
    modules_title: 'Module',
    module: 'Modul',

    // Security
    lockdown_title: 'Lockdown',
    lockdown_on: 'Server sperren',
    lockdown_off: 'Server entsperren',
    lockdown_reason: 'Grund (optional)',
    whitelist_title: 'Whitelist',
    whitelist_hint: 'Discord-Benutzer-ID',
    whitelist_empty: 'Keine Whitelist-Einträge.',
    events_title: 'Sicherheits-Ereignisse',

    // Roles & users
    roles_title: 'Dashboard-Rollen',
    role_name: 'Rollenname',
    permissions: 'Berechtigungen',
    scope_global: 'Global',
    scope_guild: 'Server',
    create_role_title: 'Rolle erstellen',
    users_title: 'Benutzer',
    assign_title: 'Rolle zuweisen / entfernen',
    assign_role: 'Zuweisen',
    unassign_role: 'Entfernen',
    assignments_title: 'Zuweisungen',
    role: 'Rolle',
    user: 'Benutzer',

    // System
    uptime_title: 'Uptime',
    uptime_since: 'Läuft seit',
    restarts: 'Restarts',
    metrics_title: 'Metriken',
    apikeys_title: 'API-Keys',
    apikey_name: 'Name',
    apikey_scopes: 'Scopes (kommagetrennt)',
    apikey_new_hint: 'Der Key wird nur einmal angezeigt.',
    revoke: 'Widerrufen',
    backup_title: 'Backups',
    backup_now: 'Backup jetzt erstellen',
    notifications_title: 'Benachrichtigungen',
    unread: 'Ungelesen',
  },

  en: {
    // Navigation
    nav_overview: 'Overview',
    nav_servers: 'Servers',
    nav_moderation: 'Moderation',
    nav_tickets: 'Tickets',
    nav_community: 'Community',
    nav_security: 'Security',
    nav_roles: 'Roles & Users',
    nav_system: 'System',

    // Login / session
    login_hint: 'Log in with your Discord account to use the dashboard.',
    login_button: 'Log in with Discord',
    logout: 'Log out',
    owner: 'Owner',

    // Generic
    guild: 'Server',
    save: 'Save',
    create: 'Create',
    add: 'Add',
    remove: 'Remove',
    delete: 'Delete',
    send: 'Send',
    back: 'Back',
    loading: 'Loading…',
    no_data: 'No data',
    no_permission: 'You do not have permission for this area.',
    no_guild: 'No server selected — approve a server first.',
    error: 'Error',
    saved: 'Saved',
    actions: 'Actions',
    status: 'Status',
    enabled: 'Enabled',
    disabled: 'Disabled',
    pending: 'Pending',
    maintenance: 'Maintenance',
    language: 'Language',
    version: 'Version',
    time: 'Time',

    // Overview
    guilds: 'Servers',
    open_tickets: 'Open tickets',
    lockdown_status: 'Lockdown',

    // Servers
    approve: 'Approve',
    disable: 'Disable',
    maintenance_toggle: 'Toggle maintenance',

    // Moderation
    mod_config_title: 'Configuration',
    antispam: 'Anti-spam',
    antiraid: 'Anti-raid',
    antispam_max_msgs: 'Max messages',
    antispam_interval: 'Window (s)',
    min_age: 'Min account age (days)',
    max_joins: 'Max joins/hour',
    link_whitelist: 'Link whitelist (domains, comma-separated)',
    autoaction: 'Auto action',
    rules_title: 'Auto-mod rules',
    rule_type: 'Type',
    rule_words: 'Words (comma-separated)',
    rule_threshold: 'Threshold',
    rule_window: 'Window (s)',
    rule_action: 'Action',
    audit_title: 'Audit log',
    cases_title: 'Cases & warnings',
    user_id: 'User ID',
    look_up: 'Look up',
    cases: 'Cases',
    warns: 'Warnings',
    reason: 'Reason',
    event: 'Event',

    // Tickets
    filter_status: 'Status',
    all_statuses: 'All',
    st_open: 'Open',
    st_claimed: 'Claimed',
    st_closed: 'Closed',
    ticket: 'Ticket',
    subject: 'Subject',
    priority: 'Priority',
    rating: 'Rating',
    rating_comment: 'Rating comment',
    ticket_detail: 'Ticket detail',
    notes: 'Notes',
    add_note: 'Internal note…',
    set_status: 'Set status',
    close_ticket: 'Close',
    reopen_ticket: 'Reopen',
    stats_title: 'Statistics',
    rated_tickets: 'Rated tickets',
    average_rating: 'Average rating',
    escalations_title: 'Escalations',
    categories_title: 'Categories',
    category: 'Category',

    // Community
    xp_title: 'XP configuration',
    xp_enabled: 'XP enabled',
    xp_min: 'Min XP',
    xp_max: 'Max XP',
    xp_cooldown: 'Cooldown (s)',
    voice_xp: 'Voice XP',
    leaderboard_title: 'Leaderboard',
    level: 'Level',
    xp: 'XP',
    modules_title: 'Modules',
    module: 'Module',

    // Security
    lockdown_title: 'Lockdown',
    lockdown_on: 'Lock server',
    lockdown_off: 'Unlock server',
    lockdown_reason: 'Reason (optional)',
    whitelist_title: 'Whitelist',
    whitelist_hint: 'Discord user ID',
    whitelist_empty: 'No whitelist entries.',
    events_title: 'Security events',

    // Roles & users
    roles_title: 'Dashboard roles',
    role_name: 'Role name',
    permissions: 'Permissions',
    scope_global: 'Global',
    scope_guild: 'Server',
    create_role_title: 'Create role',
    users_title: 'Users',
    assign_title: 'Assign / remove role',
    assign_role: 'Assign',
    unassign_role: 'Remove',
    assignments_title: 'Assignments',
    role: 'Role',
    user: 'User',

    // System
    uptime_title: 'Uptime',
    uptime_since: 'Up since',
    restarts: 'Restarts',
    metrics_title: 'Metrics',
    apikeys_title: 'API keys',
    apikey_name: 'Name',
    apikey_scopes: 'Scopes (comma-separated)',
    apikey_new_hint: 'The key is shown only once.',
    revoke: 'Revoke',
    backup_title: 'Backups',
    backup_now: 'Create backup now',
    notifications_title: 'Notifications',
    unread: 'Unread',
  },
};

// The 12 RBAC permission keys (mirrors `db::rbac::PERMISSIONS`).
const PERMISSION_KEYS = [
  'server.view', 'server.manage',
  'moderation.view', 'moderation.manage',
  'tickets.view', 'tickets.manage',
  'community.view', 'community.manage',
  'security.view', 'security.manage',
  'users.manage', 'system.manage',
];

let currentLang = localStorage.getItem('dlb_lang');
if (!Object.prototype.hasOwnProperty.call(I18N, currentLang)) {
  currentLang = (navigator.language || 'en').toLowerCase().startsWith('de') ? 'de' : 'en';
}

/** Translates a key for the active language (falls back to the key itself). */
function t(key) {
  const table = I18N[currentLang] || I18N.en;
  if (Object.prototype.hasOwnProperty.call(table, key)) return table[key];
  if (Object.prototype.hasOwnProperty.call(I18N.en, key)) return I18N.en[key];
  return key;
}

/** Switches language, persists the choice and re-renders static strings. */
function setLang(lang) {
  currentLang = Object.prototype.hasOwnProperty.call(I18N, lang) ? lang : 'en';
  localStorage.setItem('dlb_lang', currentLang);
  applyStaticI18n();
  if (typeof rerender === 'function') rerender();
}

/** Applies translations to all `[data-i18n]` elements. */
function applyStaticI18n() {
  document.documentElement.lang = currentLang;
  document.querySelectorAll('[data-i18n]').forEach((el) => {
    el.textContent = t(el.getAttribute('data-i18n'));
  });
  const toggle = document.getElementById('lang-toggle');
  if (toggle) toggle.textContent = currentLang === 'de' ? 'EN' : 'DE';
}