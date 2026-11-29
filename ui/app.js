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

  const WEEKLY_LIMIT_THRESHOLD = 0.05;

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
    const usableNow = !weekLocked && frac5h !== null && frac5h > 0.005;

    // 统一可用性判定：0=可用(绿)，1=冷却/不可用(红)，2=周限/不可用(红)
    let tier = 2;
    let verdict = "周限";
    let verdictCls = "no";
    let unlockMs = reset1w || 0;
    if (usableNow) {
      tier = 0;
      verdict = "可用";
      verdictCls = "ok";
      unlockMs = now;
    } else if (!weekLocked) {
      tier = 1;
      verdict = "冷却";
      verdictCls = "no";
      unlockMs = reset5h || 0;
    }

    return {
      isWkOnly, done5h, frac5h, reset5h,
      frac1w, reset1w, weekLocked, usableNow, unlockMs,
      tier, verdict, verdictCls,
      burn: weekLocked ? null : (gem?.burn || null)
    };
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
      eyeOff: '<path d="M9.88 9.88a3 3 0 1 0 4.24 4.24"/><path d="M10.73 5.08A10.43 10.43 0 0 1 12 5c6.5 0 10 7 10 7a13.16 13.16 0 0 1-1.67 2.68"/><path d="M6.61 6.61A13.53 13.53 0 0 0 2 12s3.5 7 10 7a9.74 9.74 0 0 0 5.39-1.61"/><line x1="2" y1="2" x2="22" y2="22"/>'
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
      </section>`;
  }

  function renderAvailTimeline(accounts, now, pmap) {
    if (!accounts.length) return "";
    const items = accounts.map((a) => ({ a, ev: evalAccount(a, now) }))
      .sort((x, y) => {
        if (x.ev.tier !== y.ev.tier) return x.ev.tier - y.ev.tier;
        if (x.ev.tier === 0) return (y.ev.frac5h || 0) - (x.ev.frac5h || 0);
        if (x.ev.tier === 1) return (x.ev.reset5h || 9e15) - (y.ev.reset5h || 9e15);
        return (x.ev.reset1w || 9e15) - (y.ev.reset1w || 9e15);
      });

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
      let pillHtml = `<span class="avail-qpill danger">0%</span>`;
      let extraMeta = "";
      let tip = name;

      if (ev.usableNow) {
        clockCls = "now";
        clockTxt = "现在可用";
        const t5 = quotaTier5h(ev.frac5h);
        dotCls = t5.cls;
        pillHtml = `<span class="avail-qpill ${t5.cls}">5h ${fmtPct(ev.frac5h)}</span>`;
        if (ev.burn?.eta_deplete_ms) {
          extraMeta = `<span>${fmtTime(ev.burn.eta_deplete_ms)}尽</span>`;
        } else if (ev.frac1w !== null && ev.reset1w > now) {
          const t1 = quotaTier1w(ev.frac1w);
          extraMeta = `<span class="avail-qpill ${t1.cls}">1w ${fmtPct(ev.frac1w)}</span>`;
        }
        tip = `${name} · 现在可用（5h ${fmtPct(ev.frac5h)}）`;
      } else if (ev.tier === 1) {
        clockCls = "soon";
        clockTxt = ev.reset5h > now ? fmtTime(ev.reset5h) : "待同步";
        const t1 = (ev.frac1w !== null && ev.reset1w > now) ? quotaTier1w(ev.frac1w) : { cls: "warn" };
        dotCls = t1.cls;
        pillHtml = (ev.frac1w !== null && ev.reset1w > now)
          ? `<span class="avail-qpill ${t1.cls}">1w ${fmtPct(ev.frac1w)}</span>`
          : `<span class="avail-qpill warn">5h冷却</span>`;
        extraMeta = ev.reset5h > now ? `<span data-reset="${ev.reset5h}">${fmtClockPlain(ev.reset5h - now)}</span>` : "";
        tip = ev.reset5h > now
          ? `${name} · ${fmtTime(ev.reset5h)}（${fmtClockPlain(ev.reset5h - now)}后）5h 满血恢复`
          : `${name} · 5h 冷却中`;
      } else {
        clockCls = "wk";
        clockTxt = ev.reset1w > now ? fmtTime(ev.reset1w) : "周限制";
        dotCls = "danger";
        pillHtml = ev.frac1w !== null ? `<span class="avail-qpill danger">1w ${fmtPct(ev.frac1w)}</span>` : `<span class="avail-qpill danger">周限</span>`;
        extraMeta = ev.reset1w > now ? `<span data-week-reset-short="${ev.reset1w}">${fmtWeekShort(ev.reset1w - now)}</span>` : "";
        tip = ev.reset1w > now
          ? `${name} · 已达周限（1w ${ev.frac1w !== null ? fmtPct(ev.frac1w) : "0%"}），将于 ${fmtTime(ev.reset1w)} 解锁`
          : `${name} · 已达周限`;
      }

      return `
        <div class="avail-item ${isGap ? "is-gap" : ""} ${a.is_current ? "is-cur" : ""}" data-tip="${esc(tip)}">
          <span class="avail-clock ${clockCls}">${esc(clockTxt)}</span>
          <div class="avail-pin-row"><span class="avail-dot ${dotCls}"></span></div>
          <div class="avail-box">
            <div class="avail-who">
              <span class="avail-name">${esc(name)}</span>
              ${a.is_current ? `<span class="avail-tag-cur">当前</span>` : ""}
            </div>
            <div class="avail-sub">${pillHtml}${extraMeta}</div>
          </div>
        </div>`;
    }).join("");

    return `
      <section class="avail-card">
        <div class="avail-head">
          <div class="mx-title-wrap">
            <span class="mx-tag">时间线</span>
            <span class="mx-title">账号可用时间线</span>
          </div>
          ${summaryHtml}
        </div>
        <div class="avail-rail">${railHtml}</div>
      </section>`;
  }

  // Unified Single Chart: Explains Usable/Cool/Locked + 5h/1w Quotas (Green/Yellow/Red) + 5% Line + Real Unlock Time
  function renderUnifiedMatrix(accounts, now, pmap) {
    if (!accounts.length) return "";
    const rows = accounts.map((a) => ({ a, ev: evalAccount(a, now) }))
      .sort((x, y) => {
        if (x.ev.tier !== y.ev.tier) return x.ev.tier - y.ev.tier;
        if (x.ev.tier === 0) return (y.ev.frac5h || 0) - (x.ev.frac5h || 0);
        if (x.ev.tier === 1) return (x.ev.reset5h || 9e15) - (y.ev.reset5h || 9e15);
        return (x.ev.reset1w || 9e15) - (y.ev.reset1w || 9e15);
      });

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
        const sub = ev.weekLocked ? "周限" : ev.done5h ? (a.is_current ? "满血" : "推算满") : (ev.reset5h ? fmtTime(ev.reset5h) : "—");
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
              <span class="mx-pin" style="left:clamp(5px, ${pct}%, calc(100% - 5px));border-color:${t5.col}"></span>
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
              <span class="mx-pin" style="left:clamp(5px, ${wpct}%, calc(100% - 5px));border-color:${t1.col}"></span>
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
            <span class="mx-name ${a.is_current ? "is-cur" : ""}" data-tip="${esc(S.privacyMode ? name : a.email)}">${esc(name)}</span>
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
          <div class="mx-title-wrap">
            <span class="mx-tag">总览</span>
            <span class="mx-title">双额与解锁矩阵</span>
          </div>
          <div class="mx-head-right">
            <div class="mx-legend">
              <span class="mx-leg-item"><span class="mx-leg-dot" style="background:var(--ok)"></span>≥50% 充裕</span>
              <span class="mx-leg-item"><span class="mx-leg-dot" style="background:var(--warn)"></span>中等</span>
              <span class="mx-leg-item"><span class="mx-leg-dot" style="background:var(--danger)"></span>紧张/周限</span>
              <span class="mx-leg-item"><span class="mx-leg-line"></span>5% 红线</span>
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
      const clockAt = (!ev.weekLocked && !ev.done5h && ev.reset5h > now) ? `<span class="meter-clock-at">${fmtTime(ev.reset5h)}</span>` : "";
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
    if (!ev.weekLocked && ev.burn && ev.burn.rate_per_hour > 0.005 && !ev.done5h && (ev.frac5h || 0) > 0.01) {
      const rate = `${(ev.burn.rate_per_hour * 100).toFixed(0)}%/h`;
      const eta = ev.burn.eta_deplete_ms ? `预计 ${fmtTime(ev.burn.eta_deplete_ms)} 用尽` : "";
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
      ? `${displayName}${acct.plan ? " · " + acct.plan : ""}`
      : `${acct.email}${acct.plan ? " · " + acct.plan : ""}`;

    return `
      <article class="acct-card ${acct.is_current ? "is-current" : ""} ${ev.usableNow ? "is-usable" : "is-unavailable"}">
        <div class="card-head">
          <div class="av-wrap">
            <div class="avatar ${S.privacyMode ? "is-masked" : ""}">${avInner}</div>
            ${acct.is_current ? `<span class="av-presence ${ev.usableNow ? "" : "no"}" title="当前登录账号"></span>` : ""}
          </div>
          <div class="who">
            <div class="acct-name" data-tip="${esc(nameTip)}">${esc(displayName)}</div>
            ${metaChip}${stateChip}
          </div>
          <div class="card-tools">
            <button type="button" class="ico-act ${acct.pinned ? "is-pinned" : ""}" data-pin-idx="${idx}" title="${acct.pinned ? "取消置顶" : "置顶"}">${ico("star", 11)}</button>
            ${S.privacyMode ? "" : `<button type="button" class="ico-act" data-alias-idx="${idx}" title="备注">${ico("edit", 11)}</button>`}
            ${delBtn}
          </div>
        </div>
        ${renderDualMeters(acct, now, ev)}
      </article>`;
  }

  function renderModals() {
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
    S.acctList = sorted;
    const isFocus = S.viewMode === "focus";
    const mainBody = isFocus
      ? renderFocusBody(snap, sorted, now, pmap)
      : `${renderAvailTimeline(sorted, now, pmap)}
         ${renderUnifiedMatrix(sorted, now, pmap)}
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

  modalRoot.addEventListener("click", async (e) => {
    if (e.target.id === "modal-backdrop" || e.target.id === "btn-modal-close" || e.target.id === "btn-modal-close-2") {
      S.aliasModalEmail = "";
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
    if (e.key === "Escape" && S.aliasModalEmail) {
      S.aliasModalEmail = "";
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
  })().catch((e) => {
    S.err = String(e?.message || e);
    render();
  });
})();
