'use strict';

/* ==========================================================================
   dlinkctl — interface web (lecture + écritures contrôlées)
   ========================================================================== */

const $ = (sel, root = document) => root.querySelector(sel);
const $$ = (sel, root = document) => Array.from(root.querySelectorAll(sel));

const esc = (v) =>
  String(v ?? '').replace(/[&<>"']/g, (c) => ({
    '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;',
  }[c]));

const icon = (id) => `<svg class="icon"><use href="#${id}"/></svg>`;

const PAGE_META = {
  dashboard: ['Tableau de bord', "Vue d'ensemble du routeur"],
  wifi: ['Wi-Fi', 'Réseau sans fil et sécurité'],
  devices: ['Appareils', 'Clients connectés au routeur'],
  internet: ['Internet 4G', 'Carte SIM, APN et consommation'],
  network: ['Réseau local', 'LAN, DHCP et adresses'],
  security: ['Sécurité', 'Audit, pare-feu et filtrage'],
  applications: ['Applications', 'SMS, USSD et diagnostics'],
  system: ['Système', 'Appareil, session et maintenance'],
  routers: ['Routeurs', 'Profils de routeurs et bascule de contrôleur'],
  journal: ["Journal", "Historique des écritures du contrôleur"],
};

const SEVERITY_LABEL = { critique: 'Critique', eleve: 'Élevé', moyen: 'Moyen', info: 'Info' };
const SEVERITY_RANK = { critique: 0, eleve: 1, moyen: 2, info: 3 };
const SECURITY_LABEL = { '0': 'Aucune', '1': 'Aucune', '2': 'WEP', '3': 'WPA/WPA2', '4': 'WPA2' };

const state = {
  data: null,
  audit: null,
  page: 'dashboard',
  revealPwd: false,
  pwd: null,
  revealIds: false,
  ids: null,
  lastUpdate: 0,
  filter: '',
  formsReady: false,
  journal: null,
  journalTotal: 0,
  selectedOperator: null,
};

/* ------------------------------ API ------------------------------------- */

function tauriCore() {
  const t = window.__TAURI__;
  if (t && t.core && typeof t.core.invoke === 'function') return t.core;
  if (window.__TAURI_INTERNALS__ && typeof window.__TAURI_INTERNALS__.invoke === 'function') {
    return window.__TAURI_INTERNALS__;
  }
  return null;
}

function apiError(status, body) {
  if (body && body.error) {
    return typeof body.error === 'string' ? body.error : (body.error.message || `Erreur HTTP ${status}`);
  }
  return `Erreur HTTP ${status}`;
}

async function api(path, opts = {}) {
  const tauri = tauriCore();
  if (tauri) {
    const method = (opts.method || 'GET').toUpperCase();
    const body = opts.body ? JSON.parse(opts.body) : null;
    const res = await tauri.invoke('api_proxy', { method, path, body });
    if (res && res.status >= 400) throw new Error(apiError(res.status, res.body));
    return res.body;
  }
  const headers = { Accept: 'application/json', ...(opts.headers || {}) };
  if (opts.body && typeof opts.body === 'string' && !headers['Content-Type']) {
    headers['Content-Type'] = 'application/json';
  }
  const res = await fetch(path, { ...opts, headers });
  let body = null;
  try { body = await res.json(); } catch (_) { /* ignore */ }
  if (!res.ok) throw new Error(apiError(res.status, body));
  return body;
}

const apiWrite = (path, method, body) =>
  api(path, { method, body: JSON.stringify(body || {}) });

function writesEnabled() {
  return !!(state.data && state.data.meta && state.data.meta.allow_write);
}

/* ------------------------------ Utilitaires ----------------------------- */

function gradeColor(grade) {
  return ({
    A: '#22c55e', B: '#84cc16', C: '#f59e0b', D: '#f97316', E: '#ef4444',
  }[grade] || '#6366f1');
}

function setRing(ringSel, valueSel, score, grade, gradeSel) {
  const ring = $(ringSel);
  if (!ring) return;
  ring.style.setProperty('--pct', String(score ?? 0));
  ring.style.setProperty('--ring-color', gradeColor(grade));
  const value = $(valueSel);
  if (value) value.textContent = score ?? '—';
  if (gradeSel) {
    const g = $(gradeSel);
    if (g) g.textContent = grade ? `note ${grade}` : '—';
  }
}

function setText(sel, value) {
  const el = $(sel);
  if (el) el.textContent = value ?? '—';
}

function renderKv(el, pairs) {
  if (!el) return;
  el.innerHTML = pairs
    .map(([k, v]) => `<dt>${esc(k)}</dt><dd>${v}</dd>`)
    .join('');
}

function initials(name, mac) {
  const clean = String(name || '').trim();
  if (clean && clean !== '-') {
    const parts = clean.split(/[\s._-]+/).filter(Boolean);
    return (parts[0][0] + (parts[1] ? parts[1][0] : '')).toUpperCase();
  }
  return String(mac || '?').slice(0, 2).toUpperCase();
}

function yesNo(v) {
  return v ? '<span class="pill ok">Oui</span>' : '<span class="pill">Non</span>';
}

function fmtTime(ts) {
  if (!ts) return '—';
  const d = new Date(Number(ts) * 1000);
  return Number.isNaN(d.getTime()) ? String(ts) : d.toLocaleString('fr-FR');
}

const val = (id) => { const e = $('#' + id); return e ? String(e.value).trim() : ''; };
const checked = (id) => { const e = $('#' + id); return !!(e && e.checked); };
const num = (id) => { const n = parseInt(val(id), 10); return Number.isNaN(n) ? 0 : n; };
const setVal = (id, v) => { const e = $('#' + id); if (e) e.value = v ?? ''; };
const setChecked = (id, v) => { const e = $('#' + id); if (e) e.checked = !!v; };

/* ------------------------------ Rendu global ---------------------------- */

function renderAll(forceForms = false) {
  if (!state.data) return;
  renderDashboard();
  renderWifi();
  renderDevices();
  renderInternet();
  renderNetwork();
  renderSecurity();
  renderApplications();
  renderSystem();
  renderRouters();
  if (forceForms || !state.formsReady) {
    populateForms();
    state.formsReady = true;
  }
  applyWriteState();
}

function setMode(mode) {
  const badge = $('#mode-badge');
  const text = $('#mode-text');
  if (!badge || !text) return;
  badge.classList.remove('live', 'demo', 'error');
  if (mode === 'demo') {
    badge.classList.add('demo');
    text.textContent = 'Mode démo';
  } else if (mode === 'live') {
    badge.classList.add('live');
    text.textContent = 'Connecté';
  } else {
    badge.classList.add('error');
    text.textContent = 'Hors ligne';
  }
}

function applyWriteState() {
  const meta = (state.data && state.data.meta) || {};
  const allowed = !!meta.allow_write;
  const permitted = meta.writes_permitted !== false;
  const notice = $('#write-notice');
  if (notice) notice.classList.toggle('hidden', allowed);
  const text = $('#write-notice-text');
  if (text && !allowed) {
    text.innerHTML = permitted
      ? 'Le profil actif est en lecture seule. Active un profil autorisé à écrire, ou coche « Autoriser les écritures » sur la page Routeurs.'
      : 'Écritures désactivées au démarrage. Relance <code>controller</code> avec <code>--allow-write</code> pour pouvoir modifier un routeur.';
  }
  const foot = $('#foot-mode');
  if (foot) foot.textContent = allowed ? 'Interface locale · écriture active' : 'Interface locale · lecture seule';
  $$('[data-write]').forEach((btn) => {
    // Les lectures (scan d'opérateurs) restent disponibles en lecture seule.
    if (!allowed && btn.dataset.write !== 'op-scan') btn.disabled = true;
  });
  const scan = $('[data-write="op-scan"]');
  if (scan) scan.disabled = false;
}

function updateLastUpdate() {
  const el = $('#last-update');
  if (!el) return;
  if (!state.lastUpdate) { el.textContent = '—'; return; }
  const s = Math.floor((Date.now() - state.lastUpdate) / 1000);
  el.textContent = s < 2 ? "à l'instant" : `il y a ${s} s`;
}

function showBanner(message) {
  const el = $('#banner');
  if (!el) return;
  el.innerHTML = `${icon('i-alert')}<span>${esc(message)}</span>
    <button id="banner-retry">Réessayer</button>`;
  el.classList.remove('hidden');
  const retry = $('#banner-retry');
  if (retry) retry.addEventListener('click', () => loadAll({ skeleton: true, forceForms: true }));
}

function hideBanner() {
  const el = $('#banner');
  if (el) el.classList.add('hidden');
}

function setLoading(on) {
  const sk = $('#skeleton');
  const pages = $('#pages');
  if (sk) sk.classList.toggle('hidden', !on);
  if (pages) pages.classList.toggle('hidden', on);
}

function toast(message, type = 'info') {
  const host = $('#toasts');
  if (!host) return;
  const el = document.createElement('div');
  el.className = `toast ${type}`;
  const ic = type === 'ok' ? 'i-check' : type === 'error' ? 'i-alert' : 'i-globe';
  el.innerHTML = `${icon(ic)}<span>${esc(message)}</span>`;
  host.appendChild(el);
  const remove = () => { el.style.opacity = '0'; setTimeout(() => el.remove(), 220); };
  el.addEventListener('click', remove);
  setTimeout(remove, 4500);
}

async function copyText(text) {
  try {
    await navigator.clipboard.writeText(text);
    toast('Copié dans le presse-papiers', 'ok');
  } catch (_) {
    const ta = document.createElement('textarea');
    ta.value = text;
    document.body.appendChild(ta);
    ta.select();
    try { document.execCommand('copy'); toast('Copié', 'ok'); }
    catch (e) { toast('Copie impossible', 'error'); }
    ta.remove();
  }
}

/* ------------------------------ Chargement ------------------------------ */

async function loadAll({ skeleton = false, forceForms = false } = {}) {
  if (skeleton) setLoading(true);
  const btn = $('#refresh');
  if (btn) btn.classList.add('spin');

  try {
    const [ovRes, auRes] = await Promise.allSettled([
      api('/api/overview'),
      api('/api/audit'),
    ]);

    if (ovRes.status === 'rejected') throw ovRes.reason;

    state.data = ovRes.value;
    if (auRes.status === 'fulfilled') {
      state.audit = auRes.value.audit;
    } else {
      state.audit = {
        ...(state.data.audit || {}),
        findings: [],
        counts: (state.data.audit && state.data.audit.counts) || {},
      };
    }

    state.lastUpdate = Date.now();
    state.revealPwd = false;
    state.pwd = null;
    renderAll(forceForms);
    setMode(state.data.meta.mode);
    hideBanner();
  } catch (err) {
    setMode('error');
    showBanner(err.message);
    toast(err.message, 'error');
  } finally {
    if (btn) btn.classList.remove('spin');
    setLoading(false);
    updateLastUpdate();
  }
}

/* ------------------------------ Dashboard ------------------------------- */

function renderDashboard() {
  const d = state.data;
  const { info, wifi, clients, lan, status, firewall } = d;
  const audit = state.audit || { score: 0, grade: '—', findings: [], counts: {} };

  setText('#hero-model', info.model);
  setText('#hero-fw', `Firmware ${info.firmware} · révision ${info.revision}`);

  const live = $('#chip-live');
  if (live) live.className = 'chip ok';

  const chipWifi = $('#chip-wifi');
  if (chipWifi) {
    chipWifi.textContent = wifi.enabled ? `Wi-Fi ${wifi.ssid}` : 'Wi-Fi désactivé';
    chipWifi.className = `chip ${wifi.enabled ? 'ok' : 'bad'}`;
  }

  const chipWps = $('#chip-wps');
  if (chipWps) {
    chipWps.textContent = wifi.wps_enabled ? 'WPS activé' : 'WPS désactivé';
    chipWps.className = `chip ${wifi.wps_enabled ? 'warn' : 'ok'}`;
  }

  const wanExposed = !['0', '', '-'].includes(String(firewall.wan_v4));
  const chipWan = $('#chip-wan');
  if (chipWan) {
    chipWan.textContent = wanExposed ? 'Admin WAN exposé' : 'Admin WAN fermé';
    chipWan.className = `chip ${wanExposed ? 'bad' : 'ok'}`;
  }

  setRing('#hero-ring', '#hero-score', audit.score, audit.grade);

  setText('#stat-clients', clients.count);
  setText('#stat-ssid', wifi.ssid);
  setText('#stat-channel', `canal ${wifi.channel} · ${SECURITY_LABEL[wifi.security_code] || 'sécurité ' + wifi.security_code}`);
  setText('#stat-lan', lan.ip);
  setText('#stat-dhcp', `DHCP ${lan.dhcp_enabled ? 'actif' : 'inactif'} · /${lan.mask}`);
  setText('#stat-data', `${status.data_total_mb} Mo`);
  setText('#stat-data-sub', status.quota_enabled ? `limite ${status.quota_limit_mb} Mo` : 'sans limite');

  setRing('#score-ring', '#score-value', audit.score, audit.grade, '#score-grade');

  const findings = [...(audit.findings || [])]
    .sort((a, b) => (SEVERITY_RANK[a.severity] ?? 9) - (SEVERITY_RANK[b.severity] ?? 9));
  const top = $('#top-findings');
  if (top) {
    top.innerHTML = findings.length
      ? findings.slice(0, 3).map((f) => `
          <div class="mini-finding">
            <span class="dot sev-dot ${esc(f.severity)}"></span>
            <strong>${esc(f.title)}</strong>
          </div>`).join('')
      : `<div class="mini-finding"><span class="dot" style="background:var(--ok)"></span><strong>Aucun point critique</strong></div>`;
  }

  const dash = $('#dash-clients');
  if (dash) {
    dash.innerHTML = clients.items.length
      ? `<div class="table-wrap"><table><tbody>${clients.items.slice(0, 4).map((c) => `
          <tr>
            <td><div class="device-cell"><span class="avatar">${esc(initials(c.name, c.mac))}</span>
              <div><div>${esc(c.name)}</div><div class="muted small mono">${esc(c.ip)}</div></div></div></td>
            <td class="muted small">${esc(c.connected_human)}</td>
          </tr>`).join('')}</tbody></table></div>`
      : `<p class="empty">Aucun appareil connecté.</p>`;
  }

  const total = parseInt(status.data_total_mb, 10) || 0;
  const limit = parseInt(status.quota_limit_mb, 10) || 0;
  const pct = limit > 0 ? Math.min(100, Math.round((total / limit) * 100)) : 0;
  const pill = $('#usage-pill');
  if (pill) {
    pill.textContent = status.quota_enabled ? 'Quota actif' : 'Sans quota';
    pill.className = `pill ${status.quota_enabled ? 'warn' : ''}`;
  }
  const fill = $('#usage-fill');
  if (fill) fill.style.width = `${pct}%`;
  setText('#usage-left', `Total autorisé : ${total} Mo`);
  setText('#usage-right', limit > 0 ? `Limite : ${limit} Mo` : 'Aucune limite');
  setText('#usage-note', status.quota_enabled
    ? `Blocage au-delà de ${status.block_onlimit} % de la limite.`
    : 'Aucune limite de données configurée sur le routeur.');

  renderKv($('#dash-sim'), [
    ['Modèle', esc(info.model)],
    ['IMEI', `<span class="mono">${esc(info.imei)}</span>`],
    ['IMSI', `<span class="mono">${esc(info.imsi)}</span>`],
    ['Numéro de série', `<span class="mono">${esc(info.serial)}</span>`],
  ]);
}

/* ------------------------------ Wi-Fi ----------------------------------- */

function ap1Raw() {
  const raw = state.data && state.data.wifi && state.data.wifi.raw;
  return (raw && raw.wifi && raw.wifi.AP1) || {};
}

function renderWifi() {
  const d = state.data;
  if (!d) return;
  const { wifi, clients } = d;

  const pill = $('#wifi-status-pill');
  if (pill) {
    pill.textContent = wifi.enabled ? 'Actif' : 'Inactif';
    pill.className = `pill ${wifi.enabled ? 'ok' : 'bad'}`;
  }

  renderKv($('#wifi-kv'), [
    ['SSID', esc(wifi.ssid)],
    ['État', yesNo(wifi.enabled)],
    ['Canal', esc(wifi.channel)],
    ['SSID caché', yesNo(wifi.hidden)],
    ['Sécurité', `${esc(SECURITY_LABEL[wifi.security_code] || 'Code ' + wifi.security_code)} <span class="pill">code ${esc(wifi.security_code)}</span>`],
    ['Authentification', `PSK <span class="pill">code ${esc(wifi.wpa_auth_code)}</span>`],
    ['Clients max', esc(wifi.max_sta)],
    ['Mode AP', wifi.ap_mode === '1' ? 'Point d’accès' : 'Répéteur'],
  ]);

  const pwdEl = $('#wifi-password');
  if (pwdEl) {
    pwdEl.textContent = state.revealPwd && state.pwd ? state.pwd : wifi.password_masked;
  }
  const revealBtn = $('#reveal-password');
  if (revealBtn) {
    revealBtn.innerHTML = icon(state.revealPwd ? 'i-eye-off' : 'i-eye');
    revealBtn.title = state.revealPwd ? 'Masquer le mot de passe' : 'Afficher le mot de passe';
  }

  const notice = $('#wps-notice');
  if (notice) notice.classList.toggle('hidden', !wifi.wps_enabled);

  renderKv($('#wps-kv'), [
    ['WPS', wifi.wps_enabled ? '<span class="pill warn">Activé</span>' : '<span class="pill ok">Désactivé</span>'],
    ['Code PIN WPS', `<span class="mono">${esc(wifi.wps_pin)}</span>`],
  ]);

  renderMacList();

  const tbody = $('#wifi-clients');
  if (tbody) {
    tbody.innerHTML = clients.items.length
      ? clients.items.map((c) => `
          <tr>
            <td><div class="device-cell"><span class="avatar">${esc(initials(c.name, c.mac))}</span>
              <div><div>${esc(c.name)}</div></div></div></td>
            <td class="mono">${esc(c.ip)}</td>
            <td class="mono">${esc(c.mac)}</td>
            <td class="muted">${esc(c.connected_human)}</td>
          </tr>`).join('')
      : `<tr><td colspan="4" class="empty">Aucun appareil connecté.</td></tr>`;
  }
}

function macEntries() {
  const filter = state.data && state.data.wifi ? state.data.wifi.mac_filter : null;
  if (!Array.isArray(filter)) return [];
  const merged = {};
  filter.forEach((obj) => {
    if (!obj || typeof obj !== 'object') return;
    Object.entries(obj).forEach(([k, v]) => {
      if (k === 'mode') return;
      if (/^(x|o)_mac/.test(k)) merged[k] = String(v || '');
    });
  });
  return Object.entries(merged).map(([key, mac]) => ({
    key,
    mac,
    type: key.startsWith('x_') ? 'black' : 'white',
  }));
}

function renderMacList() {
  const host = $('#mac-list');
  if (!host) return;
  const entries = macEntries();
  const pill = $('#mac-mode-pill');
  const mode = Array.isArray(state.data.wifi.mac_filter) && state.data.wifi.mac_filter[0]
    ? String(state.data.wifi.mac_filter[0].mode)
    : '0';
  if (pill) {
    pill.textContent = mode === '0' ? 'Désactivé' : 'Filtrage actif';
    pill.className = `pill ${mode === '0' ? '' : 'warn'}`;
  }
  host.innerHTML = entries.length
    ? entries.map((e) => `
        <div class="list-item">
          <div class="grow">
            <div class="title">${e.type === 'black' ? 'Liste noire' : 'Liste blanche'}</div>
            <div class="sub mono">${esc(e.mac)} · ${esc(e.key)}</div>
          </div>
          <button class="btn small danger" data-write="mac-delete" data-tag="${esc(e.key)}">Supprimer</button>
        </div>`).join('')
    : '<p class="empty">Aucune adresse filtrée.</p>';
}

/* ------------------------------ Appareils ------------------------------- */

function renderDevices() {
  const d = state.data;
  if (!d) return;
  const clients = d.clients;
  const q = state.filter.trim().toLowerCase();
  const items = clients.items.filter((c) =>
    !q || [c.name, c.ip, c.mac].some((v) => String(v).toLowerCase().includes(q)));
  const blocked = new Set(
    macEntries().filter((e) => e.type === 'black').map((e) => e.mac.toLowerCase()),
  );

  setText('#devices-count', `${items.length} / ${clients.count}`);
  setText('#nav-client-count', clients.count);

  const tbody = $('#clients-body');
  if (tbody) {
    tbody.innerHTML = items.map((c) => {
      const isBlocked = blocked.has(String(c.mac || '').toLowerCase());
      const action = isBlocked
        ? `<button class="btn small" data-write="mac-unblock" data-mac="${esc(c.mac)}">Débloquer</button>`
        : `<button class="btn small danger" data-write="mac-block" data-mac="${esc(c.mac)}">Bloquer</button>`;
      return `
      <tr>
        <td><div class="device-cell"><span class="avatar">${esc(initials(c.name, c.mac))}</span>
          <div><div>${esc(c.name)}</div></div></div></td>
        <td class="mono">${esc(c.ip)}</td>
        <td class="mono">${esc(c.mac)}</td>
        <td class="muted">${esc(c.connected_human)}</td>
        <td class="muted">${esc(c.lease_minutes)} min</td>
        <td>${isBlocked ? '<span class="pill warn">Bloqué</span>' : '<span class="pill ok">Autorisé</span>'}</td>
        <td><div class="row-actions">${action}<button class="row-btn" data-copy="${esc(c.mac)}" title="Copier la MAC">${icon('i-copy')}</button></div></td>
      </tr>`;
    }).join('');
  }
  const empty = $('#clients-empty');
  if (empty) empty.classList.toggle('hidden', items.length > 0);
}

/* ------------------------------ Internet -------------------------------- */

function renderInternet() {
  const d = state.data;
  if (!d) return;
  const { info, status } = d;
  const shown = state.revealIds && state.ids ? state.ids : info;

  setText('#sim-type', `Type ${status.sim_type}`);
  setText('#sim-quota', status.quota_enabled ? `${status.quota_limit_mb} Mo` : 'Désactivé');
  setText('#sim-quota-sub', status.quota_enabled ? `blocage à ${status.block_onlimit} %` : 'aucune limite');
  setText('#sim-data', `${status.data_total_mb} Mo`);
  setText('#sim-sta', status.wifi_sta === '1' ? 'Actif' : 'Inactif');

  renderKv($('#sim-kv'), [
    ['Modèle', esc(shown.model)],
    ['IMEI', `<span class="mono">${esc(shown.imei)}</span>`],
    ['IMSI', `<span class="mono">${esc(shown.imsi)}</span>`],
    ['Numéro', esc(shown.number || '—')],
    ['Numéro de série', `<span class="mono">${esc(shown.serial)}</span>`],
  ]);

  const reveal = $('#reveal-ids');
  if (reveal) reveal.textContent = state.revealIds ? 'Masquer' : 'Afficher';

  const apnHost = $('#apn-list');
  if (apnHost) {
    const profiles = (d.apn && d.apn.profiles) || [];
    apnHost.innerHTML = profiles.length
      ? profiles.map((p) => `
          <div class="list-item">
            <div class="grow">
              <div class="title">${esc(p.name)} · ${esc(p.apn || '(vide)')}</div>
              <div class="sub">${p.username ? esc(p.username) + ' · ' : ''}auth ${esc(p.auth)} · PDP ${esc(p.pdp_type)}</div>
            </div>
          </div>`).join('')
      : `<p class="empty">Aucun profil APN.</p>`;
  }

  const connected = status.wifi_sta === '1';
  const pill = $('#inet-state-pill');
  if (pill) {
    pill.textContent = connected ? 'Connecté' : 'Déconnecté';
    pill.className = `pill ${connected ? 'ok' : 'bad'}`;
  }
  setText('#inet-state-text', connected
    ? 'La connexion mobile est active (état Wi-Fi STA).'
    : 'La connexion mobile semble inactive. Vérifie l’APN et la SIM.');

  renderOperatorList();
}

function operatorItems() {
  const raw = state.data && state.data.operator_list;
  const list = raw && (raw.plmnlist || raw.plmn_list);
  if (Array.isArray(list)) return list;
  return [];
}

function renderOperatorList() {
  const host = $('#op-list');
  if (!host) return;
  const items = operatorItems();
  if (!items.length) {
    host.innerHTML = '<p class="empty">Aucun réseau scanné. Lance une recherche.</p>';
    return;
  }
  host.innerHTML = items.map((op, idx) => {
    const rat = String(op.rat ?? '');
    const label = rat === '8' ? '4G' : rat === '5' ? '3G' : rat === '4' ? '2G' : '';
    return `
      <div class="list-item">
        <div class="grow">
          <div class="title">${esc(op.opname || op.oper_name || 'Réseau')}${label ? ` <span class="pill">${label}</span>` : ''}</div>
          <div class="sub">MCC ${esc(op.mcc)} · MNC ${esc(op.mnc)}</div>
        </div>
        <button class="btn small primary" data-write="op-apply" data-idx="${idx}">Choisir</button>
      </div>`;
  }).join('');
}

/* ------------------------------ Réseau local ---------------------------- */

function renderNetwork() {
  const d = state.data;
  if (!d) return;
  const { lan, clients } = d;

  renderKv($('#lan-kv'), [
    ['Adresse du routeur', `<span class="mono">${esc(lan.ip)}</span>`],
    ['Masque', `/${esc(lan.mask)}`],
    ['DHCP', yesNo(lan.dhcp_enabled)],
    ['MAC LAN', `<span class="mono">${esc(d.info.mac_lan)}</span>`],
  ]);

  renderKv($('#dhcp-kv'), [
    ['Début de plage', `<span class="mono">${esc(lan.start_ip)}</span>`],
    ['Taille du pool', esc(lan.pool_size)],
    ['Bail', esc(lan.lease_human)],
    ['Bail (secondes)', esc(lan.lease_seconds)],
  ]);

  setText('#network-count', clients.count);
  const tbody = $('#network-clients');
  if (tbody) {
    tbody.innerHTML = clients.items.length
      ? clients.items.map((c) => `
          <tr>
            <td><div class="device-cell"><span class="avatar">${esc(initials(c.name, c.mac))}</span>
              <div><div>${esc(c.name)}</div></div></div></td>
            <td class="mono">${esc(c.ip)}</td>
            <td class="mono">${esc(c.mac)}</td>
            <td class="muted">${esc(c.lease_minutes)}</td>
          </tr>`).join('')
      : `<tr><td colspan="4" class="empty">Aucun bail actif.</td></tr>`;
  }
}

/* ------------------------------ Sécurité -------------------------------- */

function renderSecurity() {
  const d = state.data;
  if (!d) return;
  const audit = state.audit || { score: 0, grade: '—', findings: [], counts: {} };
  const findings = [...(audit.findings || [])]
    .sort((a, b) => (SEVERITY_RANK[a.severity] ?? 9) - (SEVERITY_RANK[b.severity] ?? 9));

  setRing('#audit-ring', '#audit-score', audit.score, audit.grade, '#audit-grade');

  const counts = audit.counts || {};
  setText('#audit-summary', findings.length
    ? `${findings.length} point(s) d'attention, dont ${counts.eleve || 0} élevé(s) et ${counts.critique || 0} critique(s).`
    : 'Aucun point d’attention détecté.');

  const countsHost = $('#audit-counts');
  if (countsHost) {
    countsHost.innerHTML = Object.entries({
      critique: counts.critique || 0,
      eleve: counts.eleve || 0,
      moyen: counts.moyen || 0,
      info: counts.info || 0,
    }).map(([sev, n]) =>
      `<span class="count-badge ${sev}">${n} ${SEVERITY_LABEL[sev].toLowerCase()}</span>`).join('');
  }

  const fw = d.firewall;
  renderKv($('#firewall-kv'), [
    ['Pare-feu', yesNo(fw.enabled)],
    ['Politique', esc(fw.policy)],
    ['DMZ', yesNo(fw.dmz_enabled)],
    ['IP DMZ', `<span class="mono">${esc(fw.dmz_ip)}</span>`],
    ['Admin WAN IPv4', fw.wan_v4 === '0' ? '<span class="pill ok">Fermé</span>' : `<span class="pill bad">${esc(fw.wan_v4)}</span>`],
    ['Admin WAN IPv6', fw.wan_v6 === '0' ? '<span class="pill ok">Fermé</span>' : `<span class="pill bad">${esc(fw.wan_v6)}</span>`],
    ['Port admin', esc(fw.admin_port)],
    ['UPnP', `<span class="pill">code ${esc(fw.upnp_code)}</span>`],
  ]);

  renderPortForward();
  renderIpFilter();

  setText('#findings-count', findings.length);
  const host = $('#findings');
  if (host) {
    host.innerHTML = findings.length
      ? findings.map((f) => `
          <article class="finding">
            <div class="finding-head">
              <span class="sev-badge ${esc(f.severity)}">${esc(SEVERITY_LABEL[f.severity] || f.severity)}</span>
              <h4>${esc(f.title)}</h4>
            </div>
            <p>${esc(f.detail)}</p>
            <p class="advice">${esc(f.advice)}</p>
          </article>`).join('')
      : `<p class="empty">Rien à signaler. Continue comme ça.</p>`;
  }
}

function renderPortForward() {
  const host = $('#pf-list');
  if (!host) return;
  const raw = state.data.port_forward || {};
  const keys = Object.keys(raw).filter((k) => k.startsWith('PF_')).sort();
  host.innerHTML = keys.length
    ? keys.map((key) => {
        const e = raw[key] || {};
        const proto = String(e.proto) === '17' ? 'UDP' : 'TCP';
        return `
          <div class="list-item">
            <div class="grow">
              <div class="title mono">${esc(e.inn_ip1)}</div>
              <div class="sub">${proto} · ${esc(e.dst_port1)}${String(e.dst_port2) !== String(e.dst_port1) ? '–' + esc(e.dst_port2) : ''}</div>
            </div>
            <button class="btn small danger" data-write="pf-delete" data-tag="${esc(key)}">Supprimer</button>
          </div>`;
      }).join('')
    : '<p class="empty">Aucune redirection.</p>';
}

function renderIpFilter() {
  const host = $('#ipf-list');
  if (!host) return;
  const raw = state.data.ip_filter || {};
  const keys = Object.keys(raw).filter((k) => k.startsWith('IPF_')).sort();
  host.innerHTML = keys.length
    ? keys.map((key) => {
        const e = raw[key] || {};
        return `
          <div class="list-item">
            <div class="grow">
              <div class="title mono">${esc(e.src_ip || '*')} → ${esc(e.dst_ip || '*')}</div>
              <div class="sub">proto ${esc(e.proto)} · ${esc(e.enable) === '1' ? 'active' : 'inactive'} · ${esc(key)}</div>
            </div>
            <button class="btn small danger" data-write="ipf-delete" data-tag="${esc(key)}">Supprimer</button>
          </div>`;
      }).join('')
    : '<p class="empty">Aucune règle de filtre IP.</p>';
}

/* ------------------------------ Applications ---------------------------- */

function renderApplications() {
  const d = state.data;
  if (!d) return;
  const apps = d.applications || {};
  const sms = apps.sms || {};
  const inbox = Array.isArray(sms.inbox) ? sms.inbox : [];
  const drafts = Array.isArray(sms.drafts) ? sms.drafts : [];

  setText('#sms-count', inbox.length);
  const inboxHost = $('#sms-inbox');
  if (inboxHost) {
    inboxHost.innerHTML = inbox.length
      ? inbox.map((m) => `
          <div class="list-item">
            <div class="grow">
              <div class="title">${esc(m.phone)} ${String(m.read) === '0' ? '<span class="pill warn">non lu</span>' : ''}</div>
              <div class="sub">${esc(m.msg)}</div>
              <div class="sub">${esc(m.time)}</div>
            </div>
            <div class="settings-links">
              <button class="btn small" data-write="sms-read" data-tag="${esc(m.tag)}">Lu</button>
              <button class="btn small danger" data-write="sms-delete" data-tag="${esc(m.tag)}">Supprimer</button>
            </div>
          </div>`).join('')
      : '<p class="empty">Aucun message.</p>';
  }

  const draftHost = $('#sms-drafts');
  if (draftHost) {
    draftHost.innerHTML = drafts.length
      ? drafts.map((m) => `
          <div class="list-item">
            <div class="grow">
              <div class="title">${esc(m.phone || '(sans destinataire)')}</div>
              <div class="sub">${esc(m.msg)}</div>
            </div>
            <div class="settings-links">
              <button class="btn small" data-draft="${esc(m.tag)}">Reprendre</button>
              <button class="btn small danger" data-write="sms-draft-delete" data-tag="${esc(m.tag)}">Supprimer</button>
            </div>
          </div>`).join('')
      : '<p class="empty">Aucun brouillon.</p>';
  }

  const cap = sms.capacity || {};
  setText('#sms-capacity', cap.total ? `Stockage SMS : ${cap.used ?? '0'} / ${cap.total}` : '—');

  const ussd = apps.ussd || {};
  setText('#ussd-state', ussd.state || '—');
  setText('#ussd-result', ussd.response || '—');

  const diag = apps.diagnostics || {};
  const out = $('#diag-out');
  if (out) {
    const ping = diag.ping;
    const trace = diag.traceroute;
    const has = (v) => v && (typeof v !== 'object' || Object.keys(v).length);
    out.textContent = has(ping) || has(trace)
      ? JSON.stringify({ ping, traceroute: trace }, null, 2)
      : 'Aucun résultat de diagnostic disponible.';
  }
}

/* ------------------------------ Système --------------------------------- */

function renderSystem() {
  const d = state.data;
  if (!d) return;
  const { info, meta, system } = d;

  renderKv($('#system-kv'), [
    ['Modèle', esc(info.model)],
    ['Firmware', esc(info.firmware)],
    ['Révision', esc(info.revision)],
    ['Modem', `<span class="mono">${esc(info.modem)}</span>`],
    ['Matériel', esc(info.hardware)],
    ['MAC LAN', `<span class="mono">${esc(info.mac_lan)}</span>`],
    ['Numéro de série', `<span class="mono">${esc(info.serial)}</span>`],
  ]);

  renderKv($('#session-kv'), [
    ['Mode', meta.mode === 'demo' ? '<span class="pill warn">Démo</span>' : '<span class="pill ok">Live</span>'],
    ['Routeur', `<span class="mono">${esc(meta.host)}</span>`],
    ['Écritures', meta.allow_write ? '<span class="pill ok">Autorisées</span>' : '<span class="pill">Désactivées</span>'],
    ['Dernière synchro', state.lastUpdate ? new Date(state.lastUpdate).toLocaleString('fr-FR') : '—'],
    ['API', 'dlinkctl 0.4'],
  ]);

  const t = system && system.time ? system.time : {};
  const dt = t.datetime || {};
  const clock = dt.year ? `${dt.year}-${pad2(dt.month)}-${pad2(dt.day)} ${pad2(dt.hour)}:${pad2(dt.minute)}:${pad2(dt.second || 0)}` : '—';
  const clockEl = $('#f-time-date');
  if (clockEl && document.activeElement !== clockEl && !clockEl.value) {
    clockEl.placeholder = clock;
  }
}

function pad2(v) { return String(v ?? '0').padStart(2, '0'); }

/* ------------------------------ Routeurs -------------------------------- */

function routerProfiles() {
  const p = state.data && state.data.profiles;
  return p && Array.isArray(p.profiles) ? p.profiles : [];
}

function renderRouters() {
  const d = state.data;
  if (!d) return;
  const list = routerProfiles();
  const active = list.find((p) => p.active) || {};
  const meta = d.meta || {};

  setText('#router-count', String(list.length));
  const pill = $('#router-active-pill');
  if (pill) {
    pill.textContent = active.demo ? 'Démo' : (active.id ? 'Live' : '—');
    pill.className = `pill ${active.demo ? 'warn' : 'ok'}`;
  }

  renderKv($('#router-active-kv'), [
    ['Profil', esc(active.name || '—')],
    ['Adresse', `<span class="mono">${esc(active.host || '—')}</span>`],
    ['Utilisateur', esc(active.user || '—')],
    ['Mot de passe', active.has_password ? '<span class="pill ok">Enregistré</span>' : '<span class="pill warn">Absent</span>'],
    ['Écritures', meta.allow_write
      ? '<span class="pill ok">Autorisées</span>'
      : (meta.writes_permitted === false
        ? '<span class="pill">Flag --allow-write absent</span>'
        : '<span class="pill warn">Profil en lecture seule</span>')],
  ]);

  const host = $('#router-list');
  if (host) {
    host.innerHTML = list.length
      ? list.map((p) => `
          <div class="list-item">
            <div class="grow">
              <div class="title">${esc(p.name)} ${p.active ? '<span class="pill ok">Actif</span>' : ''}${p.demo ? ' <span class="pill warn">Démo</span>' : ''}</div>
              <div class="sub mono">${esc(p.host || '—')} · ${esc(p.user || '—')}</div>
              <div class="sub">${p.allow_write ? 'Écritures autorisées' : 'Lecture seule'} · ${p.has_password ? 'mot de passe enregistré' : 'sans mot de passe'}</div>
            </div>
            <div class="row-actions">
              ${p.active ? '' : `<button class="btn small primary" data-profile-action="activate" data-id="${esc(p.id)}">Activer</button>`}
              <button class="btn small" data-profile-action="edit" data-id="${esc(p.id)}">Modifier</button>
              ${p.active ? '' : `<button class="btn small danger" data-profile-action="delete" data-id="${esc(p.id)}">Supprimer</button>`}
            </div>
          </div>`).join('')
      : '<p class="empty">Aucun routeur enregistré.</p>';
  }

  // Ne réécrit pas un formulaire en cours d'édition.
  const idField = $('#f-router-id');
  if (idField && !idField.value) {
    setVal('f-router-host', meta.host || '');
    setVal('f-router-user', meta.user || '');
  }
}

function resetRouterForm() {
  setVal('f-router-id', '');
  setVal('f-router-name', '');
  setVal('f-router-host', (state.data && state.data.meta && state.data.meta.host) || '');
  setVal('f-router-user', (state.data && state.data.meta && state.data.meta.user) || '');
  setVal('f-router-password', '');
  setChecked('f-router-demo', !!(state.data && state.data.meta && state.data.meta.mode === 'demo'));
  setChecked('f-router-allow', true);
  setText('#router-form-title', 'Ajouter un routeur');
  const cancel = $('#router-form-cancel');
  if (cancel) cancel.classList.add('hidden');
}

function editRouter(id) {
  const profile = routerProfiles().find((p) => String(p.id) === String(id));
  if (!profile) return;
  setVal('f-router-id', profile.id);
  setVal('f-router-name', profile.name);
  setVal('f-router-host', profile.host);
  setVal('f-router-user', profile.user);
  setVal('f-router-password', '');
  setChecked('f-router-demo', profile.demo);
  setChecked('f-router-allow', profile.allow_write);
  setText('#router-form-title', `Modifier « ${profile.name} »`);
  const cancel = $('#router-form-cancel');
  if (cancel) cancel.classList.remove('hidden');
  const card = $('#router-form-title');
  if (card && card.scrollIntoView) card.scrollIntoView({ behavior: 'smooth', block: 'center' });
}

async function profileAction(name, button) {
  const id = button.dataset.id || '';
  try {
    if (name === 'save') {
      const body = {
        name: val('f-router-name').trim(),
        host: val('f-router-host').trim(),
        user: val('f-router-user').trim(),
        demo: checked('f-router-demo'),
        allow_write: checked('f-router-allow'),
      };
      const password = val('f-router-password');
      if (password) body.password = password;
      if (!body.name) { toast('Nom du profil requis', 'error'); return; }
      const current = id ? `/api/v1/profiles/${encodeURIComponent(id)}` : '/api/v1/profiles';
      await apiWrite(current, id ? 'PUT' : 'POST', body);
      toast('Profil enregistré', 'ok');
      resetRouterForm();
      await loadAll({ forceForms: true });
      return;
    }
    if (name === 'edit') { editRouter(id); return; }
    if (name === 'activate') {
      if (!window.confirm('Basculer le contrôleur sur ce routeur ? La session actuelle sera fermée.')) return;
      const res = await apiWrite(`/api/v1/profiles/${encodeURIComponent(id)}/activate`, 'POST', {});
      toast('Routeur actif : ' + ((res.profile && res.profile.name) || id), 'ok');
      resetRouterForm();
      await loadAll({ skeleton: true, forceForms: true });
      return;
    }
    if (name === 'delete') {
      const profile = routerProfiles().find((p) => String(p.id) === String(id));
      if (!window.confirm(`Supprimer le profil « ${profile ? profile.name : id} » ?`)) return;
      await api(`/api/v1/profiles/${encodeURIComponent(id)}`, { method: 'DELETE' });
      toast('Profil supprimé', 'ok');
      resetRouterForm();
      await loadAll({ forceForms: true });
    }
  } catch (e) {
    toast(e.message, 'error');
  }
}

/* ------------------------------ Journal --------------------------------- */

async function loadJournal() {
  const host = $('#journal-list');
  if (host) host.innerHTML = '<p class="empty">Chargement…</p>';
  try {
    const res = await api('/api/v1/journal?limit=300');
    state.journal = res.entries || [];
    state.journalTotal = res.total || state.journal.length;
    renderJournal();
  } catch (e) {
    if (host) host.innerHTML = `<p class="empty">${esc(e.message)}</p>`;
    toast(e.message, 'error');
  }
}

function renderJournal() {
  const host = $('#journal-list');
  setText('#journal-count', `${state.journalTotal} entrée(s)`);
  if (!host) return;
  if (!state.journal || !state.journal.length) {
    host.innerHTML = '<p class="empty">Aucune écriture journalisée pour le moment.</p>';
    return;
  }
  const entries = [...state.journal].reverse();
  host.innerHTML = entries.map((e) => {
    const detail = e.detail ? JSON.stringify(e.detail) : '';
    return `
      <div class="journal-entry">
        <div class="when">${esc(fmtTime(e.ts))}</div>
        <div class="what">
          <div class="action">${esc(e.action || e.raw || 'entrée')}</div>
          ${detail ? `<div class="detail">${esc(detail)}</div>` : ''}
        </div>
      </div>`;
  }).join('');
}

/* ------------------------------ Formulaires ----------------------------- */

function populateForms() {
  const d = state.data;
  if (!d) return;
  const wifi = d.wifi;
  const raw = ap1Raw();

  // Wi-Fi radio
  const chan = $('#f-wifi-channel');
  if (chan && !chan.options.length) {
    chan.innerHTML = '<option value="0">Auto</option>' +
      Array.from({ length: 13 }, (_, i) => `<option value="${i + 1}">${i + 1}</option>`).join('');
  }
  setChecked('f-wifi-enable', wifi.enabled);
  setVal('f-wifi-channel', wifi.channel === '0' ? '0' : (wifi.channel || '1'));
  setVal('f-wifi-mode', raw.bm_wlan_mode ?? '2');
  setVal('f-wifi-width', raw.ch_width ?? '1');

  // Wi-Fi security
  setVal('f-wifi-ssid', wifi.ssid);
  setChecked('f-wifi-hidden', wifi.hidden);
  setVal('f-wifi-security', wifi.security_code || '3');
  setVal('f-wifi-wpa-auth', wifi.wpa_auth_code || '5');
  setVal('f-wifi-pass', '');
  setVal('f-wifi-wep', '');

  // WPS
  setChecked('f-wps-enable', wifi.wps_enabled);
  const wpsRaw = wifi.wps && wifi.wps.raw ? wifi.wps.raw : {};
  setVal('f-wps-pin-mode', wpsRaw.use_pin_mode ?? '0');
  setVal('f-wps-pin', wifi.wps_pin || '');

  // MAC filter
  const macMode = Array.isArray(wifi.mac_filter) && wifi.mac_filter[0] ? String(wifi.mac_filter[0].mode) : '0';
  setVal('f-mac-mode', macMode === '0' ? '0' : '2');

  // Internet
  const common = (d.apn && d.apn.common) || {};
  setChecked('f-inet-auto', String(common.auto_conx) === '1');
  setChecked('f-inet-roaming', String(common.roaming_conx) === '1');
  setVal('f-inet-netpref', common.netpref_value ?? '0');

  const profiles = (d.apn && d.apn.profiles) || [];
  const profileSel = $('#f-apn-profile');
  if (profileSel) {
    const current = profileSel.value;
    profileSel.innerHTML = profiles.length
      ? profiles.map((p) => `<option value="${esc(p.name)}">${esc(p.name)} · ${esc(p.apn || '(vide)')}</option>`).join('')
      : '<option value="APN_0">APN_0</option>';
    if (current && profiles.some((p) => p.name === current)) profileSel.value = current;
    fillApnFromProfile();
  }

  // LAN
  setVal('f-lan-ip', d.lan.ip);
  setVal('f-lan-mask', d.lan.mask);
  setChecked('f-lan-dhcp', d.lan.dhcp_enabled);
  setVal('f-lan-start', d.lan.start_ip);
  setVal('f-lan-pool', d.lan.pool_size);

  // Sécurité
  const fw = d.firewall;
  setChecked('f-fw-enabled', fw.enabled);
  setVal('f-fw-policy', fw.policy ?? '0');
  setChecked('f-dmz-enabled', fw.dmz_enabled);
  setVal('f-dmz-ip', fw.dmz_ip);
  setVal('f-wan-allow', fw.wan_v4 === '0' ? '0' : '1');
  setVal('f-wan-port', fw.admin_port || '80');
  setVal('f-upnp-enable', fw.upnp_code || '0');

  const url = d.url_filter || {};
  setChecked('f-url-enabled', String(url.enable) === '1');
  setVal('f-url-keywords', url.keyword || '');

  // Système
  const sys = d.system || {};
  const time = sys.time || {};
  const sntp = time.SNTP || {};
  setChecked('f-sntp-enable', String(sntp.enable) === '1');
  setVal('f-timezone', sntp.timezone ?? '1');
  setVal('f-sntp-server', sntp.server1 || '');
  const dt = time.datetime || {};
  if (document.activeElement !== $('#f-time-date')) {
    setVal('f-time-date', dt.year ? `${dt.year}-${pad2(dt.month)}-${pad2(dt.day)} ${pad2(dt.hour)}:${pad2(dt.minute)}:${pad2(dt.second || 0)}` : '');
  }

  const acc = sys.account || {};
  setVal('f-acc-user', acc.username || '');
  setVal('f-acc-pass', '');
  setVal('f-acc-timeout', acc.login_timeout || '10');

  const power = (sys.power && sys.power.PWRMGR) || {};
  setChecked('f-power-enable', String(power.enable) === '1');
  setVal('f-power-time', power.time ?? '10');
  const lcd = (sys.lcd && sys.lcd.lcd_status) || {};
  setChecked('f-lcd-enable', String(lcd.enable) === '1');

  setVal('f-language', (acc.language ?? '0'));
}

function fillApnFromProfile() {
  const d = state.data;
  if (!d) return;
  const name = val('f-apn-profile') || 'APN_0';
  const p = ((d.apn && d.apn.profiles) || []).find((x) => x.name === name);
  if (!p) return;
  setVal('f-apn-name', p.apn || '');
  setVal('f-apn-username', p.username || '');
  setVal('f-apn-password', '');
  setVal('f-apn-auth', p.auth ?? '0');
  setVal('f-apn-pdp', p.pdp_type ?? '0');
}

/* ------------------------------ Confirmation ---------------------------- */

function confirmDialog({ title, warning, expires }) {
  return new Promise((resolve) => {
    const host = $('#modal-host');
    if (!host) { resolve(false); return; }
    host.innerHTML = `
      <div class="modal-backdrop">
        <div class="modal" role="dialog" aria-modal="true">
          <h3>${icon('i-alert')}${esc(title)}</h3>
          <p class="warning">${esc(warning)}</p>
          <p class="countdown">Jeton à usage unique, valable ${Number(expires) || 120} secondes.</p>
          <div class="form-actions">
            <button class="btn danger" id="modal-confirm">Confirmer</button>
            <button class="btn" id="modal-cancel">Annuler</button>
          </div>
        </div>
      </div>`;
    let done = false;
    const close = (ok) => {
      if (done) return;
      done = true;
      host.innerHTML = '';
      resolve(ok);
    };
    $('#modal-confirm').addEventListener('click', () => close(true));
    $('#modal-cancel').addEventListener('click', () => close(false));
    host.querySelector('.modal-backdrop').addEventListener('click', (e) => {
      if (e.target.classList.contains('modal-backdrop')) close(false);
    });
    document.addEventListener('keydown', function onKey(e) {
      if (e.key === 'Escape') { document.removeEventListener('keydown', onKey); close(false); }
      if (e.key === 'Enter' && document.activeElement === $('#modal-confirm')) { document.removeEventListener('keydown', onKey); close(true); }
    });
  });
}

async function confirmedAction({ action, title, warning, payload }) {
  const prep = await api(`/api/v1/actions/${encodeURIComponent(action)}/prepare`, { method: 'POST' });
  const ok = await confirmDialog({
    title,
    warning: prep.warning || warning,
    expires: prep.expires_in_seconds,
  });
  if (!ok) { toast('Action annulée', 'info'); return false; }
  await apiWrite(`/api/v1/actions/${encodeURIComponent(action)}/commit`, 'POST', {
    confirm_token: prep.confirm_token,
    payload: payload || null,
  });
  toast('Action exécutée avec succès', 'ok');
  return true;
}

/* ------------------------------ Écritures ------------------------------- */

async function refreshAndToast(message) {
  toast(message || 'Modification enregistrée', 'ok');
  await loadAll({ forceForms: true });
}

async function writeAction(name, button) {
  if (name === 'op-scan') {
    try {
      await apiWrite('/api/v1/internet/operators/scan', 'POST', {});
      toast('Recherche des réseaux lancée', 'ok');
      setTimeout(() => loadAll(), 1500);
    } catch (e) { toast(e.message, 'error'); }
    return;
  }
  if (!writesEnabled()) { toast('Écritures désactivées (--allow-write)', 'error'); return; }
  if (button && button.disabled) return;

  try {
    switch (name) {
      case 'wifi-radio':
        await apiWrite('/api/v1/wifi/radio', 'PUT', {
          enable: checked('f-wifi-enable'),
          channel: num('f-wifi-channel'),
          mode: num('f-wifi-mode'),
          width: num('f-wifi-width'),
        });
        await refreshAndToast('Radio Wi-Fi mise à jour');
        break;

      case 'wifi-security': {
        const payload = {
          ssid: val('f-wifi-ssid'),
          hidden: checked('f-wifi-hidden'),
          security: num('f-wifi-security'),
          wpa_auth: num('f-wifi-wpa-auth'),
          passphrase: val('f-wifi-pass'),
          wep_key: val('f-wifi-wep'),
        };
        const done = await confirmedAction({
          action: 'wifi.security',
          title: 'Modifier la sécurité Wi-Fi',
          warning: 'Tous les appareils devront se reconnecter avec le nouveau SSID ou mot de passe.',
          payload,
        });
        if (done) await loadAll({ forceForms: true });
        break;
      }

      case 'wifi-genkey':
        await apiWrite('/api/v1/wifi/password/generate', 'POST', {});
        await loadAll({ forceForms: true });
        toast('Nouvelle clé Wi-Fi générée', 'ok');
        break;

      case 'wps-save':
        await apiWrite('/api/v1/wifi/wps', 'PUT', {
          enable: checked('f-wps-enable'),
          use_pin_mode: num('f-wps-pin-mode'),
          pin: val('f-wps-pin'),
        });
        await refreshAndToast('WPS mis à jour');
        break;

      case 'wps-pbc':
        await apiWrite('/api/v1/wifi/wps/start', 'POST', { mode: 'pbc' });
        toast('Session WPS PBC démarrée', 'ok');
        break;

      case 'wps-pin-start':
        await apiWrite('/api/v1/wifi/wps/start', 'POST', { mode: 'pin', pin: val('f-wps-pin') });
        toast('Session WPS PIN démarrée', 'ok');
        break;

      case 'wps-stop':
        await apiWrite('/api/v1/wifi/wps/stop', 'POST', {});
        toast('Session WPS arrêtée', 'ok');
        break;

      case 'mac-save':
        await apiWrite('/api/v1/wifi/mac-filter', 'PUT', { mode: num('f-mac-mode') });
        await refreshAndToast('Mode du filtre MAC enregistré');
        break;

      case 'mac-add':
        if (!val('f-mac-addr')) { toast('Adresse MAC requise', 'error'); return; }
        await apiWrite('/api/v1/wifi/mac-filter/entries', 'POST', {
          mac: val('f-mac-addr'),
          type: val('f-mac-type'),
        });
        await refreshAndToast('Adresse ajoutée au filtre');
        break;

      case 'mac-delete':
        await api(`/api/v1/wifi/mac-filter/entries/${encodeURIComponent(button.dataset.tag)}`, { method: 'DELETE' });
        await refreshAndToast('Adresse retirée du filtre');
        break;

      case 'mac-block': {
        const mac = button.dataset.mac;
        if (!window.confirm(`Bloquer l'appareil ${mac} ? Il sera ajouté à la liste noire et le filtrage MAC sera activé.`)) return;
        await apiWrite('/api/v1/wifi/mac-filter/block', 'POST', { mac });
        await refreshAndToast('Appareil bloqué');
        break;
      }

      case 'mac-unblock': {
        const mac = button.dataset.mac;
        await apiWrite('/api/v1/wifi/mac-filter/unblock', 'POST', { mac });
        await refreshAndToast('Appareil débloqué');
        break;
      }

      case 'inet-connect':
        await apiWrite('/api/v1/internet/connect', 'POST', { interface: 'lte' });
        await refreshAndToast('Connexion demandée');
        break;

      case 'inet-disconnect':
        await apiWrite('/api/v1/internet/disconnect', 'POST', { interface: 'lte' });
        await refreshAndToast('Déconnexion demandée');
        break;

      case 'usage-reset':
        if (!window.confirm('Réinitialiser le compteur de consommation ?')) return;
        await apiWrite('/api/v1/internet/usage/reset', 'POST', {});
        await refreshAndToast('Consommation réinitialisée');
        break;

      case 'inet-cnmode':
        await apiWrite('/api/v1/internet/connect-mode', 'PUT', {
          auto_connect: checked('f-inet-auto'),
          roaming: checked('f-inet-roaming'),
          netpref: val('f-inet-netpref'),
        });
        await refreshAndToast('Mode de connexion enregistré');
        break;

      case 'apn-save':
        await apiWrite('/api/v1/internet/apn', 'PUT', {
          profile: val('f-apn-profile'),
          apn: val('f-apn-name'),
          username: val('f-apn-username'),
          password: val('f-apn-password'),
          auth: num('f-apn-auth'),
          pdp_type: num('f-apn-pdp'),
        });
        await refreshAndToast('Profil APN enregistré');
        break;

      case 'op-apply': {
        const idx = parseInt(button.dataset.idx, 10);
        const op = operatorItems()[idx];
        if (!op) { toast('Réseau introuvable', 'error'); return; }
        await apiWrite('/api/v1/internet/operator', 'PUT', {
          sel_mode: 1,
          name: op.opname || op.oper_name || '',
          mcc: parseInt(op.mcc, 10) || 0,
          mnc: parseInt(op.mnc, 10) || 0,
          rat: op.rat || '0x02',
        });
        await refreshAndToast('Opérateur sélectionné');
        break;
      }

      case 'pin-apply':
        await apiWrite('/api/v1/internet/sim/pin', 'POST', {
          action: val('f-pin-action'),
          pin: val('f-pin-code'),
          puk: val('f-pin-puk'),
          new_pin: val('f-pin-new'),
        });
        await refreshAndToast('Commande PIN envoyée');
        break;

      case 'lan-save':
        if (!window.confirm('Modifier le réseau local peut couper la connexion. Continuer ?')) return;
        await apiWrite('/api/v1/lan', 'PUT', {
          ip: val('f-lan-ip'),
          mask: num('f-lan-mask'),
          dhcp_enabled: checked('f-lan-dhcp'),
          start_ip: val('f-lan-start'),
          pool_size: num('f-lan-pool'),
        });
        await refreshAndToast('Configuration LAN enregistrée');
        break;

      case 'fw-save':
        await apiWrite('/api/v1/firewall', 'PUT', {
          enabled: checked('f-fw-enabled'),
          policy: num('f-fw-policy'),
        });
        await refreshAndToast('Pare-feu enregistré');
        break;

      case 'dmz-save':
        await apiWrite('/api/v1/firewall/dmz', 'PUT', {
          enabled: checked('f-dmz-enabled'),
          ip: val('f-dmz-ip'),
        });
        await refreshAndToast('DMZ enregistrée');
        break;

      case 'wan-save':
        if (val('f-wan-allow') !== '0' && !window.confirm('Ouvrir l’administration sur le WAN expose le routeur à Internet. Continuer ?')) return;
        await apiWrite('/api/v1/firewall/wan-access', 'PUT', {
          allow: num('f-wan-allow'),
          port: num('f-wan-port'),
        });
        await refreshAndToast('Accès WAN enregistré');
        break;

      case 'upnp-save':
        await apiWrite('/api/v1/firewall/upnp', 'PUT', { enable: num('f-upnp-enable') });
        await refreshAndToast('UPnP enregistré');
        break;

      case 'url-save':
        await apiWrite('/api/v1/firewall/url-filter', 'PUT', {
          enabled: checked('f-url-enabled'),
          keyword: val('f-url-keywords'),
        });
        await refreshAndToast('Filtre d’URL enregistré');
        break;

      case 'pf-add':
        await apiWrite('/api/v1/firewall/port-forward', 'POST', {
          ip: val('f-pf-ip'),
          protocol: num('f-pf-proto'),
          port1: num('f-pf-port1'),
          port2: num('f-pf-port2') || num('f-pf-port1'),
        });
        await refreshAndToast('Redirection ajoutée');
        break;

      case 'pf-delete':
        await api(`/api/v1/firewall/port-forward/${encodeURIComponent(button.dataset.tag)}`, { method: 'DELETE' });
        await refreshAndToast('Redirection supprimée');
        break;

      case 'ipf-add':
        await apiWrite('/api/v1/firewall/ip-filter', 'POST', {
          section: 'IPF_0',
          src_ip: val('f-ipf-src'),
          src_ip_subnet: val('f-ipf-srcmask') || '255.255.255.255',
          dst_ip: val('f-ipf-dst'),
          dst_ip_subnet: val('f-ipf-dstmask') || '255.255.255.255',
          src_port1: num('f-ipf-sport1'),
          src_port2: num('f-ipf-sport2'),
          dst_port1: num('f-ipf-dport1'),
          dst_port2: num('f-ipf-dport2'),
          protocol: num('f-ipf-proto'),
          enabled: checked('f-ipf-enabled'),
        });
        await refreshAndToast('Règle ajoutée');
        break;

      case 'ipf-delete':
        await api(`/api/v1/firewall/ip-filter/${encodeURIComponent(button.dataset.tag)}`, { method: 'DELETE' });
        await refreshAndToast('Règle supprimée');
        break;

      case 'time-date':
        if (!val('f-time-date')) { toast('Date requise', 'error'); return; }
        await apiWrite('/api/v1/system/time', 'PUT', { date: val('f-time-date') });
        await refreshAndToast('Date et heure réglées');
        break;

      case 'time-ntp':
        await apiWrite('/api/v1/system/time', 'PUT', {
          enable: checked('f-sntp-enable'),
          timezone: num('f-timezone'),
          server1: val('f-sntp-server'),
        });
        await refreshAndToast('Configuration NTP enregistrée');
        break;

      case 'acc-save':
        if (!val('f-acc-user')) { toast('Identifiant requis', 'error'); return; }
        await apiWrite('/api/v1/system/account', 'PUT', {
          username: val('f-acc-user'),
          password: val('f-acc-pass') || undefined,
          login_timeout: num('f-acc-timeout'),
        });
        await refreshAndToast('Compte administrateur enregistré');
        break;

      case 'lang-save':
        await apiWrite('/api/v1/system/language', 'PUT', { language: num('f-language') });
        await refreshAndToast('Langue enregistrée');
        break;

      case 'power-save':
        await apiWrite('/api/v1/system/power-saving', 'PUT', {
          enable: checked('f-power-enable'),
          time: num('f-power-time'),
        });
        await refreshAndToast('Économie d’énergie enregistrée');
        break;

      case 'lcd-save':
        await apiWrite('/api/v1/system/lcd', 'PUT', { enable: checked('f-lcd-enable') });
        await refreshAndToast('Afficheur enregistré');
        break;

      case 'backup':
        await apiWrite('/api/v1/system/backup', 'POST', {});
        toast('Sauvegarde demandée', 'ok');
        break;

      case 'fw-upload':
        await uploadFile('firmware');
        break;

      case 'restore':
        await uploadFile('restore');
        break;

      case 'reboot': {
        const done = await confirmedAction({
          action: 'system.reboot',
          title: 'Redémarrer le routeur',
          warning: 'Le réseau sera coupé pendant quelques minutes.',
        });
        if (done) { setMode('error'); setText('#mode-text', 'Redémarrage…'); }
        break;
      }

      case 'factory-reset': {
        const done = await confirmedAction({
          action: 'system.factory-reset',
          title: 'Réinitialisation usine',
          warning: 'Toute la configuration sera effacée : SSID, mot de passe admin, APN, pare-feu.',
        });
        if (done) { setMode('error'); setText('#mode-text', 'Réinitialisation…'); }
        break;
      }

      case 'sms-send':
        if (!val('f-sms-phones') || !val('f-sms-msg')) { toast('Destinataire et message requis', 'error'); return; }
        await apiWrite('/api/v1/apps/sms/send', 'POST', {
          phones: val('f-sms-phones'),
          message: val('f-sms-msg'),
        });
        setVal('f-sms-msg', '');
        await refreshAndToast('SMS envoyé');
        break;

      case 'sms-draft':
        if (!val('f-sms-msg')) { toast('Message requis', 'error'); return; }
        await apiWrite('/api/v1/apps/sms/drafts', 'POST', {
          phones: val('f-sms-phones'),
          message: val('f-sms-msg'),
        });
        setVal('f-sms-msg', '');
        await refreshAndToast('Brouillon enregistré');
        break;

      case 'sms-read':
        await apiWrite(`/api/v1/apps/sms/${encodeURIComponent(button.dataset.tag)}/read`, 'POST', {});
        await refreshAndToast('Message marqué comme lu');
        break;

      case 'sms-delete':
        await api(`/api/v1/apps/sms/${encodeURIComponent(button.dataset.tag)}`, { method: 'DELETE' });
        await refreshAndToast('Message supprimé');
        break;

      case 'sms-draft-delete':
        await api(`/api/v1/apps/sms/drafts/${encodeURIComponent(button.dataset.tag)}`, { method: 'DELETE' });
        await refreshAndToast('Brouillon supprimé');
        break;

      case 'ussd-send':
        if (!val('f-ussd-code')) { toast('Code USSD requis', 'error'); return; }
        await apiWrite('/api/v1/apps/ussd/send', 'POST', { code: val('f-ussd-code') });
        await refreshAndToast('Code USSD envoyé');
        break;

      case 'ussd-cancel':
        await apiWrite('/api/v1/apps/ussd/cancel', 'POST', {});
        await refreshAndToast('Session USSD annulée');
        break;

      case 'journal-refresh':
        await loadJournal();
        break;

      default:
        toast(`Action inconnue : ${name}`, 'error');
    }
  } catch (e) {
    toast(e.message, 'error');
  }
}

async function uploadFile(kind) {
  const input = kind === 'firmware' ? $('#f-firmware') : $('#f-restore');
  if (!input || !input.files || !input.files[0]) {
    toast('Choisis un fichier', 'error');
    return;
  }
  const file = input.files[0];
  const label = kind === 'firmware' ? 'le firmware' : 'la configuration';
  if (!window.confirm(`Téléverser ${label} « ${file.name} » ? Le routeur redémarrera peut-être.`)) return;

  const path = kind === 'firmware'
    ? '/api/v1/system/firmware/upload'
    : '/api/v1/system/restore';
  const tauri = tauriCore();
  if (tauri) {
    const data = Array.from(new Uint8Array(await file.arrayBuffer()));
    const res = await tauri.invoke('upload_proxy', { path, filename: file.name, data });
    if (res && res.status >= 400) throw new Error(apiError(res.status, res.body));
    toast(kind === 'firmware' ? 'Firmware téléversé' : 'Configuration restaurée', 'ok');
    return;
  }
  const res = await fetch(path, {
    method: 'POST',
    headers: { 'x-filename': file.name },
    body: file,
  });
  let body = null;
  try { body = await res.json(); } catch (_) { /* ignore */ }
  if (!res.ok) throw new Error(apiError(res.status, body));
  toast(kind === 'firmware' ? 'Firmware téléversé' : 'Configuration restaurée', 'ok');
}

/* ------------------------------ Navigation ------------------------------ */

function go(page, scroll = true) {
  if (!PAGE_META[page]) page = 'dashboard';
  state.page = page;
  $$('.nav-link').forEach((b) => b.classList.toggle('active', b.dataset.page === page));
  $$('.page').forEach((p) => p.classList.toggle('active', p.id === `page-${page}`));
  const [title, subtitle] = PAGE_META[page];
  setText('#page-title', title);
  setText('#page-subtitle', subtitle);
  if (page === 'journal') loadJournal();
  if (scroll) {
    window.scrollTo({ top: 0, behavior: 'smooth' });
    history.replaceState(null, '', `#${page}`);
  }
}

/* ------------------------------ Actions UI ------------------------------ */

async function togglePassword() {
  if (state.revealPwd) {
    state.revealPwd = false;
    renderWifi();
    return;
  }
  try {
    const r = await api('/api/wifi?reveal=1');
    state.pwd = r.wifi.password;
    state.revealPwd = true;
    renderWifi();
  } catch (e) {
    toast(e.message, 'error');
  }
}

async function copyPassword() {
  if (state.revealPwd && state.pwd) {
    copyText(state.pwd);
    return;
  }
  try {
    const r = await api('/api/wifi?reveal=1');
    state.pwd = r.wifi.password;
    state.revealPwd = true;
    renderWifi();
    copyText(state.pwd);
  } catch (e) {
    toast(e.message, 'error');
  }
}

async function toggleIds() {
  if (state.revealIds) {
    state.revealIds = false;
    state.ids = null;
    renderInternet();
    return;
  }
  try {
    const r = await api('/api/info?reveal=1');
    state.ids = r.info;
    state.revealIds = true;
    renderInternet();
  } catch (e) {
    toast(e.message, 'error');
  }
}

async function logout() {
  if (!window.confirm('Fermer la session administrateur du routeur ?')) return;
  try {
    await api('/api/logout', { method: 'POST' });
    toast('Session fermée', 'ok');
    setMode('error');
    setText('#mode-text', 'Déconnecté');
  } catch (e) {
    toast(e.message, 'error');
  }
}

/* ------------------------------ Thème ----------------------------------- */

function applyTheme(theme) {
  document.documentElement.dataset.theme = theme;
  localStorage.setItem('dlinkctl-theme', theme);
  const btn = $('#theme');
  if (btn) {
    btn.innerHTML = icon(theme === 'dark' ? 'i-sun' : 'i-moon');
    btn.title = theme === 'dark' ? 'Passer en thème clair' : 'Passer en thème sombre';
  }
}

function initTheme() {
  const forced = new URLSearchParams(location.search).get('theme');
  const saved = localStorage.getItem('dlinkctl-theme');
  const prefersLight = window.matchMedia('(prefers-color-scheme: light)').matches;
  const theme = forced === 'dark' || forced === 'light'
    ? forced
    : (saved || (prefersLight ? 'light' : 'dark'));
  applyTheme(theme);
}

/* ------------------------------ Événements ------------------------------ */

function bindEvents() {
  $$('.nav-link').forEach((btn) => {
    btn.addEventListener('click', () => go(btn.dataset.page));
  });

  $$('[data-goto]').forEach((btn) => {
    btn.addEventListener('click', () => go(btn.dataset.goto));
  });

  const theme = $('#theme');
  if (theme) theme.addEventListener('click', () => {
    const next = document.documentElement.dataset.theme === 'dark' ? 'light' : 'dark';
    applyTheme(next);
  });

  const refresh = $('#refresh');
  if (refresh) refresh.addEventListener('click', () => loadAll({ forceForms: true }));

  const reveal = $('#reveal-password');
  if (reveal) reveal.addEventListener('click', togglePassword);

  const copyPwd = $('#copy-password');
  if (copyPwd) copyPwd.addEventListener('click', copyPassword);

  const ids = $('#reveal-ids');
  if (ids) ids.addEventListener('click', toggleIds);

  const search = $('#client-search');
  if (search) search.addEventListener('input', (e) => {
    state.filter = e.target.value;
    renderDevices();
    applyWriteState();
  });

  const profile = $('#f-apn-profile');
  if (profile) profile.addEventListener('change', fillApnFromProfile);

  const journalBtn = $('#journal-refresh');
  if (journalBtn) journalBtn.addEventListener('click', loadJournal);

  const routerCancel = $('#router-form-cancel');
  if (routerCancel) routerCancel.addEventListener('click', resetRouterForm);

  const diagBtn = $('#diag-refresh');
  if (diagBtn) diagBtn.addEventListener('click', () => loadAll());

  // Écritures : tous les boutons portent data-write.
  document.addEventListener('click', async (e) => {
    const btn = e.target.closest('[data-write]');
    if (btn) {
      e.preventDefault();
      await writeAction(btn.dataset.write, btn);
      return;
    }
    const prof = e.target.closest('[data-profile-action]');
    if (prof) {
      e.preventDefault();
      await profileAction(prof.dataset.profileAction, prof);
      return;
    }
    const copy = e.target.closest('[data-copy]');
    if (copy) { copyText(copy.dataset.copy); return; }
    const draft = e.target.closest('[data-draft]');
    if (draft) {
      const drafts = (state.data.applications.sms.drafts || []);
      const item = drafts.find((m) => String(m.tag) === String(draft.dataset.draft));
      if (item) {
        setVal('f-sms-phones', item.phone || '');
        setVal('f-sms-msg', item.msg || '');
        toast('Brouillon chargé dans le formulaire', 'ok');
      }
    }
  });

  const refreshAll = $('#btn-refresh-all');
  if (refreshAll) refreshAll.addEventListener('click', async () => {
    await loadAll({ skeleton: true, forceForms: true });
    toast('Données actualisées', 'ok');
  });

  const logoutBtn = $('#btn-logout');
  if (logoutBtn) logoutBtn.addEventListener('click', logout);

  window.addEventListener('hashchange', () => {
    const page = location.hash.replace('#', '');
    if (PAGE_META[page]) go(page, false);
  });

  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'visible' && state.data) {
      const age = Date.now() - state.lastUpdate;
      if (age > 15000) loadAll();
    }
  });
}

/* ------------------------------ Init ------------------------------------ */

function init() {
  bindEvents();
  initTheme();

  const initial = location.hash.replace('#', '');
  go(PAGE_META[initial] ? initial : 'dashboard', false);

  loadAll({ skeleton: true });

  setInterval(updateLastUpdate, 1000);
  setInterval(() => {
    if (document.visibilityState === 'visible'
      && (state.page === 'dashboard' || state.page === 'devices')) {
      loadAll();
    }
  }, 20000);
}

document.addEventListener('DOMContentLoaded', init);
