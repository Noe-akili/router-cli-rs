'use strict';

/* ==========================================================================
   dlinkctl — interface web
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
  security: ['Sécurité', 'Audit et configuration du pare-feu'],
  system: ['Système', 'Appareil et session'],
};

const SEVERITY_LABEL = { critique: 'Critique', eleve: 'Élevé', moyen: 'Moyen', info: 'Info' };
const SEVERITY_RANK = { critique: 0, eleve: 1, moyen: 2, info: 3 };
const SECURITY_LABEL = { '0': 'Ouvert', '1': 'WEP', '2': 'WPA', '3': 'WPA/WPA2', '4': 'WPA2' };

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
};

/* ------------------------------ API ------------------------------------- */

async function api(path, opts = {}) {
  const res = await fetch(path, {
    headers: { Accept: 'application/json' },
    ...opts,
  });
  let body = null;
  try { body = await res.json(); } catch (_) { /* ignore */ }
  if (!res.ok) {
    throw new Error((body && body.error) || `Erreur HTTP ${res.status}`);
  }
  return body;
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

/* ------------------------------ Rendu global ---------------------------- */

function renderAll() {
  if (!state.data) return;
  renderDashboard();
  renderWifi();
  renderDevices();
  renderInternet();
  renderNetwork();
  renderSecurity();
  renderSystem();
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
  if (retry) retry.addEventListener('click', () => loadAll({ skeleton: true }));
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

async function loadAll({ skeleton = false } = {}) {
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
    renderAll();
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
    ['Mode AP', wifi.ap_mode === '1' ? 'Point d’accès' : 'Répéteur'] ,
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

/* ------------------------------ Appareils ------------------------------- */

function renderDevices() {
  const d = state.data;
  if (!d) return;
  const clients = d.clients;
  const q = state.filter.trim().toLowerCase();
  const items = clients.items.filter((c) =>
    !q || [c.name, c.ip, c.mac].some((v) => String(v).toLowerCase().includes(q)));

  setText('#devices-count', `${items.length} / ${clients.count}`);
  setText('#nav-client-count', clients.count);

  const tbody = $('#clients-body');
  if (tbody) {
    tbody.innerHTML = items.map((c) => `
      <tr>
        <td><div class="device-cell"><span class="avatar">${esc(initials(c.name, c.mac))}</span>
          <div><div>${esc(c.name)}</div></div></div></td>
        <td class="mono">${esc(c.ip)}</td>
        <td class="mono">${esc(c.mac)}</td>
        <td class="muted">${esc(c.connected_human)}</td>
        <td class="muted">${esc(c.lease_minutes)} min</td>
        <td><button class="row-btn" data-copy="${esc(c.mac)}" title="Copier la MAC">${icon('i-copy')}</button></td>
      </tr>`).join('');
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
          <div class="apn-item">
            <div>
              <strong>${esc(p.name)}</strong>
              <div class="muted small">${esc(p.apn || '(vide)')}${p.username ? ' · ' + esc(p.username) : ''}</div>
            </div>
            <span class="pill">auth ${esc(p.auth)}</span>
          </div>`).join('')
      : `<p class="empty">Aucun profil APN.</p>`;
  }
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
    ['DMZ', yesNo(fw.dmz_enabled)],
    ['IP DMZ', `<span class="mono">${esc(fw.dmz_ip)}</span>`],
    ['Admin WAN IPv4', fw.wan_v4 === '0' ? '<span class="pill ok">Fermé</span>' : `<span class="pill bad">${esc(fw.wan_v4)}</span>`],
    ['Admin WAN IPv6', fw.wan_v6 === '0' ? '<span class="pill ok">Fermé</span>' : `<span class="pill bad">${esc(fw.wan_v6)}</span>`],
    ['Port admin', esc(fw.admin_port)],
    ['UPnP', `<span class="pill">code ${esc(fw.upnp_code)}</span>`],
  ]);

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

/* ------------------------------ Système --------------------------------- */

function renderSystem() {
  const d = state.data;
  if (!d) return;
  const { info, meta } = d;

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
    ['Dernière synchro', state.lastUpdate ? new Date(state.lastUpdate).toLocaleString('fr-FR') : '—'],
    ['API', 'dlinkctl 0.2'],
  ]);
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
  if (scroll) {
    window.scrollTo({ top: 0, behavior: 'smooth' });
    history.replaceState(null, '', `#${page}`);
  }
}

/* ------------------------------ Actions --------------------------------- */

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
  if (refresh) refresh.addEventListener('click', () => loadAll());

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
  });

  document.addEventListener('click', (e) => {
    const btn = e.target.closest('[data-copy]');
    if (btn) copyText(btn.dataset.copy);
  });

  const refreshAll = $('#btn-refresh-all');
  if (refreshAll) refreshAll.addEventListener('click', async () => {
    await loadAll({ skeleton: true });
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
