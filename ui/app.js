(() => {
  const ExtApps = window.__MCP_EXT_APPS__;
  if (!ExtApps || !ExtApps.App) {
    throw new Error("MCP Ext-Apps SDK failed to load");
  }
  const APP_VERSION = "3.0.0";
  const DEFAULT_REPO_URL = "https://github.com/LEFTX1/antigravity-quota-matrix";
  const app = new ExtApps.App({ name: "额度监控", version: APP_VERSION }, {});
  const root = document.getElementById("app");
  const modalRoot = document.getElementById("modal-root");

  const S = {
    snap: null,
    acctList: [],
    err: "",
    errUntil: 0,
    busy: false,
    syncOkUntil: 0,
    confirmDel: null,
    flipKey: "",
    lastDigest: "",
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
    aliasModalEmail: "",
    aliasInput: "",
    updateModalOpen: false,
    updateChecking: false,
    updateApplying: false,
    updateInfo: null,
    updateNotice: "",
    updateErr: "",
    timelineOpen: false,
    timelineDirty: false,
    timelineScope: "all",
    timelineMetric: "tokens",
    timelineTokenUnit: "fresh",
    timelineRange: "24h",
    timelineData: null,
    timelineLoading: false,
    timelineErr: "",
    timelineHoverIdx: -1,
    tlLeftMode: "relay",
    tlShowWaterline: true,
    timelineLayout: null,
    timelineLastFetchAt: 0,
    timelineSeq: 0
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
    if (!S.timelineDirty) {
      if (typeof cfg.timeline_open === "boolean") S.timelineOpen = cfg.timeline_open;
      if (typeof cfg.timeline_scope === "string" && cfg.timeline_scope) S.timelineScope = cfg.timeline_scope;
      if (cfg.timeline_metric === "tokens" || cfg.timeline_metric === "quota") S.timelineMetric = cfg.timeline_metric;
      if (cfg.timeline_token_unit === "fresh" || cfg.timeline_token_unit === "total" || cfg.timeline_token_unit === "usd") {
        S.timelineTokenUnit = cfg.timeline_token_unit;
      }
      if (cfg.timeline_range === "1h" || cfg.timeline_range === "6h" || cfg.timeline_range === "24h" || cfg.timeline_range === "7d") {
        S.timelineRange = cfg.timeline_range;
      }
    }
    const acctEmails = new Set((snap?.accounts || []).map((a) => a.email));
    if (S.timelineScope !== "all" && acctEmails.size && !acctEmails.has(S.timelineScope)) {
      S.timelineScope = "all";
    }
  }

  function fmtHm(ms) {
    if (!ms) return "—";
    const d = new Date(ms);
    return pad2(d.getHours()) + ":" + pad2(d.getMinutes());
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

  const WEEKLY_LIMIT_THRESHOLD = 0.05;
  const EXHAUSTED_THRESHOLD = 0.01;

  function quotaTier5h(frac) {
    const f = Number(frac || 0);
    if (f >= 0.5) return { cls: "ok", col: "var(--ok)" };
    if (f >= 0.2) return { cls: "warn", col: "var(--warn)" };
    return { cls: "danger", col: "var(--danger)" };
  }

  function quotaTier1w(frac) {
    const f = Number(frac || 0);
    if (f >= 0.5) return { cls: "ok", col: "var(--ok)" };
    if (f > WEEKLY_LIMIT_THRESHOLD) return { cls: "warn", col: "var(--warn)" };
    return { cls: "danger", col: "var(--danger)" };
  }

  function evalAccount(acct, now) {
    const gem = acct.pools?.gemini;
    const wi = acct.weekly_info;

    let frac1w = null;
    let reset1w = 0;
    if (wi && wi.reset_ms > now) {
      frac1w = Number(wi.fraction ?? 0);
      reset1w = wi.reset_ms;
    } else if (gem && gem.window === "weekly" && gem.reset_ms > now) {
      frac1w = Number(gem.fraction ?? 0);
      reset1w = gem.reset_ms;
    }

    const weekLocked = acct.status === "week_locked" || (frac1w !== null && frac1w <= WEEKLY_LIMIT_THRESHOLD && reset1w > now);
    // 周额度归零/周限锁定时，5h 额度同步归零并屏蔽燃速预测
    const isWkOnly = Boolean(!weekLocked && gem && gem.window === "weekly" && gem.reset_ms > now);
    const done5h = Boolean(!weekLocked && gem && !isWkOnly && (gem.is_refreshed || !gem.reset_ms || gem.reset_ms <= now));
    const frac5h = !gem ? null : weekLocked ? 0 : (isWkOnly ? frac1w : (done5h ? 1 : Number(gem.fraction || 0)));
    const reset5h = (!gem || weekLocked || isWkOnly || done5h) ? 0 : gem.reset_ms;
    const usableNow = !weekLocked && frac5h !== null && frac5h > EXHAUSTED_THRESHOLD;

    // 统一可用性判定：0=可用(绿)，1=冷却/不可用(红)，2=周限/不可用(红)
    let tier = 2;
    let verdict = "周限";
    let verdictCls = "no";
    if (usableNow) {
      tier = 0;
      verdict = "可用";
      verdictCls = "ok";
    } else if (!weekLocked) {
      tier = 1;
      verdict = "冷却";
      verdictCls = "no";
    }

    return {
      isWkOnly, done5h, frac5h, reset5h,
      frac1w, reset1w, weekLocked, usableNow,
      tier, verdict, verdictCls,
      burn: usableNow ? (gem?.burn || null) : null
    };
  }

  /** 按“现在可用 -> 5h最快恢复 -> 周限最快解锁”顺序统一归并排列账号 */
  function rankTimelineRows(accounts, now) {
    return accounts.map((a) => ({ a, ev: evalAccount(a, now) }))
      .sort((x, y) => {
        if (x.ev.tier !== y.ev.tier) return x.ev.tier - y.ev.tier;
        if (x.ev.tier === 0) return (y.ev.frac5h || 0) - (x.ev.frac5h || 0);
        if (x.ev.tier === 1) return (x.ev.reset5h || 9e15) - (y.ev.reset5h || 9e15);
        return (x.ev.reset1w || 9e15) - (y.ev.reset1w || 9e15);
      });
  }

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
      check: '<polyline points="20 6 9 17 4 12"/>',
      sun: '<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M6.34 17.66l-1.41 1.41M19.07 4.93l-1.41 1.41"/>',
      moon: '<path d="M21 12.79A9 9 0 1 1 11.21 3a7 7 0 0 0 9.79 9.79z"/>',
      sliders: '<line x1="4" y1="21" x2="4" y2="14"/><line x1="4" y1="10" x2="4" y2="3"/><line x1="12" y1="21" x2="12" y2="12"/><line x1="12" y1="8" x2="12" y2="3"/><line x1="20" y1="21" x2="20" y2="16"/><line x1="20" y1="12" x2="20" y2="3"/><line x1="1" y1="14" x2="7" y2="14"/><line x1="9" y1="8" x2="15" y2="8"/><line x1="17" y1="16" x2="23" y2="16"/>',
      alert: '<path d="M10.29 3.86L1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0z"/><line x1="12" y1="9" x2="12" y2="13"/><line x1="12" y1="17" x2="12.01" y2="17"/>',
      star: '<polygon points="12 2 15.09 8.26 22 9.27 17 14.14 18.18 21.02 12 17.77 5.82 21.02 7 14.14 2 9.27 8.91 8.26 12 2"/>',
      edit: '<path d="M12 20h9"/><path d="M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4Z"/>',
      eye: '<path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7-10-7-10-7Z"/><circle cx="12" cy="12" r="3"/>',
      eyeOff: '<path d="M9.88 9.88a3 3 0 1 0 4.24 4.24"/><path d="M10.73 5.08A10.43 10.43 0 0 1 12 5c6.5 0 10 7 10 7a13.16 13.16 0 0 1-1.67 2.68"/><path d="M6.61 6.61A13.53 13.53 0 0 0 2 12s3.5 7 10 7a9.74 9.74 0 0 0 5.39-1.61"/><line x1="2" y1="2" x2="22" y2="22"/>',
      chart: '<path d="M3 3v18h18"/><path d="M7 15l4-4 4 3 5-6"/>',
      chevDown: '<polyline points="6 9 12 15 18 9"/>',
      chevUp: '<polyline points="18 15 12 9 6 15"/>',
      update: '<circle cx="12" cy="12" r="9"/><polyline points="16 12 12 8 8 12"/><line x1="12" y1="16" x2="12" y2="8"/>',
      copy: '<rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/>',
      external: '<path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/><polyline points="15 3 21 3 21 9"/><line x1="10" y1="14" x2="21" y2="3"/>'
    };
    return `<svg class="ui-ico" width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${map[name] || map.check}</svg>`;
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
    const readyCount = fleet.ready_accounts || 0;
    const pillCls = state === "connected" ? (readyCount > 0 ? "" : "is-empty") : state === "switching" ? "is-switching" : "is-offline";
    const pillTxt = state === "connected"
      ? `${fleet.ready_accounts || 0}/${fleet.total_accounts || 0} 可用`
      : state === "switching" ? "重连" : "离线";
    const recName = fleet.recommended ? pubName(fleet.recommended.email, fleet.recommended.display_name, pmap) : "";
    const pillTip = `Gemini 算力 ${Number(fleet.gemini_capacity || 0).toFixed(2)}/${fleet.gemini_max || 0}`
      + (recName ? ` · 首选 ${recName}` : "");
    const curTheme = resolvedTheme();
    const synced = !S.busy && Date.now() < S.syncOkUntil;
    const upd = S.updateInfo;
    const hasNew = Boolean(upd?.has_update && !upd?.restart_required);
    const restartReq = Boolean(upd?.restart_required);
    const updCur = upd?.current_version || APP_VERSION;
    const updLatest = upd?.latest_version || updCur;
    const updBtnCls = hasNew ? "upd-btn has-new" : restartReq ? "icon-only upd-btn has-restart" : "icon-only upd-btn";
    const updTip = hasNew
      ? `发现新版本 v${updLatest}（当前 v${updCur}）· 点击查看`
      : restartReq
        ? `已更新至 v${updLatest} · 请重载插件或重启 Antigravity 生效`
        : `检查更新 · 当前 v${updCur}`;
    const updInner = hasNew
      ? `${ico("update", 12)}<span class="new-badge">NEW</span>`
      : restartReq
        ? ico("check", 13)
        : ico("update", 13);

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
            <button type="button" class="seg-btn ${S.viewMode === "all" ? "active" : ""}" data-view-set="all" title="全景总览图">全景</button>
          </div>
          <button type="button" class="btn icon-only ${S.privacyMode ? "active-toggle" : ""}" id="btn-privacy" title="${S.privacyMode ? "关闭隐私脱敏" : "隐私脱敏：录屏时遮挡账号与头像"}">
            ${ico(S.privacyMode ? "eyeOff" : "eye", 13)}
          </button>
          <div class="seg-pill" role="group" aria-label="外观模式">
            <button type="button" class="seg-btn ico ${curTheme === "dark" ? "active" : ""}" data-theme-set="dark" title="暗炭模式">${ico("moon", 12)}</button>
            <button type="button" class="seg-btn ico ${curTheme === "light" ? "active" : ""}" data-theme-set="light" title="暖白模式">${ico("sun", 12)}</button>
          </div>
          <button type="button" class="btn ${updBtnCls}${S.updateChecking ? " spinning" : ""}" id="btn-update" title="${esc(updTip)}">${updInner}</button>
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
    const upd = S.updateInfo;
    const hasNew = Boolean(upd?.has_update && !upd?.restart_required);
    const curVer = upd?.current_version || APP_VERSION;
    const latestVer = upd?.latest_version || curVer;
    return `
      <section class="settings-panel">
        <div class="settings-row">
          <span style="font-size:11.5px;color:var(--fg-muted)">上次同步：${snap.last_poll_ms ? fmtAgo(snap.last_poll_ms) : "待同步"}</span>
          <div class="settings-controls">
            <div class="seg" title="对话 Hook 实时同步 + 后台保底轮询">
              ${[10, 30, 60, 180].map((s) => `<button type="button" class="${Number(cfg.poll_interval || 30) === s ? "active" : ""}" data-poll-set="${s}">${s >= 60 ? `${s / 60}m` : `${s}s`}</button>`).join("")}
            </div>
            <div class="seg" title="卡片排序方式">
              ${[["smart", "智能"], ["quota", "余量"], ["reset", "刷新"]].map(([id, lbl]) => `<button type="button" class="${S.sortMode === id ? "active" : ""}" data-sort-mode="${id}">${lbl}</button>`).join("")}
            </div>
          </div>
        </div>
        <div class="settings-row settings-divider">
          <span class="settings-ver-meta">
            <span>当前版本 v${esc(curVer)}</span>
            ${hasNew ? `<span class="new-badge">NEW</span><span>发现 v${esc(latestVer)}</span>` : ""}
          </span>
          <button type="button" class="btn sm ${hasNew ? "upd-btn has-new" : ""}" id="btn-settings-update">
            ${ico("update", 12)}
            <span>${hasNew ? "查看更新" : "检查更新"}</span>
            ${hasNew ? '<span class="new-badge">NEW</span>' : ""}
          </button>
        </div>
      </section>`;
  }

  function renderAvailTimeline(accounts, now, pmap) {
    if (!accounts.length) return "";
    const items = rankTimelineRows(accounts, now);

    const usableItems = items.filter((r) => r.ev.usableNow);
    const coolItems = items.filter((r) => r.ev.tier === 1 && r.ev.reset5h > now);
    const wkItems = items.filter((r) => r.ev.weekLocked && r.ev.reset1w > now);

    let summaryHtml = `<span class="avail-summary">暂无解锁时间</span>`;
    if (usableItems.length) {
      const top = usableItems[0];
      const topName = pubName(top.a.email, top.a.display_name, pmap);
      summaryHtml = `<span class="avail-summary ok">✓ 现在 ${usableItems.length} 个可用 · 推荐 ${esc(topName)}</span>`;
    } else if (coolItems.length) {
      const next = coolItems[0];
      const nextName = pubName(next.a.email, next.a.display_name, pmap);
      summaryHtml = `<span class="avail-summary warn">最早 <span class="avail-summary-clock">${fmtTime(next.ev.reset5h)}</span> 可用 · ${esc(nextName)} (<span data-reset="${next.ev.reset5h}">${fmtClockPlain(next.ev.reset5h - now)}</span>)</span>`;
    } else if (wkItems.length) {
      const next = wkItems[0];
      const nextName = pubName(next.a.email, next.a.display_name, pmap);
      summaryHtml = `<span class="avail-summary danger">周限最早 <span class="avail-summary-clock">${fmtTime(next.ev.reset1w)}</span> 解锁 · ${esc(nextName)} (<span data-week-reset-short="${next.ev.reset1w}">${fmtWeekShort(next.ev.reset1w - now)}</span>)</span>`;
    }

    const railHtml = items.map(({ a, ev }, idx) => {
      const name = pubName(a.email, a.display_name, pmap);
      const prev = idx > 0 ? items[idx - 1].ev : null;
      const isGap = Boolean(prev && prev.tier < 2 && ev.tier === 2);

      let clockCls = "wk";
      let clockTxt = "待同步";
      let dotCls = "danger";
      let quotaPart = `<span class="avail-qtxt danger">周限</span>`;
      let timePart = "";
      let tip = name;

      if (ev.usableNow) {
        clockCls = "now";
        clockTxt = "现在可用";
        const t5 = quotaTier5h(ev.frac5h);
        dotCls = t5.cls;
        quotaPart = `<span class="avail-qtxt ${t5.cls}">5h ${fmtPct(ev.frac5h)}</span>`;
        if (ev.burn?.eta_deplete_ms) {
          timePart = `${fmtHm(ev.burn.eta_deplete_ms)}尽`;
        } else if (ev.frac1w !== null && ev.reset1w > now) {
          const t1 = quotaTier1w(ev.frac1w);
          timePart = `<span class="avail-qtxt ${t1.cls}">1w ${fmtPct(ev.frac1w)}</span>`;
        }
        tip = `${name} · 现在可用（5h ${fmtPct(ev.frac5h)}）`;
      } else if (ev.tier === 1) {
        clockCls = "soon";
        clockTxt = ev.reset5h > now ? fmtTime(ev.reset5h) : "待同步";
        const t1 = (ev.frac1w !== null && ev.reset1w > now) ? quotaTier1w(ev.frac1w) : { cls: "warn" };
        dotCls = t1.cls;
        quotaPart = (ev.frac1w !== null && ev.reset1w > now)
          ? `<span class="avail-qtxt ${t1.cls}">1w ${fmtPct(ev.frac1w)}</span>`
          : `<span class="avail-qtxt warn">5h恢复</span>`;
        timePart = ev.reset5h > now ? `<span data-reset="${ev.reset5h}">${fmtClockPlain(ev.reset5h - now)}</span>` : "";
        tip = ev.reset5h > now
          ? `${name} · ${fmtTime(ev.reset5h)}（${fmtClockPlain(ev.reset5h - now)}后）5h 满血恢复`
          : `${name} · 5h 冷却中`;
      } else {
        clockCls = "wk";
        clockTxt = ev.reset1w > now ? fmtTime(ev.reset1w) : "周限制";
        dotCls = "danger";
        quotaPart = ev.frac1w !== null ? `<span class="avail-qtxt danger">1w ${fmtPct(ev.frac1w)}</span>` : `<span class="avail-qtxt danger">周限</span>`;
        timePart = ev.reset1w > now ? `<span data-week-reset-short="${ev.reset1w}">${fmtWeekShort(ev.reset1w - now)}</span>` : "";
        tip = ev.reset1w > now
          ? `${name} · 已达周限（1w ${ev.frac1w !== null ? fmtPct(ev.frac1w) : "0%"}），将于 ${fmtTime(ev.reset1w)} 解锁`
          : `${name} · 已达周限`;
      }

      const subHtml = timePart ? `${quotaPart}<span>·</span>${timePart}` : quotaPart;

      return `
        <div class="avail-item ${isGap ? "is-gap" : ""} ${a.is_current ? "is-cur" : ""}" data-tip="${esc(tip)}">
          <span class="avail-clock ${clockCls}">${esc(clockTxt)}</span>
          <div class="avail-pin-row"><span class="avail-dot ${dotCls}"></span></div>
          <div class="avail-info">
            <div class="avail-who">
              <span class="avail-name">${esc(name)}</span>
              ${a.is_current ? `<span class="avail-tag-cur">在线</span>` : ""}
            </div>
            <div class="avail-sub">${subHtml}</div>
          </div>
        </div>`;
    }).join("");

    return `
      <section class="avail-card">
        <div class="avail-head">
          <span class="mx-title">可用时间线</span>
          ${summaryHtml}
        </div>
        <div class="avail-rail">${railHtml}</div>
      </section>`;
  }

  // Unified Single Chart: Explains Usable/Cool/Locked + 5h/1w Quotas (Green/Yellow/Red) + 5% Line + Real Unlock Time
  function renderUnifiedMatrix(accounts, now, pmap) {
    if (!accounts.length) return "";
    const rows = rankTimelineRows(accounts, now);

    const rowsHtml = rows.map(({ a, ev }) => {
      const name = pubName(a.email, a.display_name, pmap);
      const dotCol = ev.usableNow ? "var(--ok)" : "var(--danger)";

      // 5h column: 3-tier gradient (>=50% green, 20-49% yellow, <20% or week-locked zeroed red)
      let cell5h = `<div class="mx-cell mx-cell-5h"><span class="mx-mob-lbl">5h</span><span class="mx-pct dim">—</span><div class="mx-bar"></div><span class="mx-subtime">—</span></div>`;
      if (ev.isWkOnly) {
        cell5h = `
          <div class="mx-cell mx-cell-5h" data-tip="${esc(name + " · 无独立 5h 池，直接受 1w 限制")}">
            <span class="mx-mob-lbl">5h</span>
            <span class="mx-pct dim">—</span>
            <div class="mx-bar"></div>
            <span class="mx-subtime">同周限</span>
          </div>`;
      } else if (ev.frac5h !== null) {
        const pct = Math.max(0, Math.min(100, Math.round(ev.frac5h * 100)));
        const t5 = quotaTier5h(ev.frac5h);
        const sub = ev.weekLocked ? "周限" : ev.done5h ? (a.is_current ? "满血" : "推算满") : (ev.reset5h ? fmtHm(ev.reset5h) : "—");
        const tip5 = ev.weekLocked
          ? `${name} · 周额度已达上限，5h 同步归零`
          : ev.done5h
            ? `${name} · 5h 已刷新${a.is_current ? "" : "（本地推算，切号核验）"}`
            : `${name} · 5h 余 ${fmtPct(ev.frac5h)} · 将于 ${fmtTime(ev.reset5h)} 刷新`;
        cell5h = `
          <div class="mx-cell mx-cell-5h" data-tip="${esc(tip5)}">
            <span class="mx-mob-lbl">5h</span>
            <span class="mx-pct ${t5.cls}">${fmtPct(ev.frac5h)}</span>
            <div class="mx-bar">
              <div class="mx-fill" style="width:${pct}%;background:${t5.col}"></div>
            </div>
            <span class="mx-subtime">${sub}</span>
          </div>`;
      }

      // 1w column: 3-tier gradient (>=50% green, >5%-49% yellow, <=5% red)
      let cell1w = `<div class="mx-cell mx-cell-1w"><span class="mx-mob-lbl">1w</span><span class="mx-pct dim">—</span><div class="mx-bar"><span class="mx-thresh"></span></div><span class="mx-subtime">待同步</span></div>`;
      if (ev.frac1w !== null && ev.reset1w > now) {
        const wpct = Math.max(0, Math.min(100, Math.round(ev.frac1w * 100)));
        const t1 = quotaTier1w(ev.frac1w);
        const tip1 = `${name} · 1w 余 ${fmtPct(ev.frac1w)}${ev.weekLocked ? "（已达 ≤5% 周限）" : ""} · ${fmtDateShort(ev.reset1w)} 重置`;
        cell1w = `
          <div class="mx-cell mx-cell-1w" data-tip="${esc(tip1)}">
            <span class="mx-mob-lbl">1w</span>
            <span class="mx-pct ${t1.cls}">${fmtPct(ev.frac1w)}</span>
            <div class="mx-bar">
              <span class="mx-thresh"></span>
              <div class="mx-fill" style="width:${wpct}%;background:${t1.col}"></div>
            </div>
            <span class="mx-subtime">${fmtDateShort(ev.reset1w)}</span>
          </div>`;
      }

      // Rightmost real unlock countdown: Green = usable, Red = blocked
      let unlockHtml = `<div class="mx-unlock dim">—</div>`;
      if (ev.usableNow) {
        unlockHtml = `<div class="mx-unlock ok">${a.is_current ? "当前可用" : "立即可用"}</div>`;
      } else if (ev.tier === 1 && ev.reset5h > now) {
        unlockHtml = `<div class="mx-unlock no" data-reset="${ev.reset5h}">${fmtClockPlain(ev.reset5h - now)}</div>`;
      } else if (ev.weekLocked && ev.reset1w > now) {
        unlockHtml = `<div class="mx-unlock no" data-week-reset-short="${ev.reset1w}">${fmtWeekShort(ev.reset1w - now)}</div>`;
      }

      return `
        <div class="mx-row">
          <div class="mx-who">
            <span class="mx-dot" style="background:${dotCol}"></span>
            <span class="mx-name" data-tip="${esc(S.privacyMode ? name : a.email)}">${esc(name)}</span>
          </div>
          <span class="mx-verdict ${ev.verdictCls}">${ev.verdict}</span>
          ${cell5h}
          ${cell1w}
          ${unlockHtml}
        </div>`;
    }).join("");

    return `
      <section class="mx-card">
        <div class="mx-head">
          <span class="mx-title">双额与解锁总览</span>
          <div class="mx-head-right">
            <div class="mx-legend">
              <span class="mx-leg-item"><span class="mx-leg-dot" style="background:var(--ok)"></span>≥50% 充裕</span>
              <span class="mx-leg-item"><span class="mx-leg-dot" style="background:var(--warn)"></span>中等</span>
              <span class="mx-leg-item"><span class="mx-leg-dot" style="background:var(--danger)"></span>紧张/周限</span>
            </div>
          </div>
        </div>
        <div class="mx-board">
          <div class="mx-col-hd">账号</div>
          <div class="mx-col-hd">状态</div>
          <div class="mx-col-hd">5h 额度 & 刷新</div>
          <div class="mx-col-hd">1w 周限 (5%红线)</div>
          <div class="mx-col-hd right">实际解锁</div>
          ${rowsHtml}
        </div>
      </section>`;
  }

  function renderDualMeters(acct, now, ev) {
    let box5h = "";
    if (ev.isWkOnly) {
      box5h = "";
    } else if (ev.frac5h !== null) {
      const pctNum = Math.round(ev.frac5h * 100);
      const t5 = quotaTier5h(ev.frac5h);
      const clockAt = (!ev.weekLocked && !ev.done5h && ev.reset5h > now) ? `<span class="meter-clock-at">${fmtHm(ev.reset5h)}</span>` : "";
      const cd = ev.weekLocked
        ? `<span class="meter-cd danger">周限制</span>`
        : ev.done5h
          ? `<span class="meter-cd ok">${acct.is_current ? "已刷新" : "推算已满"}</span>`
          : ev.reset5h > now
            ? `<span class="meter-cd ${t5.cls}" data-reset="${ev.reset5h}">${fmtClockPlain(ev.reset5h - now)}</span>`
            : `<span class="meter-cd">—</span>`;

      box5h = `
        <div class="meter-box">
          <div class="meter-head">
            <div class="meter-title">
              <span class="meter-tag">5h</span>
              <span class="meter-pct ${t5.cls}">${fmtPct(ev.frac5h)}</span>
            </div>
            <div class="meter-right">${clockAt}${cd}</div>
          </div>
          <div class="meter-track"><div class="meter-fill" style="width:${pctNum}%;background:${t5.col}"></div></div>
        </div>`;
    } else {
      box5h = `<div class="meter-box"><span class="chip-sm">暂无 5h 数据</span></div>`;
    }

    let box1w = "";
    if (ev.frac1w !== null && ev.reset1w > now) {
      const wpct = Math.round(ev.frac1w * 100);
      const t1 = quotaTier1w(ev.frac1w);
      box1w = `
        <div class="meter-box">
          <div class="meter-head">
            <div class="meter-title">
              <span class="meter-tag">1w</span>
              <span class="meter-pct sub ${t1.cls}">${fmtPct(ev.frac1w)}</span>
            </div>
            <div class="meter-right">
              <span class="meter-clock-at">${fmtDateShort(ev.reset1w)}</span>
              <span class="meter-cd ${t1.cls}" data-week-reset-short="${ev.reset1w}">${fmtWeekShort(ev.reset1w - now)}</span>
            </div>
          </div>
          <div class="meter-track">
            <span class="mx-thresh"></span>
            <div class="meter-fill" style="width:${wpct}%;background:${t1.col}"></div>
          </div>
        </div>`;
    } else {
      box1w = `
        <div class="meter-box">
          <div class="meter-head">
            <div class="meter-title"><span class="meter-tag">1w</span><span class="chip-sm">切号后同步</span></div>
            <span class="meter-cd">—</span>
          </div>
        </div>`;
    }

    let whisper = "";
    if (!ev.weekLocked && ev.burn && ev.burn.rate_per_hour > 0.005 && !ev.done5h && (ev.frac5h || 0) > EXHAUSTED_THRESHOLD) {
      const rate = `${(ev.burn.rate_per_hour * 100).toFixed(0)}%/h`;
      const eta = ev.burn.eta_deplete_ms ? `预计 ${fmtHm(ev.burn.eta_deplete_ms)} 用尽` : "";
      whisper = `<div class="card-whisper"><span>平滑燃速 ${rate}</span><span>${eta}</span></div>`;
    }

    return `<div class="dual-meters">${box5h}${box1w}</div>${whisper}`;
  }

  function renderAccountCard(acct, idx, now, pmap) {
    const ev = evalAccount(acct, now);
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
    const stateChip = ev.weekLocked
      ? `<span class="chip-sm bad">· 周限制</span>`
      : !ev.usableNow
        ? `<span class="chip-sm cool">· 5h 冷却</span>`
        : "";

    const delBtn = acct.is_current ? "" : `<button type="button" class="ico-act ${S.confirmDel === idx ? "danger" : ""}" data-del-idx="${idx}" title="移除记录">${S.confirmDel === idx ? "确认" : "✕"}</button>`;
    const nameTip = S.privacyMode
      ? `${displayName}${acct.plan ? " · " + acct.plan : ""}（点击展开时间线）`
      : `${acct.email}${acct.plan ? " · " + acct.plan : ""}（点击展开时间线）`;
    const isTlActive = S.timelineOpen && S.timelineScope === acct.email;

    return `
      <article class="acct-card ${acct.is_current ? "is-current" : ""} ${ev.usableNow ? "is-usable" : "is-unavailable"} ${isTlActive ? "is-tl-selected" : ""}">
        <div class="card-head">
          <div class="av-wrap">
            <div class="avatar ${S.privacyMode ? "is-masked" : ""}">${avInner}</div>
            ${acct.is_current ? `<span class="av-presence ${ev.usableNow ? "" : "no"}" title="当前登录账号"></span>` : ""}
          </div>
          <div class="who">
            <button type="button" class="acct-who-btn" data-tl-acct-idx="${idx}" data-tip="${esc(nameTip)}">
              <span class="acct-name">${esc(displayName)}</span>
            </button>
            ${metaChip}${stateChip}
          </div>
          <div class="card-tools">
            <button type="button" class="ico-act is-tl-act ${isTlActive ? "active" : ""}" data-tl-acct-idx="${idx}" title="展开消耗与速率时间线">${ico("chart", 11)}</button>
            <button type="button" class="ico-act ${acct.pinned ? "is-pinned" : ""}" data-pin-idx="${idx}" title="${acct.pinned ? "取消置顶" : "置顶"}">${ico("star", 11)}</button>
            ${S.privacyMode ? "" : `<button type="button" class="ico-act" data-alias-idx="${idx}" title="备注">${ico("edit", 11)}</button>`}
            ${delBtn}
          </div>
        </div>
        ${renderDualMeters(acct, now, ev)}
      </article>`;
  }

  function tlColorVar(colorIdx, isUnattr = false) {
    if (isUnattr || Number(colorIdx) < 0) return "var(--tl-unattr)";
    return `var(--tl-c${Math.abs(Number(colorIdx)) % 7})`;
  }

  function fmtTokens(n) {
    const v = Number(n || 0);
    if (v >= 1e9) return (v / 1e9).toFixed(2).replace(/\.?0+$/, "") + "B";
    if (v >= 1e7) return (v / 1e6).toFixed(1).replace(/\.0$/, "") + "M";
    if (v >= 1e6) return (v / 1e6).toFixed(2).replace(/\.?0+$/, "") + "M";
    if (v >= 1e4) return Math.round(v / 1e3) + "K";
    if (v >= 1e3) return (v / 1e3).toFixed(1).replace(/\.0$/, "") + "K";
    return String(Math.round(v));
  }

  function fmtUsd(v) {
    const n = Number(v || 0);
    if (n <= 0) return "$0";
    if (n >= 100) return "$" + Math.round(n);
    if (n >= 1) return "$" + n.toFixed(2);
    return "$" + n.toFixed(3);
  }

  function fmtTlVal(v, metric, tokenUnit) {
    const n = Number(v || 0);
    if (metric === "quota") {
      if (n <= 0) return "0%";
      return (n >= 10 ? Math.round(n) : Number(n.toFixed(1))) + "%";
    }
    if (tokenUnit === "usd") return fmtUsd(n);
    return fmtTokens(n);
  }

  function fmtTlRate(v, metric, tokenUnit) {
    return fmtTlVal(v, metric, tokenUnit) + "/h";
  }

  function fmtTlRatePerMin(v, metric, tokenUnit) {
    return fmtTlVal(Number(v || 0) / 60, metric, tokenUnit) + "/m";
  }

  function fmtAxisTime(ms, rangeKey) {
    const d = new Date(ms);
    if (rangeKey === "7d") return `${pad2(d.getMonth() + 1)}/${pad2(d.getDate())} ${pad2(d.getHours())}:00`;
    return `${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
  }

  function fmtSlotRange(startMs, endMs, rangeKey) {
    const a = new Date(startMs);
    const b = new Date(endMs);
    const left = `${pad2(a.getMonth() + 1)}/${pad2(a.getDate())} ${pad2(a.getHours())}:${pad2(a.getMinutes())}`;
    const sameDay = a.toDateString() === b.toDateString();
    const right = (sameDay || rangeKey !== "7d")
      ? `${pad2(b.getHours())}:${pad2(b.getMinutes())}`
      : `${pad2(b.getMonth() + 1)}/${pad2(b.getDate())} ${pad2(b.getHours())}:${pad2(b.getMinutes())}`;
    return `${left}–${right}`;
  }

  function buildTlMetaMaps(tl, pmap) {
    const metaByKey = new Map();
    const acctIdxByEmail = new Map();
    S.acctList.forEach((a, idx) => acctIdxByEmail.set(a.email, idx));
    (tl?.accounts_meta || []).forEach((m) => {
      metaByKey.set(m.key, {
        key: m.key,
        name: pubName(m.email, m.display_name, pmap),
        color: tlColorVar(m.color_idx, false),
        acctIdx: acctIdxByEmail.has(m.email) ? acctIdxByEmail.get(m.email) : -1,
        isUnattr: false
      });
    });
    metaByKey.set("__unattributed__", {
      key: "__unattributed__",
      name: "未归属历史",
      color: tlColorVar(-1, true),
      acctIdx: -1,
      isUnattr: true
    });
    return metaByKey;
  }

  function fmtDurationSec(sec) {
    const s = Math.max(0, Math.round(Number(sec || 0)));
    if (s <= 0) return "0m";
    if (s < 60) return "<1m";
    const h = Math.floor(s / 3600);
    const m = Math.floor((s % 3600) / 60);
    return h ? (m ? `${h}h ${m}m` : `${h}h`) : `${m}m`;
  }

  function lookupBucketQuotaMap(tl, idx) {
    const wls = tl?.quota_waterlines;
    if (!wls || idx < 0) return [];
    const found = [];
    for (const [em, segs] of Object.entries(wls)) {
      let bestDist = Infinity;
      let bestPct = null;
      for (const seg of segs || []) {
        for (const pt of seg || []) {
          const d = Math.abs(Math.round(Number(pt[0])) - idx);
          if (d <= 1 && d < bestDist) {
            bestDist = d;
            bestPct = Number(pt[1]);
          }
        }
      }
      if (bestPct !== null) found.push({ key: em, pct: bestPct });
    }
    return found;
  }

  function renderHoverReadoutHtml(tl, idx, pmap) {
    const buckets = tl?.buckets || [];
    if (idx < 0 || idx >= buckets.length) {
      const hasSkipped = Boolean(S.timelineLayout?.hasSkipped);
      const jumpNote = hasSkipped ? "（X 轴按活跃节点连续分布，时间刻度按实际跨度跳变）" : "";
      const hint = (tl?.metric === "tokens" && tl?.scope === "all" && Number(tl?.summary?.attributed_pct ?? 100) < 99.5)
        ? `悬停或点击曲线查看明细${jumpNote} · 未归属历史占 ${(100 - Number(tl.summary.attributed_pct || 0)).toFixed(1)}%`
        : `悬停或点击曲线查看消耗量、速率、账号接力与 5h 水位明细${jumpNote}`;
      return `<span class="tl-hover-hint">${esc(hint)}</span>`;
    }
    const b = buckets[idx];
    const metaByKey = buildTlMetaMaps(tl, pmap);
    const valStr = fmtTlVal(b.total, tl.metric, tl.token_unit);
    const cumStr = fmtTlVal(b.cum, tl.metric, tl.token_unit);
    const rateStr = fmtTlRate(b.rate_per_hour, tl.metric, tl.token_unit);
    const rateMinStr = fmtTlRatePerMin(b.rate_per_hour, tl.metric, tl.token_unit);

    let extra = "";
    if (tl.metric === "tokens" && b.calls > 0) {
      const usdTag = tl.token_unit !== "usd" && Number(b.usd || 0) > 0 ? ` · ${fmtUsd(b.usd)}` : "";
      extra += `<span>${b.calls}次 · In ${fmtTokens(b.input)} / Out ${fmtTokens(b.output)} / Cache ${fmtTokens(b.cache)}${usdTag}</span>`;
    }
    const wlHits = lookupBucketQuotaMap(tl, idx);
    if (wlHits.length) {
      const wlText = wlHits.slice(0, 2).map((w) => {
        const m = metaByKey.get(w.key);
        return `${m ? m.name : "账号"} ${w.pct}%`;
      }).join(" · ");
      extra += `<span>5h水位 <strong>${esc(wlText)}</strong></span>`;
    }
    if (tl.scope === "all" && b.by_account) {
      const top = Object.entries(b.by_account)
        .filter(([, v]) => v > 0)
        .sort((x, y) => y[1] - x[1])
        .slice(0, 3)
        .map(([k, v]) => {
          const m = metaByKey.get(k);
          return `${m ? m.name : "已脱敏"} ${fmtTlVal(v, tl.metric, tl.token_unit)}`;
        });
      if (top.length) extra += `<span>[${esc(top.join(" · "))}]</span>`;
    }

    return `
      <span class="tl-hover-time">${esc(fmtSlotRange(b.start_ms, b.end_ms, tl.range_key))}</span>
      <div class="tl-hover-metrics">
        <span>消耗 <strong>${esc(valStr)}</strong></span>
        <span>累计 <strong>${esc(cumStr)}</strong></span>
        <span>速率 <strong>${esc(rateStr)}</strong> (${esc(rateMinStr)})</span>
        ${extra}
      </div>`;
  }

  function buildTimelineCurvePoints(buckets) {
    const n = buckets.length;
    const hasActivity = buckets.some((b) => Number(b.total || 0) > 0 || Number(b.rate_per_hour || 0) > 0);
    if (!hasActivity || n <= 8) {
      return { pts: buckets.map((b, i) => ({ b, origIdx: i })), hasSkipped: false };
    }

    const isIdle = (b) => Number(b.total || 0) <= 0 && Number(b.rate_per_hour || 0) <= 0;
    const pts = [];
    let hasSkipped = false;
    let i = 0;

    while (i < n) {
      if (!isIdle(buckets[i])) {
        pts.push({ b: buckets[i], origIdx: i });
        i += 1;
        continue;
      }
      const rStart = i;
      while (i < n && isIdle(buckets[i])) i += 1;
      const rEnd = i - 1;
      const len = rEnd - rStart + 1;

      if (len >= 3) {
        // Keep only boundary zero anchors so long idle runs compress naturally along an unbroken X-axis
        pts.push({ b: buckets[rStart], origIdx: rStart });
        pts.push({ b: buckets[rEnd], origIdx: rEnd });
        hasSkipped = true;
      } else {
        for (let j = rStart; j <= rEnd; j += 1) {
          pts.push({ b: buckets[j], origIdx: j });
        }
      }
    }
    return { pts, hasSkipped };
  }

  function calcNiceAxis(rawMax, isPct = false) {
    if (!(rawMax > 1e-9)) return { maxVal: 1, ratios: [0] };
    if (isPct && rawMax <= 100 && rawMax >= 80) {
      return { maxVal: 100, ratios: [0, 0.25, 0.5, 0.75, 1] };
    }
    const target = rawMax * 1.08;
    const bases = [1, 1.5, 2, 2.5, 3, 4, 5, 8, 10];
    let bestMax = target;
    let bestIntervals = 4;
    let bestDiff = Infinity;
    for (const intervals of [3, 4]) {
      const approxStep = target / intervals;
      const mag = Math.pow(10, Math.floor(Math.log10(Math.max(approxStep, 1e-12))));
      for (const b of bases) {
        const step = b * mag;
        const ceiling = step * intervals;
        if (ceiling + 1e-9 >= target) {
          const diff = ceiling - target;
          if (diff < bestDiff - 1e-12) {
            bestDiff = diff;
            bestMax = ceiling;
            bestIntervals = intervals;
          }
          break;
        }
      }
    }
    const ratios = [];
    for (let k = 0; k <= bestIntervals; k += 1) ratios.push(k / bestIntervals);
    return { maxVal: bestMax, ratios };
  }

  function fmtAxisVal(v, metric, tokenUnit, isRate = false) {
    if (metric === "tokens" && tokenUnit === "usd") {
      const n = Number(v || 0);
      const base = n > 0 && Math.abs(n - Math.round(n)) < 0.005 ? "$" + Math.round(n) : fmtUsd(n);
      return isRate ? base + "/h" : base;
    }
    return isRate ? fmtTlRate(v, metric, tokenUnit) : fmtTlVal(v, metric, tokenUnit);
  }

  /** Fritsch-Carlson monotone cubic spline: smooth C1 curve without negative dips or overshoot on warped X axes. */
  function monotoneCubicSegments(pts, minY, maxY) {
    const n = pts.length;
    if (n < 2) return [];
    const clampY = (y) => Math.max(minY, Math.min(maxY, y));
    const dx = new Array(n - 1);
    const delta = new Array(n - 1);
    for (let i = 0; i < n - 1; i += 1) {
      const h = Math.max(1e-4, pts[i + 1].x - pts[i].x);
      dx[i] = h;
      delta[i] = (pts[i + 1].y - pts[i].y) / h;
    }
    const m = new Array(n).fill(0);
    m[0] = delta[0];
    m[n - 1] = delta[n - 2];
    for (let i = 1; i < n - 1; i += 1) {
      if (delta[i - 1] * delta[i] <= 0) {
        m[i] = 0;
      } else {
        const w1 = 2 * dx[i] + dx[i - 1];
        const w2 = dx[i] + 2 * dx[i - 1];
        m[i] = (w1 + w2) / (w1 / delta[i - 1] + w2 / delta[i]);
      }
    }
    for (let i = 0; i < n - 1; i += 1) {
      if (Math.abs(delta[i]) < 1e-9) {
        m[i] = 0;
        m[i + 1] = 0;
      } else {
        const a = m[i] / delta[i];
        const b = m[i + 1] / delta[i];
        const sq = a * a + b * b;
        if (sq > 9) {
          const tau = 3 / Math.sqrt(sq);
          m[i] = tau * a * delta[i];
          m[i + 1] = tau * b * delta[i];
        }
      }
    }
    const segs = [];
    for (let i = 0; i < n - 1; i += 1) {
      const h = dx[i];
      const p0 = pts[i];
      const p1 = pts[i + 1];
      segs.push({
        c1x: p0.x + h / 3,
        c1y: clampY(p0.y + (m[i] * h) / 3),
        c2x: p1.x - h / 3,
        c2y: clampY(p1.y - (m[i + 1] * h) / 3),
        x: p1.x,
        y: p1.y
      });
    }
    return segs;
  }

  function buildCurveLinePath(pts, minY, maxY) {
    if (pts.length < 2) return "";
    const segs = monotoneCubicSegments(pts, minY, maxY);
    const cmds = segs.map((s) => `C ${s.c1x.toFixed(1)},${s.c1y.toFixed(1)} ${s.c2x.toFixed(1)},${s.c2y.toFixed(1)} ${s.x.toFixed(1)},${s.y.toFixed(1)}`);
    return `M ${pts[0].x.toFixed(1)},${pts[0].y.toFixed(1)} ${cmds.join(" ")}`;
  }

  function buildCurveAreaPath(pts, baseY, minY, maxY) {
    if (pts.length < 2) return "";
    const segs = monotoneCubicSegments(pts, minY, maxY);
    const cmds = segs.map((s) => `C ${s.c1x.toFixed(1)},${s.c1y.toFixed(1)} ${s.c2x.toFixed(1)},${s.c2y.toFixed(1)} ${s.x.toFixed(1)},${s.y.toFixed(1)}`);
    const last = pts[pts.length - 1];
    return `M ${pts[0].x.toFixed(1)},${baseY.toFixed(1)} L ${pts[0].x.toFixed(1)},${pts[0].y.toFixed(1)} ${cmds.join(" ")} L ${last.x.toFixed(1)},${baseY.toFixed(1)} Z`;
  }

  function buildHorizontalHueStops(curveNodes, pL, plotW, defaultCol) {
    if (!curveNodes.length) return `<stop offset="0%" stop-color="${defaultCol}"/>`;
    const activeCols = curveNodes.map((n) => (n.hasAct ? n.col : null));
    let lastSeen = activeCols.find((c) => c !== null) || defaultCol;
    const propagated = activeCols.map((c) => {
      if (c !== null) lastSeen = c;
      return lastSeen;
    });
    const stops = [];
    for (let i = 0; i < curveNodes.length; i += 1) {
      const c = propagated[i];
      const off = plotW > 0 ? Math.max(0, Math.min(1, (curveNodes[i].cx - pL) / plotW)) : 0;
      if (!stops.length || stops[stops.length - 1].col !== c || i === curveNodes.length - 1) {
        if (stops.length && stops[stops.length - 1].col !== c && i > 0) {
          const prevOff = plotW > 0 ? Math.max(0, Math.min(1, (curveNodes[i - 1].cx - pL) / plotW)) : 0;
          if (prevOff > stops[stops.length - 1].off + 0.002) {
            stops.push({ off: prevOff, col: stops[stops.length - 1].col });
          }
        }
        stops.push({ off, col: c });
      }
    }
    return stops.map((s) => `<stop offset="${(s.off * 100).toFixed(1)}%" stop-color="${s.col}"/>`).join("");
  }

  function renderTimelineCharts(tl, pmap) {
    const buckets = tl?.buckets || [];
    if (!buckets.length) {
      S.timelineLayout = null;
      return `<div class="tl-empty">当前时间窗暂无可展示数据</div>`;
    }
    const metaByKey = buildTlMetaMaps(tl, pmap);

    // Precompute exact per-account cumulative series across all buckets before compressing idle spans
    const runningByAcct = {};
    const cumByOrigIdx = buckets.map((b) => {
      if (b.by_account) {
        for (const [k, v] of Object.entries(b.by_account)) {
          runningByAcct[k] = (runningByAcct[k] || 0) + Number(v || 0);
        }
      }
      return { ...runningByAcct };
    });

    const { pts: kept, hasSkipped } = buildTimelineCurvePoints(buckets);
    const wlsRaw = tl.quota_waterlines || {};
    const hasWlData = Object.values(wlsRaw).some((segs) => (segs || []).some((s) => (s || []).length >= 1));
    const showWl = Boolean(S.tlShowWaterline && hasWlData);
    const leftMode = S.tlLeftMode === "pulse" ? "pulse" : "relay";

    const W = 540, H = 166;
    const pL = 50, pR = showWl ? 34 : 14, pT = 14, pB = 24;
    const plotW = W - pL - pR;
    const plotH = H - pT - pB;
    const baseY = pT + plotH;

    const singleMeta = tl.scope !== "all" ? metaByKey.get(tl.scope) : null;
    const primaryCol = singleMeta ? singleMeta.color : "var(--tl-c1)";
    const isQuota = tl.metric === "quota";

    const rawMaxSpend = Math.max(0, ...buckets.map((b) => Number(b.total || 0)));
    const rawMaxCum = Math.max(0, ...buckets.map((b) => Number(b.cum || 0)));
    const rawMaxRate = Math.max(
      0,
      ...buckets.map((b) => Math.max(Number(b.rate_per_hour || 0), Number(b.rate_smooth || 0))),
      Number(tl.summary?.avg_rate_per_hour || 0)
    );
    const hasSpend = rawMaxSpend > 1e-6;
    const hasCum = rawMaxCum > 1e-6;
    const hasRate = rawMaxRate > 1e-6;
    const spendScale = calcNiceAxis(rawMaxSpend, isQuota);
    const cumAxis = calcNiceAxis(rawMaxCum, isQuota);
    const rateScale = calcNiceAxis(rawMaxRate, isQuota);
    const maxSpend = spendScale.maxVal;
    const maxCumLeft = leftMode === "relay" ? cumAxis.maxVal : (hasCum ? rawMaxCum * 1.06 : 1);
    const maxRate = rateScale.maxVal;

    const relayAccts = tl.scope === "all"
      ? (tl.account_shares || []).filter((s) => !s.is_unattributed && Number(s.value || 0) > 0).slice(0, 5)
      : [];
    const isMultiRelay = leftMode === "relay" && tl.scope === "all" && relayAccts.length >= 2;

    const M = kept.length;
    const pointsMap = new Map();
    const curveNodes = kept.map((item, k) => {
      const b = item.b;
      const cx = M === 1 ? (pL + plotW / 2) : (pL + (k / (M - 1)) * plotW);
      const tot = Number(b.total || 0);
      const cum = Number(b.cum || 0);
      const rt = Number(b.rate_per_hour || 0);
      const rs = Number(b.rate_smooth || 0);
      const spendY = baseY - Math.min(1, tot / maxSpend) * plotH;
      const cumY = baseY - Math.min(1, cum / maxCumLeft) * plotH;
      const rateY = baseY - Math.min(1, rt / maxRate) * plotH;
      const smoothY = baseY - Math.min(1, rs / maxRate) * plotH;
      const hasAct = tot > 0 || rt > 0;
      const col = tl.scope === "all" && b.dominant_key
        ? (metaByKey.get(b.dominant_key)?.color || primaryCol)
        : primaryCol;
      const cumByAcct = cumByOrigIdx[item.origIdx] || {};
      let leftFocusY = leftMode === "relay" ? cumY : spendY;
      let leftFocusCol = col;
      if (isMultiRelay && b.dominant_key && cumByAcct[b.dominant_key] !== undefined) {
        leftFocusY = baseY - Math.min(1, cumByAcct[b.dominant_key] / maxCumLeft) * plotH;
      }
      const node = {
        k, origIdx: item.origIdx, b, cx, spendY, cumY, rateY, smoothY,
        hasAct, col, cumByAcct, leftFocusY, leftFocusCol
      };
      pointsMap.set(item.origIdx, node);
      return node;
    });
    S.timelineLayout = { pointsMap, hasSkipped };

    const lookupXByBucket = (bIdx) => {
      const hit = pointsMap.get(bIdx);
      if (hit) return hit.cx;
      if (!M) return pL;
      if (bIdx <= curveNodes[0].origIdx) return curveNodes[0].cx;
      if (bIdx >= curveNodes[M - 1].origIdx) return curveNodes[M - 1].cx;
      for (let i = 0; i < M - 1; i += 1) {
        const a = curveNodes[i];
        const z = curveNodes[i + 1];
        if (bIdx >= a.origIdx && bIdx <= z.origIdx) {
          const span = Math.max(1, z.origIdx - a.origIdx);
          return a.cx + ((bIdx - a.origIdx) / span) * (z.cx - a.cx);
        }
      }
      return curveNodes[0].cx;
    };

    // Natural unbroken X-axis time ticks: always show endpoints + skip boundaries + evenly fill without overlap
    const candK = new Set();
    if (M >= 1) {
      candK.add(0);
      candK.add(M - 1);
      for (let k = 0; k < M - 1; k += 1) {
        if (curveNodes[k + 1].origIdx - curveNodes[k].origIdx > 1) {
          candK.add(k);
          candK.add(k + 1);
        }
      }
      const desired = Math.min(6, M);
      for (let d = 1; d < desired - 1; d += 1) {
        candK.add(Math.round((d / (desired - 1)) * (M - 1)));
      }
    }
    const minLabelGap = tl.range_key === "7d" ? 76 : 56;
    const sortedK = [...candK].sort((a, b) => a - b);
    const xTicks = [];
    sortedK.forEach((k, pos) => {
      const node = curveNodes[k];
      const isFirst = k === 0;
      const isLast = k === M - 1;
      const anchor = isFirst ? "start" : isLast ? "end" : "middle";
      const tickX = node.cx;
      const textX = isFirst ? pL : isLast ? (W - pR) : node.cx;
      if (xTicks.length && !isLast && (textX - xTicks[xTicks.length - 1].textX) < minLabelGap) return;
      if (isLast && xTicks.length && (textX - xTicks[xTicks.length - 1].textX) < minLabelGap * 0.85) {
        if (!xTicks[xTicks.length - 1].isFirst) xTicks.pop();
      }
      xTicks.push({ tickX, textX, anchor, label: fmtAxisTime(node.b.start_ms, tl.range_key), isFirst, pos });
    });

    const xAxisHtml = `<line x1="${pL}" y1="${baseY.toFixed(1)}" x2="${W - pR}" y2="${baseY.toFixed(1)}" class="tl-axis-line"/>`
      + xTicks.map((t) => (
        `<line x1="${t.tickX.toFixed(1)}" y1="${baseY.toFixed(1)}" x2="${t.tickX.toFixed(1)}" y2="${(baseY + 3.5).toFixed(1)}" class="tl-axis-tick"/>
         <text x="${t.textX.toFixed(1)}" y="${H - 5}" text-anchor="${t.anchor}" class="tl-axis-txt">${esc(t.label)}</text>`
      )).join("");

    const makeYGrid = (scaleObj, hasData, isRateAxis) => {
      const ratios = hasData ? scaleObj.ratios : [0];
      return ratios.map((r) => {
        const y = baseY - r * plotH;
        const lbl = r === 0 ? "0" : fmtAxisVal(scaleObj.maxVal * r, tl.metric, tl.token_unit, isRateAxis);
        const lineHtml = r > 0 ? `<line x1="${pL}" y1="${y.toFixed(1)}" x2="${W - pR}" y2="${y.toFixed(1)}" class="tl-grid-line"/>` : "";
        return `${lineHtml}<text x="${pL - 6}" y="${(y + 3).toFixed(1)}" text-anchor="end" class="tl-axis-txt">${esc(lbl)}</text>`;
      }).join("");
    };

    const hitsHtml = curveNodes.map((n, k) => {
      const x0 = k === 0 ? pL : (curveNodes[k - 1].cx + n.cx) / 2;
      const x1 = k === M - 1 ? (W - pR) : (n.cx + curveNodes[k + 1].cx) / 2;
      return `<rect x="${x0.toFixed(1)}" y="${pT}" width="${Math.max(1, x1 - x0).toFixed(1)}" height="${plotH}" class="tl-hit" data-tl-idx="${n.origIdx}"/>`;
    }).join("");

    const uid = `${tl.metric}-${tl.range_key}-${leftMode}-${tl.scope === "all" ? "all" : "single"}`.replace(/[^a-zA-Z0-9_-]/g, "");
    const hueStopsHtml = buildHorizontalHueStops(curveNodes, pL, plotW, primaryCol);
    const spendStrokeId = `tl-ss-${uid}`;
    const spendMaskId = `tl-sm-${uid}`;
    const spendFadeId = `tl-sf-${uid}`;
    const rateStrokeId = `tl-rs-${uid}`;
    const rateMaskId = `tl-rm-${uid}`;
    const rateFadeId = `tl-rf-${uid}`;

    // Chart 1: Multi-Account Relay Cumulative Curves OR Period Spend Pulse Wave
    const leftScale = leftMode === "relay" ? cumAxis : spendScale;
    const leftHasData = leftMode === "relay" ? hasCum : hasSpend;
    const spendGrid = makeYGrid(leftScale, leftHasData, false);
    const spendPts = curveNodes.map((n) => ({ x: n.cx, y: n.spendY }));
    const cumPts = curveNodes.map((n) => ({ x: n.cx, y: n.cumY }));

    let leftCurvesHtml = "";
    let leftPeakMarker = "";
    let leftDefsExtra = "";
    if (leftMode === "relay") {
      if (hasCum && curveNodes.length >= 2) {
        if (isMultiRelay) {
          const totLine = `<path d="${buildCurveLinePath(cumPts, pT, baseY)}" class="tl-cum-line"/>`;
          const acctPaths = relayAccts.map((sh, rIdx) => {
            const m = metaByKey.get(sh.key);
            const col = m ? m.color : tlColorVar(sh.color_idx);
            const gId = `tl-rl-${uid}-${rIdx}`;
            leftDefsExtra += `<linearGradient id="${gId}" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="${col}" stop-opacity="0.18"/><stop offset="100%" stop-color="${col}" stop-opacity="0.01"/></linearGradient>`;
            const pts = curveNodes.map((n) => ({
              x: n.cx,
              y: baseY - Math.min(1, Number(n.cumByAcct[sh.key] || 0) / maxCumLeft) * plotH
            }));
            const area = buildCurveAreaPath(pts, baseY, pT, baseY);
            const line = buildCurveLinePath(pts, pT, baseY);
            const endPt = pts[pts.length - 1];
            const endDot = `<circle cx="${endPt.x.toFixed(1)}" cy="${endPt.y.toFixed(1)}" r="2.7" fill="${col}" stroke="var(--surface)" stroke-width="1.2"/>`;
            return `<path d="${area}" fill="url(#${gId})"/><path d="${line}" class="tl-relay-line" stroke="${col}"/>${endDot}`;
          }).join("");
          leftCurvesHtml = acctPaths + totLine;
        } else {
          const cGradId = `tl-cg-${uid}`;
          leftDefsExtra += `<linearGradient id="${cGradId}" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="${primaryCol}" stop-opacity="0.30"/><stop offset="100%" stop-color="${primaryCol}" stop-opacity="0.02"/></linearGradient>`;
          const pulseBg = hasSpend
            ? `<path d="${buildCurveAreaPath(spendPts, baseY, pT, baseY)}" fill="${primaryCol}" opacity="0.12"/>`
            : "";
          const cumArea = `<path d="${buildCurveAreaPath(cumPts, baseY, pT, baseY)}" fill="url(#${cGradId})"/>`;
          const cumLine = `<path d="${buildCurveLinePath(cumPts, pT, baseY)}" class="tl-spend-line" stroke="${primaryCol}"/>`;
          const endPt = cumPts[cumPts.length - 1];
          leftPeakMarker = `<circle cx="${endPt.x.toFixed(1)}" cy="${endPt.y.toFixed(1)}" r="3.1" fill="${primaryCol}" stroke="var(--surface)" stroke-width="1.3"/>`;
          leftCurvesHtml = pulseBg + cumArea + cumLine;
        }
      }
    } else if (hasSpend && curveNodes.length >= 2) {
      let peakSpendNode = null;
      curveNodes.forEach((n) => {
        if (Number(n.b.total || 0) > 0 && (!peakSpendNode || Number(n.b.total) > Number(peakSpendNode.b.total))) {
          peakSpendNode = n;
        }
      });
      const spendArea = buildCurveAreaPath(spendPts, baseY, pT, baseY);
      const spendLine = buildCurveLinePath(spendPts, pT, baseY);
      const cumLine = buildCurveLinePath(cumPts, pT, baseY);
      leftCurvesHtml = `
        <path d="${spendArea}" fill="url(#${spendStrokeId})" mask="url(#${spendMaskId})"/>
        <path d="${cumLine}" class="tl-cum-line"/>
        <path d="${spendLine}" class="tl-spend-line" stroke="url(#${spendStrokeId})"/>`;
      if (peakSpendNode) {
        leftPeakMarker = `<circle cx="${peakSpendNode.cx.toFixed(1)}" cy="${peakSpendNode.spendY.toFixed(1)}" r="6" fill="none" stroke="${peakSpendNode.col}" stroke-width="1.5" opacity="0.35"/>
         <circle cx="${peakSpendNode.cx.toFixed(1)}" cy="${peakSpendNode.spendY.toFixed(1)}" r="3.1" fill="${peakSpendNode.col}" stroke="var(--surface)" stroke-width="1.3"/>`;
      }
    }

    const emptyMarkSpend = !leftHasData ? `<text x="${(pL + plotW / 2).toFixed(1)}" y="${(pT + plotH / 2 + 4).toFixed(1)}" text-anchor="middle" class="tl-axis-txt">当前时间窗暂无消耗记录</text>` : "";
    const spendSvg = `
      <svg class="tl-chart-svg" viewBox="0 0 ${W} ${H}" role="img" aria-label="花费与接力时间线">
        <defs>
          ${leftDefsExtra}
          <linearGradient id="${spendStrokeId}" gradientUnits="userSpaceOnUse" x1="${pL}" y1="0" x2="${W - pR}" y2="0">${hueStopsHtml}</linearGradient>
          <linearGradient id="${spendFadeId}" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stop-color="#ffffff" stop-opacity="0.36"/>
            <stop offset="100%" stop-color="#ffffff" stop-opacity="0.03"/>
          </linearGradient>
          <mask id="${spendMaskId}">
            <rect x="${pL}" y="${pT}" width="${plotW}" height="${plotH}" fill="url(#${spendFadeId})"/>
          </mask>
        </defs>
        ${spendGrid}
        ${leftCurvesHtml}
        ${leftPeakMarker}
        ${emptyMarkSpend}
        <line x1="0" y1="${pT}" x2="0" y2="${baseY}" class="tl-xhair" data-tl-xhair="spend"/>
        <circle cx="0" cy="0" r="6.5" class="tl-focus-halo" data-tl-focus-halo="spend"/>
        <circle cx="0" cy="0" r="3.4" stroke="var(--surface)" stroke-width="1.4" class="tl-focus-dot" data-tl-focus="spend"/>
        <circle cx="0" cy="0" r="2.8" fill="var(--warn)" stroke="var(--surface)" stroke-width="1.2" class="tl-focus-dot" data-tl-focus="cum"/>
        ${hitsHtml}
        ${xAxisHtml}
      </svg>`;

    // Chart 2: Continuous Smooth Rate Curve + Optional Right-Axis 5h Quota Waterline Overlay
    const rateGrid = makeYGrid(rateScale, hasRate, true);
    const rightAxisHtml = showWl
      ? [0, 0.5, 1].map((r) => {
          const y = baseY - r * plotH;
          return `<text x="${(W - pR + 5).toFixed(1)}" y="${(y + 3).toFixed(1)}" text-anchor="start" class="tl-axis-txt is-wl">${Math.round(r * 100)}%</text>`;
        }).join("")
      : "";

    const ratePts = curveNodes.map((n) => ({ x: n.cx, y: n.rateY }));
    const smoothPts = curveNodes.map((n) => ({ x: n.cx, y: n.smoothY }));
    let peakRateNode = null;
    curveNodes.forEach((n) => {
      if (Number(n.b.rate_per_hour || 0) > 0 && (!peakRateNode || Number(n.b.rate_per_hour) >= Number(peakRateNode.b.rate_per_hour))) {
        peakRateNode = n;
      }
    });

    let rateCurvesHtml = "";
    if (hasRate && ratePts.length >= 2) {
      const area = `<path d="${buildCurveAreaPath(ratePts, baseY, pT, baseY)}" fill="url(#${rateStrokeId})" mask="url(#${rateMaskId})"/>`;
      const smoothCurve = `<path d="${buildCurveLinePath(smoothPts, pT, baseY)}" class="tl-rate-smooth" stroke="url(#${rateStrokeId})"/>`;
      const rateCurve = `<path d="${buildCurveLinePath(ratePts, pT, baseY)}" class="tl-rate-line" stroke="url(#${rateStrokeId})"/>`;
      rateCurvesHtml = area + smoothCurve + rateCurve;
    }

    let waterlinesHtml = "";
    if (showWl) {
      const wlPaths = [];
      for (const [em, segs] of Object.entries(wlsRaw)) {
        const m = metaByKey.get(em);
        const col = m ? m.color : primaryCol;
        for (const seg of segs || []) {
          if (!seg || !seg.length) continue;
          const mapped = seg.map((pt) => ({
            x: lookupXByBucket(Math.round(Number(pt[0]))),
            y: baseY - Math.max(0, Math.min(1, Number(pt[1]) / 100)) * plotH
          }));
          const cleanPts = [];
          mapped.forEach((p, idx) => {
            if (!cleanPts.length || idx === mapped.length - 1 || Math.abs(p.x - cleanPts[cleanPts.length - 1].x) >= 2) {
              cleanPts.push(p);
            }
          });
          if (cleanPts.length >= 2) {
            wlPaths.push(`<path d="${buildCurveLinePath(cleanPts, pT, baseY)}" class="tl-wl-line" stroke="${col}"/>`);
          }
          const p0 = cleanPts[0];
          const p1 = cleanPts[cleanPts.length - 1];
          wlPaths.push(`<circle cx="${p1.x.toFixed(1)}" cy="${p1.y.toFixed(1)}" r="2.4" fill="${col}" stroke="var(--surface)" stroke-width="1"/>`);
          if (cleanPts.length >= 2 && Math.abs(p1.x - p0.x) > 8) {
            wlPaths.push(`<circle cx="${p0.x.toFixed(1)}" cy="${p0.y.toFixed(1)}" r="2" fill="${col}" stroke="var(--surface)" stroke-width="0.9"/>`);
          }
        }
      }
      waterlinesHtml = wlPaths.join("");
    }

    const avgRate = Number(tl.summary?.avg_rate_per_hour || 0);
    const avgY = avgRate > 0 ? Math.max(pT, baseY - Math.min(1, avgRate / maxRate) * plotH) : null;
    const avgLineHtml = avgY !== null
      ? `<line x1="${pL}" y1="${avgY.toFixed(1)}" x2="${W - pR}" y2="${avgY.toFixed(1)}" class="tl-rate-avg"/>`
      : "";

    const peakMarker = peakRateNode
      ? `<circle cx="${peakRateNode.cx.toFixed(1)}" cy="${peakRateNode.rateY.toFixed(1)}" r="6.5" fill="none" stroke="var(--warn)" stroke-width="1.5" opacity="0.45"/>
         <circle cx="${peakRateNode.cx.toFixed(1)}" cy="${peakRateNode.rateY.toFixed(1)}" r="3.2" fill="var(--warn)" stroke="var(--surface)" stroke-width="1.3"/>`
      : "";

    const emptyMarkRate = (!hasRate && !showWl) ? `<text x="${(pL + plotW / 2).toFixed(1)}" y="${(pT + plotH / 2 + 4).toFixed(1)}" text-anchor="middle" class="tl-axis-txt">当前时间窗暂无速率波动</text>` : "";
    const rateSvg = `
      <svg class="tl-chart-svg" viewBox="0 0 ${W} ${H}" role="img" aria-label="花费速率与5h水位时间线">
        <defs>
          <linearGradient id="${rateStrokeId}" gradientUnits="userSpaceOnUse" x1="${pL}" y1="0" x2="${W - pR}" y2="0">${hueStopsHtml}</linearGradient>
          <linearGradient id="${rateFadeId}" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stop-color="#ffffff" stop-opacity="0.34"/>
            <stop offset="100%" stop-color="#ffffff" stop-opacity="0.02"/>
          </linearGradient>
          <mask id="${rateMaskId}">
            <rect x="${pL}" y="${pT}" width="${plotW}" height="${plotH}" fill="url(#${rateFadeId})"/>
          </mask>
        </defs>
        ${rateGrid}
        ${rightAxisHtml}
        ${avgLineHtml}
        ${rateCurvesHtml}
        ${waterlinesHtml}
        ${peakMarker}
        ${emptyMarkRate}
        <line x1="0" y1="${pT}" x2="0" y2="${baseY}" class="tl-xhair" data-tl-xhair="rate"/>
        <circle cx="0" cy="0" r="6.5" class="tl-focus-halo" data-tl-focus-halo="rate"/>
        <circle cx="0" cy="0" r="3.4" stroke="var(--surface)" stroke-width="1.4" class="tl-focus-dot" data-tl-focus="rate"/>
        ${hitsHtml}
        ${xAxisHtml}
      </svg>`;

    const leftTitle = leftMode === "relay"
      ? (isMultiRelay ? "账号接力与累计曲线" : (tl.metric === "quota" ? "累计额度曲线" : "累计 Token 曲线"))
      : (tl.metric === "quota" ? "额度花费波峰" : "Token 花费波峰");
    const rateTitle = tl.metric === "quota" ? "额度速率曲线" : (showWl ? "速率与 5h 水位" : "Token 速率曲线");
    const totalDisp = fmtTlVal(tl.summary?.total_spend || 0, tl.metric, tl.token_unit);
    const avgDisp = fmtTlRate(avgRate, tl.metric, tl.token_unit);

    return `
      <div class="tl-charts-wrap ${S.timelineLoading ? "is-loading" : ""}" id="tl-charts-wrap">
        <div class="tl-chart-box">
          <div class="tl-chart-hd">
            <div class="tl-chart-hd-l">
              <span class="tl-chart-title">${leftTitle}</span>
              <span class="tl-mini-seg" title="切换累计接力与单时段波峰视图">
                <button type="button" class="${leftMode === "relay" ? "active" : ""}" data-tl-lmode="relay">接力累计</button>
                <button type="button" class="${leftMode === "pulse" ? "active" : ""}" data-tl-lmode="pulse">时段波峰</button>
              </span>
            </div>
            <span class="tl-chart-legend">
              <span style="color:var(--warn)">${isMultiRelay || leftMode === "pulse" ? "┄" : "∿"} 总累计 ${esc(totalDisp)}</span>
            </span>
          </div>
          ${spendSvg}
        </div>
        <div class="tl-chart-box">
          <div class="tl-chart-hd">
            <div class="tl-chart-hd-l">
              <span class="tl-chart-title">${rateTitle}</span>
              ${hasWlData ? `<button type="button" class="tl-mini-pill ${showWl ? "active" : ""}" data-tl-wl="1" title="在右轴叠加各账号 5h 剩余额度变化曲线">5h 水位</button>` : ""}
            </div>
            <span class="tl-chart-legend">
              <span>┄ 均速 ${esc(avgDisp)}</span>
            </span>
          </div>
          ${rateSvg}
        </div>
      </div>`;
  }

  function renderTimelineSection(snap, sorted, now, pmap) {
    if (!sorted.length) return "";
    if (!S.timelineOpen) {
      return `
        <section class="tl-card is-collapsed">
          <div class="tl-head">
            <div class="tl-head-left">
              <span class="tl-title-ico">${ico("chart", 15)}</span>
              <span class="mx-title">消耗与速率时间线</span>
              <span class="tl-sub">支持单账号 / 全部账号合并的 Token 花费与速率趋势</span>
            </div>
            <div class="tl-head-right">
              <button type="button" class="tl-toggle-btn" id="btn-tl-toggle">展开时间线 ${ico("chevDown", 12)}</button>
            </div>
          </div>
        </section>`;
    }

    const tl = S.timelineData;
    const metaByKey = tl ? buildTlMetaMaps(tl, pmap) : new Map();
    const curScopeAcct = S.timelineScope !== "all" ? sorted.find((a) => a.email === S.timelineScope) : null;
    const scopeLabel = S.timelineScope === "all"
      ? "全部账号合并"
      : pubName(S.timelineScope, curScopeAcct?.display_name, pmap);

    const scopePills = [
      `<button type="button" class="tl-scope-pill ${S.timelineScope === "all" ? "active" : ""}" data-tl-scope-idx="-1">
        <span class="tl-scope-dot" style="background:var(--tl-c1)"></span>
        <span>全部合并</span>
      </button>`,
      ...sorted.map((a, idx) => {
        const col = metaByKey.get(a.email)?.color || tlColorVar(idx);
        const nm = pubName(a.email, a.display_name, pmap);
        return `<button type="button" class="tl-scope-pill ${S.timelineScope === a.email ? "active" : ""}" data-tl-scope-idx="${idx}" data-tip="${esc(nm + " · 仅看该账号时间线")}">
          <span class="tl-scope-dot" style="background:${col}"></span>
          <span>${esc(nm)}</span>
          ${a.is_current ? `<span class="tl-cur-tag">在线</span>` : ""}
        </button>`;
      })
    ].join("");

    const unitSeg = S.timelineMetric === "tokens"
      ? `<div class="seg" title="Token 口径">
          ${[["fresh", "有效(In+Out)"], ["total", "含缓存"], ["usd", "等效$"]].map(([id, lbl]) => (
            `<button type="button" class="${S.timelineTokenUnit === id ? "active" : ""}" data-tl-unit="${id}">${lbl}</button>`
          )).join("")}
        </div>`
      : "";

    let bodyHtml = "";
    if (S.timelineErr) {
      bodyHtml = `<div class="tl-empty" style="color:var(--danger)">加载失败：${esc(maskText(S.timelineErr, pmap))}</div>`;
    } else if (!tl) {
      bodyHtml = `<div class="tl-empty">正在聚合时间线数据…</div>`;
    } else {
      const sm = tl.summary || {};
      const tt = sm.token_totals || {};
      const totalSub = tl.metric === "quota"
        ? `约 ${(Number(sm.total_spend || 0) / 100).toFixed(2)} 个 5h 满池`
        : tl.token_unit === "usd"
          ? `Fresh ${fmtTokens(tt.fresh || 0)} · Cache ${fmtTokens(tt.cache || 0)}`
          : `In ${fmtTokens(tt.input || 0)} · Out ${fmtTokens(tt.output || 0)} · ${fmtUsd(tt.usd || 0)}`;
      const avgSub = `峰值 ${fmtTlRate(sm.peak_rate_per_hour || 0, tl.metric, tl.token_unit)}${sm.peak_at_ms ? " (" + fmtAxisTime(sm.peak_at_ms, tl.range_key) + ")" : ""} · ${fmtTlRatePerMin(sm.avg_rate_per_hour || 0, tl.metric, tl.token_unit)}`;
      const activeDurStr = fmtDurationSec(sm.active_duration_sec || 0);

      let kpi3Lbl = "峰值速率";
      let kpi3Val = fmtTlRate(sm.peak_rate_per_hour || 0, tl.metric, tl.token_unit);
      let kpi3Sub = `${sm.peak_at_ms ? fmtAxisTime(sm.peak_at_ms, tl.range_key) : "暂无峰值"} · 活跃 ${activeDurStr}`;
      if (tl.metric === "tokens" && Number(sm.tokens_per_full_cycle || 0) > 0) {
        kpi3Lbl = "5h 满额耐烧效能";
        kpi3Val = fmtTlVal(sm.tokens_per_full_cycle, tl.metric, tl.token_unit) + "/轮";
        kpi3Sub = `本窗耗 5h ${Number(sm.quota_spent_5h_pct || 0).toFixed(1)}% · 接力 ${sm.account_handoffs || 0} 次`;
      } else if (Number(sm.quota_spent_5h_pct || 0) > 0 && tl.metric === "tokens") {
        kpi3Lbl = "5h 额度耗用与接力";
        kpi3Val = `${Number(sm.quota_spent_5h_pct).toFixed(1)}%`;
        kpi3Sub = `接力 ${sm.account_handoffs || 0} 次 · 活跃 ${activeDurStr}`;
      }

      let kpi4Lbl = tl.scope === "all" ? "最近活跃 / 归因" : "最近速率 / 占比";
      let kpi4Val = fmtTlRate(sm.latest_rate_per_hour || 0, tl.metric, tl.token_unit);
      let kpi4Sub = tl.scope === "all"
        ? `已归因 ${Number(sm.attributed_pct ?? 100).toFixed(1)}% · ${sm.active_buckets || 0} 段`
        : `占全部账号 ${Number(sm.scope_share_pct || 0).toFixed(1)}%`;
      if (tl.metric === "tokens" && Number(tt.calls || 0) > 0) {
        const hitPct = Number(sm.cache_hit_pct || 0);
        kpi4Lbl = hitPct > 0 ? "缓存命中 & 调用效率" : "活跃与调用结构";
        kpi4Val = hitPct > 0 ? `Cache ${hitPct.toFixed(1)}%` : `${tt.calls} 次`;
        kpi4Sub = `均 ${fmtTokens(sm.avg_tokens_per_call || 0)}/次 · 活跃 ${activeDurStr} · 归因 ${Number(sm.attributed_pct ?? 100).toFixed(0)}%`;
      }

      const shares = (tl.account_shares || []);
      let sharesHtml = "";
      if (tl.scope === "all" && shares.length > 0) {
        const segs = shares.map((sh) => {
          const m = metaByKey.get(sh.key);
          const col = m ? m.color : tlColorVar(sh.color_idx, sh.is_unattributed);
          const lbl = m ? m.name : pubName(sh.email, sh.display_name, pmap);
          return `<div class="tl-share-seg" style="width:${Math.max(0.5, sh.pct)}%;background:${col}" data-tip="${esc(lbl + " · " + fmtTlVal(sh.value, tl.metric, tl.token_unit) + " (" + sh.pct + "%)")}"></div>`;
        }).join("");

        const chips = shares.map((sh) => {
          const m = metaByKey.get(sh.key);
          const col = m ? m.color : tlColorVar(sh.color_idx, sh.is_unattributed);
          const lbl = m ? m.name : pubName(sh.email, sh.display_name, pmap);
          const aIdx = m ? m.acctIdx : -1;
          const clickable = !sh.is_unattributed && aIdx >= 0;
          return `<button type="button" class="tl-share-chip" ${clickable ? `data-tl-scope-idx="${aIdx}" data-tip="${esc("点击展开 " + lbl)}"` : `disabled data-tip="插件采集开启前或未运行期间的对话记录"`}>
            <span class="tl-scope-dot" style="background:${col}"></span>
            <span class="tl-share-chip-name">${esc(lbl)}</span>
            <span>${esc(fmtTlVal(sh.value, tl.metric, tl.token_unit))} (${sh.pct}%)</span>
          </button>`;
        }).join("");

        sharesHtml = `
          <div class="tl-shares">
            <div class="tl-share-bar">${segs}</div>
            <div class="tl-share-legend">${chips}</div>
          </div>`;
      }

      // Concise 1-line analytical conclusion bar summarizing who led, relay efficiency, and cache leverage
      let insightHtml = "";
      if (Number(sm.total_spend || 0) > 0) {
        const realShares = shares.filter((sh) => !sh.is_unattributed && Number(sh.value || 0) > 0);
        const topSh = realShares[0];
        const leadName = topSh ? (metaByKey.get(topSh.key)?.name || pubName(topSh.email, topSh.display_name, pmap)) : "";
        const leadText = tl.scope === "all" && topSh
          ? `主力 ${leadName} 贡献 ${topSh.pct}%${sm.account_handoffs > 0 ? ` · 共接力 ${sm.account_handoffs} 次` : ""}`
          : `${scopeLabel} · 活跃 ${activeDurStr}${tl.scope !== "all" ? `（占全部 ${Number(sm.scope_share_pct || 0).toFixed(1)}%）` : ""}`;
        const insightChips = [];
        if (tl.metric === "tokens" && Number(sm.tokens_per_full_cycle || 0) > 0) {
          insightChips.push(`<span class="tl-insight-chip">100% 5h 额度 ≈ <strong>${esc(fmtTlVal(sm.tokens_per_full_cycle, tl.metric, tl.token_unit))}</strong></span>`);
        }
        if (tl.metric === "tokens" && Number(tt.fresh || 0) > 0) {
          insightChips.push(`<span class="tl-insight-chip">输出比 <strong>${Number(sm.output_ratio_pct || 0).toFixed(1)}%</strong></span>`);
        }
        if (Number(tt.calls || 0) > 0) {
          insightChips.push(`<span class="tl-insight-chip">调用 <strong>${tt.calls}</strong> 次</span>`);
        }
        insightHtml = `
          <div class="tl-insight-bar">
            <span class="tl-insight-lead"><span class="tl-insight-dot"></span><span>${esc(leadText)}</span></span>
            ${insightChips.length ? `<div class="tl-insight-chips">${insightChips.join("")}</div>` : ""}
          </div>`;
      }

      // Render charts first so S.timelineLayout maps curve point geometry for initial hover readout
      const chartsHtml = renderTimelineCharts(tl, pmap);
      bodyHtml = `
        <div class="tl-kpis">
          <div class="tl-kpi">
            <span class="tl-kpi-lbl">${tl.metric === "quota" ? "累计额度消耗" : "累计 Token 花费"}</span>
            <span class="tl-kpi-val">${esc(fmtTlVal(sm.total_spend || 0, tl.metric, tl.token_unit))}</span>
            <span class="tl-kpi-sub">${esc(totalSub)}</span>
          </div>
          <div class="tl-kpi">
            <span class="tl-kpi-lbl">活跃平均速率</span>
            <span class="tl-kpi-val">${esc(fmtTlRate(sm.avg_rate_per_hour || 0, tl.metric, tl.token_unit))}</span>
            <span class="tl-kpi-sub">${esc(avgSub)}</span>
          </div>
          <div class="tl-kpi">
            <span class="tl-kpi-lbl">${esc(kpi3Lbl)}</span>
            <span class="tl-kpi-val">${esc(kpi3Val)}</span>
            <span class="tl-kpi-sub">${esc(kpi3Sub)}</span>
          </div>
          <div class="tl-kpi">
            <span class="tl-kpi-lbl">${esc(kpi4Lbl)}</span>
            <span class="tl-kpi-val">${esc(kpi4Val)}</span>
            <span class="tl-kpi-sub">${esc(kpi4Sub)}</span>
          </div>
        </div>
        ${sharesHtml}
        ${insightHtml}
        <div class="tl-hover-bar" id="tl-hover-readout">${renderHoverReadoutHtml(tl, S.timelineHoverIdx, pmap)}</div>
        ${chartsHtml}`;
    }

    return `
      <section class="tl-card" id="tl-panel">
        <div class="tl-head">
          <div class="tl-head-left">
            <span class="tl-title-ico">${ico("chart", 15)}</span>
            <span class="mx-title">消耗与速率时间线 · ${esc(scopeLabel)}</span>
          </div>
          <div class="tl-head-right">
            <button type="button" class="tl-toggle-btn" id="btn-tl-toggle">收起 ${ico("chevUp", 12)}</button>
          </div>
        </div>
        <div class="tl-controls">
          <div class="tl-scope-row">${scopePills}</div>
          <div class="tl-filters">
            <div class="seg" title="统计口径">
              ${[["tokens", "真实 Token"], ["quota", "额度 %"]].map(([id, lbl]) => (
                `<button type="button" class="${S.timelineMetric === id ? "active" : ""}" data-tl-metric="${id}">${lbl}</button>`
              )).join("")}
            </div>
            ${unitSeg}
            <div class="seg" title="时间窗口">
              ${["1h", "6h", "24h", "7d"].map((rk) => (
                `<button type="button" class="${S.timelineRange === rk ? "active" : ""}" data-tl-range="${rk}">${rk}</button>`
              )).join("")}
            </div>
          </div>
        </div>
        ${bodyHtml}
      </section>`;
  }

  function syncTimelineHoverDom(idx) {
    const wrap = document.getElementById("tl-charts-wrap");
    if (!wrap || !S.timelineData) return;
    const node = S.timelineLayout?.pointsMap?.get(idx);

    wrap.querySelectorAll("[data-tl-xhair]").forEach((line) => {
      if (node) {
        const cx = node.cx.toFixed(1);
        line.setAttribute("x1", cx);
        line.setAttribute("x2", cx);
        line.classList.add("is-on");
      } else {
        line.classList.remove("is-on");
      }
    });

    const moveDot = (sel, cy, fillCol, isHalo = false) => {
      wrap.querySelectorAll(sel).forEach((el) => {
        if (node && Number.isFinite(cy)) {
          el.setAttribute("cx", node.cx.toFixed(1));
          el.setAttribute("cy", cy.toFixed(1));
          if (fillCol) el.setAttribute(isHalo ? "stroke" : "fill", fillCol);
          el.classList.add("is-on");
        } else {
          el.classList.remove("is-on");
        }
      });
    };

    moveDot("[data-tl-focus='spend']", node?.leftFocusY, node?.leftFocusCol || node?.col, false);
    moveDot("[data-tl-focus-halo='spend']", node?.leftFocusY, node?.leftFocusCol || node?.col, true);
    moveDot("[data-tl-focus='cum']", node?.cumY, null, false);
    moveDot("[data-tl-focus='rate']", node?.rateY, node?.col, false);
    moveDot("[data-tl-focus-halo='rate']", node?.rateY, node?.col, true);
  }

  function clearTimelineHoverState() {
    S.timelineHoverIdx = -1;
  }

  function updateTimelineHover(idx) {
    if (S.timelineHoverIdx === idx) return;
    S.timelineHoverIdx = idx;
    syncTimelineHoverDom(idx);
    const readout = document.getElementById("tl-hover-readout");
    if (!readout || !S.timelineData) return;
    const pmap = buildPrivacyMap(S.snap);
    readout.innerHTML = renderHoverReadoutHtml(S.timelineData, idx, pmap);
  }

  function anyModalOpen() {
    return Boolean(S.aliasModalEmail || S.updateModalOpen);
  }

  function updateInstallCmd(info) {
    const isWin = /win/i.test(String(navigator?.platform || navigator?.userAgent || ""));
    const cmds = info?.commands || {};
    if (isWin && cmds.windows) return cmds.windows;
    if (!isWin && cmds.unix) return cmds.unix;
    return cmds.windows || cmds.agy || `irm ${DEFAULT_REPO_URL.replace("https://github.com/", "https://raw.githubusercontent.com/")}/main/install.ps1 | iex`;
  }

  function renderUpdateModalHtml() {
    const info = S.updateInfo || {};
    const curVer = info.current_version || APP_VERSION;
    const latestVer = info.latest_version || curVer;
    const hasNew = Boolean(info.has_update && !info.restart_required);
    const restartReq = Boolean(info.restart_required);
    const checkedAt = info.checked_at_ms ? fmtAgo(info.checked_at_ms) : (S.updateChecking ? "检查中…" : "尚未检查");
    const cmdText = updateInstallCmd(info);
    const errText = S.updateErr || (info.ok === false ? (info.error || "无法连接 GitHub") : "");

    let statusPill = `<span class="upd-ver-chip is-ok">已是最新 v${esc(curVer)}</span>`;
    if (S.updateChecking) {
      statusPill = `<span class="upd-ver-chip">正在检查 GitHub…</span>`;
    } else if (restartReq) {
      statusPill = `<span class="upd-ver-chip is-ok">已更新 v${esc(latestVer)} · 待重载</span>`;
    } else if (hasNew) {
      statusPill = `<span class="upd-ver-chain"><span class="upd-ver-chip">v${esc(curVer)}</span><span>→</span><span class="upd-ver-chip is-new">v${esc(latestVer)}</span><span class="new-badge">NEW</span></span>`;
    }

    return `
      <div class="modal-backdrop" id="modal-backdrop">
        <div class="modal-dialog" style="max-width:410px" role="dialog" aria-modal="true" aria-label="插件版本与更新">
          <div class="modal-head">
            <span class="modal-title">插件更新</span>
            <button type="button" class="ico-act" style="opacity:1" id="btn-modal-close">✕</button>
          </div>
          <div class="upd-hero">
            <div class="upd-ver-row">
              <span style="font-size:12px;font-weight:700;color:var(--fg)">额度监控 (quota-matrix)</span>
              ${statusPill}
            </div>
            <div class="upd-meta">
              <span>上次检查：${esc(checkedAt)}</span>
              <span>方式：${info.install_mode === "git" ? "Git 仓库" : "插件目录"}</span>
            </div>
          </div>
          ${info.release_notes ? `<pre class="upd-notes">${esc(info.release_notes)}</pre>` : ""}
          ${(S.updateNotice || restartReq) ? `<div class="upd-notice">${esc(S.updateNotice || `已更新至 v${latestVer}（本地账号数据已保留），请在 Customizations > Installed 中重载插件或重启客户端生效。`)}</div>` : ""}
          ${errText ? `<div class="banner">${ico("alert", 13)}<span>${esc(errText)}</span></div>` : ""}
          <div class="upd-cmd" title="终端一键安装/覆盖命令（保留本地数据）">
            <code>${esc(cmdText)}</code>
            <button type="button" class="btn sm icon-only" id="btn-upd-copy" title="复制更新命令">${ico("copy", 12)}</button>
          </div>
          <div class="modal-actions">
            <button type="button" class="btn sm" id="btn-upd-repo" title="在浏览器打开 GitHub 仓库">${ico("external", 12)}<span>GitHub</span></button>
            <button type="button" class="btn sm ${S.updateChecking ? "spinning" : ""}" id="btn-upd-check" ${S.updateChecking || S.updateApplying ? "disabled" : ""}>${ico("refresh", 12)}<span>${S.updateChecking ? "检查中" : "检查更新"}</span></button>
            ${hasNew ? `<button type="button" class="btn sm accent-cta" id="btn-upd-apply" ${S.updateApplying || S.updateChecking ? "disabled" : ""}>${ico("update", 12)}<span>${S.updateApplying ? "更新中…" : "一键更新"}</span></button>` : ""}
          </div>
        </div>
      </div>`;
  }

  function renderModals() {
    if (S.updateModalOpen) {
      modalRoot.innerHTML = renderUpdateModalHtml();
      convertTitles(modalRoot);
      return;
    }
    if (S.aliasModalEmail && !S.privacyMode) {
      modalRoot.innerHTML = `
        <div class="modal-backdrop" id="modal-backdrop">
          <div class="modal-dialog" style="max-width:360px">
            <div class="modal-head">
              <span class="modal-title">设置备注</span>
              <button type="button" class="ico-act" style="opacity:1" id="btn-modal-close">✕</button>
            </div>
            <div style="font-size:11.5px;color:var(--fg-muted);overflow-wrap:anywhere">${esc(S.aliasModalEmail)}</div>
            <input type="text" class="modal-input" id="alias-input" maxlength="32" placeholder="留空恢复默认前缀" value="${esc(S.aliasInput)}"/>
            <div class="modal-actions">
              <button type="button" class="btn" id="btn-modal-close-2">取消</button>
              <button type="button" class="btn primary" id="btn-alias-save">保存</button>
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
    const curIdx = sorted.findIndex((a) => a.is_current);
    const idx = curIdx >= 0 ? curIdx : 0;
    const cur = sorted[idx];
    if (!cur) {
      return `<div class="empty-state">${brandMark(32)}<span>等待同步首个账号</span></div>`;
    }
    const cardHtml = renderAccountCard(cur, idx, now, pmap).replace('class="acct-card ', 'class="acct-card focus-card ');
    const bak = snap.fleet?.recommended_backup;
    const bakName = bak ? pubName(bak.email, bak.display_name, pmap) : "";
    const nr = snap.fleet?.next_reset;
    const nrName = nr ? pubName(nr.email, nr.display_name, pmap) : "";

    let hintText = `当前聚焦 <strong>${esc(pubName(cur.email, cur.display_name, pmap))}</strong>`;
    if (bak) {
      hintText = `备用可用：<strong>${esc(bakName)}</strong>（${fmtPct(bak.fraction)}）`;
    } else if (nr && nr.reset_ms > now) {
      const cdHtml = nr.is_weekly
        ? `<span data-week-reset-short="${nr.reset_ms}">${fmtWeekShort(nr.reset_ms - now)}</span>`
        : `<span data-reset="${nr.reset_ms}">${fmtClockPlain(nr.reset_ms - now)}</span>`;
      hintText = `最快 <strong>${fmtTime(nr.reset_ms)}</strong> 可切 <strong>${esc(nrName)}</strong> · ${cdHtml}`;
    }

    const hintHtml = sorted.length > 1
      ? `<div class="focus-hint">
           <span>${hintText}</span>
           <button type="button" class="focus-hint-btn" data-view-set="all">全部 ${sorted.length} 个 →</button>
         </div>`
      : "";
    return `<div class="focus-wrap">${cardHtml}${hintHtml}${renderTimelineSection(snap, sorted, now, pmap)}</div>`;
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
    S.acctList = sorted;
    const isFocus = S.viewMode === "focus";
    const mainBody = isFocus
      ? renderFocusBody(snap, sorted, now, pmap)
      : `${renderAvailTimeline(sorted, now, pmap)}
         ${renderUnifiedMatrix(sorted, now, pmap)}
         ${renderTimelineSection(snap, sorted, now, pmap)}
         ${sorted.length ? `<div class="acct-grid">${sorted.map((acct, i) => renderAccountCard(acct, i, now, pmap)).join("")}</div>` : `<div class="empty-state">${brandMark(32)}<span>等待同步首个账号</span></div>`}`;

    root.innerHTML = `
      <div class="shell">
        ${renderTopbar(snap, pmap)}
        ${renderSettingsPopover(snap)}
        ${snap.error && !snap.connected ? `<div class="banner ${snap.status_state === "switching" ? "is-warn" : ""}">${ico("alert", 13)}<span>${esc(maskText(snap.error, pmap))}</span></div>` : ""}
        ${S.err ? `<div class="banner">${ico("alert", 13)}<span>${esc(maskText(S.err, pmap))}</span></div>` : ""}
        ${mainBody}
      </div>
      <div id="ag-toast" class="ag-toast" role="status" aria-live="polite"></div>`;

    S.flipKey = computeFlipKey(snap, now);
    if (S.timelineOpen && (S.timelineHoverIdx >= 0 || S.timelineHoverGapIdx >= 0)) {
      syncTimelineHoverDom(S.timelineHoverIdx, S.timelineHoverGapIdx);
    }
    convertTitles(root);
    renderModals();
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

  function saveTimelinePrefs() {
    app.callServerTool({
      name: "save_ui_prefs",
      arguments: {
        timeline_open: S.timelineOpen,
        timeline_scope: S.timelineScope,
        timeline_metric: S.timelineMetric,
        timeline_token_unit: S.timelineTokenUnit,
        timeline_range: S.timelineRange
      }
    }).catch(() => {});
  }

  async function fetchTimeline(silent = false) {
    if (!S.timelineOpen) return;
    const reqId = ++S.timelineSeq;
    if (!silent) {
      S.timelineLoading = true;
      S.timelineErr = "";
      if (!S.aliasModalEmail) render();
    }
    try {
      const res = await app.callServerTool({
        name: "get_usage_timeline",
        arguments: {
          scope: S.timelineScope,
          metric: S.timelineMetric,
          token_unit: S.timelineTokenUnit,
          range_key: S.timelineRange
        }
      });
      if (reqId !== S.timelineSeq) return;
      if (res?.isError) {
        S.timelineErr = res.content?.[0]?.text || "时间线加载失败";
      } else if (res?.structuredContent) {
        S.timelineData = res.structuredContent;
        S.timelineErr = "";
        S.timelineLastFetchAt = Date.now();
        const bLen = S.timelineData.buckets?.length || 0;
        if (S.timelineHoverIdx >= bLen) S.timelineHoverIdx = -1;
        S.timelineHoverGapIdx = -1;
      }
    } catch (e) {
      if (reqId !== S.timelineSeq) return;
      S.timelineErr = String(e?.message || e);
    } finally {
      if (reqId === S.timelineSeq) {
        S.timelineLoading = false;
        if (!anyModalOpen()) render();
      }
    }
  }

  function formatUpdateToolError(err) {
    const msg = String(err?.message || err || "");
    if (/not found on mcp server|permission_denied|unknown tool/i.test(msg)) {
      return "后台 MCP 服务仍为旧版本（尚未加载新版工具），请在 Customizations > Installed 中重载插件或重启 Antigravity 后重试。";
    }
    return msg;
  }

  async function checkPluginUpdate(force = false, silent = false) {
    if (S.updateChecking) return;
    S.updateChecking = true;
    if (!silent) {
      S.updateErr = "";
      renderModals();
    }
    try {
      const res = await app.callServerTool({ name: "check_plugin_update", arguments: { force: Boolean(force) } });
      const sc = res?.structuredContent;
      if (sc && sc.current_version) {
        S.updateInfo = sc;
        S.updateErr = (!silent && sc.ok === false) ? (sc.error || "检查更新失败") : "";
      }
    } catch (e) {
      if (!silent) S.updateErr = formatUpdateToolError(e);
    } finally {
      S.updateChecking = false;
      if (!anyModalOpen()) render();
      else {
        renderModals();
        const updBtn = document.getElementById("btn-update");
        if (updBtn && S.snap) render();
      }
    }
  }

  async function applyPluginUpdateNow() {
    if (S.updateApplying) return;
    S.updateApplying = true;
    S.updateErr = "";
    S.updateNotice = "";
    renderModals();
    try {
      const res = await app.callServerTool({ name: "apply_plugin_update", arguments: {} });
      const sc = res?.structuredContent;
      if (res?.isError || !sc?.ok) {
        S.updateErr = sc?.error || res?.content?.[0]?.text || "更新失败，请使用下方命令手动升级";
      } else {
        S.updateInfo = { ...(S.updateInfo || {}), ...sc, has_update: false, restart_required: true };
        S.updateNotice = sc.message || `已更新至 v${sc.updated_version || ""}，请重载插件或重启客户端生效。`;
        showToast(sc.auto_reloaded ? "已更新并自动重载 MCP，请重开面板" : "更新包已写入，请重载插件生效");
      }
    } catch (e) {
      S.updateErr = formatUpdateToolError(e);
    } finally {
      S.updateApplying = false;
      renderModals();
    }
  }

  function applySnapshot(res) {
    const sc = res?.structuredContent;
    if (!sc) return;
    S.snap = sc;
    if (sc.server_version && sc.server_version !== APP_VERSION && !S.updateInfo) {
      S.updateInfo = {
        ok: true,
        current_version: sc.server_version,
        latest_version: APP_VERSION,
        has_update: false,
        restart_required: true,
        pending_restart_version: APP_VERSION,
      };
    }
    syncPrefsFromSnap(sc);
    if (S.timelineOpen && (!S.timelineData || (Date.now() - S.timelineLastFetchAt) >= 15000)) {
      fetchTimeline(Boolean(S.timelineData));
    }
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
      sc.connected, sc.status_state, sc.current, sc.config,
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
          if (!anyModalOpen()) render();
        }
        if (S.timelineOpen && (!S.timelineData || (Date.now() - S.timelineLastFetchAt) >= 15000)) {
          fetchTimeline(Boolean(S.timelineData));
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
    if (!anyModalOpen() && computeFlipKey(S.snap, now) !== S.flipKey) {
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

  root.addEventListener("click", async (e) => {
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
    if (btn.id === "btn-update" || btn.id === "btn-settings-update") {
      S.updateModalOpen = true;
      S.updateErr = "";
      renderModals();
      if (!S.updateInfo || !S.updateInfo.ok) {
        checkPluginUpdate(true, false);
      }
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
        if (S.timelineOpen) fetchTimeline(true);
      }
      render();
      return;
    }
    if (btn.id === "btn-tl-toggle") {
      S.timelineOpen = !S.timelineOpen;
      S.timelineDirty = true;
      clearTimelineHoverState();
      render();
      saveTimelinePrefs();
      if (S.timelineOpen) fetchTimeline(!S.timelineData ? false : true);
      return;
    }
    if (btn.dataset.tlScopeIdx !== undefined) {
      const idx = Number(btn.dataset.tlScopeIdx);
      const nextScope = idx < 0 ? "all" : (S.acctList[idx]?.email || "all");
      if (nextScope !== S.timelineScope || !S.timelineOpen) {
        S.timelineOpen = true;
        S.timelineScope = nextScope;
        S.timelineDirty = true;
        clearTimelineHoverState();
        saveTimelinePrefs();
        fetchTimeline(false);
      }
      return;
    }
    if (btn.dataset.tlAcctIdx !== undefined) {
      const target = S.acctList[Number(btn.dataset.tlAcctIdx)];
      if (!target) return;
      if (S.timelineOpen && S.timelineScope === target.email && btn.classList.contains("is-tl-act")) {
        S.timelineOpen = false;
        S.timelineDirty = true;
        clearTimelineHoverState();
        render();
        saveTimelinePrefs();
        return;
      }
      const changed = !S.timelineOpen || S.timelineScope !== target.email;
      S.timelineOpen = true;
      S.timelineScope = target.email;
      S.timelineDirty = true;
      clearTimelineHoverState();
      saveTimelinePrefs();
      if (changed) {
        await fetchTimeline(false);
      }
      requestAnimationFrame(() => document.getElementById("tl-panel")?.scrollIntoView?.({ behavior: "smooth", block: "nearest" }));
      return;
    }
    if (btn.dataset.tlMetric) {
      if (btn.dataset.tlMetric !== S.timelineMetric) {
        S.timelineMetric = btn.dataset.tlMetric;
        S.timelineDirty = true;
        clearTimelineHoverState();
        saveTimelinePrefs();
        fetchTimeline(false);
      }
      return;
    }
    if (btn.dataset.tlUnit) {
      if (btn.dataset.tlUnit !== S.timelineTokenUnit) {
        S.timelineTokenUnit = btn.dataset.tlUnit;
        S.timelineDirty = true;
        clearTimelineHoverState();
        saveTimelinePrefs();
        fetchTimeline(false);
      }
      return;
    }
    if (btn.dataset.tlRange) {
      if (btn.dataset.tlRange !== S.timelineRange) {
        S.timelineRange = btn.dataset.tlRange;
        S.timelineDirty = true;
        clearTimelineHoverState();
        saveTimelinePrefs();
        fetchTimeline(false);
      }
      return;
    }
    if (btn.dataset.tlLmode) {
      if (btn.dataset.tlLmode !== S.tlLeftMode) {
        S.tlLeftMode = btn.dataset.tlLmode;
        render();
      }
      return;
    }
    if (btn.dataset.tlWl) {
      S.tlShowWaterline = !S.tlShowWaterline;
      render();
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
    if (btn.dataset.pinIdx !== undefined) {
      const target = S.acctList[Number(btn.dataset.pinIdx)];
      if (target) await callTool("set_account_meta", { email: target.email, pinned: !target.pinned });
      return;
    }
    if (btn.dataset.aliasIdx !== undefined && !S.privacyMode) {
      const target = S.acctList[Number(btn.dataset.aliasIdx)];
      if (target) {
        S.aliasModalEmail = target.email;
        S.aliasInput = target.alias || "";
        renderModals();
        setTimeout(() => {
          const inp = document.getElementById("alias-input");
          if (inp) { inp.focus(); inp.select(); }
        }, 20);
      }
      return;
    }
    if (btn.dataset.delIdx !== undefined) {
      const idx = Number(btn.dataset.delIdx);
      const target = S.acctList[idx];
      if (!target) return;
      if (S.confirmDel === idx) {
        S.confirmDel = null;
        await callTool("remove_quota_account", { email: target.email });
      } else {
        S.confirmDel = idx; render();
        setTimeout(() => { if (S.confirmDel === idx) { S.confirmDel = null; render(); } }, 3000);
      }
    }
  });

  root.addEventListener("pointermove", (e) => {
    const hit = e.target?.closest?.("[data-tl-idx]");
    if (hit) {
      updateTimelineHover(Number(hit.dataset.tlIdx));
    } else if (S.timelineHoverIdx >= 0 && !e.target?.closest?.("#tl-charts-wrap")) {
      updateTimelineHover(-1);
    }
  });

  root.addEventListener("pointerleave", () => {
    if (S.timelineHoverIdx >= 0) updateTimelineHover(-1);
  });

  root.addEventListener("click", (e) => {
    const hit = e.target?.closest?.("[data-tl-idx]");
    if (hit) {
      const idx = Number(hit.dataset.tlIdx);
      updateTimelineHover(S.timelineHoverIdx === idx ? -1 : idx);
    }
  });

  modalRoot.addEventListener("click", async (e) => {
    const target = e.target;
    const btn = target?.closest?.("button");
    if (target?.id === "modal-backdrop" || btn?.id === "btn-modal-close" || btn?.id === "btn-modal-close-2") {
      S.aliasModalEmail = "";
      S.updateModalOpen = false;
      render();
      return;
    }
    if (btn?.id === "btn-upd-check") {
      await checkPluginUpdate(true, false);
      return;
    }
    if (btn?.id === "btn-upd-apply") {
      await applyPluginUpdateNow();
      return;
    }
    if (btn?.id === "btn-upd-copy") {
      const cmd = updateInstallCmd(S.updateInfo);
      try {
        await navigator.clipboard.writeText(cmd);
        showToast("已复制更新命令到剪贴板");
      } catch {
        S.updateErr = `请手动复制命令：${cmd}`;
        renderModals();
      }
      return;
    }
    if (btn?.id === "btn-upd-repo") {
      const url = S.updateInfo?.release_url || S.updateInfo?.repo_url || DEFAULT_REPO_URL;
      try {
        if (typeof app.openLink === "function" && app.getHostCapabilities?.()?.openLinks) {
          await app.openLink({ url });
          return;
        }
      } catch {}
      try {
        await navigator.clipboard.writeText(url);
        showToast("已复制 GitHub 仓库链接");
      } catch {
        showToast(url);
      }
      return;
    }
    if (btn?.id === "btn-alias-save" && S.aliasModalEmail) {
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
    if (e.key === "Escape" && anyModalOpen()) {
      S.aliasModalEmail = "";
      S.updateModalOpen = false;
      render();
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
    if (!anyModalOpen()) render();
  };
  app.onhostcontextchanged = onHostContext;

  (async () => {
    initTooltips();
    applyTheme();
    render();
    await app.connect();
    onHostContext(app.getHostContext());
    await pollSnapshot();
    setTimeout(() => { checkPluginUpdate(false, true).catch(() => {}); }, 450);
    setInterval(pollSnapshot, 3000);
    setInterval(tickClocks, 1000);
  })().catch((e) => {
    S.err = String(e?.message || e);
    render();
  });
})();
