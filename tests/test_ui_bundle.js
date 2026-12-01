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
execFileSync("python", [path.join(repoRoot, "scripts", "build_ui.py"), "--check"], { stdio: "inherit" });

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
    navigator: { platform: "Win32", userAgent: "Win64" },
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
          callServerTool: async ({ name }) => ({
            structuredContent: name === "get_usage_timeline" ? tlFixture : name === "check_plugin_update" ? updateFixture : snap
          })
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
  const clickDs = opts.clickDataset || (opts.relayLanes ? { tlRstyle: "lanes" } : null);
  if (clickDs) {
    return new Promise((resolve) => setImmediate(() => setImmediate(() => {
      appEl._trigger("click", { target: { closest: (sel) => (sel === "button" ? { dataset: clickDs } : null) } });
      resolve({ html: appEl.innerHTML, modalHtml: modalEl.innerHTML });
    })));
  }
  if (snap.config.timeline_open || opts.runTimers || opts.openUpdateModal) {
    return new Promise((resolve) => setImmediate(() => setImmediate(() => resolve({ html: appEl.innerHTML, modalHtml: modalEl.innerHTML }))));
  }
  return appEl.innerHTML;
}

(async () => {
  const htmlAll = renderWithState("all", false);
  assert(htmlAll.includes("可用时间线"), "Missing availability timeline");
  assert(htmlAll.includes("双额与解锁总览"), "Missing unified matrix");
  assert(htmlAll.includes("is-gap"), "Missing weekly gap connector");
  assert(htmlAll.includes('id="btn-update"'), "Missing check update button in topbar");
  assert(!htmlAll.includes("new-badge"), "NEW badge must stay hidden when up to date");
  assert(!htmlAll.includes("76%"), "Week-locked account must zero stale 5h percent");
  assert(!htmlAll.includes("95%/h"), "Week-locked account must suppress burn rate");
  assert(!htmlAll.includes("mx-pin"), "Obsolete bar pin rings should be absent");
  assert(!/<span class="mx-subtime">\d{2}\/\d{2}\s+\d{2}:\d{2}<\/span>/.test(htmlAll), "5h overnight reset inside mx-subtime must stay compact HH:MM");
  assert(htmlAll.includes('<span class="mx-subtime">03:04</span>'), "Missing compact HH:MM overnight subtime in 5h column");
  assert(htmlAll.includes("mx-pct ok") && htmlAll.includes("mx-pct warn") && htmlAll.includes("mx-pct danger"), "Missing 3-tier quota classes");
  assert(htmlAll.includes("avail-qtxt ok") && htmlAll.includes("avail-qtxt danger"), "Missing 3-tier timeline labels");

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
  assert((htmlSub1.match(/立即可用/g) || []).length === 2, "Only the 2 truly ready accounts may render as 立即可用");
  assert(!htmlSub1.includes("45%/h"), "Sub-1% 5h account must suppress burn whisper");
  assert(htmlSub1.includes("· 5h 冷却"), "Sub-1% 5h account card must show 5h 冷却");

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
  assert(htmlTheoSeg.includes("分段花费：实际 vs 理论"), "Default segmented actual-vs-theo title missing");
  assert(htmlTheoSeg.includes("分段对照") && htmlTheoSeg.includes("全段归一化") && htmlTheoSeg.includes('data-tl-seg="0"') && htmlTheoSeg.includes('data-tl-seg="1"'), "Segmented capsule index bar missing");
  assert(htmlTheoSeg.includes(">100%<") && htmlTheoSeg.includes(">50%<") && htmlTheoSeg.includes('class="tl-seg-reset"') && htmlTheoSeg.includes('class="tl-norm-tag"'), "Normalized 0-100% single-chart view with divider missing");
  assert(htmlTheoSeg.includes('class="tl-spend-line is-theo-dash"'), "Actual spend curve must use staggered dashed class in theo mode");
  assert(htmlTheoSeg.includes('class="tl-rate-line is-theo-dash"'), "Actual rate curve must use staggered dashed class in rate comparison mode");
  assert(htmlTheoSeg.includes("50%") && htmlTheoSeg.includes("100%"), "Normalized segment fit indicators missing");
  assert(!htmlTheoSeg.includes("主要浪费原因") && htmlTheoSeg.includes('class="tl-kpis is-3"'), "Top-right waste cause KPI card must be removed in tokens view");
  assert(htmlTheoSeg.includes('class="tl-anom-mark') && htmlTheoSeg.includes('class="tl-anom-bar"') && htmlTheoSeg.includes("偏离标记 (1)"), "Chart divergence markers and marker bar missing");
  assert(!/class="tl-anom-mark[^"]*"[^>]*data-tip=/.test(htmlTheoSeg), "Chart divergence marks must not emit floating data-tip popups");
  assert(!htmlTheoSeg.includes('class="tl-anom-drawer"'), "Divergence detail drawer must remain collapsed until clicked");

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
  assert(htmlTheoZoom2.includes("第2段：实际 vs 理论") && htmlTheoZoom2.includes(">2.4M<") && htmlTheoZoom2.includes('class="tl-seg-rate-spot"'), "Clicking segment pill must zoom left chart to single-segment absolute Y-axis and highlight rate window");

  const { html: htmlTheoCum } = await renderWithState("all", false, (s) => { s.config.timeline_open = true; }, { clickDataset: { tlTstyle: "cum" } });
  assert(htmlTheoCum.includes("累计花费：实际 vs 理论"), "Toggling to cumulative view must update title");
  assert(htmlTheoCum.includes('class="tl-spend-line is-theo-dash"'), "Cumulative view must preserve staggered dashed lines");
  tlFixture.buckets = origBuckets;
  tlFixture.summary = origTlSummary;

  const { html: htmlTlPriv } = await renderWithState("all", true, (s) => { s.config.timeline_open = true; });
  ["locked_cur", "SecretAlpha", "cool_soon", "mid_yellow", "high_green", "@example.com"].forEach((secret) => {
    assert(!htmlTlPriv.includes(secret), `Privacy leak detected for: ${secret}`);
  });
  assert(htmlTlPriv.includes("账号 1") && htmlTlPriv.includes("账号 2"), "Privacy placeholders missing");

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

  console.log("UI_BUNDLE_TESTS_OK");
})();
