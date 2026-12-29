/**
 * UI bundle integrity, 3-tier color grading, weekly-lock 5h zeroing, and privacy leak tests.
 * Run with: node tests/test_ui_bundle.js
 */
"use strict";

const assert = require("assert");
const { execFileSync } = require("child_process");
const fs = require("fs");
const path = require("path");
const vm = require("vm");

const repoRoot = path.resolve(__dirname, "..");
const bundlePath = path.join(repoRoot, "ui", "app.html");

// 1. Verify ui/app.html matches styles.css + vendor SDK + app.js
const binCandidates = [
  path.join(repoRoot, "bin", process.platform === "win32" ? "quota-matrix.exe" : "quota-matrix"),
  path.join(repoRoot, "rust", "target", "release", process.platform === "win32" ? "quota-matrix.exe" : "quota-matrix"),
];
const prebuiltBin = binCandidates.find((p) => fs.existsSync(p));
if (prebuiltBin) {
  execFileSync(prebuiltBin, ["--check-ui"], { stdio: "inherit" });
} else {
  execFileSync("cargo", ["run", "--manifest-path", path.join(repoRoot, "rust", "Cargo.toml"), "--quiet", "--", "--check-ui"], { cwd: repoRoot, stdio: "inherit" });
}

const bundle = fs.readFileSync(bundlePath, "utf-8");
const scriptMatches = [...bundle.matchAll(/<script>([\s\S]*?)<\/script>/g)];
assert(scriptMatches.length >= 2, "Expected vendor SDK and app script in ui/app.html");
const appJs = scriptMatches[scriptMatches.length - 1][1];

const now = Date.now();
const tomorrow0304 = new Date(now);
tomorrow0304.setDate(tomorrow0304.getDate() + 1);
tomorrow0304.setHours(3, 4, 0, 0);
const overnightMs = Math.max(now + 2 * 3600 * 1000, tomorrow0304.getTime());

const fixture = {
  now_ms: now,
  connected: true,
  status_state: "connected",
  error: "",
  last_poll_ms: now - 3000,
  current: "locked_cur@example.com",
  config: {
    poll_interval: 30, theme_mode: "dark", sort_mode: "smart", view_mode: "all", privacy_mode: false,
    timeline_open: false, timeline_scope: "all", timeline_metric: "tokens", timeline_token_unit: "fresh", timeline_range: "24h"
  },
  fleet: {
    total_accounts: 4,
    ready_accounts: 2,
    week_locked_accounts: 1,
    next_reset: { email: "cool_soon@example.com", display_name: "cool_soon", reset_ms: overnightMs, is_weekly: false },
    recommended_backup: null
  },
  accounts: [
    {
      email: "locked_cur@example.com",
      alias: "SecretAlpha",
      display_name: "SecretAlpha",
      pinned: false,
      avatar: "",
      plan: "Pro",
      is_current: true,
      status: "week_locked",
      last_seen_ms: now - 3000,
      first_seen_ms: now - 90000,
      weekly_info: { fraction: 0.0, reset_ms: now + 4 * 86400000 + 18 * 3600000, updated_ms: now - 3000 },
      pools: { gemini: { fraction: 0.76, raw_fraction: 0.76, reset_ms: overnightMs, window: "5h", is_refreshed: false, is_weekly_out: true, burn: { rate_per_hour: 0.95, eta_deplete_ms: overnightMs } } }
    },
    {
      email: "cool_soon@example.com",
      alias: "",
      display_name: "cool_soon",
      pinned: false,
      avatar: "",
      plan: "Pro",
      is_current: false,
      status: "exhausted",
      last_seen_ms: now - 120000,
      first_seen_ms: now - 80000,
      weekly_info: { fraction: 0.75, reset_ms: now + 6 * 86400000 + 21 * 3600000, updated_ms: now - 120000 },
      pools: { gemini: { fraction: 0.0, raw_fraction: 0.0, reset_ms: overnightMs, window: "5h", is_refreshed: false, is_weekly_out: false, burn: null } }
    },
    {
      email: "mid_yellow@example.com",
      alias: "",
      display_name: "mid_yellow",
      pinned: false,
      avatar: "",
      plan: "Pro",
      is_current: false,
      status: "ready",
      last_seen_ms: now - 200000,
      first_seen_ms: now - 70000,
      weekly_info: { fraction: 0.32, reset_ms: now + 5 * 86400000, updated_ms: now - 200000 },
      pools: { gemini: { fraction: 0.35, raw_fraction: 0.35, reset_ms: overnightMs, window: "5h", is_refreshed: false, is_weekly_out: false, burn: { rate_per_hour: 0.25, eta_deplete_ms: overnightMs } } }
    },
    {
      email: "high_green@example.com",
      alias: "",
      display_name: "high_green",
      pinned: true,
      avatar: "",
      plan: "Pro",
      is_current: false,
      status: "ready",
      last_seen_ms: now - 300000,
      first_seen_ms: now - 60000,
      weekly_info: { fraction: 0.85, reset_ms: now + 5 * 86400000 + 12 * 3600000, updated_ms: now - 300000 },
      pools: { gemini: { fraction: 0.85, raw_fraction: 0.85, reset_ms: now + 12000000, window: "5h", is_refreshed: false, is_weekly_out: false, burn: null } }
    }
  ]
};

const tlBuckets = [];
let tlCum = 0;
let midTot = 0;
let highTot = 0;
for (let i = 0; i < 24; i++) {
  const isMid = i === 1 || i === 18 || i === 19;
  const isHigh = i === 20 || i === 21;
  const tot = i === 1 ? 300000 : (i === 18 || i === 19 ? 500000 : (isHigh ? 450000 : 0));
  const dom = isMid ? "mid_yellow@example.com" : (isHigh ? "high_green@example.com" : "");
  if (isMid) midTot += tot;
  if (isHigh) highTot += tot;
  tlCum += tot;
  tlBuckets.push({
    start_ms: now - (24 - i) * 3600000,
    end_ms: now - (23 - i) * 3600000,
    total: tot,
    cum: tlCum,
    rate_per_hour: tot,
    rate_smooth: tot,
    calls: tot > 0 ? 4 : 0,
    input: Math.round(tot * 0.9),
    output: Math.round(tot * 0.1),
    cache: tot * 4,
    by_account: dom ? { [dom]: tot } : {},
    dominant_key: dom
  });
}
const tlFixture = {
  now_ms: now,
  scope: "all",
  metric: "tokens",
  token_unit: "fresh",
  range_key: "24h",
  accounts_meta: [
    { key: "mid_yellow@example.com", email: "mid_yellow@example.com", display_name: "mid_yellow", color_idx: 1 },
    { key: "high_green@example.com", email: "high_green@example.com", display_name: "high_green", color_idx: 2 }
  ],
  account_shares: [
    { key: "mid_yellow@example.com", email: "mid_yellow@example.com", display_name: "mid_yellow", color_idx: 1, value: midTot, pct: Number((midTot / tlCum * 100).toFixed(1)) },
    { key: "high_green@example.com", email: "high_green@example.com", display_name: "high_green", color_idx: 2, value: highTot, pct: Number((highTot / tlCum * 100).toFixed(1)) }
  ],
  quota_waterlines: {
    "mid_yellow@example.com": [[[18, 95], [19, 40]]],
    "high_green@example.com": [[[20, 100], [21, 55]]]
  },
  summary: {
    total_spend: tlCum, avg_rate_per_hour: 440000, window_avg_rate_per_hour: 91600, peak_rate_per_hour: 500000,
    peak_at_ms: tlBuckets[18].start_ms, latest_rate_per_hour: 450000, active_buckets: 5, active_duration_sec: 18000,
    attributed_pct: 100, scope_share_pct: 100, account_handoffs: 1, quota_spent_5h_pct: 100, tokens_per_full_cycle: tlCum,
    cache_hit_pct: 81.6, output_ratio_pct: 10.0, avg_tokens_per_call: 110000,
    token_totals: { calls: 20, input: Math.round(tlCum * 0.9), output: Math.round(tlCum * 0.1), cache: tlCum * 4, fresh: tlCum, total: tlCum * 5, usd: 4.5 }
  },
  buckets: tlBuckets
};

function renderWithState(viewMode, privacyMode, mutateFn, opts = {}) {
  const snap = JSON.parse(JSON.stringify(fixture));
  snap.config.view_mode = viewMode;
  snap.config.privacy_mode = privacyMode;
  if (mutateFn) mutateFn(snap);
  const updateFixture = opts.updateInfo || { ok: true, current_version: "2.2.0", latest_version: "2.2.0", has_update: false };

  const elements = new Map();
  const makeEl = (id) => {
    const attrs = new Map();
    const listeners = {};
    return {
      id,
      innerHTML: "",
      textContent: "",
      style: { setProperty() {} },
      classList: { add() {}, remove() {}, toggle() {}, contains() { return false; } },
      dataset: {},
      isConnected: true,
      addEventListener(ev, fn) { (listeners[ev] = listeners[ev] || []).push(fn); },
      _trigger(ev, e) { (listeners[ev] || []).forEach((fn) => fn(e)); },
      querySelectorAll() { return []; },
      closest() { return null; },
      setAttribute(k, v) { attrs.set(k, v); },
      getAttribute(k) { return attrs.get(k); },
      removeAttribute(k) { attrs.delete(k); }
    };
  };
  const appEl = makeEl("app");
  const modalEl = makeEl("modal-root");
  elements.set("app", appEl);
  elements.set("modal-root", modalEl);

  let fakeApp = null;
  const scheduled = [];
  const ctx = {
    console, Date, Math, Number, String, Boolean, Array, Map, Set, JSON, RegExp, Error, Promise,
    navigator: {
      platform: opts.platform || "Win32",
      userAgent: opts.userAgent || (opts.platform && !/win/i.test(opts.platform) ? opts.platform : "Win64")
    },
    setTimeout: (fn) => { scheduled.push(fn); return scheduled.length; },
    clearTimeout: () => {}, setInterval: () => 1, clearInterval: () => {},
    requestAnimationFrame: (fn) => fn(),
    document: {
      documentElement: makeEl("html"),
      body: makeEl("body"),
      getElementById: (id) => elements.get(id) || makeEl(id),
      createElement: (tag) => makeEl(tag),
      addEventListener() {}
    },
    window: null,
    __MCP_EXT_APPS__: {
      App: function() {
        fakeApp = {
          ontoolresult: null,
          onhostcontextchanged: null,
          connect: async () => {},
          getHostContext: () => ({ theme: "dark" }),
          getHostCapabilities: () => ({ openLinks: true }),
          callServerTool: async ({ name, arguments: toolArgs }) => {
            if (typeof opts.onCallServerTool === "function") {
              const custom = await opts.onCallServerTool(name, toolArgs || {});
              if (custom !== undefined) return custom;
            }
            return {
              structuredContent: name === "get_usage_timeline"
                ? tlFixture
                : name === "check_plugin_update"
                  ? updateFixture
                  : name === "research_quota_reset"
                    ? (opts.resetResearch || { ok: true, official: { ok: false, resets: [] }, audit: { accounts: [], counts: {} } })
                    : name === "propagate_global_reset"
                      ? (opts.propagateResult || { ok: true, applied_count: 1, snapshot: snap })
                      : snap
            };
          }
        };
        return fakeApp;
      }
    }
  };
  ctx.window = ctx;
  ctx.window.addEventListener = () => {};
  ctx.window.matchMedia = () => ({ matches: false, addEventListener() {} });

  vm.createContext(ctx);
  vm.runInContext(appJs, ctx);
  fakeApp.ontoolresult({ structuredContent: snap });
  if (opts.runTimers) {
    scheduled.forEach((fn) => { try { fn(); } catch {} });
  }
  if (opts.openUpdateModal) {
    appEl._trigger("click", { target: { closest: () => ({ id: "btn-update", dataset: {} }) } });
  }
  if (opts.openSettings) {
    appEl._trigger("click", { target: { closest: (sel) => (sel === "button" ? { id: "btn-settings", dataset: {} } : null) } });
  }
  if (opts.openResetModal) {
    appEl._trigger("click", { target: { closest: () => ({ id: "btn-reset-research", dataset: {} }) } });
    if (opts.clickPropagate) {
      return new Promise((resolve) => setImmediate(() => setImmediate(() => {
        modalEl._trigger("click", { target: { closest: (sel) => (sel === "button" ? { id: "btn-reset-propagate", dataset: {} } : null) } });
        setImmediate(() => setImmediate(() => resolve({ html: appEl.innerHTML, modalHtml: modalEl.innerHTML })));
      })));
    }
  }
  if (opts.clickBannerAgyUpdate) {
    return new Promise((resolve) => setImmediate(async () => {
      appEl._trigger("click", { target: { closest: (sel) => (sel === "button" ? { id: "btn-banner-agy-update", dataset: {} } : null) } });
      await new Promise((r) => setImmediate(() => setImmediate(r)));
      const midHtml = appEl.innerHTML;
      if (opts.flushScheduled) {
        const pending = scheduled.splice(0, scheduled.length);
        for (const fn of pending) {
          try { await fn(); } catch {}
        }
        await new Promise((r) => setImmediate(() => setImmediate(r)));
      }
      resolve({ html: appEl.innerHTML, midHtml, modalHtml: modalEl.innerHTML });
    }));
  }
  const clickDs = opts.clickDataset || (opts.relayLanes ? { tlRstyle: "lanes" } : null);
  if (clickDs) {
    return new Promise((resolve) => setImmediate(() => setImmediate(() => {
      appEl._trigger("click", { target: { closest: (sel) => (sel === "button" ? { dataset: clickDs } : null) } });
      setImmediate(() => setImmediate(() => resolve({ html: appEl.innerHTML, modalHtml: modalEl.innerHTML })));
    })));
  }
  if (snap.config.timeline_open || opts.runTimers || opts.openUpdateModal || opts.openResetModal) {
    return new Promise((resolve) => setImmediate(() => setImmediate(() => resolve({ html: appEl.innerHTML, modalHtml: modalEl.innerHTML }))));
  }
  return appEl.innerHTML;
}

(async () => {
  const htmlAll = renderWithState("all", false);
  assert(htmlAll.includes("可用时间线"), "Missing availability timeline");
  assert(htmlAll.includes('class="avail-axis-row"'), "Missing day-label timeline axis row");
  assert(htmlAll.includes("avail-day-tile is-slim") && htmlAll.includes("avail-ev-kind"), "Missing slim event-only cards with 5h/1w kind tags");
  assert(!htmlAll.includes("avail-tile-hd") && !htmlAll.includes("avail-tile-mid") && !htmlAll.includes("avail-tile-bar"), "Redundant day header/hero/bar inside calendar cards must stay removed");
  assert(htmlAll.includes("is-gap"), "Missing weekly gap connector");
  assert(htmlAll.includes('id="btn-update"'), "Missing check update button in topbar");
  assert(!htmlAll.includes("new-badge"), "NEW badge must stay hidden when up to date");
  assert(!htmlAll.includes("76%"), "Week-locked account must zero stale 5h percent");
  assert(!htmlAll.includes("95%/h"), "Week-locked account must suppress burn rate");
  assert(!htmlAll.includes("mx-pin"), "Obsolete bar pin rings should be absent");
  assert(htmlAll.includes("meter-pct ok") && htmlAll.includes("meter-pct warn") && htmlAll.includes("meter-pct danger"), "Missing 3-tier quota classes");
  assert(htmlAll.includes("avail-qtxt ok"), "Missing 3-tier timeline labels");

  const htmlFocusCool = renderWithState("focus", false, (s) => {
    s.accounts = s.accounts.filter((a) => a.status !== "ready");
  });
  assert(htmlFocusCool.includes("可切 <strong>cool_soon</strong>"), "Focus hint missing switch clock time");

  const htmlSub1 = renderWithState("all", false, (s) => {
    s.accounts[1].pools.gemini.fraction = 0.0066;
    s.accounts[1].pools.gemini.raw_fraction = 0.0066;
    s.accounts[1].pools.gemini.burn = { rate_per_hour: 0.45, eta_deplete_ms: overnightMs };
  });
  assert(htmlSub1.includes("✓ 现在 2 个可用"), "Sub-1% 5h account must not be counted as usable in timeline");
  assert(htmlSub1.includes("&lt;1%"), "Sub-1% 5h account must still display <1%");
  assert(!htmlSub1.includes("45%/h"), "Sub-1% 5h account must suppress burn whisper");
  assert(htmlSub1.includes("is-unavailable") && htmlSub1.includes('class="avail-ev-kind is-5h">5h</span>'), "Sub-1% 5h account must render unavailable and appear as 5h event chip");

  const { html: htmlTl } = await renderWithState("all", false, (s) => { s.config.timeline_open = true; });
  assert(!htmlTl.includes("data-tl-gap"), "Idle gap markers must not appear on unbroken X axis");
  assert(!htmlTl.includes("tl-gap-dot") && !htmlTl.includes("tl-gap-band"), "Ellipsis dots and gap columns must be completely removed");
  assert(!htmlTl.includes("tl-bar-col"), "Left chart must use smooth area curves instead of rectangular bars");
  assert(htmlTl.includes('class="tl-axis-line"') && htmlTl.includes('class="tl-axis-tick"'), "Natural unbroken X-axis line and ticks missing");
  assert(/<path d="M [^"]+ C [^"]+" class="tl-relay-line"/.test(htmlTl), "Multi-account relay cumulative curves missing");
  assert(htmlTl.includes('class="tl-relay-band"') && htmlTl.includes('class="tl-baton-seg"'), "Segmented relay bands and baton strip missing");
  assert(htmlTl.includes('class="tl-handoff-cut"') && htmlTl.includes('class="tl-relay-seq"') && htmlTl.includes('class="tl-leg-pill"'), "Handoff cuts and relay sequence pills missing");
  assert(htmlTl.includes("1次交接"), "Relay handoff count indicator missing");
  assert(/<path d="M [^"]+ C [^"]+" class="tl-cum-line/.test(htmlTl), "Cumulative curve must render as a continuous cubic Bezier path");
  assert(/<path d="M [^"]+ C [^"]+" class="tl-rate-line"/.test(htmlTl), "Rate curve must render as a single continuous cubic Bezier path");
  assert(/<path d="M [^"]+ C [^"]+" class="tl-wl-line"/.test(htmlTl) && htmlTl.includes("100%"), "5h quota waterline overlay & right % axis missing");
  assert(htmlTl.includes("消耗与缓存诊断") && htmlTl.includes("Cache 81.6%"), "Diagnostics panel title and cache KPI missing");
  assert(htmlTl.includes(">600K/h<") || htmlTl.includes(">200K/h<"), "Nice rounded Y-axis step labels missing");

  const { html: htmlLanes } = await renderWithState("all", false, (s) => { s.config.timeline_open = true; }, { relayLanes: true });
  assert(htmlLanes.includes("账号接力泳道") && htmlLanes.includes('class="tl-lane-bg"') && htmlLanes.includes('class="tl-lane-lbl"'), "Swimlane view failed to render account lanes");

  // Mid-bucket transition test: shared bucket where high_green overtakes mid_yellow mid-bucket
  const splitBuckets = tlBuckets.map((b) => ({ ...b, by_account: { ...(b.by_account || {}) } }));
  splitBuckets[19] = {
    ...splitBuckets[19],
    total: 500000,
    by_account: { "mid_yellow@example.com": 200000, "high_green@example.com": 300000 },
    dominant_key: "high_green@example.com"
  };
  const splitTl = {
    ...tlFixture,
    account_shares: [
      { key: "mid_yellow@example.com", email: "mid_yellow@example.com", display_name: "mid_yellow", color_idx: 1, value: 1000000, pct: 45.5 },
      { key: "high_green@example.com", email: "high_green@example.com", display_name: "high_green", color_idx: 2, value: 1200000, pct: 54.5 }
    ],
    buckets: splitBuckets
  };
  const origBuckets = tlFixture.buckets;
  const origShares = tlFixture.account_shares;
  tlFixture.buckets = splitTl.buckets;
  tlFixture.account_shares = splitTl.account_shares;
  const { html: htmlSplit } = await renderWithState("all", false, (s) => { s.config.timeline_open = true; });
  tlFixture.buckets = origBuckets;
  tlFixture.account_shares = origShares;
  const splitVals = (htmlSplit.match(/tl-leg-val[^>]*>[^<]+</g) || []).join(",");
  assert(
    htmlSplit.includes("+700K") && htmlSplit.includes("+1.2M") && !htmlSplit.includes("+500K"),
    `Mid-bucket handoff staircase mismatch: pills=[${splitVals}]`
  );

  // Per-session independent K-line + dual staggered dashed curves + divergence markers/details test
  let theoCumRun = 0;
  const segTheoBuckets = tlBuckets.map((b, i) => {
    const theoStep = i === 1 ? 150000 : Number(b.total || 0);
    theoCumRun += theoStep;
    const isDiv = i === 1;
    return {
      ...b,
      theo_total: theoStep,
      theo_cum: theoCumRun,
      waste: Math.max(0, Number(b.total || 0) - theoStep),
      waste_tokens: isDiv ? 150000 : 0,
      waste_usd: isDiv ? 0.14 : 0,
      miss_events: isDiv ? 1 : 0,
      top_cause: isDiv ? "cold_reload" : "",
      causes: isDiv ? [{ cause: "cold_reload", label: "历史窗口整段冷重装", events: 1, waste_tokens: 150000, waste_usd: 0.14, pct: 100 }] : [],
      diag_notes: isDiv ? ["同窗 2 个对话 ≤5m 内同时 ca=0（未换号，疑似改了全局规则/前缀）"] : [],
      anomalies: isDiv ? [{
        cid: "conv-secret-1",
        title: "SecretAlpha 拼豆调试",
        account_key: "mid_yellow@example.com",
        ts_ms: b.start_ms + 120000,
        cause: "cold_reload",
        label: "历史窗口整段冷重装",
        waste_tokens: 150000,
        waste_usd: 0.14,
        dt_sec: 225,
        prev_ctx: 174000,
        in_t: 179000,
        ca_t: 0,
        mult: 12.5,
        step_idx: 114,
        model: "gemini-4-hydrogen",
        prev_model: "gemini-4-hydrogen",
        switch_from: "",
        switch_to: "",
        prompt: "排查 SecretAlpha 的缓存异常"
      }] : [],
      theo_rate_per_hour: theoStep,
      theo_rate_smooth: theoStep
    };
  });
  const origTlSummary = tlFixture.summary;
  tlFixture.buckets = segTheoBuckets;
  tlFixture.summary = {
    ...origTlSummary,
    theo_total: theoCumRun,
    waste_total: tlCum - theoCumRun,
    miss_events: 1,
    theo_avg_rate_per_hour: 410000,
    // Intentionally put cache_evict alphabetically first to prove KPI sorts by waste_tokens
    causes: {
      cache_evict: { label: "服务端高频缓存驱逐", events: 0, waste_tokens: 5, waste_usd: 0, pct: 1.7 },
      cold_reload: { label: "历史窗口整段冷重装", events: 1, waste_tokens: 150000, waste_usd: 0.14, pct: 98.3 }
    }
  };
  const { html: htmlTheoSeg } = await renderWithState("all", false, (s) => { s.config.timeline_open = true; });
  assert(htmlTheoSeg.includes("分段浪费差值") && htmlTheoSeg.includes("基线 0") && htmlTheoSeg.includes('stroke="var(--danger)"') && htmlTheoSeg.includes('data-tl-gzoom="1"'), "Default magnified diff view must highlight baseline-0 divergence loss");
  assert(htmlTheoSeg.includes("分段") && htmlTheoSeg.includes("全部 (2段)") && htmlTheoSeg.includes('data-tl-seg="0"') && htmlTheoSeg.includes('data-tl-seg="1"'), "Segmented capsule index bar missing");
  assert(!htmlTheoSeg.includes("全段归一化") && !htmlTheoSeg.includes(">100%<"), "Unfair per-segment 0-100% normalization must be removed");
  assert(htmlTheoSeg.includes("贴合50%") && htmlTheoSeg.includes("贴合100%"), "Segment fit percentage badges missing");
  assert(htmlTheoSeg.includes("总Token (含缓存)") && htmlTheoSeg.includes("新增 Token (In+Out)") && htmlTheoSeg.includes("等效花费 ($)") && htmlTheoSeg.includes("5h 额度消耗 (%)") && htmlTheoSeg.includes("新增 (In+Out)"), "Truthful token unit labels missing");
  assert(!htmlTheoSeg.includes('class="tl-comp-strip"') && !htmlTheoSeg.includes("悬停看明细") && htmlTheoSeg.includes('class="tl-kpi-meta"') && htmlTheoSeg.includes('class="tl-kpi-bar"') && htmlTheoSeg.includes('id="tl-kind-select"'), "Compact KPI metadata, 3px bar, compact kind select, and removed idle strip/hint checks failed");
  const headLeftChunk = htmlTheoSeg.slice(htmlTheoSeg.indexOf('class="tl-head-left"'), htmlTheoSeg.indexOf('class="tl-head-right"'));
  const headRightChunk = htmlTheoSeg.slice(htmlTheoSeg.indexOf('class="tl-head-right"'), htmlTheoSeg.indexOf('class="tl-controls"'));
  const controlsChunk = htmlTheoSeg.slice(htmlTheoSeg.indexOf('class="tl-controls"'), htmlTheoSeg.indexOf('class="tl-kpis'));
  assert(headLeftChunk.includes('id="tl-kind-select"') && !headLeftChunk.includes("口径 ·"), "Metric selector belongs cleanly in header-left without repetitive prefix");
  assert(headRightChunk.includes('class="seg tl-time-seg"') && headRightChunk.includes('data-tl-range="24h"') && headRightChunk.includes('data-tl-day="1"'), "Day granularity toggle belongs inside unified header-right time bar in 24h view");
  assert(!controlsChunk.includes("data-tl-day") && !controlsChunk.includes("tl-kind-select") && controlsChunk.includes('class="tl-scope-row"'), "Scope row must stay dedicated to account pills");
  const { html: htmlRange1h } = await renderWithState("all", false, (s) => {
    s.config.timeline_open = true;
    s.config.timeline_range = "1h";
    s.config.timeline_granularity = "day";
  });
  assert(!htmlRange1h.includes('data-tl-day="1"') && !htmlRange1h.includes("按天"), "1h view must never display meaningless '按天' toggle");
  assert(!htmlTheoSeg.includes("主要浪费原因") && htmlTheoSeg.includes('class="tl-kpis is-3"'), "Top-right waste cause KPI card must be removed in tokens view");
  assert(htmlTheoSeg.includes('class="tl-anom-mark') && !htmlTheoSeg.includes('class="tl-anom-bar"'), "Chart divergence markers must render without duplicate bottom anomaly chip bar");
  assert(!/class="tl-anom-mark[^"]*"[^>]*data-tip=/.test(htmlTheoSeg), "Chart divergence marks must not emit floating data-tip popups");
  assert(!htmlTheoSeg.includes('class="tl-anom-drawer"'), "Divergence detail drawer must remain collapsed until clicked");

  const { html: htmlTheoDual } = await renderWithState("all", false, (s) => { s.config.timeline_open = true; }, { clickDataset: { tlGzoom: "0" } });
  assert(htmlTheoDual.includes("分段花费：实际 vs 理论"), "Dual-curve actual-vs-theo title missing when switching off diff zoom");
  assert(
    htmlTheoDual.includes(">320K<") && htmlTheoDual.includes(">2M<") && htmlTheoDual.includes('class="tl-seg-axis"') && htmlTheoDual.includes('class="tl-seg-hd-txt"')
      && !htmlTheoDual.includes('class="tl-seg-grid"') && !htmlTheoDual.includes('class="tl-seg-card"') && !htmlTheoDual.includes('class="tl-sub-axis-txt"'),
    "Unified full-width multi-segment chart with independent full-size Y-axes missing"
  );
  const segEndDots = [...htmlTheoDual.matchAll(/<circle cx="[^"]+" cy="([^"]+)" r="3\.2" fill="var\(--warn\)"/g)].map((m) => Number(m[1]));
  assert(segEndDots.length === 2 && segEndDots[0] < 70 && segEndDots[1] < 70, `Both smaller 300K segment and larger 1.9M segment must scale near full plot height under independent Y-axes: dots=${JSON.stringify(segEndDots)}`);
  assert(htmlTheoDual.includes('class="tl-spend-line is-theo-dash"'), "Actual spend curve must use staggered dashed class in theo dual mode");
  assert(htmlTheoDual.includes('class="tl-rate-line is-theo-dash"'), "Actual rate curve must use staggered dashed class in rate comparison mode");

  const { html: htmlAnomOpen } = await renderWithState("all", false, (s) => { s.config.timeline_open = true; }, { clickDataset: { tlAnom: "1" } });
  assert(htmlAnomOpen.includes('class="tl-anom-drawer"') && htmlAnomOpen.includes("SecretAlpha 拼豆调试"), "Clicking divergence marker must expand detail card with conversation title");
  assert(htmlAnomOpen.includes("冷重装 · 3m45s") && htmlAnomOpen.includes("174K→179K (ca=0)"), "Expanded detail card must display concise cause+duration and context flow");
  assert(htmlAnomOpen.includes("排查 SecretAlpha 的缓存异常"), "Expanded detail card must display triggering prompt");

  // Also test switch_from/switch_to rendering and privacy masking
  segTheoBuckets[1].anomalies[0].switch_from = "mid_yellow@example.com";
  segTheoBuckets[1].anomalies[0].switch_to = "high_green@example.com";
  const { html: htmlSwOpen } = await renderWithState("all", false, (s) => { s.config.timeline_open = true; }, { clickDataset: { tlAnom: "1" } });
  assert(htmlSwOpen.includes("换号 mid_y…→high_…"), "Switch anomaly should label switched accounts");

  const { html: htmlAnomPriv } = await renderWithState("all", true, (s) => { s.config.timeline_open = true; }, { clickDataset: { tlAnom: "1" } });
  assert(!htmlAnomPriv.includes("SecretAlpha") && !htmlAnomPriv.includes("mid_yellow") && !htmlAnomPriv.includes("high_green"), "Privacy mode must mask titles, prompts, and switched account names inside divergence detail drawer");
  assert(htmlAnomPriv.includes("换号重装 · 3m45s"), "Privacy mode switch label fallback missing");

  const { html: htmlTheoZoom2 } = await renderWithState("all", false, (s) => { s.config.timeline_open = true; }, { clickDataset: { tlSeg: "1" } });
  assert(htmlTheoZoom2.includes("第2段：浪费差值") && htmlTheoZoom2.includes('class="tl-seg-rate-spot"'), "Clicking segment pill must zoom left chart to single-segment tight Y-axis and highlight rate window");

  const { html: htmlTheoCum } = await renderWithState("all", false, (s) => { s.config.timeline_open = true; }, { clickDataset: { tlTstyle: "cum" } });
  assert(htmlTheoCum.includes("累计浪费差值"), "Toggling to cumulative view must update title");
  tlFixture.buckets = origBuckets;
  tlFixture.summary = origTlSummary;

  const { html: htmlTlPriv } = await renderWithState("all", true, (s) => { s.config.timeline_open = true; });
  ["locked_cur", "SecretAlpha", "cool_soon", "mid_yellow", "high_green", "@example.com"].forEach((secret) => {
    assert(!htmlTlPriv.includes(secret), `Privacy leak detected for: ${secret}`);
  });
  assert(htmlTlPriv.includes("账号 1") && htmlTlPriv.includes("账号 2"), "Privacy placeholders missing");

  // Single-account single-family composition strip + 5h full-cycle badge test
  const origScopeSummary = tlFixture.summary;
  const origScope = tlFixture.scope;
  tlFixture.scope = "mid_yellow@example.com";
  tlFixture.summary = {
    ...origScopeSummary,
    covered_quota_5h_pct: 100,
    total_tokens_per_full_cycle: 11000000,
    usd_per_full_cycle: 4.5,
    calls_per_full_cycle: 20,
    scope_family_count: 1
  };
  const { html: htmlSingleFam } = await renderWithState("all", false, (s) => {
    s.config.timeline_open = true;
    s.config.timeline_scope = "mid_yellow@example.com";
  });
  assert(htmlSingleFam.includes("仅1家族") && htmlSingleFam.includes("单轮11M"), "Single-family badge and per-cycle capacity KPI meta missing");
  tlFixture.scope = origScope;
  tlFixture.summary = origScopeSummary;

  // Capacity mode (tokens:total default): green 'should' > orange 'actual', red gap, Y-axis fits 'should'
  const capBaseMs = origBuckets[0].start_ms;
  tlFixture.token_unit = "total";
  tlFixture.buckets = [
    { start_ms: capBaseMs, end_ms: capBaseMs + 600000, total: 50000000, cum: 50000000, theo_total: 60000000, theo_cum: 60000000, waste: 10000000, rate_per_hour: 50000000, rate_smooth: 50000000, theo_rate_per_hour: 60000000, theo_rate_smooth: 60000000, calls: 10, input: 3000000, cache: 46000000, output: 1000000, theo_input: 1000000, theo_cache: 48000000, waste_tokens: 2000000, waste_usd: 1.5, miss_events: 1, top_cause: "cold_reload", max_mult: 3.0, causes: [{ cause: "cold_reload", label: "冷重装", events: 1, waste_tokens: 2000000, waste_usd: 1.5, pct: 100 }], by_account: { "mid_yellow@example.com": 50000000 }, dominant_key: "mid_yellow@example.com", anomalies: [] },
    { start_ms: capBaseMs + 600000, end_ms: capBaseMs + 1200000, total: 50000000, cum: 100000000, theo_total: 60000000, theo_cum: 120000000, waste: 10000000, rate_per_hour: 50000000, rate_smooth: 50000000, theo_rate_per_hour: 60000000, theo_rate_smooth: 60000000, calls: 10, input: 3000000, cache: 46000000, output: 1000000, theo_input: 1000000, theo_cache: 48000000, waste_tokens: 2000000, waste_usd: 1.5, miss_events: 0, top_cause: "", max_mult: 1.0, causes: [], by_account: { "mid_yellow@example.com": 50000000 }, dominant_key: "mid_yellow@example.com", anomalies: [] }
  ];
  tlFixture.summary = {
    ...origTlSummary,
    theo_direction: "capacity",
    total_spend: 100000000,
    theo_total: 120000000,
    waste_total: 20000000,
    waste_pct: 16.7,
    realization_pct: 83.3,
    avg_rate_per_hour: 50000000,
    theo_avg_rate_per_hour: 60000000,
    peak_rate_per_hour: 50000000,
    miss_events: 1,
    token_totals: { ...origTlSummary.token_totals, input: 6000000, cache: 92000000, output: 2000000, total: 100000000, theo_input: 2000000, theo_cache: 96000000, waste_tokens: 4000000 }
  };
  const { html: htmlCap } = await renderWithState("all", false, (s) => { s.config.timeline_open = true; s.config.timeline_token_unit = "total"; });
  assert(htmlCap.includes("实际总量") && htmlCap.includes("应有 120M") && htmlCap.includes("少 -20M") && htmlCap.includes("兑现 83.3%"), "Capacity KPI summary labels missing");
  assert(htmlCap.includes("分段少用差值") && htmlCap.includes("基线 0") && htmlCap.includes('stroke="var(--danger)"'), "Default magnified capacity diff view missing");
  assert(htmlCap.includes("-10M") && !htmlCap.includes("全段归一化"), "Capacity divergence badge should display negative capacity loss");
  const { html: htmlCapDual } = await renderWithState("all", false, (s) => { s.config.timeline_open = true; s.config.timeline_token_unit = "total"; }, { clickDataset: { tlGzoom: "0" } });
  assert(htmlCapDual.includes("分段用量：应有 vs 实际") && htmlCapDual.includes("产出速率") && htmlCapDual.includes('class="tl-gap-diff-area"'), "Capacity dual-curve titles and red loss shading missing");
  const capOkDotY = Number((htmlCapDual.match(/<circle cx="[^"]+" cy="([^"]+)" r="2\.6" fill="var\(--ok\)"/) || [])[1]);
  const capWarnDotY = Number((htmlCapDual.match(/<circle cx="[^"]+" cy="([^"]+)" r="3\.2" fill="var\(--warn\)"/) || [])[1]);
  assert(Number.isFinite(capOkDotY) && Number.isFinite(capWarnDotY) && capOkDotY < capWarnDotY - 5, `In capacity mode green should-have curve (${capOkDotY}) must sit visually higher than orange actual curve (${capWarnDotY})`);

  // Quota dual-curve mode: actual quota > lossless quota when cache misses
  tlFixture.metric = "quota";
  tlFixture.value_unit = "pct";
  tlFixture.buckets = [
    { start_ms: capBaseMs, end_ms: capBaseMs + 600000, total: 20, cum: 20, theo_total: 15, theo_cum: 15, waste: 5, rate_per_hour: 40, rate_smooth: 40, theo_rate_per_hour: 30, theo_rate_smooth: 30, calls: 5, waste_tokens: 500000, miss_events: 1, top_cause: "cold_reload", causes: [{ cause: "cold_reload", waste_tokens: 500000, pct: 100 }], by_account: { "mid_yellow@example.com": 20 }, dominant_key: "mid_yellow@example.com", anomalies: [] },
    { start_ms: capBaseMs + 600000, end_ms: capBaseMs + 1200000, total: 20, cum: 40, theo_total: 15, theo_cum: 30, waste: 5, rate_per_hour: 40, rate_smooth: 40, theo_rate_per_hour: 30, theo_rate_smooth: 30, calls: 5, waste_tokens: 0, miss_events: 0, top_cause: "", causes: [], by_account: { "mid_yellow@example.com": 20 }, dominant_key: "mid_yellow@example.com", anomalies: [] }
  ];
  tlFixture.summary = { ...origTlSummary, theo_direction: "cost", total_spend: 40, theo_total: 30, waste_total: 10, waste_pct: 25, avg_rate_per_hour: 40, theo_avg_rate_per_hour: 30, cache_hit_pct: 91.2, theo_cache_hit_pct: 97.5 };
  const { html: htmlQuotaDual } = await renderWithState("all", false, (s) => { s.config.timeline_open = true; s.config.timeline_metric = "quota"; });
  assert(htmlQuotaDual.includes("5h 实耗") && htmlQuotaDual.includes("无损 30%") && htmlQuotaDual.includes("多耗 +10%"), "Quota lossless comparison labels missing");
  assert(htmlQuotaDual.includes("分段多烧差值") && htmlQuotaDual.includes("耗池速率"), "Quota chart default diff and rate titles missing");

  tlFixture.metric = "tokens";
  tlFixture.token_unit = "fresh";
  tlFixture.value_unit = "tokens";
  tlFixture.buckets = origBuckets;
  tlFixture.summary = origTlSummary;

  const { html: htmlNew, modalHtml } = await renderWithState("all", false, null, {
    openUpdateModal: true,
    updateInfo: {
      ok: true,
      current_version: "2.2.0",
      latest_version: "2.3.0",
      has_update: true,
      restart_required: false,
      release_notes: "### Added\n- **Better badges **:\n  - Nested `scripts/quota_matrix/{updater,timeline,analytics}.py` & <script>bad</script> [docs](README.md)",
      commands: { windows: "irm https://example.com/install.ps1 | iex" }
    }
  });
  assert(htmlNew.includes('class="btn upd-btn has-new'), "Topbar update button must elevate when update exists");
  assert(htmlNew.includes(">NEW</span>"), "Missing crisp NEW badge on topbar update button");
  assert(modalHtml.includes("v2.3.0") && modalHtml.includes('id="btn-upd-apply"'), "Update modal missing version/apply CTA");
  assert(!modalHtml.includes('<pre class="upd-notes">') && modalHtml.includes('<div class="upd-notes">'), "Changelog must render as formatted HTML container, not raw <pre>");
  assert(modalHtml.includes('class="upd-md-h upd-md-h3 is-added"') && modalHtml.includes("<strong>Better badges</strong>"), "Changelog heading/bold markdown failed");
  assert(modalHtml.includes("<code>scripts/<wbr>") && !modalHtml.includes("<script>bad</script>"), "Changelog inline code wrapping or XSS escaping failed");
  assert(modalHtml.includes('data-upd-link="https://github.com/LEFTX1/antigravity-quota-matrix/blob/main/README.md"'), "Changelog relative link resolution failed");

  const builtCssHtml = require("fs").readFileSync(require("path").join(__dirname, "..", "ui", "app.html"), "utf8");
  assert(builtCssHtml.includes("scrollbar-gutter: stable"), "Bundle CSS must reserve scrollbar-gutter: stable");
  assert(
    builtCssHtml.includes("height: 30px; min-height: 30px; max-height: 30px;") &&
    /\.tl-hover-bar\s*\{[^}]*flex-wrap:\s*nowrap/s.test(builtCssHtml),
    "Hover readout bar must have fixed single-line height and nowrap to prevent chart jitter"
  );

  // Removed Daily/Gaps subtabs: header must stay single-view, legacy subtab config falls back to curves,
  // and chart anomaly drawer retains forensic detail without jump buttons.
  assert(
    !htmlCap.includes("每日明细") && !htmlCap.includes("异常对话") && !htmlCap.includes("曲线对照") && !htmlCap.includes("tl-subtab-list"),
    "Daily/Gaps subtab navigation must be completely removed from timeline header"
  );
  tlFixture.token_unit = "total";
  tlFixture.buckets = [
    {
      start_ms: capBaseMs, end_ms: capBaseMs + 600000,
      total: 50000000, cum: 50000000, theo_total: 60000000, theo_cum: 60000000, waste: 10000000,
      rate_per_hour: 50000000, rate_smooth: 50000000, theo_rate_per_hour: 60000000, theo_rate_smooth: 60000000,
      calls: 10, input: 3000000, cache: 46000000, output: 1000000, theo_input: 1000000, theo_cache: 48000000,
      waste_tokens: 2000000, waste_usd: 1.5, miss_events: 1, top_cause: "cold_reload", max_mult: 3.0,
      causes: [{ cause: "cold_reload", label: "冷重装", events: 1, waste_tokens: 2000000, waste_usd: 1.5, pct: 100 }],
      by_account: { "mid_yellow@example.com": 50000000 }, dominant_key: "mid_yellow@example.com",
      anomalies: [{ ts_ms: capBaseMs + 120000, cid: "cid-gap-1", title: "SecretAnom Conv", cause: "cold_reload", prev_ctx: 120000, in_t: 450000, ca_t: 0, waste_tokens: 330000, waste_usd: 1.5, prompt: "SecretAnom Prompt text" }]
    }
  ];
  tlFixture.summary = {
    ...origTlSummary,
    theo_direction: "capacity",
    total_spend: 50000000,
    theo_total: 60000000,
    waste_total: 10000000,
    waste_pct: 16.7,
    realization_pct: 83.3,
    miss_events: 1
  };
  const { html: htmlLegacyDaily } = await renderWithState("all", false, (s) => {
    s.config.timeline_open = true;
    s.config.timeline_subtab = "daily";
  }, { clickDataset: { tlAnom: "0" } });
  assert(
    htmlLegacyDaily.includes("分段少用差值") && htmlLegacyDaily.includes("tl-anom-drawer") && htmlLegacyDaily.includes("SecretAnom Prompt text"),
    "Legacy subtab config must render curves view and inline anomaly forensic drawer"
  );
  assert(
    !htmlLegacyDaily.includes("异常榜") && !htmlLegacyDaily.includes("取证 →") && !htmlLegacyDaily.includes("data-tl-subtab") && !htmlLegacyDaily.includes("每日明细"),
    "Removed subtabs and jump links must not render in chart view or anomaly drawer"
  );
  const { html: htmlAnomLegacyPriv } = await renderWithState("all", true, (s) => {
    s.config.timeline_open = true;
    s.config.timeline_subtab = "gaps";
  }, { clickDataset: { tlAnom: "0" } });
  assert(!htmlAnomLegacyPriv.includes("SecretAnom"), "Privacy mode must mask conversation title and prompt inside inline anomaly drawer");
  tlFixture.buckets = origBuckets;
  tlFixture.summary = origTlSummary;

  // Reset Research (@_mohansolo) + all-account diffusion UI + privacy test
  const resetResearchFixture = {
    ok: true,
    official: {
      ok: true,
      status_code: "FRESH_RESET",
      total_resets: 9,
      last_interval_days: 4.7,
      avg_interval_days: 6.2,
      drop_likelihood_pct: 3,
      lead: { handle: "_mohansolo", name: "Varun Mohan", role: "Antigravity 负责人", url: "https://x.com/_mohansolo" },
      latest: {
        id: "2129336314948681895",
        announced_ms: now - 3600000,
        source_url: "https://x.com/_mohansolo/status/2129336314948681895",
        author: "_mohansolo",
        text: "Resetting Gemini quota for everyone!",
        text_zh: "已重置全员 Gemini 配额",
        models: ["Gemini"]
      },
      resets: [
        { id: "2129336314948681895", announced_ms: now - 3600000, models: ["Gemini"], text_zh: "已重置全员 Gemini 配额", delta_days_from_prev: 4.7 }
      ]
    },
    selected_reset: {
      id: "2129336314948681895",
      announced_ms: now - 3600000,
      source_url: "https://x.com/_mohansolo/status/2129336314948681895",
      text: "Resetting Gemini quota for everyone!",
      text_zh: "已重置全员 Gemini 配额",
      models: ["Gemini"]
    },
    live_probe: {
      connected: true,
      email: "locked_cur@example.com",
      realtime_5h: 0.76,
      realtime_wk: 0.85,
      realtime_reset_ms: overnightMs,
      cached_5h: 0.76,
      status_5h: 0.80,
      banked_resets: []
    },
    audit: {
      counts: { verified_reset: 1, propagated_pending: 0, needs_propagation: 1, unknown: 0 },
      revertible_count: 0,
      effective_ms: now - 4200000,
      accounts: [
        { email: "locked_cur@example.com", display_name: "SecretAlpha", is_current: true, last_seen_ms: now - 3000, frac_5h: 0.76, frac_1w: 0.85, correlation_state: "verified_reset", reason: "本地实时命中 Reset", split_brain: { cycles: 26 } },
        { email: "cool_soon@example.com", display_name: "cool_soon", is_current: false, last_seen_ms: now - 120000, frac_5h: 0.0, frac_1w: 0.0, correlation_state: "needs_propagation", reason: "早于 Reset" }
      ]
    }
  };
  const { html: htmlRstBtn, modalHtml: rstModalHtml } = await renderWithState("all", false, null, {
    openResetModal: true,
    resetResearch: resetResearchFixture,
    clickPropagate: true,
    propagateResult: {
      ok: true,
      applied_count: 1,
      message: "已扩散 1 个账号",
      official: resetResearchFixture.official,
      audit: { ...resetResearchFixture.audit, counts: { verified_reset: 1, propagated_pending: 1, needs_propagation: 0, unknown: 0 }, revertible_count: 1 },
      snapshot: {
        ...fixture,
        fleet: { ...fixture.fleet, reset_est_accounts: 1 },
        accounts: fixture.accounts.map((a, idx) => idx === 1 ? { ...a, status: "refreshed", global_reset_sync: { reset_id: "2129336314948681895", verified_live: false }, weekly_info: { ...a.weekly_info, fraction: 1.0, estimated: true }, pools: { gemini: { fraction: 1.0, raw_fraction: 1.0, reset_ms: 0, window: "5h", is_refreshed: false, is_weekly_out: false, burn: null } } } : a)
      }
    }
  });
  assert(htmlRstBtn.includes('id="btn-reset-research"') && htmlRstBtn.includes("Reset推算"), "Topbar Reset调研 button or card Reset推算 chip missing");
  assert(rstModalHtml.includes("@_mohansolo") && rstModalHtml.includes("Varun Mohan") && rstModalHtml.includes("双轨 26 轮") && rstModalHtml.includes("已扩散 1 个账号"), "Reset research modal content missing");

  const { modalHtml: rstPrivModal } = await renderWithState("all", true, null, {
    openResetModal: true,
    resetResearch: resetResearchFixture
  });
  assert(!rstPrivModal.includes("SecretAlpha") && !rstPrivModal.includes("locked_cur@example.com") && rstPrivModal.includes("账号 1"), "Privacy mode leaked identity inside Reset modal");

  // Official agy_cli live probe card + multi-source health strip check
  const agyResetFixture = {
    ...resetResearchFixture,
    official: {
      ...resetResearchFixture.official,
      median_interval_days: 7.0,
      drop_likelihood_pct: null,
      sources_summary: { ok: 3, total: 4, mode: "multi_source" },
      sources: [
        { id: "antigravity_resets", name: "antigravity-resets.com", ok: true, count: 20, latency_ms: 310, error: "" },
        { id: "radarultra_releases", name: "RadarUltra Atom", ok: true, count: 2, latency_ms: 420, error: "" },
        { id: "geminireset_app", name: "geminireset.app", ok: true, count: 20, latency_ms: 510, error: "" },
        { id: "antigravityreset_online", name: "antigravityreset.online", ok: false, count: 0, latency_ms: 6000, error: "timeout" }
      ],
      latest: {
        ...resetResearchFixture.official.latest,
        sources: ["antigravity_resets", "radarultra_releases", "geminireset_app"],
        preserves_weekly_clock: true
      }
    },
    selected_reset: {
      ...resetResearchFixture.selected_reset,
      sources: ["antigravity_resets", "radarultra_releases", "geminireset_app"],
      preserves_weekly_clock: true
    },
    live_probe: {
      connected: true,
      source: "agy_cli",
      email: "locked_cur@example.com",
      realtime_5h: 0.58,
      realtime_wk: 0.60,
      realtime_reset_ms: overnightMs,
      weekly_reset_ms: now + 3 * 86400000,
      claude_5h: 1.0,
      claude_wk: 1.0
    }
  };
  const { modalHtml: agyProbeModal } = await renderWithState("all", false, null, {
    openResetModal: true,
    resetResearch: agyResetFixture
  });
  assert(
    agyProbeModal.includes("官方 CLI 实时额度") && agyProbeModal.includes("agy usage --json") && agyProbeModal.includes("rst-probe-grid is-two"),
    "Official agy_cli probe UI cards missing"
  );
  assert(
    !agyProbeModal.includes("Claude / GPT 配额") && !agyProbeModal.includes("Claude / GPT (3P)") && !agyProbeModal.includes("3P "),
    "Reset modal must NOT display GPT/Claude (3P) quota cells"
  );
  assert(
    agyProbeModal.includes("rst-sources-row") && agyProbeModal.includes("多源 3/4") && agyProbeModal.includes("保留原周刷时间") && agyProbeModal.includes("3 源交叉确认") && agyProbeModal.includes("1w 刷新"),
    "Multi-source health strip, weekly clock preserved chip, or weekly reset tooltip missing"
  );

  // v3.5.0 regression checks: last_error banner, persistent toast, 50% green tier, email-keyed actions, auto theme, Tomorrow +1 fix
  assert(
    builtCssHtml.indexOf('id="ag-toast"') > builtCssHtml.indexOf('id="modal-root"'),
    "Persistent #ag-toast must live outside #app"
  );
  const htmlErrBanner = renderWithState("all", false, (s) => {
    s.connected = false;
    s.status_state = "logged_out";
    s.error = "";
    s.last_error = "登录态未同步：agy CLI 存在新版 v1.5.40";
  });
  assert(htmlErrBanner.includes("登录态未同步：agy CLI 存在新版 v1.5.40"), "Banner must read snap.last_error");
  assert(htmlErrBanner.includes("btn-banner-agy-check") || htmlErrBanner.includes("btn-banner-agy-update"), "Banner action button missing");

  const html50Green = renderWithState("all", false, (s) => {
    s.accounts[2].weekly_info.fraction = 0.497;
    s.accounts[2].pools.gemini.fraction = 0.497;
    s.accounts[2].pools.gemini.raw_fraction = 0.497;
  });
  assert(
    html50Green.includes('meter-pct ok') && !html50Green.includes('meter-pct warn" data-num-key="m5-'),
    "0.497 displayed as 50% must be graded green (ok) instead of yellow (warn)"
  );
  assert(html50Green.includes('data-del-key="'), "Delete action must bind privacy-safe hashed email key");
  assert(html50Green.includes('data-copy-key="'), "Copy email action missing");
  assert(!html50Green.includes('data-del-idx="') && !html50Green.includes('data-pin-idx="'), "Volatile index action attributes must be gone");
  assert(html50Green.includes('data-theme-set="auto"'), "Auto theme button missing");

  // Tomorrow +1 double-count regression test: today 5h cooling account must NOT add a bogus +1 on tomorrow
  const sameDaySoon = new Date(now);
  sameDaySoon.setMinutes(sameDaySoon.getMinutes() + 15);
  const htmlNoDupTomorrow = renderWithState("all", false, (s) => {
    const endOfToday = new Date(now);
    endOfToday.setHours(23, 55, 0, 0);
    const t5 = Math.min(sameDaySoon.getTime(), endOfToday.getTime());
    if (t5 > now + 60000) {
      s.accounts[1].pools.gemini.reset_ms = t5;
    }
  });
  if (sameDaySoon.getDate() === new Date(now).getDate()) {
    const tomorrowIdx = htmlNoDupTomorrow.indexOf("明天");
    const tomorrowChunk = tomorrowIdx >= 0 ? htmlNoDupTomorrow.slice(Math.max(0, tomorrowIdx - 200), tomorrowIdx) : "";
    assert(!tomorrowChunk.includes('class="avail-delta ok">+1</span>'), "Today 5h recovery must not emit bogus +1 on tomorrow");
  }

  // Async agy CLI background install + live progress + visible banner error regression tests
  const agyToolCalls = [];
  const { midHtml: agyMidHtml, html: agyDoneHtml } = await renderWithState("all", false, (s) => {
    s.connected = false;
    s.status_state = "offline";
    s.last_error = "未检测到官方 agy CLI";
    s.agy_cli = { ok: true, installed: false, has_update: true, latest_version: "1.6.4", proxy_route: "系统代理 (127.0.0.1:7897)" };
  }, {
    clickBannerAgyUpdate: true,
    flushScheduled: true,
    onCallServerTool: async (name, args) => {
      if (name !== "apply_agy_cli_update") return undefined;
      agyToolCalls.push(args);
      if (args.background) {
        return {
          structuredContent: {
            ok: true,
            async: true,
            started: true,
            in_progress: true,
            progress: {
              status: "running",
              phase: "downloading",
              downloaded_bytes: 134217728,
              total_bytes: 335544320,
              speed_bps: 1887436,
              pct: 40.0,
              route: "系统代理 (127.0.0.1:7897)",
              target_version: "1.6.4"
            }
          }
        };
      }
      if (args.status_only) {
        return {
          structuredContent: {
            ok: true,
            async: true,
            in_progress: false,
            installed: true,
            updated_version: "1.6.4",
            message: "已安装官方 agy CLI v1.6.4",
            progress: { status: "done", phase: "done", pct: 100, started_at_ms: 1798533450000 },
            // Intentionally include a stale running/syncing progress inside snapshot to verify
            // finishAgyCliUpdateResult never re-arms the poller or freezes the syncing banner.
            snapshot: {
              ...fixture,
              connected: true,
              status_state: "connected",
              last_error: "",
              agy_cli: {
                ok: true,
                installed: true,
                has_update: false,
                current_version: "1.6.4",
                latest_version: "1.6.4",
                update_progress: {
                  status: "running",
                  phase: "syncing",
                  started_at_ms: 1798533450000,
                  message: "安装完成，正在同步账号登录态与实时额度…"
                }
              }
            }
          }
        };
      }
      return undefined;
    }
  });
  assert(
    agyToolCalls.some((a) => a.background === true) && agyToolCalls.some((a) => a.status_only === true),
    "Banner install button must launch background job and poll status_only"
  );
  assert(
    agyMidHtml.includes("agy-prog-wrap") && agyMidHtml.includes("128.0 MB / 320.0 MB") && agyMidHtml.includes("40%") && agyMidHtml.includes("安装中 40%"),
    "Live download progress bar (MB, %, button text) missing during background install"
  );
  assert(
    !agyDoneHtml.includes("agy-prog-wrap") && !agyDoneHtml.includes("未检测到官方 agy CLI") && !agyDoneHtml.includes("正在同步账号登录态"),
    "Progress bar, syncing banner, and offline error banner must clear once install completes and syncs"
  );
  assert.strictEqual(
    agyToolCalls.filter((a) => a.status_only === true).length,
    1,
    "Completed update must not re-arm status_only polling loop"
  );

  const { html: agyErrHtml } = await renderWithState("all", false, (s) => {
    s.connected = false;
    s.status_state = "offline";
    s.last_error = "未检测到官方 agy CLI";
    s.agy_cli = { ok: true, installed: false, has_update: true, latest_version: "1.6.4" };
  }, {
    clickBannerAgyUpdate: true,
    onCallServerTool: async (name) => {
      if (name === "apply_agy_cli_update") {
        throw new Error("Simulated network failure");
      }
      return undefined;
    }
  });
  assert(
    agyErrHtml.includes("Simulated network failure") && agyErrHtml.includes('id="btn-banner-open-update"'),
    "CLI install error must be visible directly on main dashboard banner when modal is closed"
  );

  // Negative regression test: GPT/Claude (3P) quota must never be displayed on dashboard cards
  const htmlNoThirdParty = renderWithState("all", false, (s) => {
    s.accounts[0].pools.third_party = {
      fraction_5h: null,
      raw_fraction_5h: 1.0,
      disabled_5h: true,
      fraction_1w: 0.0,
      week_locked: true,
      effective_fraction: 0.0,
      effective_window: "weekly"
    };
    s.accounts[1].pools.third_party = { fraction_5h: 1.0, fraction_1w: 0.0 };
    s.accounts[2].pools.third_party = {
      fraction_5h: 0.14,
      fraction_1w: 0.80,
      effective_fraction: 0.14,
      effective_window: "5h"
    };
    s.accounts[3].pools.third_party = {
      fraction_5h: 0.85,
      fraction_1w: 0.32,
      effective_fraction: 0.32,
      effective_window: "weekly"
    };
  });
  assert(
    !htmlNoThirdParty.includes("3P ") &&
    !htmlNoThirdParty.includes("tp-pill") &&
    !htmlNoThirdParty.includes("Claude / GPT (3P)") &&
    !htmlNoThirdParty.includes("Claude / GPT 配额"),
    "Main dashboard cards must NOT display any 3P / GPT / Claude quota pills or tooltips"
  );

  // CLI --statusline integration card & 1-click copy command in Settings popover (Windows & Unix)
  const htmlSettingsWin = renderWithState("all", false, null, { openSettings: true, platform: "Win32" });
  assert(
    htmlSettingsWin.includes('id="btn-cli-statusline-copy"') &&
    htmlSettingsWin.includes("复制 CLI 状态栏命令") &&
    htmlSettingsWin.includes("model.quota_bucket") &&
    htmlSettingsWin.includes("零子进程被动同步") &&
    htmlSettingsWin.includes('/statusline &quot;~/.gemini/config/plugins/quota-matrix/bin/quota-matrix.exe --statusline&quot;'),
    "Settings popover missing CLI --statusline integration row or Windows command"
  );
  const htmlSettingsUnix = renderWithState("all", false, null, { openSettings: true, platform: "MacIntel" });
  assert(
    htmlSettingsUnix.includes('/statusline &quot;~/.gemini/config/plugins/quota-matrix/bin/quota-matrix --statusline&quot;') &&
    !htmlSettingsUnix.includes("quota-matrix.exe --statusline"),
    "Settings popover CLI --statusline command must use Unix binary path on non-Windows platforms"
  );

  console.log("UI_BUNDLE_TESTS_OK");
})();
