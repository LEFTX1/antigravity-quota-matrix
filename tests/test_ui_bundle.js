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
const fixture = {
  now_ms: now,
  connected: true,
  status_state: "connected",
  error: "",
  last_poll_ms: now - 3000,
  current: "locked_cur@example.com",
  config: { poll_interval: 30, theme_mode: "dark", sort_mode: "smart", view_mode: "all", privacy_mode: false },
  fleet: {
    total_accounts: 4,
    ready_accounts: 2,
    week_locked_accounts: 1,
    next_reset: { email: "cool_soon@example.com", display_name: "cool_soon", reset_ms: now + 7200 * 1000, is_weekly: false },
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
      pools: { gemini: { fraction: 0.76, raw_fraction: 0.76, reset_ms: now + 4 * 3600000, window: "5h", is_refreshed: false, is_weekly_out: true, burn: { rate_per_hour: 0.95, eta_deplete_ms: now + 3000000 } } }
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
      pools: { gemini: { fraction: 0.0, raw_fraction: 0.0, reset_ms: now + 7200000, window: "5h", is_refreshed: false, is_weekly_out: false, burn: null } }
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
      pools: { gemini: { fraction: 0.35, raw_fraction: 0.35, reset_ms: now + 10000000, window: "5h", is_refreshed: false, is_weekly_out: false, burn: { rate_per_hour: 0.25, eta_deplete_ms: now + 5000000 } } }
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

function renderWithState(viewMode, privacyMode, mutateFn) {
  const snap = JSON.parse(JSON.stringify(fixture));
  snap.config.view_mode = viewMode;
  snap.config.privacy_mode = privacyMode;
  if (mutateFn) mutateFn(snap);

  const elements = new Map();
  const makeEl = (id) => {
    const attrs = new Map();
    return {
      id,
      innerHTML: "",
      textContent: "",
      style: { setProperty() {} },
      classList: { add() {}, remove() {}, toggle() {}, contains() { return false; } },
      dataset: {},
      isConnected: true,
      addEventListener() {},
      querySelectorAll() { return []; },
      closest() { return null; },
      setAttribute(k, v) { attrs.set(k, v); },
      getAttribute(k) { return attrs.get(k); },
      removeAttribute(k) { attrs.delete(k); }
    };
  };
  const appEl = makeEl("app");
  elements.set("app", appEl);
  elements.set("modal-root", makeEl("modal-root"));

  let fakeApp = null;
  const ctx = {
    console, Date, Math, Number, String, Boolean, Array, Map, Set, JSON, RegExp, Error, Promise,
    setTimeout: () => 1, clearTimeout: () => {}, setInterval: () => 1, clearInterval: () => {},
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
          callServerTool: async () => ({ structuredContent: snap })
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
  return appEl.innerHTML;
}

const htmlAll = renderWithState("all", false);
assert(htmlAll.includes("可用时间线"), "Missing availability timeline");
assert(htmlAll.includes("双额与解锁总览"), "Missing unified matrix");
assert(htmlAll.includes("is-gap"), "Missing weekly gap connector");
assert(!htmlAll.includes("76%"), "Week-locked account must zero stale 5h percent");
assert(!htmlAll.includes("95%/h"), "Week-locked account must suppress burn rate");
assert(!htmlAll.includes("mx-pin"), "Obsolete bar pin rings should be absent");
assert(htmlAll.includes("mx-pct ok") && htmlAll.includes("mx-pct warn") && htmlAll.includes("mx-pct danger"), "Missing 3-tier quota classes");
assert(htmlAll.includes("avail-qtxt ok") && htmlAll.includes("avail-qtxt danger"), "Missing 3-tier timeline labels");

const htmlFocusCool = renderWithState("focus", false, (s) => {
  s.accounts = s.accounts.filter((a) => a.status !== "ready");
});
assert(htmlFocusCool.includes("可切 <strong>cool_soon</strong>"), "Focus hint missing switch clock time");

const htmlPriv = renderWithState("all", true);
["locked_cur", "SecretAlpha", "cool_soon", "mid_yellow", "high_green", "@example.com"].forEach((secret) => {
  assert(!htmlPriv.includes(secret), `Privacy leak detected for: ${secret}`);
});
assert(htmlPriv.includes("账号 1") && htmlPriv.includes("账号 2"), "Privacy placeholders missing");

console.log("UI_BUNDLE_TESTS_OK");
