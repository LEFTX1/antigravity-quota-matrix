"""Multi-account and combined token/quota spend, theoretical curve fit, daily rollup, and gap diagnostics."""
from __future__ import annotations

import time
from bisect import bisect_right
from datetime import datetime, timedelta
from typing import Any

from .cache_diag import CAUSE_LABELS, IDX_TO_CAUSE, resolve_pricing_mode
from .constants import (
    CACHE_TTL_HARD_SEC,
    CACHE_TTL_WARN_SEC,
    DEFAULT_GAP_LIMIT,
    SPAN_MERGE_GAP_SEC,
    TIMELINE_RANGES,
)
from .storage import load_state
from .token_log import load_conversation_detail, load_minute_bins, load_token_diagnostics

UNATTRIBUTED_KEY = "__unattributed__"
_ATTR_PAD_BEFORE_SEC = 180
_ATTR_PAD_AFTER_SEC = 180
_DEFAULT_LOAD_MINUTE_BINS = load_minute_bins


def _infer_history_spans(st: dict[str, Any]) -> list[tuple[int, int, str, int]]:
    """Reconstruct contiguous active spans from per-account quota history for legacy records."""
    out: list[tuple[int, int, str, int]] = []
    for email, acct in (st.get("accounts") or {}).items():
        hist = acct.get("history") or []
        if not hist:
            continue
        ts_list = sorted(int(h["ts"]) for h in hist if isinstance(h, dict) and h.get("ts"))
        if not ts_list:
            continue
        seg_start = ts_list[0]
        seg_end = ts_list[0]
        for ts in ts_list[1:]:
            if ts - seg_end <= 1800:
                seg_end = ts
            else:
                out.append((seg_start, seg_end, email, 0))
                seg_start = ts
                seg_end = ts
        out.append((seg_start, seg_end, email, 0))
    return out


def build_account_spans(st: dict[str, Any]) -> list[tuple[int, int, str]]:
    """Merge explicit active spans with historical quota spans into non-overlapping intervals."""
    raw: list[tuple[int, int, str, int]] = []
    for sp in st.get("spans") or []:
        if not isinstance(sp, dict):
            continue
        em = str(sp.get("email") or "").strip()
        s0 = int(sp.get("start") or 0)
        s1 = int(sp.get("end") or 0)
        if em and s0 > 0 and s1 >= s0:
            raw.append((s0, s1, em, 1))

    raw.extend(_infer_history_spans(st))
    if not raw:
        return []

    raw.sort(key=lambda x: (x[0], -x[3], x[1]))
    merged: list[list[Any]] = []  # [start, end, email, priority]

    for s0, s1, em, pri in raw:
        if not merged:
            merged.append([s0, s1, em, pri])
            continue
        prev = merged[-1]
        if prev[2] == em and s0 <= prev[1] + SPAN_MERGE_GAP_SEC:
            prev[1] = max(prev[1], s1)
            prev[3] = max(prev[3], pri)
            continue
        if s0 <= prev[1]:
            if prev[3] > pri:
                s0 = prev[1] + 1
                if s0 > s1:
                    continue
            elif pri > prev[3]:
                prev[1] = s0 - 1
                if prev[0] > prev[1]:
                    merged.pop()
            else:
                mid = (prev[1] + s0) // 2
                prev[1] = mid
                s0 = mid + 1
                if s0 > s1:
                    continue
        merged.append([s0, s1, em, pri])

    return [(int(x[0]), int(x[1]), str(x[2])) for x in merged if int(x[0]) <= int(x[1])]


def attribute_timestamp(ts: int, spans: list[tuple[int, int, str]]) -> str:
    """Map a timestamp to the active account email, or UNATTRIBUTED_KEY outside recorded spans."""
    if not spans:
        return UNATTRIBUTED_KEY
    starts = [sp[0] for sp in spans]
    idx = bisect_right(starts, ts) - 1

    if idx >= 0:
        s0, s1, em = spans[idx]
        if s0 <= ts <= s1:
            return em
        next_s0 = spans[idx + 1][0] if idx + 1 < len(spans) else None
        right_lim = s1 + _ATTR_PAD_AFTER_SEC
        if next_s0 is not None:
            right_lim = min(right_lim, (s1 + next_s0) // 2)
        if ts <= right_lim:
            return em

    if idx + 1 < len(spans):
        ns0, _, nem = spans[idx + 1]
        prev_s1 = spans[idx][1] if idx >= 0 else None
        left_lim = ns0 - _ATTR_PAD_BEFORE_SEC
        if prev_s1 is not None:
            left_lim = max(left_lim, (prev_s1 + ns0) // 2 + 1)
        if ts >= left_lim:
            return nem

    return UNATTRIBUTED_KEY


def attribute_conv_info(
    cid: str,
    ts: int,
    st: dict[str, Any],
    global_spans: list[tuple[int, int, str]],
) -> tuple[str, str]:
    """Resolve (account_key, source) with 4-tier priority: override -> hook_cid -> span -> unattributed."""
    accounts = st.get("accounts") or {}
    ovr = (st.get("conv_account_overrides") or {}).get(cid)
    if ovr and ovr in accounts:
        return str(ovr), "override"

    conv_segs = (st.get("conv_accounts") or {}).get(cid) or []
    valid_segs = [
        (int(s[0]), int(s[1]), str(s[2]))
        for s in conv_segs
        if isinstance(s, (list, tuple)) and len(s) >= 3 and str(s[2]) in accounts
    ]
    if valid_segs:
        valid_segs.sort(key=lambda x: x[0])
        matched = attribute_timestamp(ts, valid_segs)
        if matched != UNATTRIBUTED_KEY and matched in accounts:
            return matched, "hook_cid"

    ts_match = attribute_timestamp(ts, global_spans)
    if ts_match != UNATTRIBUTED_KEY and ts_match in accounts:
        return ts_match, "timestamp_span"
    return UNATTRIBUTED_KEY, "unattributed"


def attribute_conv_step(
    cid: str,
    ts: int,
    st: dict[str, Any],
    global_spans: list[tuple[int, int, str]],
) -> str:
    """Resolve account key for one conversation step/bin."""
    key, _ = attribute_conv_info(cid, ts, st, global_spans)
    return key


def _clean_quota_history(hist: list[dict[str, Any]]) -> list[tuple[int, float, int, str]]:
    """Sort account history and strip single-sample weekly-fallback blips during 5h polling."""
    pts: list[tuple[int, float, int, str]] = []
    for h in sorted(
        (x for x in hist if isinstance(x, dict) and x.get("ts") and "g" in x),
        key=lambda x: int(x["ts"]),
    ):
        pts.append((int(h["ts"]), float(h["g"]), int(h.get("gr") or 0), str(h.get("gw") or "5h")))

    if len(pts) < 3:
        return pts

    cleaned: list[tuple[int, float, int, str]] = [pts[0]]
    for i in range(1, len(pts) - 1):
        t0, g0, r0, w0 = cleaned[-1]
        t1, g1, r1, w1 = pts[i]
        t2, g2, r2, w2 = pts[i + 1]
        if (
            w1 == "weekly"
            and w0 == "5h"
            and w2 == "5h"
            and (t2 - t0) <= 3600
            and r0
            and r2
            and abs(r2 - r0) <= 180
        ):
            continue
        cleaned.append((t1, g1, r1, w1))
    cleaned.append(pts[-1])
    return cleaned


def _extract_quota_deltas(acct: dict[str, Any]) -> list[tuple[int, int, float]]:
    """Extract monotonic 5h quota consumption intervals (t0, t1, pct_spent) without bounce double-counting."""
    pts = _clean_quota_history(acct.get("history") or [])
    if len(pts) < 2:
        return []
    deltas: list[tuple[int, int, float]] = []
    cycle_low: float | None = None
    low_ts: int = 0
    cycle_r: int = 0
    last_5h_g: float = 0.0
    last_5h_ts: int = 0

    for t1, g1, r1, w1 in pts:
        if w1 != "5h":
            continue
        if cycle_low is None:
            cycle_low = g1
            low_ts = t1
            cycle_r = r1
            last_5h_g = g1
            last_5h_ts = t1
            continue
        if t1 <= last_5h_ts:
            continue
        is_reset = (
            g1 > last_5h_g + 0.15
            or (cycle_r and r1 and abs(r1 - cycle_r) > 180)
        )
        if is_reset:
            cycle_low = g1
            low_ts = t1
            cycle_r = r1
            last_5h_g = g1
            last_5h_ts = t1
            continue
        if g1 < cycle_low:
            dg = cycle_low - g1
            if dg > 0.0001:
                deltas.append((max(low_ts, last_5h_ts), t1, dg * 100.0))
            cycle_low = g1
            low_ts = t1
        if r1 and not cycle_r:
            cycle_r = r1
        last_5h_g = g1
        last_5h_ts = t1
    return deltas


def _smooth_series(values: list[float]) -> list[float]:
    """Apply Gaussian-weighted smoothing across active timeline buckets while keeping long idle zeros exact."""
    n = len(values)
    if n < 3:
        return [round(v, 4) for v in values]
    weights = (-2, 0.12), (-1, 0.22), (0, 0.32), (1, 0.22), (2, 0.12)
    out: list[float] = []
    for i in range(n):
        single_pause = i > 0 and i + 1 < n and values[i - 1] > 0 and values[i + 1] > 0
        if values[i] <= 0 and not single_pause:
            out.append(0.0)
            continue
        w_sum = 0.0
        w_tot = 0.0
        for offset, w in weights:
            j = i + offset
            if 0 <= j < n:
                w_sum += w * values[j]
                w_tot += w
        out.append(round(w_sum / w_tot, 4) if w_tot > 0 else 0.0)
    return out


def _spread_quota_delta_buckets(
    t0: int,
    t1: int,
    pct_spent: float,
    start_ts: int,
    end_ts: int,
    bucket_sec: int,
    n_buckets: int,
) -> list[tuple[int, float]]:
    """Distribute one monotonic quota consumption span across overlapping buckets."""
    if t1 <= start_ts or t0 >= end_ts or pct_spent <= 0:
        return []
    span_dur = max(1, t1 - t0)
    if span_dur > 7200:
        b_idx = (t1 - start_ts) // bucket_sec
        return [(b_idx, pct_spent)] if 0 <= b_idx < n_buckets else []

    out: list[tuple[int, float]] = []
    first_b = max(0, (t0 - start_ts) // bucket_sec)
    last_b = min(n_buckets - 1, (t1 - start_ts) // bucket_sec)
    for b_idx in range(first_b, last_b + 1):
        bs = start_ts + b_idx * bucket_sec
        be = bs + bucket_sec
        ov = max(0, min(t1, be) - max(t0, bs))
        if ov > 0:
            out.append((b_idx, pct_spent * (ov / span_dur)))
    return out


def _build_quota_waterlines(
    accounts: dict[str, Any],
    target_emails: list[str],
    start_ts: int,
    end_ts: int,
    cur_ts: float,
    bucket_sec: int,
    n_buckets: int,
) -> dict[str, list[list[list[float]]]]:
    """Build split-on-reset 5h remaining quota (%) trajectories aligned to bucket indices."""
    out: dict[str, list[list[list[float]]]] = {}
    upper_ts = min(end_ts, int(cur_ts))

    for em in target_emails:
        acct = accounts.get(em) or {}
        pts = list(_clean_quota_history(acct.get("history") or []))
        fams = acct.get("families") or {}
        last_seen = int(acct.get("last_seen") or 0)
        if fams and start_ts <= last_seen <= upper_ts:
            fracs = [float(f.get("fraction", 0.0)) for f in fams.values()]
            resets = [int(f.get("reset", 0) or 0) for f in fams.values() if f.get("reset")]
            is_wk = any(f.get("window") == "weekly" for f in fams.values())
            if fracs and (not pts or last_seen - pts[-1][0] > 60):
                pts.append((last_seen, min(fracs), min(resets) if resets else 0, "weekly" if is_wk else "5h"))

        window_pts = [(t, g, gr, gw) for t, g, gr, gw in pts if (start_ts - 7200) <= t <= upper_ts]
        if not window_pts:
            continue

        raw_segs: list[list[tuple[int, float, int]]] = []
        for t, g, gr, gw in window_pts:
            pct = 0.0 if gw == "weekly" else round(max(0.0, min(100.0, g * 100.0)), 1)
            if not raw_segs:
                raw_segs.append([(t, pct, gr)])
                continue
            prev_t, prev_pct, prev_gr = raw_segs[-1][-1]
            disconnected = (t - prev_t) > 7200
            reset_shifted = prev_gr > 0 and gr > 0 and abs(gr - prev_gr) > 180
            reset_bounced = pct > prev_pct + 15.0
            if disconnected or reset_shifted or reset_bounced:
                raw_segs.append([(t, pct, gr)])
            else:
                raw_segs[-1].append((t, pct, gr))

        clean_segs: list[list[list[float]]] = []
        for seg in raw_segs:
            in_win = [(t, pct) for t, pct, _ in seg if start_ts <= t <= upper_ts]
            if not in_win:
                continue
            bucket_vals: dict[int, float] = {}
            last_b: int | None = None
            last_v: float | None = None
            for t, pct, _ in seg:
                b_idx = (t - start_ts) // bucket_sec
                if b_idx < 0:
                    last_b, last_v = 0, pct
                    continue
                if b_idx >= n_buckets:
                    continue
                if last_b is not None and last_v is not None and b_idx > last_b + 1:
                    span_b = b_idx - last_b
                    for k in range(1, span_b):
                        interp_b = last_b + k
                        if 0 <= interp_b < n_buckets and interp_b not in bucket_vals:
                            bucket_vals[interp_b] = round(last_v + (pct - last_v) * (k / span_b), 1)
                bucket_vals[b_idx] = pct
                last_b, last_v = b_idx, pct
            ordered = [[float(idx), float(val)] for idx, val in sorted(bucket_vals.items())]
            if ordered:
                clean_segs.append(ordered)

        if clean_segs:
            out[em] = clean_segs
    return out


def _token_bin_value(in_t: int, ca_t: int, out_t: int, usd_micros: int, unit: str) -> float:
    if unit == "total":
        return float(in_t + ca_t + out_t)
    if unit == "usd":
        return usd_micros / 1_000_000.0
    return float(in_t + out_t)


def _compute_window_bounds(
    cur_ts: float,
    range_key: str,
    granularity: str,
) -> tuple[int, int, int, int, str]:
    """Compute (win_sec, bucket_sec, start_ts, end_ts, eff_granularity)."""
    win_sec, raw_bucket_sec = TIMELINE_RANGES[range_key]
    eff_gran = granularity if granularity in ("bucket", "day") else ("day" if raw_bucket_sec >= 86400 else "bucket")
    if eff_gran == "day":
        bucket_sec = 86400
        n_days = max(2 if range_key in ("1h", "6h", "24h") else 1, win_sec // 86400)
        cur_dt = datetime.fromtimestamp(cur_ts)
        today_mid = datetime(cur_dt.year, cur_dt.month, cur_dt.day)
        end_dt = today_mid + timedelta(days=1)
        start_dt = end_dt - timedelta(days=n_days)
        start_ts = int(start_dt.timestamp())
        end_ts = int(end_dt.timestamp())
        return end_ts - start_ts, bucket_sec, start_ts, end_ts, "day"

    bucket_sec = raw_bucket_sec if raw_bucket_sec < 86400 else 3600
    end_ts = ((int(cur_ts) // bucket_sec) + 1) * bucket_sec
    start_ts = end_ts - win_sec
    return win_sec, bucket_sec, start_ts, end_ts, "bucket"


def _acct_display(accounts: dict[str, Any], accounts_meta: list[dict[str, Any]], key: str) -> tuple[str, int, bool]:
    if key == UNATTRIBUTED_KEY or key not in accounts:
        return "未归属历史", -1, True
    for m in accounts_meta:
        if m["key"] == key:
            return str(m["display_name"]), int(m["color_idx"]), False
    return str(accounts[key].get("alias") or key.split("@")[0]), 0, False


def _fmt_brief_dur(sec: int) -> str:
    s = max(0, int(sec or 0))
    if s >= 3600:
        h, rem = divmod(s, 3600)
        return f"{h}h{rem // 60}m"
    if s >= 60:
        return f"{s // 60}m{s % 60:02d}s"
    return f"{s}s"


def _fmt_brief_tok(n: int) -> str:
    v = max(0, int(n or 0))
    if v >= 1_000_000:
        return f"{v / 1_000_000:.2f}M".rstrip("0").rstrip(".")
    if v >= 1_000:
        return f"{v / 1_000:.1f}K".rstrip("0").rstrip(".")
    return str(v)


def _extract_span_switches(spans: list[tuple[int, int, str]]) -> list[tuple[int, int, str, str]]:
    """Return account switch transitions (prev_end, next_start, from_email, to_email)."""
    out: list[tuple[int, int, str, str]] = []
    for i in range(len(spans) - 1):
        _, p_end, p_em = spans[i]
        n_start, _, n_em = spans[i + 1]
        if p_em and n_em and p_em != n_em:
            out.append((int(p_end), int(n_start), p_em, n_em))
    return out


def _find_account_switch(
    ts_i: int,
    dt_sec: int,
    switches: list[tuple[int, int, str, str]],
) -> tuple[str, str] | None:
    """Match an account switch occurring between the previous step and ts_i."""
    if not switches or dt_sec <= 0:
        return None
    prev_ts = ts_i - dt_sec
    best: tuple[int, str, str] | None = None
    for p_end, n_start, p_em, n_em in switches:
        if n_start >= prev_ts - 90 and p_end <= ts_i + 90 and prev_ts <= n_start + 60 and ts_i >= p_end - 60:
            dist = abs(ts_i - n_start)
            if best is None or dist < best[0]:
                best = (dist, p_em, n_em)
    return (best[1], best[2]) if best else None


def _build_bucket_diag_notes(events: list[dict[str, Any]]) -> list[str]:
    """Synthesize at most one ultra-short factual hint when cross-conversation patterns occur."""
    if not events:
        return []
    sw_evs = [ev for ev in events if ev.get("switch_from") and ev.get("switch_to")]
    if sw_evs:
        return ["触发原因：本时段发生切换账号（跨账号 KV Cache 不互通）"]
    short_zero_evs = [
        ev for ev in events
        if int(ev.get("ca_t") or 0) == 0
        and 0 < int(ev.get("dt_sec") or 0) <= CACHE_TTL_WARN_SEC
        and ev.get("cause") in ("cold_reload", "cache_evict", "boundary_cut")
    ]
    sim_cids = {str(ev.get("cid") or "") for ev in short_zero_evs if ev.get("cid")}
    if len(sim_cids) >= 2:
        return [f"同窗 {len(sim_cids)} 个对话 ≤5m 内同时 ca=0（未换号，疑似改了全局规则/前缀）"]
    return []


def build_usage_timeline(
    st: dict[str, Any] | None = None,
    scope: str = "all",
    metric: str = "tokens",
    token_unit: str = "fresh",
    range_key: str = "24h",
    granularity: str = "auto",
    now: float | None = None,
) -> dict[str, Any]:
    """Build bucketed actual/theoretical spend, rate, waterline, and cause series."""
    st = st or load_state()
    cur_ts = time.time() if now is None else float(now)
    cfg = st.get("config") or {}
    ttl_sec = max(CACHE_TTL_WARN_SEC, min(CACHE_TTL_HARD_SEC, int(cfg.get("cache_ttl_sec") or CACHE_TTL_HARD_SEC)))
    cfg_pricing_mode, eff_pricing_mode = resolve_pricing_mode(cfg.get("pricing_mode", "auto"), now=cur_ts)

    accounts = st.get("accounts") or {}
    if scope not in ("all", UNATTRIBUTED_KEY) and scope not in accounts:
        scope = "all"
    if metric not in ("tokens", "quota"):
        metric = "tokens"
    if token_unit not in ("fresh", "total", "usd"):
        token_unit = "fresh"
    if range_key not in TIMELINE_RANGES:
        range_key = "24h"
    if granularity not in ("auto", "bucket", "day"):
        granularity = "auto"

    win_sec, bucket_sec, start_ts, end_ts, eff_gran = _compute_window_bounds(cur_ts, range_key, granularity)
    n_buckets = max(1, (end_ts - start_ts) // bucket_sec)

    ordered_emails = sorted(
        accounts.keys(),
        key=lambda em: (float(accounts[em].get("first_seen") or 0.0), em),
    )
    accounts_meta = [
        {
            "key": em,
            "email": em,
            "display_name": (accounts[em].get("alias") or em.split("@")[0]),
            "is_current": em == st.get("current"),
            "color_idx": idx,
        }
        for idx, em in enumerate(ordered_emails)
    ]

    b_total = [0.0] * n_buckets
    b_theo_total = [0.0] * n_buckets
    b_waste_total = [0.0] * n_buckets
    b_fleet_total = [0.0] * n_buckets
    b_by_acct: list[dict[str, float]] = [{} for _ in range(n_buckets)]
    b_calls = [0] * n_buckets
    b_in = [0] * n_buckets
    b_ca = [0] * n_buckets
    b_out = [0] * n_buckets
    b_usd_micros = [0] * n_buckets
    b_theo_in = [0] * n_buckets
    b_theo_ca = [0] * n_buckets
    b_theo_usd_m = [0] * n_buckets
    b_waste_in = [0] * n_buckets
    b_waste_usd_m = [0] * n_buckets
    b_miss_events = [0] * n_buckets
    b_cause_waste: list[dict[str, int]] = [{} for _ in range(n_buckets)]
    b_cause_detail: list[dict[str, list[int]]] = [{} for _ in range(n_buckets)]
    b_anomalies: list[list[dict[str, Any]]] = [[] for _ in range(n_buckets)]
    b_max_mult_x10 = [10] * n_buckets

    fleet_acct_totals: dict[str, float] = {}
    cause_totals: dict[str, list[int]] = {}
    unattrib_cids: set[str] = set()
    quota_spent_in_scope = 0.0

    if metric == "tokens":
        spans = build_account_spans(st)
        if load_minute_bins is not _DEFAULT_LOAD_MINUTE_BINS:
            bins = load_minute_bins(min_ts=start_ts - 60)
            for min_ep, calls, in_t, ca_t, out_t, usd_m in bins:
                ts_mid = min_ep + 30
                if ts_mid < start_ts or ts_mid >= end_ts:
                    continue
                b_idx = (ts_mid - start_ts) // bucket_sec
                if b_idx < 0 or b_idx >= n_buckets:
                    continue
                acct_key = attribute_timestamp(ts_mid, spans)
                if acct_key != UNATTRIBUTED_KEY and acct_key not in accounts:
                    acct_key = UNATTRIBUTED_KEY
                val = _token_bin_value(in_t, ca_t, out_t, usd_m, token_unit)
                b_fleet_total[b_idx] += val
                fleet_acct_totals[acct_key] = fleet_acct_totals.get(acct_key, 0.0) + val
                if scope == "all" or acct_key == scope:
                    b_total[b_idx] += val
                    b_theo_total[b_idx] += val
                    b_by_acct[b_idx][acct_key] = b_by_acct[b_idx].get(acct_key, 0.0) + val
                    b_calls[b_idx] += calls
                    b_in[b_idx] += in_t
                    b_ca[b_idx] += ca_t
                    b_out[b_idx] += out_t
                    b_usd_micros[b_idx] += usd_m
                    b_theo_in[b_idx] += in_t
                    b_theo_ca[b_idx] += ca_t
                    b_theo_usd_m[b_idx] += usd_m
        else:
            diag = load_token_diagnostics(max_ttl_sec=ttl_sec, pricing_mode=cfg_pricing_mode, now=cur_ts)
            switches = _extract_span_switches(spans)
            for cid, cent in (diag.get("conversations") or {}).items():
                for b in cent.get("bins") or []:
                    if not isinstance(b, list) or len(b) < 6:
                        continue
                    min_ep = int(b[0])
                    ts_mid = min_ep + 30
                    if ts_mid < start_ts or ts_mid >= end_ts:
                        continue
                    b_idx = (ts_mid - start_ts) // bucket_sec
                    if b_idx < 0 or b_idx >= n_buckets:
                        continue

                    calls = int(b[1])
                    in_t = int(b[2])
                    ca_t = int(b[3])
                    out_t = int(b[4])
                    act_m = int(b[5])
                    theo_in = int(b[6]) if len(b) > 6 else in_t
                    theo_ca = int(b[7]) if len(b) > 7 else ca_t
                    theo_m = int(b[8]) if len(b) > 8 else act_m
                    waste_in = int(b[9]) if len(b) > 9 else 0
                    waste_m = int(b[10]) if len(b) > 10 else 0
                    miss_ev = int(b[11]) if len(b) > 11 else 0
                    c_idx = int(b[12]) if len(b) > 12 else 0
                    mult_x10 = int(b[13]) if len(b) > 13 else 10
                    cause_key = IDX_TO_CAUSE[c_idx] if 0 <= c_idx < len(IDX_TO_CAUSE) else ""

                    acct_key, _ = attribute_conv_info(cid, ts_mid, st, spans)
                    if acct_key == UNATTRIBUTED_KEY:
                        unattrib_cids.add(cid)

                    val = _token_bin_value(in_t, ca_t, out_t, act_m, token_unit)
                    theo_val = _token_bin_value(theo_in, theo_ca, out_t, theo_m, token_unit)
                    waste_val = max(0.0, val - theo_val)

                    b_fleet_total[b_idx] += val
                    fleet_acct_totals[acct_key] = fleet_acct_totals.get(acct_key, 0.0) + val

                    if scope == "all" or acct_key == scope:
                        b_total[b_idx] += val
                        b_theo_total[b_idx] += theo_val
                        b_waste_total[b_idx] += waste_val
                        b_by_acct[b_idx][acct_key] = b_by_acct[b_idx].get(acct_key, 0.0) + val
                        b_calls[b_idx] += calls
                        b_in[b_idx] += in_t
                        b_ca[b_idx] += ca_t
                        b_out[b_idx] += out_t
                        b_usd_micros[b_idx] += act_m
                        b_theo_in[b_idx] += theo_in
                        b_theo_ca[b_idx] += theo_ca
                        b_theo_usd_m[b_idx] += theo_m
                        b_waste_in[b_idx] += waste_in
                        b_waste_usd_m[b_idx] += waste_m
                        b_miss_events[b_idx] += miss_ev
                        if mult_x10 > b_max_mult_x10[b_idx]:
                            b_max_mult_x10[b_idx] = mult_x10
                        if cause_key and waste_in > 0:
                            bcw = b_cause_waste[b_idx]
                            bcw[cause_key] = bcw.get(cause_key, 0) + waste_in
                            bcd = b_cause_detail[b_idx].setdefault(cause_key, [0, 0, 0])
                            bcd[0] += miss_ev
                            bcd[1] += waste_in
                            bcd[2] += waste_m
                            ct = cause_totals.setdefault(cause_key, [0, 0, 0])
                            ct[0] += miss_ev
                            ct[1] += waste_in
                            ct[2] += waste_m

                conv_title = str(cent.get("title") or cid[:8])
                for aev in cent.get("anomalies") or []:
                    if not isinstance(aev, list) or len(aev) < 10:
                        continue
                    ts_i = int(aev[0])
                    if ts_i < start_ts or ts_i >= end_ts:
                        continue
                    b_idx = (ts_i - start_ts) // bucket_sec
                    if b_idx < 0 or b_idx >= n_buckets:
                        continue
                    acct_key, _ = attribute_conv_info(cid, ts_i, st, spans)
                    if scope != "all" and acct_key != scope:
                        continue
                    c_idx = int(aev[1])
                    cause_k = IDX_TO_CAUSE[c_idx] if 0 <= c_idx < len(IDX_TO_CAUSE) else ""
                    if not cause_k:
                        continue
                    dt_s = int(aev[4])
                    sw = _find_account_switch(ts_i, dt_s, switches) if cause_k in ("cold_reload", "cache_evict", "boundary_cut") else None
                    b_anomalies[b_idx].append(
                        {
                            "cid": cid,
                            "title": conv_title,
                            "account_key": acct_key,
                            "ts_ms": ts_i * 1000,
                            "cause": cause_k,
                            "label": CAUSE_LABELS.get(cause_k, cause_k),
                            "waste_tokens": int(aev[2]),
                            "waste_usd": round(int(aev[3]) / 1_000_000.0, 4),
                            "dt_sec": dt_s,
                            "prev_ctx": int(aev[5]),
                            "in_t": int(aev[6]),
                            "ca_t": int(aev[7]),
                            "mult": round(int(aev[8]) / 10.0, 1),
                            "step_idx": int(aev[9]),
                            "model": str(aev[10] if len(aev) > 10 else ""),
                            "prompt": str(aev[11] if len(aev) > 11 else ""),
                            "prev_model": str(aev[12] if len(aev) > 12 else ""),
                            "switch_from": sw[0] if sw else "",
                            "switch_to": sw[1] if sw else "",
                        }
                    )

        target_quota_emails = ordered_emails if scope == "all" else ([scope] if scope in accounts else [])
        for em in target_quota_emails:
            for t0, t1, pct_spent in _extract_quota_deltas(accounts[em]):
                for _, part in _spread_quota_delta_buckets(t0, t1, pct_spent, start_ts, end_ts, bucket_sec, n_buckets):
                    quota_spent_in_scope += part
    else:
        for em in ordered_emails:
            acct = accounts[em]
            for t0, t1, pct_spent in _extract_quota_deltas(acct):
                spread = _spread_quota_delta_buckets(
                    t0, t1, pct_spent, start_ts, end_ts, bucket_sec, n_buckets
                )
                for b_idx, part in spread:
                    b_fleet_total[b_idx] += part
                    fleet_acct_totals[em] = fleet_acct_totals.get(em, 0.0) + part
                    if scope == "all" or em == scope:
                        b_total[b_idx] += part
                        b_theo_total[b_idx] += part
                        b_by_acct[b_idx][em] = b_by_acct[b_idx].get(em, 0.0) + part
                        quota_spent_in_scope += part

    eff_secs: list[float] = []
    rates: list[float] = []
    theo_rates: list[float] = []
    for i in range(n_buckets):
        bs = start_ts + i * bucket_sec
        be = bs + bucket_sec
        if cur_ts < bs:
            eff_s = float(bucket_sec)
        elif cur_ts < be:
            eff_s = max(60.0, min(float(bucket_sec), cur_ts - bs))
        else:
            eff_s = float(bucket_sec)
        eff_secs.append(eff_s)
        rates.append(b_total[i] / (eff_s / 3600.0) if b_total[i] > 0 else 0.0)
        theo_rates.append(b_theo_total[i] / (eff_s / 3600.0) if b_theo_total[i] > 0 else 0.0)

    smooth_rates = _smooth_series(rates)
    smooth_theo_rates = _smooth_series(theo_rates)

    round_nd = 4 if (metric == "tokens" and token_unit == "usd") else (2 if metric == "quota" else 0)
    buckets_out: list[dict[str, Any]] = []
    cum = 0.0
    theo_cum = 0.0
    waste_cum = 0.0
    active_buckets = 0
    active_sec_sum = 0.0
    peak_rate = 0.0
    peak_at_ms = 0
    latest_rate = 0.0
    latest_theo_rate = 0.0

    for i in range(n_buckets):
        bs = start_ts + i * bucket_sec
        be = bs + bucket_sec
        val = b_total[i]
        tval = b_theo_total[i]
        wval = b_waste_total[i]
        cum += val
        theo_cum += tval
        waste_cum += wval
        rt = rates[i]
        trt = theo_rates[i]
        if val > 0:
            active_buckets += 1
            active_sec_sum += eff_secs[i]
            latest_rate = rt
            latest_theo_rate = trt
            if rt >= peak_rate:
                peak_rate = rt
                peak_at_ms = bs * 1000

        dom_key = ""
        if b_by_acct[i]:
            dom_key = max(b_by_acct[i].items(), key=lambda kv: kv[1])[0]
        top_cause = ""
        if b_cause_waste[i]:
            top_cause = max(b_cause_waste[i].items(), key=lambda kv: kv[1])[0]

        def _rnd(v: float) -> int | float:
            return int(round(v)) if round_nd == 0 else round(v, round_nd)

        rate_nd = 2 if (metric != "tokens" or token_unit == "usd") else 1
        row: dict[str, Any] = {
            "start_ms": bs * 1000,
            "end_ms": be * 1000,
            "total": _rnd(val),
            "cum": _rnd(cum),
            "theo_total": _rnd(tval),
            "theo_cum": _rnd(theo_cum),
            "waste": _rnd(wval),
            "waste_cum": _rnd(waste_cum),
            "rate_per_hour": round(rt, rate_nd),
            "rate_smooth": round(smooth_rates[i], rate_nd),
            "theo_rate_per_hour": round(trt, rate_nd),
            "theo_rate_smooth": round(smooth_theo_rates[i], rate_nd),
            "by_account": {k: _rnd(v) for k, v in b_by_acct[i].items() if v > 0},
            "dominant_key": dom_key,
        }
        if metric == "tokens":
            row["calls"] = b_calls[i]
            row["input"] = b_in[i]
            row["cache"] = b_ca[i]
            row["output"] = b_out[i]
            row["usd"] = round(b_usd_micros[i] / 1_000_000.0, 4)
            row["theo_input"] = b_theo_in[i]
            row["theo_cache"] = b_theo_ca[i]
            row["theo_usd"] = round(b_theo_usd_m[i] / 1_000_000.0, 4)
            row["waste_tokens"] = b_waste_in[i]
            row["waste_usd"] = round(b_waste_usd_m[i] / 1_000_000.0, 4)
            row["miss_events"] = b_miss_events[i]
            row["top_cause"] = top_cause
            row["max_mult"] = round(b_max_mult_x10[i] / 10.0, 1)
            if b_cause_detail[i] and b_waste_in[i] >= 100:
                b_tot_w = max(1, b_waste_in[i])
                row["causes"] = [
                    {
                        "cause": ck,
                        "label": CAUSE_LABELS.get(ck, ck),
                        "events": cv[0],
                        "waste_tokens": cv[1],
                        "waste_usd": round(cv[2] / 1_000_000.0, 4),
                        "pct": round(cv[1] / b_tot_w * 100.0, 1),
                    }
                    for ck, cv in sorted(b_cause_detail[i].items(), key=lambda kv: kv[1][1], reverse=True)
                    if cv[1] >= 100 or cv[1] == b_waste_in[i]
                ]
            if b_anomalies[i]:
                sorted_evs = sorted(
                    b_anomalies[i],
                    key=lambda e: (-int(e.get("waste_tokens") or 0), -int(e.get("ts_ms") or 0)),
                )
                top_evs = sorted_evs[:8]
                row["anomalies"] = top_evs
                row["anomaly_total_count"] = len(sorted_evs)
                notes = _build_bucket_diag_notes(sorted_evs)
                if notes:
                    row["diag_notes"] = notes
        buckets_out.append(row)

    if cur_ts >= start_ts:
        cur_idx = min(n_buckets - 1, max(0, int((cur_ts - start_ts) // bucket_sec)))
        if b_total[cur_idx] > 0:
            latest_rate = rates[cur_idx]
            latest_theo_rate = theo_rates[cur_idx]

    total_spend = sum(b_total)
    total_theo_spend = sum(b_theo_total)
    total_waste_spend = sum(b_waste_total)
    fleet_sum = sum(fleet_acct_totals.values())
    attributed_sum = sum(v for k, v in fleet_acct_totals.items() if k != UNATTRIBUTED_KEY)
    elapsed_win_sec = max(60.0, min(float(win_sec), cur_ts - start_ts))
    active_avg_rate = (total_spend / (active_sec_sum / 3600.0)) if active_sec_sum > 0 else 0.0
    theo_active_avg_rate = (total_theo_spend / (active_sec_sum / 3600.0)) if active_sec_sum > 0 else 0.0
    window_avg_rate = total_spend / (elapsed_win_sec / 3600.0)
    theo_window_avg_rate = total_theo_spend / (elapsed_win_sec / 3600.0)

    meta_map = {m["key"]: m for m in accounts_meta}
    account_shares: list[dict[str, Any]] = []
    for k, v in sorted(fleet_acct_totals.items(), key=lambda kv: kv[1], reverse=True):
        if v <= 0:
            continue
        is_un = k == UNATTRIBUTED_KEY
        m = meta_map.get(k)
        account_shares.append(
            {
                "key": k,
                "email": "" if is_un else k,
                "display_name": "未归属历史" if is_un else (m["display_name"] if m else k.split("@")[0]),
                "color_idx": -1 if is_un else (m["color_idx"] if m else 0),
                "is_unattributed": is_un,
                "value": int(round(v)) if round_nd == 0 else round(v, round_nd),
                "pct": round((v / fleet_sum * 100.0) if fleet_sum > 0 else 0.0, 1),
            }
        )

    tot_calls = sum(b_calls)
    tot_in = sum(b_in)
    tot_ca = sum(b_ca)
    tot_out = sum(b_out)
    tot_usd = sum(b_usd_micros) / 1_000_000.0
    tot_theo_in = sum(b_theo_in)
    tot_theo_ca = sum(b_theo_ca)
    tot_theo_usd = sum(b_theo_usd_m) / 1_000_000.0
    tot_waste_in = sum(b_waste_in)
    tot_waste_usd = sum(b_waste_usd_m) / 1_000_000.0
    tot_miss_events = sum(b_miss_events)
    max_mult = round(max(b_max_mult_x10, default=10) / 10.0, 1)

    handoffs = 0
    prev_dom = ""
    for row in buckets_out:
        dk = str(row.get("dominant_key") or "")
        if dk and dk != UNATTRIBUTED_KEY:
            if prev_dom and dk != prev_dom:
                handoffs += 1
            prev_dom = dk

    target_wl_emails = ordered_emails if scope == "all" else ([scope] if scope in accounts else [])
    quota_waterlines = _build_quota_waterlines(
        accounts,
        target_wl_emails,
        start_ts,
        end_ts,
        cur_ts,
        bucket_sec,
        n_buckets,
    )
    q_spent_pct = round(quota_spent_in_scope, 1)
    per_cycle = (
        round(total_spend / (quota_spent_in_scope / 100.0), 2 if round_nd != 0 else 0)
        if (metric == "tokens" and quota_spent_in_scope >= 3.0 and total_spend > 0)
        else 0.0
    )

    causes_summary: dict[str, dict[str, Any]] = {}
    causes_list: list[dict[str, Any]] = []
    for c_key, c_vals in sorted(cause_totals.items(), key=lambda kv: kv[1][1], reverse=True):
        item = {
            "cause": c_key,
            "label": CAUSE_LABELS.get(c_key, c_key),
            "events": c_vals[0],
            "waste_tokens": c_vals[1],
            "waste_usd": round(c_vals[2] / 1_000_000.0, 2),
            "pct": round((c_vals[1] / tot_waste_in * 100.0) if tot_waste_in > 0 else 0.0, 1),
        }
        causes_summary[c_key] = {k: v for k, v in item.items() if k != "cause"}
        causes_list.append(item)

    return {
        "now_ms": int(cur_ts * 1000),
        "scope": scope,
        "metric": metric,
        "token_unit": token_unit,
        "range_key": range_key,
        "granularity": eff_gran,
        "window_start_ms": start_ts * 1000,
        "window_end_ms": end_ts * 1000,
        "bucket_sec": bucket_sec,
        "rate_unit": "/h",
        "value_unit": (
            "usd"
            if (metric == "tokens" and token_unit == "usd")
            else ("pct" if metric == "quota" else "tokens")
        ),
        "accounts_meta": accounts_meta,
        "account_shares": account_shares,
        "quota_waterlines": quota_waterlines,
        "summary": {
            "total_spend": int(round(total_spend)) if round_nd == 0 else round(total_spend, round_nd),
            "theo_total": int(round(total_theo_spend)) if round_nd == 0 else round(total_theo_spend, round_nd),
            "waste_total": int(round(total_waste_spend)) if round_nd == 0 else round(total_waste_spend, round_nd),
            "waste_pct": round((total_waste_spend / total_spend * 100.0) if total_spend > 0 else 0.0, 1),
            "fleet_total": int(round(fleet_sum)) if round_nd == 0 else round(fleet_sum, round_nd),
            "avg_rate_per_hour": round(active_avg_rate, 2) if round_nd != 0 else round(active_avg_rate, 1),
            "theo_avg_rate_per_hour": (
                round(theo_active_avg_rate, 2) if round_nd != 0 else round(theo_active_avg_rate, 1)
            ),
            "window_avg_rate_per_hour": round(window_avg_rate, 2) if round_nd != 0 else round(window_avg_rate, 1),
            "theo_window_avg_rate_per_hour": (
                round(theo_window_avg_rate, 2) if round_nd != 0 else round(theo_window_avg_rate, 1)
            ),
            "peak_rate_per_hour": round(peak_rate, 2) if round_nd != 0 else round(peak_rate, 1),
            "peak_at_ms": peak_at_ms,
            "latest_rate_per_hour": round(latest_rate, 2) if round_nd != 0 else round(latest_rate, 1),
            "latest_theo_rate_per_hour": round(latest_theo_rate, 2) if round_nd != 0 else round(latest_theo_rate, 1),
            "active_buckets": active_buckets,
            "active_duration_sec": int(round(active_sec_sum)),
            "attributed_pct": round((attributed_sum / fleet_sum * 100.0) if fleet_sum > 0 else 100.0, 1),
            "scope_share_pct": round((total_spend / fleet_sum * 100.0) if fleet_sum > 0 else 0.0, 1),
            "account_handoffs": handoffs,
            "quota_spent_5h_pct": q_spent_pct,
            "tokens_per_full_cycle": per_cycle,
            "cache_hit_pct": round((tot_ca / (tot_in + tot_ca) * 100.0), 1)
            if (metric == "tokens" and (tot_in + tot_ca) > 0)
            else 0.0,
            "theo_cache_hit_pct": round((tot_theo_ca / (tot_theo_in + tot_theo_ca) * 100.0), 1)
            if (metric == "tokens" and (tot_theo_in + tot_theo_ca) > 0)
            else 0.0,
            "output_ratio_pct": round((tot_out / (tot_in + tot_out) * 100.0), 1)
            if (metric == "tokens" and (tot_in + tot_out) > 0)
            else 0.0,
            "avg_tokens_per_call": round(((tot_in + tot_out) / tot_calls), 1)
            if (metric == "tokens" and tot_calls > 0)
            else 0.0,
            "miss_events": tot_miss_events,
            "waste_multiplier": max_mult,
            "causes": causes_summary,
            "causes_list": causes_list,
            "pricing_mode": cfg_pricing_mode,
            "effective_pricing_mode": eff_pricing_mode,
            "cache_ttl_sec": ttl_sec,
            "unattributed_cids_count": len(unattrib_cids),
            "token_totals": {
                "calls": tot_calls,
                "input": tot_in,
                "cache": tot_ca,
                "output": tot_out,
                "fresh": tot_in + tot_out,
                "total": tot_in + tot_ca + tot_out,
                "usd": round(tot_usd, 2),
                "theo_input": tot_theo_in,
                "theo_cache": tot_theo_ca,
                "theo_fresh": tot_theo_in + tot_out,
                "theo_usd": round(tot_theo_usd, 2),
                "waste_tokens": tot_waste_in,
                "waste_usd": round(tot_waste_usd, 2),
            },
        },
        "buckets": buckets_out,
    }


def _new_day_acc() -> dict[str, Any]:
    return {
        "calls": 0,
        "in": 0,
        "ca": 0,
        "out": 0,
        "act_m": 0,
        "theo_in": 0,
        "theo_ca": 0,
        "theo_m": 0,
        "waste_in": 0,
        "waste_m": 0,
        "miss": 0,
        "max_mult_x10": 10,
        "models": {},
        "causes": {},
        "top_conv": None,
        "cids": set(),
    }


def _merge_day_acc(dst: dict[str, Any], drow: dict[str, Any], cid: str, title: str) -> None:
    dst["calls"] += int(drow.get("calls") or 0)
    dst["in"] += int(drow.get("in") or 0)
    dst["ca"] += int(drow.get("ca") or 0)
    dst["out"] += int(drow.get("out") or 0)
    dst["act_m"] += int(drow.get("act_usd_m") or 0)
    dst["theo_in"] += int(drow.get("theo_in") or 0)
    dst["theo_ca"] += int(drow.get("theo_ca") or 0)
    dst["theo_m"] += int(drow.get("theo_usd_m") or 0)
    dst["waste_in"] += int(drow.get("waste_in") or 0)
    w_m = int(drow.get("waste_usd_m") or 0)
    dst["waste_m"] += w_m
    dst["miss"] += int(drow.get("miss_events") or 0)
    dst["max_mult_x10"] = max(dst["max_mult_x10"], int(drow.get("max_mult_x10") or 10))
    dst["cids"].add(cid)

    tc = dst["top_conv"]
    fresh = int(drow.get("in") or 0) + int(drow.get("out") or 0)
    if tc is None or w_m > tc["waste_m"] or (w_m == tc["waste_m"] and fresh > tc["fresh"]):
        dst["top_conv"] = {"cid": cid, "title": title, "waste_m": w_m, "fresh": fresh}

    for mod, mvals in (drow.get("models") or {}).items():
        acc_m = dst["models"].setdefault(mod, [0, 0, 0, 0, 0, 0])
        for idx in range(min(6, len(mvals))):
            acc_m[idx] += int(mvals[idx] or 0)

    for c_key, cvals in (drow.get("causes") or {}).items():
        acc_c = dst["causes"].setdefault(c_key, [0, 0, 0])
        for idx in range(min(3, len(cvals))):
            acc_c[idx] += int(cvals[idx] or 0)


def _format_day_entry(day_key: str, acc: dict[str, Any]) -> dict[str, Any]:
    in_t = acc["in"]
    ca_t = acc["ca"]
    out_t = acc["out"]
    theo_in = acc["theo_in"]
    theo_ca = acc["theo_ca"]
    top_models = [
        {
            "model": m,
            "calls": v[0],
            "fresh": v[1] + v[3],
            "total": v[1] + v[2] + v[3],
            "usd": round(v[4] / 1_000_000.0, 2),
        }
        for m, v in sorted(acc["models"].items(), key=lambda kv: kv[1][1] + kv[1][3], reverse=True)[:4]
    ]
    top_causes = [
        {
            "cause": ck,
            "label": CAUSE_LABELS.get(ck, ck),
            "events": v[0],
            "waste_tokens": v[1],
            "waste_usd": round(v[2] / 1_000_000.0, 2),
        }
        for ck, v in sorted(acc["causes"].items(), key=lambda kv: kv[1][1], reverse=True)[:3]
    ]
    tc = acc["top_conv"]
    return {
        "date": day_key,
        "calls": acc["calls"],
        "input": in_t,
        "cache": ca_t,
        "output": out_t,
        "fresh": in_t + out_t,
        "total": in_t + ca_t + out_t,
        "usd": round(acc["act_m"] / 1_000_000.0, 2),
        "theo_input": theo_in,
        "theo_cache": theo_ca,
        "theo_fresh": theo_in + out_t,
        "theo_usd": round(acc["theo_m"] / 1_000_000.0, 2),
        "waste_tokens": acc["waste_in"],
        "waste_usd": round(acc["waste_m"] / 1_000_000.0, 2),
        "hit_pct": round((ca_t / (in_t + ca_t) * 100.0), 1) if (in_t + ca_t) > 0 else 0.0,
        "theo_hit_pct": round((theo_ca / (theo_in + theo_ca) * 100.0), 1) if (theo_in + theo_ca) > 0 else 0.0,
        "miss_events": acc["miss"],
        "max_mult": round(acc["max_mult_x10"] / 10.0, 1),
        "conv_count": len(acc["cids"]),
        "top_models": top_models,
        "top_causes": top_causes,
        "top_conv": (
            {
                "cid": tc["cid"],
                "title": tc["title"],
                "waste_usd": round(tc["waste_m"] / 1_000_000.0, 2),
            }
            if tc
            else None
        ),
    }


def build_account_daily_matrix(
    st: dict[str, Any] | None = None,
    days: int = 14,
    scope: str = "all",
    now: float | None = None,
) -> dict[str, Any]:
    """Build expandable per-account & fleet-combined daily token matrices for 7d/14d/30d windows."""
    st = st or load_state()
    cur_ts = time.time() if now is None else float(now)
    days_n = max(1, min(45, int(days or 14)))
    cfg = st.get("config") or {}
    ttl_sec = max(CACHE_TTL_WARN_SEC, min(CACHE_TTL_HARD_SEC, int(cfg.get("cache_ttl_sec") or CACHE_TTL_HARD_SEC)))
    cfg_pricing_mode, eff_pricing_mode = resolve_pricing_mode(cfg.get("pricing_mode", "auto"), now=cur_ts)

    cur_dt = datetime.fromtimestamp(cur_ts)
    today_mid = datetime(cur_dt.year, cur_dt.month, cur_dt.day)
    day_keys = [(today_mid - timedelta(days=i)).strftime("%Y-%m-%d") for i in range(days_n)]
    day_set = set(day_keys)
    day_mid_ts = {
        dk: int(datetime.strptime(dk, "%Y-%m-%d").timestamp()) + 43200
        for dk in day_keys
    }

    accounts = st.get("accounts") or {}
    ordered_emails = sorted(
        accounts.keys(),
        key=lambda em: (float(accounts[em].get("first_seen") or 0.0), em),
    )
    accounts_meta = [
        {
            "key": em,
            "email": em,
            "display_name": (accounts[em].get("alias") or em.split("@")[0]),
            "is_current": em == st.get("current"),
            "color_idx": idx,
        }
        for idx, em in enumerate(ordered_emails)
    ]

    diag = load_token_diagnostics(max_ttl_sec=ttl_sec, pricing_mode=cfg_pricing_mode, now=cur_ts)
    spans = build_account_spans(st)

    fleet_by_day: dict[str, dict[str, Any]] = {}
    acct_by_day: dict[str, dict[str, dict[str, Any]]] = {em: {} for em in ordered_emails}
    acct_totals: dict[str, dict[str, Any]] = {em: _new_day_acc() for em in ordered_emails}
    fleet_tot = _new_day_acc()
    unattrib_convs: dict[str, dict[str, Any]] = {}

    for cid, cent in (diag.get("conversations") or {}).items():
        title = str(cent.get("title") or cid[:8])
        first_ts = int(cent.get("first_ts") or 0)
        last_ts = int(cent.get("last_ts") or 0)
        for dk, drow in (cent.get("days") or {}).items():
            if dk not in day_set:
                continue
            ref_ts = min(max(day_mid_ts[dk], first_ts or day_mid_ts[dk]), last_ts or day_mid_ts[dk])
            akey, asrc = attribute_conv_info(cid, ref_ts, st, spans)
            if scope not in ("all", "") and scope != akey:
                # Fleet day still collects all; individual filter happens cleanly in output order
                pass
            _merge_day_acc(fleet_tot, drow, cid, title)
            fday = fleet_by_day.setdefault(dk, _new_day_acc())
            _merge_day_acc(fday, drow, cid, title)

            if akey not in acct_by_day:
                acct_by_day[akey] = {}
                acct_totals[akey] = _new_day_acc()
            _merge_day_acc(acct_totals[akey], drow, cid, title)
            aday = acct_by_day[akey].setdefault(dk, _new_day_acc())
            _merge_day_acc(aday, drow, cid, title)

            if akey == UNATTRIBUTED_KEY:
                uc = unattrib_convs.setdefault(
                    cid,
                    {
                        "cid": cid,
                        "title": title,
                        "calls": 0,
                        "fresh": 0,
                        "total": 0,
                        "usd_m": 0,
                        "waste_usd_m": 0,
                        "last_ts": last_ts,
                        "source": asrc,
                    },
                )
                uc["calls"] += int(drow.get("calls") or 0)
                uc["fresh"] += int(drow.get("in") or 0) + int(drow.get("out") or 0)
                uc["total"] += int(drow.get("in") or 0) + int(drow.get("ca") or 0) + int(drow.get("out") or 0)
                uc["usd_m"] += int(drow.get("act_usd_m") or 0)
                uc["waste_usd_m"] += int(drow.get("waste_usd_m") or 0)

    def _pack_row(key: str, tot_acc: dict[str, Any], days_map: dict[str, dict[str, Any]]) -> dict[str, Any]:
        name, cidx, is_un = _acct_display(accounts, accounts_meta, key)
        tot_fmt = _format_day_entry("total", tot_acc)
        day_list = [_format_day_entry(dk, days_map[dk]) for dk in day_keys if dk in days_map]
        return {
            "key": key,
            "email": "" if is_un else key,
            "display_name": name,
            "color_idx": cidx,
            "is_current": key == st.get("current"),
            "is_unattributed": is_un,
            "totals": tot_fmt,
            "days": day_list,
        }

    fleet_row = {
        "key": "all",
        "email": "",
        "display_name": "全部账号合并",
        "color_idx": -2,
        "is_fleet": True,
        "totals": _format_day_entry("total", fleet_tot),
        "days": [_format_day_entry(dk, fleet_by_day[dk]) for dk in day_keys if dk in fleet_by_day],
    }

    acct_rows = [_pack_row(em, acct_totals[em], acct_by_day[em]) for em in ordered_emails]
    acct_rows.sort(key=lambda r: (0 if r["is_current"] else 1, -r["totals"]["fresh"], -r["totals"]["usd"]))
    if UNATTRIBUTED_KEY in acct_totals and acct_totals[UNATTRIBUTED_KEY]["calls"] > 0:
        acct_rows.append(_pack_row(UNATTRIBUTED_KEY, acct_totals[UNATTRIBUTED_KEY], acct_by_day[UNATTRIBUTED_KEY]))

    if scope in accounts or scope == UNATTRIBUTED_KEY:
        acct_rows = [r for r in acct_rows if r["key"] == scope] + [r for r in acct_rows if r["key"] != scope]

    unattrib_list = sorted(
        (
            {
                "cid": u["cid"],
                "title": u["title"],
                "calls": u["calls"],
                "fresh": u["fresh"],
                "total": u["total"],
                "usd": round(u["usd_m"] / 1_000_000.0, 2),
                "waste_usd": round(u["waste_usd_m"] / 1_000_000.0, 2),
                "last_ts_ms": int(u["last_ts"] * 1000),
            }
            for u in unattrib_convs.values()
        ),
        key=lambda x: (-x["fresh"], -x["last_ts_ms"]),
    )

    return {
        "days": days_n,
        "scope": scope,
        "date_range": [day_keys[-1], day_keys[0]] if day_keys else [],
        "pricing_mode": cfg_pricing_mode,
        "effective_pricing_mode": eff_pricing_mode,
        "cache_ttl_sec": ttl_sec,
        "accounts_meta": accounts_meta,
        "fleet": fleet_row,
        "accounts": acct_rows,
        "unattributed_cids": unattrib_list,
    }


def build_gap_leaderboard(
    st: dict[str, Any] | None = None,
    scope: str = "all",
    range_key: str = "7d",
    cause_filter: str = "all",
    limit: int = DEFAULT_GAP_LIMIT,
    now: float | None = None,
) -> dict[str, Any]:
    """Rank conversations with highest theoretical-vs-actual cache gap and cost waste."""
    st = st or load_state()
    cur_ts = time.time() if now is None else float(now)
    cfg = st.get("config") or {}
    ttl_sec = max(CACHE_TTL_WARN_SEC, min(CACHE_TTL_HARD_SEC, int(cfg.get("cache_ttl_sec") or CACHE_TTL_HARD_SEC)))
    cfg_pricing_mode, eff_pricing_mode = resolve_pricing_mode(cfg.get("pricing_mode", "auto"), now=cur_ts)

    accounts = st.get("accounts") or {}
    ordered_emails = sorted(
        accounts.keys(),
        key=lambda em: (float(accounts[em].get("first_seen") or 0.0), em),
    )
    accounts_meta = [
        {
            "key": em,
            "email": em,
            "display_name": (accounts[em].get("alias") or em.split("@")[0]),
            "is_current": em == st.get("current"),
            "color_idx": idx,
        }
        for idx, em in enumerate(ordered_emails)
    ]

    if range_key == "all":
        start_ts = 0
    else:
        rkey = range_key if range_key in TIMELINE_RANGES else "7d"
        start_ts = int(cur_ts) - TIMELINE_RANGES[rkey][0]

    lim = max(1, min(100, int(limit or DEFAULT_GAP_LIMIT)))
    diag = load_token_diagnostics(max_ttl_sec=ttl_sec, pricing_mode=cfg_pricing_mode, now=cur_ts)
    spans = build_account_spans(st)

    rows: list[dict[str, Any]] = []
    tot_waste_m = 0
    tot_waste_in = 0
    tot_act_m = 0
    tot_miss_ev = 0

    for cid, cent in (diag.get("conversations") or {}).items():
        last_ts = int(cent.get("last_ts") or 0)
        if start_ts and last_ts < start_ts:
            continue
        summ = cent.get("summary") or {}
        if not int(summ.get("calls") or 0):
            continue
        akey, asrc = attribute_conv_info(cid, last_ts or int(cur_ts), st, spans)
        if scope not in ("all", "") and scope != akey:
            continue

        causes = summ.get("causes") or {}
        if cause_filter == "hard_anomalies":
            hard_waste = sum(int(v[1] or 0) for ck, v in causes.items() if ck != "idle_ttl_300s")
            if hard_waste <= 0:
                continue
        elif cause_filter not in ("all", "") and cause_filter not in causes:
            continue

        in_t = int(summ.get("in") or 0)
        ca_t = int(summ.get("ca") or 0)
        out_t = int(summ.get("out") or 0)
        theo_in = int(summ.get("theo_in") or in_t)
        theo_ca = int(summ.get("theo_ca") or ca_t)
        act_m = int(summ.get("act_usd_m") or 0)
        theo_m = int(summ.get("theo_usd_m") or act_m)
        waste_in = int(summ.get("waste_in") or 0)
        waste_m = int(summ.get("waste_usd_m") or 0)
        miss_ev = int(summ.get("miss_events") or 0)
        pc = str(summ.get("primary_cause") or "")

        tot_waste_m += waste_m
        tot_waste_in += waste_in
        tot_act_m += act_m
        tot_miss_ev += miss_ev

        aname, cidx, is_un = _acct_display(accounts, accounts_meta, akey)
        top_models = [
            {"model": m, "calls": v[0], "fresh": v[1] + v[3], "usd": round(v[4] / 1_000_000.0, 2)}
            for m, v in sorted((summ.get("models") or {}).items(), key=lambda kv: kv[1][5], reverse=True)[:3]
        ]
        cause_list = [
            {
                "cause": ck,
                "label": CAUSE_LABELS.get(ck, ck),
                "events": v[0],
                "waste_tokens": v[1],
                "waste_usd": round(v[2] / 1_000_000.0, 2),
            }
            for ck, v in sorted(causes.items(), key=lambda kv: kv[1][1], reverse=True)
        ]

        rows.append(
            {
                "cid": cid,
                "title": str(cent.get("title") or cid[:8]),
                "account_key": akey,
                "account_name": aname,
                "account_color_idx": cidx,
                "is_unattributed": is_un,
                "attribution_source": asrc,
                "last_ts_ms": last_ts * 1000,
                "calls": int(summ.get("calls") or 0),
                "input": in_t,
                "cache": ca_t,
                "output": out_t,
                "fresh": in_t + out_t,
                "total": in_t + ca_t + out_t,
                "act_usd": round(act_m / 1_000_000.0, 2),
                "theo_usd": round(theo_m / 1_000_000.0, 2),
                "waste_tokens": waste_in,
                "waste_usd": round(waste_m / 1_000_000.0, 2),
                "hit_pct": round((ca_t / (in_t + ca_t) * 100.0), 1) if (in_t + ca_t) > 0 else 0.0,
                "theo_hit_pct": round((theo_ca / (theo_in + theo_ca) * 100.0), 1)
                if (theo_in + theo_ca) > 0
                else 0.0,
                "miss_events": miss_ev,
                "max_mult": round(int(summ.get("max_mult_x10") or 10) / 10.0, 1),
                "primary_cause": pc,
                "primary_cause_label": CAUSE_LABELS.get(pc, "缓存健康" if not waste_in else pc),
                "causes": cause_list,
                "top_models": top_models,
            }
        )

    rows.sort(key=lambda r: (-r["waste_usd"], -r["waste_tokens"], -r["act_usd"], -r["last_ts_ms"]))
    return {
        "scope": scope,
        "range_key": range_key,
        "cause_filter": cause_filter,
        "pricing_mode": cfg_pricing_mode,
        "effective_pricing_mode": eff_pricing_mode,
        "cache_ttl_sec": ttl_sec,
        "accounts_meta": accounts_meta,
        "total_conversations": len(rows),
        "total_act_usd": round(tot_act_m / 1_000_000.0, 2),
        "total_waste_usd": round(tot_waste_m / 1_000_000.0, 2),
        "total_waste_tokens": tot_waste_in,
        "total_miss_events": tot_miss_ev,
        "conversations": rows[:lim],
    }


def build_conversation_gap_detail(
    cid: str,
    st: dict[str, Any] | None = None,
    now: float | None = None,
) -> dict[str, Any]:
    """Return full step-level sparkline points and <USER_REQUEST> prompts for one conversation."""
    st = st or load_state()
    cur_ts = time.time() if now is None else float(now)
    cfg = st.get("config") or {}
    ttl_sec = max(CACHE_TTL_WARN_SEC, min(CACHE_TTL_HARD_SEC, int(cfg.get("cache_ttl_sec") or CACHE_TTL_HARD_SEC)))
    cfg_pricing_mode, eff_pricing_mode = resolve_pricing_mode(cfg.get("pricing_mode", "auto"), now=cur_ts)

    detail = load_conversation_detail(cid, max_ttl_sec=ttl_sec, pricing_mode=cfg_pricing_mode, now=cur_ts)
    if not detail.get("found"):
        return detail

    accounts = st.get("accounts") or {}
    ordered_emails = sorted(
        accounts.keys(),
        key=lambda em: (float(accounts[em].get("first_seen") or 0.0), em),
    )
    accounts_meta = [
        {
            "key": em,
            "email": em,
            "display_name": (accounts[em].get("alias") or em.split("@")[0]),
            "is_current": em == st.get("current"),
            "color_idx": idx,
        }
        for idx, em in enumerate(ordered_emails)
    ]

    spans = build_account_spans(st)
    ref_ts = int(detail.get("last_ts") or cur_ts)
    akey, asrc = attribute_conv_info(cid, ref_ts, st, spans)
    aname, cidx, is_un = _acct_display(accounts, accounts_meta, akey)

    summ = detail.get("summary") or {}
    in_t = int(summ.get("in") or 0)
    ca_t = int(summ.get("ca") or 0)
    out_t = int(summ.get("out") or 0)
    theo_in = int(summ.get("theo_in") or in_t)
    theo_ca = int(summ.get("theo_ca") or ca_t)
    detail["account_key"] = akey
    detail["account_name"] = aname
    detail["account_color_idx"] = cidx
    detail["is_unattributed"] = is_un
    detail["attribution_source"] = asrc
    detail["pricing_mode"] = cfg_pricing_mode
    detail["effective_pricing_mode"] = eff_pricing_mode
    detail["cache_ttl_sec"] = ttl_sec
    detail["accounts_meta"] = accounts_meta
    detail["overview"] = {
        "calls": int(summ.get("calls") or 0),
        "input": in_t,
        "cache": ca_t,
        "output": out_t,
        "fresh": in_t + out_t,
        "act_usd": round(int(summ.get("act_usd_m") or 0) / 1_000_000.0, 2),
        "theo_usd": round(int(summ.get("theo_usd_m") or 0) / 1_000_000.0, 2),
        "waste_tokens": int(summ.get("waste_in") or 0),
        "waste_usd": round(int(summ.get("waste_usd_m") or 0) / 1_000_000.0, 2),
        "hit_pct": round((ca_t / (in_t + ca_t) * 100.0), 1) if (in_t + ca_t) > 0 else 0.0,
        "theo_hit_pct": round((theo_ca / (theo_in + theo_ca) * 100.0), 1) if (theo_in + theo_ca) > 0 else 0.0,
        "miss_events": int(summ.get("miss_events") or 0),
        "max_mult": round(int(summ.get("max_mult_x10") or 10) / 10.0, 1),
        "primary_cause": str(summ.get("primary_cause") or ""),
        "primary_cause_label": CAUSE_LABELS.get(str(summ.get("primary_cause") or ""), "缓存健康"),
    }
    return detail
