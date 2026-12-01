"""Quota pool analytics, burn-rate smoothing, snapshot generation, and text summaries."""
from __future__ import annotations

import time
from typing import Any

from .constants import (
    CONV_SPAN_RETENTION_SEC,
    EXHAUSTED_THRESHOLD,
    FULL_THRESHOLD,
    HISTORY_RETENTION_SEC,
    MAX_ACCOUNT_SPANS,
    MAX_CONV_ACCOUNTS,
    MAX_HISTORY_POINTS,
    SPAN_MERGE_GAP_SEC,
    TIMELINE_SPAN_RETENTION_SEC,
    WEEKLY_DETECT_THRESHOLD_SEC,
    WEEKLY_LIMIT_THRESHOLD,
    clean_avatar,
    is_gemini_label,
)
from .storage import load_state


def _raw_pool_summary(families: dict[str, dict[str, Any]]) -> tuple[float, float, str] | None:
    if not families:
        return None
    fams = list(families.values())
    frac = min(float(f.get("fraction", 0.0)) for f in fams)
    resets = [float(f.get("reset", 0.0)) for f in fams if f.get("reset")]
    reset = min(resets) if resets else 0.0
    win = "weekly" if any(f.get("window") == "weekly" for f in fams) else "5h"
    return (frac, reset, win)


def record_history(acct: dict[str, Any], now: float) -> None:
    """Record significant quota transitions into bounded account history."""
    summary = _raw_pool_summary(acct.get("families", {}))
    if not summary:
        return
    hist: list[dict[str, Any]] = acct.setdefault("history", [])
    sample = {"ts": int(now), "g": round(summary[0], 4), "gr": int(summary[1]), "gw": summary[2]}

    should_append = True
    if hist:
        last = hist[-1]
        changed = (
            "g" not in last
            or abs(summary[0] - float(last.get("g", 1))) >= 0.005
            or int(summary[1]) != int(last.get("gr", 0))
            or summary[2] != last.get("gw")
        )
        should_append = changed or (now - float(last.get("ts", 0))) >= 1800

    if should_append:
        hist.append(sample)
        cutoff = int(now - HISTORY_RETENTION_SEC)
        if len(hist) > MAX_HISTORY_POINTS or (hist and hist[0].get("ts", 0) < cutoff):
            hist[:] = [pt for pt in hist if pt.get("ts", 0) >= cutoff][-MAX_HISTORY_POINTS:]


def record_active_span(st: dict[str, Any], email: str, now: float) -> None:
    """Record or extend the active-account time span for accurate token log attribution."""
    if not email:
        return
    ts_i = int(now)
    spans: list[dict[str, Any]] = st.setdefault("spans", [])
    if spans:
        last = spans[-1]
        if last.get("email") == email and ts_i >= int(last.get("start") or 0) and (ts_i - int(last.get("end") or 0)) <= SPAN_MERGE_GAP_SEC:
            last["end"] = max(int(last.get("end") or ts_i), ts_i)
        else:
            if int(last.get("end") or 0) > ts_i:
                last["end"] = ts_i
            spans.append({"email": email, "start": ts_i, "end": ts_i})
    else:
        spans.append({"email": email, "start": ts_i, "end": ts_i})

    cutoff = ts_i - TIMELINE_SPAN_RETENTION_SEC
    if len(spans) > MAX_ACCOUNT_SPANS or (spans and int(spans[0].get("end") or 0) < cutoff):
        spans[:] = [sp for sp in spans if int(sp.get("end") or 0) >= cutoff][-MAX_ACCOUNT_SPANS:]


def record_conv_account_span(st: dict[str, Any], cid: str, email: str, now: float) -> None:
    """Record or extend per-conversation active account ownership spans from hook payloads."""
    cid_s = str(cid or "").strip()
    em = str(email or "").strip()
    if not cid_s or not em:
        return
    ts_i = int(now)
    conv_map: dict[str, list[list[Any]]] = st.setdefault("conv_accounts", {})
    segs = conv_map.setdefault(cid_s, [])
    if segs:
        last = segs[-1]
        if last[2] == em and ts_i >= int(last[0]) and (ts_i - int(last[1])) <= SPAN_MERGE_GAP_SEC:
            last[1] = max(int(last[1]), ts_i)
        else:
            if int(last[1]) > ts_i:
                last[1] = ts_i
            segs.append([ts_i, ts_i, em])
    else:
        segs.append([ts_i, ts_i, em])

    cutoff = ts_i - CONV_SPAN_RETENTION_SEC
    segs[:] = [s for s in segs if int(s[1]) >= cutoff][-40:]
    if not segs:
        conv_map.pop(cid_s, None)

    if len(conv_map) > MAX_CONV_ACCOUNTS:
        ordered = sorted(conv_map.items(), key=lambda kv: int(kv[1][-1][1]) if kv[1] else 0)
        for drop_cid, _ in ordered[: len(conv_map) - MAX_CONV_ACCOUNTS]:
            conv_map.pop(drop_cid, None)


def compute_burn(acct: dict[str, Any], eff_pool: dict[str, Any] | None, now: float) -> dict[str, Any] | None:
    """Compute smoothed burn rate (%/h) and depletion ETA while avoiding cold-start spikes."""
    if (
        not eff_pool
        or eff_pool.get("is_weekly_out")
        or eff_pool.get("is_refreshed")
        or float(eff_pool.get("fraction") or 0.0) <= EXHAUSTED_THRESHOLD
    ):
        return None

    reset = float(eff_pool["reset"])
    frac = float(eff_pool["fraction"])
    hist = acct.get("history") or []
    pts = [
        (float(h["ts"]), float(h["g"]))
        for h in hist
        if "g" in h and (not reset or abs(int(h.get("gr") or 0) - int(reset)) <= 120)
    ]

    rate_per_hour = 0.0
    if len(pts) >= 3:
        # 仅取最近一段单调周期，排除重置跳变；窗口 >=5 分钟防瞬时尖刺
        seg = [pts[0]]
        for pt in pts[1:]:
            seg = [pt] if pt[1] > seg[-1][1] + 0.15 else [*seg, pt]
        if len(seg) >= 3:
            win_start = seg[-1][0] - 1800.0
            recent = [p for p in seg if p[0] >= win_start]
            if len(recent) < 3 or (recent[-1][0] - recent[0][0]) < 300.0:
                recent = seg
            t0, f0 = recent[0]
            t1, f1 = recent[-1]
            dt_sec = t1 - t0
            df = f0 - f1
            if dt_sec >= 300.0 and df >= 0.015:
                rate_per_hour = min(0.95, df / (dt_sec / 3600.0))

    eta_ms = None
    if rate_per_hour > 0.005 and frac > EXHAUSTED_THRESHOLD:
        eta_ms = int((now + (frac / rate_per_hour) * 3600.0) * 1000)

    return {
        "rate_per_hour": round(rate_per_hour, 4),
        "eta_deplete_ms": eta_ms,
        "sample_count": len(pts),
    }


def effective_pool(acct: dict[str, Any], now: float) -> dict[str, Any] | None:
    """Resolve effective Gemini quota pool with auto-refresh and weekly-lock cascading."""
    fams = [f for k, f in (acct.get("families") or {}).items() if is_gemini_label(f.get("label") or k)]
    if not fams:
        return None

    frac: float | None = None
    reset = 0.0
    updated = 0.0
    is_weekly = False
    for fam in fams:
        ff = float(fam.get("fraction") or 0.0)
        fr = float(fam.get("reset") or 0.0)
        fu = float(fam.get("updated") or 0.0)
        fw = fam.get("window") == "weekly" or (fr > 0 and fu > 0 and (fr - fu) > WEEKLY_DETECT_THRESHOLD_SEC)
        if frac is None or ff < frac:
            frac = ff
            is_weekly = fw
        elif ff == frac and fw:
            is_weekly = True
        if fr and (not reset or fr < reset):
            reset = fr
        if fu > updated:
            updated = fu

    raw_frac = 0.0 if frac is None else frac
    is_refreshed = bool(reset and reset <= now and raw_frac < FULL_THRESHOLD)
    eff_frac = 1.0 if is_refreshed else raw_frac

    wi = acct.get("weekly_info")
    wi_locked = bool(wi and float(wi.get("reset") or 0) > now and float(wi.get("fraction", 1.0)) <= WEEKLY_LIMIT_THRESHOLD)
    is_weekly_out = bool((is_weekly and reset > now and eff_frac <= WEEKLY_LIMIT_THRESHOLD) or wi_locked)
    if is_weekly_out:
        raw_frac = 0.0
        eff_frac = 0.0
        is_weekly = True
        is_refreshed = False
        if wi and float(wi.get("reset") or 0) > now:
            reset = float(wi["reset"])

    return {
        "fraction": round(eff_frac, 4),
        "raw_fraction": round(raw_frac, 4),
        "reset": reset,
        "reset_ms": int(reset * 1000),
        "updated_ms": int(updated * 1000),
        "window": "weekly" if is_weekly else "5h",
        "is_refreshed": is_refreshed,
        "is_weekly_out": is_weekly_out,
    }


def account_status(gem_pool: dict[str, Any] | None) -> str:
    """Map an evaluated Gemini pool into its coarse readiness state."""
    if not gem_pool:
        return "unknown"
    if gem_pool["is_weekly_out"]:
        return "week_locked"
    if gem_pool["fraction"] <= EXHAUSTED_THRESHOLD:
        return "exhausted"
    if gem_pool["window"] == "weekly" and not gem_pool["is_refreshed"]:
        return "weekly_limit"
    if gem_pool["is_refreshed"] or gem_pool["fraction"] >= FULL_THRESHOLD:
        return "refreshed"
    if gem_pool["fraction"] <= 0.20:
        return "low"
    return "ready"


def dispatch_score(acct_snap: dict[str, Any]) -> float:
    """Rank accounts for smart scheduling recommendation."""
    st = acct_snap["status"]
    if st == "week_locked":
        return -1000.0
    if st == "exhausted":
        return -500.0
    gem = (acct_snap.get("pools") or {}).get("gemini")
    if not gem:
        return -900.0
    frac = float(gem["fraction"])
    if st == "weekly_limit":
        return 100.0 + frac * 100.0
    score = 500.0 + frac * 300.0
    if acct_snap.get("is_current"):
        score += 18.0
    if acct_snap.get("pinned"):
        score += 10.0
    if gem.get("is_refreshed") or frac >= FULL_THRESHOLD:
        score += 40.0
    return score


def _fmt_dh(sec: float) -> str:
    total = max(0, int(sec))
    d, rem = divmod(total, 86400)
    h, m = rem // 3600, (rem % 3600) // 60
    if d > 0 or h > 0:
        return f"{d}d {h}h"
    return f"0d 0h {m}m" if m > 0 else "<1m"


def get_snapshot(st: dict[str, Any] | None = None, now: float | None = None) -> dict[str, Any]:
    """Assemble the complete frontend/MCP snapshot from persisted state."""
    st = st or load_state()
    cur_ts = time.time() if now is None else float(now)
    now_ms = int(cur_ts * 1000)
    accounts: list[dict[str, Any]] = []

    for email, acct in st["accounts"].items():
        ep = effective_pool(acct, cur_ts)
        status_code = account_status(ep)
        pools_snap: dict[str, Any] = {}
        if ep:
            ep_out = dict(ep)
            ep_out.pop("reset", None)
            ep_out["burn"] = compute_burn(acct, ep, cur_ts)
            pools_snap["gemini"] = ep_out

        wi = acct.get("weekly_info")
        wi_snap = None
        if wi and float(wi.get("reset") or 0) > cur_ts:
            wi_snap = {
                "fraction": float(wi.get("fraction", 0.0)),
                "reset_ms": int(float(wi.get("reset") or 0) * 1000),
                "updated_ms": int(float(wi.get("updated") or 0) * 1000),
            }

        alias = acct.get("alias") or ""
        acct_snap: dict[str, Any] = {
            "email": email,
            "alias": alias,
            "display_name": alias or email.split("@")[0],
            "pinned": bool(acct.get("pinned", False)),
            "avatar": clean_avatar(acct.get("avatar")),
            "plan": acct.get("plan", ""),
            "is_current": email == st.get("current"),
            "status": status_code,
            "weekly_info": wi_snap,
            "last_seen_ms": int((acct.get("last_seen") or 0) * 1000),
            "first_seen_ms": int((acct.get("first_seen") or 0) * 1000),
            "pools": pools_snap,
        }
        acct_snap["dispatch_score"] = round(dispatch_score(acct_snap), 1)
        accounts.append(acct_snap)

    ready_count = sum(1 for a in accounts if a["status"] not in ("week_locked", "exhausted", "unknown"))
    week_locked_count = sum(1 for a in accounts if a["status"] == "week_locked")
    gem_accts = [a for a in accounts if "gemini" in a["pools"]]
    gem_cap = sum(0.0 if a["status"] == "week_locked" else float(a["pools"]["gemini"]["fraction"]) for a in gem_accts)
    gem_max = len(gem_accts)
    gem_pct = round((gem_cap / gem_max * 100.0) if gem_max else 0.0, 1)

    next_reset: dict[str, Any] | None = None
    for a in accounts:
        if a["status"] == "week_locked":
            continue
        gp = a["pools"].get("gemini")
        if gp and gp["window"] != "weekly" and gp["reset_ms"] > now_ms and gp["raw_fraction"] < FULL_THRESHOLD:
            if not next_reset or gp["reset_ms"] < next_reset["reset_ms"]:
                next_reset = {
                    "email": a["email"],
                    "display_name": a["display_name"],
                    "reset_ms": gp["reset_ms"],
                    "is_weekly": False,
                }
    if not next_reset:
        for a in accounts:
            wi = a.get("weekly_info")
            wr = wi["reset_ms"] if wi else 0
            if wr > now_ms and (not next_reset or wr < next_reset["reset_ms"]):
                next_reset = {
                    "email": a["email"],
                    "display_name": a["display_name"],
                    "reset_ms": wr,
                    "is_weekly": True,
                }

    ranked = sorted(accounts, key=lambda x: x["dispatch_score"], reverse=True)
    usable = [a for a in ranked if a["status"] not in ("week_locked", "exhausted", "unknown")]
    recommended = (
        {
            "email": usable[0]["email"],
            "display_name": usable[0]["display_name"],
            "fraction": usable[0]["pools"]["gemini"]["fraction"],
            "is_current": usable[0]["is_current"],
        }
        if usable
        else None
    )
    backups = [a for a in usable if not a["is_current"]]
    recommended_backup = (
        {
            "email": backups[0]["email"],
            "display_name": backups[0]["display_name"],
            "fraction": backups[0]["pools"]["gemini"]["fraction"],
        }
        if backups
        else None
    )

    return {
        "now_ms": now_ms,
        "connected": st.get("connected", False),
        "status_state": st.get("status_state", "connected" if st.get("connected") else "offline"),
        "error": st.get("last_error", ""),
        "last_poll_ms": int((st.get("last_poll") or 0) * 1000),
        "current": st.get("current"),
        "fleet": {
            "total_accounts": len(accounts),
            "ready_accounts": ready_count,
            "week_locked_accounts": week_locked_count,
            "gemini_capacity": round(gem_cap, 2),
            "gemini_max": gem_max,
            "gemini_pct": gem_pct,
            "next_reset": next_reset,
            "recommended": recommended,
            "recommended_backup": recommended_backup,
        },
        "accounts": accounts,
        "config": st["config"],
    }


def summary_text(snap: dict[str, Any]) -> str:
    """Format a compact multi-account plain-text summary for CLI and MCP tool responses."""
    if not snap["accounts"]:
        return "尚未记录任何账号额度。" + (f" 错误：{snap['error']}" if snap["error"] else "")
    now_ms = snap["now_ms"]
    fleet = snap.get("fleet") or {}
    lines = [
        f"额度监控：共 {len(snap['accounts'])} 个账号（可用 {fleet.get('ready_accounts', 0)} · 周锁 {fleet.get('week_locked_accounts', 0)}），"
        f"Gemini 算力 {fleet.get('gemini_capacity', 0):.2f}/{fleet.get('gemini_max', 0)} ({fleet.get('gemini_pct', 0):.0f}%)，"
        f"当前：{snap['current'] or '未知'}"
    ]
    rec = fleet.get("recommended")
    if rec:
        lines.append(f"建议调度：{rec['display_name']}（Gemini 余 {rec['fraction'] * 100:.0f}%）")
    for a in snap["accounts"]:
        parts: list[str] = []
        p = (a.get("pools") or {}).get("gemini")
        if p:
            reset = p["reset_ms"]
            prefix = "周限 " if p["window"] == "weekly" else ""
            if p["is_refreshed"] or (reset and reset <= now_ms):
                state = "推算已刷新" if not a["is_current"] else "已刷新"
            elif reset and reset - now_ms >= 24 * 3600 * 1000:
                state = f"{prefix}{_fmt_dh((reset - now_ms) / 1000)} 后刷新"
            elif reset:
                m = int((reset - now_ms) / 60000)
                state = f"{prefix}{m // 60}h{m % 60:02d}m 后刷新"
            else:
                state = "无刷新时间"
            parts.append(f"5h {p['fraction'] * 100:.0f}%（{state}）")
        wi = a.get("weekly_info")
        if wi and wi.get("reset_ms", 0) > now_ms:
            wk_note = "·周限制" if float(wi.get("fraction", 1.0)) <= WEEKLY_LIMIT_THRESHOLD else ""
            parts.append(f"1w {wi['fraction'] * 100:.0f}%{wk_note}（{_fmt_dh((wi['reset_ms'] - now_ms) / 1000)}）")
        tag = f" [{a['alias']}]" if a.get("alias") else ""
        lines.append(("▶ " if a["is_current"] else "  ") + a["email"] + tag + "：" + "；".join(parts))
    return "\n".join(lines)
