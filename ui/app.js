(() => {
  const ExtApps = window.__MCP_EXT_APPS__;
  if (!ExtApps || !ExtApps.App) {
    throw new Error("MCP Ext-Apps SDK failed to load");
  }
  const app = new ExtApps.App({ name: "额度监控", version: "2.0.0" }, {});
  const root = document.getElementById("app");
  const modalRoot = document.getElementById("modal-root");

  const S = {
    snap: null,
    err: "",
    errUntil: 0,
    busy: false,
    busyEmail: "",
    syncOkUntil: 0,
    confirmDel: null,
    flipKey: "",
    lastDigest: "",
    tickIdx: 0,
    themeMode: "auto",
    themeDirty: false,
    hostTheme: "dark",
    sortMode: "smart",
    sortDirty: false,
    viewMode: "all",
    viewDirty: false,
    settingsOpen: false,
    logModalOpen: false,
    aliasModalEmail: "",
    aliasInput: "",
    weekEditEmail: "",
    weekEditDays: "",
    weekEditHours: ""
  };

  let toastTimer = null;

  const esc = (v) => String(v ?? "").replace(/[&<>"']/g, (c) => (
    { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]
  ));
  const pad2 = (n) => String(n).padStart(2, "0");
  const cleanAvatar = (u) => {
    const s = String(u || "").trim();
    return s && s.length <= 12000 && /^data:image\/(?:png|jpeg|jpg|webp|gif);base64,[A-Za-z0-9+/=]+$/.test(s) ? s : "";
  };

  function resolvedTheme() {
    if (S.themeMode === "dark" || S.themeMode === "light") return S.themeMode;
    if (S.hostTheme === "dark" || S.hostTheme === "light") return S.hostTheme;
    try {
      return window.matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark";
    } catch {
      return "dark";
    }
  }

  function applyTheme() {
    const t = resolvedTheme();
    document.documentElement.setAttribute("data-theme", t);
    document.documentElement.style.colorScheme = t;
  }

  function syncPrefsFromSnap(snap) {
    const cfg = snap?.config || {};
    if (!S.themeDirty && (cfg.theme_mode === "auto" || cfg.theme_mode === "dark" || cfg.theme_mode === "light")) {
      S.themeMode = cfg.theme_mode;
      applyTheme();
    }
    if (!S.sortDirty && (cfg.sort_mode === "smart" || cfg.sort_mode === "quota" || cfg.sort_mode === "reset")) {
      S.sortMode = cfg.sort_mode;
    }
    if (!S.viewDirty && (cfg.view_mode === "focus" || cfg.view_mode === "all")) {
      S.viewMode = cfg.view_mode;
    }
  }

  function fmtTime(ms) {
    if (!ms) return "—";
    const d = new Date(ms);
    const now = new Date();
    const hm = pad2(d.getHours()) + ":" + pad2(d.getMinutes());
    return d.toDateString() === now.toDateString() ? hm : pad2(d.getMonth() + 1) + "/" + pad2(d.getDate()) + " " + hm;
  }

  function fmtAgo(ms) {
    if (!ms) return "离线";
    const s = Math.max(0, Math.floor((Date.now() - ms) / 1000));
    if (s < 60) return s + "s前";
    if (s < 3600) return Math.floor(s / 60) + "m前";
    if (s < 86400) return Math.floor(s / 3600) + "h前";
    return Math.floor(s / 86400) + "d前";
  }

  function fmtClockPlain(msDiff) {
    const sec = Math.max(0, Math.floor(msDiff / 1000));
    const d = Math.floor(sec / 86400);
    const h = Math.floor((sec % 86400) / 3600);
    const m = Math.floor((sec % 3600) / 60);
    const s = sec % 60;
    return (d ? `${d}d ` : "") + `${pad2(h)}:${pad2(m)}:${pad2(s)}`;
  }

  function fmtDhPlain(msDiff) {
    const sec = Math.max(0, Math.floor(msDiff / 1000));
    const d = Math.floor(sec / 86400);
    const h = Math.floor((sec % 86400) / 3600);
    const m = Math.floor((sec % 3600) / 60);
    return `${d}d ${pad2(h)}h ${pad2(m)}m`;
  }

  function fmtWeekShort(msDiff) {
    const sec = Math.max(0, Math.floor(msDiff / 1000));
    const d = Math.floor(sec / 86400);
    const h = Math.floor((sec % 86400) / 3600);
    return `周 ${d}d ${h}h`;
  }

  function fmtPct(f) {
    const v = Number(f || 0);
    if (v >= 0.9995) return "100%";
    if (v <= 0.0005) return "0%";
    if (v < 0.01) return "<1%";
    return Math.round(v * 100) + "%";
  }

  const meterTone = (f) => (f < 0.2 ? "danger" : f < 0.5 ? "warn" : "ok");
  const meterVar = (f) => (f < 0.2 ? "var(--danger)" : f < 0.5 ? "var(--accent)" : "var(--ok)");

  function weekPreviewText(days, hours) {
    const d = parseInt(days, 10) || 0;
    const h = parseFloat(hours) || 0;
    if (d < 0 || h < 0) return "不能为负数";
    const sec = d * 86400 + Math.round(h * 3600);
    if (sec <= 0) return "请填写天或小时";
    if (sec > 31 * 86400) return "最多 31 天";
    return "预计 " + fmtTime(Date.now() + sec * 1000) + " 刷新";
  }

  function showToast(msg) {
    const el = document.getElementById("ag-toast");
    if (!el || !msg) return;
    el.textContent = msg;
    el.classList.add("is-open");
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => el.classList.remove("is-open"), 2400);
  }

  function ico(name, size = 14) {
    const map = {
      refresh: '<path d="M21 12a9 9 0 1 1-2.64-6.36"/><polyline points="21 3 21 9 15 9"/>',
      bell: '<path d="M18 8a6 6 0 0 0-12 0c0 7-3 9-3 9h18s-3-2-3-9"/><path d="M13.73 21a2 2 0 0 1-3.46 0"/>',
      check: '<polyline points="20 6 9 17 4 12"/>',
      sun: '<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M6.34 17.66l-1.41 1.41M19.07 4.93l-1.41 1.41"/>',
      moon: '<path d="M21 12.79A9 9 0 1 1 11.21 3a7 7 0 0 0 9.79 9.79z"/>',
      sliders: '<line x1="4" y1="21" x2="4" y2="14"/><line x1="4" y1="10" x2="4" y2="3"/><line x1="12" y1="21" x2="12" y2="12"/><line x1="12" y1="8" x2="12" y2="3"/><line x1="20" y1="21" x2="20" y2="16"/><line x1="20" y1="12" x2="20" y2="3"/><line x1="1" y1="14" x2="7" y2="14"/><line x1="9" y1="8" x2="15" y2="8"/><line x1="17" y1="16" x2="23" y2="16"/>',
      switchIco: '<polyline points="17 1 21 5 17 9"/><path d="M3 11V9a4 4 0 0 1 4-4h14"/><polyline points="7 23 3 19 7 15"/><path d="M21 13v2a4 4 0 0 1-4 4H3"/>',
      sound: '<polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/><path d="M15.54 8.46a5 5 0 0 1 0 7.07"/>',
      alert: '<path d="M10.29 3.86L1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0z"/><line x1="12" y1="9" x2="12" y2="13"/><line x1="12" y1="17" x2="12.01" y2="17"/>',
      star: '<polygon points="12 2 15.09 8.26 22 9.27 17 14.14 18.18 21.02 12 17.77 5.82 21.02 7 14.14 2 9.27 8.91 8.26 12 2"/>',
      edit: '<path d="M12 20h9"/><path d="M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4Z"/>'
    };
    return `<svg class="ui-ico" width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${map[name] || map.bell}</svg>`;
  }

  function brandMark(size = 28) {
    return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" class="app-brand-mark" aria-hidden="true">
      <rect x="1.5" y="1.5" width="21" height="21" rx="6" fill="#262624" stroke="#3D3C38" stroke-width="1.2"/>
      <rect x="5" y="5.5" width="6.5" height="3.8" rx="1.2" fill="#D97757"/>
      <rect x="12.5" y="5.5" width="6.5" height="3.8" rx="1.2" fill="#D97757" fill-opacity="0.4"/>
      <rect x="5" y="11" width="14" height="2.4" rx="1.2" fill="#3D3C38"/>
      <rect x="5" y="11" width="9.5" height="2.4" rx="1.2" fill="#ECEAE4"/>
      <rect x="5" y="15.4" width="14" height="2.4" rx="1.2" fill="#3D3C38"/>
      <rect x="5" y="15.4" width="11.5" height="2.4" rx="1.2" fill="#7EB88C"/>
    </svg>`;
  }

  function sortAccounts(accounts) {
    const arr = accounts.slice();
    if (S.sortMode === "quota") {
      return arr.sort((a, b) => {
        if (Boolean(a.pinned) !== Boolean(b.pinned)) return a.pinned ? -1 : 1;
        const sa = a.status === "week_locked" ? -1 : Number(a.pools?.gemini?.fraction ?? -0.5);
        const sb = b.status === "week_locked" ? -1 : Number(b.pools?.gemini?.fraction ?? -0.5);
        return sb - sa;
      });
    }
    if (S.sortMode === "reset") {
      return arr.sort((a, b) => {
        if (Boolean(a.pinned) !== Boolean(b.pinned)) return a.pinned ? -1 : 1;
        const ra = a.weekly_exhausted?.reset_ms || a.pools?.gemini?.reset_ms || 9e15;
        const rb = b.weekly_exhausted?.reset_ms || b.pools?.gemini?.reset_ms || 9e15;
        return ra - rb;
      });
    }
    return arr.sort((a, b) => {
      if (Boolean(a.pinned) !== Boolean(b.pinned)) return a.pinned ? -1 : 1;
      return Number(b.dispatch_score || 0) - Number(a.dispatch_score || 0);
    });
  }

  function renderTopbar(snap) {
    const fleet = snap.fleet || {};
    const state = snap.status_state || (snap.connected ? "connected" : "offline");
    const pillCls = state === "connected" ? "" : state === "switching" ? "is-switching" : "is-offline";
    const pillTxt = state === "connected"
      ? `${fleet.ready_accounts || 0}/${fleet.total_accounts || 0} 就绪`
      : state === "switching" ? "重连中" : "离线";
    const pillTip = `Gemini 算力 ${Number(fleet.gemini_capacity || 0).toFixed(2)}/${fleet.gemini_max || 0}`
      + (fleet.recommended ? ` · 首选 ${fleet.recommended.display_name}` : "");
    const curTheme = resolvedTheme();
    const synced = !S.busy && Date.now() < S.syncOkUntil;

    return `
      <header class="topbar">
        <div class="brand-lockup">
          ${brandMark(28)}
          <h1>额度监控</h1>
          <span class="status-pill ${pillCls}" data-tip="${esc(pillTip)}"><span class="live-dot"></span>${esc(pillTxt)}</span>
        </div>
        <div class="actions">
          <div class="view-pill" role="tablist" aria-label="视图模式">
            <button type="button" class="view-btn ${S.viewMode === "focus" ? "active" : ""}" data-view-set="focus" title="仅显示当前登录账号">聚焦</button>
            <button type="button" class="view-btn ${S.viewMode === "all" ? "active" : ""}" data-view-set="all" title="显示全部账号与恢复时间轴">全景</button>
          </div>
          <div class="theme-pill" role="group" aria-label="外观模式">
            <button type="button" class="theme-btn ${curTheme === "dark" ? "active" : ""}" data-theme-set="dark" title="暗炭模式">${ico("moon", 13)}</button>
            <button type="button" class="theme-btn ${curTheme === "light" ? "active" : ""}" data-theme-set="light" title="暖白模式">${ico("sun", 13)}</button>
          </div>
          <button type="button" class="btn icon-only ${S.settingsOpen ? "active-toggle" : ""}" id="btn-settings" title="提醒与轮询设置">${ico("sliders", 13)}</button>
          <button type="button" class="btn primary icon-only ${S.busy ? "spinning" : ""}" id="btn-refresh" title="立即向本地 LS 同步" ${S.busy ? "disabled" : ""}>
            ${synced ? ico("check", 14) : ico("refresh", 14)}
          </button>
        </div>
      </header>`;
  }

  function renderSettingsPopover(snap) {
    if (!S.settingsOpen) return "";
    const cfg = snap.config || {};
    const sw = (k, iconName, lbl, tip) => `
      <label class="cc-pill ${cfg[k] ? "on" : ""}" title="${tip}">
        <input type="checkbox" data-cfg="${k}" ${cfg[k] ? "checked" : ""}/>
        <span class="cc-orb">${ico(iconName, 11)}</span>
        <span>${lbl}</span>
      </label>`;

    return `
      <section class="settings-panel">
        <div class="settings-row">
          <div class="cc-group">
            ${sw("notify_on_reset", "bell", "刷新", "额度到点刷新弹窗")}
            ${sw("notify_on_switch", "switchIco", "切号", "切换账号弹窗")}
            ${sw("notify_on_low", "alert", "低额", "Gemini 低于 15% 预警")}
            ${sw("notify_sound", "sound", "声音", "弹窗提示音")}
          </div>
          <div class="cc-group">
            <div class="seg" title="对话 Hook 实时触发 + 后台低频保底轮询">
              ${[10, 30, 60, 180].map((s) => `<button type="button" class="${Number(cfg.poll_interval || 30) === s ? "active" : ""}" data-poll-set="${s}">${s >= 60 ? `${s / 60}m` : `${s}s`}</button>`).join("")}
            </div>
            <div class="seg" title="卡片排序方式">
              ${[["smart", "智能"], ["quota", "余量"], ["reset", "刷新"]].map(([id, lbl]) => `<button type="button" class="${S.sortMode === id ? "active" : ""}" data-sort-mode="${id}">${lbl}</button>`).join("")}
            </div>
          </div>
        </div>
        <div class="settings-row">
          <span style="font-size:11px;color:var(--fg-muted)">上次同步：${snap.last_poll_ms ? fmtAgo(snap.last_poll_ms) : "待同步"}</span>
          <div class="cc-group">
            <button type="button" class="btn" id="btn-test-toast">测试弹窗</button>
            <button type="button" class="btn" id="btn-export-md">导出简报</button>
            <button type="button" class="btn" id="btn-open-logs">事件日志</button>
          </div>
        </div>
      </section>`;
  }

  function renderHero(snap, accounts, now) {
    const fleet = snap.fleet || {};
    const nr = fleet.next_reset;
    const rec = fleet.recommended;
    const recChip = (rec && !rec.is_current)
      ? `<span class="hero-rec" data-tip="${esc(rec.reason)}">推荐 ${esc(rec.display_name)} ${fmtPct(rec.fraction)}</span>`
      : "";

    const headLeft = nr && nr.reset_ms > now
      ? `<div class="hero-left">
           <div class="hero-av">${esc((nr.display_name[0] || "?").toUpperCase())}</div>
           <span class="hero-name" title="${esc(nr.email)}">${esc(nr.display_name)}</span>
           <span class="hero-at">${nr.is_weekly ? "周刷新 " : ""}${fmtTime(nr.reset_ms)}</span>
           ${recChip}
         </div>`
      : `<div class="hero-left"><span class="hero-ready">${ico("check", 14)} 全部就绪</span>${recChip}</div>`;

    const headRight = (nr && nr.reset_ms > now)
      ? `<div class="hero-clock" data-reset="${nr.reset_ms}">${fmtClockPlain(nr.reset_ms - now)}</div>`
      : "";

    const withGem = accounts.filter((a) => a.pools?.gemini);
    if (!withGem.length) {
      return `<section class="hero"><div class="hero-head">${headLeft}${headRight}</div></section>`;
    }

    const ticks = Array.from({ length: 6 }, (_, i) => {
      const left = (i / 5) * 100;
      const cls = i === 0 ? "first" : i === 5 ? "last" : "";
      const d = new Date(now + i * 3600 * 1000);
      return `<div class="tl-tick ${cls}" style="left:${left.toFixed(1)}%"><span>${i === 0 ? "现在" : `${pad2(d.getHours())}:${pad2(d.getMinutes())}`}</span></div>`;
    }).join("");

    const lanes = withGem.map((acct) => {
      const gp = acct.pools.gemini;
      const weMs = acct.weekly_exhausted?.reset_ms > now ? acct.weekly_exhausted.reset_ms : 0;
      const isWeekOut = acct.status === "week_locked";
      const isWkLim = !isWeekOut && gp.window === "weekly" && gp.reset_ms > now;
      const isDone = !isWeekOut && !isWkLim && gp.is_refreshed;
      const effWkMs = weMs || (isWeekOut ? gp.reset_ms : 0);

      const toneCol = isWeekOut ? "var(--danger)" : isWkLim ? "var(--warn)" : isDone ? "var(--ok)" : "var(--accent)";
      const pct = (isWeekOut || isWkLim)
        ? 100
        : (gp.reset_ms ? Math.max(0, Math.min(100, ((gp.reset_ms - now) / 18000000) * 100)) : 0);
      const rightTxt = effWkMs
        ? `<div class="tl-time week-out" data-week-reset-short="${effWkMs}">${fmtWeekShort(effWkMs - now)}</div>`
        : isWkLim
          ? `<div class="tl-time wk-limit" data-week-reset-short="${gp.reset_ms}">${fmtWeekShort(gp.reset_ms - now)}</div>`
          : `<div class="tl-time ${isDone ? "done" : ""}">${isDone ? "✓" : (gp.reset_ms ? fmtTime(gp.reset_ms) : "—")}</div>`;
      const tip = `${acct.display_name} · Gemini ${fmtPct(gp.fraction)}`;

      return `
        <div class="tl-info">
          <span class="tl-dot" style="background:${acct.is_current ? "var(--ok)" : toneCol}"></span>
          <span class="tl-name" title="${esc(acct.email)}">${esc(acct.display_name)}</span>
        </div>
        <div class="tl-track">
          <div class="tl-fill" style="width:${pct.toFixed(1)}%;background:${toneCol};opacity:${isDone || isWeekOut || isWkLim ? "0.45" : "0.78"}"></div>
          <div class="tl-pin ${isDone || isWeekOut || isWkLim ? "past" : ""}" style="left:${pct.toFixed(1)}%;background:${toneCol}" data-tip="${esc(tip)}"></div>
        </div>
        ${rightTxt}`;
    }).join("");

    return `
      <section class="hero">
        <div class="hero-head">${headLeft}${headRight}</div>
        <div class="hero-div"></div>
        <div class="tl-grid">
          <div class="tl-ruler-sp"></div>
          <div class="tl-ruler-track">${ticks}</div>
          <div class="tl-ruler-sp"></div>
          ${lanes}
        </div>
      </section>`;
  }

  function renderWeeklyStrip(acct, now) {
    const busy = S.busyEmail === acct.email;
    const gem = acct.pools?.gemini;
    const weMs = acct.weekly_exhausted?.reset_ms > now ? acct.weekly_exhausted.reset_ms : 0;
    const wi = acct.weekly_info;
    const isAutoWkOut = Boolean((gem && gem.is_weekly_out && gem.reset_ms > now) || (wi && wi.reset_ms > now && Number(wi.fraction) <= 0.001));
    const autoWkReset = (gem && gem.is_weekly_out && gem.reset_ms > now) ? gem.reset_ms : (wi?.reset_ms || 0);

    if (S.weekEditEmail === acct.email) {
      return `<div class="week-strip editing">
        <div class="week-edit-row">
          <div class="week-inputs">
            <label class="wk-field"><input type="number" min="0" max="31" step="1" placeholder="0" data-week-days="${esc(acct.email)}" value="${esc(S.weekEditDays)}"/><span>day</span></label>
            <label class="wk-field"><input type="number" min="0" max="744" step="0.5" placeholder="0" data-week-hours="${esc(acct.email)}" value="${esc(S.weekEditHours)}"/><span>h</span></label>
          </div>
          <div class="week-acts">
            <button type="button" class="ghost-pill primary" data-week-save="${esc(acct.email)}" ${busy ? "disabled" : ""}>确定</button>
            <button type="button" class="ghost-pill" data-week-cancel="1" ${busy ? "disabled" : ""}>取消</button>
          </div>
        </div>
        <div class="week-edit-foot">
          <div class="week-presets">
            <button type="button" class="wk-preset" data-wk-preset="1,0">1d</button>
            <button type="button" class="wk-preset" data-wk-preset="3,0">3d</button>
            <button type="button" class="wk-preset" data-wk-preset="5,0">5d</button>
            <button type="button" class="wk-preset" data-wk-preset="7,0">7d</button>
          </div>
          <span id="week-preview" style="font-size:10.5px;color:var(--fg-muted)">${weekPreviewText(S.weekEditDays, S.weekEditHours)}</span>
        </div>
      </div>`;
    }

    if (weMs > 0) {
      return `<div class="week-strip">
        <span class="week-active-txt">周用完 · <span class="week-cd" data-week-reset="${weMs}">${fmtWeekShort(weMs - now)}</span></span>
        <div class="week-acts">
          <button type="button" class="ghost-pill" data-week-edit="${esc(acct.email)}" ${busy ? "disabled" : ""}>改</button>
          <button type="button" class="ghost-pill" data-week-clear="${esc(acct.email)}" ${busy ? "disabled" : ""}>撤销</button>
        </div>
      </div>`;
    }
    if (isAutoWkOut) {
      return `<div class="week-strip">
        <span class="week-active-txt">周用完 · <span class="week-cd" data-week-reset="${autoWkReset}">${fmtWeekShort(autoWkReset - now)}</span></span>
        <div class="week-acts">
          <button type="button" class="ghost-pill" data-week-edit="${esc(acct.email)}" ${busy ? "disabled" : ""}>改</button>
        </div>
      </div>`;
    }

    let idleTxt = "周额度正常";
    if (wi && wi.reset_ms > now) {
      const wf = Number(wi.fraction ?? 1);
      const wCol = wf < 0.2 ? "var(--danger)" : wf < 0.4 ? "var(--warn)" : "var(--fg)";
      idleTxt = `<span title="每周额度剩余 ${fmtPct(wf)} · 预计 ${fmtTime(wi.reset_ms)} 刷新">周限 <b style="color:${wCol}">${fmtPct(wf)}</b> · <span data-week-reset-short="${wi.reset_ms}">${fmtWeekShort(wi.reset_ms - now)}</span></span>`;
    } else if (gem && gem.window === "weekly" && gem.reset_ms > now) {
      idleTxt = `周限 · 余 ${fmtPct(gem.fraction)}`;
    }
    return `<div class="week-strip">
      <span>${idleTxt}</span>
      <button type="button" class="ghost-pill" data-week-open="${esc(acct.email)}" ${busy ? "disabled" : ""}>周用完</button>
    </div>`;
  }

  function renderAccountCard(acct, now) {
    const busy = S.busyEmail === acct.email;
    const gem = acct.pools?.gemini;
    const isWeekOut = acct.status === "week_locked";
    const avUri = cleanAvatar(acct.avatar);
    const avInner = avUri ? `<img src="${avUri}" alt=""/>` : esc((acct.display_name[0] || "?").toUpperCase());

    const metaChip = acct.is_current
      ? `<span class="chip-sm live">在线</span>`
      : `<span class="chip-sm">${fmtAgo(acct.last_seen_ms)}</span>`;
    const stateChip = isWeekOut
      ? `<span class="chip-sm bad">· 周用完</span>`
      : acct.status === "weekly_limit"
        ? `<span class="chip-sm warn">· 周限</span>`
        : acct.manual_exhausted ? `<span class="chip-sm warn">· 手动</span>` : "";

    let gemHtml = `<div class="meter-block"><span class="meta-txt">暂无 Gemini 数据</span></div>`;
    if (gem) {
      const done = gem.is_refreshed;
      const f = done ? 1 : gem.fraction;
      const pctNum = Math.round(f * 100);
      const tone = done ? "ok" : meterTone(f);
      const barColor = done ? "var(--ok)" : meterVar(f);
      const isWk = gem.window === "weekly";

      const rightCd = done
        ? `<span class="meter-cd ok">✓ 已刷新</span>`
        : gem.reset_ms
          ? (isWk
            ? `<span class="meter-cd ${tone}" data-reset-dh="${gem.reset_ms}">${fmtDhPlain(gem.reset_ms - now)}</span>`
            : `<span class="meter-cd ${tone}" data-reset="${gem.reset_ms}">${fmtClockPlain(gem.reset_ms - now)}</span>`)
          : `<span class="meter-cd" style="color:var(--fg-muted)">—</span>`;

      const burnRate = gem.burn && gem.burn.rate_per_hour > 0.005
        ? ` · ${(gem.burn.rate_per_hour * 100).toFixed(0)}%/h` : "";
      const burnTip = gem.burn?.eta_deplete_ms ? `预计 ${fmtTime(gem.burn.eta_deplete_ms)} 耗尽` : "";
      const leftMeta = done
        ? `<span class="meta-txt">${fmtTime(gem.reset_ms)} 刷新</span>`
        : gem.reset_ms
          ? `<span class="meta-txt ${isWk ? "wk" : ""}" ${burnTip ? `data-tip="${esc(burnTip)}"` : ""}>${isWk ? "周限 " : ""}${fmtTime(gem.reset_ms)}${burnRate}</span>`
          : `<span></span>`;

      const canMark = !gem.manual_exhausted && !isWk && (done || gem.fraction > 0.001 || !gem.reset_ms || gem.reset_ms <= now);
      const actBtn = gem.manual_exhausted
        ? `<button type="button" class="ghost-pill" data-unexhaust="${esc(acct.email)}" ${busy ? "disabled" : ""}>撤销</button>`
        : canMark
          ? `<button type="button" class="ghost-pill warn" data-exhaust="${esc(acct.email)}" ${busy ? "disabled" : ""}>用完</button>`
          : "";

      gemHtml = `
        <div class="meter-block">
          <div class="meter-head">
            <div class="meter-title">
              <span class="meter-lbl">Gemini</span>
              <span class="meter-pct ${tone}">${fmtPct(f)}</span>
            </div>
            ${rightCd}
          </div>
          <div class="meter-track"><div class="meter-fill" style="width:${pctNum}%;background:${barColor}"></div></div>
          <div class="meter-foot">${leftMeta}${actBtn}</div>
        </div>`;
    }

    const delBtn = acct.is_current ? "" : `<button type="button" class="ico-act ${S.confirmDel === acct.email ? "danger" : ""}" data-del="${esc(acct.email)}" title="移除记录">${S.confirmDel === acct.email ? "确认" : "✕"}</button>`;
    const nameTip = `${acct.email}${acct.plan ? " · " + acct.plan : ""}`;

    return `
      <article class="acct-card ${acct.is_current ? "is-current" : ""} ${isWeekOut ? "is-week-out" : ""}">
        <div class="card-head">
          <div class="av-wrap">
            <div class="avatar">${avInner}</div>
            ${acct.is_current ? '<span class="av-presence" title="当前登录账号"></span>' : ""}
          </div>
          <div class="who">
            <div class="acct-name" data-tip="${esc(nameTip)}">${esc(acct.display_name)}</div>
            <div class="sub-row">${metaChip}${stateChip}</div>
          </div>
          <div class="card-tools">
            <button type="button" class="ico-act ${acct.pinned ? "is-pinned" : ""}" data-pin="${esc(acct.email)}" title="${acct.pinned ? "取消置顶" : "置顶"}">${ico("star", 12)}</button>
            <button type="button" class="ico-act" data-alias-edit="${esc(acct.email)}" title="备注">${ico("edit", 12)}</button>
            ${delBtn}
          </div>
        </div>
        ${gemHtml}
        ${renderWeeklyStrip(acct, now)}
      </article>`;
  }

  function renderFooter(snap) {
    const evs = snap.events || [];
    const cur = evs.length ? evs[S.tickIdx % evs.length] : null;
    const pollSec = snap.config?.poll_interval || 30;
    return `
      <footer class="foot-bar" id="btn-footer-logs" data-tip="点击查看最近事件记录">
        <div class="foot-left">
          <span class="ev-dot ${cur ? esc(cur.type) : ""}"></span>
          <span class="foot-msg" id="ticker-text">${cur ? esc(cur.text) : "Hook 实时监听中"}</span>
        </div>
        <div class="foot-right">
          <span id="ticker-time">${cur ? fmtTime(cur.ts_ms) : ""}</span>
          <span>· Hook · ${pollSec >= 60 ? `${pollSec / 60}m` : `${pollSec}s`}</span>
        </div>
      </footer>`;
  }

  function renderModals() {
    if (S.aliasModalEmail) {
      modalRoot.innerHTML = `
        <div class="modal-backdrop" id="modal-backdrop">
          <div class="modal-dialog" style="max-width:380px">
            <div class="modal-head">
              <span class="modal-title">设置账号备注</span>
              <button type="button" class="ico-act" style="opacity:1" id="btn-modal-close">✕</button>
            </div>
            <div style="font-size:11.5px;color:var(--fg-muted)">${esc(S.aliasModalEmail)}</div>
            <input type="text" class="modal-input" id="alias-input" maxlength="32" placeholder="留空恢复默认前缀" value="${esc(S.aliasInput)}"/>
            <div class="modal-actions">
              <button type="button" class="btn" id="btn-modal-close-2">取消</button>
              <button type="button" class="btn primary" id="btn-alias-save">保存</button>
            </div>
          </div>
        </div>`;
      return;
    }

    if (S.logModalOpen && S.snap) {
      const evs = (S.snap.events || []).slice(0, 25);
      modalRoot.innerHTML = `
        <div class="modal-backdrop" id="modal-backdrop">
          <div class="modal-dialog">
            <div class="modal-head">
              <span class="modal-title">最近动态</span>
              <button type="button" class="ico-act" style="opacity:1" id="btn-modal-close">✕</button>
            </div>
            <div class="log-list">
              ${evs.length ? evs.map((ev) => `
                <div class="log-row">
                  <div style="display:flex;align-items:center;gap:7px;min-width:0;flex:1">
                    <span class="ev-dot ${esc(ev.type)}"></span>
                    <span class="log-txt" title="${esc(ev.text)}">${esc(ev.text)}</span>
                  </div>
                  <span style="color:var(--fg-muted);font-size:11px;flex-shrink:0">${fmtTime(ev.ts_ms)}</span>
                </div>`).join("") : '<div style="text-align:center;color:var(--fg-muted);padding:16px">暂无事件</div>'}
            </div>
          </div>
        </div>`;
      return;
    }

    modalRoot.innerHTML = "";
  }

  function computeFlipKey(snap, now) {
    return (snap.accounts || []).map((a) => {
      const gp = a.pools?.gemini;
      const gKey = gp ? (gp.reset_ms && gp.reset_ms <= now ? "1" : "0") : "n";
      const wKey = a.weekly_exhausted ? (a.weekly_exhausted.reset_ms <= now ? "W1" : "W0") : "Wn";
      return gKey + wKey;
    }).join("|");
  }

  function renderFocusBody(snap, sorted, now) {
    const cur = sorted.find((a) => a.is_current) || sorted[0];
    if (!cur) {
      return `<div class="empty-state">${brandMark(34)}<span>点击右上角同步图标记录首个账号</span></div>`;
    }
    const cardHtml = renderAccountCard(cur, now).replace('class="acct-card ', 'class="acct-card focus-card ');
    const fleet = snap.fleet || {};
    const bak = fleet.recommended_backup;
    const gem = cur.pools?.gemini;
    const needSwitch = cur.status === "week_locked" || cur.status === "exhausted" || cur.status === "low" || (gem && gem.fraction < 0.25);
    const hintHtml = bak
      ? `<div class="focus-hint">
           <span>${needSwitch ? "建议切至备用：" : "备用就绪："}<strong>${esc(bak.display_name)}</strong>（${fmtPct(bak.fraction)}）</span>
           <button type="button" class="focus-hint-btn" data-view-set="all">查看全部 ${sorted.length} 个 →</button>
         </div>`
      : (sorted.length > 1
        ? `<div class="focus-hint"><span>当前聚焦 <strong>${esc(cur.display_name)}</strong></span><button type="button" class="focus-hint-btn" data-view-set="all">展开全景 (${sorted.length}) →</button></div>`
        : "");
    return `<div class="focus-wrap">${cardHtml}${hintHtml}</div>`;
  }

  function render() {
    applyTheme();
    const snap = S.snap;
    if (!snap) {
      root.innerHTML = `<div class="shell"><div class="empty-state">${brandMark(34)}<span>${S.err ? esc(S.err) : "正在连接…"}</span></div></div>`;
      return;
    }
    const now = Date.now();
    const sorted = sortAccounts(snap.accounts || []);
    const isFocus = S.viewMode === "focus";
    const mainBody = isFocus
      ? renderFocusBody(snap, sorted, now)
      : `${renderHero(snap, sorted, now)}
         ${sorted.length ? `<div class="acct-grid">${sorted.map((acct) => renderAccountCard(acct, now)).join("")}</div>` : `<div class="empty-state">${brandMark(34)}<span>点击右上角同步图标记录首个账号</span></div>`}`;

    root.innerHTML = `
      <div class="shell">
        ${renderTopbar(snap)}
        ${renderSettingsPopover(snap)}
        ${snap.error && !snap.connected ? `<div class="banner ${snap.status_state === "switching" ? "is-warn" : ""}">${ico("alert", 14)}<span>${esc(snap.error)}</span></div>` : ""}
        ${S.err ? `<div class="banner">${ico("alert", 14)}<span>${esc(S.err)}</span></div>` : ""}
        ${mainBody}
        ${renderFooter(snap)}
      </div>
      <div id="ag-toast" class="ag-toast" role="status" aria-live="polite"></div>`;

    S.flipKey = computeFlipKey(snap, now);
    convertTitles(root);
    renderModals();
  }

  // ── Smart Floating Tooltip ──────────────────────────────────────────────
  let tipEl = null, tipTarget = null, tipShow = null, tipHide = null, tipInited = false;
  function ensureTip() {
    if (!tipEl || !tipEl.isConnected) {
      tipEl = document.getElementById("ag-smart-tip") || document.createElement("div");
      tipEl.id = "ag-smart-tip";
      tipEl.className = "ag-tip";
      if (!tipEl.parentElement) document.body.appendChild(tipEl);
    }
    return tipEl;
  }
  function convertTitles(scope = document) {
    scope.querySelectorAll("[title]").forEach((el) => {
      const t = (el.getAttribute("title") || "").trim();
      if (t) {
        if (!el.getAttribute("data-tip")) el.setAttribute("data-tip", t);
        if (!el.getAttribute("aria-label") && el.tagName !== "DIV") el.setAttribute("aria-label", t);
      }
      el.removeAttribute("title");
    });
  }
  function positionTip(target) {
    const el = ensureTip();
    const r = target.getBoundingClientRect();
    if (!r.width && !r.height) return;
    const box = el.getBoundingClientRect();
    const bw = box.width || 180, bh = box.height || 32;
    const cx = r.left + r.width / 2;
    const left = Math.max(8, Math.min(window.innerWidth - bw - 8, cx - bw / 2));
    let placement = "top";
    let top = r.top - bh - 8;
    if (top < 8) { placement = "bottom"; top = r.bottom + 8; }
    el.dataset.placement = placement;
    el.style.setProperty("--arrow-x", `${Math.round(Math.max(12, Math.min(bw - 12, cx - left)))}px`);
    el.style.transform = `translate3d(${Math.round(left)}px, ${Math.round(top)}px, 0)`;
  }
  function hideTip(imm = false) {
    clearTimeout(tipShow); clearTimeout(tipHide); tipTarget = null;
    if (!tipEl) return;
    if (imm) tipEl.classList.remove("is-open");
    else tipHide = setTimeout(() => { if (!tipTarget && tipEl) tipEl.classList.remove("is-open"); }, 50);
  }
  function initTooltips() {
    if (tipInited) return;
    tipInited = true;
    ensureTip();
    const find = (el) => {
      let c = el;
      while (c && c !== document.body && c !== document.documentElement) {
        if (c.nodeType === 1 && c.hasAttribute("data-tip")) return c;
        c = c.parentElement;
      }
      return null;
    };
    document.addEventListener("pointerover", (e) => {
      const t = find(e.target);
      if (!t) { if (tipTarget) hideTip(false); return; }
      if (t === tipTarget) return;
      clearTimeout(tipHide); tipTarget = t;
      const txt = (t.getAttribute("data-tip") || "").trim();
      if (!txt) { hideTip(true); return; }
      clearTimeout(tipShow);
      tipShow = setTimeout(() => {
        if (tipTarget !== t || !t.isConnected) return;
        const el = ensureTip();
        const isShort = txt.length <= 28;
        el.className = `ag-tip is-${isShort ? "pill" : "card"}`;
        el.innerHTML = `<div class="ag-tip-body">${isShort
          ? `<div class="ag-tip-pill-inner"><i class="ag-tip-dot" style="background:var(--accent)"></i><span>${esc(txt)}</span></div>`
          : `<div class="ag-tip-desc">${esc(txt)}</div>`}</div><span class="ag-tip-arrow"></span>`;
        positionTip(t);
        requestAnimationFrame(() => { if (tipTarget === t) { positionTip(t); el.classList.add("is-open"); } });
      }, 45);
    }, true);
    document.addEventListener("pointerout", (e) => { if (tipTarget && !find(e.relatedTarget)) hideTip(false); }, true);
    document.addEventListener("pointerdown", () => hideTip(true), true);
    window.addEventListener("scroll", () => hideTip(true), true);
  }

  function buildMarkdownReport(snap) {
    const fleet = snap.fleet || {};
    const lines = [
      `# Antigravity Gemini 额度监控 (${fmtTime(snap.now_ms)})`,
      `- Gemini 算力：${Number(fleet.gemini_capacity || 0).toFixed(2)}/${fleet.gemini_max || 0} (${Math.round(fleet.gemini_pct || 0)}%)`,
      ""
    ];
    (snap.accounts || []).forEach((a) => {
      const gp = a.pools?.gemini;
      lines.push(`- ${a.is_current ? "**[在线]** " : ""}**${a.display_name}** (\`${a.email}\`)：Gemini ${gp ? fmtPct(gp.fraction) : "—"}`);
    });
    return lines.join("\n");
  }

  function applySnapshot(res) {
    const sc = res?.structuredContent;
    if (!sc) return;
    S.snap = sc;
    syncPrefsFromSnap(sc);
  }

  async function callTool(name, args = {}) {
    try {
      const res = await app.callServerTool({ name, arguments: args });
      if (res?.isError) {
        S.err = res.content?.[0]?.text || "操作失败";
        S.errUntil = Date.now() + 7000;
        return false;
      }
      S.err = ""; S.errUntil = 0;
      applySnapshot(res);
      return true;
    } catch (e) {
      S.err = String(e?.message || e);
      S.errUntil = Date.now() + 7000;
      return false;
    } finally {
      render();
    }
  }

  function snapshotDigest(sc) {
    if (!sc) return "";
    return JSON.stringify([
      sc.connected, sc.status_state, sc.current,
      (sc.events || [])[0]?.ts_ms, sc.config,
      (sc.accounts || []).map((a) => [
        a.email, a.alias, a.pinned, a.status, a.manual_exhausted,
        a.weekly_exhausted?.reset_ms, a.weekly_info?.fraction, a.weekly_info?.reset_ms,
        a.pools?.gemini?.fraction, a.pools?.gemini?.reset_ms, a.pools?.gemini?.burn?.rate_per_hour
      ])
    ]);
  }

  async function pollSnapshot() {
    if (S.busy || S.busyEmail) return;
    try {
      const res = await app.callServerTool({ name: "get_quota_snapshot", arguments: {} });
      const sc = res?.structuredContent;
      if (Date.now() > S.errUntil) S.err = "";
      if (sc) {
        const dg = snapshotDigest(sc);
        if (dg !== S.lastDigest) {
          S.lastDigest = dg;
          S.snap = sc;
          syncPrefsFromSnap(sc);
          if (!S.weekEditEmail && !S.aliasModalEmail) render();
        }
      }
    } catch (e) {
      S.err = String(e?.message || e);
      render();
    }
  }

  function tickClocks() {
    if (!S.snap) return;
    const now = Date.now();
    if (!S.weekEditEmail && !S.aliasModalEmail && computeFlipKey(S.snap, now) !== S.flipKey) {
      render();
      return;
    }
    root.querySelectorAll("[data-reset]").forEach((el) => {
      el.textContent = fmtClockPlain(Number(el.dataset.reset) - now);
    });
    root.querySelectorAll("[data-reset-dh]").forEach((el) => {
      el.textContent = fmtDhPlain(Number(el.dataset.resetDh) - now);
    });
    root.querySelectorAll("[data-week-reset]").forEach((el) => {
      el.textContent = fmtWeekShort(Number(el.dataset.weekReset) - now);
    });
    root.querySelectorAll("[data-week-reset-short]").forEach((el) => {
      el.textContent = fmtWeekShort(Number(el.dataset.weekResetShort) - now);
    });
  }

  function rotateTicker() {
    const evs = S.snap?.events || [];
    if (evs.length < 2) return;
    const txt = document.getElementById("ticker-text");
    const tm = document.getElementById("ticker-time");
    if (!txt || !tm) return;
    S.tickIdx = (S.tickIdx + 1) % evs.length;
    const ev = evs[S.tickIdx];
    txt.textContent = ev.text;
    tm.textContent = fmtTime(ev.ts_ms);
  }

  root.addEventListener("click", async (e) => {
    if (e.target.closest("#btn-footer-logs")) {
      S.logModalOpen = true;
      renderModals();
      return;
    }
    const btn = e.target.closest("button");
    if (!btn) return;

    if (btn.dataset.viewSet) {
      S.viewMode = btn.dataset.viewSet;
      S.viewDirty = true;
      render();
      app.callServerTool({ name: "save_ui_prefs", arguments: { view_mode: S.viewMode } }).catch(() => {});
      return;
    }
    if (btn.dataset.themeSet) {
      S.themeMode = btn.dataset.themeSet;
      S.themeDirty = true;
      applyTheme();
      render();
      app.callServerTool({ name: "save_ui_prefs", arguments: { theme_mode: S.themeMode } }).catch(() => {});
      return;
    }
    if (btn.id === "btn-settings") {
      S.settingsOpen = !S.settingsOpen;
      render();
      return;
    }
    if (btn.id === "btn-refresh") {
      S.busy = true;
      render();
      const ok = await callTool("refresh_quota_now");
      S.busy = false;
      if (ok && S.snap?.connected) {
        S.syncOkUntil = Date.now() + 2400;
        showToast("已同步最新额度");
        setTimeout(() => render(), 2500);
      }
      render();
      return;
    }
    if (btn.id === "btn-test-toast") {
      await callTool("send_quota_test_notification");
      showToast("已发送测试弹窗");
      return;
    }
    if (btn.id === "btn-open-logs") {
      S.logModalOpen = true;
      renderModals();
      return;
    }
    if (btn.id === "btn-export-md" && S.snap) {
      const md = buildMarkdownReport(S.snap);
      try {
        if (navigator.clipboard?.writeText) {
          await navigator.clipboard.writeText(md);
          showToast("已复制 Markdown 简报");
          return;
        }
      } catch {}
      const blob = new Blob([md], { type: "text/markdown;charset=utf-8" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.download = "quota-monitor.md"; a.href = url; a.click();
      URL.revokeObjectURL(url);
      showToast("已导出 Markdown 简报");
      return;
    }
    if (btn.dataset.pollSet) {
      await callTool("set_quota_config", { poll_interval: Number(btn.dataset.pollSet) });
      showToast(`轮询已设为 ${btn.dataset.pollSet}s`);
      return;
    }
    if (btn.dataset.sortMode) {
      S.sortMode = btn.dataset.sortMode;
      S.sortDirty = true;
      render();
      app.callServerTool({ name: "save_ui_prefs", arguments: { sort_mode: S.sortMode } }).catch(() => {});
      return;
    }
    if (btn.dataset.pin) {
      const target = (S.snap?.accounts || []).find((a) => a.email === btn.dataset.pin);
      if (target) await callTool("set_account_meta", { email: target.email, pinned: !target.pinned });
      return;
    }
    if (btn.dataset.aliasEdit) {
      const target = (S.snap?.accounts || []).find((a) => a.email === btn.dataset.aliasEdit);
      S.aliasModalEmail = btn.dataset.aliasEdit;
      S.aliasInput = target?.alias || "";
      renderModals();
      setTimeout(() => {
        const inp = document.getElementById("alias-input");
        if (inp) { inp.focus(); inp.select(); }
      }, 20);
      return;
    }
    if (btn.dataset.exhaust) {
      S.busyEmail = btn.dataset.exhaust; render();
      await callTool("mark_quota_exhausted", { email: btn.dataset.exhaust });
      S.busyEmail = ""; render();
      return;
    }
    if (btn.dataset.unexhaust) {
      S.busyEmail = btn.dataset.unexhaust; render();
      await callTool("clear_quota_exhausted", { email: btn.dataset.unexhaust });
      S.busyEmail = ""; render();
      return;
    }
    if (btn.dataset.weekOpen || btn.dataset.weekEdit) {
      const email = btn.dataset.weekOpen || btn.dataset.weekEdit;
      const acct = (S.snap?.accounts || []).find((a) => a.email === email);
      const now = Date.now();
      const ref = (acct?.weekly_exhausted?.reset_ms > now ? acct.weekly_exhausted.reset_ms : 0)
        || (acct?.pools?.gemini?.window === "weekly" && acct.pools.gemini.reset_ms > now ? acct.pools.gemini.reset_ms : 0)
        || (acct?.weekly_info?.reset_ms > now ? acct.weekly_info.reset_ms : 0);
      S.weekEditEmail = email;
      if (ref > now) {
        const sec = Math.max(0, Math.floor((ref - now) / 1000));
        S.weekEditDays = String(Math.floor(sec / 86400));
        S.weekEditHours = String(Math.floor((sec % 86400) / 3600));
      } else {
        S.weekEditDays = ""; S.weekEditHours = "";
      }
      render();
      const inp = root.querySelector("input[data-week-days]");
      if (inp) { inp.focus(); inp.select(); }
      return;
    }
    if (btn.dataset.weekCancel) { S.weekEditEmail = ""; render(); return; }
    if (btn.dataset.wkPreset) {
      const [d, h] = btn.dataset.wkPreset.split(",");
      S.weekEditDays = d; S.weekEditHours = h;
      const di = root.querySelector("input[data-week-days]");
      const hi = root.querySelector("input[data-week-hours]");
      const pv = document.getElementById("week-preview");
      if (di) di.value = d;
      if (hi) hi.value = h;
      if (pv) pv.textContent = weekPreviewText(d, h);
      return;
    }
    if (btn.dataset.weekSave) {
      const d = parseInt(S.weekEditDays, 10) || 0;
      const h = parseFloat(S.weekEditHours) || 0;
      if (d < 0 || h < 0 || d * 86400 + Math.round(h * 3600) <= 0) {
        S.err = "请输入大于 0 的 day 或 h"; S.errUntil = Date.now() + 5000; render(); return;
      }
      if (d * 86400 + Math.round(h * 3600) > 31 * 86400) {
        S.err = "刷新倒计时不能超过 31 天"; S.errUntil = Date.now() + 5000; render(); return;
      }
      S.busyEmail = btn.dataset.weekSave; render();
      const ok = await callTool("mark_weekly_exhausted", { email: btn.dataset.weekSave, days: d, hours: h });
      S.busyEmail = "";
      if (ok) S.weekEditEmail = "";
      render();
      return;
    }
    if (btn.dataset.weekClear) {
      S.busyEmail = btn.dataset.weekClear; render();
      await callTool("clear_weekly_exhausted", { email: btn.dataset.weekClear });
      S.busyEmail = ""; render();
      return;
    }
    if (btn.dataset.del) {
      if (S.confirmDel === btn.dataset.del) {
        S.confirmDel = null;
        await callTool("remove_quota_account", { email: btn.dataset.del });
      } else {
        const email = btn.dataset.del;
        S.confirmDel = email; render();
        setTimeout(() => { if (S.confirmDel === email) { S.confirmDel = null; render(); } }, 3000);
      }
    }
  });

  root.addEventListener("input", (e) => {
    const t = e.target;
    if (t.dataset?.weekDays !== undefined || t.dataset?.weekHours !== undefined) {
      if (t.dataset.weekDays !== undefined) S.weekEditDays = t.value;
      else S.weekEditHours = t.value;
      const pv = document.getElementById("week-preview");
      if (pv) pv.textContent = weekPreviewText(S.weekEditDays, S.weekEditHours);
    }
  });

  root.addEventListener("keydown", (e) => {
    const t = e.target;
    if (t.dataset?.weekDays !== undefined || t.dataset?.weekHours !== undefined) {
      if (e.key === "Enter") { e.preventDefault(); root.querySelector("[data-week-save]")?.click(); }
      else if (e.key === "Escape") { e.preventDefault(); S.weekEditEmail = ""; render(); }
    }
  });

  root.addEventListener("change", (e) => {
    const key = e.target?.dataset?.cfg;
    if (key) callTool("set_quota_config", { [key]: e.target.checked });
  });

  modalRoot.addEventListener("click", async (e) => {
    if (e.target.id === "modal-backdrop" || e.target.id === "btn-modal-close" || e.target.id === "btn-modal-close-2") {
      S.aliasModalEmail = ""; S.logModalOpen = false;
      renderModals();
      return;
    }
    if (e.target.id === "btn-alias-save" && S.aliasModalEmail) {
      const email = S.aliasModalEmail;
      const val = document.getElementById("alias-input")?.value || "";
      S.aliasModalEmail = ""; renderModals();
      await callTool("set_account_meta", { email, alias: val });
      showToast("备注已保存");
    }
  });

  modalRoot.addEventListener("keydown", (e) => {
    if (e.target.id === "alias-input") {
      if (e.key === "Enter") { e.preventDefault(); document.getElementById("btn-alias-save")?.click(); }
      else if (e.key === "Escape") { e.preventDefault(); S.aliasModalEmail = ""; renderModals(); }
    }
  });

  window.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && (S.aliasModalEmail || S.logModalOpen)) {
      S.aliasModalEmail = ""; S.logModalOpen = false;
      renderModals();
    }
  });

  function onHostContext(ctx) {
    if (!ctx) return;
    if (ctx.theme === "dark" || ctx.theme === "light") S.hostTheme = ctx.theme;
    applyTheme();
    if (S.snap) render();
  }

  try {
    window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => {
      if (S.themeMode === "auto") render();
    });
  } catch {}

  app.ontoolinput = () => {};
  app.ontoolresult = (res) => {
    applySnapshot(res);
    if (!S.weekEditEmail && !S.aliasModalEmail) render();
  };
  app.onhostcontextchanged = onHostContext;

  (async () => {
    initTooltips();
    applyTheme();
    render();
    await app.connect();
    onHostContext(app.getHostContext());
    await pollSnapshot();
    setInterval(pollSnapshot, 3000);
    setInterval(tickClocks, 1000);
    setInterval(rotateTicker, 5000);
  })().catch((e) => {
    S.err = String(e?.message || e);
    render();
  });
})();
