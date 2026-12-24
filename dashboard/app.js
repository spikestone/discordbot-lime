'use strict';

/* discordbot-lime dashboard SPA — vanilla JS, no build step.
 *
 * Talks to the /api/v1/* REST endpoints; the `dlb_session` cookie (set by
 * Discord OAuth2) does the authentication. Page visibility is driven by the
 * server's RBAC: `/auth/permissions` reports the effective permission keys
 * for the selected guild, bot owners bypass everything. */

const state = {
  me: null,         // /auth/me payload (user + guild list)
  guild: null,      // selected guild id
  perms: [],        // effective permission keys in the selected guild
  ticketFilter: '', // tickets page status filter
};

/* ---------- tiny helpers ---------- */

const $ = (sel) => document.querySelector(sel);

/** HTML-escapes a value for safe interpolation into template strings. */
function esc(value) {
  return String(value ?? '').replace(/[&<>"']/g, (c) => ({
    '&': '&amp;',
    '<': '&lt;',
    '>': '&gt;',
    '"': '&quot;',
    "'": '&#39;',
  })[c]);
}

let toastTimer = 0;

/** Shows a transient message at the bottom right. */
function toast(message, isError = false) {
  const el = $('#toast');
  el.textContent = message;
  el.classList.toggle('error', isError);
  el.classList.remove('hidden');
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => el.classList.add('hidden'), 4000);
}

/** Fetches an API path; throws `Error('unauthorized')` on 401. */
async function api(path, options = {}) {
  const res = await fetch('/api/v1' + path, {
    credentials: 'same-origin',
    ...options,
    headers: { 'Content-Type': 'application/json', ...(options.headers || {}) },
  });
  if (res.status === 401) {
    showLogin();
    throw new Error('unauthorized');
  }
  if (!res.ok) {
    let message = res.statusText;
    try {
      const body = await res.json();
      if (body && body.error) message = body.error;
    } catch (_) {
      /* body was not JSON — keep statusText */
    }
    throw new Error(message);
  }
  if (res.status === 204) return null;
  return res.json();
}

/* ---------- session ---------- */

function showLogin() {
  $('#login-screen').classList.remove('hidden');
  $('#app').classList.add('hidden');
  applyStaticI18n();
}

function renderUserInfo() {
  const ownerBadge = state.me.is_bot_owner
    ? ` <span class="badge ok">${esc(t('owner'))}</span>`
    : '';
  $('#user-info').innerHTML = `${esc(state.me.username)}${ownerBadge}`;
}

/** Boots the app: fetches the session, then shows the shell or the login. */
async function boot() {
  applyStaticI18n();
  try {
    state.me = await api('/auth/me');
  } catch (err) {
    if (err.message !== 'unauthorized') toast(`${t('error')}: ${err.message}`, true);
    showLogin();
    return;
  }
  $('#login-screen').classList.add('hidden');
  $('#app').classList.remove('hidden');
  renderUserInfo();
  renderGuildSelect();
  await route();
}

/* ---------- guild selector & permissions ---------- */

/** Guilds the current user may pick (owners see pending ones too). */
function visibleGuilds() {
  const guilds = (state.me && state.me.guilds) || [];
  return state.me.is_bot_owner ? guilds : guilds.filter((g) => g.enabled);
}

function renderGuildSelect() {
  const select = $('#guild-select');
  const guilds = visibleGuilds();
  select.innerHTML = guilds
    .map(
      (g) =>
        `<option value="${g.guild_id}">${esc(g.guild_id)}${
          g.enabled ? '' : ` (${esc(t('pending'))})`
        }${g.maintenance_mode ? ' ⚙' : ''}</option>`,
    )
    .join('');
  // Guild ids are snowflakes: keep them as strings (Number() would lose precision).
  const saved = localStorage.getItem('dlb_guild');
  if (guilds.some((g) => String(g.guild_id) === String(state.guild))) {
    select.value = String(state.guild);
  } else if (saved !== null && guilds.some((g) => String(g.guild_id) === saved)) {
    state.guild = saved;
    select.value = saved;
  } else if (guilds.length > 0) {
    state.guild = String(guilds[0].guild_id);
    select.value = state.guild;
  } else {
    state.guild = null;
  }
  select.disabled = guilds.length === 0;
}

/** Loads the effective permissions for the selected guild. */
async function loadPermissions() {
  if (!state.guild) {
    state.perms = [];
    return;
  }
  try {
    const body = await api(`/auth/permissions?guild_id=${state.guild}`);
    state.perms = body.permissions || [];
  } catch (err) {
    if (err.message !== 'unauthorized') state.perms = [];
  }
}

/** Permission check mirroring the server side (bot owners bypass). */
function can(perm) {
  return state.me.is_bot_owner || state.perms.includes(perm);
}

function noGuildCard() {
  return `<div class="card"><p class="muted">${esc(t('no_guild'))}</p></div>`;
}

/* ---------- routing ---------- */

const pages = {
  overview: { perm: null, owner: false, render: renderOverview },
  servers: { perm: null, owner: false, render: renderServers },
  moderation: { perm: 'moderation.view', owner: false, render: renderModeration },
  tickets: { perm: 'tickets.view', owner: false, render: renderTickets },
  community: { perm: 'community.view', owner: false, render: renderCommunity },
  security: { perm: 'security.view', owner: false, render: renderSecurity },
  roles: { perm: null, owner: false, render: renderRoles },
  system: { perm: null, owner: true, render: renderSystem },
};

/** Resolves the hash into `{page, ticketId?}`. */
function currentPage() {
  const hash = decodeURIComponent(location.hash.replace(/^#/, ''));
  if (hash.startsWith('ticket/')) {
    const id = Number(hash.slice('ticket/'.length));
    if (Number.isInteger(id) && id > 0) return { page: 'tickets', ticketId: id };
  }
  return { page: Object.prototype.hasOwnProperty.call(pages, hash) ? hash : 'overview' };
}

/** Renders the active page into `#content`. */
async function route() {
  const { page, ticketId } = currentPage();

  // Permissions first so nav gating below doesn't flash.
  await loadPermissions();
  document.querySelectorAll('#nav a').forEach((a) => {
    const p = pages[a.getAttribute('data-page')];
    if (!p) return;
    const blocked = p.owner ? !state.me.is_bot_owner : p.perm ? !can(p.perm) : false;
    a.classList.toggle('hidden', blocked);
    a.classList.toggle('active', a.getAttribute('data-page') === page);
  });

  $('#page-title').textContent = t(`nav_${page}`);
  const content = $('#content');
  content.innerHTML = `<p class="muted">${esc(t('loading'))}</p>`;
  try {
    if (page === 'system') {
      await renderSystem(content);
      return;
    }
    if (!state.guild) {
      content.innerHTML = noGuildCard();
      return;
    }
    await pages[page].render(content, ticketId);
  } catch (err) {
    if (err.message === 'unauthorized') return;
    content.innerHTML = `<div class="card error-card">${esc(t('error'))}: ${esc(err.message)}</div>`;
  }
}

/** Re-renders the current page (called after a language switch). */
function rerender() {
  route();
}

/* ---------- overview ---------- */

async function renderOverview(content) {
  const health = await api('/health').catch(() => null);
  const guilds = visibleGuilds();
  let openTickets = null;
  if (can('tickets.view') && state.guild) {
    try {
      const body = await api(`/tickets?guild_id=${state.guild}&status=open`);
      openTickets = (body.tickets || []).length;
    } catch (_) {
      /* ignore */
    }
  }
  let lockdown = null;
  if (can('security.view') && state.guild) {
    try {
      const body = await api(`/security/status?guild_id=${state.guild}`);
      lockdown = body.locked;
    } catch (_) {
      /* ignore */
    }
  }
  const lockdownText = lockdown === null ? '–' : lockdown ? '🔒' : '🔓';
  content.innerHTML = `
    <div class="cards">
      <div class="card"><h3>${esc(t('version'))}</h3><p class="big">${esc(health ? health.version : '–')}</p></div>
      <div class="card"><h3>${esc(t('guilds'))}</h3><p class="big">${guilds.length}</p></div>
      <div class="card"><h3>${esc(t('open_tickets'))}</h3><p class="big">${openTickets === null ? '–' : openTickets}</p></div>
      <div class="card"><h3>${esc(t('lockdown_status'))}</h3><p class="big">${lockdownText}</p></div>
    </div>
    <div class="card">
      <h3>${esc(t('nav_servers'))}</h3>
      ${guilds.length === 0 ? `<p class="muted">${esc(t('no_data'))}</p>` : `
      <div class="table-scroll"><table>
        <thead><tr><th>${esc(t('guild'))}</th><th>${esc(t('status'))}</th><th>${esc(t('language'))}</th></tr></thead>
        <tbody>${guilds.map((g) => `
          <tr>
            <td>${esc(g.guild_id)}</td>
            <td>${guildBadges(g)}</td>
            <td>${esc(g.language)}</td>
          </tr>`).join('')}
        </tbody>
      </table></div>`}
    </div>`;
}

/* ---------- servers ---------- */

function guildBadges(g) {
  const badges = [];
  if (g.enabled) badges.push(`<span class="badge ok">${esc(t('enabled'))}</span>`);
  else badges.push(`<span class="badge warn">${esc(t('pending'))}</span>`);
  if (g.maintenance_mode) badges.push(`<span class="badge warn">${esc(t('maintenance'))}</span>`);
  return badges.join(' ');
}

function serverActionButtons(g) {
  const btns = [];
  if (state.me.is_bot_owner && !g.enabled) {
    btns.push(`<button class="btn btn-sm btn-primary" data-action="approve" data-guild="${g.guild_id}">${esc(t('approve'))}</button>`);
  }
  if (state.me.is_bot_owner && g.enabled) {
    btns.push(`<button class="btn btn-sm btn-danger" data-action="disable" data-guild="${g.guild_id}">${esc(t('disable'))}</button>`);
  }
  if (can('server.manage')) {
    btns.push(`<button class="btn btn-sm" data-action="maintenance" data-guild="${g.guild_id}">${esc(t('maintenance_toggle'))}</button>`);
  }
  return btns.join(' ') || '–';
}

function bindServerActions(scope) {
  scope.querySelectorAll('button[data-action]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      const guild = btn.getAttribute('data-guild');
      try {
        await api(`/servers/${btn.getAttribute('data-action')}?guild_id=${guild}`, { method: 'POST' });
        toast(t('saved'));
        renderGuildSelect();
        await route();
      } catch (err) {
        if (err.message !== 'unauthorized') toast(`${t('error')}: ${err.message}`, true);
      }
    });
  });
}

async function renderServers(content) {
  const body = await api('/servers');
  const all = body.servers || [];
  const guilds = state.me.is_bot_owner ? all : all.filter((g) => g.enabled);
  content.innerHTML = `
    <div class="card">
      ${guilds.length === 0 ? `<p class="muted">${esc(t('no_data'))}</p>` : `
      <div class="table-scroll"><table>
        <thead><tr>
          <th>ID</th><th>${esc(t('status'))}</th><th>${esc(t('language'))}</th><th>${esc(t('actions'))}</th>
        </tr></thead>
        <tbody>${guilds.map((g) => `
          <tr>
            <td>${esc(g.guild_id)}</td>
            <td>${guildBadges(g)}</td>
            <td>${esc(g.language)}</td>
            <td>${serverActionButtons(g)}</td>
          </tr>`).join('')}
        </tbody>
      </table></div>`}
    </div>`;
  bindServerActions(content);
}

/* ---------- moderation ---------- */

function parseWhitelist(raw) {
  try {
    const parsed = JSON.parse(raw || '[]');
    return Array.isArray(parsed) ? parsed.join(', ') : '';
  } catch (_) {
    return raw || '';
  }
}

async function renderModeration(content) {
  const gid = state.guild;
  const [cfg, rules, log] = await Promise.all([
    api(`/moderation/config?guild_id=${gid}`),
    api(`/moderation/rules?guild_id=${gid}`),
    api(`/moderation/log?guild_id=${gid}`),
  ]);
  const canManage = can('moderation.manage');
  const dis = canManage ? '' : 'disabled';
  const actions = ['warn', 'timeout', 'kick', 'ban', 'none'];

  content.innerHTML = `
    <div class="card">
      <h3>${esc(t('mod_config_title'))}</h3>
      <form id="mod-config-form" class="form-grid">
        <label><input type="checkbox" name="antispam_enabled" ${cfg.antispam_enabled ? 'checked' : ''} ${dis}> ${esc(t('antispam'))}</label>
        <label>${esc(t('antispam_max_msgs'))} <input type="number" name="antispam_max_msgs" value="${cfg.antispam_max_msgs ?? 5}" ${dis}></label>
        <label>${esc(t('antispam_interval'))} <input type="number" name="antispam_interval_s" value="${cfg.antispam_interval_s ?? 5}" ${dis}></label>
        <label><input type="checkbox" name="antiraid_enabled" ${cfg.antiraid_enabled ? 'checked' : ''} ${dis}> ${esc(t('antiraid'))}</label>
        <label>${esc(t('min_age'))} <input type="number" name="min_account_age_days" value="${cfg.min_account_age_days ?? 0}" ${dis}></label>
        <label>${esc(t('max_joins'))} <input type="number" name="max_joins_per_hour" value="${cfg.max_joins_per_hour ?? 10}" ${dis}></label>
        <label>${esc(t('autoaction'))}
          <select name="autoaction" ${dis}>
            ${actions.map((a) => `<option value="${a}" ${cfg.autoaction === a ? 'selected' : ''}>${a}</option>`).join('')}
          </select>
        </label>
        <label class="full">${esc(t('link_whitelist'))} <input type="text" name="link_whitelist" value="${esc(parseWhitelist(cfg.link_whitelist))}" ${dis}></label>
        ${canManage ? `<div class="full"><button class="btn btn-primary" type="submit">${esc(t('save'))}</button></div>` : ''}
      </form>
    </div>

    <div class="card">
      <h3>${esc(t('rules_title'))}</h3>
      ${canManage ? `
      <form id="rule-form" class="form-grid">
        <label>${esc(t('rule_type'))}
          <select name="rule_type" id="rule-type">
            <option value="word">word</option>
            <option value="invite">invite</option>
            <option value="raid">raid</option>
          </select>
        </label>
        <label id="rule-words-label">${esc(t('rule_words'))} <input type="text" name="words"></label>
        <label>${esc(t('rule_threshold'))} <input type="number" name="threshold" value="1" min="1"></label>
        <label>${esc(t('rule_window'))} <input type="number" name="window_s" value="60" min="1"></label>
        <label>${esc(t('rule_action'))}
          <select name="action">${actions.map((a) => `<option value="${a}">${a}</option>`).join('')}</select>
        </label>
        <div><button class="btn btn-primary" type="submit">${esc(t('create'))}</button></div>
      </form>` : ''}
      <div class="table-scroll"><table>
        <thead><tr>
          <th>ID</th><th>${esc(t('rule_type'))}</th><th>${esc(t('rule_threshold'))}</th><th>${esc(t('rule_window'))}</th><th>${esc(t('rule_action'))}</th><th>${esc(t('status'))}</th><th></th>
        </tr></thead>
        <tbody>${(rules.rules || []).map((r) => `
          <tr>
            <td>${esc(r.id)}</td>
            <td>${esc(r.rule_type)}</td>
            <td>${esc(r.threshold)}</td>
            <td>${esc(r.window_s)}</td>
            <td>${esc(r.action)}</td>
            <td>${r.enabled ? `<span class="badge ok">${esc(t('enabled'))}</span>` : `<span class="badge">${esc(t('disabled'))}</span>`}</td>
            <td>${canManage ? `<button class="btn btn-sm btn-danger" data-rule-delete="${r.id}">${esc(t('delete'))}</button>` : ''}</td>
          </tr>`).join('')}
        </tbody>
      </table></div>
    </div>

    <div class="card">
      <h3>${esc(t('cases_title'))}</h3>
      <form id="case-form" class="row">
        <label>${esc(t('user_id'))} <input type="number" name="user_id" required></label>
        <button class="btn" type="submit">${esc(t('look_up'))}</button>
      </form>
      <div id="case-results"></div>
    </div>

    <div class="card">
      <h3>${esc(t('audit_title'))}</h3>
      <div class="table-scroll"><table>
        <thead><tr><th>${esc(t('time'))}</th><th>${esc(t('event'))}</th><th>Details</th></tr></thead>
        <tbody>${(log.entries || []).map((e) => `
          <tr>
            <td>${esc(e.created_at)}</td>
            <td>${esc(e.event_type)}</td>
            <td><pre class="json">${esc(JSON.stringify(e.details))}</pre></td>
          </tr>`).join('')}
        </tbody>
      </table></div>
    </div>`;

  bindModerationForms();
}

function bindModerationForms() {
  const gid = state.guild;

  const configForm = $('#mod-config-form');
  if (configForm) {
    configForm.addEventListener('submit', async (ev) => {
      ev.preventDefault();
      const f = ev.target;
      const domains = f.link_whitelist.value
        .split(',')
        .map((s) => s.trim())
        .filter(Boolean);
      try {
        await api('/moderation/config', {
          method: 'PUT',
          body: JSON.stringify({
            guild_id: gid,
            antispam_enabled: f.antispam_enabled.checked,
            antispam_max_msgs: Number(f.antispam_max_msgs.value),
            antispam_interval_s: Number(f.antispam_interval_s.value),
            antiraid_enabled: f.antiraid_enabled.checked,
            min_account_age_days: Number(f.min_account_age_days.value),
            max_joins_per_hour: Number(f.max_joins_per_hour.value),
            link_whitelist: JSON.stringify(domains),
            autoaction: f.autoaction.value,
          }),
        });
        toast(t('saved'));
        await route();
      } catch (err) {
        if (err.message !== 'unauthorized') toast(`${t('error')}: ${err.message}`, true);
      }
    });
  }

  const ruleForm = $('#rule-form');
  if (ruleForm) {
    const typeSelect = $('#rule-type');
    const wordsLabel = $('#rule-words-label');
    typeSelect.addEventListener('change', () => {
      wordsLabel.classList.toggle('hidden', typeSelect.value !== 'word');
    });
    ruleForm.addEventListener('submit', async (ev) => {
      ev.preventDefault();
      const f = ev.target;
      const words = f.words.value.split(',').map((s) => s.trim()).filter(Boolean);
      if (typeSelect.value === 'word' && words.length === 0) {
        toast(`${t('error')}: ${t('rule_words')}`, true);
        return;
      }
      try {
        await api('/moderation/rules', {
          method: 'POST',
          body: JSON.stringify({
            guild_id: gid,
            rule_type: typeSelect.value,
            threshold: Number(f.threshold.value),
            window_s: Number(f.window_s.value),
            action: f.action.value,
            words,
          }),
        });
        toast(t('saved'));
        await route();
      } catch (err) {
        if (err.message !== 'unauthorized') toast(`${t('error')}: ${err.message}`, true);
      }
    });
  }

  document.querySelectorAll('button[data-rule-delete]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      try {
        await api(`/moderation/rules?guild_id=${gid}&rule_id=${btn.getAttribute('data-rule-delete')}`, { method: 'DELETE' });
        toast(t('saved'));
        await route();
      } catch (err) {
        if (err.message !== 'unauthorized') toast(`${t('error')}: ${err.message}`, true);
      }
    });
  });

  const caseForm = $('#case-form');
  if (caseForm) {
    caseForm.addEventListener('submit', async (ev) => {
      ev.preventDefault();
      const userId = ev.target.user_id.value;
      const out = $('#case-results');
      out.innerHTML = `<p class="muted">${esc(t('loading'))}</p>`;
      try {
        const [cases, warns] = await Promise.all([
          api(`/moderation/cases?guild_id=${gid}&user_id=${userId}`),
          api(`/moderation/warns?guild_id=${gid}&user_id=${userId}`),
        ]);
        out.innerHTML = `
          <h4>${esc(t('cases'))}</h4>
          <div class="table-scroll"><table>
            <thead><tr><th>ID</th><th>${esc(t('rule_type'))}</th><th>${esc(t('reason'))}</th><th>${esc(t('status'))}</th><th>${esc(t('time'))}</th></tr></thead>
            <tbody>${(cases.cases || []).map((c) => `
              <tr>
                <td>${esc(c.id)}</td>
                <td>${esc(c.case_type)}</td>
                <td>${esc(c.reason ?? '')}</td>
                <td>${c.active ? `<span class="badge warn">${esc(t('enabled'))}</span>` : `<span class="badge">${esc(t('disabled'))}</span>`}</td>
                <td>${esc(c.created_at)}</td>
              </tr>`).join('')}
            </tbody>
          </table></div>
          <h4>${esc(t('warns'))}</h4>
          <div class="table-scroll"><table>
            <thead><tr><th>ID</th><th>${esc(t('reason'))}</th><th>${esc(t('time'))}</th></tr></thead>
            <tbody>${(warns.warns || []).map((w) => `
              <tr><td>${esc(w.id)}</td><td>${esc(w.reason ?? '')}</td><td>${esc(w.created_at)}</td></tr>`).join('')}
            </tbody>
          </table></div>`;
      } catch (err) {
        if (err.message !== 'unauthorized') out.innerHTML = `<p class="error-card">${esc(err.message)}</p>`;
      }
    });
  }
}

/* ---------- tickets ---------- */

const TICKET_STATUS_KEYS = { open: 'st_open', claimed: 'st_claimed', closed: 'st_closed' };

async function renderTickets(content, ticketId) {
  const gid = state.guild;
  if (ticketId) {
    await renderTicketDetail(content, ticketId);
    return;
  }
  const [list, stats, escalations, categories] = await Promise.all([
    api(`/tickets?guild_id=${gid}`),
    api(`/tickets/stats?guild_id=${gid}`).catch(() => null),
    api(`/tickets/escalations?guild_id=${gid}`).catch(() => null),
    api(`/tickets/categories?guild_id=${gid}`).catch(() => null),
  ]);
  const filter = state.ticketFilter;
  const tickets = (list.tickets || []).filter((tk) => !filter || tk.status === filter);

  content.innerHTML = `
    <div class="card">
      <div class="row">
        <label>${esc(t('filter_status'))}
          <select id="ticket-filter">
            <option value="" ${!filter ? 'selected' : ''}>${esc(t('all_statuses'))}</option>
            <option value="open" ${filter === 'open' ? 'selected' : ''}>${esc(t('st_open'))}</option>
            <option value="claimed" ${filter === 'claimed' ? 'selected' : ''}>${esc(t('st_claimed'))}</option>
            <option value="closed" ${filter === 'closed' ? 'selected' : ''}>${esc(t('st_closed'))}</option>
          </select>
        </label>
      </div>
      <div class="table-scroll"><table>
        <thead><tr>
          <th>ID</th><th>${esc(t('subject'))}</th><th>${esc(t('user'))}</th><th>${esc(t('priority'))}</th><th>${esc(t('status'))}</th><th>${esc(t('time'))}</th>
        </tr></thead>
        <tbody>${tickets.map((tk) => `
          <tr>
            <td><a href="#ticket/${tk.id}">${esc(tk.id)}</a></td>
            <td>${esc(tk.subject)}</td>
            <td>${esc(tk.creator_id)}</td>
            <td>${esc(tk.priority)}</td>
            <td>${esc(t(TICKET_STATUS_KEYS[tk.status] || tk.status))}</td>
            <td>${esc(tk.created_at)}</td>
          </tr>`).join('')}
        </tbody>
      </table></div>
    </div>
    ${stats ? `
    <div class="cards">
      <div class="card"><h3>${esc(t('rated_tickets'))}</h3><p class="big">${stats.rated_tickets ?? 0}</p></div>
      <div class="card"><h3>${esc(t('average_rating'))}</h3><p class="big">${stats.average_rating ?? 0}</p></div>
    </div>` : ''}
    ${escalations ? `
    <div class="card">
      <h3>${esc(t('escalations_title'))}</h3>
      <div class="table-scroll"><table>
        <thead><tr><th>${esc(t('ticket'))}</th><th>${esc(t('reason'))}</th><th>${esc(t('time'))}</th></tr></thead>
        <tbody>${(escalations.escalations || []).map((e) => `
          <tr><td>${esc(e.ticket_id)}</td><td>${esc(e.reason ?? '')}</td><td>${esc(e.created_at)}</td></tr>`).join('')}
        </tbody>
      </table></div>
    </div>` : ''}
    ${categories ? `
    <div class="card">
      <h3>${esc(t('categories_title'))}</h3>
      <div class="table-scroll"><table>
        <thead><tr><th>ID</th><th>${esc(t('category'))}</th></tr></thead>
        <tbody>${(categories.categories || []).map((c) => `
          <tr><td>${esc(c.id)}</td><td>${esc(c.name)}</td></tr>`).join('')}
        </tbody>
      </table></div>
    </div>` : ''}`;

  const filterSelect = $('#ticket-filter');
  if (filterSelect) {
    filterSelect.addEventListener('change', async () => {
      state.ticketFilter = filterSelect.value;
      await route();
    });
  }
}

async function renderTicketDetail(content, ticketId) {
  const body = await api(`/tickets/detail?ticket_id=${ticketId}`);
  const tk = body.ticket || body;
  const notes = body.notes || [];
  const canManage = can('tickets.manage');
  const statusOptions = ['open', 'claimed', 'closed'];

  content.innerHTML = `
    <div class="card">
      <div class="row">
        <a href="#tickets" class="btn btn-sm">${esc(t('back'))}</a>
        <h3>${esc(t('ticket'))} #${esc(tk.id)}: ${esc(tk.subject)}</h3>
      </div>
      <dl class="dl">
        <dt>${esc(t('status'))}</dt><dd>${esc(t(TICKET_STATUS_KEYS[tk.status] || tk.status))}</dd>
        <dt>${esc(t('user'))}</dt><dd>${esc(tk.creator_id)}</dd>
        <dt>${esc(t('priority'))}</dt><dd>${esc(tk.priority)}</dd>
        <dt>${esc(t('rating'))}</dt><dd>${esc(tk.rating ?? '')}</dd>
        ${tk.rating_comment ? `<dt>${esc(t('rating_comment'))}</dt><dd>${esc(tk.rating_comment)}</dd>` : ''}
        <dt>${esc(t('time'))}</dt><dd>${esc(tk.created_at)}</dd>
      </dl>
      ${canManage ? `
      <div class="row">
        <form id="ticket-status-form" class="row">
          <select name="status">
            ${statusOptions.map((s) => `<option value="${s}" ${tk.status === s ? 'selected' : ''}>${esc(t(TICKET_STATUS_KEYS[s]))}</option>`).join('')}
          </select>
          <button class="btn" type="submit">${esc(t('set_status'))}</button>
        </form>
      </div>` : ''}
    </div>
    <div class="card">
      <h3>${esc(t('notes'))}</h3>
      <ul class="notes">${notes.map((n) => `<li><span class="muted">${esc(n.created_at)}</span> <span class="muted">${esc(n.author_id)}</span> ${esc(n.content)}</li>`).join('') || `<li class="muted">${esc(t('no_data'))}</li>`}</ul>
      ${canManage ? `
      <form id="note-form" class="row">
        <input type="text" name="content" placeholder="${esc(t('add_note'))}" required>
        <button class="btn btn-primary" type="submit">${esc(t('send'))}</button>
      </form>` : ''}
    </div>`;

  const statusForm = $('#ticket-status-form');
  if (statusForm) {
    statusForm.addEventListener('submit', async (ev) => {
      ev.preventDefault();
      try {
        await api('/tickets/status', {
          method: 'POST',
          body: JSON.stringify({ ticket_id: tk.id, status: ev.target.status.value }),
        });
        toast(t('saved'));
        await route();
      } catch (err) {
        if (err.message !== 'unauthorized') toast(`${t('error')}: ${err.message}`, true);
      }
    });
  }
  const noteForm = $('#note-form');
  if (noteForm) {
    noteForm.addEventListener('submit', async (ev) => {
      ev.preventDefault();
      try {
        await api('/tickets/note', {
          method: 'POST',
          body: JSON.stringify({ ticket_id: tk.id, content: ev.target.content.value }),
        });
        toast(t('saved'));
        await route();
      } catch (err) {
        if (err.message !== 'unauthorized') toast(`${t('error')}: ${err.message}`, true);
      }
    });
  }
}

/* ---------- community ---------- */

async function renderCommunity(content) {
  const gid = state.guild;
  const [xpBody, modules] = await Promise.all([
    api(`/community/xp?guild_id=${gid}`).catch(() => null),
    api(`/community/modules?guild_id=${gid}`).catch(() => null),
  ]);
  const cfg = xpBody ? xpBody.config : null;
  const board = xpBody ? xpBody.leaderboard || [] : null;
  const canManage = can('community.manage');
  const dis = canManage ? '' : 'disabled';

  content.innerHTML = `
    ${cfg ? `
    <div class="card">
      <h3>${esc(t('xp_title'))}</h3>
      <form id="xp-form" class="form-grid">
        <label><input type="checkbox" name="enabled" ${cfg.enabled ? 'checked' : ''} ${dis}> ${esc(t('xp_enabled'))}</label>
        <label>${esc(t('xp_min'))} <input type="number" name="xp_min" value="${cfg.xp_min ?? 15}" ${dis}></label>
        <label>${esc(t('xp_max'))} <input type="number" name="xp_max" value="${cfg.xp_max ?? 25}" ${dis}></label>
        <label>${esc(t('xp_cooldown'))} <input type="number" name="cooldown_s" value="${cfg.cooldown_s ?? 60}" ${dis}></label>
        <label><input type="checkbox" name="voice_xp_enabled" ${cfg.voice_xp_enabled ? 'checked' : ''} ${dis}> ${esc(t('voice_xp'))}</label>
        ${canManage ? `<div class="full"><button class="btn btn-primary" type="submit">${esc(t('save'))}</button></div>` : ''}
      </form>
    </div>` : ''}
    <div class="card">
      <h3>${esc(t('leaderboard_title'))}</h3>
      ${board ? `
      <div class="table-scroll"><table>
        <thead><tr><th>#</th><th>${esc(t('user'))}</th><th>${esc(t('level'))}</th><th>${esc(t('xp'))}</th></tr></thead>
        <tbody>${board.map((e, i) => `
          <tr>
            <td>${i + 1}</td>
            <td>${esc(e.user_id)}</td>
            <td>${esc(e.level)}</td>
            <td>${esc(e.xp)}</td>
          </tr>`).join('')}
        </tbody>
      </table></div>` : `<p class="muted">${esc(t('no_data'))}</p>`}
    </div>
    ${modules ? `
    <div class="card">
      <h3>${esc(t('modules_title'))}</h3>
      <div class="table-scroll"><table>
        <thead><tr><th>${esc(t('module'))}</th><th>${esc(t('status'))}</th></tr></thead>
        <tbody>${(modules.modules || []).map((m) => `
          <tr>
            <td>${esc(m.key ?? m.module_key ?? m)}</td>
            <td>${(m.enabled ?? m) ? `<span class="badge ok">${esc(t('enabled'))}</span>` : `<span class="badge">${esc(t('disabled'))}</span>`}</td>
          </tr>`).join('')}
        </tbody>
      </table></div>
    </div>` : ''}`;

  const xpForm = $('#xp-form');
  if (xpForm) {
    xpForm.addEventListener('submit', async (ev) => {
      ev.preventDefault();
      const f = ev.target;
      try {
        await api('/community/xp', {
          method: 'PUT',
          body: JSON.stringify({
            guild_id: gid,
            enabled: f.enabled.checked,
            xp_min: Number(f.xp_min.value),
            xp_max: Number(f.xp_max.value),
            cooldown_s: Number(f.cooldown_s.value),
            voice_xp_enabled: f.voice_xp_enabled.checked,
          }),
        });
        toast(t('saved'));
        await route();
      } catch (err) {
        if (err.message !== 'unauthorized') toast(`${t('error')}: ${err.message}`, true);
      }
    });
  }
}

/* ---------- security ---------- */

async function renderSecurity(content) {
  const gid = state.guild;
  const [status, events] = await Promise.all([
    api(`/security/status?guild_id=${gid}`).catch(() => null),
    api(`/security/events?guild_id=${gid}`).catch(() => null),
  ]);
  const canManage = can('security.manage');
  const locked = status ? status.locked : false;
  // The whitelist is a plain array of Discord user ids (from /security/status).
  const whitelist = status ? status.whitelist || [] : [];

  content.innerHTML = `
    ${status ? `
    <div class="card">
      <h3>${esc(t('lockdown_title'))}</h3>
      <p>${esc(t('status'))}: ${locked ? '🔒' : '🔓'}${status.reason ? ` — ${esc(status.reason)}` : ''}</p>
      ${canManage ? `
      <form id="lockdown-form" class="row">
        <input type="text" name="reason" placeholder="${esc(t('lockdown_reason'))}">
        <button class="btn ${locked ? '' : 'btn-danger'}" type="submit">
          ${esc(locked ? t('lockdown_off') : t('lockdown_on'))}
        </button>
      </form>` : ''}
    </div>` : ''}
    <div class="card">
      <h3>${esc(t('whitelist_title'))}</h3>
      ${canManage ? `
      <form id="whitelist-form" class="row">
        <input type="text" name="user_id" placeholder="${esc(t('whitelist_hint'))}" required>
        <button class="btn btn-primary" type="submit">${esc(t('add'))}</button>
      </form>` : ''}
      ${whitelist.length > 0 ? `
      <div class="table-scroll"><table>
        <thead><tr><th>${esc(t('user'))}</th><th></th></tr></thead>
        <tbody>${whitelist.map((uid) => `
          <tr>
            <td>${esc(uid)}</td>
            <td>${canManage ? `<button class="btn btn-sm btn-danger" data-wl-remove="${esc(uid)}">${esc(t('remove'))}</button>` : ''}</td>
          </tr>`).join('')}
        </tbody>
      </table></div>` : `<p class="muted">${esc(t('whitelist_empty'))}</p>`}
    </div>
    <div class="card">
      <h3>${esc(t('events_title'))}</h3>
      ${events ? `
      <div class="table-scroll"><table>
        <thead><tr><th>${esc(t('time'))}</th><th>${esc(t('event'))}</th><th>${esc(t('user'))}</th><th>${esc(t('reason'))}</th></tr></thead>
        <tbody>${(events.events || []).map((e) => `
          <tr>
            <td>${esc(e.created_at)}</td>
            <td>${esc(e.event_type)}</td>
            <td>${esc(e.user_id ?? '')}</td>
            <td>${esc(e.action_taken ?? e.reason ?? '')}</td>
          </tr>`).join('')}
        </tbody>
      </table></div>` : `<p class="muted">${esc(t('no_data'))}</p>`}
    </div>`;

  const lockdownForm = $('#lockdown-form');
  if (lockdownForm) {
    lockdownForm.addEventListener('submit', async (ev) => {
      ev.preventDefault();
      try {
        await api('/security/lockdown', {
          method: 'POST',
          body: JSON.stringify({
            guild_id: gid,
            locked: !locked,
            reason: ev.target.reason.value || null,
          }),
        });
        toast(t('saved'));
        await route();
      } catch (err) {
        if (err.message !== 'unauthorized') toast(`${t('error')}: ${err.message}`, true);
      }
    });
  }
  const whitelistForm = $('#whitelist-form');
  if (whitelistForm) {
    whitelistForm.addEventListener('submit', async (ev) => {
      ev.preventDefault();
      try {
        await api('/security/whitelist', {
          method: 'POST',
          body: JSON.stringify({ guild_id: gid, user_id: ev.target.user_id.value.trim() }),
        });
        toast(t('saved'));
        await route();
      } catch (err) {
        if (err.message !== 'unauthorized') toast(`${t('error')}: ${err.message}`, true);
      }
    });
  }
  document.querySelectorAll('button[data-wl-remove]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      try {
        await api('/security/whitelist/remove', {
          method: 'POST',
          body: JSON.stringify({ guild_id: gid, user_id: btn.getAttribute('data-wl-remove') }),
        });
        toast(t('saved'));
        await route();
      } catch (err) {
        if (err.message !== 'unauthorized') toast(`${t('error')}: ${err.message}`, true);
      }
    });
  });
}

/* ---------- roles & users ---------- */

/** Parses a role's permission list (server may send a JSON string). */
function rolePermissions(raw) {
  if (Array.isArray(raw)) return raw;
  try {
    const parsed = JSON.parse(raw || '[]');
    return Array.isArray(parsed) ? parsed : [];
  } catch (_) {
    return [];
  }
}

async function renderRoles(content) {
  const gid = state.guild;
  const isOwner = state.me.is_bot_owner;
  const canUsers = can('users.manage');
  const [rolesBody, assignmentsBody, usersBody] = await Promise.all([
    api(`/roles?guild_id=${gid}`),
    canUsers ? api(`/roles/users?guild_id=${gid}`).catch(() => null) : Promise.resolve(null),
    canUsers ? api(`/users?guild_id=${gid}`).catch(() => null) : Promise.resolve(null),
  ]);
  const roles = rolesBody.roles || [];
  const users = (usersBody && usersBody.users) || [];

  content.innerHTML = `
    <div class="card">
      <h3>${esc(t('roles_title'))}</h3>
      ${roles.length === 0 ? `<p class="muted">${esc(t('no_data'))}</p>` : `
      <div class="table-scroll"><table>
        <thead><tr>
          <th>ID</th><th>${esc(t('role'))}</th><th>${esc(t('permissions'))}</th><th>${esc(t('scope_guild'))}</th><th></th>
        </tr></thead>
        <tbody>${roles.map((r) => `
          <tr>
            <td>${esc(r.id)}</td>
            <td>${esc(r.name)}</td>
            <td>${rolePermissions(r.permissions).map((p) => `<span class="badge">${esc(p)}</span>`).join(' ') || '–'}</td>
            <td>${esc(r.guild_id ?? t('scope_global'))}</td>
            <td>${isOwner ? `<button class="btn btn-sm btn-danger" data-role-delete="${esc(r.id)}">${esc(t('delete'))}</button>` : ''}</td>
          </tr>`).join('')}
        </tbody>
      </table></div>`}
    </div>
    ${isOwner ? `
    <div class="card">
      <h3>${esc(t('create_role_title'))}</h3>
      <form id="role-form" class="form-grid">
        <label>${esc(t('role_name'))} <input type="text" name="name" required></label>
        <div class="full">${PERMISSION_KEYS.map((k) => `
          <label class="perm-check"><input type="checkbox" name="perms" value="${esc(k)}"> ${esc(k)}</label>`).join('')}
        </div>
        <div class="full"><button class="btn btn-primary" type="submit">${esc(t('create'))}</button></div>
      </form>
    </div>` : ''}
    ${canUsers ? `
    <div class="card">
      <h3>${esc(t('assign_title'))}</h3>
      <form id="assign-form" class="row">
        <select name="user_id">${users.map((u) => `<option value="${esc(u.user_id)}">${esc(u.username)} (${esc(u.user_id)})</option>`).join('')}</select>
        <select name="role_id">${roles.map((r) => `<option value="${esc(r.id)}">${esc(r.name)}</option>`).join('')}</select>
        <button class="btn btn-primary" type="submit">${esc(t('assign_role'))}</button>
      </form>
      <h4>${esc(t('assignments_title'))}</h4>
      ${assignmentsBody && (assignmentsBody.assignments || []).length > 0 ? `
      <div class="table-scroll"><table>
        <thead><tr><th>${esc(t('user'))}</th><th>${esc(t('role'))}</th><th></th></tr></thead>
        <tbody>${assignmentsBody.assignments.map((a) => `
          <tr>
            <td>${esc(a.username)} (${esc(a.user_id)})</td>
            <td>${esc(a.role_name)}</td>
            <td><button class="btn btn-sm btn-danger" data-unassign="${esc(a.user_id)}|${esc(a.role_id)}">${esc(t('unassign_role'))}</button></td>
          </tr>`).join('')}
        </tbody>
      </table></div>` : `<p class="muted">${esc(t('no_data'))}</p>`}
    </div>` : ''}`;
  bindRoleForms(isOwner);
}

/** Wires the role create/delete and assignment forms. */
function bindRoleForms(isOwner) {
  const gid = state.guild;

  const roleForm = $('#role-form');
  if (roleForm && isOwner) {
    roleForm.addEventListener('submit', async (ev) => {
      ev.preventDefault();
      const f = ev.target;
      const perms = Array.from(f.querySelectorAll('input[name="perms"]:checked')).map((c) => c.value);
      try {
        await api('/roles', {
          method: 'POST',
          body: JSON.stringify({ guild_id: gid, name: f.name.value, permissions: perms }),
        });
        toast(t('saved'));
        await route();
      } catch (err) {
        if (err.message !== 'unauthorized') toast(`${t('error')}: ${err.message}`, true);
      }
    });
  }

  document.querySelectorAll('button[data-role-delete]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      try {
        await api(`/roles?role_id=${encodeURIComponent(btn.getAttribute('data-role-delete'))}`, { method: 'DELETE' });
        toast(t('saved'));
        await route();
      } catch (err) {
        if (err.message !== 'unauthorized') toast(`${t('error')}: ${err.message}`, true);
      }
    });
  });

  const assignForm = $('#assign-form');
  if (assignForm) {
    assignForm.addEventListener('submit', async (ev) => {
      ev.preventDefault();
      const f = ev.target;
      try {
        await api('/roles/assign', {
          method: 'POST',
          body: JSON.stringify({ guild_id: gid, user_id: Number(f.user_id.value), role_id: Number(f.role_id.value) }),
        });
        toast(t('saved'));
        await route();
      } catch (err) {
        if (err.message !== 'unauthorized') toast(`${t('error')}: ${err.message}`, true);
      }
    });
  }

  document.querySelectorAll('button[data-unassign]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      const [userId, roleId] = btn.getAttribute('data-unassign').split('|').map(Number);
      try {
        await api('/roles/unassign', {
          method: 'POST',
          body: JSON.stringify({ guild_id: gid, user_id: userId, role_id: roleId }),
        });
        toast(t('saved'));
        await route();
      } catch (err) {
        if (err.message !== 'unauthorized') toast(`${t('error')}: ${err.message}`, true);
      }
    });
  });
}
/* ---------- system (bot owner only) ---------- */

async function renderSystem(content) {
  const [uptime, metrics, keysBody, notifsBody] = await Promise.all([
    api('/system/uptime').catch(() => null),
    api('/system/metrics').catch(() => null),
    api('/system/apikeys').catch(() => null),
    api('/system/notifications').catch(() => null),
  ]);
  const keys = (keysBody && keysBody.keys) || [];
  const notifs = (notifsBody && notifsBody.notifications) || [];

  content.innerHTML = `
    <div class="cards">
      <div class="card">
        <h3>${esc(t('uptime_title'))}</h3>
        <p class="big">${esc(uptime ? uptime.human : '–')}</p>
        ${uptime ? `<p class="muted">${esc(t('uptime_since'))}: ${esc(uptime.started_at)} · ${esc(t('restarts'))}: ${esc(uptime.restarts)}</p>` : ''}
      </div>
      <div class="card">
        <h3>${esc(t('backup_title'))}</h3>
        <p><button id="backup-btn" class="btn btn-primary" type="submit">${esc(t('backup_now'))}</button></p>
      </div>
    </div>
    <div class="card">
      <h3>${esc(t('apikeys_title'))}</h3>
      <form id="apikey-form" class="form-grid">
        <label>${esc(t('apikey_name'))} <input type="text" name="name" required></label>
        <label class="full">${esc(t('apikey_scopes'))} <input type="text" name="scopes"></label>
        <div class="full"><button class="btn btn-primary" type="submit">${esc(t('create'))}</button></div>
      </form>
      <div id="apikey-new" class="hidden"></div>
      ${keys.length > 0 ? `
      <div class="table-scroll"><table>
        <thead><tr>
          <th>ID</th><th>${esc(t('apikey_name'))}</th><th>${esc(t('permissions'))}</th><th>${esc(t('status'))}</th><th></th>
        </tr></thead>
        <tbody>${keys.map((k) => `
          <tr>
            <td>${esc(k.id)}</td>
            <td>${esc(k.name)}</td>
            <td>${Array.isArray(k.scopes) ? k.scopes.map((s) => `<span class="badge">${esc(s)}</span>`).join(' ') : '–'}</td>
            <td>${k.revoked_at ? `<span class="badge">${esc(t('disabled'))}</span>` : `<span class="badge ok">${esc(t('enabled'))}</span>`}</td>
            <td>${!k.revoked_at ? `<button class="btn btn-sm btn-danger" data-key-revoke="${esc(k.id)}">${esc(t('revoke'))}</button>` : ''}</td>
          </tr>`).join('')}
        </tbody>
      </table></div>` : ''}
    </div>
    <div class="card">
      <h3>${esc(t('metrics_title'))}</h3>
      ${metrics ? `<pre class="json">${esc(JSON.stringify(metrics, null, 2))}</pre>` : `<p class="muted">${esc(t('no_data'))}</p>`}
    </div>
    <div class="card">
      <h3>${esc(t('notifications_title'))}</h3>
      ${notifs.length > 0 ? `
      <div class="table-scroll"><table>
        <thead><tr><th>${esc(t('time'))}</th><th>${esc(t('event'))}</th><th></th><th>${esc(t('unread'))}</th></tr></thead>
        <tbody>${notifs.map((n) => `
          <tr>
            <td>${esc(n.created_at)}</td>
            <td>${esc(n.severity ?? '')} ${esc(n.title ?? '')}</td>
            <td>${esc(n.message ?? '')}</td>
            <td>${n.read ? '–' : `<span class="badge warn">${esc(t('unread'))}</span>`}</td>
          </tr>`).join('')}
        </tbody>
      </table></div>` : `<p class="muted">${esc(t('no_data'))}</p>`}
    </div>`;
  bindSystemForms();
}

/** Wires the API-key creation/revocation and backup buttons. */
function bindSystemForms() {
  const keyForm = $('#apikey-form');
  if (keyForm) {
    keyForm.addEventListener('submit', async (ev) => {
      ev.preventDefault();
      const f = ev.target;
      const scopes = f.scopes.value.split(',').map((s) => s.trim()).filter(Boolean);
      try {
        const created = await api('/system/apikeys', {
          method: 'POST',
          body: JSON.stringify({ name: f.name.value, scopes, guild_id: null }),
        });
        const out = $('#apikey-new');
        out.classList.remove('hidden');
        out.innerHTML = `<p class="muted">${esc(t('apikey_new_hint'))}</p><pre class="json">${esc(created.key)}</pre>`;
        toast(t('saved'));
        await route();
      } catch (err) {
        if (err.message !== 'unauthorized') toast(`${t('error')}: ${err.message}`, true);
      }
    });
  }

  document.querySelectorAll('button[data-key-revoke]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      try {
        await api(`/system/apikeys/revoke?id=${encodeURIComponent(btn.getAttribute('data-key-revoke'))}`, { method: 'POST' });
        toast(t('saved'));
        await route();
      } catch (err) {
        if (err.message !== 'unauthorized') toast(`${t('error')}: ${err.message}`, true);
      }
    });
  });

  const backupBtn = $('#backup-btn');
  if (backupBtn) {
    backupBtn.addEventListener('click', async () => {
      try {
        const res = await api('/system/backup', { method: 'POST' });
        toast(`${t('saved')}: ${res.filename ?? ''}`);
      } catch (err) {
        if (err.message !== 'unauthorized') toast(`${t('error')}: ${err.message}`, true);
      }
    });
  }
}

/* ---------- bootstrap ---------- */

const guildSelect = $('#guild-select');
if (guildSelect) {
  guildSelect.addEventListener('change', () => {
    // Snowflake: keep the exact string, Number() would round it.
    state.guild = guildSelect.value;
    localStorage.setItem('dlb_guild', String(state.guild));
    route();
  });
}

const langToggle = $('#lang-toggle');
if (langToggle) {
  langToggle.addEventListener('click', () => {
    setLang(currentLang === 'de' ? 'en' : 'de');
  });
}

const logoutBtn = $('#logout');
if (logoutBtn) {
  logoutBtn.addEventListener('click', async () => {
    try {
      await api('/auth/logout', { method: 'POST' });
    } catch (_) {
      /* ignore — reload regardless */
    }
    location.reload();
  });
}

window.addEventListener('hashchange', route);

boot();
