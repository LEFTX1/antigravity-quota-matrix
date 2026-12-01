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
  assert(/<path d="M [^"]+ C [^"]+" class="tl-cum-line"\/>/.test(htmlTl), "Cumulative curve must render as a continuous cubic Bezier path");
  assert(/<path d="M [^"]+ C [^"]+" class="tl-rate-line"/.test(htmlTl), "Rate curve must render as a single continuous cubic Bezier path");
  assert(/<path d="M [^"]+ C [^"]+" class="tl-wl-line"/.test(htmlTl) && htmlTl.includes("100%"), "5h quota waterline overlay & right % axis missing");
  assert(htmlTl.includes("tl-insight-bar") && htmlTl.includes("Cache 81.6%") && htmlTl.includes("5h 满额耐烧效能"), "Enriched insight strip and endurance/cache KPIs missing");
  assert(htmlTl.includes("时间刻度按实际跨度跳变"), "Hover hint should reflect non-linear jumping X-axis timestamps");
  assert(htmlTl.includes(">600K/h<") || htmlTl.includes(">200K/h<"), "Nice rounded Y-axis step labels missing");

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
      release_notes: "- Better badges",
      commands: { windows: "irm https://example.com/install.ps1 | iex" }
    }
  });
  assert(htmlNew.includes('class="btn upd-btn has-new'), "Topbar update button must elevate when update exists");
  assert(htmlNew.includes(">NEW</span>"), "Missing crisp NEW badge on topbar update button");
  assert(modalHtml.includes("v2.3.0") && modalHtml.includes('id="btn-upd-apply"'), "Update modal missing version/apply CTA");

  console.log("UI_BUNDLE_TESTS_OK");
})();
