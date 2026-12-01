"""Multi-account and combined token/quota spend & rate timeline analytics."""
from __future__ import annotations

import time
from bisect import bisect_right
from typing import Any

from .constants import SPAN_MERGE_GAP_SEC, TIMELINE_RANGES
from .storage import load_state
from .token_log import load_minute_bins

UNATTRIBUTED_KEY = "__unattributed__"
_ATTR_PAD_BEFORE_SEC = 180
_ATTR_PAD_AFTER_SEC = 180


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

        # Split raw samples into continuous same-cycle segments before interpolating buckets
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


def _token_bin_value(calls: int, in_t: int, ca_t: int, out_t: int, usd_micros: int, unit: str) -> float:
    if unit == "total":
        return float(in_t + ca_t + out_t)
    if unit == "usd":
        return usd_micros / 1_000_000.0
    return float(in_t + out_t)


def build_usage_timeline(
    st: dict[str, Any] | None = None,
    scope: str = "all",
    metric: str = "tokens",
    token_unit: str = "fresh",
    range_key: str = "24h",
    now: float | None = None,
) -> dict[str, Any]:
    """Build bucketed spend & rate timelines for a single account or all accounts combined."""
    st = st or load_state()
    cur_ts = time.time() if now is None else float(now)

    accounts = st.get("accounts") or {}
    if scope != "all" and scope not in accounts:
        scope = "all"
    if metric not in ("tokens", "quota"):
        metric = "tokens"
    if token_unit not in ("fresh", "total", "usd"):
        token_unit = "fresh"
    if range_key not in TIMELINE_RANGES:
        range_key = "24h"

    win_sec, bucket_sec = TIMELINE_RANGES[range_key]
    end_ts = ((int(cur_ts) // bucket_sec) + 1) * bucket_sec
    start_ts = end_ts - win_sec
    n_buckets = win_sec // bucket_sec

    # Stable account ordering for consistent colors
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

    # Per-bucket storage for both selected scope AND fleet total (for share %)
    b_total = [0.0] * n_buckets
    b_fleet_total = [0.0] * n_buckets
    b_by_acct: list[dict[str, float]] = [{} for _ in range(n_buckets)]
    b_calls = [0] * n_buckets
    b_in = [0] * n_buckets
    b_ca = [0] * n_buckets
    b_out = [0] * n_buckets
    b_usd_micros = [0] * n_buckets
    fleet_acct_totals: dict[str, float] = {}

    quota_spent_in_scope = 0.0
    if metric == "tokens":
        spans = build_account_spans(st)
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
            val = _token_bin_value(calls, in_t, ca_t, out_t, usd_m, token_unit)
            b_fleet_total[b_idx] += val
            fleet_acct_totals[acct_key] = fleet_acct_totals.get(acct_key, 0.0) + val

            if scope == "all" or acct_key == scope:
                b_total[b_idx] += val
                b_by_acct[b_idx][acct_key] = b_by_acct[b_idx].get(acct_key, 0.0) + val
                b_calls[b_idx] += calls
                b_in[b_idx] += in_t
                b_ca[b_idx] += ca_t
                b_out[b_idx] += out_t
                b_usd_micros[b_idx] += usd_m

        target_quota_emails = ordered_emails if scope == "all" else ([scope] if scope in accounts else [])
        for em in target_quota_emails:
            for t0, t1, pct_spent in _extract_quota_deltas(accounts[em]):
                for _, part in _spread_quota_delta_buckets(t0, t1, pct_spent, start_ts, end_ts, bucket_sec, n_buckets):
                    quota_spent_in_scope += part
    else:
        for em in ordered_emails:
            acct = accounts[em]
            for t0, t1, pct_spent in _extract_quota_deltas(acct):
                for b_idx, part in _spread_quota_delta_buckets(t0, t1, pct_spent, start_ts, end_ts, bucket_sec, n_buckets):
                    b_fleet_total[b_idx] += part
                    fleet_acct_totals[em] = fleet_acct_totals.get(em, 0.0) + part
                    if scope == "all" or em == scope:
                        b_total[b_idx] += part
                        b_by_acct[b_idx][em] = b_by_acct[b_idx].get(em, 0.0) + part
                        quota_spent_in_scope += part

    # Effective duration per bucket (current partial bucket uses elapsed seconds >= 60s)
    eff_secs: list[float] = []
    rates: list[float] = []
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

    smooth_rates = _smooth_series(rates)

    round_nd = 4 if (metric == "tokens" and token_unit == "usd") else (2 if metric == "quota" else 0)
    buckets_out: list[dict[str, Any]] = []
    cum = 0.0
    active_buckets = 0
    active_sec_sum = 0.0
    peak_rate = 0.0
    peak_at_ms = 0
    latest_rate = 0.0

    for i in range(n_buckets):
        bs = start_ts + i * bucket_sec
        be = bs + bucket_sec
        val = b_total[i]
        cum += val
        rt = rates[i]
        if val > 0:
            active_buckets += 1
            active_sec_sum += eff_secs[i]
            latest_rate = rt
            if rt >= peak_rate:
                peak_rate = rt
                peak_at_ms = bs * 1000

        dom_key = ""
        if b_by_acct[i]:
            dom_key = max(b_by_acct[i].items(), key=lambda kv: kv[1])[0]

        def _rnd(v: float) -> int | float:
            return int(round(v)) if round_nd == 0 else round(v, round_nd)

        row: dict[str, Any] = {
            "start_ms": bs * 1000,
            "end_ms": be * 1000,
            "total": _rnd(val),
            "cum": _rnd(cum),
            "rate_per_hour": round(rt, 2) if metric != "tokens" or token_unit == "usd" else round(rt, 1),
            "rate_smooth": round(smooth_rates[i], 2) if metric != "tokens" or token_unit == "usd" else round(smooth_rates[i], 1),
            "by_account": {k: _rnd(v) for k, v in b_by_acct[i].items() if v > 0},
            "dominant_key": dom_key,
        }
        if metric == "tokens":
            row["calls"] = b_calls[i]
            row["input"] = b_in[i]
            row["cache"] = b_ca[i]
            row["output"] = b_out[i]
            row["usd"] = round(b_usd_micros[i] / 1_000_000.0, 4)
        buckets_out.append(row)

    # Prefer current live bucket rate if live bucket has activity, else last active rate
    if cur_ts >= start_ts:
        cur_idx = min(n_buckets - 1, max(0, int((cur_ts - start_ts) // bucket_sec)))
        if b_total[cur_idx] > 0:
            latest_rate = rates[cur_idx]

    total_spend = sum(b_total)
    fleet_sum = sum(fleet_acct_totals.values())
    attributed_sum = sum(v for k, v in fleet_acct_totals.items() if k != UNATTRIBUTED_KEY)
    elapsed_win_sec = max(60.0, min(float(win_sec), cur_ts - start_ts))
    active_avg_rate = (total_spend / (active_sec_sum / 3600.0)) if active_sec_sum > 0 else 0.0
    window_avg_rate = total_spend / (elapsed_win_sec / 3600.0)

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

    return {
        "now_ms": int(cur_ts * 1000),
        "scope": scope,
        "metric": metric,
        "token_unit": token_unit,
        "range_key": range_key,
        "window_start_ms": start_ts * 1000,
        "window_end_ms": end_ts * 1000,
        "bucket_sec": bucket_sec,
        "rate_unit": "/h",
        "value_unit": "usd" if (metric == "tokens" and token_unit == "usd") else ("pct" if metric == "quota" else "tokens"),
        "accounts_meta": accounts_meta,
        "account_shares": account_shares,
        "quota_waterlines": quota_waterlines,
        "summary": {
            "total_spend": int(round(total_spend)) if round_nd == 0 else round(total_spend, round_nd),
            "fleet_total": int(round(fleet_sum)) if round_nd == 0 else round(fleet_sum, round_nd),
            "avg_rate_per_hour": round(active_avg_rate, 2) if round_nd != 0 else round(active_avg_rate, 1),
            "window_avg_rate_per_hour": round(window_avg_rate, 2) if round_nd != 0 else round(window_avg_rate, 1),
            "peak_rate_per_hour": round(peak_rate, 2) if round_nd != 0 else round(peak_rate, 1),
            "peak_at_ms": peak_at_ms,
            "latest_rate_per_hour": round(latest_rate, 2) if round_nd != 0 else round(latest_rate, 1),
            "active_buckets": active_buckets,
            "active_duration_sec": int(round(active_sec_sum)),
            "attributed_pct": round((attributed_sum / fleet_sum * 100.0) if fleet_sum > 0 else 100.0, 1),
            "scope_share_pct": round((total_spend / fleet_sum * 100.0) if fleet_sum > 0 else 0.0, 1),
            "account_handoffs": handoffs,
            "quota_spent_5h_pct": q_spent_pct,
            "tokens_per_full_cycle": per_cycle,
            "cache_hit_pct": round((tot_ca / (tot_in + tot_ca) * 100.0), 1) if (metric == "tokens" and (tot_in + tot_ca) > 0) else 0.0,
            "output_ratio_pct": round((tot_out / (tot_in + tot_out) * 100.0), 1) if (metric == "tokens" and (tot_in + tot_out) > 0) else 0.0,
            "avg_tokens_per_call": round(((tot_in + tot_out) / tot_calls), 1) if (metric == "tokens" and tot_calls > 0) else 0.0,
            "token_totals": {
                "calls": tot_calls,
                "input": tot_in,
                "cache": tot_ca,
                "output": tot_out,
                "fresh": tot_in + tot_out,
                "total": tot_in + tot_ca + tot_out,
                "usd": round(tot_usd, 2),
            },
        },
        "buckets": buckets_out,
    }
