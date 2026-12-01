(() => {
  const ExtApps = window.__MCP_EXT_APPS__;
  if (!ExtApps || !ExtApps.App) {
    throw new Error("MCP Ext-Apps SDK failed to load");
  }
  const APP_VERSION = "3.1.2";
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
    timelineGranularity: "auto",
    timelineSubtab: "curves",
    timelineShowTheo: true,
    pricingMode: "auto",
    cacheTtlSec: 3600,
    timelineData: null,
    timelineLoading: false,
    timelineErr: "",
    timelineHoverIdx: -1,
    tlLeftMode: "theo",
    tlRightMode: "theo",
    tlRelayStyle: "stack",
    tlTheoStyle: "seg",
    tlTheoSegIdx: -1,
    tlSelectedAnomalyIdx: -1,
    tlAnomalyShowAll: false,
    tlShowWaterline: false,
    timelineLayout: null,
    timelineLastFetchAt: 0,
    timelineSeq: 0,
    dailyData: null,
    dailyDays: 14,
    dailyLoading: false,
    dailyErr: "",
    dailyExpandedKeys: new Set(["all"]),
    dailyLastFetchAt: 0,
    dailySeq: 0,
    gapsData: null,
    gapsLoading: false,
    gapsErr: "",
    gapsCauseFilter: "all",
    gapsRangeKey: "7d",
    gapsSelectedCid: "",
    gapsDetailCache: {},
    gapsDetailLoadingCid: "",
    gapsLastFetchAt: 0,
    gapsSeq: 0,
    claimingBusy: false,
    claimTargetEmail: ""
  };

  let toastTimer = null;

  const esc = (v) => String(v ?? "").replace(/[&<>"']/g, (c) => (
    { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]
  ));
  const SAFE_ABS_URL_RE = /^https?:\/\/[^\s<>"'`]+$/i;
  const SAFE_REL_PATH_RE = /^(?!#)(?![a-zA-Z][a-zA-Z0-9+.-]*:)[A-Za-z0-9._\-/]+(?:#[A-Za-z0-9._-]+)?$/;

  function resolveChangelogHref(rawUrl, repoUrl) {
    const url = String(rawUrl || "").trim();
    if (!url) return "";
    if (SAFE_ABS_URL_RE.test(url)) return url;
    if (repoUrl && /^https?:\/\//i.test(repoUrl) && SAFE_REL_PATH_RE.test(url)) {
      return `${String(repoUrl).replace(/\/+$/, "")}/blob/main/${url.replace(/^\.?\//, "")}`;
    }
    return "";
  }

  function formatInlineMarkdown(raw, repoUrl) {
    const tokens = [];
    const stash = (html) => {
      const idx = tokens.length;
      tokens.push(html);
      return `\uE000T${idx}\uE001`;
    };
    const restore = (str) => {
      let out = str;
      while (/\uE000T\d+\uE001/.test(out)) {
        out = out.replace(/\uE000T(\d+)\uE001/g, (_, idx) => tokens[Number(idx)] ?? "");
      }
      return out;
    };
    const styleText = (txt) => {
      let s = esc(txt);
      s = s.replace(/\*\*\*((?:(?!\*\*\*).)+?)\*\*\*/g, (_, inner) =>
        inner.trim() ? `<strong><em>${inner.trim()}</em></strong>` : "***"
      );
      s = s.replace(/\*\*((?:(?!\*\*).)+?)\*\*/g, (_, inner) =>
        inner.trim() ? `<strong>${inner.trim()}</strong>` : "**"
      );
      s = s.replace(/~~((?:(?!~~).)+?)~~/g, (_, inner) =>
        inner.trim() ? `<del>${inner.trim()}</del>` : "~~"
      );
      s = s.replace(
        /(^|[\s(>「【（])\*([^\s*](?:[^*\n]*?[^\s*])?)\*(?=$|[\s).,;:!?，。；！？、」）\]】])/g,
        "$1<em>$2</em>"
      );
      return restore(s);
    };

    let working = String(raw || "").replace(/``([^`\n]+?)``|`([^`\n]+?)`/g, (_, dbl, sgl) => {
      const codeText = dbl ?? sgl ?? "";
      let codeHtml = esc(codeText);
      if (codeText.length > 24) {
        codeHtml = codeHtml.replace(/([/,])/g, "$1<wbr>");
      }
      return stash(`<code>${codeHtml}</code>`);
    });

    working = working.replace(/\[([^\]]+)\]\(([^)\s]+)\)/g, (_, label, rawHref) => {
      const labelHtml = styleText(label);
      const href = resolveChangelogHref(rawHref, repoUrl);
      if (!href) return labelHtml;
      const safeHref = esc(href);
      return stash(
        `<a class="upd-md-link" href="${safeHref}" data-upd-link="${safeHref}" title="${safeHref}">${labelHtml}</a>`
      );
    });

    working = working.replace(
      /(^|[\s(>「【（])(https?:\/\/[^\s<>"'\uE000\uE001)]+)/g,
      (full, lead, rawUrl) => {
        const cleanUrl = rawUrl.replace(/[.,;:!?，。；！？、）】」]+$/, "");
        const trail = rawUrl.slice(cleanUrl.length);
        if (!SAFE_ABS_URL_RE.test(cleanUrl)) return full;
        const safeHref = esc(cleanUrl);
        return `${lead}${stash(
          `<a class="upd-md-link" href="${safeHref}" data-upd-link="${safeHref}" title="${safeHref}">${safeHref}</a>`
        )}${trail}`;
      }
    );

    return styleText(working);
  }

  function renderReleaseNotesHtml(markdown, repoUrl = DEFAULT_REPO_URL) {
    const raw = String(markdown || "").replace(/\r\n?/g, "\n").trim();
    if (!raw) return "";
    const lines = raw.split("\n");
    const blocks = [];
    const listStack = [];
    let inCodeFence = false;
    let codeLines = [];
    let paraLines = [];

    const flushPara = () => {
      if (!paraLines.length) return;
      blocks.push(`<p class="upd-md-p">${paraLines.map((l) => formatInlineMarkdown(l, repoUrl)).join("<br />")}</p>`);
      paraLines = [];
    };

    const closeListsTo = (depth = 0) => {
      while (listStack.length > depth) {
        const top = listStack.pop();
        if (top.liOpen) blocks.push("</li>");
        blocks.push(`</${top.tag}>`);
      }
    };

    const closeListsAbove = (indent, tag) => {
      while (listStack.length > 0) {
        const top = listStack[listStack.length - 1];
        if (top.indent > indent || (top.indent === indent && top.tag !== tag)) {
          listStack.pop();
          if (top.liOpen) blocks.push("</li>");
          blocks.push(`</${top.tag}>`);
        } else {
          break;
        }
      }
    };

    for (let i = 0; i < lines.length; i += 1) {
      const line = lines[i];
      const expanded = line.replace(/\t/g, "  ");
      const trimmed = expanded.trim();

      if (inCodeFence) {
        if (/^```/.test(trimmed)) {
          blocks.push(`<pre class="upd-md-pre"><code>${esc(codeLines.join("\n"))}</code></pre>`);
          codeLines = [];
          inCodeFence = false;
        } else {
          codeLines.push(line);
        }
        continue;
      }

      if (/^```/.test(trimmed)) {
        flushPara();
        closeListsTo(0);
        inCodeFence = true;
        codeLines = [];
        continue;
      }

      if (!trimmed) {
        flushPara();
        let nextIdx = i + 1;
        while (nextIdx < lines.length && !lines[nextIdx].trim()) nextIdx += 1;
        const nextLine = nextIdx < lines.length ? lines[nextIdx].replace(/\t/g, "  ") : "";
        if (!listStack.length || !/^\s*(?:[-*+]|\d+[.)])\s+/.test(nextLine)) {
          closeListsTo(0);
        }
        continue;
      }

      const hMatch = trimmed.match(/^(#{1,6})\s+(.+)$/);
      if (hMatch) {
        flushPara();
        closeListsTo(0);
        const lvl = hMatch[1].length;
        const headingText = hMatch[2].trim();
        const lower = headingText.toLowerCase();
        let tone = "";
        if (/\badd(ed)?\b|新增/.test(lower)) tone = " is-added";
        else if (/\bfix(ed)?\b|修复/.test(lower)) tone = " is-fixed";
        else if (/\bchang(ed)?\b|优化|调整|重设计/.test(lower)) tone = " is-changed";
        else if (/\bremov(ed)?\b|移除|删除/.test(lower)) tone = " is-removed";
        blocks.push(`<div class="upd-md-h upd-md-h${lvl}${tone}">${formatInlineMarkdown(headingText, repoUrl)}</div>`);
        continue;
      }

      if (/^(?:---+|___+|\*\*\*+)$/.test(trimmed)) {
        flushPara();
        closeListsTo(0);
        blocks.push('<hr class="upd-md-hr" />');
        continue;
      }

      const bqMatch = trimmed.match(/^>\s?(.*)$/);
      if (bqMatch) {
        flushPara();
        closeListsTo(0);
        blocks.push(`<blockquote class="upd-md-quote">${formatInlineMarkdown(bqMatch[1], repoUrl)}</blockquote>`);
        continue;
      }

      const listMatch = expanded.match(/^(\s*)(?:([-*+])|(\d+)[.)])\s+(.+)$/);
      if (listMatch) {
        flushPara();
        const indent = listMatch[1].length;
        const tag = listMatch[2] ? "ul" : "ol";
        const itemHtml = formatInlineMarkdown(listMatch[4], repoUrl);

        closeListsAbove(indent, tag);
        const top = listStack[listStack.length - 1];
        if (!top || indent > top.indent) {
          if (top && !top.liOpen) {
            blocks.push("<li>");
            top.liOpen = true;
          }
          blocks.push(`<${tag} class="upd-md-list">`);
          listStack.push({ tag, indent, liOpen: false });
        } else if (top.liOpen) {
          blocks.push("</li>");
          top.liOpen = false;
        }

        blocks.push(`<li>${itemHtml}`);
        listStack[listStack.length - 1].liOpen = true;
        continue;
      }

      if (listStack.length > 0 && /^\s{2,}\S/.test(expanded)) {
        blocks.push(`<br />${formatInlineMarkdown(trimmed, repoUrl)}`);
        continue;
      }

      closeListsTo(0);
      paraLines.push(trimmed);
    }

    if (inCodeFence && codeLines.length) {
      blocks.push(`<pre class="upd-md-pre"><code>${esc(codeLines.join("\n"))}</code></pre>`);
    }
    flushPara();
    closeListsTo(0);
    return blocks.join("");
  }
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
      if (["1h", "6h", "24h", "7d", "14d", "30d"].includes(cfg.timeline_range)) {
        S.timelineRange = cfg.timeline_range;
      }
      if (["auto", "bucket", "day"].includes(cfg.timeline_granularity)) {
        S.timelineGranularity = cfg.timeline_granularity;
      }
      if (["curves", "daily", "gaps"].includes(cfg.timeline_subtab)) {
        S.timelineSubtab = cfg.timeline_subtab;
      }
      if (typeof cfg.timeline_show_theo === "boolean") {
        S.timelineShowTheo = cfg.timeline_show_theo;
      }
    }
    if (["auto", "promo", "standard"].includes(cfg.pricing_mode)) {
      S.pricingMode = cfg.pricing_mode;
    }
    if (Number(cfg.cache_ttl_sec) >= 300 && Number(cfg.cache_ttl_sec) <= 3600) {
      S.cacheTtlSec = Number(cfg.cache_ttl_sec);
    }
    const acctEmails = new Set((snap?.accounts || []).map((a) => a.email));
    if (S.timelineScope !== "all" && S.timelineScope !== "__unattributed__" && acctEmails.size && !acctEmails.has(S.timelineScope)) {
      S.timelineScope = "all";
    }
    if (!S.claimTargetEmail || !acctEmails.has(S.claimTargetEmail)) {
      S.claimTargetEmail = snap?.current && acctEmails.has(snap.current) ? snap.current : ([...acctEmails][0] || "");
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
    const curPrice = cfg.pricing_mode || S.pricingMode || "auto";
    const curTtl = Number(cfg.cache_ttl_sec || S.cacheTtlSec || 3600);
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
          <span style="font-size:11.5px;color:var(--fg-muted)">缓存对照基准 · 计价与 TTL</span>
          <div class="settings-controls">
            <div class="seg" title="12/01 起 Carbon/Argon 自动切换正式价格，或手动强制对比">
              ${[["auto", "自动定价"], ["promo", "优惠价"], ["standard", "正式价"]].map(([id, lbl]) => `<button type="button" class="${curPrice === id ? "active" : ""}" data-pricing-mode="${id}">${lbl}</button>`).join("")}
            </div>
            <div class="seg" title="缓存判定活跃窗口：5m(仅捕捉短暂抖动) 或 1h(含5m-1h闲置过期告警)">
              ${[[300, "5m严格"], [3600, "1h告警"]].map(([sec, lbl]) => `<button type="button" class="${curTtl === sec ? "active" : ""}" data-cache-ttl="${sec}">${lbl}</button>`).join("")}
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

  const CAUSE_NAMES = {
    model_switch: "模型切换掉缓存",
    idle_ttl_300s: "空闲超 5m 缓存过期",
    boundary_cut: "系统前缀边界重切",
    cold_reload: "历史窗口冷重装",
    cache_evict: "服务端高频驱逐"
  };

  const CAUSE_SHORT = {
    model_switch: "切模型掉缓存",
    idle_ttl_300s: "超5m闲置过期",
    boundary_cut: "前缀边界重切",
    cold_reload: "上下文冷重装",
    cache_evict: "服务端驱逐"
  };

  const CAUSE_MICRO = {
    model_switch: "切模型",
    idle_ttl_300s: "超5m",
    boundary_cut: "重切",
    cold_reload: "冷重装",
    cache_evict: "驱逐"
  };

  function causeLabel(c, shortForm = false) {
    if (shortForm && CAUSE_SHORT[c]) return CAUSE_SHORT[c];
    return CAUSE_NAMES[c] || (c || "缓存健康");
  }

  function causeMicroLabel(c) {
    return CAUSE_MICRO[c] || causeLabel(c, true);
  }

  function causeColor(c) {
    return (c === "idle_ttl_300s" || c === "boundary_cut") ? "var(--warn)" : "var(--danger)";
  }

  function isBucketDivergence(b) {
    if (!b) return false;
    return Number(b.miss_events || 0) > 0
      || Number(b.waste_tokens || 0) >= 10000
      || (Number(b.max_mult || 1) >= 1.8 && Number(b.waste_tokens || 0) >= 15000)
      || (Array.isArray(b.anomalies) && b.anomalies.length > 0);
  }

  function fmtBriefDurSec(sec) {
    const s = Math.max(0, Math.round(Number(sec || 0)));
    if (s >= 3600) {
      const h = Math.floor(s / 3600);
      const m = Math.floor((s % 3600) / 60);
      return `${h}h${m}m`;
    }
    if (s >= 60) return `${Math.floor(s / 60)}m${pad2(s % 60)}s`;
    return `${s}s`;
  }

  function fmtTimeSec(ms) {
    if (!ms) return "—";
    const d = new Date(ms);
    return `${fmtTime(ms)}:${pad2(d.getSeconds())}`;
  }

  function safeConvTitle(cid, title, pmap) {
    const shortId = String(cid || "").slice(0, 6) || "session";
    if (S.privacyMode) return `对话 #${shortId}`;
    return maskText(title || shortId, pmap);
  }

  function safePromptText(txt, pmap) {
    if (S.privacyMode) return "[隐私脱敏模式已开启：Prompt 原文已隐藏]";
    return maskText(txt || "", pmap);
  }

  function fmtAxisTime(ms, rangeKey, granularity = "bucket") {
    const d = new Date(ms);
    if (granularity === "day" || rangeKey === "14d" || rangeKey === "30d") {
      return `${pad2(d.getMonth() + 1)}/${pad2(d.getDate())}`;
    }
    if (rangeKey === "7d") return `${pad2(d.getMonth() + 1)}/${pad2(d.getDate())} ${pad2(d.getHours())}:00`;
    return `${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
  }

  function fmtSlotRange(startMs, endMs, rangeKey, granularity = "bucket") {
    const a = new Date(startMs);
    if (granularity === "day" || rangeKey === "14d" || rangeKey === "30d") {
      return `${a.getFullYear()}-${pad2(a.getMonth() + 1)}-${pad2(a.getDate())}`;
    }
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
    (tl?.accounts_meta || []).forEach((m, idx) => {
      metaByKey.set(m.key, {
        key: m.key,
        spotId: `a${idx}`,
        name: pubName(m.email, m.display_name, pmap),
        color: tlColorVar(m.color_idx, false),
        acctIdx: acctIdxByEmail.has(m.email) ? acctIdxByEmail.get(m.email) : -1,
        isUnattr: false
      });
    });
    metaByKey.set("__unattributed__", {
      key: "__unattributed__",
      spotId: "un",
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
    const metaByKey = buildTlMetaMaps(tl, pmap);
    const hasTheoSeries = tl?.metric === "tokens"
      && tl?.token_unit !== "total"
      && buckets.some((b) => b.theo_cum !== undefined || b.theo_total !== undefined);
    const relayCnt = tl?.scope === "all"
      ? (tl.account_shares || []).filter((s) => !s.is_unattributed && Number(s.value || 0) > 0).length
      : 0;
    const effLeftMode = !hasTheoSeries && S.tlLeftMode === "theo"
      ? (relayCnt >= 2 ? "relay" : "pulse")
      : S.tlLeftMode;

    if (!Number.isInteger(idx) || idx < 0 || idx >= buckets.length || !buckets[idx]) {
      let hint = "悬停曲线查看：实际消耗 (橙虚线) vs 理论应花 (绿虚线) · 重叠交错即完美贴合 · 可切「异常对话」看 Prompt";
      if (tl?.metric === "quota") {
        hint = "悬停曲线查看对应时段额度变化与多号接力交接";
      } else if (effLeftMode === "theo" && S.tlTheoStyle !== "cum") {
        hint = "分段贴合对比：各段独立 0–100% 满高并排对照（点胶囊可看单段绝对刻度大图）· 双虚线交错即贴合";
      } else if (effLeftMode === "relay" && relayCnt >= 2) {
        hint = S.tlRelayStyle === "lanes"
          ? "分泳道视图：各账号独立轨道按时间对齐 · 悬停任意色条或曲线看明细"
          : "阶梯接力视图：按交接先后一层层踩在前一棒高度之上向上累加（互不交叉）· 悬停下方接力棒联动双图 · 可切「泳道」看并行明细";
      }
      return `<span class="tl-hover-hint">${esc(hint)}</span>`;
    }
    const b = buckets[idx];
    const valStr = fmtTlVal(b.total, tl.metric, tl.token_unit);
    const cumStr = fmtTlVal(b.cum, tl.metric, tl.token_unit);
    const rateStr = fmtTlRate(b.rate_per_hour, tl.metric, tl.token_unit);

    let relayTag = "";
    if (tl.scope === "all" && b.by_account && Number(b.total || 0) > 0) {
      const contribs = Object.entries(b.by_account)
        .filter(([, v]) => Number(v || 0) > 0)
        .sort((a, z) => Number(z[1]) - Number(a[1]));
      if (contribs.length) {
        const [domK, domV] = contribs[0];
        const m = metaByKey.get(domK);
        const domName = m ? m.name : domK;
        const domCol = m ? m.color : "var(--accent)";
        const domPct = Math.round((Number(domV) / Math.max(1e-9, Number(b.total))) * 100);
        let legInfo = `${domName} ${fmtTlVal(domV, tl.metric, tl.token_unit)}`;
        if (contribs.length === 2) {
          const [subK, subV] = contribs[1];
          const sm2 = metaByKey.get(subK);
          const subName = sm2 ? sm2.name : subK;
          legInfo = `${domName} ${fmtTlVal(domV, tl.metric, tl.token_unit)} (${domPct}%) / ${subName} ${fmtTlVal(subV, tl.metric, tl.token_unit)}`;
        } else if (contribs.length > 2) {
          legInfo = `${domName} ${fmtTlVal(domV, tl.metric, tl.token_unit)} (${domPct}%) +${contribs.length - 1}号`;
        }
        const cumMap = S.timelineLayout?.cumByOrigIdx?.[idx];
        const acctCum = cumMap && cumMap[domK] !== undefined
          ? ` · 累计 ${fmtTlVal(cumMap[domK], tl.metric, tl.token_unit)}`
          : "";
        relayTag = `<span class="tl-hover-acct"><i class="tl-scope-dot" style="background:${domCol}"></i><strong>${esc(legInfo)}</strong>${esc(acctCum)}</span>`;
      }
    }

    let extra = "";
    let expBtn = "";
    if (tl.metric === "tokens" && b.calls > 0) {
      const segHit = S.timelineLayout?.theoSegByOrigIdx?.[idx];
      if (segHit && segHit.segCount >= 2) {
        const sAct = fmtTlVal(segHit.valAct, tl.metric, tl.token_unit);
        const sTheo = fmtTlVal(segHit.valTheo, tl.metric, tl.token_unit);
        extra += `<span>本段 <strong style="color:var(--warn)">${esc(sAct)}</strong>/<strong style="color:var(--ok)">${esc(sTheo)}</strong> (${segHit.segFitPct ?? 100}%)</span>`;
      }
      if (Number(b.waste_tokens || 0) >= 100 || Number(b.waste_usd || 0) >= 0.01) {
        const theoDisp = fmtTlVal(b.theo_total ?? b.total, tl.metric, tl.token_unit);
        const wTok = b.waste_tokens > 0 ? `+${fmtTokens(b.waste_tokens)}` : "";
        const wUsd = b.waste_usd > 0 ? ` (${fmtUsd(b.waste_usd)})` : "";
        const cParts = bucketIsSwitchDominant(b)
          ? "换号重装"
          : (Array.isArray(b.causes) && b.causes.length
              ? b.causes.slice(0, 2).map((c) => `${causeLabel(c.cause, true)}${b.causes.length > 1 ? ` ${Math.round(c.pct)}%` : ""}`).join(" + ")
              : (b.top_cause ? causeLabel(b.top_cause, true) : ""));
        const cTag = cParts ? ` · ${cParts}` : "";
        const canExp = isBucketDivergence(b);
        const isOpen = S.tlSelectedAnomalyIdx === idx && !S.tlAnomalyShowAll;
        expBtn = canExp
          ? `<button type="button" class="tl-hover-detail-btn ${isOpen ? "active" : ""}" data-tl-anom="${idx}">${isOpen ? "收起详情 ▴" : "查看原因 ▾"}</button>`
          : "";
        extra += `<span>理论 <strong class="kpi-theo">${esc(theoDisp)}</strong> · 浪费 <strong class="kpi-waste">${esc((wTok + wUsd) || "0")}</strong>${esc(cTag)}</span>`;
      } else {
        extra += `<span>${b.calls}次 · Cache ${fmtTokens(b.cache)}</span>`;
      }
    }
    if (S.tlRightMode === "wl" || tl.metric === "quota") {
      const wlHits = lookupBucketQuotaMap(tl, idx);
      if (wlHits.length) {
        const wlText = wlHits.slice(0, 2).map((w) => {
          const m = metaByKey.get(w.key);
          return `${m ? m.name : "账号"} ${w.pct}%`;
        }).join(" · ");
        extra += `<span>5h <strong>${esc(wlText)}</strong></span>`;
      }
    }

    return `
      <span class="tl-hover-time">${esc(fmtSlotRange(b.start_ms, b.end_ms, tl.range_key, tl.granularity))}</span>
      <div class="tl-hover-metrics">
        ${relayTag}
        <span>实际 <strong>${esc(valStr)}</strong></span>
        <span>累计 <strong>${esc(cumStr)}</strong></span>
        <span>速率 <strong>${esc(rateStr)}</strong></span>
        ${extra}
      </div>
      ${expBtn}`;
  }

  function sessionGapThreshold(tl) {
    if (tl?.granularity === "day") return 1;
    if (tl?.range_key === "1h") return 4;
    if (tl?.range_key === "6h") return 3;
    return 2;
  }

  function buildTheoTaskSegments(curveNodes, tl) {
    const M = curveNodes.length;
    const gapThresh = sessionGapThreshold(tl);
    const segs = [];
    let cur = null;
    let lastActK = -1;

    for (let k = 0; k < M; k += 1) {
      const n = curveNodes[k];
      const tot = Number(n.b.total || 0);
      const prevCum = k > 0 ? Number(curveNodes[k - 1].b.cum || 0) : 0;
      if (!(tot > 0 || Number(n.b.cum || 0) > prevCum)) continue;

      const gapBuckets = lastActK >= 0 ? Math.max(0, (n.origIdx - curveNodes[lastActK].origIdx) - 1) : 0;
      if (!cur || gapBuckets >= gapThresh) {
        if (cur) segs.push(cur);
        const prevAct = k > 0 && Number(curveNodes[k - 1].b.total || 0) > 0;
        const anchorK = k > 0 && !prevAct ? k - 1 : k;
        const floorAct = k > 0 ? Number(curveNodes[k - 1].b.cum || 0) : 0;
        const floorTheo = k > 0 ? Number(curveNodes[k - 1].b.theo_cum ?? curveNodes[k - 1].b.cum ?? 0) : 0;
        cur = {
          segIdx: segs.length,
          anchorK,
          actStartK: k,
          actEndK: k,
          floorAct,
          floorTheo,
          points: [],
          maxVal: 0,
          actTotal: 0,
          theoTotal: 0,
          wasteTotal: 0,
          fitPct: 100
        };
      } else {
        cur.actEndK = k;
      }
      lastActK = k;
    }
    if (cur) segs.push(cur);

    const segActTotals = segs.map((sg) => Math.max(0, Number(curveNodes[sg.actEndK]?.b.cum || 0) - sg.floorAct));
    const maxSegAll = Math.max(0, ...segActTotals);
    const filteredSegs = segs.filter((sg, i) => segs.length <= 1 || (sg.actEndK - sg.actStartK) >= 1 || segActTotals[i] >= maxSegAll * 0.015);
    const useSegs = filteredSegs.length ? filteredSegs : segs;

    const byOrigIdx = {};
    useSegs.forEach((sg, idx) => {
      sg.segIdx = idx;
      sg.startMs = curveNodes[sg.actStartK]?.b.start_ms || 0;
      sg.endMs = curveNodes[sg.actEndK]?.b.end_ms || sg.startMs;
      for (let k = sg.anchorK; k <= sg.actEndK; k += 1) {
        const n = curveNodes[k];
        const isZeroAnchor = k === sg.anchorK && sg.anchorK < sg.actStartK;
        const valAct = isZeroAnchor ? 0 : Math.max(0, Number(n.b.cum || 0) - sg.floorAct);
        const valTheo = isZeroAnchor ? 0 : Math.max(0, Number(n.b.theo_cum ?? n.b.cum ?? 0) - sg.floorTheo);
        sg.points.push({ k, origIdx: n.origIdx, cx: n.cx, valAct, valTheo });
        sg.maxVal = Math.max(sg.maxVal, valAct, valTheo);
        if (!isZeroAnchor) {
          byOrigIdx[n.origIdx] = {
            segIdx: idx,
            segCount: useSegs.length,
            valAct,
            valTheo
          };
        }
      }
      const lastP = sg.points[sg.points.length - 1];
      sg.actTotal = lastP ? lastP.valAct : 0;
      sg.theoTotal = lastP ? lastP.valTheo : 0;
      sg.wasteTotal = Math.max(0, sg.actTotal - sg.theoTotal);
      sg.fitPct = sg.actTotal > 0 ? Math.max(0, Math.min(100, Math.round((sg.theoTotal / sg.actTotal) * 100))) : 100;
      for (let k = sg.actStartK; k <= sg.actEndK; k += 1) {
        const ent = byOrigIdx[curveNodes[k].origIdx];
        if (ent) ent.segFitPct = sg.fitPct;
      }
    });

    return { segs: useSegs, byOrigIdx };
  }

  function assignCurveXCoords(curveNodes, pL, plotW, outKey = "cx") {
    const M = curveNodes.length;
    if (!M) return;
    if (M === 1) {
      curveNodes[0][outKey] = pL + plotW / 2;
      return;
    }
    const maxActTot = Math.max(0, ...curveNodes.map((n) => Number(n.b.total || 0)));
    const isSkipAt = (idx) => idx >= 1 && idx < M && (curveNodes[idx].origIdx - curveNodes[idx - 1].origIdx > 2);
    const fixedFlags = new Array(M - 1).fill(false);
    const weights = new Array(M - 1).fill(0);
    let skipCount = 0;

    for (let i = 1; i < M; i += 1) {
      if (isSkipAt(i)) {
        skipCount += 1;
        fixedFlags[i - 1] = true;
        continue;
      }
      const prev = curveNodes[i - 1];
      const cur = curveNodes[i];
      const curTot = Number(cur.b.total || 0);
      const prevTot = Number(prev.b.total || 0);
      const nextIsSkip = isSkipAt(i + 1);
      const prevWasSkip = isSkipAt(i - 1);
      const nextDropsToSkip = i + 2 < M && Number(curveNodes[i + 1].b.total || 0) <= 0 && isSkipAt(i + 2);

      if (curTot <= 0 && nextIsSkip && prevTot > 0) {
        weights[i - 1] = 0.22;
      } else if (curTot > 0 && curTot < maxActTot * 0.02 && prevWasSkip && (nextIsSkip || nextDropsToSkip)) {
        weights[i - 1] = 0.35;
      } else {
        weights[i - 1] = 1.0;
      }
    }

    const totalWeight = weights.reduce((a, b) => a + b, 0);
    const seamPx = skipCount > 0 ? Math.min(8, Math.max(4, (plotW * 0.14) / skipCount)) : 0;
    const flexW = Math.max(1, plotW - seamPx * skipCount);
    const unitPx = totalWeight > 0 ? flexW / totalWeight : flexW / (M - 1);

    let x = pL;
    curveNodes[0][outKey] = x;
    for (let i = 1; i < M; i += 1) {
      x += fixedFlags[i - 1] ? seamPx : (totalWeight > 0 ? weights[i - 1] * unitPx : unitPx);
      curveNodes[i][outKey] = x;
    }
    curveNodes[M - 1][outKey] = pL + plotW;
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
        if (rStart === 0 && len >= 4) {
          // Drop extended leading dead hours before first real activity so X-axis begins where work starts
          pts.push({ b: buckets[rEnd], origIdx: rEnd });
        } else {
          // Keep only boundary zero anchors so internal idle runs compress naturally along an unbroken X-axis
          pts.push({ b: buckets[rStart], origIdx: rStart });
          pts.push({ b: buckets[rEnd], origIdx: rEnd });
        }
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

  function buildDualGapAreaPath(upperPts, lowerPts, minY, maxY) {
    if (upperPts.length < 2 || lowerPts.length !== upperPts.length) return "";
    const uSegs = monotoneCubicSegments(upperPts, minY, maxY);
    const lSegs = monotoneCubicSegments(lowerPts, minY, maxY);
    const uCmds = uSegs.map((s) => `C ${s.c1x.toFixed(1)},${s.c1y.toFixed(1)} ${s.c2x.toFixed(1)},${s.c2y.toFixed(1)} ${s.x.toFixed(1)},${s.y.toFixed(1)}`);
    const lRevCmds = [];
    for (let i = lSegs.length - 1; i >= 0; i -= 1) {
      const s = lSegs[i];
      const prev = lowerPts[i];
      lRevCmds.push(`C ${s.c2x.toFixed(1)},${s.c2y.toFixed(1)} ${s.c1x.toFixed(1)},${s.c1y.toFixed(1)} ${prev.x.toFixed(1)},${prev.y.toFixed(1)}`);
    }
    const lastLow = lowerPts[lowerPts.length - 1];
    return `M ${upperPts[0].x.toFixed(1)},${upperPts[0].y.toFixed(1)} ${uCmds.join(" ")} L ${lastLow.x.toFixed(1)},${lastLow.y.toFixed(1)} ${lRevCmds.join(" ")} Z`;
  }

  function buildHorizontalHueStops(curveNodes, pL, plotW, defaultCol, relaySpans = null, xKey = "cx") {
    if (!curveNodes.length) return `<stop offset="0%" stop-color="${defaultCol}"/>`;
    if (relaySpans && relaySpans.length && plotW > 0) {
      const clamp01 = (v) => Math.max(0, Math.min(1, v));
      const stops = [];
      relaySpans.forEach((sp, idx) => {
        const o0 = clamp01((slicePointX(curveNodes, sp.startK, sp.startFrac, pL, xKey) - pL) / plotW);
        const o1 = clamp01((slicePointX(curveNodes, sp.endK, sp.endFrac, pL, xKey) - pL) / plotW);
        if (!stops.length) {
          stops.push({ off: 0, col: sp.col });
        } else {
          const prev = stops[stops.length - 1];
          if (prev.col !== sp.col) {
            if (o0 > prev.off + 0.002) stops.push({ off: o0, col: prev.col });
            stops.push({ off: Math.min(1, o0 + 0.002), col: sp.col });
          }
        }
        if (idx === relaySpans.length - 1) {
          if (o1 > stops[stops.length - 1].off + 0.002) stops.push({ off: o1, col: sp.col });
          if (stops[stops.length - 1].off < 1) stops.push({ off: 1, col: sp.col });
        } else {
          stops.push({ off: Math.max(stops[stops.length - 1].off, o1), col: sp.col });
        }
      });
      return stops.map((s) => `<stop offset="${(s.off * 100).toFixed(1)}%" stop-color="${s.col}"/>`).join("");
    }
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

  function compactRelayName(name, maxLen = 7) {
    const s = String(name || "").trim();
    if (s.length <= maxLen) return s;
    return s.slice(0, Math.max(2, maxLen - 1)) + "…";
  }

  function relaxVerticalLabels(items, minGap, minY, maxY) {
    if (!items.length) return [];
    const list = items.map((it) => ({ ...it, ry: Math.max(minY, Math.min(maxY, it.idealY)) }));
    list.sort((a, b) => a.ry - b.ry);
    for (let i = 1; i < list.length; i += 1) {
      if (list[i].ry < list[i - 1].ry + minGap) {
        list[i].ry = list[i - 1].ry + minGap;
      }
    }
    const overflow = list[list.length - 1].ry - maxY;
    if (overflow > 0) {
      list[list.length - 1].ry = maxY;
      for (let i = list.length - 2; i >= 0; i -= 1) {
        list[i].ry = Math.max(minY, Math.min(list[i].ry, list[i + 1].ry - minGap));
      }
    }
    return list;
  }

  function slicePointX(curveNodes, k, frac, pL, xKey = "cx") {
    if (!curveNodes.length) return pL;
    const f = Math.max(0, Math.min(1, Number(frac ?? 1)));
    const idx = Math.max(0, Math.min(curveNodes.length - 1, k));
    const xB = curveNodes[idx][xKey];
    const xA = idx === 0 ? pL : curveNodes[idx - 1][xKey];
    if (f <= 0) return xA;
    if (f >= 1) return xB;
    return xA + f * (xB - xA);
  }

  function orderBucketContribs(entries, prevTailKey, nextHeadKey) {
    const sorted = [...entries].sort((a, b) => Number(b[1]) - Number(a[1]) || String(a[0]).localeCompare(String(b[0])));
    if (sorted.length <= 1) return sorted;
    let first = null;
    let last = null;
    const used = new Set();
    if (prevTailKey) {
      const hit = sorted.find(([k]) => k === prevTailKey);
      if (hit) {
        first = hit;
        used.add(prevTailKey);
      }
    }
    if (nextHeadKey && !used.has(nextHeadKey)) {
      const hit = sorted.find(([k]) => k === nextHeadKey);
      if (hit) {
        last = hit;
        used.add(nextHeadKey);
      }
    }
    const rest = sorted.filter(([k]) => !used.has(k));
    const out = [];
    if (first) out.push(first);
    out.push(...rest);
    if (last) out.push(last);
    return out;
  }

  function buildRelayChronology(relayAccts, buckets, curveNodes, metaByKey) {
    const M = curveNodes.length;
    const nextDomFrom = new Array(M).fill("");
    let futureDom = "";
    for (let k = M - 1; k >= 0; k -= 1) {
      nextDomFrom[k] = futureDom;
      const n = curveNodes[k];
      if (n.hasAct) {
        if (n.b.dominant_key) {
          futureDom = n.b.dominant_key;
        } else if (n.b.by_account) {
          const top = Object.entries(n.b.by_account).filter(([, v]) => Number(v || 0) > 0).sort((a, b) => Number(b[1]) - Number(a[1]))[0];
          if (top) futureDom = top[0];
        }
      }
    }

    const slices = [];
    let prevTailKey = "";
    let curCum = 0;

    for (let k = 0; k < M; k += 1) {
      const n = curveNodes[k];
      const b = n.b;
      const prevCum = k === 0 ? 0 : Number(curveNodes[k - 1].b.cum || 0);
      const endCum = Number(b.cum || prevCum);
      const dCum = Math.max(0, endCum - prevCum);
      const rawTot = Number(b.total || 0);

      if (rawTot <= 0 && dCum <= 0) {
        slices.push({
          isIdle: true,
          legKey: "__idle__",
          spotId: "",
          col: "var(--border-strong)",
          name: "停歇",
          k,
          origIdx: n.origIdx,
          frac0: 0,
          frac1: 1,
          floorVal: curCum,
          ceilVal: curCum,
          spent: 0,
          startMs: b.start_ms,
          endMs: b.end_ms
        });
        continue;
      }

      let contribs = Object.entries(b.by_account || {}).filter(([, v]) => Number(v || 0) > 0);
      if (!contribs.length) {
        const fbKey = b.dominant_key || "__unattributed__";
        contribs = [[fbKey, Math.max(rawTot, dCum)]];
      }
      const ordered = orderBucketContribs(contribs, prevTailKey, nextDomFrom[k]);
      const denom = ordered.reduce((acc, [, v]) => acc + Number(v || 0), 0);
      const bucketSpend = dCum > 0 ? dCum : denom;
      let rawCursor = 0;
      let cumCursor = prevCum;
      const spanMs = Math.max(0, Number(b.end_ms || 0) - Number(b.start_ms || 0));

      ordered.forEach(([acctKey, rawVal], si) => {
        const frac0 = denom > 0 ? rawCursor / denom : (si / ordered.length);
        rawCursor += Number(rawVal || 0);
        const frac1 = si === ordered.length - 1 ? 1 : (denom > 0 ? rawCursor / denom : ((si + 1) / ordered.length));
        const subCumEnd = si === ordered.length - 1 ? endCum : (prevCum + bucketSpend * frac1);
        const subSpent = Math.max(0, subCumEnd - cumCursor);
        const m = metaByKey.get(acctKey);
        slices.push({
          isIdle: false,
          legKey: acctKey,
          spotId: m ? m.spotId : "un",
          col: m ? m.color : tlColorVar(-1, true),
          name: m ? m.name : "未归属",
          k,
          origIdx: n.origIdx,
          frac0,
          frac1,
          floorVal: cumCursor,
          ceilVal: Math.max(cumCursor, subCumEnd),
          spent: subSpent,
          startMs: Math.round(Number(b.start_ms || 0) + frac0 * spanMs),
          endMs: Math.round(Number(b.start_ms || 0) + frac1 * spanMs)
        });
        cumCursor = Math.max(cumCursor, subCumEnd);
        curCum = cumCursor;
      });
      prevTailKey = ordered[ordered.length - 1][0];
    }

    // Group contiguous sub-slices into non-overlapping relay legs (idle rests vs active account legs)
    const rawLegs = [];
    let curLeg = null;
    for (const sl of slices) {
      if (curLeg && curLeg.legKey === sl.legKey) {
        curLeg.slices.push(sl);
        curLeg.endK = sl.k;
        curLeg.endFrac = sl.frac1;
        curLeg.endMs = Math.max(curLeg.endMs, sl.endMs);
        curLeg.ceilVal = Math.max(curLeg.ceilVal, sl.ceilVal);
        curLeg.spent = Math.max(0, curLeg.ceilVal - curLeg.floorVal);
      } else {
        if (curLeg) rawLegs.push(curLeg);
        curLeg = {
          legIdx: rawLegs.length,
          legKey: sl.legKey,
          isIdle: sl.isIdle,
          spotId: sl.spotId,
          col: sl.col,
          name: sl.name,
          startK: sl.k,
          startFrac: sl.frac0,
          endK: sl.k,
          endFrac: sl.frac1,
          startMs: sl.startMs,
          endMs: sl.endMs,
          floorVal: sl.floorVal,
          ceilVal: sl.ceilVal,
          spent: sl.spent,
          slices: [sl]
        };
      }
    }
    if (curLeg) rawLegs.push(curLeg);

    // Bridge brief 1-2 tick idle pauses ONLY between two legs of the exact same account (never merge distinct accounts)
    const legs = [];
    for (let i = 0; i < rawLegs.length; i += 1) {
      const seg = rawLegs[i];
      if (seg.isIdle && legs.length && i + 1 < rawLegs.length) {
        const prev = legs[legs.length - 1];
        const next = rawLegs[i + 1];
        const rawIdleBuckets = Math.max(0, (curveNodes[next.startK]?.origIdx ?? 0) - (curveNodes[prev.endK]?.origIdx ?? 0) - 1);
        if (!prev.isIdle && !next.isIdle && prev.spotId === next.spotId && rawIdleBuckets <= 2) {
          prev.slices.push(...seg.slices, ...next.slices);
          prev.endK = next.endK;
          prev.endFrac = next.endFrac;
          prev.endMs = next.endMs;
          prev.ceilVal = Math.max(prev.ceilVal, next.ceilVal);
          prev.spent = Math.max(0, prev.ceilVal - prev.floorVal);
          i += 1;
          continue;
        }
      }
      seg.legIdx = legs.length;
      legs.push(seg);
    }

    const activeLegs = legs.filter((l) => !l.isIdle && l.spent > 0);
    activeLegs.forEach((l, ordIdx) => {
      l.ordIdx = ordIdx;
    });

    const batonSpans = activeLegs.map((l) => ({
      key: l.legKey,
      spotId: l.spotId,
      col: l.col,
      name: l.name,
      startK: l.startK,
      startFrac: l.startFrac,
      endK: l.endK,
      endFrac: l.endFrac
    }));

    const handoffs = [];
    for (let i = 1; i < activeLegs.length; i += 1) {
      const prev = activeLegs[i - 1];
      const cur = activeLegs[i];
      if (cur.spotId !== prev.spotId) {
        handoffs.push({
          k: cur.startK,
          frac: cur.startFrac,
          origIdx: curveNodes[cur.startK]?.origIdx ?? 0,
          floorVal: cur.floorVal,
          fromKey: prev.legKey,
          toKey: cur.legKey,
          toSpotId: cur.spotId,
          toCol: cur.col,
          toName: cur.name,
          node: curveNodes[cur.startK]
        });
      }
    }

    return { batonSpans, handoffs, legs, activeLegs, slices };
  }

  function renderSubpathFromSegments(pts, segs, s0, s1) {
    if (s0 < 0 || s1 >= segs.length || s0 > s1) return "";
    const cmds = [];
    for (let i = s0; i <= s1; i += 1) {
      const s = segs[i];
      cmds.push(`C ${s.c1x.toFixed(1)},${s.c1y.toFixed(1)} ${s.c2x.toFixed(1)},${s.c2y.toFixed(1)} ${s.x.toFixed(1)},${s.y.toFixed(1)}`);
    }
    return `M ${pts[s0].x.toFixed(1)},${pts[s0].y.toFixed(1)} ${cmds.join(" ")}`;
  }

  function renderSubareaFromSegments(pts, segs, s0, s1, baseY) {
    if (s0 < 0 || s1 >= segs.length || s0 > s1) return "";
    const cmds = [];
    for (let i = s0; i <= s1; i += 1) {
      const s = segs[i];
      cmds.push(`C ${s.c1x.toFixed(1)},${s.c1y.toFixed(1)} ${s.c2x.toFixed(1)},${s.c2y.toFixed(1)} ${s.x.toFixed(1)},${s.y.toFixed(1)}`);
    }
    const endX = pts[s1 + 1].x.toFixed(1);
    return `M ${pts[s0].x.toFixed(1)},${baseY.toFixed(1)} L ${pts[s0].x.toFixed(1)},${pts[s0].y.toFixed(1)} ${cmds.join(" ")} L ${endX},${baseY.toFixed(1)} Z`;
  }

  function renderBatonStripHtml(curveNodes, batonSpans, handoffs, pL, pR, W, xKey = "cx", minY = 5) {
    if (!batonSpans.length || !curveNodes.length) return "";
    const rightX = W - pR;
    const plotW = Math.max(1, rightX - pL);
    const rail = `<rect x="${pL}" y="${minY}" width="${plotW}" height="4" rx="2" class="tl-baton-rail"/>`;
    const segs = batonSpans.map((sp) => {
      const x0Raw = slicePointX(curveNodes, sp.startK, sp.startFrac, pL, xKey);
      const x1Raw = slicePointX(curveNodes, sp.endK, sp.endFrac, pL, xKey);
      const x0 = Math.max(pL, x0Raw);
      const x1 = Math.min(rightX, Math.max(x0 + 3, x1Raw));
      return `<rect x="${x0.toFixed(1)}" y="${minY}" width="${(x1 - x0).toFixed(1)}" height="4" rx="1.8" fill="${sp.col}" class="tl-baton-seg" data-relay-acct="${esc(sp.spotId)}"/>`;
    }).join("");
    let lastX = -1e9;
    const cuts = handoffs.filter((h) => {
      const x = slicePointX(curveNodes, h.k, h.frac, pL, xKey);
      if (x - lastX < 14) return false;
      lastX = x;
      return true;
    }).map((h) => {
      const x = slicePointX(curveNodes, h.k, h.frac, pL, xKey).toFixed(1);
      return `<circle cx="${x}" cy="${minY + 2}" r="2.2" fill="${h.toCol}" stroke="var(--surface)" stroke-width="0.9" class="tl-baton-pin"/>`;
    }).join("");
    return `${rail}${segs}${cuts}`;
  }

  function buildXAxisMarkup(curveNodes, tl, pL, pR, W, H, baseY, xKey = "cx") {
    const M = curveNodes.length;
    const candK = new Set();
    const skipPairs = [];
    if (M >= 1) {
      candK.add(0);
      candK.add(M - 1);
      for (let k = 0; k < M - 1; k += 1) {
        if (curveNodes[k + 1].origIdx - curveNodes[k].origIdx > 2) {
          candK.add(k);
          candK.add(k + 1);
          skipPairs.push([curveNodes[k][xKey], curveNodes[k + 1][xKey]]);
        }
      }
      const desired = Math.min(6, M);
      for (let d = 1; d < desired - 1; d += 1) {
        candK.add(Math.round((d / (desired - 1)) * (M - 1)));
      }
    }
    const minLabelGap = (tl.granularity === "day" || tl.range_key === "14d" || tl.range_key === "30d")
      ? 48
      : (tl.range_key === "7d" ? 76 : 54);
    const sortedK = [...candK].sort((a, b) => a - b);
    const xTicks = [];
    sortedK.forEach((k) => {
      const node = curveNodes[k];
      const isFirst = k === 0;
      const isLast = k === M - 1;
      const anchor = isFirst ? "start" : isLast ? "end" : "middle";
      const tickX = node[xKey];
      const textX = isFirst ? pL : isLast ? (W - pR) : tickX;
      if (xTicks.length && !isLast && (textX - xTicks[xTicks.length - 1].textX) < minLabelGap) {
        // When a skip-end sits right next to tick 0 (leading idle jump), prefer showing where work actually began
        if (xTicks.length === 1 && xTicks[0].isFirst && k === 1 && curveNodes[1].origIdx - curveNodes[0].origIdx > 2) {
          xTicks[0].label = fmtAxisTime(node.b.start_ms, tl.range_key, tl.granularity);
        }
        return;
      }
      if (isLast && xTicks.length && (textX - xTicks[xTicks.length - 1].textX) < minLabelGap * 0.85) {
        if (!xTicks[xTicks.length - 1].isFirst) xTicks.pop();
      }
      xTicks.push({ tickX, textX, anchor, label: fmtAxisTime(node.b.start_ms, tl.range_key, tl.granularity), isFirst });
    });
    let lastSkipX = -1e9;
    const skipMarks = skipPairs.filter(([x0, x1]) => {
      const mx = (x0 + x1) / 2;
      if (mx - lastSkipX < 22 || x1 - x0 < 3.5) return false;
      lastSkipX = mx;
      return true;
    }).slice(0, 4).map(([x0, x1]) => {
      const mx = ((x0 + x1) / 2);
      return `<line x1="${x0.toFixed(1)}" y1="${baseY.toFixed(1)}" x2="${x1.toFixed(1)}" y2="${baseY.toFixed(1)}" class="tl-axis-skip"/><text x="${mx.toFixed(1)}" y="${(baseY + 2).toFixed(1)}" text-anchor="middle" class="tl-axis-skip-slash">//</text>`;
    }).join("");
    return `<line x1="${pL}" y1="${baseY.toFixed(1)}" x2="${W - pR}" y2="${baseY.toFixed(1)}" class="tl-axis-line"/>${skipMarks}`
      + xTicks.map((t) => (
        `<line x1="${t.tickX.toFixed(1)}" y1="${baseY.toFixed(1)}" x2="${t.tickX.toFixed(1)}" y2="${(baseY + 3.5).toFixed(1)}" class="tl-axis-tick"/>
         <text x="${t.textX.toFixed(1)}" y="${H - 5}" text-anchor="${t.anchor}" class="tl-axis-txt">${esc(t.label)}</text>`
      )).join("");
  }

  function compactModelShort(m) {
    const s = String(m || "").trim();
    return s.replace(/^(?:gemini-[0-9.]+-|claude-|orchestrator-)/i, "") || s;
  }

  function bucketIsSwitchDominant(b) {
    const evs = Array.isArray(b?.anomalies) ? b.anomalies : [];
    if (!evs.length) return false;
    const swWaste = evs.filter((e) => e.switch_from && e.switch_to).reduce((acc, e) => acc + Number(e.waste_tokens || 0), 0);
    const totW = Math.max(1, Number(b?.waste_tokens || evs.reduce((acc, e) => acc + Number(e.waste_tokens || 0), 0)));
    return swWaste > 0 && swWaste >= totW * 0.4;
  }

  function bucketMicroCauseLabel(b) {
    if (bucketIsSwitchDominant(b)) return "换号";
    const causeKey = b?.top_cause || b?.causes?.[0]?.cause || "";
    return causeKey ? causeMicroLabel(causeKey) : "";
  }

  function eventReasonBadge(ev, metaByKey) {
    const dur = Number(ev.dt_sec || 0) > 0 ? ` · ${fmtBriefDurSec(ev.dt_sec)}` : "";
    if (ev.switch_from && ev.switch_to) {
      if (!S.privacyMode) {
        const n0 = metaByKey.get(ev.switch_from)?.name;
        const n1 = metaByKey.get(ev.switch_to)?.name;
        if (n0 && n1) return `换号 ${compactRelayName(n0, 6)}→${compactRelayName(n1, 6)}${dur}`;
      }
      return `换号重装${dur}`;
    }
    if (ev.cause === "idle_ttl_300s") return `超5m过期${dur}`;
    if (ev.cause === "model_switch") {
      if (ev.prev_model && ev.model && ev.prev_model !== ev.model) {
        return `切模型 ${compactModelShort(ev.prev_model)}→${compactModelShort(ev.model)}${dur}`;
      }
      return `切模型${dur}`;
    }
    if (ev.cause === "cold_reload") return `冷重装${dur}`;
    if (ev.cause === "boundary_cut") return `前缀重切${dur}`;
    return `服务端驱逐${dur}`;
  }

  function renderChartAnomalyMarks(marks, tl, baseY, pTop, pL, pR, W, selectedIdx) {
    if (!marks || !marks.length) return "";
    const sortedForLabels = [...marks].sort((a, z) => (
      Number(z.b.waste_tokens || z.b.waste || 0) - Number(a.b.waste_tokens || a.b.waste || 0)
    ));
    const placedLabels = [];
    const labelMap = new Map();
    for (const m of sortedForLabels) {
      if (placedLabels.length >= 5) break;
      const lx = Math.max(pL + 28, Math.min(W - pR - 28, m.x));
      if (placedLabels.some((px) => Math.abs(px - lx) < 52)) continue;
      placedLabels.push(lx);
      const micro = bucketMicroCauseLabel(m.b);
      const wVal = Number(m.b.waste || m.b.waste_tokens || 0);
      const wTxt = fmtTlVal(wVal, tl.metric, tl.token_unit);
      const lbl = micro ? `${micro} +${wTxt}` : `+${wTxt}`;
      const ly = Math.max(pTop + 10, Math.min(baseY - 12, m.y - 10));
      labelMap.set(m.origIdx, { lx, ly, lbl });
    }

    return marks.map((m) => {
      const causeKey = m.b.top_cause || m.b.causes?.[0]?.cause || "";
      const col = causeColor(causeKey);
      const isSel = Number(selectedIdx) === Number(m.origIdx);
      const xS = m.x.toFixed(1);
      const yS = m.y.toFixed(1);
      const lblInfo = labelMap.get(m.origIdx);
      const lblHtml = lblInfo
        ? `<text x="${lblInfo.lx.toFixed(1)}" y="${lblInfo.ly.toFixed(1)}" text-anchor="middle" class="tl-anom-tag ${isSel ? "is-on" : ""}" style="fill:${col}">${esc(lblInfo.lbl)}</text>`
        : "";
      return `<g class="tl-anom-mark ${isSel ? "is-on" : ""}" data-tl-idx="${m.origIdx}" data-tl-anom="${m.origIdx}">
        <line x1="${xS}" y1="${yS}" x2="${xS}" y2="${baseY.toFixed(1)}" class="tl-anom-stem" style="stroke:${col}"/>
        <circle cx="${xS}" cy="${yS}" r="${isSel ? 6.2 : 4.6}" class="tl-anom-ring" style="stroke:${col}"/>
        <circle cx="${xS}" cy="${yS}" r="${isSel ? 3.0 : 2.3}" fill="${col}" stroke="var(--surface)" stroke-width="1.1"/>
        ${lblHtml}
      </g>`;
    }).join("");
  }

  function renderDivergenceSectionHtml(anomNodes, tl, metaByKey, pmap) {
    if (!anomNodes.length || tl.metric !== "tokens") return "";
    const selectedIdx = S.tlSelectedAnomalyIdx;
    const hasSelected = anomNodes.some((n) => n.origIdx === selectedIdx);
    const showAll = Boolean(S.tlAnomalyShowAll);
    const expandedNodes = showAll
      ? anomNodes
      : (hasSelected ? anomNodes.filter((n) => n.origIdx === selectedIdx) : []);

    const chipsHtml = anomNodes.slice(0, 10).map((n) => {
      const b = n.b;
      const causeKey = b.top_cause || b.causes?.[0]?.cause || "";
      const col = causeColor(causeKey);
      const isOn = !showAll && selectedIdx === n.origIdx;
      const tLbl = fmtAxisTime(b.start_ms, tl.range_key, tl.granularity);
      const wVal = Number(b.waste || b.waste_tokens || 0);
      return `<button type="button" class="tl-anom-chip ${isOn ? "is-on" : ""}" data-tl-anom="${n.origIdx}" style="--ac:${col}" title="点击展开详细原因">
        <span class="tl-anom-dot" style="background:${col}"></span>
        <span>${esc(tLbl)}</span>
        <span>${esc(bucketMicroCauseLabel(b))}</span>
        <strong>+${esc(fmtTlVal(wVal, tl.metric, tl.token_unit))}</strong>
      </button>`;
    }).join("");

    const allBtn = `<button type="button" class="tl-mini-pill ${showAll ? "active" : ""}" data-tl-anom-all="1">${showAll ? "收起全部" : `展开全部 (${anomNodes.length})`}</button>`;
    const barHtml = `
      <div class="tl-anom-bar">
        <span class="tl-seq-lbl">偏离标记 (${anomNodes.length})</span>
        <div class="tl-seq-track">${chipsHtml}</div>
        ${allBtn}
      </div>`;

    if (!expandedNodes.length) return barHtml;

    const cardsHtml = expandedNodes.map((n) => {
      const b = n.b;
      const slotStr = fmtSlotRange(b.start_ms, b.end_ms, tl.range_key, tl.granularity);
      const wTokStr = fmtTokens(b.waste_tokens || 0);
      const wUsdStr = Number(b.waste_usd || 0) > 0 ? ` (+${fmtUsd(b.waste_usd)})` : "";
      const causesList = Array.isArray(b.causes) && b.causes.length
        ? b.causes
        : (b.top_cause ? [{ cause: b.top_cause, waste_tokens: b.waste_tokens || 0, pct: 100 }] : []);
      const causeChips = causesList.slice(0, 3).map((c) => (
        `<span class="tl-anom-cause-pill" style="--ac:${causeColor(c.cause)}">${esc(causeMicroLabel(c.cause))} ${Math.round(Number(c.pct || 0))}%</span>`
      )).join("");

      const notesHtml = Array.isArray(b.diag_notes) && b.diag_notes.length
        ? `<div class="tl-anom-note-line">${esc(b.diag_notes[0])}</div>`
        : "";

      const events = Array.isArray(b.anomalies) ? b.anomalies : [];
      const eventsHtml = events.length
        ? events.map((ev) => {
            const evTitle = safeConvTitle(ev.cid, ev.title, pmap);
            const fullPrompt = ev.prompt ? safePromptText(ev.prompt, pmap) : "";
            const clipPrompt = fullPrompt.length > 76 ? `${fullPrompt.slice(0, 75).trimEnd()}…` : fullPrompt;
            const evCol = causeColor(ev.cause);
            const reasonTxt = eventReasonBadge(ev, metaByKey);
            const ctxFlow = `${fmtTokens(ev.prev_ctx)}→${fmtTokens(ev.in_t)}${Number(ev.ca_t || 0) === 0 ? " (ca=0)" : ` (ca=${fmtTokens(ev.ca_t)})`}`;
            const promptTip = !S.privacyMode && fullPrompt ? `data-tip="${esc(fullPrompt)}"` : "";
            return `
              <div class="tl-anom-ev">
                <div class="tl-anom-ev-top">
                  <div class="tl-anom-ev-l">
                    <span class="tl-anom-dot" style="background:${evCol}"></span>
                    <span class="tl-anom-ev-title">${esc(evTitle)}</span>
                  </div>
                  <div class="tl-anom-ev-r">
                    <span class="daily-mod-chip" style="color:${evCol};border-color:color-mix(in srgb,${evCol} 36%,var(--border))">${esc(reasonTxt)}</span>
                    <span class="daily-waste-tag">+${esc(fmtTokens(ev.waste_tokens))} (${esc(fmtUsd(ev.waste_usd))})</span>
                    <button type="button" class="tl-mini-pill" data-jump-gaps-scope="${esc(tl.scope)}" data-jump-gaps-cause="${esc(ev.cause)}" data-jump-gaps-cid="${esc(ev.cid)}">取证 →</button>
                  </div>
                </div>
                <div class="tl-anom-ev-sub">
                  <span class="tl-anom-ev-ts">${esc(fmtTimeSec(ev.ts_ms))} · ${esc(ctxFlow)}</span>
                  ${clipPrompt ? `<span class="tl-anom-ev-prompt-inline" ${promptTip}>“${esc(clipPrompt)}”</span>` : ""}
                </div>
              </div>`;
          }).join("")
        : `<div class="tl-empty" style="padding:6px">+${esc(wTokStr)} 浪费 · 点击右侧「异常榜 →」查看 Prompt</div>`;

      const topJumpCause = b.top_cause || causesList[0]?.cause || "all";
      return `
        <div class="tl-anom-card">
          <div class="tl-anom-card-hd">
            <div class="tl-anom-card-l">
              <span class="tl-anom-slot">${esc(slotStr)}</span>
              <span class="tl-anom-diff">偏离 <strong style="color:var(--danger)">+${esc(wTokStr)}${esc(wUsdStr)}</strong></span>
              <div class="tl-anom-causes">${causeChips}</div>
            </div>
            <div class="tl-filters">
              <button type="button" class="tl-mini-pill" data-jump-gaps-scope="${esc(tl.scope)}" data-jump-gaps-cause="${esc(topJumpCause)}">异常榜 →</button>
              <button type="button" class="tl-mini-pill" data-tl-anom-close="1">收起 ✕</button>
            </div>
          </div>
          ${notesHtml}
          <div class="tl-anom-ev-list">${eventsHtml}</div>
        </div>`;
    }).join("");

    return `${barHtml}<div class="tl-anom-drawer">${cardsHtml}</div>`;
  }

  function renderTimelineCharts(tl, pmap) {
    const buckets = tl?.buckets || [];
    if (!buckets.length) {
      S.timelineLayout = null;
      return `<div class="tl-empty">当前时间窗暂无可展示数据</div>`;
    }
    const metaByKey = buildTlMetaMaps(tl, pmap);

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
    const hasTheoSeries = tl.metric === "tokens"
      && tl.token_unit !== "total"
      && buckets.some((b) => b.theo_cum !== undefined || b.theo_total !== undefined);

    const relayAccts = tl.scope === "all"
      ? (tl.account_shares || []).filter((s) => !s.is_unattributed && Number(s.value || 0) > 0).slice(0, 6)
      : [];
    const canRelay = tl.scope === "all" && relayAccts.length >= 2;
    let leftMode = S.tlLeftMode;
    if (!hasTheoSeries && leftMode === "theo") leftMode = canRelay ? "relay" : "pulse";
    if (leftMode === "relay" && !canRelay) leftMode = hasTheoSeries ? "theo" : "pulse";
    if (leftMode !== "theo" && leftMode !== "pulse" && leftMode !== "relay") leftMode = hasTheoSeries ? "theo" : "pulse";

    let rightMode = S.tlRightMode === "wl" ? "wl" : "theo";
    if (!hasTheoSeries && hasWlData) rightMode = "wl";
    if (rightMode === "wl" && !hasWlData) rightMode = "theo";
    const showWl = Boolean(rightMode === "wl" && hasWlData);
    const showTheoLeft = Boolean(hasTheoSeries && (leftMode === "theo" || leftMode === "pulse"));
    const showTheoRight = Boolean(hasTheoSeries && rightMode === "theo");

    const isMultiRelay = leftMode === "relay" && canRelay;
    const relayStyle = S.tlRelayStyle === "lanes" ? "lanes" : "stack";
    const theoStyle = S.tlTheoStyle === "cum" ? "cum" : "seg";

    const W = 540;
    const pLL = isMultiRelay && relayStyle === "lanes" ? 72 : 50;
    const pLR = 50;
    const pRR = showWl ? 34 : 14;
    const pRL = 14;
    const H_L = isMultiRelay && relayStyle === "lanes" && relayAccts.length >= 5 ? 194 : 166;
    const H_R = 166;
    const pTL = isMultiRelay ? 17 : 14;
    const pTR = canRelay ? 17 : 14;
    const pB = 24;
    const plotWL = W - pLL - pRL;
    const plotWR = W - pLR - pRR;
    let plotHL = H_L - pTL - pB;
    let baseYL = pTL + plotHL;
    const plotHR = H_R - pTR - pB;
    const baseYR = pTR + plotHR;

    const singleMeta = tl.scope !== "all" ? metaByKey.get(tl.scope) : null;
    const primaryCol = singleMeta ? singleMeta.color : "var(--accent)";
    const isQuota = tl.metric === "quota";

    const rawMaxSpend = Math.max(0, ...buckets.map((b) => Number(b.total || 0)));
    const rawMaxCum = Math.max(0, ...buckets.map((b) => Number(b.cum || 0)));
    const rawMaxRate = Math.max(
      0,
      ...buckets.map((b) => Number(b.rate_smooth || b.rate_per_hour || 0)),
      Number(tl.summary?.avg_rate_per_hour || 0)
    );
    const hasSpend = rawMaxSpend > 1e-6;
    const hasCum = rawMaxCum > 1e-6;
    const hasRate = rawMaxRate > 1e-6;
    const spendScale = calcNiceAxis(rawMaxSpend, isQuota);
    const cumAxis = calcNiceAxis(rawMaxCum, isQuota);
    const rateScale = calcNiceAxis(rawMaxRate, isQuota);

    const M = kept.length;
    const curveNodes = kept.map((item, k) => ({ k, origIdx: item.origIdx, b: item.b, cx: pLL, rx: pLR }));
    assignCurveXCoords(curveNodes, pLL, plotWL, "cx");
    assignCurveXCoords(curveNodes, pLR, plotWR, "rx");

    const theoSegInfo = hasCum && hasTheoSeries && leftMode === "theo"
      ? buildTheoTaskSegments(curveNodes, tl)
      : { segs: [], byOrigIdx: {} };
    const segList = theoSegInfo.segs;
    let activeSegIdx = S.tlTheoSegIdx;
    if (!Number.isInteger(activeSegIdx) || activeSegIdx < 0 || activeSegIdx >= segList.length) {
      activeSegIdx = -1;
    }
    const isSegTheo = Boolean(leftMode === "theo" && hasTheoSeries && theoStyle === "seg" && segList.length);
    const isMultiSegNorm = Boolean(isSegTheo && segList.length >= 2 && activeSegIdx === -1);
    const isSingleSegZoom = Boolean(isSegTheo && !isMultiSegNorm);
    const zoomSeg = isSingleSegZoom ? (segList[activeSegIdx >= 0 ? activeSegIdx : 0] || segList[0]) : null;
    const effPTL = isMultiSegNorm ? 21 : pTL;
    plotHL = H_L - effPTL - pB;
    baseYL = effPTL + plotHL;

    const segAxis = isMultiSegNorm
      ? { maxVal: 100, ratios: [0, 0.25, 0.5, 0.75, 1] }
      : (isSingleSegZoom && zoomSeg ? calcNiceAxis(zoomSeg.maxVal, isQuota) : cumAxis);

    const maxSpend = spendScale.maxVal;
    const maxCumLeft = leftMode === "pulse" ? (hasCum ? rawMaxCum * 1.06 : 1) : cumAxis.maxVal;
    const maxSegLeft = segAxis.maxVal;
    const maxRate = rateScale.maxVal;

    const pointsMap = new Map();
    curveNodes.forEach((node) => {
      const b = node.b;
      const tot = Number(b.total || 0);
      const theoTot = Number(b.theo_total ?? tot);
      const cum = Number(b.cum || 0);
      const theoCum = Number(b.theo_cum ?? cum);
      const rt = Number(b.rate_per_hour || 0);
      const rs = Number(b.rate_smooth || rt);
      const trs = Number(b.theo_rate_smooth ?? b.theo_rate_per_hour ?? rs);
      const spendY = baseYL - Math.min(1, tot / maxSpend) * plotHL;
      const theoSpendY = baseYL - Math.min(1, theoTot / maxSpend) * plotHL;
      const cumY = baseYL - Math.min(1, cum / maxCumLeft) * plotHL;
      const theoCumY = baseYL - Math.min(1, theoCum / maxCumLeft) * plotHL;
      const rateY = baseYR - Math.min(1, rt / maxRate) * plotHR;
      const smoothY = baseYR - Math.min(1, rs / maxRate) * plotHR;
      const theoRateY = baseYR - Math.min(1, trs / maxRate) * plotHR;
      const hasAct = tot > 0 || rt > 0;
      const col = tl.scope === "all" && b.dominant_key
        ? (metaByKey.get(b.dominant_key)?.color || primaryCol)
        : primaryCol;
      const cumByAcct = cumByOrigIdx[node.origIdx] || {};
      const segHit = isSegTheo ? theoSegInfo.byOrigIdx[node.origIdx] : null;
      const segActY = isSegTheo
        ? (segHit ? baseYL - Math.min(1, segHit.valAct / maxSegLeft) * plotHL : baseYL)
        : cumY;
      const segTheoY = isSegTheo
        ? (segHit ? baseYL - Math.min(1, segHit.valTheo / maxSegLeft) * plotHL : baseYL)
        : theoCumY;
      let leftFocusY = leftMode === "pulse" ? spendY : (isSegTheo ? segActY : cumY);
      let cumFocusY = leftMode === "pulse" || (leftMode === "theo" && !isSegTheo) ? cumY : NaN;
      const theoFocusY = leftMode === "pulse" ? theoSpendY : (isSegTheo ? segTheoY : theoCumY);
      const leftFocusCol = showTheoLeft ? "var(--warn)" : col;
      const isAnomaly = isBucketDivergence(b);
      Object.assign(node, {
        spendY, theoSpendY, cumY, theoCumY, segActY, segTheoY, theoFocusY,
        rateY, smoothY, theoRateY, hasAct, isAnomaly, col, cumByAcct, leftFocusY, cumFocusY, leftFocusCol
      });
      pointsMap.set(node.origIdx, node);
    });
    const segFocusMap = new Map();
    S.timelineLayout = {
      pointsMap,
      hasSkipped,
      cumByOrigIdx,
      theoSegByOrigIdx: isSegTheo ? theoSegInfo.byOrigIdx : null,
      segFocusMap
    };

    const lookupRXByBucket = (bIdx) => {
      const hit = pointsMap.get(bIdx);
      if (hit) return hit.rx;
      if (!M) return pLR;
      if (bIdx <= curveNodes[0].origIdx) return curveNodes[0].rx;
      if (bIdx >= curveNodes[M - 1].origIdx) return curveNodes[M - 1].rx;
      for (let i = 0; i < M - 1; i += 1) {
        const a = curveNodes[i];
        const z = curveNodes[i + 1];
        if (bIdx >= a.origIdx && bIdx <= z.origIdx) {
          const span = Math.max(1, z.origIdx - a.origIdx);
          return a.rx + ((bIdx - a.origIdx) / span) * (z.rx - a.rx);
        }
      }
      return curveNodes[0].rx;
    };

    const relayInfo = canRelay
      ? buildRelayChronology(relayAccts, buckets, curveNodes, metaByKey)
      : { batonSpans: [], handoffs: [], legs: [] };

    let xAxisLeft = buildXAxisMarkup(curveNodes, tl, pLL, pRL, W, H_L, baseYL, "cx");
    const xAxisRight = buildXAxisMarkup(curveNodes, tl, pLR, pRR, W, H_R, baseYR, "rx");

    const makeYGrid = (scaleObj, hasData, isRateAxis, pLVal, pRVal, pHVal, baseVal, forcePct = false) => {
      const ratios = hasData ? scaleObj.ratios : [0];
      return ratios.map((r) => {
        const y = baseVal - r * pHVal;
        const lbl = r === 0 ? "0" : (forcePct ? `${Math.round(r * 100)}%` : fmtAxisVal(scaleObj.maxVal * r, tl.metric, tl.token_unit, isRateAxis));
        const lineHtml = r > 0 ? `<line x1="${pLVal}" y1="${y.toFixed(1)}" x2="${W - pRVal}" y2="${y.toFixed(1)}" class="tl-grid-line"/>` : "";
        return `${lineHtml}<text x="${pLVal - 6}" y="${(y + 3).toFixed(1)}" text-anchor="end" class="tl-axis-txt">${esc(lbl)}</text>`;
      }).join("");
    };

    const makeHits = (xKey, pLVal, pRVal, pTVal, pHVal) => curveNodes.map((n, k) => {
      const x0 = k === 0 ? pLVal : (curveNodes[k - 1][xKey] + n[xKey]) / 2;
      const x1 = k === M - 1 ? (W - pRVal) : (n[xKey] + curveNodes[k + 1][xKey]) / 2;
      return `<rect x="${x0.toFixed(1)}" y="${pTVal}" width="${Math.max(1, x1 - x0).toFixed(1)}" height="${pHVal}" class="tl-hit" data-tl-idx="${n.origIdx}"/>`;
    }).join("");

    let hitsLeft = makeHits("cx", pLL, pRL, effPTL, plotHL);
    const hitsRight = makeHits("rx", pLR, pRR, pTR, plotHR);

    const uid = `${tl.metric}-${tl.range_key}-${leftMode}-${relayStyle}-${tl.scope === "all" ? "all" : "single"}`.replace(/[^a-zA-Z0-9_-]/g, "");
    const relayHueSpans = canRelay && relayInfo.batonSpans?.length ? relayInfo.batonSpans : null;
    const hueStopsLeft = buildHorizontalHueStops(curveNodes, pLL, plotWL, primaryCol, relayHueSpans, "cx");
    const hueStopsRight = buildHorizontalHueStops(curveNodes, pLR, plotWR, primaryCol, relayHueSpans, "rx");
    const spendStrokeId = `tl-ss-${uid}`;
    const spendMaskId = `tl-sm-${uid}`;
    const spendFadeId = `tl-sf-${uid}`;
    const rateStrokeId = `tl-rs-${uid}`;
    const rateMaskId = `tl-rm-${uid}`;
    const rateFadeId = `tl-rf-${uid}`;

    const leftScale = leftMode === "pulse" ? spendScale : (isSegTheo ? segAxis : cumAxis);
    const leftHasData = leftMode === "pulse" ? hasSpend : hasCum;
    let spendGrid = makeYGrid(leftScale, leftHasData, false, pLL, pRL, plotHL, baseYL, isMultiSegNorm);
    const spendPts = curveNodes.map((n) => ({ x: n.cx, y: n.spendY }));
    const theoSpendPts = curveNodes.map((n) => ({ x: n.cx, y: n.theoSpendY }));
    const cumPts = curveNodes.map((n) => ({ x: n.cx, y: n.cumY }));
    const theoCumPts = curveNodes.map((n) => ({ x: n.cx, y: n.theoCumY }));
    const hasWasteGap = Number(tl.summary?.waste_total || 0) > 0;

    let leftCurvesHtml = "";
    let leftPeakMarker = "";
    let leftAnomHtml = "";
    let leftDefsExtra = "";
    let leftBatonHtml = "";
    let legSeqHtml = "";
    let legSpotsLeft = "";
    let legSpotsRight = "";
    let segRateSpotHtml = "";
    let leftXhairTag = "";
    let activeAnomNodes = curveNodes.filter((n) => n.isAnomaly);
    if (leftMode === "theo") {
      if (hasCum && curveNodes.length >= 2) {
        const theoGradId = `tl-th-${uid}`;
        leftDefsExtra += `<linearGradient id="${theoGradId}" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="var(--ok)" stop-opacity="0.16"/><stop offset="100%" stop-color="var(--ok)" stop-opacity="0.01"/></linearGradient>`;

        if (isSegTheo && segList.length >= 2) {
          const pillShowSegs = segList.length > 6 ? segList.slice(-6) : segList;
          const segPills = [
            `<button type="button" class="tl-seg-pill ${activeSegIdx === -1 ? "is-on" : ""}" data-tl-seg="-1" data-tip="每段独立 0%–100% 满高并排对照，一眼看清各轮贴合走势">全段归一化</button>`,
            ...pillShowSegs.map((sg) => {
              const segNum = sg.segIdx + 1;
              const tStart = fmtAxisTime(sg.startMs, tl.range_key, tl.granularity);
              const sActTxt = fmtTlVal(sg.actTotal, tl.metric, tl.token_unit);
              const sTheoTxt = fmtTlVal(sg.theoTotal, tl.metric, tl.token_unit);
              const sWasteTxt = fmtTlVal(sg.wasteTotal, tl.metric, tl.token_unit);
              const isLatest = sg.segIdx === segList.length - 1;
              const fitCol = sg.fitPct >= 90 ? "var(--ok)" : (sg.fitPct >= 75 ? "var(--warn)" : "var(--danger)");
              const tip = `第${segNum}段 · ${fmtSlotRange(sg.startMs, sg.endMs, tl.range_key, tl.granularity)} · 实 ${sActTxt} / 理 ${sTheoTxt} (+${sWasteTxt} · 贴合 ${sg.fitPct}%) · 点击看独立绝对刻度大图`;
              return `<button type="button" class="tl-seg-pill ${activeSegIdx === sg.segIdx ? "is-on" : ""}" data-tl-seg="${sg.segIdx}" data-tip="${esc(tip)}">
                <span class="tl-leg-idx">${segNum}</span>
                <span>${esc(tStart)}</span>
                <strong>${esc(sActTxt)}</strong>
                <span style="color:${fitCol}">· ${sg.fitPct}%</span>
                ${isLatest ? `<span class="tl-cur-tag">最新</span>` : ""}
              </button>`;
            })
          ].join("");
          legSeqHtml = `<div class="tl-relay-seq"><span class="tl-seq-lbl">分段对照</span><div class="tl-seq-track">${segPills}</div></div>`;
        }

        if (isMultiSegNorm) {
          const showSegs = segList.length > 6 ? segList.slice(-6) : segList;
          const gapPx = showSegs.length > 4 ? 7 : 10;
          const totalGapPx = gapPx * Math.max(0, showSegs.length - 1);
          const stepsPerSeg = showSegs.map((sg) => Math.max(1, sg.points.length - 1));
          const totalSteps = Math.max(1, stepsPerSeg.reduce((a, b) => a + b, 0));
          const flexW = Math.max(40, plotWL - totalGapPx);

          const normParts = [];
          const normMarkers = [];
          const normAnomMarks = [];
          const normAnomNodes = [];
          const normTags = [];
          const normHitNodes = [];
          const normTicks = [];
          const normDivMarks = [];
          let lastTagX = -1e9;
          let lastTickX = -1e9;
          let cursorX = pLL;

          showSegs.forEach((sg, idx) => {
            const spanW = (stepsPerSeg[idx] / totalSteps) * flexW;
            const segX0 = cursorX;
            const segX1 = idx === showSegs.length - 1 ? (W - pRL) : (segX0 + spanW);
            const innerW = Math.max(4, segX1 - segX0);
            const sgPeak = Math.max(1e-6, sg.maxVal);
            const P = sg.points.length;

            const actPts = [];
            const theoPts = [];
            sg.points.forEach((p, pi) => {
              const px = P === 1 ? (segX0 + innerW / 2) : (segX0 + (pi / (P - 1)) * innerW);
              const pyAct = baseYL - Math.min(1, p.valAct / sgPeak) * plotHL;
              const pyTheo = baseYL - Math.min(1, p.valTheo / sgPeak) * plotHL;
              actPts.push({ x: px, y: pyAct });
              theoPts.push({ x: px, y: pyTheo });
              const isZeroAnchor = p.k === sg.anchorK && sg.anchorK < sg.actStartK;
              normHitNodes.push({ origIdx: p.origIdx, x: px });
              if (!isZeroAnchor) {
                segFocusMap.set(p.origIdx, { segId: -1, cx: px, actY: pyAct, theoY: pyTheo });
                const cNode = curveNodes[p.k];
                if (cNode && cNode.isAnomaly) {
                  normAnomMarks.push({ origIdx: p.origIdx, x: px, y: pyAct, b: cNode.b });
                  normAnomNodes.push(cNode);
                }
              }
            });
            if (actPts.length === 1) {
              const p0 = actPts[0];
              const t0 = theoPts[0];
              const nx = Math.min(segX1, p0.x + Math.min(10, innerW * 0.4));
              actPts.push({ x: nx, y: p0.y });
              theoPts.push({ x: nx, y: t0.y });
            }

            const sTheoArea = `<path d="${buildCurveAreaPath(theoPts, baseYL, effPTL, baseYL)}" fill="url(#${theoGradId})"/>`;
            const sGapArea = sg.wasteTotal > 0 ? `<path d="${buildDualGapAreaPath(actPts, theoPts, effPTL, baseYL)}" class="tl-gap-diff-area"/>` : "";
            const sTheoLine = `<path d="${buildCurveLinePath(theoPts, effPTL, baseYL)}" class="tl-theo-line"/>`;
            const sActLine = `<path d="${buildCurveLinePath(actPts, effPTL, baseYL)}" class="tl-spend-line is-theo-dash" stroke="var(--warn)"/>`;
            normParts.push(sTheoArea + sGapArea + sTheoLine + sActLine);

            const endA = actPts[actPts.length - 1];
            const endT = theoPts[theoPts.length - 1];
            normMarkers.push(`<circle cx="${endT.x.toFixed(1)}" cy="${endT.y.toFixed(1)}" r="2.2" fill="var(--ok)" stroke="var(--surface)" stroke-width="1"/>
              <circle cx="${endA.x.toFixed(1)}" cy="${endA.y.toFixed(1)}" r="2.6" fill="var(--warn)" stroke="var(--surface)" stroke-width="1.1"/>`);

            const midSegX = (segX0 + segX1) / 2;
            const sActTxt = fmtTlVal(sg.actTotal, tl.metric, tl.token_unit);
            const tagTxt = innerW >= 78 ? `第${sg.segIdx + 1}段 ${sActTxt} · ${sg.fitPct}%` : `${sActTxt}·${sg.fitPct}%`;
            const tagCol = sg.fitPct >= 90 ? "var(--ok)" : "var(--warn)";
            const tx = Math.max(pLL + 28, Math.min(W - pRL - 28, midSegX));
            if (tx - lastTagX >= 52) {
              lastTagX = tx;
              normTags.push(`<text x="${tx.toFixed(1)}" y="13.5" text-anchor="middle" class="tl-norm-tag" data-tl-seg="${sg.segIdx}" style="fill:${tagCol}">${esc(tagTxt)}</text>`);
            }

            const t0Lbl = fmtAxisTime(sg.startMs, tl.range_key, tl.granularity);
            const t1Lbl = fmtAxisTime(sg.endMs, tl.range_key, tl.granularity);
            if (innerW >= 88) {
              const xL = Math.max(pLL + 14, segX0 + 4);
              const xR = Math.min(W - pRL - 14, segX1 - 4);
              if (xL - lastTickX >= 42) {
                lastTickX = xL;
                normTicks.push(`<text x="${xL.toFixed(1)}" y="${H_L - 5}" text-anchor="${idx === 0 ? "start" : "middle"}" class="tl-axis-txt">${esc(t0Lbl)}</text>`);
              }
              if (xR - lastTickX >= 42) {
                lastTickX = xR;
                normTicks.push(`<text x="${xR.toFixed(1)}" y="${H_L - 5}" text-anchor="${idx === showSegs.length - 1 ? "end" : "middle"}" class="tl-axis-txt">${esc(t1Lbl)}</text>`);
              }
            } else if (midSegX - lastTickX >= 42) {
              lastTickX = midSegX;
              normTicks.push(`<text x="${midSegX.toFixed(1)}" y="${H_L - 5}" text-anchor="middle" class="tl-axis-txt">${esc(t0Lbl)}</text>`);
            }

            if (idx < showSegs.length - 1) {
              const divX = segX1 + gapPx / 2;
              normDivMarks.push(`<line x1="${divX.toFixed(1)}" y1="${(effPTL - 3).toFixed(1)}" x2="${divX.toFixed(1)}" y2="${baseYL.toFixed(1)}" class="tl-seg-reset"/>`);
              cursorX = segX1 + gapPx;
            }
          });

          xAxisLeft = `<line x1="${pLL}" y1="${baseYL.toFixed(1)}" x2="${W - pRL}" y2="${baseYL.toFixed(1)}" class="tl-axis-line"/>${normTicks.join("")}`;
          hitsLeft = normHitNodes.map((hn, hi) => {
            const x0 = hi === 0 ? pLL : (normHitNodes[hi - 1].x + hn.x) / 2;
            const x1 = hi === normHitNodes.length - 1 ? (W - pRL) : (hn.x + normHitNodes[hi + 1].x) / 2;
            return `<rect x="${x0.toFixed(1)}" y="${effPTL}" width="${Math.max(1, x1 - x0).toFixed(1)}" height="${plotHL}" class="tl-hit" data-tl-idx="${hn.origIdx}"/>`;
          }).join("");
          leftXhairTag = `
            <line x1="0" y1="${effPTL}" x2="0" y2="${baseYL}" class="tl-xhair" data-tl-seg-xhair="-1"/>
            <circle cx="0" cy="0" r="6" class="tl-focus-halo" data-tl-seg-halo="-1"/>
            <circle cx="0" cy="0" r="3.2" fill="var(--warn)" stroke="var(--surface)" stroke-width="1.3" class="tl-focus-dot" data-tl-seg-act="-1"/>
            <circle cx="0" cy="0" r="2.7" fill="var(--ok)" stroke="var(--surface)" stroke-width="1.1" class="tl-focus-dot" data-tl-seg-theo="-1"/>`;
          leftPeakMarker = normMarkers.join("");
          leftAnomHtml = renderChartAnomalyMarks(normAnomMarks, tl, baseYL, effPTL + 6, pLL, pRL, W, S.tlSelectedAnomalyIdx);
          if (normAnomNodes.length) activeAnomNodes = normAnomNodes;
          leftCurvesHtml = normParts.join("") + normDivMarks.join("") + normTags.join("");
        } else if (isSingleSegZoom && zoomSeg) {
          const P = zoomSeg.points.length;
          const zAnomMarks = [];
          const zAnomNodes = [];
          const zNodes = zoomSeg.points.map((p, pi) => {
            const scx = P === 1 ? (pLL + plotWL / 2) : (pLL + (pi / (P - 1)) * plotWL);
            const actY = baseYL - Math.min(1, p.valAct / maxSegLeft) * plotHL;
            const theoY = baseYL - Math.min(1, p.valTheo / maxSegLeft) * plotHL;
            const isZeroAnchor = p.k === zoomSeg.anchorK && zoomSeg.anchorK < zoomSeg.actStartK;
            if (!isZeroAnchor) {
              segFocusMap.set(p.origIdx, { segId: zoomSeg.segIdx, cx: scx, actY, theoY });
              const cNode = curveNodes[p.k];
              if (cNode && cNode.isAnomaly) {
                zAnomMarks.push({ origIdx: p.origIdx, x: scx, y: actY, b: cNode.b });
                zAnomNodes.push(cNode);
              }
            }
            return { k: p.k, origIdx: p.origIdx, b: curveNodes[p.k].b, segCx: scx, actY, theoY };
          });
          const actPts = zNodes.map((zn) => ({ x: zn.segCx, y: zn.actY }));
          const theoPts = zNodes.map((zn) => ({ x: zn.segCx, y: zn.theoY }));
          if (actPts.length === 1) {
            const p0 = actPts[0];
            const t0 = theoPts[0];
            const nx = Math.min(W - pRL, p0.x + 14);
            actPts.push({ x: nx, y: p0.y });
            theoPts.push({ x: nx, y: t0.y });
          }
          const segTheoArea = `<path d="${buildCurveAreaPath(theoPts, baseYL, effPTL, baseYL)}" fill="url(#${theoGradId})"/>`;
          const segGapArea = zoomSeg.wasteTotal > 0 ? `<path d="${buildDualGapAreaPath(actPts, theoPts, effPTL, baseYL)}" class="tl-gap-diff-area"/>` : "";
          const segTheoLine = `<path d="${buildCurveLinePath(theoPts, effPTL, baseYL)}" class="tl-theo-line"/>`;
          const segActLine = `<path d="${buildCurveLinePath(actPts, effPTL, baseYL)}" class="tl-spend-line is-theo-dash" stroke="var(--warn)"/>`;
          const endPt = actPts[actPts.length - 1];
          const endTheoPt = theoPts[theoPts.length - 1];
          leftPeakMarker = `<circle cx="${endTheoPt.x.toFixed(1)}" cy="${endTheoPt.y.toFixed(1)}" r="2.6" fill="var(--ok)" stroke="var(--surface)" stroke-width="1.2"/>
            <circle cx="${endPt.x.toFixed(1)}" cy="${endPt.y.toFixed(1)}" r="3.2" fill="var(--warn)" stroke="var(--surface)" stroke-width="1.3"/>`;
          leftAnomHtml = renderChartAnomalyMarks(zAnomMarks, tl, baseYL, effPTL, pLL, pRL, W, S.tlSelectedAnomalyIdx);
          activeAnomNodes = zAnomNodes;
          leftCurvesHtml = segTheoArea + segGapArea + segTheoLine + segActLine;
          xAxisLeft = buildXAxisMarkup(zNodes, tl, pLL, pRL, W, H_L, baseYL, "segCx");
          hitsLeft = zNodes.map((zn, hi) => {
            const x0 = hi === 0 ? pLL : (zNodes[hi - 1].segCx + zn.segCx) / 2;
            const x1 = hi === zNodes.length - 1 ? (W - pRL) : (zn.segCx + zNodes[hi + 1].segCx) / 2;
            return `<rect x="${x0.toFixed(1)}" y="${effPTL}" width="${Math.max(1, x1 - x0).toFixed(1)}" height="${plotHL}" class="tl-hit" data-tl-idx="${zn.origIdx}"/>`;
          }).join("");
          leftXhairTag = `
            <line x1="0" y1="${effPTL}" x2="0" y2="${baseYL}" class="tl-xhair" data-tl-seg-xhair="${zoomSeg.segIdx}"/>
            <circle cx="0" cy="0" r="6" class="tl-focus-halo" data-tl-seg-halo="${zoomSeg.segIdx}"/>
            <circle cx="0" cy="0" r="3.2" fill="var(--warn)" stroke="var(--surface)" stroke-width="1.3" class="tl-focus-dot" data-tl-seg-act="${zoomSeg.segIdx}"/>
            <circle cx="0" cy="0" r="2.7" fill="var(--ok)" stroke="var(--surface)" stroke-width="1.1" class="tl-focus-dot" data-tl-seg-theo="${zoomSeg.segIdx}"/>`;
          if (segList.length >= 2) {
            const rx0 = Math.max(pLR, curveNodes[zoomSeg.anchorK]?.rx ?? pLR);
            const rx1 = Math.min(W - pRR, curveNodes[zoomSeg.actEndK]?.rx ?? pLR);
            segRateSpotHtml = `<rect x="${rx0.toFixed(1)}" y="${pTR}" width="${Math.max(4, rx1 - rx0).toFixed(1)}" height="${plotHR}" rx="2" class="tl-seg-rate-spot"/>`;
          }
        } else {
          const theoArea = `<path d="${buildCurveAreaPath(theoCumPts, baseYL, effPTL, baseYL)}" fill="url(#${theoGradId})"/>`;
          const gapArea = hasWasteGap ? `<path d="${buildDualGapAreaPath(cumPts, theoCumPts, effPTL, baseYL)}" class="tl-gap-diff-area"/>` : "";
          const theoLine = `<path d="${buildCurveLinePath(theoCumPts, effPTL, baseYL)}" class="tl-theo-line"/>`;
          const actLine = `<path d="${buildCurveLinePath(cumPts, effPTL, baseYL)}" class="tl-spend-line is-theo-dash" stroke="var(--warn)"/>`;
          const endPt = cumPts[cumPts.length - 1];
          const endTheoPt = theoCumPts[theoCumPts.length - 1];
          leftPeakMarker = `<circle cx="${endTheoPt.x.toFixed(1)}" cy="${endTheoPt.y.toFixed(1)}" r="2.6" fill="var(--ok)" stroke="var(--surface)" stroke-width="1.2"/>
            <circle cx="${endPt.x.toFixed(1)}" cy="${endPt.y.toFixed(1)}" r="3.2" fill="var(--warn)" stroke="var(--surface)" stroke-width="1.3"/>`;
          const cumAnomMarks = curveNodes.filter((n) => n.isAnomaly).map((n) => ({ origIdx: n.origIdx, x: n.cx, y: n.cumY, b: n.b }));
          leftAnomHtml = renderChartAnomalyMarks(cumAnomMarks, tl, baseYL, effPTL, pLL, pRL, W, S.tlSelectedAnomalyIdx);
          leftCurvesHtml = theoArea + gapArea + theoLine + actLine;
        }
      }
    } else if (leftMode === "relay") {
      if (hasCum && curveNodes.length >= 2) {
        if (isMultiRelay) {
          leftBatonHtml = renderBatonStripHtml(curveNodes, relayInfo.batonSpans, relayInfo.handoffs, pLL, pRL, W, "cx", 4.5);

          const activeLegs = relayInfo.activeLegs || relayInfo.legs.filter((l) => !l.isIdle && l.spent > 0);
          legSpotsLeft = activeLegs.map((lg) => {
            const x0 = Math.max(pLL, slicePointX(curveNodes, lg.startK, lg.startFrac, pLL, "cx"));
            const x1 = Math.min(W - pRL, slicePointX(curveNodes, lg.endK, lg.endFrac, pLL, "cx"));
            return `<rect x="${x0.toFixed(1)}" y="${pTL}" width="${Math.max(3, x1 - x0).toFixed(1)}" height="${plotHL}" fill="${lg.col}" class="tl-leg-spot" data-leg-spot="${lg.legIdx}"/>`;
          }).join("");
          legSpotsRight = activeLegs.map((lg) => {
            const x0 = Math.max(pLR, slicePointX(curveNodes, lg.startK, lg.startFrac, pLR, "rx"));
            const x1 = Math.min(W - pRR, slicePointX(curveNodes, lg.endK, lg.endFrac, pLR, "rx"));
            return `<rect x="${x0.toFixed(1)}" y="${pTR}" width="${Math.max(3, x1 - x0).toFixed(1)}" height="${plotHR}" fill="${lg.col}" class="tl-leg-spot" data-leg-spot="${lg.legIdx}"/>`;
          }).join("");

          const totSum = Math.max(1e-9, Number(tl.summary?.total_spend || rawMaxCum));
          let displayLegs = activeLegs;
          if (activeLegs.length > 7) {
            const chosen = new Set();
            const bestByAcct = new Map();
            activeLegs.forEach((lg) => {
              const cur = bestByAcct.get(lg.spotId);
              if (!cur || lg.spent > cur.spent) bestByAcct.set(lg.spotId, lg);
            });
            for (const lg of bestByAcct.values()) chosen.add(lg);
            for (const lg of [...activeLegs].sort((a, b) => b.spent - a.spent)) {
              if (chosen.size >= 7) break;
              chosen.add(lg);
            }
            displayLegs = [...chosen].sort((a, b) => a.legIdx - b.legIdx);
          }
          if (displayLegs.length) {
            const pills = displayLegs.map((lg, idx) => {
              const tStart = fmtAxisTime(lg.startMs, tl.range_key, tl.granularity);
              const valTxt = fmtTlVal(lg.spent, tl.metric, tl.token_unit);
              const legTip = `第${idx + 1}棒 · ${lg.name} · ${fmtSlotRange(lg.startMs, lg.endMs, tl.range_key, tl.granularity)} · 消耗 ${valTxt}`;
              return `<button type="button" class="tl-leg-pill" data-relay-leg="${lg.legIdx}" data-relay-acct="${esc(lg.spotId)}" data-leg-orig="${curveNodes[lg.startK]?.origIdx ?? 0}" style="--lc:${lg.col}" data-tip="${esc(legTip)}">
                <span class="tl-leg-idx">${idx + 1}</span>
                <span class="tl-leg-nm">${esc(compactRelayName(lg.name, 7))}</span>
                <span class="tl-leg-tm">${esc(tStart)}</span>
                <strong class="tl-leg-val">+${esc(valTxt)}</strong>
              </button>`;
            }).join(`<span class="tl-leg-arr">→</span>`);
            legSeqHtml = `<div class="tl-relay-seq"><span class="tl-seq-lbl">接力顺位</span><div class="tl-seq-track">${pills}</div></div>`;
          }

          if (relayStyle === "lanes") {
            spendGrid = "";
            const laneAccts = relayAccts.map((sh, i) => {
              const m = metaByKey.get(sh.key);
              return {
                key: sh.key,
                spotId: m ? m.spotId : `l${i}`,
                name: m ? m.name : `账号 ${i + 1}`,
                col: m ? m.color : tlColorVar(sh.color_idx, false),
                valStr: fmtTlVal(sh.value, tl.metric, tl.token_unit),
                pct: Number(sh.pct || 0)
              };
            });
            const laneGap = 4;
            const L = laneAccts.length;
            const laneH = (plotHL - laneGap * Math.max(0, L - 1)) / Math.max(1, L);
            const laneWaveH = Math.max(10, laneH - 11);
            const maxAcctSlice = Math.max(1e-6, ...curveNodes.flatMap((n) => (
              laneAccts.map((la) => Number(n.b.by_account?.[la.key] || 0))
            )));

            const laneFocusMap = new Map();
            const lanesHtml = laneAccts.map((la, lIdx) => {
              const lyTop = pTL + lIdx * (laneH + laneGap);
              const lyBot = lyTop + laneH;
              const gId = `tl-ln-${uid}-${lIdx}`;
              leftDefsExtra += `<linearGradient id="${gId}" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="${la.col}" stop-opacity="0.38"/><stop offset="100%" stop-color="${la.col}" stop-opacity="0.06"/></linearGradient>`;
              const pts = curveNodes.map((n) => {
                const v = Number(n.b.by_account?.[la.key] || 0);
                const lift = v > 0 ? Math.max(1.8, (v / maxAcctSlice) * laneWaveH) : 0;
                const py = lyBot - 1 - lift;
                if (n.b.dominant_key === la.key) laneFocusMap.set(n.k, { y: py, col: la.col });
                return { x: n.cx, y: py, hasV: v > 0 };
              });
              const area = buildCurveAreaPath(pts, lyBot - 1, lyTop + 2, lyBot - 1);
              const line = buildCurveLinePath(pts, lyTop + 2, lyBot - 1);
              const endPt = pts[pts.length - 1];
              const actHi = curveNodes.map((n, k) => {
                if (n.b.dominant_key !== la.key) return "";
                const x0 = k === 0 ? pLL : (curveNodes[k - 1].cx + n.cx) / 2;
                const x1 = k === M - 1 ? (W - pRL) : (n.cx + curveNodes[k + 1].cx) / 2;
                return `<rect x="${x0.toFixed(1)}" y="${lyTop.toFixed(1)}" width="${Math.max(2, x1 - x0).toFixed(1)}" height="${laneH.toFixed(1)}" rx="2" fill="${la.col}" opacity="0.11"/>`;
              }).join("");
              return `<g class="tl-relay-grp" data-relay-acct="${esc(la.spotId)}">
                <rect x="${pLL}" y="${lyTop.toFixed(1)}" width="${plotWL}" height="${laneH.toFixed(1)}" rx="3.5" class="tl-lane-bg"/>
                ${actHi}
                <text x="${pLL - 6}" y="${(lyBot - 4).toFixed(1)}" text-anchor="end" class="tl-lane-lbl" style="fill:${la.col}">${esc(compactRelayName(la.name, 9))}</text>
                <line x1="${pLL}" y1="${(lyBot - 1).toFixed(1)}" x2="${W - pRL}" y2="${(lyBot - 1).toFixed(1)}" class="tl-lane-base"/>
                <path d="${area}" fill="url(#${gId})" class="tl-relay-band" data-relay-acct="${esc(la.spotId)}"/>
                <path d="${line}" class="tl-relay-line" stroke="${la.col}" data-relay-acct="${esc(la.spotId)}"/>
                <circle cx="${endPt.x.toFixed(1)}" cy="${endPt.y.toFixed(1)}" r="2" fill="${la.col}" stroke="var(--surface)" stroke-width="0.9"/>
                <text x="${(W - pRL - 4).toFixed(1)}" y="${(lyTop + 10).toFixed(1)}" text-anchor="end" class="tl-lane-stat">${esc(la.valStr)} · ${la.pct}%</text>
              </g>`;
            }).join("");

            curveNodes.forEach((n) => {
              const lf = laneFocusMap.get(n.k);
              if (lf) {
                n.leftFocusY = lf.y;
                n.leftFocusCol = lf.col;
              } else {
                n.leftFocusY = baseYL - 2;
              }
              n.cumFocusY = NaN;
            });
            leftCurvesHtml = lanesHtml;
          } else {
            // Layered Staircase Relay: each account leg sits strictly atop the prior leg's ceiling plateau (zero mud, zero drift)
            const stepGradDefs = [];
            const legPaths = [];
            const legLabels = [];
            const placedLabels = [];

            relayInfo.legs.forEach((lg) => {
              if (!lg.isIdle) return;
              const s0 = Math.max(0, lg.startK === 0 ? 0 : lg.startK - 1);
              const idlePts = cumPts.slice(s0, lg.endK + 1);
              if (idlePts.length >= 2) {
                legPaths.push(`<path d="${buildCurveLinePath(idlePts, pTL, baseYL)}" class="tl-relay-idle-line"/>`);
              }
            });

            activeLegs.forEach((lg) => {
              const slices = lg.slices || [];
              if (!slices.length) return;
              const firstSl = slices[0];
              const floorY = baseYL - Math.min(1, lg.floorVal / maxCumLeft) * plotHL;
              const ceilY = baseYL - Math.min(1, lg.ceilVal / maxCumLeft) * plotHL;
              const startX = slicePointX(curveNodes, firstSl.k, firstSl.frac0, pLL, "cx");
              const startsAtZeroBar = firstSl.k === 0 && firstSl.frac0 <= 0 && firstSl.floorVal === 0;
              const stepPts = [{ x: startX, y: startsAtZeroBar ? baseYL - Math.min(1, firstSl.ceilVal / maxCumLeft) * plotHL : floorY }];

              slices.forEach((sl, sIdx) => {
                if (sIdx === 0 && startsAtZeroBar) return;
                const ptX = slicePointX(curveNodes, sl.k, sl.frac1, pLL, "cx");
                const ptY = Math.min(floorY, baseYL - Math.min(1, sl.ceilVal / maxCumLeft) * plotHL);
                const prevPt = stepPts[stepPts.length - 1];
                if (ptX > prevPt.x + 1e-4) {
                  stepPts.push({ x: ptX, y: ptY });
                } else {
                  prevPt.y = Math.min(prevPt.y, ptY);
                }
              });

              if (stepPts.length < 2) {
                const p0 = stepPts[0];
                const nudge = Math.min(8, Math.max(3, plotWL * 0.025));
                if (p0.x + nudge <= W - pRL) {
                  stepPts.push({ x: p0.x + nudge, y: ceilY });
                } else {
                  stepPts.unshift({ x: Math.max(pLL, p0.x - nudge), y: floorY });
                  p0.y = ceilY;
                }
              }

              const gId = `tl-st-${uid}-${lg.legIdx}`;
              stepGradDefs.push(`<linearGradient id="${gId}" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="${lg.col}" stop-opacity="0.44"/><stop offset="100%" stop-color="${lg.col}" stop-opacity="0.10"/></linearGradient>`);

              const areaD = buildCurveAreaPath(stepPts, floorY, pTL, floorY);
              const lineD = buildCurveLinePath(stepPts, pTL, floorY);
              const xStart = stepPts[0].x.toFixed(1);
              const xEnd = stepPts[stepPts.length - 1].x.toFixed(1);
              const rightEdgeX = (W - pRL).toFixed(1);

              const floorBase = lg.floorVal > 0
                ? `<line x1="${xStart}" y1="${floorY.toFixed(1)}" x2="${xEnd}" y2="${floorY.toFixed(1)}" stroke="${lg.col}" class="tl-relay-floor"/>`
                : "";
              const shelfExt = stepPts[stepPts.length - 1].x < W - pRL - 8
                ? `<line x1="${xEnd}" y1="${ceilY.toFixed(1)}" x2="${rightEdgeX}" y2="${ceilY.toFixed(1)}" stroke="${lg.col}" class="tl-relay-shelf"/>`
                : "";

              legPaths.push(`<g class="tl-relay-grp" data-relay-acct="${esc(lg.spotId)}" data-relay-leg="${lg.legIdx}">
                ${shelfExt}
                <path d="${areaD}" fill="url(#${gId})" class="tl-relay-band" data-relay-acct="${esc(lg.spotId)}"/>
                ${floorBase}
                <path d="${lineD}" class="tl-relay-line" stroke="${lg.col}" data-relay-acct="${esc(lg.spotId)}"/>
              </g>`);

              const midIdx = Math.floor((stepPts.length - 1) / 2);
              const midPt = stepPts.length === 2
                ? { x: (stepPts[0].x + stepPts[1].x) / 2, y: (stepPts[0].y + stepPts[1].y) / 2 }
                : stepPts[midIdx];
              const xSpan = stepPts[stepPts.length - 1].x - stepPts[0].x;
              if (midPt && (lg.spent / totSum >= 0.08 || xSpan >= 34)) {
                const lx = Math.max(pLL + 34, Math.min(W - pRL - 34, midPt.x));
                const ly = Math.max(pTL + 10, midPt.y - 8);
                const noCollide = placedLabels.every((pl) => Math.abs(pl.x - lx) >= 64 || Math.abs(pl.y - ly) >= 13);
                if (noCollide) {
                  placedLabels.push({ x: lx, y: ly });
                  legLabels.push(`<g class="tl-relay-lbl" data-relay-acct="${esc(lg.spotId)}">
                    <text x="${lx.toFixed(1)}" y="${ly.toFixed(1)}" text-anchor="middle" class="tl-seg-callout" style="fill:${lg.col}">${esc(compactRelayName(lg.name, 7))} +${esc(fmtTlVal(lg.spent, tl.metric, tl.token_unit))}</text>
                  </g>`);
                }
              }
            });
            leftDefsExtra += stepGradDefs.join("");

            let lastCutX = -1e9;
            const handoffCuts = relayInfo.handoffs.filter((h) => {
              const hx = slicePointX(curveNodes, h.k, h.frac, pLL, "cx");
              if (hx - lastCutX < 14) return false;
              lastCutX = hx;
              return true;
            }).map((h) => {
              const x = slicePointX(curveNodes, h.k, h.frac, pLL, "cx").toFixed(1);
              const hy = (baseYL - Math.min(1, Number(h.floorVal || 0) / maxCumLeft) * plotHL).toFixed(1);
              return `<line x1="${x}" y1="${(pTL - 4).toFixed(1)}" x2="${x}" y2="${baseYL.toFixed(1)}" class="tl-handoff-cut"/>
                <circle cx="${x}" cy="${hy}" r="2.7" fill="${h.toCol}" stroke="var(--surface)" stroke-width="1.2" class="tl-handoff-dot"/>`;
            }).join("");

            const endPt = cumPts[cumPts.length - 1];
            const lastCol = curveNodes[M - 1]?.col || primaryCol;
            const totLine = `<path d="${buildCurveLinePath(cumPts, pTL, baseYL)}" class="tl-cum-line is-subtle"/>`;
            leftPeakMarker = `<circle cx="${endPt.x.toFixed(1)}" cy="${endPt.y.toFixed(1)}" r="3.2" fill="${lastCol}" stroke="var(--surface)" stroke-width="1.3"/>`;
            leftCurvesHtml = totLine + legPaths.join("") + handoffCuts + legLabels.join("");
          }
        } else {
          const cGradId = `tl-cg-${uid}`;
          leftDefsExtra += `<linearGradient id="${cGradId}" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="${primaryCol}" stop-opacity="0.28"/><stop offset="100%" stop-color="${primaryCol}" stop-opacity="0.02"/></linearGradient>`;
          const cumArea = `<path d="${buildCurveAreaPath(cumPts, baseYL, pTL, baseYL)}" fill="url(#${cGradId})"/>`;
          const cumLine = `<path d="${buildCurveLinePath(cumPts, pTL, baseYL)}" class="tl-spend-line" stroke="${primaryCol}"/>`;
          const endPt = cumPts[cumPts.length - 1];
          leftPeakMarker = `<circle cx="${endPt.x.toFixed(1)}" cy="${endPt.y.toFixed(1)}" r="3.1" fill="${primaryCol}" stroke="var(--surface)" stroke-width="1.3"/>`;
          leftCurvesHtml = cumArea + cumLine;
        }
      }
    } else if (hasSpend && curveNodes.length >= 2) {
      let peakSpendNode = null;
      curveNodes.forEach((n) => {
        if (Number(n.b.total || 0) > 0 && (!peakSpendNode || Number(n.b.total) > Number(peakSpendNode.b.total))) {
          peakSpendNode = n;
        }
      });
      const actWaveCol = showTheoLeft ? "var(--warn)" : `url(#${spendStrokeId})`;
      const spendArea = showTheoLeft
        ? ""
        : `<path d="${buildCurveAreaPath(spendPts, baseYL, pTL, baseYL)}" fill="url(#${spendStrokeId})" mask="url(#${spendMaskId})"/>`;
      const spendLine = buildCurveLinePath(spendPts, pTL, baseYL);
      const theoPulse = showTheoLeft
        ? `${hasWasteGap ? `<path d="${buildDualGapAreaPath(spendPts, theoSpendPts, pTL, baseYL)}" class="tl-gap-diff-area"/>` : ""}<path d="${buildCurveLinePath(theoSpendPts, pTL, baseYL)}" class="tl-theo-line"/>`
        : "";
      leftCurvesHtml = `${spendArea}${theoPulse}<path d="${spendLine}" class="tl-spend-line${showTheoLeft ? " is-theo-dash" : ""}" stroke="${actWaveCol}"/>`;
      if (peakSpendNode) {
        const mkCol = showTheoLeft ? "var(--warn)" : peakSpendNode.col;
        leftPeakMarker = `<circle cx="${peakSpendNode.cx.toFixed(1)}" cy="${peakSpendNode.spendY.toFixed(1)}" r="6" fill="none" stroke="${mkCol}" stroke-width="1.5" opacity="0.35"/>
         <circle cx="${peakSpendNode.cx.toFixed(1)}" cy="${peakSpendNode.spendY.toFixed(1)}" r="3.1" fill="${mkCol}" stroke="var(--surface)" stroke-width="1.3"/>`;
      }
      if (showTheoLeft) {
        const pulseMarks = curveNodes.filter((n) => n.isAnomaly).map((n) => ({ origIdx: n.origIdx, x: n.cx, y: n.spendY, b: n.b }));
        leftAnomHtml = renderChartAnomalyMarks(pulseMarks, tl, baseYL, pTL, pLL, pRL, W, S.tlSelectedAnomalyIdx);
      }
    }

    const emptyMarkSpend = !leftHasData ? `<text x="${(pLL + plotWL / 2).toFixed(1)}" y="${(effPTL + plotHL / 2 + 4).toFixed(1)}" text-anchor="middle" class="tl-axis-txt">当前时间窗暂无消耗记录</text>` : "";
    const defaultLeftXhair = `
        <line x1="0" y1="${effPTL}" x2="0" y2="${baseYL}" class="tl-xhair" data-tl-xhair="spend"/>
        <circle cx="0" cy="0" r="6.5" class="tl-focus-halo" data-tl-focus-halo="spend"/>
        <circle cx="0" cy="0" r="3.4" stroke="var(--surface)" stroke-width="1.4" class="tl-focus-dot" data-tl-focus="spend"/>
        <circle cx="0" cy="0" r="2.8" fill="var(--warn)" stroke="var(--surface)" stroke-width="1.2" class="tl-focus-dot" data-tl-focus="cum"/>
        <circle cx="0" cy="0" r="2.8" fill="var(--ok)" stroke="var(--surface)" stroke-width="1.2" class="tl-focus-dot" data-tl-focus="theo"/>`;
    const spendSvg = `
      <svg class="tl-chart-svg" viewBox="0 0 ${W} ${H_L}" role="img" aria-label="花费与多号接力时间线">
        <defs>
          ${leftDefsExtra}
          <linearGradient id="${spendStrokeId}" gradientUnits="userSpaceOnUse" x1="${pLL}" y1="0" x2="${W - pRL}" y2="0">${hueStopsLeft}</linearGradient>
          <linearGradient id="${spendFadeId}" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stop-color="#ffffff" stop-opacity="0.36"/>
            <stop offset="100%" stop-color="#ffffff" stop-opacity="0.03"/>
          </linearGradient>
          <mask id="${spendMaskId}">
            <rect x="${pLL}" y="${effPTL}" width="${plotWL}" height="${plotHL}" fill="url(#${spendFadeId})"/>
          </mask>
        </defs>
        ${leftBatonHtml}
        ${legSpotsLeft}
        ${spendGrid}
        ${leftCurvesHtml}
        ${leftPeakMarker}
        ${emptyMarkSpend}
        ${leftXhairTag || defaultLeftXhair}
        ${hitsLeft}
        ${leftAnomHtml}
        ${xAxisLeft}
      </svg>`;

    const rateGrid = makeYGrid(rateScale, hasRate, true, pLR, pRR, plotHR, baseYR);
    const rightAxisHtml = showWl
      ? [0, 0.5, 1].map((r) => {
          const y = baseYR - r * plotHR;
          return `<text x="${(W - pRR + 5).toFixed(1)}" y="${(y + 3).toFixed(1)}" text-anchor="start" class="tl-axis-txt is-wl">${Math.round(r * 100)}%</text>`;
        }).join("")
      : "";

    const ratePts = curveNodes.map((n) => ({ x: n.rx, y: n.smoothY }));
    const theoRatePts = curveNodes.map((n) => ({ x: n.rx, y: n.theoRateY }));
    let peakRateNode = null;
    curveNodes.forEach((n) => {
      const rv = Number(n.b.rate_smooth || n.b.rate_per_hour || 0);
      const pv = peakRateNode ? Number(peakRateNode.b.rate_smooth || peakRateNode.b.rate_per_hour || 0) : 0;
      if (rv > 0 && (!peakRateNode || rv >= pv)) {
        peakRateNode = n;
      }
    });

    let rateCurvesHtml = "";
    if (hasRate && ratePts.length >= 2) {
      if (showTheoRight) {
        const theoRateArea = `<path d="${buildCurveAreaPath(theoRatePts, baseYR, pTR, baseYR)}" fill="var(--ok)" opacity="0.09"/>`;
        const gapRateArea = hasWasteGap ? `<path d="${buildDualGapAreaPath(ratePts, theoRatePts, pTR, baseYR)}" class="tl-gap-diff-area"/>` : "";
        const theoCurve = `<path d="${buildCurveLinePath(theoRatePts, pTR, baseYR)}" class="tl-theo-line is-rate"/>`;
        const actRateCurve = `<path d="${buildCurveLinePath(ratePts, pTR, baseYR)}" class="tl-rate-line is-theo-dash" stroke="var(--warn)"/>`;
        rateCurvesHtml = theoRateArea + gapRateArea + theoCurve + actRateCurve;
      } else {
        const area = `<path d="${buildCurveAreaPath(ratePts, baseYR, pTR, baseYR)}" fill="url(#${rateStrokeId})" mask="url(#${rateMaskId})"/>`;
        const rateCurve = `<path d="${buildCurveLinePath(ratePts, pTR, baseYR)}" class="tl-rate-line" stroke="url(#${rateStrokeId})"/>`;
        rateCurvesHtml = area + rateCurve;
      }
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
            x: lookupRXByBucket(Math.round(Number(pt[0]))),
            y: baseYR - Math.max(0, Math.min(1, Number(pt[1]) / 100)) * plotHR
          }));
          const cleanPts = [];
          mapped.forEach((p, idx) => {
            if (!cleanPts.length || idx === mapped.length - 1 || Math.abs(p.x - cleanPts[cleanPts.length - 1].x) >= 2) {
              cleanPts.push(p);
            }
          });
          if (cleanPts.length >= 2) {
            wlPaths.push(`<path d="${buildCurveLinePath(cleanPts, pTR, baseYR)}" class="tl-wl-line" stroke="${col}"/>`);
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
    const avgY = avgRate > 0 ? Math.max(pTR, baseYR - Math.min(1, avgRate / maxRate) * plotHR) : null;
    const avgLineHtml = avgY !== null
      ? `<line x1="${pLR}" y1="${avgY.toFixed(1)}" x2="${W - pRR}" y2="${avgY.toFixed(1)}" class="tl-rate-avg"/>`
      : "";

    const peakMarker = peakRateNode
      ? `<circle cx="${peakRateNode.rx.toFixed(1)}" cy="${peakRateNode.smoothY.toFixed(1)}" r="6" fill="none" stroke="var(--warn)" stroke-width="1.5" opacity="0.45"/>
         <circle cx="${peakRateNode.rx.toFixed(1)}" cy="${peakRateNode.smoothY.toFixed(1)}" r="3.1" fill="var(--warn)" stroke="var(--surface)" stroke-width="1.3"/>`
      : "";

    const rightBatonHtml = canRelay
      ? renderBatonStripHtml(curveNodes, relayInfo.batonSpans, relayInfo.handoffs, pLR, pRR, W, "rx", 4.5)
      : "";

    const emptyMarkRate = (!hasRate && !showWl) ? `<text x="${(pLR + plotWR / 2).toFixed(1)}" y="${(pTR + plotHR / 2 + 4).toFixed(1)}" text-anchor="middle" class="tl-axis-txt">当前时间窗暂无速率波动</text>` : "";
    const rightAnomMarks = showTheoRight && hasRate
      ? renderChartAnomalyMarks(
          activeAnomNodes.map((n) => ({ origIdx: n.origIdx, x: n.rx, y: n.smoothY, b: n.b })),
          tl,
          baseYR,
          pTR,
          pLR,
          pRR,
          W,
          S.tlSelectedAnomalyIdx
        )
      : "";
    const rateSvg = `
      <svg class="tl-chart-svg" viewBox="0 0 ${W} ${H_R}" role="img" aria-label="花费速率与5h水位时间线">
        <defs>
          <linearGradient id="${rateStrokeId}" gradientUnits="userSpaceOnUse" x1="${pLR}" y1="0" x2="${W - pRR}" y2="0">${hueStopsRight}</linearGradient>
          <linearGradient id="${rateFadeId}" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stop-color="#ffffff" stop-opacity="0.34"/>
            <stop offset="100%" stop-color="#ffffff" stop-opacity="0.02"/>
          </linearGradient>
          <mask id="${rateMaskId}">
            <rect x="${pLR}" y="${pTR}" width="${plotWR}" height="${plotHR}" fill="url(#${rateFadeId})"/>
          </mask>
        </defs>
        ${rightBatonHtml}
        ${legSpotsRight}
        ${segRateSpotHtml}
        ${rateGrid}
        ${rightAxisHtml}
        ${avgLineHtml}
        ${rateCurvesHtml}
        ${waterlinesHtml}
        ${peakMarker}
        ${emptyMarkRate}
        <line x1="0" y1="${pTR}" x2="0" y2="${baseYR}" class="tl-xhair" data-tl-xhair="rate"/>
        <circle cx="0" cy="0" r="6.5" class="tl-focus-halo" data-tl-focus-halo="rate"/>
        <circle cx="0" cy="0" r="3.4" stroke="var(--surface)" stroke-width="1.4" class="tl-focus-dot" data-tl-focus="rate"/>
        ${hitsRight}
        ${rightAnomMarks}
        ${xAxisRight}
      </svg>`;

    const leftTitle = leftMode === "theo"
      ? (isSingleSegZoom && segList.length >= 2
        ? `第${zoomSeg.segIdx + 1}段：实际 vs 理论`
        : (isSegTheo ? "分段花费：实际 vs 理论" : "累计花费：实际 vs 理论"))
      : leftMode === "relay"
        ? (isMultiRelay ? (relayStyle === "lanes" ? "账号接力泳道" : "账号接力阶梯") : "累计花费")
        : "时段波峰：实际 vs 理论";
    const rateTitle = tl.metric === "quota"
      ? "额度消耗速率"
      : (showWl ? "消耗速率与 5h 水位" : "消耗速率：实际 vs 理论");
    const dispActRaw = isSingleSegZoom && zoomSeg && segList.length >= 2 ? zoomSeg.actTotal : (tl.summary?.total_spend || 0);
    const dispTheoRaw = isSingleSegZoom && zoomSeg && segList.length >= 2 ? zoomSeg.theoTotal : (tl.summary?.theo_total || 0);
    const dispWasteRaw = isSingleSegZoom && zoomSeg && segList.length >= 2 ? zoomSeg.wasteTotal : (tl.summary?.waste_total || 0);
    const totalDisp = fmtTlVal(dispActRaw, tl.metric, tl.token_unit);
    const theoTotalDisp = fmtTlVal(dispTheoRaw, tl.metric, tl.token_unit);
    const wasteDisp = fmtTlVal(dispWasteRaw, tl.metric, tl.token_unit);
    const showLegendWaste = Number(dispWasteRaw || 0) > 0;
    const avgDisp = fmtTlRate(avgRate, tl.metric, tl.token_unit);
    const theoAvgDisp = fmtTlRate(tl.summary?.theo_avg_rate_per_hour || 0, tl.metric, tl.token_unit);

    const leftModeBtns = [
      ...(hasTheoSeries ? [["theo", "实际vs理论"]] : []),
      ["pulse", "时段波峰"],
      ...(canRelay ? [["relay", "账号接力"]] : [])
    ].map(([id, lbl]) => `<button type="button" class="${leftMode === id ? "active" : ""}" data-tl-lmode="${id}">${lbl}</button>`).join("");

    const relayStyleBtns = isMultiRelay
      ? `<span class="tl-mini-seg" title="切换接力呈现：阶梯逐层向上叠加 或 分号独立泳道">
          <button type="button" class="${relayStyle === "stack" ? "active" : ""}" data-tl-rstyle="stack">阶梯</button>
          <button type="button" class="${relayStyle === "lanes" ? "active" : ""}" data-tl-rstyle="lanes">泳道</button>
        </span>`
      : "";

    const theoStyleBtns = leftMode === "theo" && hasTheoSeries
      ? `<span class="tl-mini-seg" title="切换对照：分段归零（每轮任务从0独立对比贴合度）或 全程累计">
          <button type="button" class="${theoStyle === "seg" ? "active" : ""}" data-tl-tstyle="seg">分段</button>
          <button type="button" class="${theoStyle === "cum" ? "active" : ""}" data-tl-tstyle="cum">累计</button>
        </span>`
      : "";

    const relayCount = relayInfo.handoffs.length;
    const leftLegend = showTheoLeft
      ? `${theoStyleBtns}<span style="color:var(--warn)">┄ 实际 ${esc(totalDisp)}</span><span style="color:var(--ok)">┄ 理论 ${esc(theoTotalDisp)}</span>${showLegendWaste ? `<span style="color:var(--danger)">+${esc(wasteDisp)}</span>` : ""}`
      : isMultiRelay
        ? `${relayStyleBtns}<span>${relayCount ? `${relayCount}次交接 · ` : ""}总 ${esc(totalDisp)}</span>`
        : `<span style="color:var(--warn)">┄ 总累计 ${esc(totalDisp)}</span>`;

    const rightToggle = (hasWlData && hasTheoSeries)
      ? `<span class="tl-mini-seg" title="切换右图：速率对比 或 5h水位线">
          <button type="button" class="${rightMode === "theo" ? "active" : ""}" data-tl-rmode="theo">速率对比</button>
          <button type="button" class="${rightMode === "wl" ? "active" : ""}" data-tl-rmode="wl">5h水位</button>
        </span>`
      : (hasWlData ? `<span class="tl-mini-pill active" style="cursor:default">5h 水位</span>` : "");

    const divergenceHtml = renderDivergenceSectionHtml(activeAnomNodes, tl, metaByKey, pmap);

    return `
      ${legSeqHtml}
      <div class="tl-charts-wrap ${S.timelineLoading ? "is-loading" : ""}" id="tl-charts-wrap">
        <div class="tl-chart-box">
          <div class="tl-chart-hd">
            <div class="tl-chart-hd-l">
              <span class="tl-chart-title">${leftTitle}</span>
              <span class="tl-mini-seg">${leftModeBtns}</span>
            </div>
            <span class="tl-chart-legend">${leftLegend}</span>
          </div>
          ${spendSvg}
        </div>
        <div class="tl-chart-box">
          <div class="tl-chart-hd">
            <div class="tl-chart-hd-l">
              <span class="tl-chart-title">${rateTitle}</span>
              ${rightToggle}
            </div>
            <span class="tl-chart-legend">
              ${showTheoRight
                ? `<span style="color:var(--warn)">┄ 均速 ${esc(avgDisp)}</span><span style="color:var(--ok)">┄ 理想 ${esc(theoAvgDisp)}</span>`
                : `<span>┄ 均速 ${esc(avgDisp)}</span>`}
            </span>
          </div>
          ${rateSvg}
        </div>
      </div>
      ${divergenceHtml}`;
  }

  function renderFourSegBar(item) {
    const waste = Math.max(0, Number(item.waste_tokens || 0));
    const theoIn = Math.max(0, Number(item.theo_input ?? (Number(item.input || 0) - waste)));
    const out = Math.max(0, Number(item.output || 0));
    const ca = Math.max(0, Number(item.cache || 0));
    const sum = Math.max(1, theoIn + out + ca + waste);
    const pct = (v) => (v > 0 ? Math.max(1.2, (v / sum) * 100).toFixed(2) : "0");
    const tip = `健康新增 ${fmtTokens(theoIn)} · 输出 ${fmtTokens(out)} · Cache ${fmtTokens(ca)} · 异常浪费 ${fmtTokens(waste)}`;
    return `
      <div class="four-seg-bar" data-tip="${esc(tip)}">
        ${theoIn > 0 ? `<span class="seg-fresh" style="width:${pct(theoIn)}%"></span>` : ""}
        ${out > 0 ? `<span class="seg-out" style="width:${pct(out)}%"></span>` : ""}
        ${ca > 0 ? `<span class="seg-cache" style="width:${pct(ca)}%"></span>` : ""}
        ${waste > 0 ? `<span class="seg-waste" style="width:${pct(waste)}%"></span>` : ""}
      </div>`;
  }

  function renderDailyMatrixView(pmap) {
    const mat = S.dailyData;
    const toolBar = `
      <div class="daily-toolbar">
        <div class="tl-filters">
          <div class="seg" title="查看最近天数">
            ${[7, 14, 30].map((d) => `<button type="button" class="${S.dailyDays === d ? "active" : ""}" data-daily-days="${d}">${d}天</button>`).join("")}
          </div>
          <button type="button" class="btn sm" data-daily-expand-all="1">全部展开</button>
          <button type="button" class="btn sm" data-daily-expand-all="0">全部收起</button>
        </div>
        <div class="four-seg-legend">
          <span><i style="background:#3b82f6"></i>新增In</span>
          <span><i style="background:#14b8a6"></i>Out</span>
          <span><i style="background:#10b981"></i>Cache</span>
          <span><i style="background:#ef4444"></i>浪费</span>
        </div>
      </div>`;

    if (S.dailyErr) {
      return `${toolBar}<div class="tl-empty" style="color:var(--danger)">加载每日明细失败：${esc(maskText(S.dailyErr, pmap))}</div>`;
    }
    if (!mat) {
      return `${toolBar}<div class="tl-empty">${S.dailyLoading ? "正在汇总各账号每日明细…" : "暂无每日汇总数据"}</div>`;
    }

    const acctChoices = S.acctList.map((a) => ({
      email: a.email,
      name: pubName(a.email, a.display_name, pmap)
    }));
    const claimOptions = acctChoices.map((a) => (
      `<option value="${esc(a.email)}" ${S.claimTargetEmail === a.email ? "selected" : ""}>${esc(a.name)}</option>`
    )).join("");

    const renderDayListHtml = (days, acctKey, isUnattrRow) => {
      if (!days?.length && !isUnattrRow) {
        return `<div class="daily-days-body"><div class="tl-empty" style="padding:10px 6px">近 ${S.dailyDays} 天暂无消耗记录</div></div>`;
      }
      const rowsHtml = (days || []).map((d) => {
        const hitDiff = Number(d.theo_hit_pct || 0) - Number(d.hit_pct || 0);
        const modHtml = (d.top_models || []).map((m) => (
          `<span class="daily-mod-chip">${esc(m.model)} ${fmtTokens(m.fresh)}</span>`
        )).join("");
        const causeHtml = (d.top_causes || []).slice(0, 1).map((c) => (
          `<span class="daily-mod-chip" style="color:var(--danger)">${esc(c.label)} +${fmtUsd(c.waste_usd)}</span>`
        )).join("");
        const wastePill = Number(d.waste_usd || 0) > 0
          ? `<span class="daily-waste-tag">浪费 +${esc(fmtUsd(d.waste_usd))} (+${esc(fmtTokens(d.waste_tokens))})</span>`
          : `<span class="daily-ok-tag">缓存健康</span>`;
        return `
          <div class="daily-day-row">
            <div class="daily-day-top">
              <span class="daily-day-date">${esc(d.date)} · ${d.calls}次 · ${d.conv_count}会话</span>
              <div class="daily-day-stats">
                <span>Fresh <strong>${esc(fmtTokens(d.fresh))}</strong> (含缓存 ${esc(fmtTokens(d.total))})</span>
                <span>实际 <strong>${esc(fmtUsd(d.usd))}</strong> / 理论 <strong>${esc(fmtUsd(d.theo_usd))}</strong></span>
                <span>命中 ${Number(d.hit_pct || 0).toFixed(1)}%${hitDiff > 0.3 ? `→${Number(d.theo_hit_pct || 0).toFixed(1)}%` : ""}</span>
                ${wastePill}
              </div>
            </div>
            ${renderFourSegBar(d)}
            <div class="daily-day-sub">
              <div class="daily-mod-chips">${modHtml}${causeHtml}</div>
              ${d.top_conv ? `<button type="button" class="tl-mini-pill" data-jump-gaps-scope="${esc(acctKey)}" data-jump-gaps-cid="${esc(d.top_conv.cid)}">查看差距对话 →</button>` : ""}
            </div>
          </div>`;
      }).join("");

      let claimHtml = "";
      if (isUnattrRow && (mat.unattributed_cids || []).length && acctChoices.length) {
        const cids = mat.unattributed_cids;
        const previewItems = cids.slice(0, 5).map((u) => `
          <div class="daily-claim-row">
            <span style="min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${esc(safeConvTitle(u.cid, u.title, pmap))} · ${fmtTokens(u.fresh)} (${fmtUsd(u.usd)})</span>
            <button type="button" class="btn sm" data-claim-cid="${esc(u.cid)}" ${S.claimingBusy ? "disabled" : ""}>归入所选账号</button>
          </div>`).join("");
        claimHtml = `
          <div class="daily-claim-box">
            <div class="daily-claim-row">
              <span><strong>未归属历史认领</strong>（共 ${cids.length} 个旧会话无法仅凭时间戳确定账号）：</span>
              <div class="tl-filters">
                <select class="qm-select" id="daily-claim-acct">${claimOptions}</select>
                <button type="button" class="btn sm accent-cta" id="btn-claim-all-unattr" ${S.claimingBusy ? "disabled" : ""}>一键全部认领 (${cids.length})</button>
              </div>
            </div>
            ${previewItems}
          </div>`;
      }
      return `<div class="daily-days-body">${rowsHtml}${claimHtml}</div>`;
    };

    const allCards = [mat.fleet, ...(mat.accounts || [])].filter(Boolean);
    const cardsHtml = allCards.map((row) => {
      const key = row.key;
      const isFleet = Boolean(row.is_fleet);
      const isUn = Boolean(row.is_unattributed);
      const expanded = S.dailyExpandedKeys.has(key);
      const tot = row.totals || {};
      const col = isFleet ? "var(--accent)" : tlColorVar(row.color_idx, isUn);
      const dispName = isFleet ? "全部账号合并" : (isUn ? "未归属历史" : pubName(row.email, row.display_name, pmap));
      const wasteBadge = Number(tot.waste_usd || 0) > 0
        ? `<span class="daily-waste-tag">浪费 +${esc(fmtUsd(tot.waste_usd))}</span>`
        : (Number(tot.calls || 0) > 0 ? `<span class="daily-ok-tag">Hit ${Number(tot.hit_pct || 0).toFixed(1)}%</span>` : "");

      return `
        <div class="daily-acct-card ${isFleet ? "is-fleet" : ""}">
          <button type="button" class="daily-acct-hd" data-daily-toggle="${esc(key)}">
            <div class="daily-acct-l">
              <span class="tl-scope-dot" style="background:${col}"></span>
              <span class="daily-acct-name">${esc(dispName)}</span>
              ${row.is_current ? `<span class="tl-cur-tag">在线</span>` : ""}
              ${wasteBadge}
            </div>
            <div class="daily-acct-metrics">
              <span>Fresh <strong>${esc(fmtTokens(tot.fresh || 0))}</strong></span>
              <span>实际 <strong>${esc(fmtUsd(tot.usd || 0))}</strong> / 理论 <strong>${esc(fmtUsd(tot.theo_usd || 0))}</strong></span>
              <span>${row.days?.length || 0} 天</span>
              ${ico(expanded ? "chevUp" : "chevDown", 12)}
            </div>
          </button>
          ${expanded ? renderDayListHtml(row.days, key, isUn) : ""}
        </div>`;
    }).join("");

    return `${toolBar}<div class="daily-list">${cardsHtml}</div>`;
  }

  function renderStepSparklineSvg(steps) {
    if (!steps?.length) return `<div class="tl-empty" style="padding:8px">无步骤级记录</div>`;
    const W = 480, H = 68, pL = 6, pR = 6, pT = 8, pB = 10;
    const plotW = W - pL - pR;
    const plotH = H - pT - pB;
    const baseY = pT + plotH;
    const n = steps.length;
    const maxVal = Math.max(1000, ...steps.map((s) => Number(s.in_t || 0) + Number(s.out_t || 0)));
    const ptsAct = steps.map((s, i) => ({
      x: n === 1 ? (pL + plotW / 2) : (pL + (i / (n - 1)) * plotW),
      y: baseY - Math.min(1, (Number(s.in_t || 0) + Number(s.out_t || 0)) / maxVal) * plotH
    }));
    const ptsTheo = steps.map((s, i) => ({
      x: ptsAct[i].x,
      y: baseY - Math.min(1, (Number(s.theo_in || 0) + Number(s.out_t || 0)) / maxVal) * plotH
    }));
    const linePath = (pts) => pts.map((p, idx) => `${idx === 0 ? "M" : "L"} ${p.x.toFixed(1)},${p.y.toFixed(1)}`).join(" ");
    const gapPoly = n >= 2
      ? `${linePath(ptsAct)} ${[...ptsTheo].reverse().map((p) => `L ${p.x.toFixed(1)},${p.y.toFixed(1)}`).join(" ")} Z`
      : "";
    const spikes = steps.map((s, i) => {
      if (!s.is_spike && Number(s.waste_in || 0) < 10000) return "";
      const p = ptsAct[i];
      return `<circle cx="${p.x.toFixed(1)}" cy="${p.y.toFixed(1)}" r="${s.is_spike ? 3.2 : 2.3}" fill="var(--danger)" stroke="var(--surface)" stroke-width="0.9"/>`;
    }).join("");
    return `
      <svg class="gap-spark-svg" viewBox="0 0 ${W} ${H}" role="img" aria-label="步骤级实际vs理论曲线">
        <line x1="${pL}" y1="${baseY}" x2="${W - pR}" y2="${baseY}" class="tl-axis-line"/>
        ${gapPoly ? `<path d="${gapPoly}" class="tl-gap-diff-area"/>` : ""}
        ${n >= 2 ? `<path d="${linePath(ptsTheo)}" class="tl-theo-line"/>` : `<circle cx="${ptsTheo[0].x.toFixed(1)}" cy="${ptsTheo[0].y.toFixed(1)}" r="2.5" fill="var(--ok)"/>`}
        ${n >= 2 ? `<path d="${linePath(ptsAct)}" class="tl-spend-line" stroke="var(--warn)"/>` : `<circle cx="${ptsAct[0].x.toFixed(1)}" cy="${ptsAct[0].y.toFixed(1)}" r="2.5" fill="var(--warn)"/>`}
        ${spikes}
      </svg>`;
  }

  function renderGapsLeaderboardView(pmap) {
    const rep = S.gapsData;
    const causeFilters = [
      ["all", "全部"],
      ["hard_anomalies", "真实异常≤5m"],
      ["model_switch", "模型切换"],
      ["idle_ttl_300s", "5m-1h闲置"],
      ["boundary_cut", "边界重切"],
      ["cold_reload", "冷重装"],
      ["cache_evict", "高频驱逐"]
    ];
    const bar = `
      <div class="daily-toolbar">
        <div class="tl-filters">
          <div class="seg" title="扫描对话时间范围">
            ${[["24h", "24h"], ["7d", "7d"], ["30d", "30d"], ["all", "全部"]].map(([rk, lbl]) => (
              `<button type="button" class="${S.gapsRangeKey === rk ? "active" : ""}" data-gaps-range="${rk}">${lbl}</button>`
            )).join("")}
          </div>
          <div class="seg" title="按根因筛选异常对话">
            ${causeFilters.map(([ck, lbl]) => (
              `<button type="button" class="${S.gapsCauseFilter === ck ? "active" : ""}" data-gaps-cause="${ck}">${lbl}</button>`
            )).join("")}
          </div>
        </div>
      </div>`;

    if (S.gapsErr) {
      return `${bar}<div class="tl-empty" style="color:var(--danger)">加载差距榜失败：${esc(maskText(S.gapsErr, pmap))}</div>`;
    }
    if (!rep) {
      return `${bar}<div class="tl-empty">${S.gapsLoading ? "正在分析各对话缓存差距与 Prompt…" : "暂无分析数据"}</div>`;
    }
    const convs = rep.conversations || [];
    if (!convs.length) {
      return `${bar}<div class="tl-empty">当前筛选条件内未发现明显缓存浪费对话</div>`;
    }

    const summaryLine = `
      <div class="tl-insight-bar">
        <span class="tl-insight-lead"><span class="tl-insight-dot" style="background:var(--danger)"></span><span>共分析 <strong>${rep.total_conversations}</strong> 个对话 · 总实际 <strong>${esc(fmtUsd(rep.total_act_usd))}</strong> · 总缓存浪费 <strong style="color:var(--danger)">+${esc(fmtUsd(rep.total_waste_usd))}</strong> (+${esc(fmtTokens(rep.total_waste_tokens))})</span></span>
        <span class="tl-insight-chips"><span class="tl-insight-chip">点击任意对话展开步骤曲线与 Prompt</span></span>
      </div>`;

    const acctOptionsFor = (curKey) => [
      `<option value="__clear__" ${curKey === "__unattributed__" ? "selected" : ""}>自动归属</option>`,
      ...S.acctList.map((a) => `<option value="${esc(a.email)}" ${curKey === a.email ? "selected" : ""}>${esc(pubName(a.email, a.display_name, pmap))}</option>`)
    ].join("");

    const cardsHtml = convs.map((c, idx) => {
      const isOpen = S.gapsSelectedCid === c.cid;
      const acctDisp = c.is_unattributed ? "未归属" : pubName(c.account_key, c.account_name, pmap);
      const col = tlColorVar(c.account_color_idx, c.is_unattributed);
      const detail = isOpen ? S.gapsDetailCache[c.cid] : null;
      let detailHtml = "";
      if (isOpen) {
        if (S.gapsDetailLoadingCid === c.cid && !detail) {
          detailHtml = `<div class="gap-detail"><div class="tl-empty" style="padding:10px">正在提取步骤曲线与涉及 Prompt…</div></div>`;
        } else if (detail) {
          const ov = detail.overview || {};
          const prompts = detail.prompts || [];
          const sortedPrompts = [...prompts].sort((a, b) => (b.waste_in - a.waste_in) || (a.prompt_idx - b.prompt_idx));
          const promptCardsHtml = sortedPrompts.slice(0, 12).map((p) => {
            const pCauses = Object.entries(p.causes || {})
              .sort((x, y) => y[1] - x[1])
              .slice(0, 2)
              .map(([ck]) => `<span class="daily-mod-chip" style="color:var(--danger)">${esc(causeLabel(ck))}</span>`)
              .join("");
            return `
              <div class="prompt-card ${p.waste_in > 0 ? "has-waste" : ""}">
                <div class="prompt-card-hd">
                  <span>第 ${p.prompt_idx + 1} 轮 · ${esc(fmtTime(p.ts_ms))} · ${p.calls}次调用</span>
                  <span>${p.waste_in > 0 ? `<strong style="color:var(--danger)">浪费 +${esc(fmtTokens(p.waste_in))} (${esc(fmtUsd(p.waste_usd))})</strong>` : `<span style="color:var(--ok)">无额外浪费</span>`} ${pCauses}</span>
                </div>
                <div class="prompt-card-txt">${esc(safePromptText(p.text, pmap))}</div>
              </div>`;
          }).join("") || `<div class="tl-empty" style="padding:8px">未提取到用户输入记录</div>`;

          detailHtml = `
            <div class="gap-detail">
              <div class="gap-spark-box">
                <div class="daily-day-sub">
                  <span>步骤级 Fresh 走势（<strong style="color:var(--warn)">实线 实际</strong> vs <strong style="color:var(--ok)">绿虚线 理论命中</strong> · 峰值突发 ${Number(ov.max_mult || 1).toFixed(1)}x）</span>
                  <span>共 ${detail.steps?.length || 0} 步</span>
                </div>
                ${renderStepSparklineSvg(detail.steps || [])}
              </div>
              <div class="prompt-list">${promptCardsHtml}</div>
            </div>`;
        }
      }

      return `
        <div class="gap-card ${isOpen ? "is-open" : ""}">
          <div class="gap-hd" data-gap-cid="${esc(c.cid)}">
            <div class="gap-title-row">
              <div class="gap-title-l">
                <span class="gap-rank">#${idx + 1}</span>
                <span class="gap-title">${esc(safeConvTitle(c.cid, c.title, pmap))}</span>
              </div>
              <div class="tl-filters">
                <span class="tl-scope-pill" style="height:22px;padding:0 7px;font-size:10.5px"><span class="tl-scope-dot" style="background:${col}"></span>${esc(acctDisp)}</span>
                <select class="qm-select" style="height:22px;font-size:10.5px" data-gap-assign-cid="${esc(c.cid)}" title="重新归属或认领该对话账号">${acctOptionsFor(c.account_key)}</select>
              </div>
            </div>
            <div class="gap-meta-row">
              <span>${c.calls}次 · ${esc(fmtTime(c.last_ts_ms))} · 命中 ${Number(c.hit_pct || 0).toFixed(1)}%→<strong>${Number(c.theo_hit_pct || 0).toFixed(1)}%</strong></span>
              <span>实际 <strong>${esc(fmtUsd(c.act_usd))}</strong> / 理论 <strong>${esc(fmtUsd(c.theo_usd))}</strong> · ${c.waste_tokens > 0 ? `<span class="daily-waste-tag">+${esc(fmtUsd(c.waste_usd))} (+${esc(fmtTokens(c.waste_tokens))})</span>` : `<span class="daily-ok-tag">健康</span>`} ${c.primary_cause ? `<span class="daily-mod-chip">${esc(c.primary_cause_label)}</span>` : ""} ${Number(c.max_mult || 1) >= 1.8 ? `<span class="daily-mod-chip" style="color:var(--warn)">${c.max_mult}x突发</span>` : ""}</span>
            </div>
          </div>
          ${detailHtml}
        </div>`;
    }).join("");

    return `${bar}${summaryLine}<div class="gaps-list">${cardsHtml}</div>`;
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
              <span class="tl-sub">支持单/全账号双曲线对照、每日明细及缓存差距 Prompt 取证</span>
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
      : S.timelineScope === "__unattributed__"
        ? "未归属历史"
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

    const sm = tl?.summary || {};
    const missBadge = Number(sm.miss_events || 0) > 0 ? `<span class="tl-subtab-badge">${sm.miss_events}</span>` : "";
    const unattrBadge = Number(sm.unattributed_cids_count || 0) > 0 ? `<span class="tl-subtab-badge">${sm.unattributed_cids_count}</span>` : "";

    const curKindKey = S.timelineMetric === "quota" ? "quota" : `tokens:${S.timelineTokenUnit}`;
    const isDayOn = S.timelineGranularity === "day" || S.timelineRange === "14d" || S.timelineRange === "30d";
    const dayToggleHtml = (S.timelineSubtab === "curves" && S.timelineMetric === "tokens" && S.timelineRange !== "14d" && S.timelineRange !== "30d")
      ? `<button type="button" class="tl-mini-pill ${isDayOn ? "active" : ""}" data-tl-day="1" title="按自然日统计柱点">按天</button>`
      : "";

    let bodyHtml = "";
    if (S.timelineSubtab === "daily") {
      bodyHtml = renderDailyMatrixView(pmap);
    } else if (S.timelineSubtab === "gaps") {
      bodyHtml = renderGapsLeaderboardView(pmap);
    } else if (S.timelineErr) {
      bodyHtml = `<div class="tl-empty" style="color:var(--danger)">加载失败：${esc(maskText(S.timelineErr, pmap))}</div>`;
    } else if (!tl) {
      bodyHtml = `<div class="tl-empty">正在聚合时间线数据…</div>`;
    } else {
      const tt = sm.token_totals || {};
      const hasWaste = tl.metric === "tokens" && Number(sm.waste_total || 0) > 0 && tl.token_unit !== "total";
      const totalSub = tl.metric === "quota"
        ? `约 ${(Number(sm.total_spend || 0) / 100).toFixed(2)} 个 5h 满池`
        : hasWaste
          ? `<span class="kpi-theo">理论 ${esc(fmtTlVal(sm.theo_total || 0, tl.metric, tl.token_unit))}</span> · <span class="kpi-waste">多花 +${esc(fmtTlVal(sm.waste_total, tl.metric, tl.token_unit))} (${Number(sm.waste_pct || 0).toFixed(0)}%)</span>`
          : `In ${esc(fmtTokens(tt.input || 0))} · Out ${esc(fmtTokens(tt.output || 0))} · ${esc(fmtUsd(tt.usd || 0))}`;

      const avgSub = hasWaste && Number(sm.theo_avg_rate_per_hour || 0) > 0
        ? `理想 ${fmtTlRate(sm.theo_avg_rate_per_hour, tl.metric, tl.token_unit)} · 峰值 ${fmtTlRate(sm.peak_rate_per_hour || 0, tl.metric, tl.token_unit)}`
        : `峰值 ${fmtTlRate(sm.peak_rate_per_hour || 0, tl.metric, tl.token_unit)} · ${fmtTlRatePerMin(sm.avg_rate_per_hour || 0, tl.metric, tl.token_unit)}`;

      const activeDurStr = fmtDurationSec(sm.active_duration_sec || 0);
      let kpi3Lbl = "缓存命中效率";
      let kpi3Val = Number(sm.cache_hit_pct || 0) > 0 ? `Cache ${Number(sm.cache_hit_pct).toFixed(1)}%` : `${tt.calls || 0} 次调用`;
      let kpi3Sub = Number(sm.miss_events || 0) > 0
        ? `理论应达 ${Number(sm.theo_cache_hit_pct || 0).toFixed(1)}% · 异常 ${sm.miss_events} 次`
        : (Number(sm.tokens_per_full_cycle || 0) > 0
            ? `单轮 5h 约 ${fmtTlVal(sm.tokens_per_full_cycle, tl.metric, tl.token_unit)}`
            : `活跃 ${activeDurStr} · 均 ${fmtTokens(sm.avg_tokens_per_call || 0)}/次`);
      if (tl.metric === "quota") {
        kpi3Lbl = "活跃时长与峰值";
        kpi3Val = fmtTlRate(sm.peak_rate_per_hour || 0, tl.metric, tl.token_unit);
        kpi3Sub = `活跃 ${activeDurStr} · 接力 ${sm.account_handoffs || 0} 次`;
      }

      let kpi4Html = "";
      if (tl.metric !== "tokens") {
        kpi4Html = `
          <div class="tl-kpi">
            <span class="tl-kpi-lbl">${tl.scope === "all" ? "最近速率" : "占全部账号"}</span>
            <span class="tl-kpi-val">${tl.scope === "all" ? esc(fmtTlRate(sm.latest_rate_per_hour || 0, tl.metric, tl.token_unit)) : `${Number(sm.scope_share_pct || 0).toFixed(1)}%`}</span>
            <span class="tl-kpi-sub">${tl.scope === "all" ? `已归因 ${Number(sm.attributed_pct ?? 100).toFixed(0)}%` : `${sm.active_buckets || 0} 个活跃时段`}</span>
          </div>`;
      }

      const shares = (tl.account_shares || []);
      let sharesHtml = "";
      if (tl.scope === "all" && shares.length > 1) {
        const segs = shares.map((sh) => {
          const m = metaByKey.get(sh.key);
          const col = m ? m.color : tlColorVar(sh.color_idx, sh.is_unattributed);
          const lbl = m ? m.name : pubName(sh.email, sh.display_name, pmap);
          const sid = m ? m.spotId : (sh.is_unattributed ? "un" : "");
          return `<div class="tl-share-seg" ${sid ? `data-relay-acct="${esc(sid)}"` : ""} style="width:${Math.max(0.5, sh.pct)}%;background:${col}" data-tip="${esc(lbl + " · " + fmtTlVal(sh.value, tl.metric, tl.token_unit) + " (" + sh.pct + "%)")}"></div>`;
        }).join("");

        const chips = shares.map((sh) => {
          const m = metaByKey.get(sh.key);
          const col = m ? m.color : tlColorVar(sh.color_idx, sh.is_unattributed);
          const lbl = m ? m.name : pubName(sh.email, sh.display_name, pmap);
          const sid = m ? m.spotId : (sh.is_unattributed ? "un" : "");
          const aIdx = m ? m.acctIdx : -1;
          const clickable = !sh.is_unattributed && aIdx >= 0;
          return `<button type="button" class="tl-share-chip" ${sid ? `data-relay-acct="${esc(sid)}"` : ""} ${clickable ? `data-tl-scope-idx="${aIdx}"` : `data-tl-subtab="daily"`}>
            <span class="tl-scope-dot" style="background:${col}"></span>
            <span class="tl-share-chip-name">${esc(lbl)}</span>
            <span>${sh.pct}%</span>
          </button>`;
        }).join("");

        sharesHtml = `
          <div class="tl-shares">
            <div class="tl-share-bar">${segs}</div>
            <div class="tl-share-legend">${chips}</div>
          </div>`;
      }

      const chartsHtml = renderTimelineCharts(tl, pmap);
      bodyHtml = `
        <div class="tl-kpis${tl.metric === "tokens" ? " is-3" : ""}">
          <div class="tl-kpi">
            <span class="tl-kpi-lbl">${tl.metric === "quota" ? "累计额度消耗" : "实际消耗总量"}</span>
            <span class="tl-kpi-val">${esc(fmtTlVal(sm.total_spend || 0, tl.metric, tl.token_unit))}</span>
            <span class="tl-kpi-sub">${totalSub}</span>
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
          ${kpi4Html}
        </div>
        ${sharesHtml}
        <div class="tl-hover-bar" id="tl-hover-readout">${renderHoverReadoutHtml(tl, S.timelineHoverIdx, pmap)}</div>
        ${chartsHtml}`;
    }

    return `
      <section class="tl-card" id="tl-panel">
        <div class="tl-head">
          <div class="tl-head-left">
            <span class="tl-title-ico">${ico("chart", 15)}</span>
            <span class="mx-title">消耗与缓存诊断 · ${esc(scopeLabel)}</span>
            <div class="tl-subtab-list">
              <button type="button" class="tl-subtab-btn ${S.timelineSubtab === "curves" ? "active" : ""}" data-tl-subtab="curves">曲线对照</button>
              <button type="button" class="tl-subtab-btn ${S.timelineSubtab === "daily" ? "active" : ""}" data-tl-subtab="daily">每日明细 ${unattrBadge}</button>
              <button type="button" class="tl-subtab-btn ${S.timelineSubtab === "gaps" ? "active" : ""}" data-tl-subtab="gaps">异常对话 ${missBadge}</button>
            </div>
          </div>
          <div class="tl-head-right">
            <button type="button" class="tl-toggle-btn" id="btn-tl-toggle">收起 ${ico("chevUp", 12)}</button>
          </div>
        </div>
        <div class="tl-controls">
          <div class="tl-scope-row">${scopePills}</div>
          ${S.timelineSubtab === "curves" ? `<div class="tl-filters">
            <div class="seg" title="展示口径">
              ${[["tokens:fresh", "有效Token"], ["tokens:total", "含缓存"], ["tokens:usd", "等效$"], ["quota", "额度%"]].map(([id, lbl]) => (
                `<button type="button" class="${curKindKey === id ? "active" : ""}" data-tl-kind="${id}">${lbl}</button>`
              )).join("")}
            </div>
            ${dayToggleHtml}
            <div class="seg" title="时间范围">
              ${["1h", "6h", "24h", "7d", "14d", "30d"].map((rk) => (
                `<button type="button" class="${S.timelineRange === rk ? "active" : ""}" data-tl-range="${rk}">${rk}</button>`
              )).join("")}
            </div>
          </div>` : ""}
        </div>
        ${bodyHtml}
      </section>`;
  }

  function applyRelaySpotlight(acctKey, legIdx = "") {
    const panel = document.getElementById("tl-panel");
    const wrap = document.getElementById("tl-charts-wrap");
    if (!panel || !wrap) return;
    const key = String(acctKey || "");
    const leg = String(legIdx || "");
    if (wrap.dataset.relayFocus === key && wrap.dataset.relayLegFocus === leg) return;
    wrap.dataset.relayFocus = key;
    wrap.dataset.relayLegFocus = leg;
    wrap.classList.toggle("has-relay-focus", Boolean(key));
    panel.querySelectorAll("[data-relay-acct]").forEach((el) => {
      el.classList.toggle("is-spot", Boolean(key && el.dataset.relayAcct === key));
    });
    panel.querySelectorAll("[data-leg-spot]").forEach((el) => {
      el.classList.toggle("is-on", Boolean(leg && el.dataset.legSpot === leg));
    });
    panel.querySelectorAll("[data-relay-leg]").forEach((el) => {
      el.classList.toggle("is-leg-spot", Boolean(leg && el.dataset.relayLeg === leg));
    });
  }

  function syncTimelineHoverDom(idx) {
    const wrap = document.getElementById("tl-charts-wrap");
    if (!wrap || !S.timelineData) return;
    const node = S.timelineLayout?.pointsMap?.get(idx);
    const segPt = S.timelineLayout?.segFocusMap?.get(idx);

    wrap.querySelectorAll("[data-tl-xhair]").forEach((line) => {
      if (node) {
        const isR = line.dataset.tlXhair === "rate";
        const xVal = (isR && Number.isFinite(node.rx) ? node.rx : node.cx).toFixed(1);
        line.setAttribute("x1", xVal);
        line.setAttribute("x2", xVal);
        line.classList.add("is-on");
      } else {
        line.classList.remove("is-on");
      }
    });

    wrap.querySelectorAll("[data-tl-seg-xhair]").forEach((line) => {
      const sid = Number(line.dataset.tlSegXhair);
      if (segPt && segPt.segId === sid) {
        const xv = segPt.cx.toFixed(1);
        line.setAttribute("x1", xv);
        line.setAttribute("x2", xv);
        line.classList.add("is-on");
      } else {
        line.classList.remove("is-on");
      }
    });

    const moveDot = (sel, xVal, cy, fillCol, isHalo = false) => {
      wrap.querySelectorAll(sel).forEach((el) => {
        if (node && Number.isFinite(xVal) && Number.isFinite(cy)) {
          el.setAttribute("cx", xVal.toFixed(1));
          el.setAttribute("cy", cy.toFixed(1));
          if (fillCol) el.setAttribute(isHalo ? "stroke" : "fill", fillCol);
          el.classList.add("is-on");
        } else {
          el.classList.remove("is-on");
        }
      });
    };

    wrap.querySelectorAll("[data-tl-seg-halo]").forEach((el) => {
      const sid = Number(el.dataset.tlSegHalo);
      if (segPt && segPt.segId === sid) {
        el.setAttribute("cx", segPt.cx.toFixed(1));
        el.setAttribute("cy", segPt.actY.toFixed(1));
        el.setAttribute("stroke", "var(--warn)");
        el.classList.add("is-on");
      } else {
        el.classList.remove("is-on");
      }
    });
    wrap.querySelectorAll("[data-tl-seg-act]").forEach((el) => {
      const sid = Number(el.dataset.tlSegAct);
      if (segPt && segPt.segId === sid) {
        el.setAttribute("cx", segPt.cx.toFixed(1));
        el.setAttribute("cy", segPt.actY.toFixed(1));
        el.classList.add("is-on");
      } else {
        el.classList.remove("is-on");
      }
    });
    wrap.querySelectorAll("[data-tl-seg-theo]").forEach((el) => {
      const sid = Number(el.dataset.tlSegTheo);
      if (segPt && segPt.segId === sid) {
        el.setAttribute("cx", segPt.cx.toFixed(1));
        el.setAttribute("cy", segPt.theoY.toFixed(1));
        el.classList.add("is-on");
      } else {
        el.classList.remove("is-on");
      }
    });

    const rx = Number.isFinite(node?.rx) ? node.rx : node?.cx;
    const isAllRate = S.timelineData?.scope === "all" && (S.timelineData?.account_shares || []).length >= 2;
    const rateCol = S.tlRightMode === "theo" && !isAllRate ? "var(--warn)" : node?.col;
    moveDot("[data-tl-focus='spend']", node?.cx, node?.leftFocusY, node?.leftFocusCol || node?.col, false);
    moveDot("[data-tl-focus-halo='spend']", node?.cx, node?.leftFocusY, node?.leftFocusCol || node?.col, true);
    moveDot("[data-tl-focus='cum']", node?.cx, node?.cumFocusY, null, false);
    moveDot("[data-tl-focus='theo']", node?.cx, node?.theoFocusY, null, false);
    moveDot("[data-tl-focus='rate']", rx, node?.smoothY, rateCol, false);
    moveDot("[data-tl-focus-halo='rate']", rx, node?.smoothY, rateCol, true);
  }

  function clearTimelineHoverState() {
    S.timelineHoverIdx = -1;
    S.tlSelectedAnomalyIdx = -1;
    S.tlAnomalyShowAll = false;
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
    const notesHtml = info.release_notes
      ? renderReleaseNotesHtml(info.release_notes, info.repo_url || DEFAULT_REPO_URL)
      : "";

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
        <div class="modal-dialog upd-dialog" role="dialog" aria-modal="true" aria-label="插件版本与更新">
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
          ${notesHtml ? `<div class="upd-notes">${notesHtml}</div>` : ""}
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
        timeline_range: S.timelineRange,
        timeline_granularity: S.timelineGranularity,
        timeline_subtab: S.timelineSubtab,
        timeline_show_theo: S.timelineShowTheo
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
          range_key: S.timelineRange,
          granularity: S.timelineGranularity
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

  async function fetchDailyMatrix(silent = false) {
    if (!S.timelineOpen) return;
    const reqId = ++S.dailySeq;
    if (!silent) {
      S.dailyLoading = true;
      S.dailyErr = "";
      if (!anyModalOpen()) render();
    }
    try {
      const res = await app.callServerTool({
        name: "get_account_daily_breakdown",
        arguments: { days: S.dailyDays, scope: S.timelineScope }
      });
      if (reqId !== S.dailySeq) return;
      if (res?.isError) {
        S.dailyErr = res.content?.[0]?.text || "每日明细加载失败";
      } else if (res?.structuredContent) {
        S.dailyData = res.structuredContent;
        S.dailyErr = "";
        S.dailyLastFetchAt = Date.now();
      }
    } catch (e) {
      if (reqId !== S.dailySeq) return;
      S.dailyErr = String(e?.message || e);
    } finally {
      if (reqId === S.dailySeq) {
        S.dailyLoading = false;
        if (!anyModalOpen()) render();
      }
    }
  }

  async function fetchGapsReport(silent = false) {
    if (!S.timelineOpen) return;
    const reqId = ++S.gapsSeq;
    if (!silent) {
      S.gapsLoading = true;
      S.gapsErr = "";
      if (!anyModalOpen()) render();
    }
    try {
      const res = await app.callServerTool({
        name: "get_cache_gap_report",
        arguments: {
          scope: S.timelineScope,
          range_key: S.gapsRangeKey,
          cause_filter: S.gapsCauseFilter,
          limit: 25
        }
      });
      if (reqId !== S.gapsSeq) return;
      if (res?.isError) {
        S.gapsErr = res.content?.[0]?.text || "差距榜加载失败";
      } else if (res?.structuredContent) {
        S.gapsData = res.structuredContent;
        S.gapsErr = "";
        S.gapsLastFetchAt = Date.now();
      }
    } catch (e) {
      if (reqId !== S.gapsSeq) return;
      S.gapsErr = String(e?.message || e);
    } finally {
      if (reqId === S.gapsSeq) {
        S.gapsLoading = false;
        if (!anyModalOpen()) render();
      }
    }
  }

  async function fetchConversationDetail(cid) {
    if (!cid) return;
    S.gapsDetailLoadingCid = cid;
    if (!anyModalOpen()) render();
    try {
      const res = await app.callServerTool({
        name: "get_conversation_gap_detail",
        arguments: { cid }
      });
      if (res?.structuredContent?.found) {
        S.gapsDetailCache[cid] = res.structuredContent;
      }
    } catch {} finally {
      if (S.gapsDetailLoadingCid === cid) S.gapsDetailLoadingCid = "";
      if (!anyModalOpen()) render();
    }
  }

  async function assignConversationsAccount(cids, email) {
    if (!cids?.length || S.claimingBusy) return;
    S.claimingBusy = true;
    render();
    try {
      const res = await app.callServerTool({
        name: "set_conversation_account",
        arguments: { cids, email }
      });
      if (res?.isError) {
        showToast(res.content?.[0]?.text || "认领失败");
        return;
      }
      cids.forEach((cid) => delete S.gapsDetailCache[cid]);
      showToast(email === "__clear__" ? "已恢复自动归属" : `已认领 ${cids.length} 个对话`);
      await Promise.all([
        fetchTimeline(true),
        S.timelineSubtab === "daily" ? fetchDailyMatrix(true) : Promise.resolve(),
        S.timelineSubtab === "gaps" ? fetchGapsReport(true) : Promise.resolve()
      ]);
      if (S.gapsSelectedCid && cids.includes(S.gapsSelectedCid)) {
        await fetchConversationDetail(S.gapsSelectedCid);
      }
    } finally {
      S.claimingBusy = false;
      render();
    }
  }

  function refreshActiveSubtab(silent = false) {
    if (!S.timelineOpen) return;
    fetchTimeline(silent);
    if (S.timelineSubtab === "daily") fetchDailyMatrix(silent);
    else if (S.timelineSubtab === "gaps") fetchGapsReport(silent);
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
      refreshActiveSubtab(Boolean(S.timelineData));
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
          refreshActiveSubtab(Boolean(S.timelineData));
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

  root.addEventListener("change", (e) => {
    const sel = e.target;
    if (!sel) return;
    if (sel.id === "daily-claim-acct") {
      S.claimTargetEmail = sel.value;
      return;
    }
    if (sel.dataset?.gapAssignCid) {
      assignConversationsAccount([sel.dataset.gapAssignCid], sel.value);
    }
  });

  root.addEventListener("click", async (e) => {
    const btn = e.target.closest("button");
    const segCandidate = e.target.closest?.("[data-tl-seg]");
    const segHitEl = segCandidate?.dataset?.tlSeg !== undefined ? segCandidate : (btn?.dataset?.tlSeg !== undefined ? btn : null);
    if (segHitEl) {
      const nextSeg = Number(segHitEl.dataset.tlSeg);
      S.tlTheoStyle = "seg";
      S.tlTheoSegIdx = nextSeg < 0 ? -1 : (S.tlTheoSegIdx === nextSeg ? -1 : nextSeg);
      S.tlSelectedAnomalyIdx = -1;
      S.tlAnomalyShowAll = false;
      clearTimelineHoverState();
      render();
      return;
    }
    const anomCandidate = e.target.closest?.("[data-tl-anom]");
    const anomHitEl = anomCandidate?.dataset?.tlAnom !== undefined ? anomCandidate : (btn?.dataset?.tlAnom !== undefined ? btn : null);
    if (anomHitEl) {
      const nextAnom = Number(anomHitEl.dataset.tlAnom);
      if (Number.isInteger(nextAnom)) {
        const wasOpen = !S.tlAnomalyShowAll && S.tlSelectedAnomalyIdx === nextAnom;
        S.tlAnomalyShowAll = false;
        S.tlSelectedAnomalyIdx = wasOpen ? -1 : nextAnom;
        S.timelineHoverIdx = S.tlSelectedAnomalyIdx;
        render();
      }
      return;
    }
    if (btn?.dataset?.tlAnomAll !== undefined) {
      S.tlAnomalyShowAll = !S.tlAnomalyShowAll;
      if (!S.tlAnomalyShowAll) S.tlSelectedAnomalyIdx = -1;
      render();
      return;
    }
    if (btn?.dataset?.tlAnomClose !== undefined) {
      S.tlSelectedAnomalyIdx = -1;
      S.tlAnomalyShowAll = false;
      render();
      return;
    }
    if (!btn) {
      const gapRow = e.target.closest?.("[data-gap-cid]");
      if (gapRow && e.target.tagName !== "SELECT" && e.target.tagName !== "OPTION") {
        const cid = gapRow.dataset.gapCid;
        S.gapsSelectedCid = S.gapsSelectedCid === cid ? "" : cid;
        render();
        if (S.gapsSelectedCid && !S.gapsDetailCache[S.gapsSelectedCid]) {
          fetchConversationDetail(S.gapsSelectedCid);
        }
      }
      return;
    }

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
      if (S.timelineOpen) refreshActiveSubtab(!S.timelineData ? false : true);
      return;
    }
    if (btn.dataset.tlSubtab) {
      const nextTab = btn.dataset.tlSubtab;
      if (nextTab !== S.timelineSubtab || !S.timelineOpen) {
        S.timelineOpen = true;
        S.timelineSubtab = nextTab;
        S.timelineDirty = true;
        clearTimelineHoverState();
        render();
        saveTimelinePrefs();
        if (nextTab === "daily") fetchDailyMatrix(Boolean(S.dailyData));
        else if (nextTab === "gaps") fetchGapsReport(Boolean(S.gapsData));
        else fetchTimeline(Boolean(S.timelineData));
      }
      return;
    }
    if (btn.dataset.tlScopeIdx !== undefined) {
      const idx = Number(btn.dataset.tlScopeIdx);
      const nextScope = idx < 0 ? "all" : (S.acctList[idx]?.email || "all");
      if (nextScope !== S.timelineScope || !S.timelineOpen) {
        S.timelineOpen = true;
        S.timelineScope = nextScope;
        S.timelineDirty = true;
        S.tlTheoSegIdx = -1;
        clearTimelineHoverState();
        saveTimelinePrefs();
        refreshActiveSubtab(false);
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
        await refreshActiveSubtab(false);
      }
      requestAnimationFrame(() => document.getElementById("tl-panel")?.scrollIntoView?.({ behavior: "smooth", block: "nearest" }));
      return;
    }
    if (btn.dataset.tlKind) {
      const k = btn.dataset.tlKind;
      const nextMetric = k === "quota" ? "quota" : "tokens";
      const nextUnit = k.startsWith("tokens:") ? k.split(":")[1] : S.timelineTokenUnit;
      if (nextMetric !== S.timelineMetric || nextUnit !== S.timelineTokenUnit) {
        S.timelineMetric = nextMetric;
        S.timelineTokenUnit = nextUnit;
        S.timelineDirty = true;
        S.tlTheoSegIdx = -1;
        clearTimelineHoverState();
        saveTimelinePrefs();
        fetchTimeline(false);
      }
      return;
    }
    if (btn.dataset.tlDay) {
      S.timelineGranularity = S.timelineGranularity === "day" ? "auto" : "day";
      S.timelineDirty = true;
      S.tlTheoSegIdx = -1;
      clearTimelineHoverState();
      saveTimelinePrefs();
      fetchTimeline(false);
      return;
    }
    if (btn.dataset.tlRange) {
      if (btn.dataset.tlRange !== S.timelineRange) {
        S.timelineRange = btn.dataset.tlRange;
        S.timelineDirty = true;
        S.tlTheoSegIdx = -1;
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
    if (btn.dataset.tlRmode) {
      if (btn.dataset.tlRmode !== S.tlRightMode) {
        S.tlRightMode = btn.dataset.tlRmode;
        render();
      }
      return;
    }
    if (btn.dataset.tlRstyle) {
      if (btn.dataset.tlRstyle !== S.tlRelayStyle) {
        S.tlRelayStyle = btn.dataset.tlRstyle;
        render();
      }
      return;
    }
    if (btn.dataset.tlTstyle) {
      if (btn.dataset.tlTstyle !== S.tlTheoStyle) {
        S.tlTheoStyle = btn.dataset.tlTstyle;
        S.tlTheoSegIdx = -1;
        clearTimelineHoverState();
        render();
      }
      return;
    }
    if (btn.dataset.dailyDays) {
      const d = Number(btn.dataset.dailyDays);
      if (d && d !== S.dailyDays) {
        S.dailyDays = d;
        fetchDailyMatrix(false);
      }
      return;
    }
    if (btn.dataset.dailyToggle) {
      const k = btn.dataset.dailyToggle;
      if (S.dailyExpandedKeys.has(k)) S.dailyExpandedKeys.delete(k);
      else S.dailyExpandedKeys.add(k);
      render();
      return;
    }
    if (btn.dataset.dailyExpandAll !== undefined) {
      if (btn.dataset.dailyExpandAll === "1") {
        S.dailyExpandedKeys.add("all");
        (S.dailyData?.accounts || []).forEach((a) => S.dailyExpandedKeys.add(a.key));
      } else {
        S.dailyExpandedKeys.clear();
      }
      render();
      return;
    }
    if (btn.id === "btn-claim-all-unattr") {
      const cids = (S.dailyData?.unattributed_cids || []).map((u) => u.cid).filter(Boolean);
      if (cids.length && S.claimTargetEmail) {
        await assignConversationsAccount(cids, S.claimTargetEmail);
      }
      return;
    }
    if (btn.dataset.claimCid) {
      if (S.claimTargetEmail) {
        await assignConversationsAccount([btn.dataset.claimCid], S.claimTargetEmail);
      }
      return;
    }
    if (btn.dataset.gapsRange) {
      if (btn.dataset.gapsRange !== S.gapsRangeKey) {
        S.gapsRangeKey = btn.dataset.gapsRange;
        fetchGapsReport(false);
      }
      return;
    }
    if (btn.dataset.gapsCause) {
      if (btn.dataset.gapsCause !== S.gapsCauseFilter) {
        S.gapsCauseFilter = btn.dataset.gapsCause;
        fetchGapsReport(false);
      }
      return;
    }
    if (btn.dataset.jumpGapsCause || btn.dataset.jumpGapsScope) {
      S.timelineOpen = true;
      S.timelineSubtab = "gaps";
      S.timelineDirty = true;
      if (btn.dataset.jumpGapsScope && btn.dataset.jumpGapsScope !== "all") {
        S.timelineScope = btn.dataset.jumpGapsScope;
      }
      if (btn.dataset.jumpGapsCause) S.gapsCauseFilter = btn.dataset.jumpGapsCause;
      if (btn.dataset.jumpGapsCid) S.gapsSelectedCid = btn.dataset.jumpGapsCid;
      render();
      saveTimelinePrefs();
      await fetchGapsReport(false);
      if (btn.dataset.jumpGapsCid && !S.gapsDetailCache[btn.dataset.jumpGapsCid]) {
        fetchConversationDetail(btn.dataset.jumpGapsCid);
      }
      return;
    }
    if (btn.dataset.pricingMode) {
      S.pricingMode = btn.dataset.pricingMode;
      S.gapsDetailCache = {};
      await callTool("set_quota_config", { pricing_mode: S.pricingMode });
      showToast(`计价口径设为 ${btn.dataset.pricingMode === "standard" ? "正式定价" : btn.dataset.pricingMode === "promo" ? "Promo优惠价" : "自动切换"}`);
      if (S.timelineOpen) refreshActiveSubtab(false);
      return;
    }
    if (btn.dataset.cacheTtl) {
      S.cacheTtlSec = Number(btn.dataset.cacheTtl);
      S.gapsDetailCache = {};
      await callTool("set_quota_config", { cache_ttl_sec: S.cacheTtlSec });
      showToast(`缓存窗口设为 ${S.cacheTtlSec <= 300 ? "5m 严格" : "1h 告警"}`);
      if (S.timelineOpen) refreshActiveSubtab(false);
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
    if (hit && hit.dataset?.tlIdx !== undefined) {
      updateTimelineHover(Number(hit.dataset.tlIdx));
    } else if (
      S.timelineHoverIdx >= 0
      && !e.target?.closest?.("#tl-charts-wrap")
      && !e.target?.closest?.("#tl-hover-readout")
      && !e.target?.closest?.("[data-relay-leg]")
    ) {
      updateTimelineHover(-1);
    }
    const legEl = e.target?.closest?.("[data-relay-leg]");
    const spotEl = e.target?.closest?.("[data-relay-acct]");
    if (legEl && legEl.dataset?.relayLeg !== undefined && !(hit && hit.dataset?.tlIdx !== undefined)) {
      applyRelaySpotlight(legEl.dataset.relayAcct || "", legEl.dataset.relayLeg);
    } else if (spotEl && spotEl.dataset?.relayAcct && !(hit && hit.dataset?.tlIdx !== undefined)) {
      applyRelaySpotlight(spotEl.dataset.relayAcct, "");
    } else if ((!spotEl || !spotEl.dataset?.relayAcct) && (document.getElementById("tl-charts-wrap")?.dataset?.relayFocus || document.getElementById("tl-charts-wrap")?.dataset?.relayLegFocus)) {
      applyRelaySpotlight("", "");
    }
  });

  root.addEventListener("pointerleave", () => {
    if (S.timelineHoverIdx >= 0) updateTimelineHover(-1);
    applyRelaySpotlight("", "");
  });

  root.addEventListener("click", (e) => {
    if (e.target?.closest?.("[data-tl-anom]") || e.target?.closest?.("[data-tl-seg]")) return;
    const legBtn = e.target?.closest?.("[data-relay-leg]");
    if (legBtn && legBtn.dataset?.legOrig !== undefined) {
      const idx = Number(legBtn.dataset.legOrig);
      if (Number.isInteger(idx)) updateTimelineHover(S.timelineHoverIdx === idx ? -1 : idx);
      return;
    }
    const hit = e.target?.closest?.("[data-tl-idx]");
    if (hit && hit.dataset?.tlIdx !== undefined) {
      const idx = Number(hit.dataset.tlIdx);
      if (Number.isInteger(idx)) updateTimelineHover(S.timelineHoverIdx === idx ? -1 : idx);
    }
  });

  async function openExternalUrl(url, copyToast = "已复制链接") {
    if (!url) return;
    try {
      if (typeof app.openLink === "function" && app.getHostCapabilities?.()?.openLinks) {
        await app.openLink({ url });
        return;
      }
    } catch {}
    try {
      await navigator.clipboard.writeText(url);
      showToast(copyToast);
    } catch {
      showToast(url);
    }
  }

  modalRoot.addEventListener("click", async (e) => {
    const target = e.target;
    const updLink = target?.closest?.("[data-upd-link]");
    if (updLink) {
      e.preventDefault();
      await openExternalUrl(updLink.getAttribute("data-upd-link"), "已复制更新日志链接");
      return;
    }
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
      await openExternalUrl(url, "已复制 GitHub 仓库链接");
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
