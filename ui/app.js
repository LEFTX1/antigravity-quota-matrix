(() => {
  const ExtApps = window.__MCP_EXT_APPS__;
  if (!ExtApps || !ExtApps.App) {
    throw new Error("MCP Ext-Apps SDK failed to load");
  }
  const APP_VERSION = "3.5.3";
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
    confirmDelEmail: "",
    flipKey: "",
    lastDigest: "",
    pollInFlight: false,
    themeMode: "auto",
    themeDirty: false,
    hostTheme: "dark",
    lang: "auto",
    sortMode: "smart",
    sortDirty: false,
    calHorizon: "auto",
    calEventFilter: "all",
    searchQuery: "",
    statusFilter: "all",
    diagOpen: false,
    diagLoading: false,
    diagData: null,
    proxyTestResult: null,
    proxyTesting: false,
    resetCheckedEmails: new Set(),
    timelinePinnedIdx: -1,
    tlSelectedAnomalyKey: "",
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
    agyUpdateChecking: false,
    agyUpdateApplying: false,
    agyUpdateInfo: null,
    agyUpdateProgress: null,
    agyUpdateLastDoneStartMs: 0,
    agyUpdateNotice: "",
    agyUpdateErr: "",
    agyCopiedUntil: 0,
    cliStatuslineCopiedUntil: 0,
    proxyInputDraft: "",
    proxyDirty: false,
    proxySaving: false,
    resetModalOpen: false,
    resetLoading: false,
    resetPropagating: false,
    resetData: null,
    resetSelectedId: "",
    resetNotice: "",
    resetErr: "",
    hudBusy: false,
    timelineOpen: false,
    timelineDirty: false,
    timelineScope: "all",
    timelineMetric: "tokens",
    timelineTokenUnit: "total",
    timelineRange: "24h",
    timelineGranularity: "auto",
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
    tlGapZoom: true,
    tlTheoSegIdx: -1,
    tlSelectedAnomalyIdx: -1,
    tlAnomalyShowAll: false,
    tlShowWaterline: false,
    timelineLayout: null,
    timelineLastFetchAt: 0,
    timelineSeq: 0,
    updCopiedUntil: 0,
    privacyMorphPending: false,
    dualLimitedExpanded: false,
    lastOpenModalKind: ""
  };

  let toastTimer = null;
  let updCopyTimer = null;
  let agyCopyTimer = null;
  let cliSlCopyTimer = null;
  let lastSyncedHudTheme = "";

  const AVATAR_TONES = [
    "#5b6ef5", "#8b5cf6", "#0ea5e9", "#10b981", "#d97757", "#e11d48", "#d97706", "#0d9488"
  ];
  function avatarToneFor(email) {
    const h = QMMotion.hashKey(email || "?");
    let n = 0;
    for (let i = 0; i < h.length; i += 1) n = (n * 31 + h.charCodeAt(i)) >>> 0;
    return AVATAR_TONES[n % AVATAR_TONES.length];
  }

  function effectiveLang() {
    if (S.lang === "zh" || S.lang === "en") return S.lang;
    try {
      return /^en/i.test(navigator.language || "") ? "en" : "zh";
    } catch {
      return "zh";
    }
  }
  const I18N_MAP = {
    title: { zh: "额度监控", en: "Quota Monitor" },
    focus: { zh: "聚焦", en: "Focus" },
    all: { zh: "全景", en: "All" },
    avail_title: { zh: "可用时间线", en: "Availability Rail" },
    settings: { zh: "设置", en: "Settings" },
  };
  function tr(key, fallback) {
    const ent = I18N_MAP[key];
    if (!ent) return fallback;
    return ent[effectiveLang()] || ent.zh || fallback;
  }

  function fallbackCopyText(text) {
    try {
      const ta = document.createElement("textarea");
      ta.value = String(text || "");
      ta.style.position = "fixed";
      ta.style.opacity = "0";
      document.body.appendChild(ta);
      ta.select?.();
      const ok = Boolean(document.execCommand?.("copy"));
      ta.remove?.();
      return ok;
    } catch {
      return false;
    }
  }

  async function safeCopyText(text) {
    try {
      await navigator.clipboard.writeText(String(text || ""));
      return true;
    } catch {
      return fallbackCopyText(text);
    }
  }

  // ── QMMotion: Analytical Spring Solver, Sliding Indicators, Drawers & FLIP ─
  const QMMotion = (() => {
    const SPRINGS = {
      selection: { stiffness: 320, damping: 30 },
      highlight: { stiffness: 500, damping: 40 },
      height: { stiffness: 300, damping: 35 },
      number: { stiffness: 130, damping: 24 },
      pop: { stiffness: 420, damping: 26 }
    };

    let reducedMotion = false;
    try {
      const mql = window.matchMedia("(prefers-reduced-motion: reduce)");
      reducedMotion = Boolean(mql.matches);
      mql.addEventListener?.("change", (ev) => { reducedMotion = Boolean(ev.matches); });
    } catch {}

    const isBrowser = () => Boolean(
      typeof window !== "undefined"
      && typeof window.getComputedStyle === "function"
      && typeof performance !== "undefined"
      && typeof performance.now === "function"
      && typeof requestAnimationFrame === "function"
      && typeof cancelAnimationFrame === "function"
    );

    const canAnimate = () => isBrowser() && !reducedMotion;

    // Privacy-safe deterministic FNV-1a key (never leaks email/alias substrings into DOM)
    function hashKey(str) {
      let h = 0x811c9dc5;
      const s = String(str || "");
      for (let i = 0; i < s.length; i += 1) {
        h ^= s.charCodeAt(i);
        h = Math.imul(h, 0x01000193);
      }
      return "k" + (h >>> 0).toString(36);
    }

    // Exact closed-form damped harmonic oscillator (unit mass m = 1)
    function solveSpring(x0, v0, stiffness, damping, tSec) {
      if (tSec <= 0) return { x: x0, v: v0 };
      const w0 = Math.sqrt(stiffness);
      const zeta = damping / (2 * w0);
      if (zeta < 0.9999) {
        const wd = w0 * Math.sqrt(1 - zeta * zeta);
        const env = Math.exp(-zeta * w0 * tSec);
        const A = x0;
        const B = (v0 + zeta * w0 * x0) / wd;
        const cos = Math.cos(wd * tSec);
        const sin = Math.sin(wd * tSec);
        const x = env * (A * cos + B * sin);
        const v = env * ((-zeta * w0 * A + wd * B) * cos + (-zeta * w0 * B - wd * A) * sin);
        return { x, v };
      }
      if (zeta <= 1.0001) {
        const env = Math.exp(-w0 * tSec);
        const A = x0;
        const B = v0 + w0 * x0;
        const x = env * (A + B * tSec);
        const v = env * (B - w0 * (A + B * tSec));
        return { x, v };
      }
      const sq = Math.sqrt(zeta * zeta - 1);
      const r1 = -w0 * (zeta - sq);
      const r2 = -w0 * (zeta + sq);
      const c2 = (v0 - r1 * x0) / (r2 - r1);
      const c1 = x0 - c2;
      const e1 = Math.exp(r1 * tSec);
      const e2 = Math.exp(r2 * tSec);
      return { x: c1 * e1 + c2 * e2, v: c1 * r1 * e1 + c2 * r2 * e2 };
    }

    const indCache = new Map();     // segGroup -> { x, y, w, h, vx, vy, vw, vh }
    const indRafs = new Map();      // segGroup -> rafId
    const numCache = new Map();     // numKey -> { val, text }
    const numRafs = new Map();      // numKey -> rafId
    const barCache = new Map();     // barKey -> pct
    const icoCache = new Map();     // icoKey -> state
    const flipPrev = new Map();     // flipId -> DOMRect
    let drawerPrevH = { tl: null, tlOpen: false, settings: null, settingsOpen: false, anom: null, anomOpen: false, dualFoldOpen: false };
    let tlHeightRaf = 0;
    let tlLiveState = null;         // { h, v }
    let tlResizeObs = null;
    let rootResizeObs = null;
    let settingsRaf = 0;
    let anomRaf = 0;
    let dualFoldRaf = 0;
    let bootNumRaf = 0;
    let modalTriggerEl = null;
    let modalOriginCss = "50% 50%";
    let modalExitTimer = 0;
    let capturedFocus = null;
    let hadRenderedOnce = false;

    function suppressThemeTransitions(fn) {
      const docEl = document.documentElement;
      if (!isBrowser() || !docEl?.classList) {
        fn();
        return;
      }
      docEl.classList.add("qm-no-trans");
      fn();
      void docEl.offsetHeight;
      requestAnimationFrame(() => {
        requestAnimationFrame(() => {
          docEl.classList.remove("qm-no-trans");
        });
      });
    }

    function describeFocusTarget(el) {
      if (!el || !root || typeof root.contains !== "function" || !root.contains(el)) return null;
      if (el.id) return `#${el.id}`;
      const attrs = [
        "data-view-set", "data-theme-set", "data-tl-range", "data-tl-day",
        "data-tl-lmode", "data-tl-rmode", "data-tl-rstyle", "data-tl-tstyle",
        "data-tl-gzoom", "data-tl-scope-idx", "data-tl-seg", "data-sort-mode",
        "data-poll-set", "data-cal-horizon", "data-hud-pill-item", "data-hud-side-follow",
        "data-hud-ctx-scale", "data-pricing-mode", "data-cache-ttl", "data-toggle-dual-fold"
      ];
      for (const a of attrs) {
        const v = el.getAttribute?.(a);
        if (v !== null && v !== undefined) return `[${a}="${String(v).replace(/"/g, '\\"')}"]`;
      }
      return null;
    }

    function captureBeforeRender(scope) {
      if (!isBrowser() || !scope) return;
      capturedFocus = describeFocusTarget(document.activeElement);

      // Snapshot indicator boxes (preserving live velocity if mid-flight)
      scope.querySelectorAll?.("[data-seg-group]").forEach((grp) => {
        const gid = grp.dataset?.segGroup;
        if (!gid) return;
        if (indRafs.has(gid)) {
          cancelAnimationFrame(indRafs.get(gid));
          indRafs.delete(gid);
          return; // indCache already holds live position & velocity
        }
        const itemSel = grp.dataset?.segItem ? `${grp.dataset.segItem}.active` : ".active";
        const act = grp.querySelector?.(itemSel);
        if (act) {
          indCache.set(gid, {
            x: act.offsetLeft, y: act.offsetTop,
            w: act.offsetWidth, h: act.offsetHeight,
            vx: 0, vy: 0, vw: 0, vh: 0
          });
        }
      });

      // Snapshot card rects for FLIP
      flipPrev.clear();
      scope.querySelectorAll?.("[data-flip-id]").forEach((el) => {
        const id = el.dataset?.flipId;
        if (id && typeof el.getBoundingClientRect === "function") {
          flipPrev.set(id, el.getBoundingClientRect());
        }
      });

      // Snapshot collapsible container heights
      const tlEl = document.getElementById("tl-panel");
      if (tlEl && typeof tlEl.getBoundingClientRect === "function") {
        drawerPrevH.tl = tlLiveState ? tlLiveState.h : tlEl.getBoundingClientRect().height;
        drawerPrevH.tlOpen = !tlEl.classList.contains("is-collapsed");
      } else {
        drawerPrevH.tl = null;
      }
      const setEl = document.getElementById("settings-panel");
      drawerPrevH.settings = setEl && typeof setEl.getBoundingClientRect === "function" ? setEl.getBoundingClientRect().height : 0;
      drawerPrevH.settingsOpen = Boolean(setEl);

      const anomEl = scope.querySelector?.(".tl-anom-drawer");
      drawerPrevH.anom = anomEl && typeof anomEl.getBoundingClientRect === "function" ? anomEl.getBoundingClientRect().height : 0;
      drawerPrevH.anomOpen = Boolean(anomEl);

      const dualEl = document.getElementById("dual-fold-body");
      drawerPrevH.dualFoldOpen = Boolean(dualEl);

      // Snapshot active number values & bars
      scope.querySelectorAll?.("[data-num-key]").forEach((el) => {
        const k = el.dataset?.numKey;
        const v = Number(el.dataset?.numVal);
        if (k && Number.isFinite(v) && !numRafs.has(k)) {
          numCache.set(k, { val: v, text: el.textContent });
        }
      });
      scope.querySelectorAll?.("[data-bar-key]").forEach((el) => {
        const k = el.dataset?.barKey;
        const p = Number(el.dataset?.barPct);
        if (k && Number.isFinite(p)) barCache.set(k, p);
      });
    }

    function placeIndicator(ind, x, y, w, h) {
      ind.style.transform = `translate3d(${x.toFixed(2)}px, ${y.toFixed(2)}px, 0)`;
      ind.style.width = `${w.toFixed(2)}px`;
      ind.style.height = `${h.toFixed(2)}px`;
    }

    function syncIndicators(scope, allowAnimate = true) {
      if (!isBrowser() || !scope) return;
      scope.querySelectorAll?.("[data-seg-group]").forEach((grp) => {
        const gid = grp.dataset?.segGroup;
        if (!gid) return;
        const itemSel = grp.dataset?.segItem ? `${grp.dataset.segItem}.active` : ".active";
        const act = grp.querySelector?.(itemSel);
        let ind = grp.querySelector?.(":scope > .qm-seg-indicator");
        if (!act) {
          if (ind) ind.remove();
          delete grp.dataset.segReady;
          return;
        }
        if (!ind) {
          ind = document.createElement("span");
          ind.className = "qm-seg-indicator";
          ind.setAttribute("aria-hidden", "true");
          if (typeof grp.insertBefore === "function") grp.insertBefore(ind, grp.firstChild);
        }
        grp.dataset.segReady = "1";

        const tx = act.offsetLeft;
        const ty = act.offsetTop;
        const tw = act.offsetWidth;
        const th = act.offsetHeight;
        const prev = indCache.get(gid);

        if (indRafs.has(gid)) {
          cancelAnimationFrame(indRafs.get(gid));
          indRafs.delete(gid);
        }

        const moved = prev && (
          Math.abs(prev.x - tx) > 0.6
          || Math.abs(prev.y - ty) > 0.6
          || Math.abs(prev.w - tw) > 0.6
          || Math.abs(prev.h - th) > 0.6
        );

        if (!allowAnimate || !canAnimate() || !moved || !hadRenderedOnce) {
          placeIndicator(ind, tx, ty, tw, th);
          delete ind.dataset.sliding;
          indCache.set(gid, { x: tx, y: ty, w: tw, h: th, vx: 0, vy: 0, vw: 0, vh: 0 });
          return;
        }

        const dx0 = prev.x - tx;
        const dy0 = prev.y - ty;
        const dw0 = prev.w - tw;
        const dh0 = prev.h - th;
        const vx0 = prev.vx || 0;
        const vy0 = prev.vy || 0;
        const vw0 = prev.vw || 0;
        const vh0 = prev.vh || 0;
        const { stiffness, damping } = SPRINGS.selection;
        const t0 = performance.now();
        ind.dataset.sliding = "1";
        placeIndicator(ind, prev.x, prev.y, prev.w, prev.h);

        const step = (now) => {
          if (!ind.isConnected) {
            indRafs.delete(gid);
            return;
          }
          const tSec = Math.min(2, (now - t0) / 1000);
          const sx = solveSpring(dx0, vx0, stiffness, damping, tSec);
          const sy = solveSpring(dy0, vy0, stiffness, damping, tSec);
          const sw = solveSpring(dw0, vw0, stiffness, damping, tSec);
          const sh = solveSpring(dh0, vh0, stiffness, damping, tSec);
          const cx = tx + sx.x;
          const cy = ty + sy.x;
          const cw = Math.max(4, tw + sw.x);
          const ch = Math.max(4, th + sh.x);
          placeIndicator(ind, cx, cy, cw, ch);
          indCache.set(gid, { x: cx, y: cy, w: cw, h: ch, vx: sx.v, vy: sy.v, vw: sw.v, vh: sh.v });

          const done = Math.abs(sx.x) < 0.25 && Math.abs(sy.x) < 0.25
            && Math.abs(sw.x) < 0.25 && Math.abs(sh.x) < 0.25
            && Math.abs(sx.v) < 2 && Math.abs(sy.v) < 2 && Math.abs(sw.v) < 2;
          if (done || tSec >= 1.1) {
            placeIndicator(ind, tx, ty, tw, th);
            delete ind.dataset.sliding;
            indCache.set(gid, { x: tx, y: ty, w: tw, h: th, vx: 0, vy: 0, vw: 0, vh: 0 });
            indRafs.delete(gid);
            return;
          }
          indRafs.set(gid, requestAnimationFrame(step));
        };
        indRafs.set(gid, requestAnimationFrame(step));
      });
    }

    function springHeight(el, fromH, toH, springCfg, onRaf, onDone) {
      if (!canAnimate() || !el || Math.abs(toH - fromH) < 2) {
        if (el) { el.style.height = ""; el.style.overflow = ""; }
        if (onDone) onDone();
        return;
      }
      const x0 = fromH - toH;
      const v0 = (el._qmVelH || 0);
      const t0 = performance.now();
      el.style.overflow = "hidden";
      el.style.height = `${fromH.toFixed(1)}px`;

      const tick = (now) => {
        if (!el.isConnected) {
          if (onDone) onDone();
          return;
        }
        const tSec = Math.min(2, (now - t0) / 1000);
        const s = solveSpring(x0, v0, springCfg.stiffness, springCfg.damping, tSec);
        const h = Math.max(0, toH + s.x);
        el.style.height = `${h.toFixed(1)}px`;
        el._qmVelH = s.v;
        if (el.id === "tl-panel") tlLiveState = { h, v: s.v };

        if ((Math.abs(s.x) < 0.4 && Math.abs(s.v) < 3) || tSec >= 0.9) {
          el.style.height = "";
          el.style.overflow = "";
          el._qmVelH = 0;
          if (el.id === "tl-panel") tlLiveState = null;
          if (onDone) onDone();
          return;
        }
        onRaf(requestAnimationFrame(tick));
      };
      onRaf(requestAnimationFrame(tick));
    }

    function playDrawers(scope) {
      if (!canAnimate() || !hadRenderedOnce) return;

      // 1. Timeline drawer expand / content resize
      if (tlResizeObs) { try { tlResizeObs.disconnect(); } catch {} tlResizeObs = null; }
      if (tlHeightRaf) { cancelAnimationFrame(tlHeightRaf); tlHeightRaf = 0; }
      const tlEl = document.getElementById("tl-panel");
      if (tlEl && drawerPrevH.tl !== null) {
        const isNowOpen = !tlEl.classList.contains("is-collapsed");
        const targetH = tlEl.getBoundingClientRect().height;
        if (Math.abs(targetH - drawerPrevH.tl) >= 6 && (isNowOpen || drawerPrevH.tlOpen !== isNowOpen)) {
          springHeight(tlEl, drawerPrevH.tl, targetH, SPRINGS.height, (id) => { tlHeightRaf = id; });
          const bodyEl = tlEl.querySelector?.(".tl-drawer-body");
          if (bodyEl && isNowOpen && !drawerPrevH.tlOpen && typeof bodyEl.animate === "function") {
            bodyEl.animate(
              [
                { opacity: 0, transform: "translateY(8px)", filter: "blur(2px)" },
                { opacity: 1, transform: "translateY(0)", filter: "blur(0px)" }
              ],
              { duration: 280, easing: "cubic-bezier(0.23, 1, 0.32, 1)", fill: "both" }
            );
          }
        }
        // Observe async height growth inside open timeline panel (e.g. chart mount)
        const innerBody = tlEl.querySelector?.(".tl-drawer-body");
        if (isNowOpen && innerBody && typeof ResizeObserver === "function") {
          let lastInnerH = innerBody.offsetHeight;
          tlResizeObs = new ResizeObserver(() => {
            if (!tlEl.isConnected || !innerBody.isConnected) return;
            const nextInnerH = innerBody.offsetHeight;
            if (Math.abs(nextInnerH - lastInnerH) >= 4) {
              lastInnerH = nextInnerH;
              syncIndicators(tlEl, false);
            }
          });
          tlResizeObs.observe(innerBody);
        }
      }

      // 2. Settings popover enter
      if (settingsRaf) { cancelAnimationFrame(settingsRaf); settingsRaf = 0; }
      const setEl = document.getElementById("settings-panel");
      if (setEl && !drawerPrevH.settingsOpen) {
        const targetH = setEl.getBoundingClientRect().height;
        springHeight(setEl, 0, targetH, SPRINGS.height, (id) => { settingsRaf = id; });
        if (typeof setEl.animate === "function") {
          setEl.animate(
            [
              { opacity: 0, transform: "translateY(-6px) scale(0.985)", filter: "blur(2px)" },
              { opacity: 1, transform: "translateY(0) scale(1)", filter: "blur(0px)" }
            ],
            { duration: 240, easing: "cubic-bezier(0.23, 1, 0.32, 1)", fill: "both" }
          );
        }
      }

      // 3. Inline anomaly forensic drawer enter
      if (anomRaf) { cancelAnimationFrame(anomRaf); anomRaf = 0; }
      const anomEl = scope.querySelector?.(".tl-anom-drawer");
      if (anomEl && !drawerPrevH.anomOpen) {
        const targetH = anomEl.getBoundingClientRect().height;
        springHeight(anomEl, 0, targetH, SPRINGS.height, (id) => { anomRaf = id; });
        if (typeof anomEl.animate === "function") {
          anomEl.animate(
            [
              { opacity: 0, transform: "translateY(6px)", filter: "blur(2px)" },
              { opacity: 1, transform: "translateY(0)", filter: "blur(0px)" }
            ],
            { duration: 240, easing: "cubic-bezier(0.23, 1, 0.32, 1)", fill: "both" }
          );
        }
      }

      // 4. Dual-limited folded account cards drawer enter
      if (dualFoldRaf) { cancelAnimationFrame(dualFoldRaf); dualFoldRaf = 0; }
      const dualEl = document.getElementById("dual-fold-body");
      if (dualEl && !drawerPrevH.dualFoldOpen) {
        const targetH = dualEl.getBoundingClientRect().height;
        springHeight(dualEl, 0, targetH, SPRINGS.height, (id) => { dualFoldRaf = id; });
        if (typeof dualEl.animate === "function") {
          dualEl.animate(
            [
              { opacity: 0, transform: "translateY(8px)", filter: "blur(2px)" },
              { opacity: 1, transform: "translateY(0)", filter: "blur(0px)" }
            ],
            { duration: 260, easing: "cubic-bezier(0.22, 1, 0.36, 1)", fill: "both" }
          );
        }
      }
    }

    function collapseAndRun(el, targetH, onDone) {
      if (!canAnimate() || !el || typeof el.getBoundingClientRect !== "function" || typeof el.animate !== "function") {
        onDone();
        return;
      }
      const curH = el.getBoundingClientRect().height;
      if (curH <= targetH + 4) {
        onDone();
        return;
      }
      el.style.overflow = "hidden";
      const anim = el.animate(
        [
          { height: `${curH.toFixed(1)}px`, opacity: 1 },
          { height: `${Math.max(0, targetH).toFixed(1)}px`, opacity: targetH === 0 ? 0 : 0.94 }
        ],
        { duration: 160, easing: "cubic-bezier(0.33, 0.17, 0.67, 0.5)", fill: "forwards" }
      );
      let done = false;
      const finish = () => {
        if (done) return;
        done = true;
        onDone();
      };
      anim.onfinish = finish;
      anim.oncancel = finish;
      setTimeout(finish, 200);
    }

    function playBootEntrance(scope) {
      if (!canAnimate() || hadRenderedOnce || !scope) return;
      const nodes = [
        scope.querySelector?.(".topbar"),
        scope.querySelector?.(".avail-card"),
        scope.querySelector?.(".tl-card"),
        ...(scope.querySelectorAll?.(".acct-grid > .acct-card") || []),
        scope.querySelector?.(".dual-fold"),
        ...(scope.querySelectorAll?.(".focus-wrap > *") || [])
      ].filter(Boolean);
      const seen = new Set();
      let order = 0;
      nodes.forEach((el) => {
        if (seen.has(el)) return;
        seen.add(el);
        const delay = Math.min(320, order * 42);
        order += 1;
        el.style.setProperty("--boot-delay", `${delay}ms`);
        el.classList.add("qm-boot-stagger");
        const clear = () => {
          el.classList.remove("qm-boot-stagger");
          el.style.removeProperty("--boot-delay");
        };
        el.addEventListener("animationend", clear, { once: true });
        setTimeout(clear, delay + 500);
      });
    }

    function playFlipAndBars(scope) {
      if (!canAnimate()) return;

      if (!hadRenderedOnce) {
        // First-open simultaneous silky progress-bar sweep from 0%
        scope.querySelectorAll?.("[data-bar-key]").forEach((el, idx) => {
          const k = el.dataset?.barKey;
          const nextPct = Number(el.dataset?.barPct);
          if (k && Number.isFinite(nextPct)) barCache.set(k, nextPct);
          if (Number.isFinite(nextPct) && nextPct > 0 && typeof el.animate === "function") {
            el.animate(
              [{ width: "0%" }, { width: `${nextPct}%` }],
              { duration: 540, delay: Math.min(220, idx * 24), easing: "cubic-bezier(0.22, 1, 0.36, 1)", fill: "backwards" }
            );
          }
        });
        return;
      }

      // FLIP account cards on reorder/pin/sort/view shift
      if (flipPrev.size > 0) {
        scope.querySelectorAll?.("[data-flip-id]").forEach((el) => {
          const id = el.dataset?.flipId;
          const prev = id ? flipPrev.get(id) : null;
          if (!prev || typeof el.getBoundingClientRect !== "function" || typeof el.animate !== "function") return;
          const next = el.getBoundingClientRect();
          const dx = prev.left - next.left;
          const dy = prev.top - next.top;
          if (Math.abs(dx) > 1.5 || Math.abs(dy) > 1.5) {
            el.animate(
              [
                { transform: `translate3d(${dx.toFixed(1)}px, ${dy.toFixed(1)}px, 0)` },
                { transform: "translate3d(0, 0, 0)" }
              ],
              { duration: 280, easing: "cubic-bezier(0.22, 1, 0.36, 1)" }
            );
          }
        });
      }

      // Smooth meter fill width glide when value changed across innerHTML swap
      scope.querySelectorAll?.("[data-bar-key]").forEach((el) => {
        const k = el.dataset?.barKey;
        const nextPct = Number(el.dataset?.barPct);
        const prevPct = k ? barCache.get(k) : undefined;
        if (prevPct !== undefined && Number.isFinite(nextPct) && Math.abs(nextPct - prevPct) >= 1 && typeof el.animate === "function") {
          el.animate(
            [{ width: `${prevPct}%` }, { width: `${nextPct}%` }],
            { duration: 360, easing: "cubic-bezier(0.23, 1, 0.32, 1)" }
          );
        }
        if (k && Number.isFinite(nextPct)) barCache.set(k, nextPct);
      });
    }

    function formatRollingVal(val, el) {
      const fmt = el.dataset?.numFmt || "int";
      if (fmt === "pct") return `${Math.round(val)}%`;
      if (fmt === "pct1") return `Cache ${val.toFixed(1)}%`;
      if (fmt === "ratio") return `${Math.round(val)}/${el.dataset?.numTotal || 0} 可用`;
      return String(Math.round(val));
    }

    function playNumbers(scope) {
      if (!isBrowser() || !scope) return;
      const bootBatch = [];
      scope.querySelectorAll?.("[data-num-key]").forEach((el, idx) => {
        const k = el.dataset?.numKey;
        const nextVal = Number(el.dataset?.numVal);
        const finalText = el.textContent;
        if (!k || !Number.isFinite(nextVal) || nextVal < 0) return;

        const prev = numCache.get(k);
        numCache.set(k, { val: nextVal, text: finalText });

        if (!canAnimate()) return;

        // First-open simultaneous silky number roll-up from 0 across all cards & topbar!
        if (!hadRenderedOnce) {
          if (nextVal > 0) {
            const isRatioChip = el.dataset?.numFmt === "ratio";
            const textNode = isRatioChip ? [...el.childNodes].find((n) => n.nodeType === 3) : null;
            const zeroStr = formatRollingVal(0, el);
            if (textNode) textNode.nodeValue = zeroStr;
            else el.textContent = zeroStr;
            bootBatch.push({
              el,
              textNode,
              target: nextVal,
              finalText: isRatioChip ? finalText.trim() : finalText,
              delayMs: Math.min(220, idx * 24)
            });
          }
          return;
        }

        if (!prev || Math.abs(nextVal - prev.val) < 0.05) {
          return;
        }
        if (numRafs.has(k)) {
          cancelAnimationFrame(numRafs.get(k));
          numRafs.delete(k);
        }

        // Count-badge pop bump when ready account count increases
        if (el.dataset?.numFmt === "ratio" && nextVal > prev.val && typeof el.animate === "function") {
          el.animate(
            [{ transform: "scale(1.10)" }, { transform: "scale(1)" }],
            { duration: 300, easing: "cubic-bezier(0.23, 1, 0.32, 1)" }
          );
        }

        const startVal = prev.val;
        const delta0 = startVal - nextVal;
        const { stiffness, damping } = SPRINGS.number;
        const t0 = performance.now();
        const isRatioChip = el.dataset?.numFmt === "ratio";
        const textNode = isRatioChip ? [...el.childNodes].find((n) => n.nodeType === 3) : null;

        const step = (now) => {
          if (!el.isConnected) {
            numRafs.delete(k);
            return;
          }
          const tSec = Math.min(1.5, (now - t0) / 1000);
          const s = solveSpring(delta0, 0, stiffness, damping, tSec);
          const cur = nextVal + s.x;
          const str = formatRollingVal(cur, el);
          if (textNode) textNode.nodeValue = str;
          else el.textContent = str;

          if ((Math.abs(s.x) < 0.08 && Math.abs(s.v) < 0.4) || tSec >= 0.75) {
            if (textNode) textNode.nodeValue = finalText.trim();
            else el.textContent = finalText;
            numRafs.delete(k);
            return;
          }
          numRafs.set(k, requestAnimationFrame(step));
        };
        numRafs.set(k, requestAnimationFrame(step));
      });

      if (bootBatch.length) {
        if (bootNumRaf) cancelAnimationFrame(bootNumRaf);
        const t0 = performance.now();
        const durMs = 600;
        const tickBoot = (now) => {
          let any = false;
          for (let i = 0; i < bootBatch.length; i += 1) {
            const it = bootBatch[i];
            if (!it.el.isConnected) continue;
            const elapsed = now - t0 - it.delayMs;
            if (elapsed <= 0) {
              any = true;
              continue;
            }
            const p = Math.min(1, elapsed / durMs);
            const eased = 1 - Math.pow(1 - p, 4);
            const out = p < 1 ? formatRollingVal(it.target * eased, it.el) : it.finalText;
            if (it.textNode) it.textNode.nodeValue = out;
            else it.el.textContent = out;
            if (p < 1) any = true;
          }
          if (any) bootNumRaf = requestAnimationFrame(tickBoot);
          else bootNumRaf = 0;
        };
        bootNumRaf = requestAnimationFrame(tickBoot);
      }
    }

    function playIconSwaps(scope) {
      if (!isBrowser() || !scope) return;
      scope.querySelectorAll?.("[data-ico-key]").forEach((el) => {
        const k = el.dataset?.icoKey;
        const st = el.dataset?.icoState || "";
        if (!k) return;
        const prev = icoCache.get(k);
        icoCache.set(k, st);
        if (hadRenderedOnce && prev !== undefined && prev !== st) {
          el.classList.add("qm-ico-swap");
        }
      });
    }

    function playPrivacyMorph(scope) {
      if (!S.privacyMorphPending) return;
      S.privacyMorphPending = false;
      if (!canAnimate() || !scope) return;
      scope.querySelectorAll?.(".avatar, .acct-name, .avail-ev-who, .tl-scope-pill, .tl-share-chip-name, .dual-fold-chip-name").forEach((el) => {
        el.classList.add("qm-privacy-morph");
      });
    }

    function ensureRootResizeObserver(scope) {
      if (rootResizeObs || !isBrowser() || typeof ResizeObserver !== "function" || !scope) return;
      rootResizeObs = new ResizeObserver(() => {
        syncIndicators(scope, false);
      });
      rootResizeObs.observe(scope);
    }

    function afterRender(scope) {
      if (!isBrowser() || !scope) return;
      ensureRootResizeObserver(scope);

      // Restore focus across re-renders if user was focused inside #app and no modal is open
      if (capturedFocus && !anyModalOpen()) {
        const target = scope.querySelector?.(capturedFocus);
        if (target && typeof target.focus === "function" && document.activeElement !== target) {
          try { target.focus({ preventScroll: true }); } catch {}
        }
      }
      capturedFocus = null;

      syncIndicators(scope, true);
      playBootEntrance(scope);
      playDrawers(scope);
      playFlipAndBars(scope);
      playNumbers(scope);
      playIconSwaps(scope);
      playPrivacyMorph(scope);
      hadRenderedOnce = true;
    }

    function rememberTrigger(el) {
      if (!isBrowser() || !el) return;
      modalTriggerEl = el;
      if (typeof el.getBoundingClientRect === "function") {
        const r = el.getBoundingClientRect();
        const vw = Math.max(1, window.innerWidth || 1);
        const vh = Math.max(1, window.innerHeight || 1);
        const rawX = ((r.left + r.width / 2) / vw) * 100;
        const rawY = ((r.top + r.height / 2) / vh) * 100;
        // Subtle origin bias toward trigger while keeping centered dialog visually balanced
        const ox = Math.max(34, Math.min(66, 50 + (rawX - 50) * 0.36));
        const oy = Math.max(30, Math.min(70, 50 + (rawY - 50) * 0.36));
        modalOriginCss = `${ox.toFixed(1)}% ${oy.toFixed(1)}%`;
      } else {
        modalOriginCss = "50% 50%";
      }
    }

    function onModalRendered(kind) {
      const wasKind = S.lastOpenModalKind;
      S.lastOpenModalKind = kind;
      if (!isBrowser() || !kind) return;
      const backdrop = document.getElementById("modal-backdrop");
      const dialog = backdrop?.querySelector?.(".modal-dialog");
      if (dialog) {
        dialog.style.setProperty("--modal-origin", modalOriginCss);
      }
      if (wasKind !== kind && backdrop && dialog) {
        backdrop.classList.add("is-entering");
        dialog.classList.add("is-entering");
        if (kind !== "alias") {
          const focusable = dialog.querySelector?.("button:not(:disabled), [href], input:not(:disabled), select:not(:disabled), [tabindex='0']");
          if (focusable && typeof focusable.focus === "function") {
            requestAnimationFrame(() => { try { focusable.focus({ preventScroll: true }); } catch {} });
          }
        }
      }
      playIconSwaps(modalRoot);
    }

    function closeModalWithExit(clearAndRenderFn) {
      clearTimeout(modalExitTimer);
      try { hideTip(true, 420); } catch {}
      const restore = () => {
        const trig = modalTriggerEl;
        modalTriggerEl = null;
        if (isBrowser() && trig && trig.isConnected && typeof trig.focus === "function") {
          requestAnimationFrame(() => { try { trig.focus({ preventScroll: true }); } catch {} });
        }
      };
      if (!canAnimate()) {
        S.lastOpenModalKind = "";
        clearAndRenderFn();
        restore();
        return;
      }
      const backdrop = document.getElementById("modal-backdrop");
      const dialog = backdrop?.querySelector?.(".modal-dialog");
      if (!backdrop || !dialog) {
        S.lastOpenModalKind = "";
        clearAndRenderFn();
        restore();
        return;
      }
      backdrop.classList.remove("is-entering");
      dialog.classList.remove("is-entering");
      backdrop.classList.add("is-exiting");
      dialog.classList.add("is-exiting");
      modalExitTimer = setTimeout(() => {
        S.lastOpenModalKind = "";
        clearAndRenderFn();
        restore();
      }, 145);
    }

    function trapModalFocus(e) {
      if (e.key !== "Tab" || !isBrowser()) return;
      const dialog = modalRoot?.querySelector?.(".modal-dialog");
      if (!dialog) return;
      const items = [...dialog.querySelectorAll("button:not(:disabled), [href], input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex='-1'])")];
      if (!items.length) return;
      const first = items[0];
      const last = items[items.length - 1];
      const active = document.activeElement;
      if (!dialog.contains?.(active)) {
        e.preventDefault();
        (e.shiftKey ? last : first).focus();
        return;
      }
      if (e.shiftKey && active === first) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && active === last) {
        e.preventDefault();
        first.focus();
      }
    }

    return {
      hashKey,
      canAnimate,
      suppressThemeTransitions,
      captureBeforeRender,
      afterRender,
      collapseAndRun,
      rememberTrigger,
      onModalRendered,
      closeModalWithExit,
      trapModalFocus
    };
  })();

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

  function applyTheme(suppressTrans = false) {
    const t = resolvedTheme();
    const prev = document.documentElement.getAttribute?.("data-theme");
    const commit = () => {
      document.documentElement.setAttribute("data-theme", t);
      document.documentElement.style.colorScheme = t;
    };
    if (suppressTrans || (prev && prev !== t)) {
      QMMotion.suppressThemeTransitions(commit);
    } else {
      commit();
    }
    if (S.snap && S.themeMode === "auto" && lastSyncedHudTheme !== t && typeof app.callServerTool === "function") {
      if (S.snap.config?.hud_resolved_theme !== t) {
        lastSyncedHudTheme = t;
        app.callServerTool({ name: "save_ui_prefs", arguments: { hud_resolved_theme: t } }).catch(() => {});
      }
    }
  }

  function tlDayToggleAllowed() {
    return S.timelineMetric === "tokens" && (S.timelineRange === "24h" || S.timelineRange === "7d");
  }

  function effectiveTlGranularity() {
    return tlDayToggleAllowed() ? S.timelineGranularity : "auto";
  }

  function syncPrefsFromSnap(snap, opts) {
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
      if (cfg.timeline_token_unit === "capacity") {
        S.timelineTokenUnit = "total";
      } else if (cfg.timeline_token_unit === "fresh" || cfg.timeline_token_unit === "total" || cfg.timeline_token_unit === "usd") {
        S.timelineTokenUnit = cfg.timeline_token_unit;
      }
      if (["1h", "6h", "24h", "7d", "14d", "30d"].includes(cfg.timeline_range)) {
        S.timelineRange = cfg.timeline_range;
      }
      if (["auto", "bucket", "day"].includes(cfg.timeline_granularity)) {
        S.timelineGranularity = cfg.timeline_granularity;
      }
      if (!["24h", "7d"].includes(S.timelineRange)) {
        S.timelineGranularity = "auto";
      }
      if (typeof cfg.timeline_show_theo === "boolean") {
        S.timelineShowTheo = cfg.timeline_show_theo;
      }
      if (["theo", "relay", "spend"].includes(cfg.timeline_left_mode)) S.tlLeftMode = cfg.timeline_left_mode;
      if (["theo", "wl", "rate"].includes(cfg.timeline_right_mode)) S.tlRightMode = cfg.timeline_right_mode;
      if (["stack", "lanes"].includes(cfg.timeline_relay_style)) S.tlRelayStyle = cfg.timeline_relay_style;
      if (["seg", "cum"].includes(cfg.timeline_theo_style)) S.tlTheoStyle = cfg.timeline_theo_style;
      if (typeof cfg.timeline_gap_zoom === "boolean") S.tlGapZoom = cfg.timeline_gap_zoom;
    }
    if (cfg.cal_horizon === "7d" || cfg.cal_horizon === "14d") {
      S.calHorizon = cfg.cal_horizon;
    }
    if (cfg.cal_event_filter === "all" || cfg.cal_event_filter === "unlock") {
      S.calEventFilter = cfg.cal_event_filter;
    }
    if (cfg.lang === "auto" || cfg.lang === "zh" || cfg.lang === "en") {
      S.lang = cfg.lang;
    }
    if (["auto", "promo", "standard"].includes(cfg.pricing_mode)) {
      S.pricingMode = cfg.pricing_mode;
    }
    if (Number(cfg.cache_ttl_sec) >= 300 && Number(cfg.cache_ttl_sec) <= 3600) {
      S.cacheTtlSec = Number(cfg.cache_ttl_sec);
    }
    if (!S.proxyDirty && typeof cfg.proxy_url === "string") {
      S.proxyInputDraft = cfg.proxy_url;
    }
    if (snap?.agy_cli && typeof snap.agy_cli === "object") {
      const prev = S.agyUpdateInfo || {};
      const next = snap.agy_cli;
      if (!prev.checked_at_ms || (next.checked_at_ms && next.checked_at_ms >= prev.checked_at_ms) || next.current_version !== prev.current_version) {
        S.agyUpdateInfo = { ...prev, ...next };
      }
      const prog = next.update_progress;
      const progStart = Number(prog?.started_at_ms || 0);
      const isStaleCompletedJob = progStart > 0 && progStart <= (S.agyUpdateLastDoneStartMs || 0);
      if (!opts?.ignoreUpdateProgress && !isStaleCompletedJob && prog && prog.status === "running") {
        S.agyUpdateApplying = true;
        S.agyUpdateProgress = prog;
        startAgyUpdatePoller(500);
      }
    }
    const acctEmails = new Set((snap?.accounts || []).map((a) => a.email));
    if (S.timelineScope !== "all" && S.timelineScope !== "__unattributed__" && acctEmails.size && !acctEmails.has(S.timelineScope)) {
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

  function fmtDateTime(ms) {
    if (!ms) return "—";
    const d = new Date(ms);
    return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())} ${pad2(d.getHours())}:${pad2(d.getMinutes())}:${pad2(d.getSeconds())}`;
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

  function fmtShortDur(msDiff) {
    const min = Math.max(1, Math.ceil(msDiff / 60000));
    if (min >= 60) return `${Math.floor(min / 60)}h${min % 60}m`;
    return `${min}m`;
  }

  function quotaTier5h(frac) {
    const pct = Math.round(Number(frac || 0) * 100);
    if (pct >= 50) return { cls: "ok", col: "var(--ok)" };
    if (pct >= 20) return { cls: "warn", col: "var(--warn)" };
    return { cls: "danger", col: "var(--danger)" };
  }

  function quotaTier1w(frac) {
    const pct = Math.round(Number(frac || 0) * 100);
    if (pct >= 50) return { cls: "ok", col: "var(--ok)" };
    if (Number(frac || 0) > WEEKLY_LIMIT_THRESHOLD) return { cls: "warn", col: "var(--warn)" };
    return { cls: "danger", col: "var(--danger)" };
  }

  function cliStatuslineCmd() {
    const isWin = /win/i.test(String(navigator?.platform || navigator?.userAgent || ""));
    const binPath = isWin
      ? "~/.gemini/config/plugins/quota-matrix/bin/quota-matrix.exe"
      : "~/.gemini/config/plugins/quota-matrix/bin/quota-matrix";
    return `/statusline "${binPath} --statusline"`;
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

  /** 按“现在可用(5h优先, 同5h按1w充裕度优先) -> 5h最快恢复 -> 周限最快解锁”顺序统一归并排列账号 */
  function rankTimelineRows(accounts, now) {
    return accounts.map((a) => ({ a, ev: evalAccount(a, now) }))
      .sort((x, y) => {
        if (x.ev.tier !== y.ev.tier) return x.ev.tier - y.ev.tier;
        if (x.ev.tier === 0) {
          const d5 = (y.ev.frac5h || 0) - (x.ev.frac5h || 0);
          if (Math.abs(d5) > 0.005) return d5;
          const d1 = (y.ev.frac1w ?? 1) - (x.ev.frac1w ?? 1);
          if (Math.abs(d1) > 0.005) return d1;
          return (y.a.is_current ? 1 : 0) - (x.a.is_current ? 1 : 0);
        }
        if (x.ev.tier === 1) return (x.ev.reset5h || 9e15) - (y.ev.reset5h || 9e15);
        return (x.ev.reset1w || 9e15) - (y.ev.reset1w || 9e15);
      });
  }

  function showToast(msg) {
    let el = document.getElementById("ag-toast");
    if ((!el || !el.isConnected) && document.body?.appendChild && typeof document.createElement === "function") {
      el = document.createElement("div");
      el.id = "ag-toast";
      el.className = "ag-toast";
      el.setAttribute("role", "status");
      el.setAttribute("aria-live", "polite");
      document.body.appendChild(el);
    }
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

  function acctDomKey(email) {
    return QMMotion.hashKey(String(email || ""));
  }
  function findAcctByKey(key) {
    if (!key) return null;
    return S.acctList.find((a) => acctDomKey(a.email) === key || a.email === key) || null;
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
      if (!needle) continue;
      const escNeedle = needle.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
      s = s.replace(new RegExp(escNeedle, "gi"), repl);
    }
    s = s.replace(/[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}/g, "已脱敏账号");
    s = s.replace(/(?:[A-Za-z]:\\Users\\|\/Users\/|\/home\/)[^\\/\s:]+/gi, "<用户目录>");
    return s;
  }

  function buildShortNameMap(accounts, pmap) {
    const out = new Map();
    if (S.privacyMode) {
      accounts.forEach((a) => out.set(a.email, pubName(a.email, a.display_name, pmap)));
      return out;
    }
    const prefixCounts = new Map();
    accounts.forEach((a) => {
      const nm = String(a.display_name || String(a.email || "").split("@")[0]);
      const p4 = nm.slice(0, 4).toLowerCase();
      prefixCounts.set(p4, (prefixCounts.get(p4) || 0) + 1);
    });
    accounts.forEach((a) => {
      const nm = String(a.display_name || String(a.email || "").split("@")[0]);
      const p4 = nm.slice(0, 4).toLowerCase();
      if ((prefixCounts.get(p4) || 0) > 1 && nm.length > 7) {
        out.set(a.email, `${nm.slice(0, 4)}..${nm.slice(-2)}`);
      } else {
        out.set(a.email, nm);
      }
    });
    return out;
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
      external: '<path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/><polyline points="15 3 21 3 21 9"/><line x1="10" y1="14" x2="21" y2="3"/>',
      radar: '<path d="M12 12m-2 0a2 2 0 1 0 4 0a2 2 0 1 0-4 0"/><path d="M16.24 7.76a6 6 0 0 1 0 8.49m-8.48-.01a6 6 0 0 1 0-8.49m11.31-2.82a10 10 0 0 1 0 14.14m-14.14 0a10 10 0 0 1 0-14.14"/>',
      hud: '<rect x="2.5" y="4" width="19" height="16" rx="3"/><rect x="11" y="7" width="8" height="4.5" rx="1.5"/>'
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

  function effectiveRefreshMs(ev, now) {
    if (ev.weekLocked) return ev.reset1w > now ? ev.reset1w : 9e15;
    if (!ev.done5h && ev.reset5h > now && (ev.frac5h === null || ev.frac5h < 0.995)) {
      return ev.reset5h;
    }
    if (ev.reset1w > now) return ev.reset1w;
    if (ev.reset5h > now) return ev.reset5h;
    return 9e15;
  }

  function sortAccounts(accounts, now = Date.now()) {
    const entries = accounts.map((a) => {
      const ev = evalAccount(a, now);
      return { a, ev, refreshMs: effectiveRefreshMs(ev, now) };
    });

    const basePinCmp = (x, y) => {
      if (Boolean(x.a.is_current) !== Boolean(y.a.is_current)) return x.a.is_current ? -1 : 1;
      if (Boolean(x.a.pinned) !== Boolean(y.a.pinned)) return x.a.pinned ? -1 : 1;
      return 0;
    };

    if (S.sortMode === "quota") {
      entries.sort((x, y) => {
        const bp = basePinCmp(x, y);
        if (bp) return bp;
        const sa = x.ev.weekLocked ? -1 : Number(x.ev.frac5h ?? -0.5);
        const sb = y.ev.weekLocked ? -1 : Number(y.ev.frac5h ?? -0.5);
        if (Math.abs(sb - sa) > 0.005) return sb - sa;
        const w1a = x.ev.frac1w ?? -0.5;
        const w1b = y.ev.frac1w ?? -0.5;
        if (Math.abs(w1b - w1a) > 0.005) return w1b - w1a;
        if (x.refreshMs !== y.refreshMs) return x.refreshMs - y.refreshMs;
        return String(x.a.email || "").localeCompare(String(y.a.email || ""));
      });
      return entries.map((e) => e.a);
    }

    if (S.sortMode === "reset") {
      entries.sort((x, y) => {
        const bp = basePinCmp(x, y);
        if (bp) return bp;
        if (x.refreshMs !== y.refreshMs) return x.refreshMs - y.refreshMs;
        if (x.ev.tier !== y.ev.tier) return x.ev.tier - y.ev.tier;
        const w1d = (y.ev.frac1w ?? -1) - (x.ev.frac1w ?? -1);
        if (Math.abs(w1d) > 0.005) return w1d;
        return String(x.a.email || "").localeCompare(String(y.a.email || ""));
      });
      return entries.map((e) => e.a);
    }

    // Default "smart": Online first -> Pinned -> Tier (usable -> 5h cool -> week_locked) -> earliest refresh time
    entries.sort((x, y) => {
      const bp = basePinCmp(x, y);
      if (bp) return bp;
      if (x.ev.tier !== y.ev.tier) return x.ev.tier - y.ev.tier;
      if (x.refreshMs !== y.refreshMs) return x.refreshMs - y.refreshMs;
      const w1d = (y.ev.frac1w ?? -1) - (x.ev.frac1w ?? -1);
      if (Math.abs(w1d) > 0.005) return w1d;
      const f5d = (y.ev.frac5h ?? -1) - (x.ev.frac5h ?? -1);
      if (Math.abs(f5d) > 0.005) return f5d;
      return String(x.a.email || "").localeCompare(String(y.a.email || ""));
    });
    return entries.map((e) => e.a);
  }

  function renderTopbar(snap, pmap) {
    const fleet = snap.fleet || {};
    const state = snap.status_state || (snap.connected ? "connected" : "offline");
    const readyCount = fleet.ready_accounts || 0;
    const pillCls = state === "connected"
      ? (readyCount > 0 ? "" : "is-empty")
      : state === "switching"
        ? "is-switching"
        : "is-offline";
    const pillTxt = state === "connected"
      ? `${fleet.ready_accounts || 0}/${fleet.total_accounts || 0} 可用`
      : state === "switching"
        ? "重连"
        : state === "suspended"
          ? "受限"
          : "离线";
    const recName = fleet.recommended ? pubName(fleet.recommended.email, fleet.recommended.display_name, pmap) : "";
    const pillTip = `Gemini 算力 ${Number(fleet.gemini_capacity || 0).toFixed(2)}/${fleet.gemini_max || 0}`
      + (recName ? ` · 首选 ${recName}` : "");
    const curTheme = resolvedTheme();
    const synced = !S.busy && Date.now() < S.syncOkUntil;
    const upd = S.updateInfo;
    const agyUpd = S.agyUpdateInfo || snap.agy_cli || null;
    const hasPlugNew = Boolean(upd?.has_update && !upd?.restart_required);
    const hasAgyNew = Boolean(agyUpd?.has_update);
    const hasNew = hasPlugNew || hasAgyNew;
    const restartReq = Boolean(upd?.restart_required);
    const updCur = upd?.current_version || APP_VERSION;
    const updLatest = upd?.latest_version || updCur;
    const agyCur = agyUpd?.current_version || "";
    const agyLatest = agyUpd?.latest_version || agyCur;
    const updBtnCls = hasNew ? "upd-btn has-new" : restartReq ? "icon-only upd-btn has-restart" : "icon-only upd-btn";
    const updTip = hasPlugNew && hasAgyNew
      ? `发现插件 v${updLatest} 与 agy CLI v${agyLatest} 更新 · 点击一键升级`
      : hasAgyNew
        ? (agyUpd?.installed ? `发现 agy CLI 新版 v${agyLatest}（当前 v${agyCur}）· 点击一键更新` : "未检测到官方 agy CLI · 点击一键安装")
        : hasPlugNew
          ? `发现插件新版本 v${updLatest}（当前 v${updCur}）· 点击查看`
          : restartReq
            ? `已更新至 v${updLatest} · 请重载插件或重启 Antigravity 生效`
            : `检查更新 · 插件 v${updCur}${agyCur ? ` · agy v${agyCur}` : ""}`;
    const updInner = hasNew
      ? `${ico("update", 12)}<span class="new-badge">NEW</span>`
      : restartReq
        ? ico("check", 13)
        : ico("update", 13);

    const hasResetEst = Number(fleet.reset_est_accounts || 0) > 0;
    const hasNewReset = Boolean(snap.reset_badge?.has_new_reset);
    const resetTip = hasResetEst
      ? `Reset 多源调研 · 当前 ${fleet.reset_est_accounts} 个账号为全局 Reset 推算状态（保留原周刷时间，待切号实测）`
      : hasNewReset
        ? `检测到新的官方全局 Reset，${snap.reset_badge.needs_propagation || 1} 个离线账号可扩散`
        : "并发调研多源公开 Antigravity Reset 公告（@_mohansolo / @antigravity / @googleaidevs）并扩散到全部账号";
    const hud = snap.hud || {};
    const hudSupported = hud.supported !== false;
    const hudRunning = Boolean(hud.running);
    const hudMin = Boolean(hudRunning && hud.minimized);
    const hudVisible = Boolean(hudRunning && !hudMin);
    const hudCls = hudVisible ? "is-on" : hudMin ? "is-min" : "";
    const hudLbl = hudVisible ? "浮条已开" : hudMin ? "浮条已隐藏" : "右上角浮条";
    const hudDot = hudVisible
      ? '<span class="hud-live-dot"></span>'
      : hudMin
        ? '<span class="hud-live-dot is-min"></span>'
        : "";
    const hudTip = hudVisible
      ? "右上角零侵入贴靠悬浮条已开启（实时显示账号 5h/1w + 对话上下文/速度/Token）· 点击彻底关闭"
      : hudMin
        ? "浮条已收起为顶部小三角（点击小三角或此按钮可随时恢复展开，右键小三角可彻底关闭）"
        : "一键开启 Antigravity 右上角零侵入贴靠悬浮条（账号 5h/1w + 对话上下文/速度/Token，可自定义外显项）";
    const hudBtnHtml = hudSupported
      ? `<button type="button" class="btn hud-btn ${hudCls}" id="btn-hud-toggle" title="${esc(hudTip)}" ${S.hudBusy ? "disabled" : ""}>
            <span class="qm-ico-wrap" data-ico-key="hud" data-ico-state="${hudVisible ? "on" : hudMin ? "min" : "off"}">${ico("hud", 13)}</span><span class="hud-btn-lbl">${hudLbl}</span>${hudDot}
          </button>`
      : "";
    const residualCnt = Number(fleet.residual_accounts || 0);
    const pillTxtDisplay = state === "connected" && residualCnt > 0 ? `${pillTxt} · ${residualCnt}残余` : pillTxt;

    const readyAttrs = state === "connected"
      ? ` data-num-key="fleet-ready" data-num-val="${readyCount}" data-num-fmt="ratio" data-num-total="${fleet.total_accounts || 0}"`
      : "";

    return `
      <header class="topbar">
        <div class="brand-lockup">
          ${brandMark(24)}
          <h1>${esc(tr("title", "额度监控"))}</h1>
          <span class="status-dot-chip ${pillCls}" data-tip="${esc(pillTip)}"${readyAttrs}><span class="live-dot"></span>${esc(pillTxtDisplay)}</span>
        </div>
        <div class="actions">
          <div class="seg-pill" role="tablist" aria-label="视图模式" data-seg-group="view">
            <button type="button" role="tab" aria-selected="${S.viewMode === "focus"}" class="seg-btn ${S.viewMode === "focus" ? "active" : ""}" data-view-set="focus" title="仅看当前账号">${esc(tr("focus", "聚焦"))}</button>
            <button type="button" role="tab" aria-selected="${S.viewMode === "all"}" class="seg-btn ${S.viewMode === "all" ? "active" : ""}" data-view-set="all" title="全景总览图">${esc(tr("all", "全景"))}</button>
          </div>
          <button type="button" class="btn icon-only ${S.privacyMode ? "active-toggle" : ""}" id="btn-privacy" aria-pressed="${S.privacyMode}" aria-label="${S.privacyMode ? "关闭隐私脱敏" : "开启隐私脱敏"}" title="${S.privacyMode ? "关闭隐私脱敏" : "隐私脱敏：录屏时遮挡账号与头像"}">
            <span class="qm-ico-wrap" data-ico-key="privacy" data-ico-state="${S.privacyMode ? "on" : "off"}">${ico(S.privacyMode ? "eyeOff" : "eye", 13)}</span>
          </button>
          <div class="seg-pill" role="group" aria-label="外观模式" data-seg-group="theme">
            <button type="button" aria-pressed="${S.themeMode === "auto"}" aria-label="跟随宿主" class="seg-btn ${S.themeMode === "auto" ? "active" : ""}" data-theme-set="auto" title="跟随宿主/系统主题">自动</button>
            <button type="button" aria-pressed="${S.themeMode === "dark" || (S.themeMode === "auto" && curTheme === "dark" && false)}" aria-label="暗炭模式" class="seg-btn ico ${S.themeMode === "dark" ? "active" : ""}" data-theme-set="dark" title="暗炭模式">${ico("moon", 12)}</button>
            <button type="button" aria-pressed="${S.themeMode === "light"}" aria-label="暖白模式" class="seg-btn ico ${S.themeMode === "light" ? "active" : ""}" data-theme-set="light" title="暖白模式">${ico("sun", 12)}</button>
          </div>
          ${hudBtnHtml}
          <button type="button" class="btn rst-btn ${hasResetEst ? "has-est" : ""} ${hasNewReset ? "has-new-reset" : ""} ${S.resetModalOpen ? "active-toggle" : ""} ${S.resetLoading ? "spinning" : ""}" id="btn-reset-research" title="${esc(resetTip)}">
            ${ico("radar", 13)}<span class="rst-btn-lbl">Reset调研</span>${(hasResetEst || hasNewReset) ? '<span class="rst-dot"></span>' : ""}
          </button>
          <button type="button" class="btn ${updBtnCls}${S.updateChecking ? " spinning" : ""}" id="btn-update" aria-label="检查更新" title="${esc(updTip)}">${updInner}</button>
          <button type="button" class="btn icon-only ${S.settingsOpen ? "active-toggle" : ""}" id="btn-settings" aria-expanded="${S.settingsOpen}" aria-label="${esc(tr("settings", "设置"))}" title="${esc(tr("settings", "设置"))}">${ico("sliders", 13)}</button>
          <button type="button" class="btn primary icon-only ${S.busy ? "spinning" : ""} ${synced ? "is-synced" : ""}" id="btn-refresh" aria-label="立即强刷实时额度" title="立即强刷实时额度" ${S.busy ? "disabled" : ""}>
            <span class="qm-ico-wrap" data-ico-key="refresh" data-ico-state="${synced ? "ok" : S.busy ? "busy" : "idle"}">${synced ? ico("check", 13) : ico("refresh", 13)}</span>
          </button>
        </div>
      </header>`;
  }

  function renderSettingsPopover(snap) {
    if (!S.settingsOpen) return "";
    const cfg = snap.config || {};
    const upd = S.updateInfo;
    const agyUpd = S.agyUpdateInfo || snap.agy_cli || null;
    const hasPlugNew = Boolean(upd?.has_update && !upd?.restart_required);
    const hasAgyNew = Boolean(agyUpd?.has_update);
    const hasNew = hasPlugNew || hasAgyNew;
    const curVer = upd?.current_version || APP_VERSION;
    const latestVer = upd?.latest_version || curVer;
    const agyCurVer = agyUpd?.current_version || "";
    const agyLatestVer = agyUpd?.latest_version || agyCurVer;
    const curAutoUpdCli = cfg.auto_update_agy_cli !== false;
    const curProxyVal = S.proxyDirty ? S.proxyInputDraft : String(cfg.proxy_url || "");
    const curRouteHint = agyUpd?.proxy_route || upd?.proxy_route || "自动探测";
    const curPrice = cfg.pricing_mode || S.pricingMode || "auto";
    const curTtl = Number(cfg.cache_ttl_sec || S.cacheTtlSec || 3600);
    const curCtxScale = cfg.hud_ctx_scale === "1m" ? "1m" : "500k";
    const curSideFollow = cfg.hud_side_follow !== false;
    const curCompactIdle = cfg.hud_compact_idle !== false;
    const curAvoidPlugin = cfg.hud_avoid_plugin_page !== false;
    const curUsableFloor = Number(cfg.usable_floor || 0.01) >= 0.04 ? 0.05 : 0.01;
    const curAutoRst = cfg.auto_reset_check !== false;
    const curNotify = Boolean(cfg.notify_enabled);
    const curGuard = Boolean(cfg.low_quota_guard);
    const curLang = cfg.lang || "auto";
    const pillOrder = ["q5", "q1", "ctx", "tps", "io", "eta", "next"];
    const curPillSet = new Set(Array.isArray(cfg.hud_pill_items) && cfg.hud_pill_items.length ? cfg.hud_pill_items : ["q5", "q1", "ctx", "tps", "io"]);
    const pTest = S.proxyTestResult;
    const slCmd = cliStatuslineCmd();
    const isSlCopied = Date.now() < S.cliStatuslineCopiedUntil;
    const diag = S.diagData;
    const diagHtml = S.diagOpen
      ? `<div class="diag-drawer">
           ${S.diagLoading ? "<span>正在采集运行诊断…</span>" : diag ? `
             <span>agy CLI：${esc(diag.agy_version || "未检测")} · ${esc(maskText(diag.agy_bin || "—", buildPrivacyMap(snap)))}</span>
             ${(diag.agy_path_conflicts || []).length > 1 ? `<span style="color:var(--warn)">⚠ 检测到 ${diag.agy_path_conflicts.length} 个重复 agy 路径冲突</span>` : ""}
             <span>代理通道：${esc(diag.proxy_route || "直连")} · UDP 端口：${esc(diag.udp_port || 0)}</span>
             <span>状态体积：state ${(Number(diag.state_bytes || 0) / 1024).toFixed(0)}KB · cache ${(Number(diag.token_cache_bytes || 0) / 1024).toFixed(0)}KB</span>
             <div class="diag-logs">${esc((diag.recent_logs || []).join("\n") || "暂无日志")}</div>
             <div style="display:flex;gap:6px;justify-content:flex-end;margin-top:4px">
               <button type="button" class="btn sm" id="btn-diag-copy">复制诊断报告</button>
               <button type="button" class="btn sm" id="btn-diag-refresh">刷新</button>
             </div>` : "<span>暂无诊断数据</span>"}
         </div>`
      : "";
    return `
      <section class="settings-panel" id="settings-panel" aria-label="面板设置">
        <div class="settings-row">
          <span class="settings-label">上次同步：${snap.last_poll_ms ? fmtAgo(snap.last_poll_ms) : "待同步"}</span>
          <div class="settings-controls">
            <div class="seg" data-seg-group="settings-poll" title="自动同步间隔：任务运行中按此间隔轮询并在对话结束/到点回血时校准（低余量或周限<15%自动缩至1m，0=仅手动，空闲零空转）">
              ${[0, 60, 180, 300].map((s) => `<button type="button" class="${Number(cfg.poll_interval ?? 180) === s ? "active" : ""}" data-poll-set="${s}">${s === 0 ? "仅手动" : `${s / 60}m`}</button>`).join("")}
            </div>
            <div class="seg" data-seg-group="settings-sort" title="卡片排序方式（在线账号始终置顶）">
              ${[
                ["smart", "智能", "在线最前 · 按可用/冷却/周限分层，层内按刷新时间由近到远"],
                ["reset", "刷新", "在线最前 · 全部卡片严格按最近刷新时间由近到远"],
                ["quota", "余量", "在线最前 · 按剩余额度降序，同余量按刷新时间由近到远"]
              ].map(([id, lbl, tip]) => `<button type="button" class="${S.sortMode === id ? "active" : ""}" data-sort-mode="${id}" title="${tip}">${lbl}</button>`).join("")}
            </div>
            <div class="seg" data-seg-group="settings-floor" title="计入“可用”的 5h 最低余量门槛（1% 或 5% 严格过滤残血号）">
              ${[[0.01, "1%可用"], [0.05, "5%可用"]].map(([v, lbl]) => `<button type="button" class="${curUsableFloor === v ? "active" : ""}" data-usable-floor="${v}">${lbl}</button>`).join("")}
            </div>
          </div>
        </div>
        <div class="settings-row settings-divider">
          <span class="settings-label">右上角浮条 · 外显项与行为</span>
          <div class="settings-controls">
            <div class="seg" title="自定义悬浮胶囊外显内容（至少保留 1 项，实时生效）">
              ${[
                ["q5", "5h"],
                ["q1", "1w"],
                ["ctx", "上下文"],
                ["tps", "速度"],
                ["io", "Token"],
                ["eta", "ETA"],
                ["next", "备用"]
              ].map(([id, lbl]) => `<button type="button" aria-pressed="${curPillSet.has(id)}" class="${curPillSet.has(id) ? "active" : ""}" data-hud-pill-item="${id}">${lbl}</button>`).join("")}
            </div>
            <button type="button" role="switch" aria-checked="${curSideFollow}" class="qm-switch-btn ${curSideFollow ? "active" : ""}" data-hud-side-follow="1" title="鼠标移入或聚焦主/侧边对话输入框时，自动切换浮条展示对应对话数据">
              <span>侧边跟随</span>
              <span class="qm-switch-track" aria-hidden="true"><span class="qm-switch-thumb"></span></span>
            </button>
            <button type="button" role="switch" aria-checked="${curCompactIdle}" class="qm-switch-btn ${curCompactIdle ? "active" : ""}" data-hud-compact-idle="1" title="空闲或无上下文时自动收起 0.0% ctx / - tok/s 死占位">
              <span>空闲紧凑</span>
              <span class="qm-switch-track" aria-hidden="true"><span class="qm-switch-thumb"></span></span>
            </button>
            <button type="button" role="switch" aria-checked="${curAvoidPlugin}" class="qm-switch-btn ${curAvoidPlugin ? "active" : ""}" data-hud-avoid-plugin="1" title="在额度监控页自动贴顶避让顶栏按钮">
              <span>顶栏避让</span>
              <span class="qm-switch-track" aria-hidden="true"><span class="qm-switch-thumb"></span></span>
            </button>
            <div class="seg" data-seg-group="settings-ctx" title="上下文百分比分母：500K 自动压缩线 或 1M 模型上限">
              ${[["500k", "500K压缩"], ["1m", "1M上限"]].map(([id, lbl]) => `<button type="button" class="${curCtxScale === id ? "active" : ""}" data-hud-ctx-scale="${id}">${lbl}</button>`).join("")}
            </div>
            <button type="button" class="btn sm" id="btn-hud-reset-pos" title="重置悬浮条到标题栏右上角默认位置">归位浮条</button>
          </div>
        </div>
        <div class="settings-row settings-divider">
          <span class="settings-label">偏好 · 缓存基准 / 提醒 / 语言</span>
          <div class="settings-controls">
            <div class="seg" data-seg-group="settings-pricing" title="12/01 起 Carbon/Argon 自动切换正式价格，或手动强制对比">
              ${[["auto", "自动定价"], ["promo", "优惠价"], ["standard", "正式价"]].map(([id, lbl]) => `<button type="button" class="${curPrice === id ? "active" : ""}" data-pricing-mode="${id}">${lbl}</button>`).join("")}
            </div>
            <div class="seg" data-seg-group="settings-ttl" title="缓存判定活跃窗口：5m(仅捕捉短暂抖动) 或 1h(含5m-1h闲置过期告警)">
              ${[[300, "5m严格"], [3600, "1h告警"]].map(([sec, lbl]) => `<button type="button" class="${curTtl === sec ? "active" : ""}" data-cache-ttl="${sec}">${lbl}</button>`).join("")}
            </div>
            <button type="button" role="switch" aria-checked="${curAutoRst}" class="qm-switch-btn ${curAutoRst ? "active" : ""}" data-auto-reset-check="1" title="开面板且距上次检测超 2h 时静默检查官方新 Reset">
              <span>静默查Reset</span>
              <span class="qm-switch-track" aria-hidden="true"><span class="qm-switch-thumb"></span></span>
            </button>
            <button type="button" role="switch" aria-checked="${curNotify}" class="qm-switch-btn ${curNotify ? "active" : ""}" data-notify-toggle="1" title="低余量或账号回血时温和提示">
              <span>提醒</span>
              <span class="qm-switch-track" aria-hidden="true"><span class="qm-switch-thumb"></span></span>
            </button>
            <button type="button" role="switch" aria-checked="${curGuard}" class="qm-switch-btn ${curGuard ? "active" : ""}" data-guard-toggle="1" title="低额度启动护栏提示">
              <span>护栏</span>
              <span class="qm-switch-track" aria-hidden="true"><span class="qm-switch-thumb"></span></span>
            </button>
            <div class="seg" data-seg-group="settings-lang" title="界面语言">
              ${[["auto", "自动"], ["zh", "中文"], ["en", "EN"]].map(([id, lbl]) => `<button type="button" class="${curLang === id ? "active" : ""}" data-lang-set="${id}">${lbl}</button>`).join("")}
            </div>
          </div>
        </div>
        <div class="settings-row settings-divider">
          <span class="settings-label" title="自动穿透系统代理/环境变量/本机 Clash/v2rayN/TUN；填自定义代理可覆盖自动探测">网络代理与 CLI 自愈 · ${esc(curRouteHint)}${pTest ? ` · ${pTest.ok ? `✓ ${pTest.latency_ms}ms` : `✕ ${esc(pTest.error || "失败")}`}` : ""}</span>
          <div class="settings-proxy-group">
            <button type="button" role="switch" aria-checked="${curAutoUpdCli}" class="qm-switch-btn ${curAutoUpdCli ? "active" : ""}" data-auto-update-agy="1" title="当桌面端升级导致旧版 agy CLI 无法同步登录态时，自动静默升级 agy CLI 并重连">
              <span>失步自愈更新</span>
              <span class="qm-switch-track" aria-hidden="true"><span class="qm-switch-thumb"></span></span>
            </button>
            <input type="text" class="proxy-input" id="settings-proxy-input" name="proxy_url" maxlength="256" placeholder="代理留空自动探测 (如 127.0.0.1:7897)" value="${esc(curProxyVal)}"/>
            <button type="button" class="btn sm" id="btn-proxy-test" ${S.proxyTesting ? "disabled" : ""}>${S.proxyTesting ? "测速中" : "测试连接"}</button>
            <button type="button" class="btn sm" id="btn-proxy-save" ${S.proxySaving ? "disabled" : ""}>${S.proxySaving ? "保存中" : "应用"}</button>
          </div>
        </div>
        <div class="settings-row settings-divider settings-cli-row">
          <div class="settings-cli-info">
            <span class="settings-label">CLI 终端状态栏 · agy v1.6.5+</span>
            <span class="settings-sub">支持 model.quota_bucket 精准配额映射与零子进程被动同步，在 agy 终端运行即可启用</span>
          </div>
          <div class="settings-cli-act">
            <code class="settings-cli-cmd" title="${esc(slCmd)}">${esc(slCmd)}</code>
            <button type="button" class="btn sm ${isSlCopied ? "is-copied" : ""}" id="btn-cli-statusline-copy" title="复制 agy /statusline 配置命令">
              ${isSlCopied ? ico("check", 12) : ico("copy", 12)}
              <span>${isSlCopied ? "已复制命令" : "复制 CLI 状态栏命令"}</span>
            </button>
          </div>
        </div>
        <div class="settings-row settings-divider">
          <span class="settings-ver-meta">
            <span>插件 v${esc(curVer)}</span>
            ${hasPlugNew ? `<span class="new-badge">NEW</span><span>v${esc(latestVer)}</span>` : ""}
            <span>· agy ${agyCurVer ? `v${esc(agyCurVer)}` : (agyUpd?.installed === false ? "未安装" : "待检")}</span>
            ${hasAgyNew && agyLatestVer ? `<span class="new-badge">NEW</span><span>v${esc(agyLatestVer)}</span>` : ""}
            <span style="opacity:.6;margin-left:4px">快捷键 R/P/F/T/S</span>
          </span>
          <div style="display:flex;gap:6px">
            <button type="button" class="btn sm" id="btn-diag-toggle">${S.diagOpen ? "收起诊断" : "运行诊断"}</button>
            <button type="button" class="btn sm ${hasNew ? "upd-btn has-new" : ""}" id="btn-settings-update">
              ${ico("update", 12)}
              <span>${hasNew ? "查看更新" : "检查更新"}</span>
              ${hasNew ? '<span class="new-badge">NEW</span>' : ""}
            </button>
          </div>
        </div>
        ${diagHtml}
      </section>`;
  }

  const WEEKDAYS_ZH = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"];

  function localDayIndex(ms) {
    const d = new Date(ms);
    return Math.floor(Date.UTC(d.getFullYear(), d.getMonth(), d.getDate()) / 86400000);
  }

  function availRelDayLabel(d) {
    if (d <= 0) return "今天";
    if (d === 1) return "明天";
    if (d === 2) return "后天";
    return `${d}天后`;
  }

  function availDayHeatClass(availCount, total) {
    if (!total || availCount <= 0) return "hm-locked";
    const r = availCount / total;
    if (r >= 0.999) return "hm-ok-4";
    if (r >= 0.7) return "hm-ok-3";
    if (r >= 0.4) return "hm-warn-2";
    return "hm-warn-1";
  }

  function renderAvailTimeline(accounts, now, pmap) {
    if (!accounts.length) return "";
    const items = rankTimelineRows(accounts, now);
    const shortNames = buildShortNameMap(accounts, pmap);

    const usableItems = items.filter((r) => r.ev.usableNow);
    const coolItems = items.filter((r) => r.ev.tier === 1 && r.ev.reset5h > now);
    const wkItems = items.filter((r) => r.ev.weekLocked && r.ev.reset1w > now);
    const fleetRec = S.snap?.fleet?.recommended;

    let summaryHtml = `<span class="avail-summary">暂无解锁时间</span>`;
    if (usableItems.length) {
      const topName = fleetRec
        ? pubName(fleetRec.email, fleetRec.display_name, pmap)
        : pubName(usableItems[0].a.email, usableItems[0].a.display_name, pmap);
      const topReason = fleetRec?.reason ? ` (${esc(fleetRec.reason)})` : "";
      summaryHtml = `<span class="avail-summary ok">✓ 现在 ${usableItems.length} 个可用 · 推荐 ${esc(topName)}${topReason}</span>`;
    } else if (coolItems.length) {
      const next = coolItems[0];
      const nextName = pubName(next.a.email, next.a.display_name, pmap);
      const blackoutHtml = (S.snap?.fleet?.blackout_windows || []).length ? `<span class="avail-blackout-pill">空窗</span>` : "";
      summaryHtml = `${blackoutHtml}<span class="avail-summary warn">最早 <span class="avail-summary-clock">${fmtTime(next.ev.reset5h)}</span> 可用 · ${esc(nextName)} (<span data-reset="${next.ev.reset5h}">${fmtClockPlain(next.ev.reset5h - now)}</span>)</span>`;
    } else if (wkItems.length) {
      const next = wkItems[0];
      const nextName = pubName(next.a.email, next.a.display_name, pmap);
      const blackoutHtml = (S.snap?.fleet?.blackout_windows || []).length ? `<span class="avail-blackout-pill">空窗</span>` : "";
      summaryHtml = `${blackoutHtml}<span class="avail-summary danger">周限最早 <span class="avail-summary-clock">${fmtTime(next.ev.reset1w)}</span> 解锁 · ${esc(nextName)} (<span data-week-reset-short="${next.ev.reset1w}">${fmtWeekShort(next.ev.reset1w - now)}</span>)</span>`;
    }

    // Build real 7-column wrapping calendar days (7 days or 14 days = 2x7 rows, never squished horizontally!)
    const todayDate = new Date(now);
    const todayIdx = localDayIndex(now);
    const dayOffOf = (ms) => (ms && ms > now ? Math.max(0, localDayIndex(ms) - todayIdx) : -1);

    let maxUnlockOff = 0;
    let week2Events = 0;
    const rowsMeta = items.map(({ a, ev }) => {
      const unlock5hDay = ev.tier === 1 && ev.reset5h > now ? dayOffOf(ev.reset5h) : -1;
      const unlock1wDay = ev.tier === 2 && ev.reset1w > now ? dayOffOf(ev.reset1w) : -1;
      const wkResetDay = ev.reset1w > now ? dayOffOf(ev.reset1w) : -1;
      if (unlock5hDay > maxUnlockOff && unlock5hDay <= 13) maxUnlockOff = unlock5hDay;
      if (unlock1wDay > maxUnlockOff && unlock1wDay <= 13) maxUnlockOff = unlock1wDay;
      if ((unlock1wDay >= 7 && unlock1wDay <= 13) || (ev.usableNow && wkResetDay >= 7 && wkResetDay <= 13)) {
        week2Events += 1;
      }
      return { a, ev, unlock5hDay, unlock1wDay, wkResetDay };
    });

    const showTwoWeeks = S.calHorizon === "14d" || (S.calHorizon === "auto" && maxUnlockOff >= 7);
    const numWeeks = showTwoWeeks ? 2 : 1;
    const totalDays = numWeeks * 7;
    const total = items.length;
    const allDays = [];

    for (let d = 0; d < totalDays; d++) {
      const dt = new Date(todayDate.getFullYear(), todayDate.getMonth(), todayDate.getDate() + d);
      const md = pad2(dt.getMonth() + 1) + "/" + pad2(dt.getDate());
      const wk = WEEKDAYS_ZH[dt.getDay()];
      const isWeekend = dt.getDay() === 0 || dt.getDay() === 6;
      const rel = availRelDayLabel(d);
      const unlocks = [];
      const refreshes = [];
      let availCount = 0;
      let todayCoolLater = 0;

      for (const rm of rowsMeta) {
        const nm = shortNames.get(rm.a.email) || pubName(rm.a.email, rm.a.display_name, pmap);
        if (rm.ev.usableNow) {
          availCount += 1;
          if (S.calEventFilter !== "unlock" && rm.wkResetDay === d) {
            refreshes.push({ email: rm.a.email, name: nm, hm: fmtHm(rm.ev.reset1w), resetMs: rm.ev.reset1w, kind: "refresh", isCurrent: Boolean(rm.a.is_current) });
          }
        } else if (rm.ev.tier === 1) {
          if (rm.unlock5hDay === d) {
            unlocks.push({ email: rm.a.email, name: nm, hm: fmtHm(rm.ev.reset5h), resetMs: rm.ev.reset5h, kind: "5h", isCurrent: Boolean(rm.a.is_current) });
            if (d === 0) todayCoolLater += 1;
          }
          if (d > 0 && rm.unlock5hDay >= 0 && rm.unlock5hDay <= d) {
            availCount += 1;
          }
        } else if (rm.ev.tier === 2) {
          if (rm.unlock1wDay === d) {
            unlocks.push({ email: rm.a.email, name: nm, hm: fmtHm(rm.ev.reset1w), resetMs: rm.ev.reset1w, kind: "unlock", isCurrent: Boolean(rm.a.is_current) });
          }
          if (rm.unlock1wDay >= 0 && rm.unlock1wDay <= d) {
            availCount += 1;
          }
        }
      }

      unlocks.sort((x, y) => String(x.hm).localeCompare(String(y.hm)));
      refreshes.sort((x, y) => String(x.hm).localeCompare(String(y.hm)));
      // Compare Day 1 against end-of-today availability (including today's 5h recoveries) so
      // today's "+1 5h" is never double-counted as a bogus "+1" badge on tomorrow!
      const prevCnt = d === 1
        ? (allDays[0].availCount + allDays[0].todayCoolLater)
        : (d > 1 ? allDays[d - 1].availCount : availCount);
      const delta = d > 0 ? Math.max(0, availCount - prevCnt) : 0;
      const dotCls = availCount >= total
        ? "ok"
        : availCount > 0
          ? (delta > 0 ? "ok" : availCount >= Math.ceil(total * 0.5) ? "ok" : "warn")
          : todayCoolLater > 0
            ? "cool"
            : "danger";

      allDays.push({
        d, md, wk, isWeekend, rel, availCount, todayCoolLater, delta, dotCls, unlocks, refreshes,
        heatCls: availDayHeatClass(availCount, total),
      });
    }

    const dayTooltip = (dy) => {
      const parts = [`${dy.rel} · ${dy.md} ${dy.wk}`, `可用 ${dy.availCount}/${total}`];
      if (dy.unlocks.length) {
        parts.push(`解锁 ${dy.unlocks.length} 个：` + dy.unlocks.map((u) => `${u.name} ${u.hm}${u.kind === "5h" ? "(5h)" : ""}`).join("、"));
      } else if (dy.d > 0 && dy.availCount < total) {
        parts.push("当日无新增解锁");
      }
      if (dy.refreshes.length) {
        parts.push(`周额满血刷新 ${dy.refreshes.length} 个：` + dy.refreshes.map((r) => `${r.name} ${r.hm}`).join("、"));
      }
      return parts.join(" · ");
    };

    // Render each 7-day calendar week with its own perfectly-aligned connected curve + 7 spacious day tiles
    const svgW = 1000;
    const svgH = 74;
    const yTop = 26;
    const yBot = 62;
    const countToY = (cnt) => yBot - (Math.max(0, Math.min(total, cnt)) / Math.max(1, total)) * (yBot - yTop);

    const weeksHtml = [];
    for (let w = 0; w < numWeeks; w++) {
      const slice = allDays.slice(w * 7, w * 7 + 7);
      const weekHasNonTodayEvents = slice.some((dy) => dy.d > 0 && (dy.unlocks.length > 0 || dy.refreshes.length > 0));

      // Proportional horizontal weights: compress empty/idle days into sleek narrow strips,
      // giving generous width to Today and event days so full account names stay readable!
      const colMeta = slice.map((dy) => {
        const evCount = dy.unlocks.length + dy.refreshes.length;
        const isCompact = weekHasNonTodayEvents && dy.d > 0 && evCount === 0;
        let weight = 1.0;
        if (weekHasNonTodayEvents) {
          if (isCompact) {
            weight = 0.66;
          } else if (dy.d === 0) {
            weight = evCount > 0 ? 1.68 : 1.08;
          } else {
            weight = evCount >= 2 ? 1.84 : 1.58;
          }
        } else {
          weight = dy.d === 0 ? 1.42 : 0.93;
        }
        return { dy, evCount, isCompact, weight };
      });

      const totalWeight = colMeta.reduce((acc, m) => acc + m.weight, 0) || 7;
      let accWeight = 0;
      const nodes = colMeta.map((m, i) => {
        const centerX = ((accWeight + m.weight * 0.5) / totalWeight) * svgW;
        accWeight += m.weight;
        return {
          ...m.dy,
          colIdx: i,
          evCount: m.evCount,
          isCompact: m.isCompact,
          weight: m.weight,
          x: centerX,
          y: countToY(m.dy.availCount),
        };
      });

      const colTrackCss = colMeta.map((m) => `minmax(0, ${m.weight}fr)`).join(" ");

      // Smooth cubic-Bezier area fill under week's trajectory
      let areaPathSvg = "";
      if (nodes.length >= 2) {
        let dPath = `M ${nodes[0].x.toFixed(1)} ${nodes[0].y.toFixed(1)}`;
        for (let i = 1; i < nodes.length; i++) {
          const p = nodes[i - 1];
          const c = nodes[i];
          const mx = ((p.x + c.x) * 0.5).toFixed(1);
          dPath += ` C ${mx} ${p.y.toFixed(1)} ${mx} ${c.y.toFixed(1)} ${c.x.toFixed(1)} ${c.y.toFixed(1)}`;
        }
        dPath += ` L ${nodes[nodes.length - 1].x.toFixed(1)} ${svgH} L ${nodes[0].x.toFixed(1)} ${svgH} Z`;
        areaPathSvg = `<path d="${dPath}" fill="url(#avail-area-grad-${w})" class="avail-area-fill"/>`;
      }

      const dropLinesSvg = nodes.map((nd) => {
        if (nd.d !== 0 && nd.delta <= 0 && nd.unlocks.length === 0 && nd.refreshes.length === 0) return "";
        const col = nd.delta > 0 || nd.dotCls === "ok"
          ? "var(--ok)"
          : (nd.dotCls === "warn" || nd.dotCls === "cool")
            ? "var(--warn)"
            : "var(--danger)";
        return `<line x1="${nd.x.toFixed(1)}" y1="${nd.y.toFixed(1)}" x2="${nd.x.toFixed(1)}" y2="${svgH}" stroke="${col}" class="avail-drop-line" vector-effect="non-scaling-stroke"/>`;
      }).join("");

      const segsSvg = [];
      for (let i = 1; i < nodes.length; i++) {
        const p = nodes[i - 1];
        const c = nodes[i];
        const mx = ((p.x + c.x) * 0.5).toFixed(1);
        const dPath = `M ${p.x.toFixed(1)} ${p.y.toFixed(1)} C ${mx} ${p.y.toFixed(1)} ${mx} ${c.y.toFixed(1)} ${c.x.toFixed(1)} ${c.y.toFixed(1)}`;
        let segCls = "is-ok";
        if (c.availCount > p.availCount) {
          segCls = "is-ok";
        } else if (c.availCount === 0 && p.availCount === 0) {
          segCls = "is-locked";
        } else if (c.availCount < total) {
          segCls = "is-gap";
        }
        segsSvg.push(`<path d="${dPath}" class="avail-seg ${segCls}" vector-effect="non-scaling-stroke"/>`);
      }

      const curveSvg = `
        <svg class="avail-curve-svg" viewBox="0 0 ${svgW} ${svgH}" preserveAspectRatio="none" aria-hidden="true">
          <defs>
            <linearGradient id="avail-area-grad-${w}" x1="0" y1="0" x2="0" y2="1">
              <stop offset="0%" stop-color="var(--ok)" stop-opacity="0.22"/>
              <stop offset="100%" stop-color="var(--ok)" stop-opacity="0.01"/>
            </linearGradient>
          </defs>
          <line x1="0" y1="${yTop.toFixed(1)}" x2="${svgW}" y2="${yTop.toFixed(1)}" class="avail-thresh-line" vector-effect="non-scaling-stroke"/>
          <line x1="0" y1="${yBot.toFixed(1)}" x2="${svgW}" y2="${yBot.toFixed(1)}" class="avail-thresh-line" vector-effect="non-scaling-stroke"/>
          ${areaPathSvg}
          ${dropLinesSvg}
          ${segsSvg.join("")}
        </svg>`;

      const curveNodesHtml = nodes.map((nd, idx) => {
        const isFirstOfWeek = idx === 0;
        const showLbl = nd.d === 0 || isFirstOfWeek || nd.delta > 0 || nd.unlocks.length > 0 || (idx === 6 && nd.availCount !== nodes[idx - 1]?.availCount);
        const badgeHtml = nd.delta > 0
          ? `<span class="avail-delta ok">+${nd.delta}</span>`
          : nd.todayCoolLater > 0
            ? `<span class="avail-delta warn">+${nd.todayCoolLater} 5h</span>`
            : "";
        const lblTop = Math.max(2, nd.y - 21);
        const qCls = nd.dotCls === "cool" ? "warn" : nd.dotCls;
        return `
          <div class="avail-cnode-col" data-tip="${esc(dayTooltip(nd))}">
            ${showLbl ? `<div class="avail-cnode-lbl" style="top:${lblTop.toFixed(1)}px"><span class="avail-cnt avail-qtxt ${qCls}">${nd.availCount}/${total}</span>${badgeHtml}</div>` : ""}
            <span class="avail-dot ${nd.dotCls} ${nd.d === 0 ? "is-cur-dot" : ""} ${!showLbl ? "is-quiet-dot" : ""}" style="top:${nd.y.toFixed(1)}px"></span>
          </div>`;
      }).join("");

      // Day labels ("今天 / 明天 / 后天 / 3天后..." + MM/DD) live directly on the timeline axis
      const axisRowHtml = nodes.map((nd) => {
        const hasEv = nd.evCount > 0;
        const relCls = nd.d === 0 ? "is-today" : hasEv ? "has-ev" : "";
        return `
          <div class="avail-axis-cell ${relCls} ${nd.isCompact ? "is-compact" : ""}" data-tip="${esc(dayTooltip(nd))}">
            <span class="avail-axis-rel">${esc(nd.rel)}</span>
            <span class="avail-axis-md">${esc(nd.md)}</span>
          </div>`;
      }).join("");

      const hasAnyWeekEvents = nodes.some((nd) => nd.evCount > 0);
      const tilesHtml = nodes.map((nd) => {
        const events = [...nd.unlocks, ...nd.refreshes];
        const qClsSlot = nd.dotCls === "cool" ? "warn" : nd.dotCls;
        const slotHeadHtml = `<div class="avail-slot-hd"><span class="avail-slot-day${nd.d === 0 ? " is-today" : ""}">${esc(nd.rel)}</span><span class="avail-slot-md">${esc(nd.md)} ${esc(nd.wk)}</span><span class="avail-slot-cnt avail-qtxt ${qClsSlot}">${nd.availCount}/${total}</span></div>`;
        if (events.length === 0) {
          if (nd.d === 0 && !hasAnyWeekEvents) {
            const coolCnt = coolItems.length;
            const wkCnt = wkItems.length;
            return `
              <div class="avail-day-slot is-today-slot">
                <div class="avail-day-tile is-slim is-today-summary ${nd.heatCls}" data-tip="${esc(dayTooltip(nd))}">
                  ${slotHeadHtml}
                  <div class="avail-today-pills">
                    <span class="avail-tpill ok"><i class="avail-tstat-dot ok"></i>${usableItems.length} 可用</span>
                    ${coolCnt > 0 ? `<span class="avail-tpill warn"><i class="avail-tstat-dot warn"></i>${coolCnt} 冷却</span>` : ""}
                    ${wkCnt > 0 ? `<span class="avail-tpill danger"><i class="avail-tstat-dot danger"></i>${wkCnt} 周限</span>` : ""}
                  </div>
                </div>
              </div>`;
          }
          return `<div class="avail-day-slot is-empty-slot ${nd.isCompact ? "is-compact" : ""}" data-tip="${esc(dayTooltip(nd))}"><span class="avail-empty-dash" aria-hidden="true"></span></div>`;
        }

        const chipsHtml = events.map((evItem) => {
          const is5h = evItem.kind === "5h";
          const isUnlock = evItem.kind === "unlock";
          const evCls = isUnlock
            ? "hm-unlock-1w is-unlock"
            : is5h
              ? "hm-unlock-5h is-cool"
              : "hm-refresh is-ref";
          const kindTag = is5h ? "5h" : isUnlock ? "周解" : "周刷";
          const kindCls = is5h ? "is-5h" : isUnlock ? "is-1w-unlock" : "is-1w-ref";
          const evTip = isUnlock
            ? `${evItem.name} · ${nd.rel}（${nd.md} ${nd.wk} ${evItem.hm}）1w 周限解锁，恢复 100%`
            : is5h
              ? `${evItem.name} · ${nd.rel}（${nd.md} ${nd.wk} ${evItem.hm}）5h 冷却恢复`
              : `${evItem.name} · ${nd.rel}（${nd.md} ${nd.wk} ${evItem.hm}）1w 周额刷新`;
          const soonMs = evItem.resetMs && evItem.resetMs > now && (evItem.resetMs - now) <= 2 * 3600 * 1000
            ? `<span class="avail-ev-cd" data-reset-short="${evItem.resetMs}">${fmtShortDur(evItem.resetMs - now)}</span>`
            : "";
          return `
            <div class="avail-ev-chip is-clickable ${evCls}" data-focus-key="${esc(acctDomKey(evItem.email || ""))}" data-tip="${esc(evTip)}">
              <div class="avail-ev-meta">
                <span class="avail-ev-kind ${kindCls}">${kindTag}</span>
                <span class="avail-ev-hm">${esc(evItem.hm)}</span>${soonMs}
              </div>
              <span class="avail-ev-who">${esc(evItem.name)}</span>
            </div>`;
        }).join("");

        return `
          <div class="avail-day-slot">
            <div class="avail-day-tile is-slim ${nd.heatCls} ${nd.d === 0 ? "is-today" : ""} ${nd.unlocks.length ? "has-unlock" : ""}" data-tip="${esc(dayTooltip(nd))}">
              ${slotHeadHtml}
              <div class="avail-tile-events">${chipsHtml}</div>
            </div>
          </div>`;
      }).join("");

      const wkStart = slice[0];
      const wkEnd = slice[slice.length - 1];
      const wkCaption = numWeeks > 1
        ? `<div class="avail-week-cap"><span>第 ${w + 1} 周 · ${esc(wkStart.rel)} ~ ${esc(wkEnd.rel)}</span><span class="avail-week-dates">${esc(wkStart.md)} – ${esc(wkEnd.md)}</span></div>`
        : "";

      weeksHtml.push(`
        <div class="avail-week-block">
          ${wkCaption}
          <div class="avail-week-scroll">
            <div class="avail-week-inner" style="--avail-cols:${colTrackCss}">
              <div class="avail-curve-stage">
                ${curveSvg}
                <div class="avail-curve-nodes">${curveNodesHtml}</div>
              </div>
              <div class="avail-axis-row">${axisRowHtml}</div>
              <div class="avail-cal-grid">${tilesHtml}</div>
            </div>
          </div>
        </div>`);
    }

    return `
      <section class="avail-card">
        <div class="avail-head">
          <div class="avail-head-left">
            <span class="mx-title">可用时间线</span>
            <div class="seg avail-range-seg" role="group" aria-label="日历跨度" data-seg-group="cal-horizon">
              <button type="button" class="${!showTwoWeeks ? "active" : ""}" data-cal-horizon="7d" title="展示未来 7 天刷新时间线">7天</button>
              <button type="button" class="${showTwoWeeks ? "active" : ""}" data-cal-horizon="14d" title="双周换行展示未来 14 天刷新时间线">14天${!showTwoWeeks && week2Events > 0 ? '<i class="avail-w2-dot"></i>' : ""}</button>
            </div>
            <div class="seg avail-range-seg" role="group" aria-label="事件筛选" data-seg-group="cal-filter">
              <button type="button" class="${S.calEventFilter !== "unlock" ? "active" : ""}" data-cal-filter="all" title="展示全部事件">全部</button>
              <button type="button" class="${S.calEventFilter === "unlock" ? "active" : ""}" data-cal-filter="unlock" title="仅显示 5h 冷却恢复与周限解锁">仅解锁</button>
            </div>
          </div>
          ${summaryHtml}
        </div>
        <div class="avail-weeks">${weeksHtml.join("")}</div>
      </section>`;
  }

  function renderDualMeters(acct, now, ev) {
    const fKey = QMMotion.hashKey(acct.email);
    let box5h = "";
    if (ev.isWkOnly) {
      box5h = "";
    } else if (ev.frac5h !== null) {
      const pctNum = Math.round(ev.frac5h * 100);
      const isSub1 = ev.frac5h > 0.0005 && ev.frac5h < 0.01;
      const t5 = quotaTier5h(ev.frac5h);
      const clockAt = (!ev.weekLocked && !ev.done5h && ev.reset5h > now) ? `<span class="meter-clock-at">${fmtHm(ev.reset5h)}</span><span class="meter-sep">·</span>` : "";
      const cd = ev.weekLocked
        ? `<span class="meter-cd danger">周限制</span>`
        : ev.done5h
          ? `<span class="meter-cd ok">${acct.is_current ? "已刷新" : "推算已满"}</span>`
          : ev.reset5h > now
            ? `<span class="meter-cd ${t5.cls}" data-reset="${ev.reset5h}">${fmtClockPlain(ev.reset5h - now)}</span>`
            : `<span class="meter-cd">—</span>`;
      const minW5 = pctNum > 0 ? ";min-width:4px" : "";

      box5h = `
        <div class="meter-box">
          <div class="meter-head">
            <div class="meter-title">
              <span class="meter-tag">5h</span>
              <span class="meter-pct ${t5.cls}" data-num-key="m5-${fKey}" data-num-val="${isSub1 ? -1 : pctNum}" data-num-fmt="pct">${esc(fmtPct(ev.frac5h))}</span>
            </div>
            <div class="meter-right">${clockAt}${cd}</div>
          </div>
          <div class="meter-track"><div class="meter-fill" data-bar-key="b5-${fKey}" data-bar-pct="${pctNum}" style="width:${pctNum}%;background:${t5.col}${minW5}"></div></div>
        </div>`;
    } else {
      box5h = `<div class="meter-box"><span class="chip-sm">暂无 5h 数据</span></div>`;
    }

    let box1w = "";
    if (ev.frac1w !== null && ev.reset1w > now) {
      const wpct = Math.round(ev.frac1w * 100);
      const isSub1w = ev.frac1w > 0.0005 && ev.frac1w < 0.01;
      const t1 = quotaTier1w(ev.frac1w);
      const minW1 = wpct > 0 ? ";min-width:4px" : "";
      box1w = `
        <div class="meter-box">
          <div class="meter-head">
            <div class="meter-title">
              <span class="meter-tag">1w</span>
              <span class="meter-pct sub ${t1.cls}" data-num-key="m1-${fKey}" data-num-val="${isSub1w ? -1 : wpct}" data-num-fmt="pct">${esc(fmtPct(ev.frac1w))}</span>
            </div>
            <div class="meter-right">
              <span class="meter-clock-at">${fmtDateShort(ev.reset1w)}</span><span class="meter-sep">·</span>
              <span class="meter-cd ${t1.cls}" data-week-reset-short="${ev.reset1w}">${fmtWeekShort(ev.reset1w - now)}</span>
            </div>
          </div>
          <div class="meter-track">
            <span class="mx-thresh"></span>
            <div class="meter-fill" data-bar-key="b1-${fKey}" data-bar-pct="${wpct}" style="width:${wpct}%;background:${t1.col}${minW1}"></div>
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
    const wkBurn = acct.weekly_burn;
    if (!ev.weekLocked && ev.burn && ev.burn.rate_per_hour > 0.005 && !ev.done5h && (ev.frac5h || 0) > EXHAUSTED_THRESHOLD) {
      const rate = `${(ev.burn.rate_per_hour * 100).toFixed(0)}%/h`;
      const burst = ev.burn.burst_rate_per_hour && ev.burn.burst_rate_per_hour >= 1.0 && ev.burn.burst_rate_per_hour > ev.burn.rate_per_hour * 1.25
        ? ` · 突发${(ev.burn.burst_rate_per_hour * 100).toFixed(0)}%`
        : "";
      const eta = ev.burn.eta_deplete_ms ? `预计 ${fmtHm(ev.burn.eta_deplete_ms)} 用尽` : "";
      whisper = `<div class="card-whisper"><span>平滑燃速 ${rate}${burst}</span><span>${eta}</span></div>`;
    } else if (wkBurn && wkBurn.safe_daily_budget > 0) {
      const dailyPct = Math.round(wkBurn.safe_daily_budget * 100);
      whisper = `<div class="card-whisper is-muted"><span>日均可烧 ${dailyPct}%/天</span><span>${ev.weekLocked ? "等待周解" : ev.done5h ? "满额待命" : "待命中"}</span></div>`;
    } else {
      whisper = `<div class="card-whisper is-muted"><span>${acct.pools?.gemini?.stale_synthetic ? "过点本地推算" : (ev.done5h ? "满额待命" : (ev.weekLocked ? "周限锁定" : "—"))}</span><span></span></div>`;
    }

    return `<div class="dual-meters">${box5h}${box1w}</div>${whisper}`;
  }

  function renderAccountCard(acct, idx, now, pmap) {
    const ev = evalAccount(acct, now);
    const displayName = pubName(acct.email, acct.display_name, pmap);

    let avInner = "";
    let avStyle = "";
    if (S.privacyMode) {
      avInner = esc(pubAvatarCode(acct.email, pmap));
    } else {
      const avUri = cleanAvatar(acct.avatar);
      if (avUri) {
        avInner = `<img src="${avUri}" alt=""/>`;
      } else {
        avInner = esc((displayName[0] || "?").toUpperCase());
        avStyle = ` style="background:${avatarToneFor(acct.email)};color:#fff"`;
      }
    }

    const isResetEst = Boolean(acct.global_reset_sync && !acct.global_reset_sync.verified_live);
    const metaChip = acct.is_current
      ? `<span class="chip-sm live">在线</span>`
      : `<span class="chip-sm">${fmtAgo(acct.last_seen_ms)}</span>`;
    const estChip = isResetEst
      ? `<span class="chip-sm reset-est" data-tip="已应用多源确认的全局 Reset 推算（保留原周刷时间），切号登录即自动校准真实额度">· Reset推算</span>`
      : "";
    const staleChip = !isResetEst && acct.pools?.gemini?.stale_synthetic
      ? `<span class="chip-sm" data-tip="过点后本地推算满额，切号后实测校准">· 待实测</span>`
      : "";
    const healthChip = acct.health?.suspended
      ? `<span class="chip-sm bad" data-tip="${esc(maskText(acct.health.last_error || "账号受限", pmap))}">· 受限</span>`
      : Number(acct.health?.consecutive_errors || 0) >= 2
        ? `<span class="chip-sm bad" data-tip="${esc(maskText(acct.health.last_error || "同步连续失败", pmap))}">· 异常</span>`
        : "";
    const planStr = String(acct.plan || "").trim();
    const planShort = /ultra/i.test(planStr) ? "Ultra" : /pro/i.test(planStr) ? "Pro" : /free/i.test(planStr) ? "Free" : "";
    const planChip = !S.privacyMode && planShort
      ? `<span class="plan-chip ${planShort === "Ultra" ? "is-ultra" : planShort === "Pro" ? "is-pro" : ""}">${planShort}</span>`
      : "";
    const stateChip = ev.weekLocked && ev.isWkOnly
      ? `<span class="chip-sm bad">· 周限制</span>`
      : "";

    const isConfirmingDel = S.confirmDelEmail === acct.email;
    const acctKey = acctDomKey(acct.email);
    const delBtn = acct.is_current ? "" : `<button type="button" class="ico-act ${isConfirmingDel ? "danger" : ""}" data-del-key="${esc(acctKey)}" title="移除记录">${isConfirmingDel ? "确认" : "✕"}</button>`;
    const copyBtn = S.privacyMode ? "" : `<button type="button" class="ico-act" data-copy-key="${esc(acctKey)}" title="复制邮箱">${ico("copy", 11)}</button>`;
    const famHint = Number(acct.family_count || 0) > 0 ? ` · ${acct.family_count}个模型家族` : "";
    const nameTip = S.privacyMode
      ? `${displayName}${acct.plan ? " · " + acct.plan : ""}${famHint}`
      : `${acct.email}${acct.plan ? " · " + acct.plan : ""}${famHint}`;
    const isTlActive = S.timelineOpen && S.timelineScope === acct.email;
    const flipId = QMMotion.hashKey(acct.email);

    return `
      <article class="acct-card ${acct.is_current ? "is-current" : ""} ${ev.usableNow ? "is-usable" : "is-unavailable"} ${isTlActive ? "is-tl-selected" : ""}" data-flip-id="${flipId}" data-acct-key="${esc(acctKey)}">
        <div class="card-head">
          <div class="av-wrap">
            <div class="avatar ${S.privacyMode ? "is-masked" : ""}"${avStyle}>${avInner}</div>
            ${acct.is_current ? `<span class="av-presence ${ev.usableNow ? "" : "no"}" title="当前登录账号"></span>` : ""}
          </div>
          <div class="who">
            <span class="acct-who-txt" data-tip="${esc(nameTip)}">
              <span class="acct-name">${esc(displayName)}</span>
            </span>
            ${planChip}${metaChip}${estChip}${staleChip}${healthChip}${stateChip}
          </div>
          <div class="card-tools">
            <button type="button" class="ico-act is-tl-act ${isTlActive ? "active" : ""}" data-tl-acct-key="${esc(acctKey)}" title="展开消耗与速率时间线">${ico("chart", 11)}</button>
            ${copyBtn}
            <button type="button" class="ico-act ${acct.pinned ? "is-pinned" : ""}" data-pin-key="${esc(acctKey)}" title="${acct.pinned ? "取消置顶" : "置顶"}">${ico("star", 11)}</button>
            ${S.privacyMode ? "" : `<button type="button" class="ico-act" data-alias-key="${esc(acctKey)}" title="备注">${ico("edit", 11)}</button>`}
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

  function isTlCapacityMode(tl) {
    if (!tl) return false;
    if (tl.summary?.theo_direction === "capacity") return true;
    if (tl.summary?.theo_direction === "cost") return false;
    return tl.metric === "tokens" && tl.token_unit === "total";
  }

  function hasTlTheoSeries(tl) {
    const buckets = tl?.buckets || [];
    const hasFields = buckets.some((b) => b.theo_cum !== undefined || b.theo_total !== undefined);
    if (!hasFields) return false;
    if (tl?.metric === "tokens") return true;
    return buckets.some((b) => (
      Number(b.waste || 0) > 1e-4
      || (b.theo_total !== undefined && Math.abs(Number(b.theo_total) - Number(b.total || 0)) > 1e-4)
    )) || Number(tl?.summary?.waste_total || 0) > 0;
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
    const hasTheoSeries = hasTlTheoSeries(tl);
    const isCap = isTlCapacityMode(tl);
    const isQ = tl?.metric === "quota";
    const relayCnt = tl?.scope === "all"
      ? (tl.account_shares || []).filter((s) => !s.is_unattributed && Number(s.value || 0) > 0).length
      : 0;
    const effLeftMode = !hasTheoSeries && S.tlLeftMode === "theo"
      ? (relayCnt >= 2 ? "relay" : "pulse")
      : S.tlLeftMode;

    if (!Number.isInteger(idx) || idx < 0 || idx >= buckets.length || !buckets[idx]) {
      return "";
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
    const hasBucketTheo = Number(b.waste || 0) > 1e-4 || Number(b.waste_tokens || 0) >= 100 || Number(b.waste_usd || 0) >= 0.01;
    if ((tl.metric === "tokens" && b.calls > 0) || (isQ && hasTheoSeries && (Number(b.calls || 0) > 0 || hasBucketTheo))) {
      const segHit = S.timelineLayout?.theoSegByOrigIdx?.[idx];
      if (segHit && segHit.segCount >= 2) {
        const sAct = fmtTlVal(segHit.valAct, tl.metric, tl.token_unit);
        const sTheo = fmtTlVal(segHit.valTheo, tl.metric, tl.token_unit);
        extra += isCap
          ? `<span>本段 <strong style="color:var(--warn)">实${esc(sAct)}</strong>/<strong style="color:var(--ok)">应${esc(sTheo)}</strong> (兑现${segHit.segFitPct ?? 100}%)</span>`
          : `<span>本段 <strong style="color:var(--warn)">${esc(sAct)}</strong>/<strong style="color:var(--ok)">${esc(sTheo)}</strong> (贴合${segHit.segFitPct ?? 100}%)</span>`;
      }
      const bTot = Number(b.input || 0) + Number(b.cache || 0) + Number(b.output || 0);
      if (hasBucketTheo) {
        const theoDisp = fmtTlVal(b.theo_total ?? b.total, tl.metric, tl.token_unit);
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
        if (isCap) {
          const lostVal = Number(b.waste || Math.max(0, Number(b.theo_total ?? b.total) - Number(b.total || 0)));
          const lostStr = lostVal > 0 ? `-${fmtTlVal(lostVal, tl.metric, tl.token_unit)}` : (b.waste_tokens > 0 ? `+${fmtTokens(b.waste_tokens)}In` : "0");
          extra += `<span>应有 <strong class="kpi-theo">${esc(theoDisp)}</strong> · 少用 <strong class="kpi-waste">${esc(lostStr)}</strong>${esc(cTag)}</span>`;
        } else if (isQ) {
          const wQ = Number(b.waste || Math.max(0, Number(b.total || 0) - Number(b.theo_total ?? b.total)));
          extra += `<span>无损 <strong class="kpi-theo">${esc(theoDisp)}</strong> · 多烧 <strong class="kpi-waste">+${esc(fmtTlVal(wQ, tl.metric, tl.token_unit))}</strong>${esc(cTag)}</span>`;
        } else {
          const wTok = b.waste_tokens > 0 ? `+${fmtTokens(b.waste_tokens)}` : "";
          const wUsd = b.waste_usd > 0 ? ` (${fmtUsd(b.waste_usd)})` : "";
          extra += `<span>理论 <strong class="kpi-theo">${esc(theoDisp)}</strong> · 浪费 <strong class="kpi-waste">${esc((wTok + wUsd) || "0")}</strong>${esc(cTag)}</span>`;
        }
        if (tl.token_unit === "fresh" && bTot > 0) {
          extra += `<span>含缓 <strong>${esc(fmtTokens(bTot))}</strong> · ${b.calls}次 · ${esc(fmtUsd(b.usd || 0))}</span>`;
        }
      } else if (Number(b.calls || 0) > 0) {
        const ctxNote = tl.token_unit === "fresh" && bTot > 0
          ? `含缓 ${fmtTokens(bTot)} · ${b.calls}次 · ${fmtUsd(b.usd || 0)}`
          : `${b.calls}次 · Cache ${fmtTokens(b.cache)}`;
        extra += `<span>${esc(ctxNote)}</span>`;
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
    const scopeWlSegs = (tl?.scope && tl.scope !== "all" && tl?.quota_waterlines?.[tl.scope]) || [];
    useSegs.forEach((sg, idx) => {
      sg.segIdx = idx;
      sg.startMs = curveNodes[sg.actStartK]?.b.start_ms || 0;
      sg.endMs = curveNodes[sg.actEndK]?.b.end_ms || sg.startMs;
      let callsTotal = 0;
      let inTotal = 0;
      let cacheTotal = 0;
      let outTotal = 0;
      let usdTotal = 0;
      for (let k = sg.anchorK; k <= sg.actEndK; k += 1) {
        const n = curveNodes[k];
        const isZeroAnchor = k === sg.anchorK && sg.anchorK < sg.actStartK;
        const valAct = isZeroAnchor ? 0 : Math.max(0, Number(n.b.cum || 0) - sg.floorAct);
        const valTheo = isZeroAnchor ? 0 : Math.max(0, Number(n.b.theo_cum ?? n.b.cum ?? 0) - sg.floorTheo);
        sg.points.push({ k, origIdx: n.origIdx, cx: n.cx, valAct, valTheo });
        sg.maxVal = Math.max(sg.maxVal, valAct, valTheo);
        if (!isZeroAnchor) {
          callsTotal += Number(n.b.calls || 0);
          inTotal += Number(n.b.input || 0);
          cacheTotal += Number(n.b.cache || 0);
          outTotal += Number(n.b.output || 0);
          usdTotal += Number(n.b.usd || 0);
          byOrigIdx[n.origIdx] = {
            segIdx: idx,
            segCount: useSegs.length,
            valAct,
            valTheo
          };
        }
      }
      const lastP = sg.points[sg.points.length - 1];
      const isCapSeg = isTlCapacityMode(tl);
      sg.actTotal = lastP ? lastP.valAct : 0;
      sg.theoTotal = lastP ? lastP.valTheo : 0;
      sg.wasteTotal = isCapSeg
        ? Math.max(0, sg.theoTotal - sg.actTotal)
        : Math.max(0, sg.actTotal - sg.theoTotal);
      const segDenom = Math.max(sg.actTotal, sg.theoTotal);
      const segNumer = Math.min(sg.actTotal, sg.theoTotal);
      sg.fitPct = segDenom > 0 ? Math.max(0, Math.min(100, Math.round((segNumer / segDenom) * 100))) : 100;
      sg.callsTotal = callsTotal;
      sg.inTotal = inTotal;
      sg.cacheTotal = cacheTotal;
      sg.outTotal = outTotal;
      sg.freshTotal = inTotal + outTotal;
      sg.totalWithCache = inTotal + cacheTotal + outTotal;
      sg.usdTotal = usdTotal;
      sg.cacheHitPct = (inTotal + cacheTotal) > 0 ? Math.round((cacheTotal / (inTotal + cacheTotal)) * 1000) / 10 : 0;

      let quotaDropPct = null;
      if (scopeWlSegs.length) {
        const bStart = (curveNodes[sg.actStartK]?.origIdx ?? 0) - 1;
        const bEnd = (curveNodes[sg.actEndK]?.origIdx ?? 0) + 1;
        let qSum = 0;
        let matched = false;
        scopeWlSegs.forEach((wSeg) => {
          const ptsIn = (wSeg || []).filter((pt) => Number(pt[0]) >= bStart && Number(pt[0]) <= bEnd);
          if (ptsIn.length >= 2) {
            matched = true;
            let low = Number(ptsIn[0][1]);
            for (let wi = 1; wi < ptsIn.length; wi += 1) {
              const v = Number(ptsIn[wi][1]);
              if (v < low) {
                qSum += low - v;
                low = v;
              }
            }
          }
        });
        if (matched && qSum >= 1) quotaDropPct = Math.round(qSum);
      }
      sg.quotaDropPct = quotaDropPct;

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

  function calcNiceAxis(rawMax, isPct = false, headroom = 1.08) {
    if (!(rawMax > 1e-9)) return { maxVal: 1, ratios: [0] };
    if (isPct && rawMax <= 100 && rawMax >= 80) {
      return { maxVal: 100, ratios: [0, 0.25, 0.5, 0.75, 1] };
    }
    const target = rawMax * headroom;
    const bases = headroom < 1.07
      ? [1, 1.2, 1.4, 1.5, 1.6, 1.8, 2, 2.2, 2.5, 3, 3.5, 4, 4.5, 5, 6, 7, 7.5, 8, 9, 10]
      : [1, 1.5, 2, 2.5, 3, 4, 5, 8, 10];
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

  function renderChartAnomalyMarks(marks, tl, baseY, pTop, pL, pR, W, selectedIdx, maxPins = 5) {
    if (!marks || !marks.length) return "";
    const isCap = isTlCapacityMode(tl);
    const sortedForLabels = [...marks].sort((a, z) => (
      isCap
        ? (Number(z.b.waste || z.b.waste_tokens || 0) - Number(a.b.waste || a.b.waste_tokens || 0))
        : (Number(z.b.waste_tokens || z.b.waste || 0) - Number(a.b.waste_tokens || a.b.waste || 0))
    ));
    const placedLabels = [];
    const placedPins = [];
    const labelMap = new Map();
    const prominentSet = new Set();
    for (const m of sortedForLabels) {
      if (prominentSet.size >= maxPins) break;
      const px = m.x;
      if (placedPins.every((ox) => Math.abs(ox - px) >= 18)) {
        placedPins.push(px);
        prominentSet.add(m.origIdx);
      }
      const lx = Math.max(pL + 26, Math.min(W - pR - 26, m.x));
      if (placedLabels.length < maxPins && placedLabels.every((ox) => Math.abs(ox - lx) >= 50)) {
        placedLabels.push(lx);
        const micro = bucketMicroCauseLabel(m.b);
        let wVal = Number(m.b.waste || m.b.waste_tokens || 0);
        let sign = "+";
        let wTxt = "";
        if (isCap) {
          const capLoss = Number(m.b.waste ?? Math.max(0, Number(m.b.theo_total || 0) - Number(m.b.total || 0)));
          if (capLoss > 0) {
            wVal = capLoss;
            sign = "-";
            wTxt = fmtTlVal(wVal, tl.metric, tl.token_unit);
          } else {
            wVal = Number(m.b.waste_tokens || 0);
            wTxt = fmtTokens(wVal);
          }
        } else {
          wTxt = fmtTlVal(wVal, tl.metric, tl.token_unit);
        }
        const lbl = micro ? `${micro} ${sign}${wTxt}` : `${sign}${wTxt}`;
        const ly = Math.max(pTop + 10, Math.min(baseY - 12, m.y - 10));
        labelMap.set(m.origIdx, { lx, ly, lbl });
      }
    }

    let lastMinorX = -1e9;
    return marks.map((m) => {
      const causeKey = m.b.top_cause || m.b.causes?.[0]?.cause || "";
      const col = causeColor(causeKey);
      const isSel = Number(selectedIdx) === Number(m.origIdx);
      const isProm = prominentSet.has(m.origIdx) || isSel;
      const xS = m.x.toFixed(1);
      const yS = m.y.toFixed(1);
      if (!isProm) {
        if (Math.abs(m.x - lastMinorX) < 10) return "";
        lastMinorX = m.x;
        return `<g class="tl-anom-mark" data-tl-idx="${m.origIdx}" data-tl-anom="${m.origIdx}">
          <circle cx="${xS}" cy="${yS}" r="1.8" fill="${col}" fill-opacity="0.65" stroke="var(--surface)" stroke-width="0.7"/>
        </g>`;
      }
      const lblInfo = labelMap.get(m.origIdx);
      const lblHtml = lblInfo
        ? `<text x="${lblInfo.lx.toFixed(1)}" y="${lblInfo.ly.toFixed(1)}" text-anchor="middle" class="tl-anom-tag ${isSel ? "is-on" : ""}" style="fill:${col}">${esc(lblInfo.lbl)}</text>`
        : "";
      return `<g class="tl-anom-mark ${isSel ? "is-on" : ""}" data-tl-idx="${m.origIdx}" data-tl-anom="${m.origIdx}">
        <line x1="${xS}" y1="${yS}" x2="${xS}" y2="${baseY.toFixed(1)}" class="tl-anom-stem" style="stroke:${col}"/>
        <circle cx="${xS}" cy="${yS}" r="${isSel ? 5.6 : 4.2}" class="tl-anom-ring" style="stroke:${col}"/>
        <circle cx="${xS}" cy="${yS}" r="${isSel ? 2.9 : 2.2}" fill="${col}" stroke="var(--surface)" stroke-width="1"/>
        ${lblHtml}
      </g>`;
    }).join("");
  }

  function renderDivergenceSectionHtml(anomNodes, tl, metaByKey, pmap) {
    if (!anomNodes.length || (tl.metric !== "tokens" && tl.metric !== "quota")) return "";
    const isCap = isTlCapacityMode(tl);
    const isQ = tl.metric === "quota";
    const selectedIdx = S.tlSelectedAnomalyIdx;
    const hasSelected = anomNodes.some((n) => n.origIdx === selectedIdx);
    const showAll = Boolean(S.tlAnomalyShowAll);
    const expandedNodes = showAll
      ? anomNodes
      : (hasSelected ? anomNodes.filter((n) => n.origIdx === selectedIdx) : []);

    if (!expandedNodes.length) return "";

    const cardsHtml = expandedNodes.map((n, cardIdx) => {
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
                  </div>
                </div>
                <div class="tl-anom-ev-sub">
                  <span class="tl-anom-ev-ts">${esc(fmtTimeSec(ev.ts_ms))} · ${esc(ctxFlow)}</span>
                  ${clipPrompt ? `<span class="tl-anom-ev-prompt-inline" ${promptTip}>“${esc(clipPrompt)}”</span>` : ""}
                </div>
              </div>`;
          }).join("")
        : `<div class="tl-empty" style="padding:6px">+${esc(wTokStr)} 浪费 · 暂无详细对话步骤</div>`;
      const diffLineHtml = isCap && Number(b.waste || 0) > 0
        ? `少用 <strong style="color:var(--danger)">-${esc(fmtTlVal(b.waste, tl.metric, tl.token_unit))}</strong>${wTokStr ? ` · 漏缓存 +${esc(wTokStr)}${esc(wUsdStr)}` : ""}`
        : (isQ && Number(b.waste || 0) > 0
            ? `多烧 <strong style="color:var(--danger)">+${esc(fmtTlVal(b.waste, tl.metric, tl.token_unit))}</strong>${wTokStr ? ` · 漏缓存 +${esc(wTokStr)}${esc(wUsdStr)}` : ""}`
            : `偏离 <strong style="color:var(--danger)">+${esc(wTokStr)}${esc(wUsdStr)}</strong>`);
      const toggleAllBtn = cardIdx === 0 && anomNodes.length > 1
        ? `<button type="button" class="tl-mini-pill ${showAll ? "active" : ""}" data-tl-anom-all="1">${showAll ? "仅当前" : `全部 (${anomNodes.length})`}</button>`
        : "";
      return `
        <div class="tl-anom-card">
          <div class="tl-anom-card-hd">
            <div class="tl-anom-card-l">
              <span class="tl-anom-slot">${esc(slotStr)}</span>
              <span class="tl-anom-diff">${diffLineHtml}</span>
              <div class="tl-anom-causes">${causeChips}</div>
            </div>
            <div class="tl-filters">
              ${toggleAllBtn}
              <button type="button" class="tl-mini-pill" data-tl-anom-close="1">收起 ✕</button>
            </div>
          </div>
          ${notesHtml}
          <div class="tl-anom-ev-list">${eventsHtml}</div>
        </div>`;
    }).join("");

    return `<div class="tl-anom-drawer">${cardsHtml}</div>`;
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
    const hasTheoSeries = hasTlTheoSeries(tl);
    const isCap = isTlCapacityMode(tl);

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

    const rawMaxSpend = Math.max(
      0,
      ...buckets.map((b) => Math.max(Number(b.total || 0), Number(b.theo_total || 0)))
    );
    const rawMaxCum = Math.max(
      0,
      ...buckets.map((b) => Math.max(Number(b.cum || 0), Number(b.theo_cum || 0)))
    );
    const rawMaxRate = Math.max(
      0,
      ...buckets.map((b) => Math.max(
        Number(b.rate_smooth || b.rate_per_hour || 0),
        Number(b.theo_rate_smooth || b.theo_rate_per_hour || 0)
      )),
      Number(tl.summary?.avg_rate_per_hour || 0),
      Number(tl.summary?.theo_avg_rate_per_hour || 0)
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
    const showSegs = segList.length > 6 ? segList.slice(-6) : segList;
    let activeSegIdx = S.tlTheoSegIdx;
    if (!Number.isInteger(activeSegIdx) || activeSegIdx < 0 || activeSegIdx >= segList.length) {
      activeSegIdx = -1;
    }
    const isSegTheo = Boolean(leftMode === "theo" && hasTheoSeries && theoStyle === "seg" && segList.length);
    const isMultiSegShared = Boolean(isSegTheo && showSegs.length >= 2 && activeSegIdx === -1);
    const isSingleSegZoom = Boolean(isSegTheo && !isMultiSegShared);
    const zoomSeg = isSingleSegZoom ? (segList[activeSegIdx >= 0 ? activeSegIdx : 0] || segList[0]) : null;
    const gapZoom = Boolean(S.tlGapZoom && leftMode === "theo" && hasTheoSeries);
    const effPTL = isMultiSegShared ? 22 : pTL;
    plotHL = H_L - effPTL - pB;
    baseYL = effPTL + plotHL;

    const segGapMax = (sg) => Math.max(
      0,
      Number(sg?.wasteTotal || 0),
      ...((sg?.points || []).map((p) => Math.abs(Number(p.valTheo || 0) - Number(p.valAct || 0))))
    );
    const sharedSegMax = showSegs.reduce((mx, sg) => Math.max(mx, gapZoom ? segGapMax(sg) : Number(sg.maxVal || 0)), 0);
    const segAxisMap = new Map();
    if (isMultiSegShared) {
      showSegs.forEach((sg) => {
        const sMax = gapZoom ? segGapMax(sg) : Math.max(0, Number(sg.maxVal || 0));
        segAxisMap.set(sg.segIdx, calcNiceAxis(sMax, isQuota && !gapZoom, gapZoom ? 1.10 : 1.03));
      });
    }
    const zoomRawMax = isSingleSegZoom && zoomSeg
      ? (gapZoom ? segGapMax(zoomSeg) : Math.max(0, Number(zoomSeg.maxVal || 0)))
      : 0;
    const gapCumMax = gapZoom
      ? Math.max(0, Number(tl.summary?.waste_total || 0), ...curveNodes.map((n) => Math.abs(Number(n.b.theo_cum ?? n.b.cum ?? 0) - Number(n.b.cum || 0))))
      : 0;
    const segAxis = isMultiSegShared
      ? calcNiceAxis(sharedSegMax, isQuota && !gapZoom, gapZoom ? 1.10 : 1.03)
      : (isSingleSegZoom && zoomSeg
          ? calcNiceAxis(zoomRawMax, isQuota && !gapZoom, gapZoom ? 1.10 : 1.03)
          : (gapZoom ? calcNiceAxis(gapCumMax, isQuota && !gapZoom, 1.10) : cumAxis));

    const maxSpend = spendScale.maxVal;
    const maxCumLeft = leftMode === "pulse" ? (hasCum ? rawMaxCum * 1.06 : 1) : (gapZoom ? segAxis.maxVal : cumAxis.maxVal);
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
      const cumLoss = Math.abs(theoCum - cum);
      const cumY = baseYL - Math.min(1, (gapZoom ? cumLoss : cum) / maxCumLeft) * plotHL;
      const theoCumY = gapZoom ? baseYL : (baseYL - Math.min(1, theoCum / maxCumLeft) * plotHL);
      const rateY = baseYR - Math.min(1, rt / maxRate) * plotHR;
      const smoothY = baseYR - Math.min(1, rs / maxRate) * plotHR;
      const theoRateY = baseYR - Math.min(1, trs / maxRate) * plotHR;
      const hasAct = tot > 0 || rt > 0;
      const col = tl.scope === "all" && b.dominant_key
        ? (metaByKey.get(b.dominant_key)?.color || primaryCol)
        : primaryCol;
      const cumByAcct = cumByOrigIdx[node.origIdx] || {};
      const segHit = isSegTheo ? theoSegInfo.byOrigIdx[node.origIdx] : null;
      const segDenom = segHit && isMultiSegShared && segAxisMap.has(segHit.segIdx)
        ? Math.max(1e-9, Number(segAxisMap.get(segHit.segIdx).maxVal || 1))
        : maxSegLeft;
      const segActVal = segHit ? (gapZoom ? Math.abs(segHit.valTheo - segHit.valAct) : segHit.valAct) : 0;
      const segActY = isSegTheo
        ? (segHit ? baseYL - Math.min(1, segActVal / segDenom) * plotHL : baseYL)
        : cumY;
      const segTheoY = isSegTheo
        ? (gapZoom ? baseYL : (segHit ? baseYL - Math.min(1, segHit.valTheo / segDenom) * plotHL : baseYL))
        : theoCumY;
      let leftFocusY = leftMode === "pulse" ? spendY : (isSegTheo ? segActY : cumY);
      let cumFocusY = leftMode === "pulse" || (leftMode === "theo" && !isSegTheo) ? cumY : NaN;
      const theoFocusY = leftMode === "pulse" ? theoSpendY : (isSegTheo ? segTheoY : theoCumY);
      const leftFocusCol = showTheoLeft ? (gapZoom ? "var(--danger)" : "var(--warn)") : col;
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

    const leftScale = leftMode === "pulse" ? spendScale : ((isSegTheo || gapZoom) ? segAxis : cumAxis);
    const leftHasData = leftMode === "pulse" ? hasSpend : hasCum;
    let spendGrid = isMultiSegShared ? "" : makeYGrid(leftScale, leftHasData, false, pLL, pRL, plotHL, baseYL, false);
    const spendPts = curveNodes.map((n) => ({ x: n.cx, y: n.spendY }));
    const theoSpendPts = curveNodes.map((n) => ({ x: n.cx, y: n.theoSpendY }));
    const cumPts = curveNodes.map((n) => ({ x: n.cx, y: n.cumY }));
    const theoCumPts = curveNodes.map((n) => ({ x: n.cx, y: n.theoCumY }));
    const hasWasteGap = Number(tl.summary?.waste_total || 0) > 0 || buckets.some((b) => Number(b.waste || 0) > 0);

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
          const segPills = [
            `<button type="button" class="tl-seg-pill ${activeSegIdx === -1 ? "is-on" : ""}" data-tl-seg="-1" data-tip="全部独立分段视角 · 点击具体段号可单独全宽放大">全部 (${showSegs.length}段)</button>`,
            ...showSegs.map((sg) => {
              const segNum = sg.segIdx + 1;
              const tStart = fmtAxisTime(sg.startMs, tl.range_key, tl.granularity);
              const sActTxt = fmtTlVal(sg.actTotal, tl.metric, tl.token_unit);
              const sTheoTxt = fmtTlVal(sg.theoTotal, tl.metric, tl.token_unit);
              const sWasteTxt = fmtTlVal(sg.wasteTotal, tl.metric, tl.token_unit);
              const isLatest = sg.segIdx === segList.length - 1;
              const fitCol = sg.fitPct >= 90 ? "var(--ok)" : (sg.fitPct >= 75 ? "var(--warn)" : "var(--danger)");
              const hasSubCtx = sg.callsTotal > 0;
              const qPart = sg.quotaDropPct !== null && sg.quotaDropPct >= 5 ? ` · 耗5h池${sg.quotaDropPct}%` : "";
              const tip = isCap
                ? `第${segNum}段 · ${fmtSlotRange(sg.startMs, sg.endMs, tl.range_key, tl.granularity)} · 实际 ${sActTxt} / 应有 ${sTheoTxt} (少 -${sWasteTxt} · 兑现 ${sg.fitPct}%)${hasSubCtx ? ` · 新增 ${fmtTokens(sg.freshTotal)} · ${sg.callsTotal}次${sg.usdTotal > 0 ? ` · ${fmtUsd(sg.usdTotal)}` : ""} · Cache ${sg.cacheHitPct}%` : ""}${qPart}`
                : `第${segNum}段 · ${fmtSlotRange(sg.startMs, sg.endMs, tl.range_key, tl.granularity)} · ${isQuota ? "实耗" : "实"} ${sActTxt} / ${isQuota ? "无损" : "理"} ${sTheoTxt} (+${sWasteTxt} · 贴合 ${sg.fitPct}%)${hasSubCtx ? ` · 含缓存 ${fmtTokens(sg.totalWithCache)} · ${sg.callsTotal}次${sg.usdTotal > 0 ? ` · ${fmtUsd(sg.usdTotal)}` : ""} · Cache ${sg.cacheHitPct}%` : ""}${qPart}`;
              const fitTagTxt = isCap ? `兑现${sg.fitPct}%` : `贴合${sg.fitPct}%`;
              return `<button type="button" class="tl-seg-pill ${activeSegIdx === sg.segIdx ? "is-on" : ""}" data-tl-seg="${sg.segIdx}" data-tip="${esc(tip)}">
                <span class="tl-leg-idx">${segNum}</span>
                <span>${esc(tStart)}</span>
                <strong>${esc(sActTxt)}</strong>
                <span style="color:${fitCol}">${fitTagTxt}</span>
                ${sg.quotaDropPct !== null && sg.quotaDropPct >= 5 ? `<span class="tl-seg-q">-${sg.quotaDropPct}%池</span>` : ""}
                ${isLatest ? `<span class="tl-cur-tag">新</span>` : ""}
              </button>`;
            })
          ].join("");
          legSeqHtml = `<div class="tl-relay-seq"><span class="tl-seq-lbl">分段</span><div class="tl-seq-track">${segPills}</div></div>`;
        }

        if (isMultiSegShared) {
          const normAnomMarks = [];
          const normAnomNodes = [];
          const nSegs = showSegs.length;
          const segGap = nSegs <= 3 ? 44 : (nSegs === 4 ? 38 : 34);
          const usableW = Math.max(80, plotWL - Math.max(0, nSegs - 1) * segGap);
          const rawWeights = showSegs.map((sg) => Math.max(2, sg.points.length));
          const minW = Math.min((usableW / Math.max(1, nSegs)) * 0.65, usableW / nSegs);
          const fixedExtra = usableW - nSegs * minW;
          const sumExtraW = rawWeights.reduce((acc, w) => acc + w, 0) || 1;
          const segWidths = rawWeights.map((w) => minW + (w / sumExtraW) * Math.max(0, fixedExtra));

          let curX = pLL;
          const slots = showSegs.map((sg, idx) => {
            const w = segWidths[idx];
            const slot = { sg, idx, x0: curX, x1: curX + w, w };
            curX += w + segGap;
            return slot;
          });

          const segParts = slots.map(({ sg, x0, x1, w }) => {
            const sgScale = segAxisMap.get(sg.segIdx) || calcNiceAxis(
              gapZoom ? segGapMax(sg) : Math.max(0, Number(sg.maxVal || 0)),
              isQuota && !gapZoom,
              gapZoom ? 1.10 : 1.03
            );
            const sgMaxVal = Math.max(1e-9, Number(sgScale.maxVal || 1));
            const P = sg.points.length;

            const actPts = [];
            const theoPts = [];
            const slotHits = [];

            sg.points.forEach((p, pi) => {
              const px = P === 1 ? (x0 + w * 0.5) : (x0 + (pi / (P - 1)) * w);
              const valActPlot = gapZoom ? Math.abs(p.valTheo - p.valAct) : p.valAct;
              const pyAct = baseYL - Math.min(1, valActPlot / sgMaxVal) * plotHL;
              const pyTheo = gapZoom ? baseYL : (baseYL - Math.min(1, p.valTheo / sgMaxVal) * plotHL);
              actPts.push({ x: px, y: pyAct });
              theoPts.push({ x: px, y: pyTheo });
              slotHits.push({ origIdx: p.origIdx, x: px });
              const isZeroAnchor = p.k === sg.anchorK && sg.anchorK < sg.actStartK;
              if (!isZeroAnchor) {
                segFocusMap.set(p.origIdx, { segId: sg.segIdx, cx: px, actY: pyAct, theoY: pyTheo });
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
              const nx = Math.min(x1, p0.x + Math.min(18, w * 0.35));
              actPts.push({ x: nx, y: p0.y });
              theoPts.push({ x: nx, y: t0.y });
            }

            const sgGradId = `tl-sg-${uid}-${sg.segIdx}`;
            leftDefsExtra += `<linearGradient id="${sgGradId}" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="var(--ok)" stop-opacity="0.16"/><stop offset="100%" stop-color="var(--ok)" stop-opacity="0.01"/></linearGradient>`;

            const sgRatios = sgScale.ratios || [0];
            const slotGrid = sgRatios.map((r, ri) => {
              const gy = baseYL - r * plotHL;
              const showTick = sgRatios.length <= 4 || ri === 0 || ri === sgRatios.length - 1 || ri === Math.floor(sgRatios.length / 2);
              const lbl = r === 0 ? "0" : fmtAxisVal(sgScale.maxVal * r, tl.metric, tl.token_unit, false);
              return `${r > 0 ? `<line x1="${x0.toFixed(1)}" y1="${gy.toFixed(1)}" x2="${x1.toFixed(1)}" y2="${gy.toFixed(1)}" class="tl-grid-line"/>` : ""}${showTick ? `<text x="${(x0 - 5).toFixed(1)}" y="${(gy + 3).toFixed(1)}" text-anchor="end" class="tl-axis-txt">${esc(lbl)}</text>` : ""}`;
            }).join("");

            const segTheoArea = gapZoom ? "" : `<path d="${buildCurveAreaPath(theoPts, baseYL, effPTL, baseYL)}" fill="url(#${sgGradId})"/>`;
            const segGapArea = sg.wasteTotal > 0 ? `<path d="${buildDualGapAreaPath(actPts, theoPts, effPTL, baseYL)}" class="tl-gap-diff-area"/>` : "";
            const segTheoLine = `<path d="${buildCurveLinePath(theoPts, effPTL, baseYL)}" class="tl-theo-line"/>`;
            const segActLine = `<path d="${buildCurveLinePath(actPts, effPTL, baseYL)}" class="tl-spend-line is-theo-dash" stroke="${gapZoom ? "var(--danger)" : "var(--warn)"}"/>`;
            const endA = actPts[actPts.length - 1];
            const endT = theoPts[theoPts.length - 1];
            const segEndDots = gapZoom
              ? `<circle cx="${endA.x.toFixed(1)}" cy="${endA.y.toFixed(1)}" r="3.2" fill="var(--danger)" stroke="var(--surface)" stroke-width="1.3"/>`
              : `<circle cx="${endT.x.toFixed(1)}" cy="${endT.y.toFixed(1)}" r="2.6" fill="var(--ok)" stroke="var(--surface)" stroke-width="1.2"/>
                 <circle cx="${endA.x.toFixed(1)}" cy="${endA.y.toFixed(1)}" r="3.2" fill="var(--warn)" stroke="var(--surface)" stroke-width="1.3"/>`;

            const t0Lbl = fmtAxisTime(sg.startMs, tl.range_key, tl.granularity);
            const t1Lbl = fmtAxisTime(sg.endMs, tl.range_key, tl.granularity);
            const showEndTick = t1Lbl !== t0Lbl && w >= 72;
            const slotAxis = `
              <line x1="${x0.toFixed(1)}" y1="${baseYL}" x2="${x1.toFixed(1)}" y2="${baseYL}" class="tl-axis-line"/>
              <line x1="${x0.toFixed(1)}" y1="${effPTL}" x2="${x0.toFixed(1)}" y2="${baseYL}" class="tl-seg-axis"/>
              <text x="${(showEndTick ? x0 : x0 + w / 2).toFixed(1)}" y="${H_L - 7}" text-anchor="${showEndTick ? "start" : "middle"}" class="tl-axis-txt">${esc(t0Lbl)}</text>
              ${showEndTick ? `<text x="${x1.toFixed(1)}" y="${H_L - 7}" text-anchor="end" class="tl-axis-txt">${esc(t1Lbl)}</text>` : ""}`;

            const sActTxt = fmtTlVal(sg.actTotal, tl.metric, tl.token_unit);
            const sTheoTxt = fmtTlVal(sg.theoTotal, tl.metric, tl.token_unit);
            const sWasteTxt = fmtTlVal(sg.wasteTotal, tl.metric, tl.token_unit);
            const fitCol = sg.fitPct >= 90 ? "var(--ok)" : (sg.fitPct >= 75 ? "var(--warn)" : "var(--danger)");
            const fitTagTxt = isCap ? `兑现${sg.fitPct}%` : `贴合${sg.fitPct}%`;
            const hdText = w >= 112
              ? `第${sg.segIdx + 1}段 · ${gapZoom ? (sg.wasteTotal > 0 ? `${isCap ? "少-" : "+"}${sWasteTxt}` : "无损耗") : (isCap ? `实${sActTxt}/应${sTheoTxt}` : `${sActTxt}/${sTheoTxt}`)} (${fitTagTxt})`
              : (w >= 68
                  ? `第${sg.segIdx + 1}段 ${gapZoom && sg.wasteTotal > 0 ? `-${sWasteTxt}` : fitTagTxt}`
                  : `${sg.segIdx + 1}段`);
            const segHeaderSvg = `<text x="${(x0 + w / 2).toFixed(1)}" y="13.5" text-anchor="middle" class="tl-seg-hd-txt" style="fill:${fitCol}" data-tl-seg="${sg.segIdx}" data-tip="点击单独全宽放大第${sg.segIdx + 1}段">${esc(hdText)}</text>`;

            const slotHitHtml = slotHits.map((hn, hi) => {
              const hx0 = hi === 0 ? x0 : (slotHits[hi - 1].x + hn.x) / 2;
              const hx1 = hi === slotHits.length - 1 ? x1 : (hn.x + slotHits[hi + 1].x) / 2;
              return `<rect x="${hx0.toFixed(1)}" y="${effPTL}" width="${Math.max(1, hx1 - hx0).toFixed(1)}" height="${plotHL}" class="tl-hit" data-tl-idx="${hn.origIdx}"/>`;
            }).join("");

            const slotXhair = `
              <line x1="0" y1="${effPTL}" x2="0" y2="${baseYL}" class="tl-xhair" data-tl-seg-xhair="${sg.segIdx}"/>
              <circle cx="0" cy="0" r="6.5" class="tl-focus-halo" data-tl-seg-halo="${sg.segIdx}"/>
              <circle cx="0" cy="0" r="3.4" fill="${gapZoom ? "var(--danger)" : "var(--warn)"}" stroke="var(--surface)" stroke-width="1.4" class="tl-focus-dot" data-tl-seg-act="${sg.segIdx}"/>
              ${!gapZoom ? `<circle cx="0" cy="0" r="2.8" fill="var(--ok)" stroke="var(--surface)" stroke-width="1.2" class="tl-focus-dot" data-tl-seg-theo="${sg.segIdx}"/>` : ""}`;

            return {
              bg: slotGrid + slotAxis + segHeaderSvg,
              curves: segTheoArea + segGapArea + segTheoLine + segActLine + segEndDots,
              xhair: slotXhair,
              hits: slotHitHtml
            };
          });

          spendGrid = segParts.map((sp) => sp.bg).join("");
          leftCurvesHtml = segParts.map((sp) => sp.curves).join("");
          leftXhairTag = segParts.map((sp) => sp.xhair).join("");
          hitsLeft = segParts.map((sp) => sp.hits).join("");
          xAxisLeft = "";
          leftAnomHtml = renderChartAnomalyMarks(normAnomMarks, tl, baseYL, effPTL, pLL, pRL, W, S.tlSelectedAnomalyIdx, Math.max(5, nSegs + 1));
          if (normAnomNodes.length) activeAnomNodes = normAnomNodes;
        } else if (isSingleSegZoom && zoomSeg) {
          const P = zoomSeg.points.length;
          const zAnomMarks = [];
          const zAnomNodes = [];
          const zNodes = zoomSeg.points.map((p, pi) => {
            const scx = P === 1 ? (pLL + plotWL / 2) : (pLL + (pi / (P - 1)) * plotWL);
            const valActPlot = gapZoom ? Math.abs(p.valTheo - p.valAct) : p.valAct;
            const actY = baseYL - Math.min(1, valActPlot / maxSegLeft) * plotHL;
            const theoY = gapZoom ? baseYL : (baseYL - Math.min(1, p.valTheo / maxSegLeft) * plotHL);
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
          const segTheoArea = gapZoom ? "" : `<path d="${buildCurveAreaPath(theoPts, baseYL, effPTL, baseYL)}" fill="url(#${theoGradId})"/>`;
          const segGapArea = zoomSeg.wasteTotal > 0 ? `<path d="${buildDualGapAreaPath(actPts, theoPts, effPTL, baseYL)}" class="tl-gap-diff-area"/>` : "";
          const segTheoLine = `<path d="${buildCurveLinePath(theoPts, effPTL, baseYL)}" class="tl-theo-line"/>`;
          const segActLine = `<path d="${buildCurveLinePath(actPts, effPTL, baseYL)}" class="tl-spend-line is-theo-dash" stroke="${gapZoom ? "var(--danger)" : "var(--warn)"}"/>`;
          const endPt = actPts[actPts.length - 1];
          const endTheoPt = theoPts[theoPts.length - 1];
          leftPeakMarker = gapZoom
            ? `<circle cx="${endPt.x.toFixed(1)}" cy="${endPt.y.toFixed(1)}" r="3.2" fill="var(--danger)" stroke="var(--surface)" stroke-width="1.3"/>`
            : `<circle cx="${endTheoPt.x.toFixed(1)}" cy="${endTheoPt.y.toFixed(1)}" r="2.6" fill="var(--ok)" stroke="var(--surface)" stroke-width="1.2"/>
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
            <circle cx="0" cy="0" r="3.2" fill="${gapZoom ? "var(--danger)" : "var(--warn)"}" stroke="var(--surface)" stroke-width="1.3" class="tl-focus-dot" data-tl-seg-act="${zoomSeg.segIdx}"/>
            ${!gapZoom ? `<circle cx="0" cy="0" r="2.7" fill="var(--ok)" stroke="var(--surface)" stroke-width="1.1" class="tl-focus-dot" data-tl-seg-theo="${zoomSeg.segIdx}"/>` : ""}`;
          if (segList.length >= 2) {
            const rx0 = Math.max(pLR, curveNodes[zoomSeg.anchorK]?.rx ?? pLR);
            const rx1 = Math.min(W - pRR, curveNodes[zoomSeg.actEndK]?.rx ?? pLR);
            segRateSpotHtml = `<rect x="${rx0.toFixed(1)}" y="${pTR}" width="${Math.max(4, rx1 - rx0).toFixed(1)}" height="${plotHR}" rx="2" class="tl-seg-rate-spot"/>`;
          }
        } else {
          const theoArea = gapZoom ? "" : `<path d="${buildCurveAreaPath(theoCumPts, baseYL, effPTL, baseYL)}" fill="url(#${theoGradId})"/>`;
          const gapArea = hasWasteGap ? `<path d="${buildDualGapAreaPath(cumPts, theoCumPts, effPTL, baseYL)}" class="tl-gap-diff-area"/>` : "";
          const theoLine = `<path d="${buildCurveLinePath(theoCumPts, effPTL, baseYL)}" class="tl-theo-line"/>`;
          const actLine = `<path d="${buildCurveLinePath(cumPts, effPTL, baseYL)}" class="tl-spend-line is-theo-dash" stroke="${gapZoom ? "var(--danger)" : "var(--warn)"}"/>`;
          const endPt = cumPts[cumPts.length - 1];
          const endTheoPt = theoCumPts[theoCumPts.length - 1];
          leftPeakMarker = gapZoom
            ? `<circle cx="${endPt.x.toFixed(1)}" cy="${endPt.y.toFixed(1)}" r="3.2" fill="var(--danger)" stroke="var(--surface)" stroke-width="1.3"/>`
            : `<circle cx="${endTheoPt.x.toFixed(1)}" cy="${endTheoPt.y.toFixed(1)}" r="2.6" fill="var(--ok)" stroke="var(--surface)" stroke-width="1.2"/>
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
        ? (gapZoom
            ? `第${zoomSeg.segIdx + 1}段：${isCap ? "少用差值" : isQuota ? "多烧差值" : "浪费差值"}`
            : (isCap ? `第${zoomSeg.segIdx + 1}段：应有 vs 实际` : (isQuota ? `第${zoomSeg.segIdx + 1}段：实耗 vs 无损` : `第${zoomSeg.segIdx + 1}段：实际 vs 理论`)))
        : (isSegTheo
            ? (gapZoom
                ? (isCap ? "分段少用差值" : (isQuota ? "分段多烧差值" : "分段浪费差值"))
                : (isCap ? "分段用量：应有 vs 实际" : (isQuota ? "分段耗池：实耗 vs 无损" : "分段花费：实际 vs 理论")))
            : (gapZoom
                ? (isCap ? "累计少用差值" : (isQuota ? "累计多烧差值" : "累计浪费差值"))
                : (isCap ? "累计用量：应有 vs 实际" : (isQuota ? "累计耗池：实耗 vs 无损" : "累计花费：实际 vs 理论")))))
      : leftMode === "relay"
        ? (isMultiRelay ? (relayStyle === "lanes" ? "账号接力泳道" : "账号接力阶梯") : "累计用量")
        : (isCap ? "时段波峰" : (isQuota ? "时段耗池" : "时段波峰"));
    const rateTitle = isQuota
      ? (showWl ? "耗池速率与水位" : "耗池速率")
      : (showWl ? "速率与 5h 水位" : (isCap ? "产出速率" : "消耗速率"));
    const dispActRaw = isSingleSegZoom && zoomSeg && segList.length >= 2 ? zoomSeg.actTotal : (tl.summary?.total_spend || 0);
    const dispTheoRaw = isSingleSegZoom && zoomSeg && segList.length >= 2 ? zoomSeg.theoTotal : (tl.summary?.theo_total || 0);
    const dispWasteRaw = isSingleSegZoom && zoomSeg && segList.length >= 2 ? zoomSeg.wasteTotal : (tl.summary?.waste_total || 0);
    const totalDisp = fmtTlVal(dispActRaw, tl.metric, tl.token_unit);
    const theoTotalDisp = fmtTlVal(dispTheoRaw, tl.metric, tl.token_unit);
    const wasteDisp = fmtTlVal(dispWasteRaw, tl.metric, tl.token_unit);
    const showLegendWaste = Number(dispWasteRaw || 0) > (isQuota ? 1e-4 : 0);
    const avgDisp = fmtTlRate(avgRate, tl.metric, tl.token_unit);
    const theoAvgDisp = fmtTlRate(tl.summary?.theo_avg_rate_per_hour || 0, tl.metric, tl.token_unit);

    const theoBtnLbl = isCap ? "应有vs实际" : (isQuota ? "实耗vs无损" : "实际vs理论");
    const leftModeBtns = [
      ...(hasTheoSeries ? [["theo", theoBtnLbl]] : []),
      ["pulse", "时段波峰"],
      ...(canRelay ? [["relay", "账号接力"]] : [])
    ].map(([id, lbl]) => `<button type="button" class="${leftMode === id ? "active" : ""}" data-tl-lmode="${id}">${lbl}</button>`).join("");

    const relayStyleBtns = isMultiRelay
      ? `<span class="tl-mini-seg" data-seg-group="tl-rstyle" title="接力视图">
          <button type="button" class="${relayStyle === "stack" ? "active" : ""}" data-tl-rstyle="stack">阶梯</button>
          <button type="button" class="${relayStyle === "lanes" ? "active" : ""}" data-tl-rstyle="lanes">泳道</button>
        </span>`
      : "";

    const theoStyleBtns = leftMode === "theo" && hasTheoSeries
      ? `<span class="tl-mini-seg" data-seg-group="tl-tstyle">
          <button type="button" class="${theoStyle === "seg" ? "active" : ""}" data-tl-tstyle="seg">分段</button>
          <button type="button" class="${theoStyle === "cum" ? "active" : ""}" data-tl-tstyle="cum">累计</button>
        </span>
        <span class="tl-mini-seg" data-seg-group="tl-gzoom" title="差值放大把两线差距单独铺满 Y 轴；双线原图从 0 同轴对比">
          <button type="button" class="${gapZoom ? "active" : ""}" data-tl-gzoom="1">差值放大</button>
          <button type="button" class="${!gapZoom ? "active" : ""}" data-tl-gzoom="0">双线原图</button>
        </span>`
      : "";

    const relayCount = relayInfo.handoffs.length;
    const leftLegend = showTheoLeft
      ? (gapZoom
          ? `${theoStyleBtns}<span style="color:var(--ok)">┄ 基线 0</span><span style="color:var(--danger)">┄ ${isCap ? "少用 -" : isQuota ? "多烧 +" : "多花 +"}${esc(wasteDisp)}</span>`
          : (isCap
              ? `${theoStyleBtns}<span style="color:var(--ok)">┄ 应有 ${esc(theoTotalDisp)}</span><span style="color:var(--warn)">┄ 实际 ${esc(totalDisp)}</span>${showLegendWaste ? `<span style="color:var(--danger)">少 -${esc(wasteDisp)}</span>` : ""}`
              : (isQuota
                  ? `${theoStyleBtns}<span style="color:var(--warn)">┄ 实耗 ${esc(totalDisp)}</span><span style="color:var(--ok)">┄ 无损 ${esc(theoTotalDisp)}</span>${showLegendWaste ? `<span style="color:var(--danger)">多 +${esc(wasteDisp)}</span>` : ""}`
                  : `${theoStyleBtns}<span style="color:var(--warn)">┄ 实际 ${esc(totalDisp)}</span><span style="color:var(--ok)">┄ 理论 ${esc(theoTotalDisp)}</span>${showLegendWaste ? `<span style="color:var(--danger)">+${esc(wasteDisp)}</span>` : ""}`)))
      : isMultiRelay
        ? `${relayStyleBtns}<span>${relayCount ? `${relayCount}次交接 · ` : ""}总 ${esc(totalDisp)}</span>`
        : `<span style="color:var(--warn)">┄ 累计 ${esc(totalDisp)}</span>`;

    const rightToggle = (hasWlData && hasTheoSeries)
      ? `<span class="tl-mini-seg" data-seg-group="tl-rmode">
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
              <span class="tl-mini-seg" data-seg-group="tl-lmode">${leftModeBtns}</span>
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
                ? (isCap
                    ? `<span style="color:var(--ok)">┄ 应达 ${esc(theoAvgDisp)}</span><span style="color:var(--warn)">┄ 实均 ${esc(avgDisp)}</span>`
                    : (isQuota
                        ? `<span style="color:var(--warn)">┄ 实速 ${esc(avgDisp)}</span><span style="color:var(--ok)">┄ 无损 ${esc(theoAvgDisp)}</span>`
                        : `<span style="color:var(--warn)">┄ 均速 ${esc(avgDisp)}</span><span style="color:var(--ok)">┄ 理想 ${esc(theoAvgDisp)}</span>`))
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


  /** Build compact non-duplicate KPI header metadata and micro composition bar. */
  function buildTimelineKpiExtras(tl, sm, tt) {
    const empty = { kpi1Meta: "", kpi2Meta: "", kpi3Meta: "", kpi3Bar: "" };
    if ((tl?.metric !== "tokens" && tl?.metric !== "quota") || Number(tt?.calls || 0) <= 0) return empty;
    const isCap = isTlCapacityMode(tl);
    const inT = Math.max(0, Number(tt.input || 0));
    const wasteIn = Math.max(0, Number(tt.waste_tokens || 0));
    const theoIn = Math.max(0, Number(tt.theo_input ?? Math.max(0, inT - wasteIn)));
    const caT = Math.max(0, Number(tt.cache || 0));
    const outT = Math.max(0, Number(tt.output || 0));
    const totT = Math.max(0, Number(tt.total || (inT + caT + outT)));
    const usdV = Number(tt.usd || 0);
    const calls = Number(tt.calls || 0);

    const kpi1Parts = [usdV > 0 ? esc(fmtUsd(usdV)) : "", calls > 0 ? `${calls}次` : ""].filter(Boolean);
    const kpi1Meta = kpi1Parts.length ? `<span class="tl-kpi-meta">${kpi1Parts.join(" · ")}</span>` : "";

    const qPct = Number(sm.covered_quota_5h_pct || sm.quota_spent_5h_pct || 0);
    const totCycle = Number(sm.total_tokens_per_full_cycle || 0);
    const theoCycle = isCap ? Number(sm.theo_tokens_per_full_cycle || 0) : 0;
    const usdCycle = Number(sm.usd_per_full_cycle || 0);
    const callsCycle = Number(sm.calls_per_full_cycle || 0);
    const famCnt = Number(sm.scope_family_count || 0);

    let kpi2Text = "";
    if (qPct >= 3 && tl.metric === "tokens") {
      const cyclePart = totCycle > 0 ? ` · 单轮${esc(fmtTokens(totCycle))}` : "";
      const cycleTip = totCycle > 0
        ? `实耗 5h池 ${Math.round(qPct)}% · 单轮 ${fmtTokens(totCycle)}${theoCycle > totCycle ? ` / 应有 ${fmtTokens(theoCycle)}` : ""}${usdCycle > 0 ? ` · ${fmtUsd(usdCycle)}` : ""}${callsCycle > 0 ? ` · ${Math.round(callsCycle)}次` : ""}`
        : `实耗 5h池 ${Math.round(qPct)}%`;
      kpi2Text = `<span class="tl-kpi-meta" data-tip="${esc(cycleTip)}"><strong>5h池 ${Math.round(qPct)}%</strong>${cyclePart}</span>`;
    } else if (calls > 0) {
      kpi2Text = `<span class="tl-kpi-meta">均 ${esc(fmtTokens(Math.round(totT / Math.max(1, calls))))}/次</span>`;
    }
    const famBadge = (tl.scope !== "all" && famCnt === 1)
      ? `<span class="tl-fam-badge is-warn" data-tip="该账号服务端仅下发 1 个模型家族 (Gemini 4 Hydrogen)，单轮 5h 额度池容量通常明显低于多家族账号">仅1家族</span>`
      : "";
    const kpi2Meta = (kpi2Text || famBadge) ? `<span class="tl-kpi-meta-group">${kpi2Text}${famBadge}</span>` : "";

    const kpi3Tip = `健康In ${fmtTokens(theoIn)} · 掉缓存 +${fmtTokens(wasteIn)} · Cache ${fmtTokens(caT)} · Out ${fmtTokens(outT)}`;
    const kpi3Meta = (wasteIn > 0 || outT > 0)
      ? `<span class="tl-kpi-meta" data-tip="${esc(kpi3Tip)}">${wasteIn > 0 ? `<span style="color:var(--danger)">漏+${esc(fmtTokens(wasteIn))}</span> · ` : ""}Out ${esc(fmtTokens(outT))}</span>`
      : "";
    const kpi3Bar = totT > 0
      ? `<div class="tl-kpi-bar" title="${esc(kpi3Tip)}">${renderFourSegBar({ input: inT, theo_input: theoIn, output: outT, cache: caT, waste_tokens: wasteIn })}</div>`
      : "";

    return { kpi1Meta, kpi2Meta, kpi3Meta, kpi3Bar };
  }

  function renderTimelineSection(snap, sorted, now, pmap) {
    if (!sorted.length) return "";
    if (!S.timelineOpen) {
      const cachedSm = S.timelineData?.summary;
      const miniKpis = cachedSm && cachedSm.total_spend > 0
        ? `<span class="tl-collapsed-kpis"><span>${esc(fmtTlVal(cachedSm.total_spend, S.timelineData.metric, S.timelineData.token_unit))}</span>${cachedSm.cache_hit_pct ? `<span>· 命中 ${Number(cachedSm.cache_hit_pct).toFixed(0)}%</span>` : ""}${cachedSm.miss_events ? `<span style="color:var(--warn)">· ${cachedSm.miss_events} 异常</span>` : ""}</span>`
        : `<span class="tl-sub">实际 vs 满缓存应有 · 差值放大对照</span>`;
      return `
        <section class="tl-card is-collapsed" id="tl-panel">
          <div class="tl-head">
            <div class="tl-head-left">
              <span class="tl-title-ico">${ico("chart", 15)}</span>
              <span class="mx-title">消耗与速率时间线</span>
              ${miniKpis}
            </div>
            <div class="tl-head-right">
              <button type="button" class="tl-toggle-btn" id="btn-tl-toggle" aria-expanded="false">展开时间线 ${ico("chevDown", 12)}</button>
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
    const curKindKey = S.timelineMetric === "quota" ? "quota" : `tokens:${S.timelineTokenUnit}`;
    const showDayToggle = tlDayToggleAllowed();
    const isDayOn = S.timelineGranularity === "day";
    const dayToggleHtml = showDayToggle
      ? `<button type="button" class="tl-seg-day ${isDayOn ? "active" : ""}" data-tl-day="1" title="按自然日聚合柱点">按天</button>`
      : "";

    let bodyHtml = "";
    if (S.timelineErr) {
      bodyHtml = `<div class="tl-empty" style="color:var(--danger)">加载失败：${esc(maskText(S.timelineErr, pmap))}</div>`;
    } else if (!tl) {
      bodyHtml = `<div class="tl-empty">正在聚合时间线数据…</div>`;
    } else {
      const tt = sm.token_totals || {};
      const isCap = isTlCapacityMode(tl);
      const isQuota = tl.metric === "quota";
      const hasTheo = hasTlTheoSeries(tl);
      const hasWaste = hasTheo && Number(sm.waste_total || 0) > (isQuota ? 1e-4 : 0);
      const kpi1Lbl = isQuota
        ? "5h 实耗"
        : (isCap
            ? "实际总量"
            : (tl.token_unit === "usd" ? "等效花销" : "新增 (In+Out)"));
      const totalSub = isCap
        ? (hasWaste
            ? `<span class="kpi-theo">应有 ${esc(fmtTlVal(sm.theo_total || 0, tl.metric, tl.token_unit))}</span> · <span class="kpi-waste">少 -${esc(fmtTlVal(sm.waste_total, tl.metric, tl.token_unit))} (${Number(sm.waste_pct || 0).toFixed(0)}%)</span>`
            : `<span class="kpi-theo">无损</span> · Cache ${esc(fmtTokens(tt.cache || 0))} · Out ${esc(fmtTokens(tt.output || 0))}`)
        : (isQuota
            ? (hasWaste
                ? `<span class="kpi-theo">无损 ${esc(fmtTlVal(sm.theo_total || 0, tl.metric, tl.token_unit))}</span> · <span class="kpi-waste">多耗 +${esc(fmtTlVal(sm.waste_total, tl.metric, tl.token_unit))} (${Number(sm.waste_pct || 0).toFixed(0)}%)</span>`
                : `约 ${(Number(sm.total_spend || 0) / 100).toFixed(2)} 轮 5h池`)
            : (hasWaste
                ? `<span class="kpi-theo">理论 ${esc(fmtTlVal(sm.theo_total || 0, tl.metric, tl.token_unit))}</span> · <span class="kpi-waste">多花 +${esc(fmtTlVal(sm.waste_total, tl.metric, tl.token_unit))} (${Number(sm.waste_pct || 0).toFixed(0)}%)</span>`
                : `In ${esc(fmtTokens(tt.input || 0))} · Cache ${esc(fmtTokens(tt.cache || 0))} · Out ${esc(fmtTokens(tt.output || 0))}`));

      const kpi2Lbl = isCap ? "产出速率" : "平均速率";
      const avgSub = hasWaste && Number(sm.theo_avg_rate_per_hour || 0) > 0
        ? (isCap
            ? `应达 ${fmtTlRate(sm.theo_avg_rate_per_hour, tl.metric, tl.token_unit)} · 峰 ${fmtTlRate(sm.peak_rate_per_hour || 0, tl.metric, tl.token_unit)}`
            : (isQuota
                ? `无损 ${fmtTlRate(sm.theo_avg_rate_per_hour, tl.metric, tl.token_unit)} · 峰 ${fmtTlRate(sm.peak_rate_per_hour || 0, tl.metric, tl.token_unit)}`
                : `理想 ${fmtTlRate(sm.theo_avg_rate_per_hour, tl.metric, tl.token_unit)} · 峰 ${fmtTlRate(sm.peak_rate_per_hour || 0, tl.metric, tl.token_unit)}`))
        : `峰 ${fmtTlRate(sm.peak_rate_per_hour || 0, tl.metric, tl.token_unit)} · ${fmtTlRatePerMin(sm.avg_rate_per_hour || 0, tl.metric, tl.token_unit)}`;

      const activeDurStr = fmtDurationSec(sm.active_duration_sec || 0);
      let kpi3Lbl = isCap ? "兑现与命中" : "缓存命中";
      let kpi3Val = Number(sm.cache_hit_pct || 0) > 0 ? `Cache ${Number(sm.cache_hit_pct).toFixed(1)}%` : `${tt.calls || 0} 次调用`;
      let kpi3Sub = isCap
        ? (hasWaste
            ? `兑现 ${Number(sm.realization_pct ?? 100).toFixed(1)}% · 异常 ${sm.miss_events || 0}次`
            : (Number(sm.tokens_per_full_cycle || 0) > 0
                ? `单轮约 ${fmtTlVal(sm.tokens_per_full_cycle, tl.metric, tl.token_unit)}`
                : `活跃 ${activeDurStr} · ${tt.calls || 0}次`))
        : (Number(sm.miss_events || 0) > 0
            ? `应达 ${Number(sm.theo_cache_hit_pct || 0).toFixed(1)}% · 异常 ${sm.miss_events}次`
            : (Number(sm.tokens_per_full_cycle || 0) > 0
                ? `单轮约 ${fmtTlVal(sm.tokens_per_full_cycle, tl.metric, tl.token_unit)}`
                : `活跃 ${activeDurStr} · 均 ${fmtTokens(sm.avg_tokens_per_call || 0)}/次`));
      if (isQuota) {
        if (Number(sm.cache_hit_pct || 0) > 0) {
          kpi3Lbl = "命中与峰值";
          kpi3Val = `Cache ${Number(sm.cache_hit_pct).toFixed(1)}%`;
          kpi3Sub = hasWaste
            ? `理论 ${Number(sm.theo_cache_hit_pct || 0).toFixed(1)}% · 峰 ${fmtTlRate(sm.peak_rate_per_hour || 0, tl.metric, tl.token_unit)}`
            : `峰 ${fmtTlRate(sm.peak_rate_per_hour || 0, tl.metric, tl.token_unit)} · 接力 ${sm.account_handoffs || 0}次`;
        } else {
          kpi3Lbl = "活跃与峰值";
          kpi3Val = fmtTlRate(sm.peak_rate_per_hour || 0, tl.metric, tl.token_unit);
          kpi3Sub = `活跃 ${activeDurStr} · 接力 ${sm.account_handoffs || 0}次`;
        }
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
          const extraTip = Number(sh.calls || 0) > 0
            ? ` · 含缓 ${fmtTokens(sh.total_tokens || 0)} · ${fmtUsd(sh.usd || 0)}${Number(sh.quota_spent_5h_pct || 0) >= 3 ? ` · 耗5h池${Math.round(sh.quota_spent_5h_pct)}%` : ""}`
            : "";
          return `<div class="tl-share-seg" ${sid ? `data-relay-acct="${esc(sid)}"` : ""} style="width:${Math.max(0.5, sh.pct)}%;background:${col}" data-tip="${esc(lbl + " · " + fmtTlVal(sh.value, tl.metric, tl.token_unit) + " (" + sh.pct + "%)" + extraTip)}"></div>`;
        }).join("");

        const chips = shares.map((sh) => {
          const m = metaByKey.get(sh.key);
          const col = m ? m.color : tlColorVar(sh.color_idx, sh.is_unattributed);
          const lbl = m ? m.name : pubName(sh.email, sh.display_name, pmap);
          const sid = m ? m.spotId : (sh.is_unattributed ? "un" : "");
          const aIdx = m ? m.acctIdx : -1;
          const clickable = !sh.is_unattributed && aIdx >= 0;
          const hasRich = tl.metric === "tokens" && Number(sh.calls || 0) > 0;
          const chipExtra = hasRich
            ? (tl.token_unit === "fresh" && Number(sh.total_tokens || 0) > 0
                ? ` · 含缓${fmtTokens(sh.total_tokens)} · ${fmtUsd(sh.usd || 0)}`
                : (tl.token_unit !== "usd" && Number(sh.usd || 0) > 0 ? ` · ${fmtUsd(sh.usd)}` : ""))
            : "";
          const famChip = !sh.is_unattributed && Number(sh.family_count || 0) === 1
            ? `<span class="tl-share-fam">1家族</span>`
            : "";
          const chipTip = hasRich
            ? `${lbl} · 新增 ${fmtTokens(sh.fresh_tokens || 0)} · 含缓存 ${fmtTokens(sh.total_tokens || 0)} · 等效 ${fmtUsd(sh.usd || 0)} · Cache ${Number(sh.cache_hit_pct || 0).toFixed(1)}%${Number(sh.quota_spent_5h_pct || 0) >= 3 ? ` · 已耗5h池 ${Math.round(sh.quota_spent_5h_pct)}%` : ""}${Number(sh.family_count || 0) > 0 ? ` · ${sh.family_count}模型家族` : ""}`
            : "";
          const innerChip = `
            <span class="tl-scope-dot" style="background:${col}"></span>
            <span class="tl-share-chip-name">${esc(lbl)}</span>
            <span>${sh.pct}%</span>
            ${chipExtra ? `<span class="tl-share-meta">${esc(chipExtra)}</span>` : ""}
            ${famChip}`;
          return clickable
            ? `<button type="button" class="tl-share-chip" ${sid ? `data-relay-acct="${esc(sid)}"` : ""} data-tl-scope-idx="${aIdx}"${chipTip ? ` data-tip="${esc(chipTip)}"` : ""}>${innerChip}</button>`
            : `<span class="tl-share-chip" style="cursor:default;opacity:0.85" ${sid ? `data-relay-acct="${esc(sid)}"` : ""}${chipTip ? ` data-tip="${esc(chipTip)}"` : ""}>${innerChip}</span>`;
        }).join("");

        sharesHtml = `
          <div class="tl-shares">
            <div class="tl-share-bar">${segs}</div>
            <div class="tl-share-legend">${chips}</div>
          </div>`;
      }

      const kpiExtras = buildTimelineKpiExtras(tl, sm, tt);
      const chartsHtml = renderTimelineCharts(tl, pmap);
      const hasHoverActive = Number.isInteger(S.timelineHoverIdx) && S.timelineHoverIdx >= 0 && Boolean((tl.buckets || [])[S.timelineHoverIdx]);
      bodyHtml = `
        <div class="tl-kpis${tl.metric === "tokens" ? " is-3" : ""}">
          <div class="tl-kpi">
            <div class="tl-kpi-hd">
              <span class="tl-kpi-lbl">${esc(kpi1Lbl)}</span>
              ${kpiExtras.kpi1Meta}
            </div>
            <span class="tl-kpi-val">${esc(fmtTlVal(sm.total_spend || 0, tl.metric, tl.token_unit))}</span>
            <span class="tl-kpi-sub">${totalSub}</span>
          </div>
          <div class="tl-kpi">
            <div class="tl-kpi-hd">
              <span class="tl-kpi-lbl">${esc(kpi2Lbl)}</span>
              ${kpiExtras.kpi2Meta}
            </div>
            <span class="tl-kpi-val">${esc(fmtTlRate(sm.avg_rate_per_hour || 0, tl.metric, tl.token_unit))}</span>
            <span class="tl-kpi-sub">${esc(avgSub)}</span>
          </div>
          <div class="tl-kpi${kpiExtras.kpi3Bar ? " has-bar" : ""}">
            <div class="tl-kpi-hd">
              <span class="tl-kpi-lbl">${esc(kpi3Lbl)}</span>
              ${kpiExtras.kpi3Meta}
            </div>
            <span class="tl-kpi-val"${Number(sm.cache_hit_pct || 0) > 0 && kpi3Val.startsWith("Cache ") ? ` data-num-key="tl-cache" data-num-val="${Number(sm.cache_hit_pct).toFixed(1)}" data-num-fmt="pct1"` : ""}>${esc(kpi3Val)}</span>
            <span class="tl-kpi-sub">${esc(kpi3Sub)}</span>
            ${kpiExtras.kpi3Bar}
          </div>
          ${kpi4Html}
        </div>
        ${sharesHtml}
        <div class="tl-charts-stage">
          <div class="tl-hover-bar ${hasHoverActive ? "is-active" : ""}" id="tl-hover-readout">${renderHoverReadoutHtml(tl, S.timelineHoverIdx, pmap)}</div>
          ${chartsHtml}
        </div>`;
    }

    const rangeSegHtml = `
      <div class="seg tl-time-seg" data-seg-group="tl-range" data-seg-item="[data-tl-range]" title="时间范围与聚合粒度">
        ${["1h", "6h", "24h", "7d", "14d", "30d"].map((rk) => (
          `<button type="button" class="${S.timelineRange === rk ? "active" : ""}" data-tl-range="${rk}">${rk}</button>`
        )).join("")}
        ${dayToggleHtml ? `<span class="tl-seg-sep" aria-hidden="true"></span>${dayToggleHtml}` : ""}
      </div>`;

    const kindSelectHtml = `
      <select class="qm-select tl-kind-sel" id="tl-kind-select" data-tl-kind-select="1" title="切换统计指标" aria-label="统计指标">
        ${[
          ["tokens:total", "总Token (含缓存)"],
          ["tokens:fresh", "新增 Token (In+Out)"],
          ["tokens:usd", "等效花费 ($)"],
          ["quota", "5h 额度消耗 (%)"]
        ].map(([id, lbl]) => (
          `<option value="${id}" ${curKindKey === id ? "selected" : ""}>${lbl}</option>`
        )).join("")}
      </select>`;

    return `
      <section class="tl-card" id="tl-panel">
        <div class="tl-head">
          <div class="tl-head-left">
            <span class="tl-title-ico">${ico("chart", 15)}</span>
            <span class="mx-title">消耗与缓存诊断</span>
            ${kindSelectHtml}
          </div>
          <div class="tl-head-right">
            ${rangeSegHtml}
            <button type="button" class="tl-toggle-btn" id="btn-tl-toggle" aria-expanded="true">收起 ${ico("chevUp", 12)}</button>
          </div>
        </div>
        <div class="tl-drawer-body">
          <div class="tl-controls">
            <div class="tl-scope-row" data-seg-group="tl-scope">${scopePills}</div>
          </div>
          ${bodyHtml}
        </div>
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
        el.setAttribute("stroke", S.tlGapZoom && S.tlLeftMode === "theo" ? "var(--danger)" : "var(--warn)");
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
    S.timelinePinnedIdx = -1;
    S.tlSelectedAnomalyIdx = -1;
    S.tlSelectedAnomalyKey = "";
    S.tlAnomalyShowAll = false;
  }

  function updateTimelineHover(idx, fromClick = false) {
    if (fromClick) {
      S.timelinePinnedIdx = idx;
    } else if (S.timelinePinnedIdx >= 0 && idx < 0) {
      // Keep click-locked readout visible until user clicks again or picks another point
      idx = S.timelinePinnedIdx;
    }
    if (S.timelineHoverIdx === idx) return;
    S.timelineHoverIdx = idx;
    syncTimelineHoverDom(idx);
    const readout = document.getElementById("tl-hover-readout");
    if (!readout || !S.timelineData) return;
    const pmap = buildPrivacyMap(S.snap);
    const active = Number.isInteger(idx) && idx >= 0 && Boolean((S.timelineData.buckets || [])[idx]);
    readout.classList.toggle("is-active", active);
    readout.innerHTML = renderHoverReadoutHtml(S.timelineData, idx, pmap);
  }

  function anyModalOpen() {
    return Boolean(S.aliasModalEmail || S.updateModalOpen || S.resetModalOpen);
  }

  function fmtResetStateBadge(state) {
    if (state === "verified_reset") return { cls: "ok", text: "已实测命中" };
    if (state === "propagated_pending") return { cls: "est", text: "已扩散·待校准" };
    if (state === "needs_propagation") return { cls: "warn", text: "待扩散同步" };
    return { cls: "", text: "待确认" };
  }

  function renderResetModalHtml(pmap) {
    const data = S.resetData || {};
    const off = data.official || {};
    const lead = off.lead || { handle: "_mohansolo", name: "Varun Mohan", role: "Google DeepMind / Antigravity 负责人", url: "https://x.com/_mohansolo" };
    const resets = off.resets || [];
    const sourcesList = off.sources || [];
    const srcSummary = off.sources_summary || {};
    const selected = data.selected_reset || resets.find((r) => r.id === S.resetSelectedId) || off.latest || null;
    const probe = data.live_probe || null;
    const audit = data.audit || {};
    const counts = audit.counts || {};
    const rows = audit.accounts || [];
    const needCount = Number(counts.needs_propagation || 0);
    const revertCount = Number(audit.revertible_count || 0);
    const leadUrl = SAFE_ABS_URL_RE.test(String(lead.url || "")) ? lead.url : "https://x.com/_mohansolo";
    const postUrl = SAFE_ABS_URL_RE.test(String(selected?.source_url || "")) ? selected.source_url : leadUrl;
    const selAuthor = String(selected?.author || lead.handle || "_mohansolo").replace(/^@/, "");

    let statusPill = `<span class="rst-pill">${S.resetLoading ? "正在并发拉取多源动态…" : "等待调研"}</span>`;
    if (selected) {
      const elapsedH = Math.max(0, (Date.now() - Number(selected.announced_ms || 0)) / 3600000);
      const cls = elapsedH < 24 ? "ok" : "";
      statusPill = `<span class="rst-pill ${cls}">${esc(off.status_code || "MONITORING")} · 距今 ${elapsedH < 1 ? `${Math.max(1, Math.round(elapsedH * 60))}m` : `${elapsedH.toFixed(1)}h`}</span>`;
    }

    const statsParts = [];
    if (srcSummary.total) statsParts.push(`多源 ${srcSummary.ok ?? 0}/${srcSummary.total}`);
    if (off.last_interval_days != null) statsParts.push(`距前次 ${off.last_interval_days}d`);
    if (off.avg_interval_days != null) statsParts.push(`均值 ${off.avg_interval_days}d`);
    if (off.median_interval_days != null) statsParts.push(`中位 ${off.median_interval_days}d`);
    if (off.total_resets) statsParts.push(`历史 ${off.total_resets} 次`);
    if (off.drop_likelihood_pct != null) statsParts.push(`再 Reset 概率 ${off.drop_likelihood_pct}%`);
    if (off.from_cache) statsParts.push(off.stale ? "离线缓存" : "缓存命中");

    const sourcesHtml = sourcesList.length
      ? `<div class="rst-sources-row">${sourcesList.map((src) => {
          const ok = Boolean(src.ok);
          const lat = src.latency_ms > 0 ? ` ${src.latency_ms}ms` : "";
          const cnt = ok ? `${src.count || 0}条` : "异常";
          const tip = ok
            ? `${src.name}（${src.count || 0} 条，耗时 ${src.latency_ms || 0}ms）· ${src.url || ""}`
            : `${src.name} 不可用：${src.error || "未知错误"}`;
          return `<span class="rst-src-pill ${ok ? "ok" : "err"}" title="${esc(tip)}"><span class="rst-src-dot"></span>${esc(src.name)} · ${esc(cnt)}${esc(ok ? lat : "")}</span>`;
        }).join("")}</div>`
      : "";

    const selSources = Array.isArray(selected?.sources) ? selected.sources : [];
    const quoteHtml = selected
      ? `
        <div class="rst-quote">
          ${selected.text_zh ? `<div class="rst-quote-zh">${esc(selected.text_zh)}</div>` : ""}
          ${selected.text ? `<div class="rst-quote-en">${esc(selected.text)}</div>` : ""}
          <div class="rst-chips">
            ${(selected.models || []).map((m) => `<span class="daily-mod-chip">${esc(m)}</span>`).join("")}
            ${selected.preserves_weekly_clock ? `<span class="daily-mod-chip">保留原周刷时间</span>` : ""}
            ${selSources.length ? `<span class="daily-mod-chip">${selSources.length} 源交叉确认</span>` : ""}
            ${selected.likes ? `<span class="daily-mod-chip">❤ ${esc(selected.likes)}</span>` : ""}
            ${selected.views ? `<span class="daily-mod-chip">👁 ${esc(Math.round(selected.views / 10000))}w</span>` : ""}
          </div>
        </div>
        <div class="rst-meta-row">
          <span>@${esc(selAuthor)} 发布：${esc(fmtDateTime(selected.announced_ms))} · 本地推断生效起点：${esc(audit.effective_ms ? fmtDateTime(audit.effective_ms) : fmtDateTime(selected.announced_ms))}</span>
          <a href="#" class="upd-md-link" data-upd-link="${esc(postUrl)}">在 X 查看原帖 ↗</a>
        </div>`
      : `<div class="rst-quote"><div class="rst-quote-en">${S.resetLoading ? "正在并发从 antigravity-resets / RadarUltra / geminireset / antigravityreset.online 加载最新公告…" : esc(off.error || "暂未获取到官方 Reset 公告")}</div></div>`;

    let probeHtml = "";
    if (probe && probe.connected) {
      const pName = pubName(probe.email, String(probe.email || "").split("@")[0], pmap);
      const isAgyCli = probe.source === "agy_cli";
      const bankedCnt = (probe.banked_resets || []).length;
      const lagDiff = (probe.status_5h != null && probe.realtime_5h != null)
        ? `${((probe.status_5h - probe.realtime_5h) * 100 >= 0 ? "+" : "")}${((probe.status_5h - probe.realtime_5h) * 100).toFixed(1)}%`
        : "—";
      const wkResetStr = probe.weekly_reset_ms ? fmtDateTime(probe.weekly_reset_ms) : "—";
      probeHtml = isAgyCli
        ? `
        <div class="rst-probe-grid is-two">
          <div class="rst-probe-cell" title="通过官方 agy usage --json 实时查询当前账号 Gemini 配额与周刷新时间">
            <span class="rst-probe-k">官方 CLI 实时额度 · ${esc(pName)}</span>
            <span class="rst-probe-v">${probe.realtime_5h != null ? fmtPct(probe.realtime_5h) : "—"} / 1w ${probe.realtime_wk != null ? fmtPct(probe.realtime_wk) : "—"}</span>
            <span class="rst-probe-s" title="5h 刷新 ${probe.realtime_reset_ms ? esc(fmtDateTime(probe.realtime_reset_ms)) : "—"} · 1w 刷新 ${esc(wkResetStr)}">5h ${probe.realtime_reset_ms ? fmtTime(probe.realtime_reset_ms) : "—"} · 1w ${probe.weekly_reset_ms ? fmtDateShort(probe.weekly_reset_ms) : "—"}</span>
          </div>
          <div class="rst-probe-cell" title="基于官方命令行实测结果自动对齐历史 Reset 公告">
            <span class="rst-probe-k">合规模式</span>
            <span class="rst-probe-v">100% 官方 CLI</span>
            <span class="rst-probe-s">数据源 agy usage --json · 零私有接口</span>
          </div>
        </div>`
        : `
        <div class="rst-probe-grid">
          <div class="rst-probe-cell" title="实时配额实测快照">
            <span class="rst-probe-k">实时实测 · ${esc(pName)}</span>
            <span class="rst-probe-v">${probe.realtime_5h != null ? fmtPct(probe.realtime_5h) : "—"} / 1w ${probe.realtime_wk != null ? fmtPct(probe.realtime_wk) : "—"}</span>
            <span class="rst-probe-s">5h 刷新 ${probe.realtime_reset_ms ? fmtTime(probe.realtime_reset_ms) : "—"}</span>
          </div>
          <div class="rst-probe-cell" title="实时快照与历史状态偏差对照">
            <span class="rst-probe-k">实时偏差对照</span>
            <span class="rst-probe-v">${probe.status_5h != null ? fmtPct(probe.status_5h) : "—"} (${lagDiff})</span>
            <span class="rst-probe-s">参考余量 ${probe.cached_5h != null ? fmtPct(probe.cached_5h) : "—"}</span>
          </div>
          <div class="rst-probe-cell" title="服务端重置状态">
            <span class="rst-probe-k">Reset 状态</span>
            <span class="rst-probe-v">${bankedCnt} 个重置记录</span>
            <span class="rst-probe-s">${bankedCnt ? "检测到可查 Reset" : "当前由服务端直刷"}</span>
          </div>
        </div>`;
    } else if (probe && probe.error) {
      probeHtml = `<div class="banner is-warn">${ico("alert", 13)}<span>官方 agy CLI 探测跳过：${esc(maskText(probe.error, pmap))}</span></div>`;
    }

    const acctRowsHtml = rows.length
      ? rows.map((r) => {
          const name = pubName(r.email, r.display_name, pmap);
          const badge = fmtResetStateBadge(r.correlation_state);
          const rowCls = r.correlation_state === "needs_propagation" ? "is-need" : r.correlation_state === "propagated_pending" ? "is-est" : "";
          const q5 = r.frac_5h != null ? fmtPct(r.frac_5h) : "—";
          const q1 = r.frac_1w != null ? fmtPct(r.frac_1w) : "—";
          const sbTag = r.split_brain ? `<span class="daily-mod-chip" title="本次 Reset 期间捕获到 ${r.split_brain.cycles} 轮双轨 resetTime 震荡，已由清洗器收敛">双轨 ${r.split_brain.cycles} 轮</span>` : "";
          const hitTag = r.observed_hit?.hit_ms ? `<span class="daily-mod-chip">命中 ${fmtTime(r.observed_hit.hit_ms)}</span>` : "";
          const rKey = acctDomKey(r.email);
          const rowActHtml = r.correlation_state === "needs_propagation"
            ? `<button type="button" class="btn sm" data-reset-prop-one="${esc(rKey)}">仅扩散</button>`
            : r.correlation_state === "propagated_pending"
              ? `<button type="button" class="btn sm" data-reset-rev-one="${esc(rKey)}">撤销</button>`
              : "";
          return `
            <div class="rst-acct-row ${rowCls}">
              <div class="rst-acct-top">
                <div class="rst-lead-who">
                  <span class="rst-acct-name">${esc(name)}</span>
                  ${r.is_current ? '<span class="chip-sm live">当前在线</span>' : `<span class="chip-sm">${fmtAgo(r.last_seen_ms)}</span>`}
                  <span class="chip-sm">5h ${q5} · 1w ${q1}${r.weekly_estimated ? "(推算)" : ""}</span>
                </div>
                <div class="rst-acct-actions">
                  ${rowActHtml}
                  <span class="rst-pill ${badge.cls}">${badge.text}</span>
                </div>
              </div>
              <div class="rst-acct-sub">
                <span>${esc(maskText(r.reason, pmap))}</span>
                <div class="rst-chips">${hitTag}${sbTag}</div>
              </div>
            </div>`;
        }).join("")
      : '<div class="tl-empty">暂无已追踪账号</div>';

    const histHtml = resets.length
      ? resets.map((r) => {
          const isSel = selected && r.id === selected.id;
          const rSrcCnt = Array.isArray(r.sources) ? r.sources.length : 0;
          return `
            <button type="button" class="rst-hist-item ${isSel ? "is-selected" : ""}" data-reset-pick="${esc(r.id)}">
              <div class="rst-hist-top">
                <strong>${esc(fmtDateTime(r.announced_ms))}</strong>
                <div class="rst-chips">
                  ${r.delta_days_from_prev != null ? `<span class="daily-mod-chip">+${r.delta_days_from_prev}d</span>` : ""}
                  ${rSrcCnt > 1 ? `<span class="daily-mod-chip">${rSrcCnt}源</span>` : ""}
                  ${(r.models || []).slice(0, 3).map((m) => `<span class="daily-mod-chip">${esc(m)}</span>`).join("")}
                </div>
              </div>
              <div class="rst-hist-txt">${esc(r.text_zh || r.text)}</div>
            </button>`;
        }).join("")
      : "";

    const errBanner = S.resetErr || off.warning;

    return `
      <div class="modal-backdrop" id="modal-backdrop">
        <div class="modal-dialog rst-dialog" role="dialog" aria-modal="true" aria-label="多源官方 Reset 调研与全账号扩散">
          <div class="modal-head">
            <span class="modal-title">Reset 调研 · 多源官方追踪与全账号扩散</span>
            <button type="button" class="ico-act" style="opacity:1" id="btn-modal-close" aria-label="关闭弹窗">✕</button>
          </div>
          <div class="rst-lead-card">
            <div class="rst-lead-head">
              <div class="rst-lead-who">
                <span class="rst-lead-name">${esc(lead.name)}</span>
                <a href="#" class="rst-handle" data-upd-link="${esc(leadUrl)}">@${esc(lead.handle)}</a>
                <span class="chip-sm">${esc(lead.role)}</span>
              </div>
              ${statusPill}
            </div>
            ${sourcesHtml}
            ${quoteHtml}
            ${statsParts.length ? `<div class="rst-meta-row"><span>${esc(statsParts.join(" · "))}</span></div>` : ""}
          </div>
          ${probeHtml}
          ${S.resetNotice ? `<div class="upd-notice">${esc(maskText(S.resetNotice, pmap))}</div>` : ""}
          ${errBanner ? `<div class="banner is-warn">${ico("alert", 13)}<span>${esc(maskText(errBanner, pmap))}</span></div>` : ""}
          <div class="rst-sec-hd">
            <span>全账号 Reset 对照 (${rows.length})</span>
            <div class="rst-chips">
              <span class="rst-pill ok">实测 ${counts.verified_reset || 0}</span>
              <span class="rst-pill est">推算 ${counts.propagated_pending || 0}</span>
              <span class="rst-pill warn">待扩散 ${needCount}</span>
            </div>
          </div>
          <div class="rst-acct-list">${acctRowsHtml}</div>
          ${histHtml ? `<div class="rst-sec-hd"><span>多源归档历史全局 Reset 记录 (${resets.length})</span></div><div class="rst-hist-list">${histHtml}</div>` : ""}
          <div class="modal-actions">
            ${revertCount > 0 ? `<button type="button" class="btn sm" id="btn-reset-revert" ${S.resetPropagating || S.resetLoading ? "disabled" : ""}>撤销推算 (${revertCount})</button>` : ""}
            <button type="button" class="btn sm ${S.resetLoading ? "spinning" : ""}" id="btn-reset-refresh" ${S.resetLoading || S.resetPropagating ? "disabled" : ""}>${ico("refresh", 12)}<span>${S.resetLoading ? "调研中…" : "重新调研"}</span></button>
            <button type="button" class="btn sm accent-cta" id="btn-reset-propagate" ${!selected || needCount === 0 || S.resetPropagating || S.resetLoading ? "disabled" : ""}>${ico("radar", 12)}<span>${S.resetPropagating ? "扩散中…" : needCount > 0 ? `扩散到所有账号 (${needCount})` : "全部账号已同步"}</span></button>
          </div>
        </div>
      </div>`;
  }

  function updateInstallCmd(info) {
    const isWin = /win/i.test(String(navigator?.platform || navigator?.userAgent || ""));
    const cmds = info?.commands || {};
    if (isWin && cmds.windows) return cmds.windows;
    if (!isWin && cmds.unix) return cmds.unix;
    return cmds.windows || cmds.agy || `irm ${DEFAULT_REPO_URL.replace("https://github.com/", "https://raw.githubusercontent.com/")}/main/scripts/install.ps1 | iex`;
  }

  function agyInstallCmd(agyInfo) {
    const isWin = /win/i.test(String(navigator?.platform || navigator?.userAgent || ""));
    const cmds = agyInfo?.commands || {};
    if (agyInfo?.installed) return cmds.update || "agy update";
    if (isWin && cmds.windows) return cmds.windows;
    if (!isWin && cmds.unix) return cmds.unix;
    return cmds.update || "agy update";
  }

  function fmtBytesSize(bytes) {
    const b = Number(bytes) || 0;
    if (b >= 1024 * 1024 * 1024) return `${(b / (1024 * 1024 * 1024)).toFixed(2)} GB`;
    if (b >= 1024 * 1024) return `${(b / (1024 * 1024)).toFixed(1)} MB`;
    if (b >= 1024) return `${Math.round(b / 1024)} KB`;
    return `${Math.max(0, Math.round(b))} B`;
  }

  function fmtTransferSpeed(bps) {
    const v = Number(bps) || 0;
    if (v <= 0) return "";
    if (v >= 1024 * 1024) return `${(v / (1024 * 1024)).toFixed(1)} MB/s`;
    if (v >= 1024) return `${Math.round(v / 1024)} KB/s`;
    return `${Math.round(v)} B/s`;
  }

  function agyApplyBtnText(agyInfo, isBanner) {
    const prog = S.agyUpdateProgress;
    const isInstall = agyInfo?.installed === false;
    if (S.agyUpdateApplying) {
      const ph = prog?.phase || "";
      const pct = Number(prog?.pct) || 0;
      if (ph === "downloading" && (Number(prog?.total_bytes) || 0) > 0) {
        return `${isInstall ? "安装中" : "更新中"} ${Math.round(pct)}%`;
      }
      if (ph === "verifying") return "校验 SHA-512…";
      if (ph === "installing") return "安装配置中…";
      if (ph === "syncing") return "同步额度中…";
      return isBanner ? (isInstall ? "安装中…" : "更新中…") : "下载校验中…";
    }
    if (isBanner) {
      return isInstall
        ? "一键安装 agy CLI"
        : `一键更新 agy${agyInfo?.latest_version ? ` v${agyInfo.latest_version}` : ""}`;
    }
    return isInstall ? "一键安装 agy" : (agyInfo?.has_update ? "一键更新 agy" : "重新校验/更新");
  }

  function renderAgyProgressHtml(prog, compact = false) {
    if (!S.agyUpdateApplying && prog?.status !== "running") return "";
    const p = prog || {};
    const ph = p.phase || "checking";
    const dl = Number(p.downloaded_bytes) || 0;
    const tot = Number(p.total_bytes) || 0;
    const pct = tot > 0 ? Math.max(0, Math.min(100, Number(p.pct) || (dl / tot) * 100)) : 0;
    const spd = fmtTransferSpeed(p.speed_bps);
    const ver = p.target_version ? ` v${p.target_version}` : "";
    const route = p.route ? ` · ${p.route}` : "";

    let label = p.message || "正在准备下载官方 agy CLI…";
    let rightText = "";
    let determinate = false;
    if (ph === "checking") {
      label = "正在获取官方 agy CLI 清单…";
    } else if (ph === "downloading") {
      if (tot > 0) {
        determinate = true;
        label = `下载官方 agy CLI${ver} · ${fmtBytesSize(dl)} / ${fmtBytesSize(tot)}${spd ? ` · ${spd}` : ""}${route}`;
        rightText = `${Math.round(pct)}%`;
      } else {
        label = `下载官方 agy CLI${ver}${dl > 0 ? ` · ${fmtBytesSize(dl)}` : "…"}${spd ? ` · ${spd}` : ""}${route}`;
      }
    } else if (ph === "verifying") {
      label = `下载完成（${tot > 0 ? fmtBytesSize(tot) : fmtBytesSize(dl)}），正在校验 SHA-512…`;
      rightText = "校验中";
    } else if (ph === "installing") {
      label = p.message || "SHA-512 校验通过，正在安装并配置 agy CLI…";
      rightText = "安装中";
    } else if (ph === "syncing") {
      label = p.message || "安装完成，正在同步账号登录态与实时额度…";
      rightText = "同步中";
    }

    return `
      <div class="agy-prog-wrap ${compact ? "is-compact" : ""}">
        <div class="agy-prog-head">
          <span class="agy-prog-label">${esc(label)}</span>
          ${rightText ? `<span class="agy-prog-pct">${esc(rightText)}</span>` : ""}
        </div>
        <div class="agy-prog-track" role="progressbar" aria-valuemin="0" aria-valuemax="100" ${determinate ? `aria-valuenow="${Math.round(pct)}"` : ""}>
          <div class="agy-prog-fill ${determinate ? "" : "is-indeterminate"}" style="width:${determinate ? pct.toFixed(1) : 36}%"></div>
        </div>
      </div>`;
  }

  function renderUpdateModalHtml() {
    const info = S.updateInfo || {};
    const agy = S.agyUpdateInfo || S.snap?.agy_cli || {};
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

    const agyInstalled = agy.installed !== false;
    const agyCur = agy.current_version || "";
    const agyLatest = agy.latest_version || agyCur;
    const agyHasNew = Boolean(agy.has_update);
    const agyCheckedAt = agy.checked_at_ms ? fmtAgo(agy.checked_at_ms) : (S.agyUpdateChecking ? "检查中…" : "尚未检查");
    const agyRoute = agy.proxy_route || info.proxy_route || "自动探测";
    const agyCmdText = agyInstallCmd(agy);
    const agyErrText = S.agyUpdateErr || (agy.ok === false ? (agy.error || "无法拉取官方 agy 清单") : "");
    const agyNotesHtml = agy.release_notes
      ? renderReleaseNotesHtml(agy.release_notes, "https://antigravity.google/docs/changelog")
      : "";

    let agyPill = agyCur
      ? `<span class="upd-ver-chip is-ok">已是最新 v${esc(agyCur)}</span>`
      : `<span class="upd-ver-chip">待检测</span>`;
    if (S.agyUpdateChecking) {
      agyPill = `<span class="upd-ver-chip">正在检查官方源…</span>`;
    } else if (!agyInstalled) {
      agyPill = `<span class="upd-ver-chip is-warn">未安装${agyLatest ? ` · 最新 v${esc(agyLatest)}` : ""}</span>`;
    } else if (agyHasNew && agyLatest) {
      agyPill = `<span class="upd-ver-chain"><span class="upd-ver-chip">v${esc(agyCur || "?")}</span><span>→</span><span class="upd-ver-chip is-new">v${esc(agyLatest)}</span><span class="new-badge">NEW</span></span>`;
    }

    const isCopied = Date.now() < S.updCopiedUntil;
    const isAgyCopied = Date.now() < S.agyCopiedUntil;
    const proxyDraft = S.proxyDirty ? S.proxyInputDraft : String(S.snap?.config?.proxy_url || "");

    const agySectionHtml = `
      <div class="upd-section ${agyHasNew ? "is-highlight" : ""}">
        <div class="upd-ver-row">
          <span style="font-size:12px;font-weight:700;color:var(--fg)">官方 Antigravity CLI (agy)</span>
          ${agyPill}
        </div>
        <div class="upd-meta">
          <span>上次检查：${esc(agyCheckedAt)}</span>
          <span>网络通道：${esc(agyRoute)}</span>
        </div>
        ${agyNotesHtml ? `<div class="upd-notes">${agyNotesHtml}</div>` : ""}
        ${(agy.path_conflicts || []).length > 1 ? `<div class="banner is-warn"><span class="banner-main">${ico("alert", 13)}<span>检测到 ${agy.path_conflicts.length} 个 agy 路径冲突，请确认 PATH 优先命中新版：${esc(maskText(agy.path_conflicts[0], buildPrivacyMap(S.snap)))}</span></span></div>` : ""}
        ${renderAgyProgressHtml(S.agyUpdateProgress, false)}
        ${S.agyUpdateNotice ? `<div class="upd-notice">${esc(S.agyUpdateNotice)}</div>` : ""}
        ${agyErrText ? `<div class="banner"><span class="banner-main">${ico("alert", 13)}<span>${esc(agyErrText)}</span></span></div>` : ""}
        <div class="upd-cmd" title="终端备用更新命令">
          <code>${esc(agyCmdText)}</code>
          <button type="button" class="btn sm icon-only ${isAgyCopied ? "is-copied" : ""}" id="btn-agy-copy" aria-label="${isAgyCopied ? "已复制命令" : "复制 agy 更新命令"}" title="${isAgyCopied ? "已复制" : "复制 agy 更新命令"}">
            <span class="qm-ico-wrap" data-ico-key="agy-copy" data-ico-state="${isAgyCopied ? "ok" : "idle"}">${isAgyCopied ? ico("check", 12) : ico("copy", 12)}</span>
          </button>
        </div>
        <div class="upd-section-actions">
          <button type="button" class="btn sm ${S.agyUpdateChecking ? "spinning" : ""}" id="btn-agy-check" ${S.agyUpdateChecking || S.agyUpdateApplying ? "disabled" : ""}>${ico("refresh", 12)}<span>${S.agyUpdateChecking ? "抓取中" : "检查 CLI"}</span></button>
          <button type="button" class="btn sm ${agyHasNew ? "accent-cta" : ""}" id="btn-agy-apply" ${S.agyUpdateApplying || S.agyUpdateChecking ? "disabled" : ""}>${ico("update", 12)}<span>${esc(agyApplyBtnText(agy, false))}</span></button>
        </div>
      </div>`;

    const pluginSectionHtml = `
      <div class="upd-section ${hasNew ? "is-highlight" : ""}">
        <div class="upd-ver-row">
          <span style="font-size:12px;font-weight:700;color:var(--fg)">额度监控插件 (quota-matrix)</span>
          ${statusPill}
        </div>
        <div class="upd-meta">
          <span>上次检查：${esc(checkedAt)}</span>
          <span>方式：${info.install_mode === "git" ? "Git 仓库" : "插件目录"}</span>
        </div>
        ${notesHtml ? `<div class="upd-notes">${notesHtml}</div>` : ""}
        ${(S.updateNotice || restartReq) ? `<div class="upd-notice">${esc(S.updateNotice || `已更新至 v${latestVer}（本地账号数据已保留），请在 Customizations > Installed 中重载插件或重启客户端生效。`)}</div>` : ""}
        ${errText ? `<div class="banner"><span class="banner-main">${ico("alert", 13)}<span>${esc(errText)}</span></span></div>` : ""}
        <div class="upd-cmd" title="终端一键安装/覆盖命令（保留本地数据）">
          <code>${esc(cmdText)}</code>
          <button type="button" class="btn sm icon-only ${isCopied ? "is-copied" : ""}" id="btn-upd-copy" aria-label="${isCopied ? "已复制命令" : "复制更新命令"}" title="${isCopied ? "已复制" : "复制更新命令"}">
            <span class="qm-ico-wrap" data-ico-key="upd-copy" data-ico-state="${isCopied ? "ok" : "idle"}">${isCopied ? ico("check", 12) : ico("copy", 12)}</span>
          </button>
        </div>
        <div class="upd-section-actions">
          <button type="button" class="btn sm" id="btn-upd-repo" title="在浏览器打开 GitHub 仓库">${ico("external", 12)}<span>GitHub</span></button>
          <button type="button" class="btn sm ${S.updateChecking ? "spinning" : ""}" id="btn-upd-check" ${S.updateChecking || S.updateApplying ? "disabled" : ""}>${ico("refresh", 12)}<span>${S.updateChecking ? "检查中" : "检查全部"}</span></button>
          ${hasNew ? `<button type="button" class="btn sm accent-cta" id="btn-upd-apply" ${S.updateApplying || S.updateChecking ? "disabled" : ""}>${ico("update", 12)}<span>${S.updateApplying ? "更新中…" : "一键更新插件"}</span></button>` : ""}
        </div>
      </div>`;

    const orderedSections = agyHasNew && !hasNew
      ? `${agySectionHtml}${pluginSectionHtml}`
      : `${pluginSectionHtml}${agySectionHtml}`;

    return `
      <div class="modal-backdrop" id="modal-backdrop">
        <div class="modal-dialog upd-dialog" role="dialog" aria-modal="true" aria-label="插件与 agy CLI 更新">
          <div class="modal-head">
            <span class="modal-title">版本与更新</span>
            <button type="button" class="ico-act" style="opacity:1" id="btn-modal-close" aria-label="关闭弹窗">✕</button>
          </div>
          ${orderedSections}
          <div class="upd-proxy-bar" title="自动识别系统代理/Clash/v2rayN/直连TUN；如被墙失败可在此手动指定代理地址">
            <span class="upd-proxy-lbl">代理覆盖</span>
            <input type="text" class="proxy-input" id="upd-proxy-input" name="upd_proxy_url" maxlength="256" placeholder="留空自动探测系统/Clash/v2rayN代理" value="${esc(proxyDraft)}"/>
            <button type="button" class="btn sm" id="btn-upd-proxy-save" ${S.proxySaving ? "disabled" : ""}>${S.proxySaving ? "保存中" : "应用并重试"}</button>
          </div>
        </div>
      </div>`;
  }

  function renderModals() {
    if (S.resetModalOpen) {
      const pmap = buildPrivacyMap(S.snap);
      modalRoot.innerHTML = renderResetModalHtml(pmap);
      convertTitles(modalRoot);
      QMMotion.onModalRendered("reset");
      return;
    }
    if (S.updateModalOpen) {
      modalRoot.innerHTML = renderUpdateModalHtml();
      convertTitles(modalRoot);
      QMMotion.onModalRendered("update");
      return;
    }
    if (S.aliasModalEmail && !S.privacyMode) {
      modalRoot.innerHTML = `
        <div class="modal-backdrop" id="modal-backdrop">
          <div class="modal-dialog" role="dialog" aria-modal="true" aria-label="设置账号备注" style="max-width:360px">
            <div class="modal-head">
              <span class="modal-title">设置备注</span>
              <button type="button" class="ico-act" style="opacity:1" id="btn-modal-close" aria-label="关闭弹窗">✕</button>
            </div>
            <label for="alias-input" style="font-size:11.5px;color:var(--fg-muted);overflow-wrap:anywhere">${esc(S.aliasModalEmail)}</label>
            <input type="text" class="modal-input" id="alias-input" name="account_alias" maxlength="32" placeholder="留空恢复默认前缀" value="${esc(S.aliasInput)}"/>
            <div class="modal-actions">
              <button type="button" class="btn" id="btn-modal-close-2">取消</button>
              <button type="button" class="btn primary" id="btn-alias-save">保存</button>
            </div>
          </div>
        </div>`;
      QMMotion.onModalRendered("alias");
      return;
    }
    S.lastOpenModalKind = "";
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

  function isDualLimited(acct, ev) {
    if (!acct || acct.is_current) return false;
    return Boolean(ev.weekLocked && (ev.isWkOnly || ev.frac5h === null || ev.frac5h <= EXHAUSTED_THRESHOLD));
  }

  function renderAccountGridWithFold(sorted, now, pmap) {
    if (!sorted.length) {
      return `<div class="empty-state">${brandMark(32)}<span>等待同步首个账号</span></div>`;
    }
    const q = String(S.searchQuery || "").trim().toLowerCase();
    const sf = S.statusFilter || "all";
    const filterBar = sorted.length >= 5
      ? `<div class="acct-filter-row">
           <input type="search" class="acct-search-input" id="acct-search-input" placeholder="筛选账号…" value="${esc(S.searchQuery || "")}"/>
           <div class="seg" role="group" aria-label="状态筛选">
             ${[["all", "全部"], ["ready", "可用"], ["cooling", "冷却"], ["locked", "周限"], ["est", "待校准"]].map(([id, lbl]) => `<button type="button" class="${sf === id ? "active" : ""}" data-status-filter="${id}">${lbl}</button>`).join("")}
           </div>
         </div>`
      : "";
    const filtered = sorted.filter((acct) => {
      const ev = evalAccount(acct, now);
      if (sf === "ready" && !ev.usableNow) return false;
      if (sf === "cooling" && ev.tier !== 1) return false;
      if (sf === "locked" && !ev.weekLocked) return false;
      if (sf === "est" && !(acct.global_reset_sync && !acct.global_reset_sync.verified_live)) return false;
      if (q && !S.privacyMode) {
        const hay = `${acct.email} ${acct.display_name || ""} ${acct.alias || ""}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });

    const primary = [];
    const folded = [];
    filtered.forEach((acct, origIdx) => {
      const ev = evalAccount(acct, now);
      if (isDualLimited(acct, ev)) folded.push({ acct, origIdx, ev });
      else primary.push({ acct, origIdx, ev });
    });

    const primaryHtml = primary.length
      ? `<div class="acct-grid">${primary.map((x) => renderAccountCard(x.acct, x.origIdx, now, pmap)).join("")}</div>`
      : (folded.length ? "" : `<div class="empty-state" style="padding:18px"><span>无匹配账号</span></div>`);

    if (!folded.length) return `${filterBar}${primaryHtml}`;

    const earliest = folded
      .map((x) => x.ev.reset1w)
      .filter((ms) => ms > now)
      .sort((a, b) => a - b)[0] || 0;
    const earliestHtml = earliest > now
      ? `<span class="dual-fold-eta">最快 <strong data-week-reset-short="${earliest}">${fmtWeekShort(earliest - now)}</strong> 解封</span>`
      : "";
    const previewChips = !S.dualLimitedExpanded
      ? `<div class="dual-fold-chips">${folded
          .map((x) => {
            const nm = pubName(x.acct.email, x.acct.display_name, pmap);
            const cd = x.ev.reset1w > now ? `<span class="dual-fold-chip-cd" data-week-reset-short="${x.ev.reset1w}">${fmtWeekShort(x.ev.reset1w - now)}</span>` : "";
            return `<span class="dual-fold-chip"><i class="dual-fold-dot"></i><span class="dual-fold-chip-name">${esc(nm)}</span>${cd}</span>`;
          })
          .join("")}</div>`
      : "";

    const bodyHtml = S.dualLimitedExpanded
      ? `<div class="dual-fold-body" id="dual-fold-body"><div class="acct-grid dual-fold-grid">${folded
          .map((x) => renderAccountCard(x.acct, x.origIdx, now, pmap))
          .join("")}</div></div>`
      : "";

    return `
      ${filterBar}
      ${primaryHtml}
      <section class="dual-fold ${S.dualLimitedExpanded ? "is-open" : ""}" aria-label="双限额已折叠账号">
        <button type="button" class="dual-fold-head" data-toggle-dual-fold="1" aria-expanded="${S.dualLimitedExpanded ? "true" : "false"}">
          <div class="dual-fold-main">
            <span class="dual-fold-title">
              <i class="dual-fold-dot is-head"></i>
              <span>已达周限</span>
              <span class="dual-fold-cnt">${folded.length}</span>
            </span>
            ${earliestHtml}
          </div>
          <span class="dual-fold-act">
            <span>${S.dualLimitedExpanded ? "收起" : "展开"}</span>
            <svg class="dual-fold-chev" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="6 9 12 15 18 9"/></svg>
          </span>
        </button>
        ${previewChips}
        ${bodyHtml}
      </section>`;
  }

  function render() {
    applyTheme();
    const snap = S.snap;
    if (!snap) {
      root.innerHTML = `<div class="shell"><div class="empty-state">${brandMark(32)}<span>${S.err ? esc(S.err) : "正在连接…"}</span></div></div>`;
      return;
    }
    QMMotion.captureBeforeRender(root);
    const now = Date.now();
    const pmap = buildPrivacyMap(snap);
    const sorted = sortAccounts(snap.accounts || [], now);
    S.acctList = sorted;
    const isFocus = S.viewMode === "focus";
    const mainBody = isFocus
      ? renderFocusBody(snap, sorted, now, pmap)
      : `${renderAvailTimeline(sorted, now, pmap)}
         ${renderTimelineSection(snap, sorted, now, pmap)}
         ${renderAccountGridWithFold(sorted, now, pmap)}`;

    const snapErr = String(snap.last_error || snap.error || "").trim();
    const agyBannerInfo = S.agyUpdateInfo || snap.agy_cli || {};
    const showAgyBannerAct = Boolean(
      snapErr && !snap.connected && (
        snap.status_state === "logged_out"
        || snap.status_state === "offline"
        || agyBannerInfo.has_update
        || agyBannerInfo.installed === false
      )
    );
    const agyBannerBtns = showAgyBannerAct
      ? `<span class="banner-actions">
           ${(agyBannerInfo.has_update || agyBannerInfo.installed === false)
             ? `<button type="button" class="btn sm accent-cta" id="btn-banner-agy-update" ${S.agyUpdateApplying ? "disabled" : ""}>${ico("update", 12)}<span>${esc(agyApplyBtnText(agyBannerInfo, true))}</span></button>`
             : `<button type="button" class="btn sm" id="btn-banner-agy-check" ${S.agyUpdateChecking ? "disabled" : ""}>${ico("update", 12)}<span>检查 agy 更新</span></button>`}
         </span>`
      : "";
    const showMainErrBanner = Boolean(snapErr && !snap.connected);
    const agyBannerProg = S.agyUpdateApplying ? renderAgyProgressHtml(S.agyUpdateProgress, true) : "";

    root.innerHTML = `
      <div class="shell">
        ${renderTopbar(snap, pmap)}
        ${renderSettingsPopover(snap)}
        ${showMainErrBanner ? `<div class="banner ${snap.status_state === "switching" ? "is-warn" : ""}"><span class="banner-main">${ico("alert", 13)}<span>${esc(maskText(snapErr, pmap))}</span></span>${agyBannerBtns}${agyBannerProg}</div>` : (agyBannerProg ? `<div class="banner is-warn">${agyBannerProg}</div>` : "")}
        ${!S.updateModalOpen && S.agyUpdateErr ? `<div class="banner"><span class="banner-main">${ico("alert", 13)}<span>${esc(maskText(S.agyUpdateErr, pmap))}</span></span><span class="banner-actions"><button type="button" class="btn sm" id="btn-banner-open-update">${ico("settings", 12)}<span>代理与详情</span></button><button type="button" class="btn sm icon-only" id="btn-banner-agy-err-close" aria-label="关闭提示">✕</button></span></div>` : ""}
        ${S.err ? `<div class="banner"><span class="banner-main">${ico("alert", 13)}<span>${esc(maskText(S.err, pmap))}</span></span></div>` : ""}
        ${mainBody}
      </div>`;

    S.flipKey = computeFlipKey(snap, now);
    if (S.timelineOpen && S.timelineHoverIdx >= 0) {
      syncTimelineHoverDom(S.timelineHoverIdx);
    }
    convertTitles(root);
    QMMotion.afterRender(root);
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
  let tipSuppressUntil = 0;
  function hideTip(immediate, suppressMs) {
    if (suppressMs > 0) tipSuppressUntil = Math.max(tipSuppressUntil, performance.now() + suppressMs);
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
      if (performance.now() < tipSuppressUntil) return;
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
    document.addEventListener("focusin", (e) => {
      const t = find(e.target);
      if (!t || t === tipTarget) return;
      const txt = t.getAttribute("data-tip");
      if (!txt) return;
      tipTarget = t;
      const el = ensureTip();
      el.innerHTML = `<div class="ag-tip-body">${esc(txt)}<span class="ag-tip-arrow"></span></div>`;
      positionTip(t);
      el.classList.add("is-open");
    }, true);
    document.addEventListener("focusout", (e) => { if (tipTarget && !find(e.relatedTarget)) hideTip(false); }, true);
    document.addEventListener("pointerdown", () => hideTip(true), true);
    document.addEventListener("pointerleave", () => hideTip(true));
    window.addEventListener("blur", () => hideTip(true));
    window.addEventListener("keydown", (e) => { if (e.key === "Escape") hideTip(true); });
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
        timeline_show_theo: S.timelineShowTheo,
        timeline_left_mode: S.tlLeftMode,
        timeline_right_mode: S.tlRightMode,
        timeline_relay_style: S.tlRelayStyle,
        timeline_theo_style: S.tlTheoStyle,
        timeline_gap_zoom: Boolean(S.tlGapZoom)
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
          granularity: effectiveTlGranularity()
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
        if (S.timelinePinnedIdx >= bLen) S.timelinePinnedIdx = -1;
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
        if (sc.agy_cli && typeof sc.agy_cli === "object") {
          S.agyUpdateInfo = sc.agy_cli;
          if (!silent && sc.agy_cli.ok === false) {
            S.agyUpdateErr = sc.agy_cli.error || "";
          } else if (sc.agy_cli.ok) {
            S.agyUpdateErr = "";
          }
        }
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

  async function checkAgyCliUpdate(force = true, silent = false) {
    if (S.agyUpdateChecking) return;
    S.agyUpdateChecking = true;
    if (!silent) {
      S.agyUpdateErr = "";
      S.agyUpdateNotice = "";
      renderModals();
    }
    try {
      const res = await app.callServerTool({ name: "check_agy_cli_update", arguments: { force: Boolean(force) } });
      const sc = res?.structuredContent;
      if (sc) {
        S.agyUpdateInfo = sc;
        S.agyUpdateErr = (!silent && sc.ok === false) ? (sc.error || "检查 agy CLI 更新失败") : "";
      }
    } catch (e) {
      if (!silent) S.agyUpdateErr = formatUpdateToolError(e);
    } finally {
      S.agyUpdateChecking = false;
      if (!anyModalOpen()) render();
      else {
        renderModals();
        if (S.snap) render();
      }
    }
  }

  let agyUpdatePollTimer = null;
  let agyUpdatePollInFlight = false;
  let agyUpdatePollFailCount = 0;

  function stopAgyUpdatePoller() {
    if (agyUpdatePollTimer) {
      clearTimeout(agyUpdatePollTimer);
      agyUpdatePollTimer = null;
    }
    agyUpdatePollInFlight = false;
    agyUpdatePollFailCount = 0;
  }

  function renderAgyProgressSafe() {
    if (document.activeElement?.id === "upd-proxy-input") {
      // Avoid interrupting keyboard input inside the proxy override box while polling
      return;
    }
    render();
  }

  function finishAgyCliUpdateResult(sc, fallbackErr) {
    stopAgyUpdatePoller();
    const doneStart = Number(sc?.progress?.started_at_ms || 0);
    if (doneStart > (S.agyUpdateLastDoneStartMs || 0)) {
      S.agyUpdateLastDoneStartMs = doneStart;
    }
    S.agyUpdateApplying = false;
    S.agyUpdateProgress = null;
    if (!sc || !sc.ok) {
      S.agyUpdateErr = sc?.error || fallbackErr || "agy CLI 更新失败，请检查代理或使用备用命令";
      showToast(`agy CLI 操作失败：${S.agyUpdateErr.slice(0, 64)}`);
    } else {
      S.agyUpdateErr = "";
      S.agyUpdateInfo = { ...(S.agyUpdateInfo || {}), ...sc, has_update: false, installed: true, update_progress: null };
      S.agyUpdateNotice = sc.message || `官方 agy CLI 已更新至 v${sc.updated_version || ""}`;
      if (sc.snapshot) {
        const cleanSnap = sc.snapshot?.agy_cli?.update_progress
          ? { ...sc.snapshot, agy_cli: { ...sc.snapshot.agy_cli, update_progress: null } }
          : sc.snapshot;
        applySnapshot({ structuredContent: cleanSnap }, { ignoreUpdateProgress: true });
      }
      showToast(sc.snapshot?.connected ? `agy 已就绪 v${sc.updated_version || ""} 并恢复同步` : (sc.message || `agy CLI 已更新至 v${sc.updated_version || ""}`));
    }
    render();
  }

  function startAgyUpdatePoller(delayMs = 650) {
    if (agyUpdatePollTimer) return;
    agyUpdatePollTimer = setTimeout(pollAgyUpdateStatus, delayMs);
  }

  async function pollAgyUpdateStatus() {
    agyUpdatePollTimer = null;
    if (!S.agyUpdateApplying || agyUpdatePollInFlight) return;
    agyUpdatePollInFlight = true;
    try {
      const res = await app.callServerTool({
        name: "apply_agy_cli_update",
        arguments: { status_only: true }
      });
      const sc = res?.structuredContent;
      agyUpdatePollFailCount = 0;
      if (res?.isError) {
        finishAgyCliUpdateResult(null, res.content?.[0]?.text || "查询 agy CLI 更新状态失败");
        return;
      }
      if (sc?.in_progress || sc?.progress?.status === "running") {
        S.agyUpdateProgress = sc.progress || S.agyUpdateProgress;
        renderAgyProgressSafe();
        agyUpdatePollInFlight = false;
        startAgyUpdatePoller(650);
        return;
      }
      if (sc && (sc.progress?.status === "done" || sc.progress?.status === "error" || sc.ok === false || sc.updated_version)) {
        finishAgyCliUpdateResult(sc, "");
        return;
      }
      stopAgyUpdatePoller();
      S.agyUpdateApplying = false;
      S.agyUpdateProgress = null;
      render();
    } catch (e) {
      agyUpdatePollFailCount += 1;
      if (agyUpdatePollFailCount >= 5) {
        finishAgyCliUpdateResult(null, formatUpdateToolError(e));
        return;
      }
      agyUpdatePollInFlight = false;
      startAgyUpdatePoller(1200);
      return;
    } finally {
      agyUpdatePollInFlight = false;
    }
  }

  async function applyAgyCliUpdateNow() {
    if (S.agyUpdateApplying) return;
    stopAgyUpdatePoller();
    S.agyUpdateApplying = true;
    S.agyUpdateErr = "";
    S.agyUpdateNotice = "";
    S.agyUpdateProgress = {
      status: "running",
      phase: "checking",
      downloaded_bytes: 0,
      total_bytes: 0,
      speed_bps: 0,
      pct: 0,
      message: "正在启动官方 agy CLI 下载任务…"
    };
    render();
    try {
      const res = await app.callServerTool({
        name: "apply_agy_cli_update",
        arguments: { background: true }
      });
      const sc = res?.structuredContent;
      if (res?.isError) {
        finishAgyCliUpdateResult(null, res.content?.[0]?.text || "agy CLI 更新失败，请检查代理或使用备用命令");
        return;
      }
      if (sc?.in_progress || sc?.progress?.status === "running") {
        S.agyUpdateProgress = sc.progress || S.agyUpdateProgress;
        showToast(sc.started === false ? "官方 agy CLI 正在后台下载中…" : "已开始后台下载官方 agy CLI（支持断点续传）");
        render();
        startAgyUpdatePoller(550);
        return;
      }
      finishAgyCliUpdateResult(sc, res?.content?.[0]?.text || "");
    } catch (e) {
      finishAgyCliUpdateResult(null, formatUpdateToolError(e));
    }
  }

  async function saveProxyConfig(rawVal, recheckAfter = false) {
    if (S.proxySaving) return;
    const clean = String(rawVal || "").trim();
    S.proxySaving = true;
    S.proxyInputDraft = clean;
    S.proxyDirty = true;
    render();
    try {
      const ok = await callTool("set_quota_config", { proxy_url: clean });
      if (ok) {
        const saved = String(S.snap?.config?.proxy_url || "");
        S.proxyInputDraft = saved;
        S.proxyDirty = false;
        if (clean && !saved) {
          showToast("代理格式无效（示例：127.0.0.1:7897 或 socks5://127.0.0.1:10808）");
        } else {
          showToast(saved ? `已应用代理 ${saved}` : "已切换为自动探测系统/本地代理");
        }
        if (recheckAfter) {
          await checkPluginUpdate(true, false);
        }
      }
    } finally {
      S.proxySaving = false;
      render();
    }
  }

  async function fetchResetResearch(force = true, resetId = "") {
    if (S.resetLoading) return;
    S.resetLoading = true;
    S.resetErr = "";
    if (!force && resetId) S.resetSelectedId = resetId;
    renderModals();
    try {
      const res = await app.callServerTool({
        name: "research_quota_reset",
        arguments: { force: Boolean(force), probe_ls: true, reset_id: String(resetId || S.resetSelectedId || "") }
      });
      const sc = res?.structuredContent;
      if (res?.isError || !sc) {
        S.resetErr = res?.content?.[0]?.text || "Reset 调研失败";
      } else {
        S.resetData = sc;
        S.resetSelectedId = sc.selected_reset?.id || sc.official?.latest?.id || "";
      }
    } catch (e) {
      S.resetErr = formatUpdateToolError(e);
    } finally {
      S.resetLoading = false;
      render();
    }
  }

  async function propagateResetToAllNow() {
    if (S.resetPropagating) return;
    S.resetPropagating = true;
    S.resetErr = "";
    S.resetNotice = "";
    renderModals();
    try {
      const res = await app.callServerTool({
        name: "propagate_global_reset",
        arguments: { reset_id: String(S.resetSelectedId || ""), force_fetch: false }
      });
      const sc = res?.structuredContent;
      if (res?.isError || !sc?.ok) {
        S.resetErr = sc?.error || res?.content?.[0]?.text || "扩散失败";
      } else {
        if (sc.snapshot) applySnapshot({ structuredContent: sc.snapshot });
        S.resetData = { ...(S.resetData || {}), official: sc.official || S.resetData?.official, audit: sc.audit || S.resetData?.audit };
        S.resetNotice = sc.message || "已扩散到所有待更新账号";
        showToast(sc.applied_count ? `已将全局 Reset 扩散到 ${sc.applied_count} 个账号` : "全部账号已是最新状态");
      }
    } catch (e) {
      S.resetErr = formatUpdateToolError(e);
    } finally {
      S.resetPropagating = false;
      render();
    }
  }

  async function revertResetPropagationNow() {
    if (S.resetPropagating) return;
    S.resetPropagating = true;
    S.resetErr = "";
    S.resetNotice = "";
    renderModals();
    try {
      const res = await app.callServerTool({
        name: "revert_global_reset_propagation",
        arguments: { reset_id: "" }
      });
      const sc = res?.structuredContent;
      if (res?.isError || !sc?.ok) {
        S.resetErr = sc?.error || res?.content?.[0]?.text || "撤销失败";
      } else {
        if (sc.snapshot) applySnapshot({ structuredContent: sc.snapshot });
        S.resetData = { ...(S.resetData || {}), official: sc.official || S.resetData?.official, audit: sc.audit || S.resetData?.audit };
        S.resetNotice = sc.message || "已撤销未实测推算";
        showToast("已恢复扩散前原始快照");
      }
    } catch (e) {
      S.resetErr = formatUpdateToolError(e);
    } finally {
      S.resetPropagating = false;
      render();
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

  function applySnapshot(res, opts) {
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
    syncPrefsFromSnap(sc, opts);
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
      sc.connected, sc.status_state, sc.last_error, sc.last_poll_ms, sc.current,
      sc.config, sc.hud, sc.agy_cli?.latest_version, sc.agy_cli?.has_update,
      sc.agy_cli?.update_progress?.status, sc.agy_cli?.update_progress?.phase, sc.agy_cli?.update_progress?.pct,
      sc.reset_badge?.has_new_reset, sc.reset_badge?.needs_propagation,
      sc.fleet?.ready_accounts, sc.fleet?.residual_accounts, sc.fleet?.recommended?.email,
      (sc.accounts || []).map((a) => [
        a.email, a.alias, a.pinned, a.status, a.plan, a.family_count, Boolean(a.avatar),
        a.health?.suspended, a.health?.consecutive_errors,
        a.global_reset_sync?.reset_id, a.global_reset_sync?.verified_live,
        a.weekly_info?.fraction, a.weekly_info?.reset_ms,
        a.pools?.gemini?.fraction, a.pools?.gemini?.reset_ms, a.pools?.gemini?.burn?.rate_per_hour,
        a.pools?.gemini?.burn?.burst_rate_per_hour
      ])
    ]);
  }

  async function pollSnapshot() {
    if (S.busy || S.pollInFlight) return;
    S.pollInFlight = true;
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
          const aeId = document.activeElement?.id;
          if (!anyModalOpen() && aeId !== "settings-proxy-input" && aeId !== "acct-search-input") render();
        }
        if (S.timelineOpen && (!S.timelineData || (Date.now() - S.timelineLastFetchAt) >= 15000)) {
          fetchTimeline(Boolean(S.timelineData));
        }
      }
    } catch (e) {
      S.err = String(e?.message || e);
      render();
    } finally {
      S.pollInFlight = false;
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
    root.querySelectorAll("[data-reset-short]").forEach((el) => {
      el.textContent = fmtShortDur(Number(el.dataset.resetShort) - now);
    });
    root.querySelectorAll("[data-week-reset-short]").forEach((el) => {
      el.textContent = fmtWeekShort(Number(el.dataset.weekResetShort) - now);
    });
  }

  function applyTimelineKind(k) {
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
  }

  root.addEventListener("change", (e) => {
    const sel = e.target;
    if (!sel) return;
    if (sel.id === "tl-kind-select" || sel.dataset?.tlKindSelect) {
      applyTimelineKind(sel.value);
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
      const anomEl = root.querySelector?.(".tl-anom-drawer");
      QMMotion.collapseAndRun(anomEl, 0, () => {
        S.tlSelectedAnomalyIdx = -1;
        S.tlAnomalyShowAll = false;
        render();
      });
      return;
    }
    const focusChip = e.target.closest?.("[data-focus-key]");
    if (focusChip && focusChip.dataset?.focusKey) {
      const targetKey = focusChip.dataset.focusKey;
      const cards = [...(root.querySelectorAll?.("[data-acct-key]") || [])];
      const match = cards.find((el) => el.dataset?.acctKey === targetKey);
      if (match) {
        match.scrollIntoView?.({ behavior: "smooth", block: "center" });
        match.classList?.remove("is-pulse-locate");
        requestAnimationFrame(() => match.classList?.add("is-pulse-locate"));
      }
      return;
    }
    if (!btn) {
      if (S.settingsOpen && !e.target.closest?.("#settings-panel") && !e.target.closest?.("#btn-settings")) {
        S.settingsOpen = false;
        render();
      }
      return;
    }

    if (btn.dataset.toggleDualFold !== undefined) {
      if (S.dualLimitedExpanded) {
        const bodyEl = document.getElementById("dual-fold-body");
        QMMotion.collapseAndRun(bodyEl, 0, () => {
          S.dualLimitedExpanded = false;
          render();
        });
      } else {
        S.dualLimitedExpanded = true;
        render();
      }
      return;
    }
    if (btn.id === "btn-privacy") {
      S.privacyMode = !S.privacyMode;
      S.privacyDirty = true;
      S.privacyMorphPending = true;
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
      applyTheme(true);
      render();
      app.callServerTool({ name: "save_ui_prefs", arguments: { theme_mode: S.themeMode } }).catch(() => {});
      return;
    }
    if (btn.id === "btn-settings") {
      if (S.settingsOpen) {
        QMMotion.collapseAndRun(document.getElementById("settings-panel"), 0, () => {
          S.settingsOpen = false;
          render();
        });
      } else {
        S.settingsOpen = true;
        render();
      }
      return;
    }
    if (btn.id === "btn-reset-research") {
      QMMotion.rememberTrigger(btn);
      S.resetModalOpen = true;
      S.resetErr = "";
      S.resetNotice = "";
      renderModals();
      fetchResetResearch(!S.resetData || !S.resetData.official?.ok, S.resetSelectedId);
      return;
    }
    if (btn.id === "btn-update" || btn.id === "btn-settings-update") {
      QMMotion.rememberTrigger(btn);
      S.updateModalOpen = true;
      S.updateErr = "";
      renderModals();
      if (!S.updateInfo || !S.updateInfo.ok || !S.agyUpdateInfo || !S.agyUpdateInfo.checked_at_ms) {
        checkPluginUpdate(true, false);
      }
      return;
    }
    if (btn.id === "btn-banner-open-update") {
      QMMotion.rememberTrigger(btn);
      S.updateModalOpen = true;
      renderModals();
      return;
    }
    if (btn.id === "btn-banner-agy-err-close") {
      S.agyUpdateErr = "";
      render();
      return;
    }
    if (btn.id === "btn-banner-agy-update") {
      await applyAgyCliUpdateNow();
      return;
    }
    if (btn.id === "btn-banner-agy-check") {
      QMMotion.rememberTrigger(btn);
      S.updateModalOpen = true;
      S.agyUpdateErr = "";
      renderModals();
      await checkAgyCliUpdate(true, false);
      return;
    }
    if (btn.dataset.autoUpdateAgy) {
      const nextAuto = !(S.snap?.config?.auto_update_agy_cli !== false);
      await callTool("set_quota_config", { auto_update_agy_cli: nextAuto });
      showToast(nextAuto ? "已开启 CLI 失步自动静默更新" : "已关闭 CLI 自动更新（改为手动提示）");
      return;
    }
    if (btn.id === "btn-proxy-test") {
      if (S.proxyTesting) return;
      const inp = document.getElementById("settings-proxy-input");
      S.proxyTesting = true;
      S.proxyTestResult = null;
      render();
      try {
        const res = await app.callServerTool({
          name: "test_proxy_connectivity",
          arguments: { proxy_url: inp ? inp.value.trim() : S.proxyInputDraft.trim() }
        });
        S.proxyTestResult = res?.structuredContent || { ok: false, error: "测速异常" };
        showToast(S.proxyTestResult.ok ? `代理连通 · ${S.proxyTestResult.latency_ms}ms` : `连接失败：${S.proxyTestResult.error}`);
      } catch (err) {
        S.proxyTestResult = { ok: false, error: String(err?.message || err) };
      } finally {
        S.proxyTesting = false;
        render();
      }
      return;
    }
    if (btn.id === "btn-proxy-save") {
      const inp = document.getElementById("settings-proxy-input");
      await saveProxyConfig(inp ? inp.value : S.proxyInputDraft, false);
      return;
    }
    if (btn.id === "btn-cli-statusline-copy") {
      const cmd = cliStatuslineCmd();
      const ok = await safeCopyText(cmd);
      if (ok) {
        S.cliStatuslineCopiedUntil = Date.now() + 1700;
        clearTimeout(cliSlCopyTimer);
        render();
        showToast("已复制 CLI 状态栏命令，在 agy 终端运行即可启用");
        cliSlCopyTimer = setTimeout(() => {
          S.cliStatuslineCopiedUntil = 0;
          if (S.settingsOpen) render();
        }, 1750);
      } else {
        showToast(`复制失败，请手动复制：${cmd}`);
      }
      return;
    }
    if (btn.id === "btn-hud-reset-pos") {
      await callTool("set_quota_config", { hud_offset_right: 248, hud_offset_top: 5 });
      showToast("悬浮条已归位到右上角标题栏");
      return;
    }
    if (btn.id === "btn-diag-toggle" || btn.id === "btn-diag-refresh") {
      if (btn.id === "btn-diag-toggle" && S.diagOpen) {
        S.diagOpen = false;
        render();
        return;
      }
      S.diagOpen = true;
      S.diagLoading = true;
      render();
      try {
        const res = await app.callServerTool({ name: "get_diagnostics_report", arguments: {} });
        S.diagData = res?.structuredContent || null;
      } catch (err) {
        showToast("采集诊断失败：" + String(err?.message || err));
      } finally {
        S.diagLoading = false;
        render();
      }
      return;
    }
    if (btn.id === "btn-diag-copy" && S.diagData) {
      const ok = await safeCopyText(JSON.stringify(S.diagData, null, 2));
      showToast(ok ? "已复制脱敏诊断报告" : "复制失败，请手动查看诊断面板");
      return;
    }
    if (btn.id === "btn-hud-toggle") {
      if (S.hudBusy) return;
      const hud = S.snap?.hud || {};
      const hudVisible = Boolean(hud.running && !hud.minimized);
      const wasMin = Boolean(hud.running && hud.minimized);
      S.hudBusy = true;
      render();
      try {
        const res = await app.callServerTool({ name: "toggle_floating_hud", arguments: { enabled: !hudVisible } });
        const sc = res?.structuredContent || {};
        if (sc.snapshot) applySnapshot({ structuredContent: sc.snapshot });
        if (sc.error) {
          showToast(sc.error);
        } else if (sc.running) {
          showToast(wasMin ? "已从顶部小三角恢复显示悬浮条" : "已开启右上角贴靠悬浮条（可拖动微调位置）");
        } else {
          showToast("已关闭并取消右上角悬浮条");
        }
      } catch (err) {
        showToast("切换悬浮条失败：" + String(err?.message || err));
      } finally {
        S.hudBusy = false;
        render();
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
      if (S.timelineOpen) {
        const tlEl = document.getElementById("tl-panel");
        const headEl = tlEl?.querySelector?.(".tl-head");
        const collapsedTarget = headEl && typeof headEl.getBoundingClientRect === "function"
          ? Math.round(headEl.getBoundingClientRect().height + 22)
          : 50;
        QMMotion.collapseAndRun(tlEl, collapsedTarget, () => {
          S.timelineOpen = false;
          S.timelineDirty = true;
          clearTimelineHoverState();
          render();
          saveTimelinePrefs();
        });
        return;
      }
      S.timelineOpen = true;
      S.timelineDirty = true;
      clearTimelineHoverState();
      render();
      saveTimelinePrefs();
      fetchTimeline(Boolean(S.timelineData));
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
        fetchTimeline(false);
      }
      return;
    }
    if (btn.dataset.tlAcctKey !== undefined || btn.dataset.tlAcctIdx !== undefined) {
      const target = btn.dataset.tlAcctKey
        ? findAcctByKey(btn.dataset.tlAcctKey)
        : S.acctList[Number(btn.dataset.tlAcctIdx)];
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
    if (btn.dataset.tlKind) {
      applyTimelineKind(btn.dataset.tlKind);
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
        if (S.timelineRange !== "24h" && S.timelineRange !== "7d") {
          S.timelineGranularity = "auto";
        }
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
        saveTimelinePrefs();
        render();
      }
      return;
    }
    if (btn.dataset.tlRmode) {
      if (btn.dataset.tlRmode !== S.tlRightMode) {
        S.tlRightMode = btn.dataset.tlRmode;
        saveTimelinePrefs();
        render();
      }
      return;
    }
    if (btn.dataset.tlRstyle) {
      if (btn.dataset.tlRstyle !== S.tlRelayStyle) {
        S.tlRelayStyle = btn.dataset.tlRstyle;
        saveTimelinePrefs();
        render();
      }
      return;
    }
    if (btn.dataset.tlTstyle) {
      if (btn.dataset.tlTstyle !== S.tlTheoStyle) {
        S.tlTheoStyle = btn.dataset.tlTstyle;
        S.tlTheoSegIdx = -1;
        clearTimelineHoverState();
        saveTimelinePrefs();
        render();
      }
      return;
    }
    if (btn.dataset.tlGzoom !== undefined) {
      const nextGz = btn.dataset.tlGzoom === "0" ? false : (btn.dataset.tlGzoom === "1" ? true : !S.tlGapZoom);
      if (nextGz !== S.tlGapZoom || (btn.dataset.tlGzoom !== "0" && btn.dataset.tlGzoom !== "1")) {
        S.tlGapZoom = nextGz;
        clearTimelineHoverState();
        saveTimelinePrefs();
        render();
      }
      return;
    }

    if (btn.dataset.hudCtxScale) {
      const nextScale = btn.dataset.hudCtxScale === "1m" ? "1m" : "500k";
      await callTool("set_quota_config", { hud_ctx_scale: nextScale });
      showToast(`浮条上下文尺度设为 ${nextScale === "1m" ? "1M 模型上限" : "500K 自动压缩线"}`);
      return;
    }
    if (btn.dataset.hudPillItem) {
      const key = btn.dataset.hudPillItem;
      const order = ["q5", "q1", "ctx", "tps", "io", "eta", "next"];
      const curRaw = S.snap?.config?.hud_pill_items;
      const curSet = new Set(Array.isArray(curRaw) && curRaw.length ? curRaw : ["q5", "q1", "ctx", "tps", "io"]);
      if (curSet.has(key)) {
        if (curSet.size <= 1) {
          showToast("外显条至少保留 1 项显示内容");
          return;
        }
        curSet.delete(key);
      } else {
        curSet.add(key);
      }
      const nextItems = order.filter((k) => curSet.has(k));
      await callTool("set_quota_config", { hud_pill_items: nextItems });
      showToast(`已更新浮条外显项（${nextItems.length}/7 项）`);
      return;
    }
    if (btn.dataset.hudCompactIdle) {
      const next = !(S.snap?.config?.hud_compact_idle !== false);
      await callTool("set_quota_config", { hud_compact_idle: next });
      showToast(next ? "已开启浮条空闲紧凑收起" : "已关闭空闲紧凑（固定显示全部项）");
      return;
    }
    if (btn.dataset.hudAvoidPlugin) {
      const next = !(S.snap?.config?.hud_avoid_plugin_page !== false);
      await callTool("set_quota_config", { hud_avoid_plugin_page: next });
      showToast(next ? "已开启额度监控顶栏避让" : "已关闭顶栏自动避让");
      return;
    }
    if (btn.dataset.usableFloor) {
      const vf = Number(btn.dataset.usableFloor) >= 0.04 ? 0.05 : 0.01;
      await callTool("set_quota_config", { usable_floor: vf });
      showToast(`可用门槛已设为 ≥${Math.round(vf * 100)}%`);
      return;
    }
    if (btn.dataset.autoResetCheck) {
      const next = !(S.snap?.config?.auto_reset_check !== false);
      await callTool("set_quota_config", { auto_reset_check: next });
      showToast(next ? "已开启静默 Reset 检查" : "已关闭静默 Reset 检查");
      return;
    }
    if (btn.dataset.notifyToggle) {
      const next = !Boolean(S.snap?.config?.notify_enabled);
      await callTool("set_quota_config", { notify_enabled: next });
      showToast(next ? "已开启低余量/回血温和提醒" : "已关闭提醒");
      return;
    }
    if (btn.dataset.guardToggle) {
      const next = !Boolean(S.snap?.config?.low_quota_guard);
      await callTool("set_quota_config", { low_quota_guard: next });
      showToast(next ? "已开启低额度护栏" : "已关闭低额度护栏");
      return;
    }
    if (btn.dataset.langSet) {
      S.lang = btn.dataset.langSet;
      render();
      app.callServerTool({ name: "save_ui_prefs", arguments: { lang: S.lang } }).catch(() => {});
      return;
    }
    if (btn.dataset.statusFilter) {
      S.statusFilter = btn.dataset.statusFilter;
      render();
      return;
    }
    if (btn.dataset.calFilter) {
      S.calEventFilter = btn.dataset.calFilter === "unlock" ? "unlock" : "all";
      render();
      app.callServerTool({ name: "save_ui_prefs", arguments: { cal_event_filter: S.calEventFilter } }).catch(() => {});
      return;
    }
    if (btn.dataset.hudSideFollow) {
      const nextFollow = !(S.snap?.config?.hud_side_follow !== false);
      await callTool("set_quota_config", { hud_side_follow: nextFollow });
      showToast(nextFollow ? "已开启侧边对话 /btw 自动跟随" : "已固定外显条仅显示主对话");
      return;
    }
    if (btn.dataset.pricingMode) {
      S.pricingMode = btn.dataset.pricingMode;
      await callTool("set_quota_config", { pricing_mode: S.pricingMode });
      showToast(`计价口径设为 ${btn.dataset.pricingMode === "standard" ? "正式定价" : btn.dataset.pricingMode === "promo" ? "Promo优惠价" : "自动切换"}`);
      if (S.timelineOpen) fetchTimeline(false);
      return;
    }
    if (btn.dataset.cacheTtl) {
      S.cacheTtlSec = Number(btn.dataset.cacheTtl);
      await callTool("set_quota_config", { cache_ttl_sec: S.cacheTtlSec });
      showToast(`缓存窗口设为 ${S.cacheTtlSec <= 300 ? "5m 严格" : "1h 告警"}`);
      if (S.timelineOpen) fetchTimeline(false);
      return;
    }
    if (btn.dataset.pollSet) {
      const sec = Number(btn.dataset.pollSet);
      await callTool("set_quota_config", { poll_interval: sec });
      showToast(sec === 0 ? "已设为仅手动同步（关闭自动轮询）" : `活跃任务同步间隔设为 ${sec / 60}m`);
      return;
    }
    if (btn.dataset.calHorizon) {
      S.calHorizon = btn.dataset.calHorizon === "14d" ? "14d" : "7d";
      render();
      app.callServerTool({ name: "save_ui_prefs", arguments: { cal_horizon: S.calHorizon } }).catch(() => {});
      return;
    }
    if (btn.dataset.sortMode) {
      S.sortMode = btn.dataset.sortMode;
      S.sortDirty = true;
      render();
      app.callServerTool({ name: "save_ui_prefs", arguments: { sort_mode: S.sortMode } }).catch(() => {});
      return;
    }
    if (btn.dataset.copyKey && !S.privacyMode) {
      const target = findAcctByKey(btn.dataset.copyKey);
      if (target) {
        const ok = await safeCopyText(target.email);
        showToast(ok ? "已复制账号邮箱" : "复制失败");
      }
      return;
    }
    if (btn.dataset.pinKey !== undefined || btn.dataset.pinIdx !== undefined) {
      const target = btn.dataset.pinKey
        ? findAcctByKey(btn.dataset.pinKey)
        : S.acctList[Number(btn.dataset.pinIdx)];
      if (target) await callTool("set_account_meta", { email: target.email, pinned: !target.pinned });
      return;
    }
    if ((btn.dataset.aliasKey !== undefined || btn.dataset.aliasIdx !== undefined) && !S.privacyMode) {
      const target = btn.dataset.aliasKey
        ? findAcctByKey(btn.dataset.aliasKey)
        : S.acctList[Number(btn.dataset.aliasIdx)];
      if (target) {
        QMMotion.rememberTrigger(btn);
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
    if (btn.dataset.delKey !== undefined || btn.dataset.delIdx !== undefined) {
      const target = btn.dataset.delKey
        ? findAcctByKey(btn.dataset.delKey)
        : S.acctList[Number(btn.dataset.delIdx)];
      if (!target) return;
      const email = target.email;
      if (S.confirmDelEmail === email) {
        S.confirmDelEmail = "";
        S.confirmDel = null;
        await callTool("remove_quota_account", { email });
      } else {
        S.confirmDelEmail = email;
        render();
        setTimeout(() => { if (S.confirmDelEmail === email) { S.confirmDelEmail = ""; render(); } }, 3000);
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
      if (Number.isInteger(idx)) updateTimelineHover(S.timelinePinnedIdx === idx ? -1 : idx, true);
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
    const ok = await safeCopyText(url);
    showToast(ok ? copyToast : url);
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
      QMMotion.closeModalWithExit(() => {
        S.aliasModalEmail = "";
        S.updateModalOpen = false;
        S.resetModalOpen = false;
        render();
      });
      return;
    }
    if (btn?.id === "btn-reset-refresh") {
      await fetchResetResearch(true, S.resetSelectedId);
      return;
    }
    if (btn?.id === "btn-reset-propagate") {
      await propagateResetToAllNow();
      return;
    }
    if (btn?.id === "btn-reset-revert") {
      await revertResetPropagationNow();
      return;
    }
    if (btn?.dataset?.resetPick) {
      S.resetNotice = "";
      await fetchResetResearch(false, btn.dataset.resetPick);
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
    if (btn?.id === "btn-agy-check") {
      await checkAgyCliUpdate(true, false);
      return;
    }
    if (btn?.id === "btn-agy-apply") {
      await applyAgyCliUpdateNow();
      return;
    }
    if (btn?.id === "btn-upd-proxy-save") {
      const inp = document.getElementById("upd-proxy-input");
      await saveProxyConfig(inp ? inp.value : S.proxyInputDraft, true);
      return;
    }
    if (btn?.dataset?.resetPropOne) {
      const match = findAcctByKey(btn.dataset.resetPropOne);
      const em = match ? match.email : btn.dataset.resetPropOne;
      S.resetPropagating = true;
      renderModals();
      try {
        const res = await app.callServerTool({
          name: "propagate_global_reset",
          arguments: { reset_id: String(S.resetSelectedId || ""), force_fetch: false, emails: [em] }
        });
        const sc = res?.structuredContent;
        if (sc?.ok) {
          if (sc.snapshot) applySnapshot({ structuredContent: sc.snapshot });
          S.resetData = { ...(S.resetData || {}), official: sc.official || S.resetData?.official, audit: sc.audit || S.resetData?.audit };
          showToast(sc.message || "已应用单号 Reset 推算");
        } else {
          S.resetErr = sc?.error || "单号扩散失败";
        }
      } finally {
        S.resetPropagating = false;
        render();
      }
      return;
    }
    if (btn?.dataset?.resetRevOne) {
      const match = findAcctByKey(btn.dataset.resetRevOne);
      const em = match ? match.email : btn.dataset.resetRevOne;
      S.resetPropagating = true;
      renderModals();
      try {
        const res = await app.callServerTool({
          name: "revert_global_reset_propagation",
          arguments: { reset_id: "", emails: [em] }
        });
        const sc = res?.structuredContent;
        if (sc?.ok) {
          if (sc.snapshot) applySnapshot({ structuredContent: sc.snapshot });
          S.resetData = { ...(S.resetData || {}), official: sc.official || S.resetData?.official, audit: sc.audit || S.resetData?.audit };
          showToast("已撤销该账号推算");
        } else {
          S.resetErr = sc?.error || "单号撤销失败";
        }
      } finally {
        S.resetPropagating = false;
        render();
      }
      return;
    }
    if (btn?.id === "btn-agy-copy") {
      const cmd = agyInstallCmd(S.agyUpdateInfo || S.snap?.agy_cli);
      const ok = await safeCopyText(cmd);
      if (ok) {
        S.agyCopiedUntil = Date.now() + 1700;
        clearTimeout(agyCopyTimer);
        renderModals();
        showToast("已复制 agy 更新命令到剪贴板");
        agyCopyTimer = setTimeout(() => {
          S.agyCopiedUntil = 0;
          if (S.updateModalOpen) renderModals();
        }, 1750);
      } else {
        S.agyUpdateErr = `请手动复制命令：${cmd}`;
        renderModals();
      }
      return;
    }
    if (btn?.id === "btn-upd-copy") {
      const cmd = updateInstallCmd(S.updateInfo);
      const ok = await safeCopyText(cmd);
      if (ok) {
        S.updCopiedUntil = Date.now() + 1700;
        clearTimeout(updCopyTimer);
        renderModals();
        showToast("已复制更新命令到剪贴板");
        updCopyTimer = setTimeout(() => {
          S.updCopiedUntil = 0;
          if (S.updateModalOpen) renderModals();
        }, 1750);
      } else {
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
      QMMotion.closeModalWithExit(() => {
        S.aliasModalEmail = "";
        renderModals();
      });
      await callTool("set_account_meta", { email, alias: val });
      showToast("备注已保存");
    }
  });

  root.addEventListener("input", (e) => {
    if (e.target?.id === "settings-proxy-input") {
      S.proxyInputDraft = e.target.value;
      S.proxyDirty = true;
    } else if (e.target?.id === "acct-search-input") {
      S.searchQuery = e.target.value;
      render();
      const inp = document.getElementById("acct-search-input");
      if (inp) { inp.focus?.(); inp.setSelectionRange?.(inp.value.length, inp.value.length); }
    }
  });

  modalRoot.addEventListener("input", (e) => {
    if (e.target?.id === "upd-proxy-input") {
      S.proxyInputDraft = e.target.value;
      S.proxyDirty = true;
    }
  });

  // Keyboard arrow navigation across segmented controls (matches pointer spring glide)
  root.addEventListener("keydown", (e) => {
    if (e.target?.id === "settings-proxy-input" && e.key === "Enter") {
      e.preventDefault();
      document.getElementById("btn-proxy-save")?.click();
      return;
    }
    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight" && e.key !== "Home" && e.key !== "End") return;
    const btn = e.target?.closest?.("button");
    const grp = btn?.closest?.("[data-seg-group]");
    if (!btn || !grp || typeof grp.querySelectorAll !== "function") return;
    const itemSel = grp.dataset?.segItem ? grp.dataset.segItem : "button:not(:disabled)";
    const items = [...grp.querySelectorAll(itemSel)].filter((el) => !el.disabled);
    const idx = items.indexOf(btn);
    if (idx < 0 || items.length < 2) return;
    e.preventDefault();
    let nextIdx = idx;
    if (e.key === "ArrowRight") nextIdx = (idx + 1) % items.length;
    else if (e.key === "ArrowLeft") nextIdx = (idx - 1 + items.length) % items.length;
    else if (e.key === "Home") nextIdx = 0;
    else if (e.key === "End") nextIdx = items.length - 1;
    const nextBtn = items[nextIdx];
    if (nextBtn) {
      nextBtn.focus?.();
      nextBtn.click?.();
    }
  });

  modalRoot.addEventListener("keydown", (e) => {
    if (e.key === "Tab") {
      QMMotion.trapModalFocus(e);
      e.stopPropagation?.();
    }
    if (e.target.id === "upd-proxy-input" && e.key === "Enter") {
      e.preventDefault();
      document.getElementById("btn-upd-proxy-save")?.click();
      return;
    }
    if (e.target.id === "alias-input") {
      if (e.key === "Enter") { e.preventDefault(); document.getElementById("btn-alias-save")?.click(); }
      else if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation?.();
        QMMotion.closeModalWithExit(() => {
          S.aliasModalEmail = "";
          renderModals();
        });
      }
    }
  });

  window.addEventListener("keydown", (e) => {
    if (anyModalOpen()) {
      if (e.key === "Tab") QMMotion.trapModalFocus(e);
      if (e.key === "Escape") {
        e.preventDefault();
        QMMotion.closeModalWithExit(() => {
          S.aliasModalEmail = "";
          S.updateModalOpen = false;
          S.resetModalOpen = false;
          render();
        });
      }
      return;
    }
    if (e.key === "Escape" && S.settingsOpen) {
      e.preventDefault();
      S.settingsOpen = false;
      render();
      return;
    }
    // Single-key shortcuts outside inputs / modifier combos
    const tag = String(e.target?.tagName || "").toUpperCase();
    if (e.ctrlKey || e.metaKey || e.altKey || tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return;
    const k = String(e.key || "").toLowerCase();
    if (k === "r") document.getElementById("btn-refresh")?.click();
    else if (k === "p") document.getElementById("btn-privacy")?.click();
    else if (k === "f") {
      S.viewMode = S.viewMode === "focus" ? "all" : "focus";
      S.viewDirty = true;
      render();
      app.callServerTool({ name: "save_ui_prefs", arguments: { view_mode: S.viewMode } }).catch(() => {});
    } else if (k === "t") document.getElementById("btn-tl-toggle")?.click();
    else if (k === "s") document.getElementById("btn-settings")?.click();
  });

  function onHostContext(ctx) {
    if (!ctx) return;
    if (ctx.theme === "dark" || ctx.theme === "light") S.hostTheme = ctx.theme;
    applyTheme(true);
    if (S.snap) render();
  }

  try {
    window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => {
      if (S.themeMode === "auto") {
        applyTheme(true);
        render();
      }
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
    setInterval(() => { if (!document.hidden) pollSnapshot(); }, 2500);
    setInterval(() => { if (!document.hidden) tickClocks(); }, 1000);
    document.addEventListener("visibilitychange", () => { if (!document.hidden) pollSnapshot(); });
    window.addEventListener("focus", () => { pollSnapshot(); });
  })().catch((e) => {
    S.err = String(e?.message || e);
    render();
  });
})();
