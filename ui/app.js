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
    privacyMode: false,
    privacyDirty: false,
    settingsOpen: false,
    logModalOpen: false,
    aliasModalEmail: "",
    aliasInput: ""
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
    if (!S.privacyDirty && typeof cfg.privacy_mode === "boolean") {
      S.privacyMode = cfg.privacy_mode;
    }
  }

  function fmtTime(ms) {
    if (!ms) return "—";
    const d = new Date(ms);
    const now = new Date();
    const hm = pad2(d.getHours()) + ":" + pad2(d.getMinutes());
    return d.toDateString() === now.toDateString() ? hm : pad2(d.getMonth() + 1) + "/" + pad2(d.getDate()) + " " + hm;
  }

  function fmtDateShort(ms) {
    if (!ms) return "—";
    const d = new Date(ms);
    return pad2(d.getMonth() + 1) + "/" + pad2(d.getDate());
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

  function fmtWeekShort(msDiff) {
    const sec = Math.max(0, Math.floor(msDiff / 1000));
    const d = Math.floor(sec / 86400);
    const h = Math.floor((sec % 86400) / 3600);
    return `${d}d ${h}h`;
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

  function showToast(msg) {
    const el = document.getElementById("ag-toast");
    if (!el || !msg) return;
    el.textContent = msg;
    el.classList.add("is-open");
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => el.classList.remove("is-open"), 2200);
  }

  function buildPrivacyMap(snap) {
    const accounts = (snap?.accounts || []).slice().sort((a, b) => {
      const df = (a.first_seen_ms || 0) - (b.first_seen_ms || 0);
      return df || String(a.email).localeCompare(String(b.email));
    });
    const byEmail = new Map();
    const tokens = [];
    accounts.forEach((a, idx) => {
      const label = `账号 ${idx + 1}`;
      const code = `A${idx + 1}`;
      byEmail.set(a.email, { label, code });
      const prefix = String(a.email || "").split("@")[0];
      [a.email, a.alias, a.display_name, a.name, prefix].forEach((raw) => {
        const s = String(raw || "").trim();
        if (s && s.length >= 2) tokens.push([s, label]);
      });
    });
    tokens.sort((x, y) => y[0].length - x[0].length);
    return { byEmail, tokens };
  }

  function pubName(email, fallback, pmap) {
    if (!S.privacyMode) return fallback || String(email || "").split("@")[0];
    return pmap?.byEmail.get(email)?.label || "账号 •";
  }

  function pubAvatarCode(email, pmap) {
    return pmap?.byEmail.get(email)?.code || "•";
  }

  function maskText(text, pmap) {
    let s = String(text ?? "");
    if (!S.privacyMode || !s) return s;
    for (const [needle, repl] of (pmap?.tokens || [])) {
      if (s.includes(needle)) s = s.split(needle).join(repl);
    }
    return s.replace(/[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}/g, "已脱敏账号");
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
      edit: '<path d="M12 20h9"/><path d="M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4Z"/>',
      eye: '<path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7-10-7-10-7Z"/><circle cx="12" cy="12" r="3"/>',
      eyeOff: '<path d="M9.88 9.88a3 3 0 1 0 4.24 4.24"/><path d="M10.73 5.08A10.43 10.43 0 0 1 12 5c6.5 0 10 7 10 7a13.16 13.16 0 0 1-1.67 2.68"/><path d="M6.61 6.61A13.53 13.53 0 0 0 2 12s3.5 7 10 7a9.74 9.74 0 0 0 5.39-1.61"/><line x1="2" y1="2" x2="22" y2="22"/>'
    };
    return `<svg class="ui-ico" width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${map[name] || map.bell}</svg>`;
  }

  function brandMark(size = 24) {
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
        const ra = a.pools?.gemini?.reset_ms || 9e15;
        const rb = b.pools?.gemini?.reset_ms || 9e15;
        return ra - rb;
      });
    }
    return arr.sort((a, b) => {
      if (Boolean(a.pinned) !== Boolean(b.pinned)) return a.pinned ? -1 : 1;
      return Number(b.dispatch_score || 0) - Number(a.dispatch_score || 0);
    });
  }

  function renderTopbar(snap, pmap) {
    const fleet = snap.fleet || {};
    const state = snap.status_state || (snap.connected ? "connected" : "offline");
    const pillCls = state === "connected" ? "" : state === "switching" ? "is-switching" : "is-offline";
    const pillTxt = state === "connected"
      ? `${fleet.ready_accounts || 0}/${fleet.total_accounts || 0}`
      : state === "switching" ? "重连" : "离线";
    const recName = fleet.recommended ? pubName(fleet.recommended.email, fleet.recommended.display_name, pmap) : "";
    const pillTip = `Gemini ${Number(fleet.gemini_capacity || 0).toFixed(2)}/${fleet.gemini_max || 0}`
      + (recName ? ` · 首选 ${recName}` : "");
    const curTheme = resolvedTheme();
    const synced = !S.busy && Date.now() < S.syncOkUntil;

    return `
      <header class="topbar">
        <div class="brand-lockup">
          ${brandMark(24)}
          <h1>额度监控</h1>
          <span class="status-dot-chip ${pillCls}" data-tip="${esc(pillTip)}"><span class="live-dot"></span>${esc(pillTxt)}</span>
        </div>
        <div class="actions">
          <div class="seg-pill" role="tablist" aria-label="视图模式">
            <button type="button" class="seg-btn ${S.viewMode === "focus" ? "active" : ""}" data-view-set="focus" title="仅看当前账号">聚焦</button>
            <button type="button" class="seg-btn ${S.viewMode === "all" ? "active" : ""}" data-view-set="all" title="查看全部账号与双时间线">全景</button>
          </div>
          <button type="button" class="btn icon-only ${S.privacyMode ? "active-toggle" : ""}" id="btn-privacy" title="${S.privacyMode ? "关闭隐私脱敏（当前已遮挡账号与头像）" : "隐私脱敏：录屏时遮挡账号名称与头像"}">
            ${ico(S.privacyMode ? "eyeOff" : "eye", 13)}
          </button>
          <div class="seg-pill" role="group" aria-label="外观模式">
            <button type="button" class="seg-btn ico ${curTheme === "dark" ? "active" : ""}" data-theme-set="dark" title="暗炭模式">${ico("moon", 12)}</button>
            <button type="button" class="seg-btn ico ${curTheme === "light" ? "active" : ""}" data-theme-set="light" title="暖白模式">${ico("sun", 12)}</button>
          </div>
          <button type="button" class="btn icon-only ${S.settingsOpen ? "active-toggle" : ""}" id="btn-settings" title="设置">${ico("sliders", 13)}</button>
          <button type="button" class="btn primary icon-only ${S.busy ? "spinning" : ""}" id="btn-refresh" title="立即强刷实时额度" ${S.busy ? "disabled" : ""}>
            ${synced ? ico("check", 13) : ico("refresh", 13)}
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
        <span class="cc-orb">${ico(iconName, 10)}</span>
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
            <div class="seg" title="对话 Hook 实时触发 + 后台保底轮询">
              ${[10, 30, 60, 180].map((s) => `<button type="button" class="${Number(cfg.poll_interval || 30) === s ? "active" : ""}" data-poll-set="${s}">${s >= 60 ? `${s / 60}m` : `${s}s`}</button>`).join("")}
            </div>
            <div class="seg" title="排序方式">
              ${[["smart", "智能"], ["quota", "余量"], ["reset", "刷新"]].map(([id, lbl]) => `<button type="button" class="${S.sortMode === id ? "active" : ""}" data-sort-mode="${id}">${lbl}</button>`).join("")}
            </div>
          </div>
        </div>
        <div class="settings-row">
          <span style="font-size:11px;color:var(--fg-muted)">上次同步：${snap.last_poll_ms ? fmtAgo(snap.last_poll_ms) : "待同步"}</span>
          <div class="cc-group">
            <button type="button" class="btn" id="btn-test-toast">测试弹窗</button>
            <button type="button" class="btn" id="btn-export-md">导出简报</button>
            <button type="button" class="btn" id="btn-open-logs">动态</button>
          </div>
        </div>
      </section>`;
  }

  // Build faint dashed vertical gridlines along ruler tick positions
  function buildGuidesHtml(positions) {
    return `<div class="tl-guides">${positions.map((p) => `<span class="tl-guide" style="left:${p}%"></span>`).join("")}</div>`;
  }

  function render5hTimeline(accounts, now, pmap) {
    const SCALE_MS = 5 * 3600 * 1000;
    const rows = accounts
      .filter((a) => a.pools?.gemini)
      .map((a) => {
        const gp = a.pools.gemini;
        const isWkOnly = gp.window === "weekly" && gp.reset_ms > now;
        const done = !isWkOnly && (gp.is_refreshed || !gp.reset_ms || gp.reset_ms <= now);
        const remMs = (!isWkOnly && gp.reset_ms > now) ? (gp.reset_ms - now) : 0;
        const pctPos = done ? 0 : isWkOnly ? 100 : Math.max(2, Math.min(100, (remMs / SCALE_MS) * 100));
        return { a, gp, done, isWkOnly, remMs, pctPos };
      })
      .sort((x, y) => {
        if (x.done !== y.done) return x.done ? -1 : 1;
        if (x.isWkOnly !== y.isWkOnly) return x.isWkOnly ? 1 : -1;
        return x.remMs - y.remMs;
      });

    if (!rows.length) return "";

    const activeResets = rows.filter((r) => !r.done && !r.isWkOnly && r.remMs > 0);
    const earliest = activeResets.length ? activeResets[0] : null;
    const headerRight = earliest
      ? `<span class="tl-next-clock" data-reset="${earliest.gp.reset_ms}">${fmtClockPlain(earliest.remMs)}</span>`
      : `<span class="tl-next-clock is-done">✓ 5h 全部就绪</span>`;

    const tickPcts = [0, 20, 40, 60, 80, 100];
    const rulerHtml = tickPcts.map((p, i) => {
      const cls = i === 0 ? "first" : i === tickPcts.length - 1 ? "last" : "";
      const lbl = i === 0 ? "现在" : `+${i}h`;
      return `<span class="tl-tick ${cls}" style="left:${p}%">${lbl}</span>`;
    }).join("");
    const guides = buildGuidesHtml([20, 40, 60, 80]);

    const lanesHtml = rows.map(({ a, gp, done, isWkOnly, pctPos }) => {
      const name = pubName(a.email, a.display_name, pmap);
      const frac = done ? 1 : Number(gp.fraction || 0);
      const tone = done ? "ok" : meterTone(frac);
      const barCol = done ? "var(--ok)" : isWkOnly ? "var(--danger)" : meterVar(frac);
      const pinCls = done ? "is-ready" : isWkOnly ? "is-danger" : "";
      const pinLeft = done ? 0 : pctPos;
      const tip = isWkOnly
        ? `${name} · 5h 受周限约束`
        : done
          ? `${name} · 5h 已刷新就绪 (${fmtPct(frac)})`
          : `${name} · 5h 余 ${fmtPct(frac)} · 将于 ${fmtTime(gp.reset_ms)} 刷新`;
      const rightHtml = isWkOnly
        ? `<div class="tl-right danger">周限中</div>`
        : done
          ? `<div class="tl-right ok">就绪</div>`
          : `<div class="tl-right" data-reset="${gp.reset_ms}">${fmtClockPlain(gp.reset_ms - now)}</div>`;

      return `
        <div class="tl-who">
          <div class="tl-who-left">
            <span class="tl-dot" style="background:${a.is_current ? "var(--ok)" : barCol}"></span>
            <span class="tl-name ${a.is_current ? "is-cur" : ""}">${esc(name)}</span>
          </div>
          <span class="tl-pct-pill ${tone}">${fmtPct(frac)}</span>
        </div>
        <div class="tl-lane">
          ${guides}
          <div class="tl-track">
            <div class="tl-fill" style="width:${done ? 100 : pctPos.toFixed(1)}%;background:${barCol};opacity:${done ? 0.35 : 0.78}"></div>
            <div class="tl-pin ${pinCls}" style="left:${pinLeft.toFixed(1)}%;border-color:${barCol}" data-tip="${esc(tip)}"></div>
          </div>
        </div>
        ${rightHtml}`;
    }).join("");

    return `
      <section class="tl-panel">
        <div class="tl-panel-head">
          <div class="tl-panel-title-wrap">
            <span class="tl-badge is-5h">5h</span>
            <span class="tl-panel-title">短期窗口恢复</span>
          </div>
          ${headerRight}
        </div>
        <div class="tl-board">
          <div class="tl-ruler-sp"></div>
          <div class="tl-ruler-track">${rulerHtml}</div>
          <div class="tl-ruler-sp"></div>
          ${lanesHtml}
        </div>
      </section>`;
  }

  function render1wTimeline(accounts, now, pmap) {
    const SCALE_MS = 7 * 86400 * 1000;
    const rows = accounts.map((a) => {
      const wi = a.weekly_info;
      const gp = a.pools?.gemini;
      let wkReset = 0;
      let wkFrac = null;
      if (wi && wi.reset_ms > now) {
        wkReset = wi.reset_ms;
        wkFrac = Number(wi.fraction ?? 0);
      } else if (gp && gp.window === "weekly" && gp.reset_ms > now) {
        wkReset = gp.reset_ms;
        wkFrac = Number(gp.fraction ?? 0);
      }
      const remMs = wkReset > now ? (wkReset - now) : 0;
      const pctPos = remMs > 0 ? Math.max(3, Math.min(100, (remMs / SCALE_MS) * 100)) : 0;
      return { a, wkReset, wkFrac, remMs, pctPos };
    }).sort((x, y) => {
      const hx = x.remMs > 0 ? 0 : 1;
      const hy = y.remMs > 0 ? 0 : 1;
      if (hx !== hy) return hx - hy;
      return x.remMs - y.remMs;
    });

    if (!rows.length) return "";

    const active = rows.filter((r) => r.remMs > 0);
    const earliest = active.length ? active[0] : null;
    const headerRight = earliest
      ? `<span class="tl-next-clock is-week" data-week-reset-short="${earliest.wkReset}">${fmtWeekShort(earliest.remMs)}</span>`
      : `<span class="tl-panel-sub">切号后自动采集周限</span>`;

    const tickDays = [0, 2, 4, 6, 7];
    const rulerHtml = tickDays.map((d, i) => {
      const left = (d / 7) * 100;
      const cls = i === 0 ? "first" : i === tickDays.length - 1 ? "last" : "";
      const lbl = d === 0 ? "今天" : `+${d}d`;
      return `<span class="tl-tick ${cls}" style="left:${left.toFixed(1)}%">${lbl}</span>`;
    }).join("");
    const guides = buildGuidesHtml([28.57, 57.14, 85.71]);

    const lanesHtml = rows.map(({ a, wkReset, wkFrac, remMs, pctPos }) => {
      const name = pubName(a.email, a.display_name, pmap);
      if (!remMs) {
        return `
          <div class="tl-who">
            <div class="tl-who-left">
              <span class="tl-dot" style="background:var(--fg-dim)"></span>
              <span class="tl-name">${esc(name)}</span>
            </div>
            <span class="tl-pct-pill">—</span>
          </div>
          <div class="tl-lane">
            ${guides}
            <div class="tl-track"><div class="tl-fill" style="width:0%"></div></div>
          </div>
          <div class="tl-right">待同步</div>`;
      }
      const tone = meterTone(wkFrac);
      const barCol = wkFrac <= 0.001 ? "var(--danger)" : wkFrac < 0.2 ? "var(--warn)" : "var(--week)";
      const tip = `${name} · 1w 余 ${fmtPct(wkFrac)} · 将于 ${fmtTime(wkReset)} 重置`;

      return `
        <div class="tl-who">
          <div class="tl-who-left">
            <span class="tl-dot" style="background:${a.is_current ? "var(--ok)" : barCol}"></span>
            <span class="tl-name ${a.is_current ? "is-cur" : ""}">${esc(name)}</span>
          </div>
          <span class="tl-pct-pill ${tone}">${fmtPct(wkFrac)}</span>
        </div>
        <div class="tl-lane">
          ${guides}
          <div class="tl-track">
            <div class="tl-fill" style="width:${pctPos.toFixed(1)}%;background:${barCol};opacity:0.78"></div>
            <div class="tl-pin is-week ${wkFrac <= 0.001 ? "is-danger" : ""}" style="left:${pctPos.toFixed(1)}%;border-color:${barCol}" data-tip="${esc(tip)}"></div>
          </div>
        </div>
        <div class="tl-right ${wkFrac <= 0.001 ? "danger" : ""}" title="${esc(fmtDateShort(wkReset) + " 刷新")}"><span data-week-reset-short="${wkReset}">${fmtWeekShort(remMs)}</span></div>`;
    }).join("");

    return `
      <section class="tl-panel">
        <div class="tl-panel-head">
          <div class="tl-panel-title-wrap">
            <span class="tl-badge is-1w">1w</span>
            <span class="tl-panel-title">每周总额度重置</span>
          </div>
          ${headerRight}
        </div>
        <div class="tl-board">
          <div class="tl-ruler-sp"></div>
          <div class="tl-ruler-track">${rulerHtml}</div>
          <div class="tl-ruler-sp"></div>
          ${lanesHtml}
        </div>
      </section>`;
  }

  function renderTimelines(accounts, now, pmap) {
    const h5 = render5hTimeline(accounts, now, pmap);
    const w1 = render1wTimeline(accounts, now, pmap);
    if (!h5 && !w1) return "";
    return `<div class="tl-pair">${h5}${w1}</div>`;
  }

  function renderDualMeters(acct, now) {
    const gem = acct.pools?.gemini;
    const wi = acct.weekly_info;

    // Box 1: 5h Window
    let box5h = "";
    if (gem) {
      const isWkOnly = gem.window === "weekly" && gem.reset_ms > now;
      const done = !isWkOnly && (gem.is_refreshed || !gem.reset_ms || gem.reset_ms <= now);
      const f = done ? 1 : Number(gem.fraction || 0);
      const pctNum = Math.round(f * 100);
      const tone = done ? "ok" : meterTone(f);
      const col = done ? "var(--ok)" : meterVar(f);
      const clockAt = (!done && gem.reset_ms > now) ? `<span class="meter-clock-at">${fmtTime(gem.reset_ms)}</span>` : "";
      const cd = done
        ? `<span class="meter-cd ok">已刷新</span>`
        : gem.reset_ms > now
          ? (isWkOnly
            ? `<span class="meter-cd ${tone}" data-week-reset-short="${gem.reset_ms}">${fmtWeekShort(gem.reset_ms - now)}</span>`
            : `<span class="meter-cd ${tone}" data-reset="${gem.reset_ms}">${fmtClockPlain(gem.reset_ms - now)}</span>`)
          : `<span class="meter-cd">—</span>`;

      box5h = `
        <div class="meter-box">
          <div class="meter-head">
            <div class="meter-title">
              <span class="meter-tag">${isWkOnly ? "1w" : "5h"}</span>
              <span class="meter-pct ${tone}">${fmtPct(f)}</span>
            </div>
            <div class="meter-right">${clockAt}${cd}</div>
          </div>
          <div class="meter-track"><div class="meter-fill" style="width:${pctNum}%;background:${col}"></div></div>
        </div>`;
    } else {
      box5h = `<div class="meter-box"><span class="chip-sm">暂无 5h 数据</span></div>`;
    }

    // Box 2: 1w Window (always separate visual box unless 5h was already weekly-only)
    let box1w = "";
    const isWkOnly = Boolean(gem && gem.window === "weekly" && gem.reset_ms > now);
    if (!isWkOnly) {
      if (wi && wi.reset_ms > now) {
        const wf = Number(wi.fraction ?? 0);
        const wpct = Math.round(wf * 100);
        const wtone = meterTone(wf);
        const wcol = wf <= 0.001 ? "var(--danger)" : wf < 0.2 ? "var(--warn)" : "var(--week)";
        box1w = `
          <div class="meter-box">
            <div class="meter-head">
              <div class="meter-title">
                <span class="meter-tag is-1w">1w</span>
                <span class="meter-pct sub ${wtone}">${fmtPct(wf)}</span>
              </div>
              <div class="meter-right">
                <span class="meter-clock-at">${fmtDateShort(wi.reset_ms)}</span>
                <span class="meter-cd ${wf <= 0.001 ? "danger" : ""}" data-week-reset-short="${wi.reset_ms}">${fmtWeekShort(wi.reset_ms - now)}</span>
              </div>
            </div>
            <div class="meter-track"><div class="meter-fill" style="width:${wpct}%;background:${wcol}"></div></div>
          </div>`;
      } else {
        box1w = `
          <div class="meter-box">
            <div class="meter-head">
              <div class="meter-title"><span class="meter-tag is-1w">1w</span><span class="chip-sm">切号后同步</span></div>
              <span class="meter-cd">—</span>
            </div>
          </div>`;
      }
    }

    let whisper = "";
    if (gem?.burn && gem.burn.rate_per_hour > 0.005 && !gem.is_refreshed && gem.fraction > 0.001) {
      const rate = `${(gem.burn.rate_per_hour * 100).toFixed(0)}%/h`;
      const eta = gem.burn.eta_deplete_ms ? `预计 ${fmtTime(gem.burn.eta_deplete_ms)} 用尽` : "";
      whisper = `<div class="card-whisper"><span>燃速 ${rate}</span><span>${eta}</span></div>`;
    }

    return `<div class="dual-meters">${box5h}${box1w}</div>${whisper}`;
  }

  function renderAccountCard(acct, now, pmap) {
    const wi = acct.weekly_info;
    const isWeekOut = acct.status === "week_locked" || (wi && wi.reset_ms > now && Number(wi.fraction) <= 0.001);
    const displayName = pubName(acct.email, acct.display_name, pmap);

    let avInner = "";
    if (S.privacyMode) {
      avInner = esc(pubAvatarCode(acct.email, pmap));
    } else {
      const avUri = cleanAvatar(acct.avatar);
      avInner = avUri ? `<img src="${avUri}" alt=""/>` : esc((displayName[0] || "?").toUpperCase());
    }

    const metaChip = acct.is_current
      ? `<span class="chip-sm live">在线</span>`
      : `<span class="chip-sm">${fmtAgo(acct.last_seen_ms)}</span>`;
    const stateChip = isWeekOut ? `<span class="chip-sm bad">· 周耗尽</span>` : "";

    const delBtn = acct.is_current ? "" : `<button type="button" class="ico-act ${S.confirmDel === acct.email ? "danger" : ""}" data-del="${esc(acct.email)}" title="移除记录">${S.confirmDel === acct.email ? "确认" : "✕"}</button>`;
    const nameTip = S.privacyMode
      ? `${displayName}${acct.plan ? " · " + acct.plan : ""}`
      : `${acct.email}${acct.plan ? " · " + acct.plan : ""}`;

    return `
      <article class="acct-card ${acct.is_current ? "is-current" : ""} ${isWeekOut ? "is-week-out" : ""}">
        <div class="card-head">
          <div class="av-wrap">
            <div class="avatar ${S.privacyMode ? "is-masked" : ""}">${avInner}</div>
            ${acct.is_current ? '<span class="av-presence" title="当前登录账号"></span>' : ""}
          </div>
          <div class="who">
            <div class="acct-name" data-tip="${esc(nameTip)}">${esc(displayName)}</div>
            ${metaChip}${stateChip}
          </div>
          <div class="card-tools">
            <button type="button" class="ico-act ${acct.pinned ? "is-pinned" : ""}" data-pin="${esc(acct.email)}" title="${acct.pinned ? "取消置顶" : "置顶"}">${ico("star", 11)}</button>
            ${S.privacyMode ? "" : `<button type="button" class="ico-act" data-alias-edit="${esc(acct.email)}" title="备注">${ico("edit", 11)}</button>`}
            ${delBtn}
          </div>
        </div>
        ${renderDualMeters(acct, now)}
      </article>`;
  }

  function renderFooter(snap, pmap) {
    const evs = snap.events || [];
    const cur = evs.length ? evs[S.tickIdx % evs.length] : null;
    const pollSec = snap.config?.poll_interval || 30;
    const txt = cur ? maskText(cur.text, pmap) : "全自动实时监控中";
    return `
      <footer class="foot-bar" id="btn-footer-logs" data-tip="点击查看最近动态">
        <div class="foot-left">
          <span class="ev-dot ${cur ? esc(cur.type) : ""}"></span>
          <span class="foot-msg" id="ticker-text">${esc(txt)}</span>
        </div>
        <div class="foot-right">
          <span id="ticker-time">${cur ? fmtTime(cur.ts_ms) : ""}</span>
          <span>· Hook · ${pollSec >= 60 ? `${pollSec / 60}m` : `${pollSec}s`}</span>
        </div>
      </footer>`;
  }

  function renderModals(pmap) {
    if (S.aliasModalEmail && !S.privacyMode) {
      modalRoot.innerHTML = `
        <div class="modal-backdrop" id="modal-backdrop">
          <div class="modal-dialog" style="max-width:360px">
            <div class="modal-head">
              <span class="modal-title">设置备注</span>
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
              ${evs.length ? evs.map((ev) => {
                const line = maskText(ev.text, pmap);
                return `
                  <div class="log-row">
                    <div style="display:flex;align-items:center;gap:7px;min-width:0;flex:1">
                      <span class="ev-dot ${esc(ev.type)}"></span>
                      <span class="log-txt" title="${esc(line)}">${esc(line)}</span>
                    </div>
                    <span style="color:var(--fg-muted);font-size:10.5px;flex-shrink:0">${fmtTime(ev.ts_ms)}</span>
                  </div>`;
              }).join("") : '<div style="text-align:center;color:var(--fg-muted);padding:16px">暂无动态</div>'}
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
      return gp ? (gp.reset_ms && gp.reset_ms <= now ? "1" : "0") : "n";
    }).join("|");
  }

  function renderFocusBody(snap, sorted, now, pmap) {
    const cur = sorted.find((a) => a.is_current) || sorted[0];
    if (!cur) {
      return `<div class="empty-state">${brandMark(32)}<span>等待同步首个账号</span></div>`;
    }
    const cardHtml = renderAccountCard(cur, now, pmap).replace('class="acct-card ', 'class="acct-card focus-card ');
    const bak = snap.fleet?.recommended_backup;
    const gem = cur.pools?.gemini;
    const needSwitch = cur.status === "week_locked" || cur.status === "exhausted" || cur.status === "low" || (gem && gem.fraction < 0.2);
    const bakName = bak ? pubName(bak.email, bak.display_name, pmap) : "";
    const curName = pubName(cur.email, cur.display_name, pmap);

    const hintHtml = bak
      ? `<div class="focus-hint">
           <span>${needSwitch ? "建议切换：" : "备用就绪："}<strong>${esc(bakName)}</strong>（${fmtPct(bak.fraction)}）</span>
           <button type="button" class="focus-hint-btn" data-view-set="all">全部 ${sorted.length} 个 →</button>
         </div>`
      : (sorted.length > 1
        ? `<div class="focus-hint"><span>聚焦 <strong>${esc(curName)}</strong></span><button type="button" class="focus-hint-btn" data-view-set="all">全部 (${sorted.length}) →</button></div>`
        : "");
    return `<div class="focus-wrap">${cardHtml}${hintHtml}</div>`;
  }

  function render() {
    applyTheme();
    const snap = S.snap;
    if (!snap) {
      root.innerHTML = `<div class="shell"><div class="empty-state">${brandMark(32)}<span>${S.err ? esc(S.err) : "正在连接…"}</span></div></div>`;
      return;
    }
    const now = Date.now();
    const pmap = buildPrivacyMap(snap);
    const sorted = sortAccounts(snap.accounts || []);
    const isFocus = S.viewMode === "focus";
    const mainBody = isFocus
      ? renderFocusBody(snap, sorted, now, pmap)
      : `${renderTimelines(sorted, now, pmap)}
         ${sorted.length ? `<div class="acct-grid">${sorted.map((acct) => renderAccountCard(acct, now, pmap)).join("")}</div>` : `<div class="empty-state">${brandMark(32)}<span>等待同步首个账号</span></div>`}`;

    root.innerHTML = `
      <div class="shell">
        ${renderTopbar(snap, pmap)}
        ${renderSettingsPopover(snap)}
        ${snap.error && !snap.connected ? `<div class="banner ${snap.status_state === "switching" ? "is-warn" : ""}">${ico("alert", 13)}<span>${esc(maskText(snap.error, pmap))}</span></div>` : ""}
        ${S.err ? `<div class="banner">${ico("alert", 13)}<span>${esc(maskText(S.err, pmap))}</span></div>` : ""}
        ${mainBody}
        ${renderFooter(snap, pmap)}
      </div>
      <div id="ag-toast" class="ag-toast" role="status" aria-live="polite"></div>`;

    S.flipKey = computeFlipKey(snap, now);
    convertTitles(root);
    renderModals(pmap);
  }

  // ── Smart Floating Tooltip ───────────────────────────────────────────────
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
  function convertTitles(scope) {
    (scope || document).querySelectorAll("[title]").forEach((el) => {
      const v = el.getAttribute("title");
      if (v) el.setAttribute("data-tip", v);
      el.removeAttribute("title");
    });
  }
  function positionTip(t) {
    const el = ensureTip();
    const r = t.getBoundingClientRect();
    const bw = el.offsetWidth || 160;
    const bh = el.offsetHeight || 28;
    const gap = 8;
    const place = (r.top - bh - gap >= 6) ? "top" : "bottom";
    const rawLeft = r.left + r.width / 2 - bw / 2;
    const left = Math.max(8, Math.min(window.innerWidth - bw - 8, rawLeft));
    const top = place === "top" ? (r.top - bh - gap) : (r.bottom + gap);
    const arrowX = Math.max(12, Math.min(bw - 12, r.left + r.width / 2 - left));
    el.setAttribute("data-placement", place);
    el.style.setProperty("--arrow-x", `${arrowX}px`);
    el.style.transform = `translate3d(${Math.round(left)}px, ${Math.round(top)}px, 0)`;
  }
  function hideTip(immediate) {
    clearTimeout(tipShow);
    clearTimeout(tipHide);
    tipTarget = null;
    if (!tipEl) return;
    if (immediate) tipEl.classList.remove("is-open");
    else tipHide = setTimeout(() => { if (!tipTarget && tipEl) tipEl.classList.remove("is-open"); }, 70);
  }
  function initTooltips() {
    if (tipInited) return;
    tipInited = true;
    const find = (n) => (n && n.nodeType === 1 && n.closest) ? n.closest("[data-tip]") : null;
    document.addEventListener("pointerover", (e) => {
      const t = find(e.target);
      if (!t || t === tipTarget) return;
      clearTimeout(tipShow);
      clearTimeout(tipHide);
      tipTarget = t;
      tipShow = setTimeout(() => {
        if (tipTarget !== t || !t.isConnected) return;
        const txt = t.getAttribute("data-tip");
        if (!txt) return;
        const el = ensureTip();
        el.innerHTML = `<div class="ag-tip-body">${esc(txt)}<span class="ag-tip-arrow"></span></div>`;
        positionTip(t);
        requestAnimationFrame(() => { if (tipTarget === t) { positionTip(t); el.classList.add("is-open"); } });
      }, 45);
    }, true);
    document.addEventListener("pointerout", (e) => { if (tipTarget && !find(e.relatedTarget)) hideTip(false); }, true);
    document.addEventListener("pointerdown", () => hideTip(true), true);
    window.addEventListener("scroll", () => hideTip(true), true);
  }

  function buildMarkdownReport(snap) {
    const pmap = buildPrivacyMap(snap);
    const fleet = snap.fleet || {};
    const lines = [
      `# Antigravity Gemini 额度监控 (${fmtTime(snap.now_ms)})`,
      `- Gemini 算力：${Number(fleet.gemini_capacity || 0).toFixed(2)}/${fleet.gemini_max || 0} (${Math.round(fleet.gemini_pct || 0)}%)`,
      ""
    ];
    (snap.accounts || []).forEach((a) => {
      const gp = a.pools?.gemini;
      const wi = a.weekly_info;
      const label = pubName(a.email, a.display_name, pmap);
      const idStr = S.privacyMode ? "" : ` (\`${a.email}\`)`;
      const wkStr = wi ? ` · 1w ${fmtPct(wi.fraction)}` : "";
      lines.push(`- ${a.is_current ? "**[在线]** " : ""}**${label}**${idStr}：5h ${gp ? fmtPct(gp.fraction) : "—"}${wkStr}`);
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
        a.email, a.alias, a.pinned, a.status,
        a.weekly_info?.fraction, a.weekly_info?.reset_ms,
        a.pools?.gemini?.fraction, a.pools?.gemini?.reset_ms, a.pools?.gemini?.burn?.rate_per_hour
      ])
    ]);
  }

  async function pollSnapshot() {
    if (S.busy) return;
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
          if (!S.aliasModalEmail) render();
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
    if (!S.aliasModalEmail && computeFlipKey(S.snap, now) !== S.flipKey) {
      render();
      return;
    }
    root.querySelectorAll("[data-reset]").forEach((el) => {
      el.textContent = fmtClockPlain(Number(el.dataset.reset) - now);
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
    const pmap = buildPrivacyMap(S.snap);
    txt.textContent = maskText(ev.text, pmap);
    tm.textContent = fmtTime(ev.ts_ms);
  }

  root.addEventListener("click", async (e) => {
    if (e.target.closest("#btn-footer-logs")) {
      S.logModalOpen = true;
      renderModals(buildPrivacyMap(S.snap));
      return;
    }
    const btn = e.target.closest("button");
    if (!btn) return;

    if (btn.id === "btn-privacy") {
      S.privacyMode = !S.privacyMode;
      S.privacyDirty = true;
      if (S.privacyMode) S.aliasModalEmail = "";
      render();
      showToast(S.privacyMode ? "已开启脱敏（账号与头像已隐藏）" : "已关闭脱敏");
      app.callServerTool({ name: "save_ui_prefs", arguments: { privacy_mode: S.privacyMode } }).catch(() => {});
      return;
    }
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
        S.syncOkUntil = Date.now() + 2000;
        showToast("已同步实时额度");
        setTimeout(() => render(), 2100);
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
      renderModals(buildPrivacyMap(S.snap));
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
      showToast(`保底轮询设为 ${btn.dataset.pollSet}s`);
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
    if (btn.dataset.aliasEdit && !S.privacyMode) {
      const target = (S.snap?.accounts || []).find((a) => a.email === btn.dataset.aliasEdit);
      S.aliasModalEmail = btn.dataset.aliasEdit;
      S.aliasInput = target?.alias || "";
      renderModals(buildPrivacyMap(S.snap));
      setTimeout(() => {
        const inp = document.getElementById("alias-input");
        if (inp) { inp.focus(); inp.select(); }
      }, 20);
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

  root.addEventListener("change", (e) => {
    const key = e.target?.dataset?.cfg;
    if (key) callTool("set_quota_config", { [key]: e.target.checked });
  });

  modalRoot.addEventListener("click", async (e) => {
    if (e.target.id === "modal-backdrop" || e.target.id === "btn-modal-close" || e.target.id === "btn-modal-close-2") {
      S.aliasModalEmail = ""; S.logModalOpen = false;
      renderModals(buildPrivacyMap(S.snap));
      return;
    }
    if (e.target.id === "btn-alias-save" && S.aliasModalEmail) {
      const email = S.aliasModalEmail;
      const val = document.getElementById("alias-input")?.value || "";
      S.aliasModalEmail = ""; renderModals(buildPrivacyMap(S.snap));
      await callTool("set_account_meta", { email, alias: val });
      showToast("备注已保存");
    }
  });

  modalRoot.addEventListener("keydown", (e) => {
    if (e.target.id === "alias-input") {
      if (e.key === "Enter") { e.preventDefault(); document.getElementById("btn-alias-save")?.click(); }
      else if (e.key === "Escape") { e.preventDefault(); S.aliasModalEmail = ""; renderModals(buildPrivacyMap(S.snap)); }
    }
  });

  window.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && (S.aliasModalEmail || S.logModalOpen)) {
      S.aliasModalEmail = ""; S.logModalOpen = false;
      renderModals(buildPrivacyMap(S.snap));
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
    if (!S.aliasModalEmail) render();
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
