"""Step-level cache hit/miss forensics, theoretical curve baseline, and SQLite title loader."""
from __future__ import annotations

import json
import os
import re
import sqlite3
from collections import deque
from datetime import datetime
from typing import Any

from .constants import (
    BOUNDARY_CUT_MAX_TOKENS,
    BOUNDARY_CUT_MIN_TOKENS,
    CACHE_TTL_HARD_SEC,
    CACHE_TTL_WARN_SEC,
    COMPACTION_DROP_RATIO,
    COMPACTION_MIN_CTX,
    DEFAULT_PRICING_PER_M,
    MAX_CACHE_MISS_RATIO,
    MIN_CACHE_MISS_RATIO,
    MODEL_PRICING_PER_M,
    PROMO_PRICING_CUTOFF_DATE,
    SPIKE_MIN_WASTE_TOKENS,
    SPIKE_MULTIPLIER_THRESHOLD,
    STANDARD_PRICING_OVERRIDES_PER_M,
    STEP_WASTE_ALERT_TOKENS,
    TAIL_SLACK_TOKENS,
)

_EFFORT_SUFFIXES: tuple[str, ...] = (
    "-tiered-high",
    "-tiered-medium",
    "-tiered-low",
    "-tiered",
    "-xhigh",
    "-high",
    "-medium",
    "-low",
)

CAUSE_LABELS: dict[str, str] = {
    "model_switch": "模型切换掉缓存",
    "idle_ttl_300s": "空闲超 5m 缓存过期",
    "boundary_cut": "系统前缀边界重切",
    "cold_reload": "历史窗口整段冷重装",
    "cache_evict": "服务端高频缓存驱逐",
}

IDX_TO_CAUSE: tuple[str, ...] = (
    "",
    "model_switch",
    "idle_ttl_300s",
    "boundary_cut",
    "cold_reload",
    "cache_evict",
)
CAUSE_TO_IDX: dict[str, int] = {c: i for i, c in enumerate(IDX_TO_CAUSE)}

_USER_REQ_RE = re.compile(r"<USER_REQUEST>\s*(.*?)\s*</USER_REQUEST>", re.DOTALL)
_WS_RE = re.compile(r"\s+")


def canonical_model_id(model_id: object) -> str:
    """Normalize thinking-effort model suffixes into base pricing family ID."""
    low = str(model_id or "").strip().lower()
    if not low or low == "unknown":
        return "orchestrator-neon"
    for suf in _EFFORT_SUFFIXES:
        if low.endswith(suf):
            return low[: -len(suf)]
    return low


def resolve_pricing_mode(raw_mode: object = "auto", now: float | None = None) -> tuple[str, str]:
    """Return (configured_mode, effective_mode) where effective_mode is 'promo' or 'standard'."""
    mode = str(raw_mode or "auto").strip().lower()
    if mode not in ("auto", "promo", "standard"):
        mode = "auto"
    if mode != "auto":
        return mode, mode
    ts = datetime.now() if now is None else datetime.fromtimestamp(float(now))
    eff = "standard" if ts.strftime("%Y-%m-%d") > PROMO_PRICING_CUTOFF_DATE else "promo"
    return mode, eff


def resolve_pricing_rates(
    canon_id: str,
    pricing_mode: str = "auto",
    now: float | None = None,
) -> tuple[float, float, float]:
    """Resolve (input, cache_read, output) USD rates per 1M tokens for the active pricing schedule."""
    _, eff = resolve_pricing_mode(pricing_mode, now=now)
    if eff == "standard" and canon_id in STANDARD_PRICING_OVERRIDES_PER_M:
        return STANDARD_PRICING_OVERRIDES_PER_M[canon_id]
    return MODEL_PRICING_PER_M.get(canon_id, DEFAULT_PRICING_PER_M)


def calc_step_usd_micros(
    canon_id: str,
    inp: int,
    ca: int,
    out: int,
    pricing_mode: str = "auto",
    now: float | None = None,
) -> int:
    """Compute API-equivalent cost in integer micro-dollars ($1e-6)."""
    r_in, r_ca, r_out = resolve_pricing_rates(canon_id, pricing_mode=pricing_mode, now=now)
    return round(inp * r_in + ca * r_ca + out * r_out)


def parse_iso_ts(raw_ts: object, fallback: float) -> float:
    """Parse an ISO-8601 timestamp string into epoch seconds."""
    s = str(raw_ts or "").strip()
    if s:
        try:
            return datetime.fromisoformat(s.replace("Z", "+00:00")).timestamp()
        except Exception:  # noqa: BLE001
            pass
    return fallback


def local_day_str(ts: float) -> str:
    """Format epoch seconds as local YYYY-MM-DD."""
    return datetime.fromtimestamp(float(ts)).strftime("%Y-%m-%d")


def _flatten_content(raw: object) -> str:
    if isinstance(raw, str):
        return raw
    if isinstance(raw, list):
        parts: list[str] = []
        for item in raw:
            if isinstance(item, str):
                parts.append(item)
            elif isinstance(item, dict) and isinstance(item.get("text"), str):
                parts.append(item["text"])
        return "\n".join(parts)
    return ""


def extract_user_request_text(raw_content: object, max_len: int = 280) -> str:
    """Extract readable prompt text inside <USER_REQUEST> tags, stripping context wrappers."""
    raw = _flatten_content(raw_content).strip()
    if not raw:
        return ""
    m = _USER_REQ_RE.search(raw)
    body = m.group(1) if m else raw
    # Skip auto-generated resumption header noise if wrapper lacked <USER_REQUEST>
    if not m and body.startswith("# Resuming"):
        return ""
    clean = _WS_RE.sub(" ", body).strip()
    if len(clean) > max_len:
        return clean[: max_len - 1].rstrip() + "…"
    return clean


def load_conversation_titles(roots: list[str]) -> dict[str, dict[str, Any]]:
    """Read conversation titles read-only from Antigravity's local conversation_summaries.db."""
    titles: dict[str, dict[str, Any]] = {}
    for root in roots:
        for rel in ("conversation_summaries.db", os.path.join("state", "conversation_summaries.db")):
            db_path = os.path.join(root, rel)
            if not os.path.isfile(db_path):
                continue
            uri = f"file:{db_path.replace(os.sep, '/')}?mode=ro"
            conn: sqlite3.Connection | None = None
            try:
                conn = sqlite3.connect(uri, uri=True, timeout=0.6)
                cur = conn.execute(
                    "SELECT conversation_id, title, step_count, last_modified_time FROM conversation_summaries"
                )
                for cid, title, step_cnt, last_mod in cur:
                    cid_s = str(cid or "").strip()
                    if not cid_s or cid_s in titles:
                        continue
                    titles[cid_s] = {
                        "title": str(title or "").strip(),
                        "step_count": int(step_cnt or 0),
                        "last_modified_time": str(last_mod or "").strip(),
                    }
            except Exception:  # noqa: BLE001
                pass
            finally:
                if conn is not None:
                    try:
                        conn.close()
                    except Exception:  # noqa: BLE001
                        pass
    return titles


def analyze_transcript_file(
    path: str,
    mtime: float,
    max_ttl_sec: int = CACHE_TTL_HARD_SEC,
    pricing_mode: str = "auto",
    now: float | None = None,
    collect_steps: bool = False,
) -> dict[str, Any]:
    """Parse one transcript JSONL and compute actual vs theoretical curves, causes, and daily rollups."""
    by_min: dict[int, list[Any]] = {}
    days: dict[str, dict[str, Any]] = {}
    summary_models: dict[str, list[int]] = {}
    summary_causes: dict[str, list[int]] = {}
    steps_out: list[dict[str, Any]] = []
    prompts_out: list[dict[str, Any]] = []
    anomalies_out: list[list[Any]] = []

    tot_calls = tot_in = tot_ca = tot_out = tot_act_m = 0
    tot_theo_in = tot_theo_ca = tot_theo_m = tot_waste_in = tot_waste_m = tot_miss = 0
    max_mult_x10 = 10
    first_ts = 0
    last_ts = 0
    title_hint = ""
    latest_prompt = ""

    last_model = ""
    prev_canon = ""
    prev_ctx = 0
    prev_ca = 0
    prev_ts = 0.0
    pending_compaction = False
    recent_theo_fresh: deque[int] = deque(maxlen=5)
    cur_prompt_idx = -1

    try:
        with open(path, "r", encoding="utf-8", errors="ignore") as f:
            for line_no, line in enumerate(f):
                has_tokens = (
                    '"input_tokens"' in line or '"output_tokens"' in line or '"cache_read_tokens"' in line
                )
                is_user = '"USER_INPUT"' in line
                is_ckpt = '"CHECKPOINT"' in line or "Resuming from a compaction" in line
                if not (has_tokens or is_user or is_ckpt):
                    continue
                try:
                    d = json.loads(line)
                except Exception:  # noqa: BLE001
                    continue
                if not isinstance(d, dict):
                    continue

                ev_type = str(d.get("type") or "")
                if ev_type == "CHECKPOINT" or "Resuming from a compaction" in str(d.get("content") or ""):
                    pending_compaction = True

                if ev_type == "USER_INPUT":
                    ptxt = extract_user_request_text(d.get("content"))
                    if ptxt:
                        latest_prompt = ptxt[:140]
                        if not title_hint:
                            title_hint = ptxt[:72]
                        if collect_steps:
                            pts = parse_iso_ts(d.get("created_at"), mtime)
                            cur_prompt_idx = len(prompts_out)
                            prompts_out.append(
                                {
                                    "prompt_idx": cur_prompt_idx,
                                    "ts_ms": int(pts * 1000),
                                    "text": ptxt,
                                    "calls": 0,
                                    "waste_in": 0,
                                    "waste_usd": 0.0,
                                    "waste_usd_m": 0,
                                    "miss_events": 0,
                                    "causes": {},
                                }
                            )

                if d.get("model"):
                    last_model = str(d["model"])

                in_t = int(d.get("input_tokens") or 0)
                ca_t = int(d.get("cache_read_tokens") or 0)
                ou_t = int(d.get("output_tokens") or 0)
                if not (in_t or ca_t or ou_t):
                    continue

                ts = parse_iso_ts(d.get("created_at"), mtime)
                ts_i = int(ts)
                if not first_ts or ts_i < first_ts:
                    first_ts = ts_i
                if ts_i > last_ts:
                    last_ts = ts_i

                canon = canonical_model_id(d.get("model") or last_model)
                curr_ctx = in_t + ca_t
                act_m = calc_step_usd_micros(canon, in_t, ca_t, ou_t, pricing_mode=pricing_mode, now=now or ts)

                is_turn0 = prev_ctx == 0
                is_compaction = pending_compaction or (
                    prev_ctx >= COMPACTION_MIN_CTX and curr_ctx < prev_ctx * COMPACTION_DROP_RATIO
                )
                dt = (ts - prev_ts) if prev_ts > 0 else 0.0
                is_ttl_expired = prev_ts > 0 and dt > max_ttl_sec
                is_natural_reset = is_turn0 or is_compaction or is_ttl_expired
                pending_compaction = False

                if is_natural_reset:
                    waste_in = 0
                    recent_theo_fresh.clear()
                else:
                    delta_ctx = max(0, curr_ctx - prev_ctx)
                    pct_slack = min(
                        MAX_CACHE_MISS_RATIO * curr_ctx,
                        TAIL_SLACK_TOKENS + MIN_CACHE_MISS_RATIO * curr_ctx,
                    )
                    tail_allow = max(TAIL_SLACK_TOKENS, int(round(pct_slack)))
                    exp_in = min(curr_ctx, delta_ctx + tail_allow)
                    waste_in = max(0, in_t - exp_in)

                theo_in = in_t - waste_in
                theo_ca = ca_t + waste_in
                r_in, r_ca, _ = resolve_pricing_rates(canon, pricing_mode=pricing_mode, now=now or ts)
                raw_waste_m = round(waste_in * max(0.0, r_in - r_ca)) if waste_in > 0 else 0
                waste_m = min(act_m, max(0, raw_waste_m))
                theo_m = act_m - waste_m

                cause = ""
                if waste_in > 0:
                    if prev_canon and canon != prev_canon and prev_ctx >= 5000:
                        cause = "model_switch"
                    elif dt > CACHE_TTL_WARN_SEC:
                        cause = "idle_ttl_300s"
                    elif (
                        BOUNDARY_CUT_MIN_TOKENS <= waste_in <= BOUNDARY_CUT_MAX_TOKENS
                        and prev_ctx >= 30000
                        and ca_t >= int(prev_ctx * 0.40)
                    ):
                        cause = "boundary_cut"
                    elif prev_ca >= 25000 and ca_t < int(prev_ctx * 0.20) and in_t >= int(prev_ctx * 0.50):
                        cause = "cold_reload"
                    else:
                        cause = "cache_evict"

                is_miss = waste_in >= STEP_WASTE_ALERT_TOKENS
                step_fresh = in_t + ou_t
                step_theo_fresh = theo_in + ou_t
                if not is_natural_reset and len(recent_theo_fresh) >= 2:
                    base = max(1000.0, sum(recent_theo_fresh) / len(recent_theo_fresh))
                    mult = round(step_fresh / base, 2)
                else:
                    mult = 1.0
                mult_x10 = max(10, int(round(mult * 10)))
                if mult_x10 > max_mult_x10:
                    max_mult_x10 = mult_x10
                is_spike = (
                    not is_natural_reset
                    and waste_in >= SPIKE_MIN_WASTE_TOKENS
                    and mult >= SPIKE_MULTIPLIER_THRESHOLD
                )
                recent_theo_fresh.append(step_theo_fresh)

                # Totals
                tot_calls += 1
                tot_in += in_t
                tot_ca += ca_t
                tot_out += ou_t
                tot_act_m += act_m
                tot_theo_in += theo_in
                tot_theo_ca += theo_ca
                tot_theo_m += theo_m
                tot_waste_in += waste_in
                tot_waste_m += waste_m
                if is_miss:
                    tot_miss += 1

                sm = summary_models.setdefault(canon, [0, 0, 0, 0, 0, 0])
                sm[0] += 1
                sm[1] += in_t
                sm[2] += ca_t
                sm[3] += ou_t
                sm[4] += act_m
                sm[5] += waste_m

                if cause and waste_in > 0:
                    sc = summary_causes.setdefault(cause, [0, 0, 0])
                    sc[0] += 1 if is_miss else 0
                    sc[1] += waste_in
                    sc[2] += waste_m

                # Daily rollup (YYYY-MM-DD local)
                day_key = local_day_str(ts)
                drow = days.get(day_key)
                if drow is None:
                    drow = {
                        "calls": 0,
                        "in": 0,
                        "ca": 0,
                        "out": 0,
                        "act_usd_m": 0,
                        "theo_in": 0,
                        "theo_ca": 0,
                        "theo_usd_m": 0,
                        "waste_in": 0,
                        "waste_usd_m": 0,
                        "miss_events": 0,
                        "max_mult_x10": 10,
                        "models": {},
                        "causes": {},
                    }
                    days[day_key] = drow
                drow["calls"] += 1
                drow["in"] += in_t
                drow["ca"] += ca_t
                drow["out"] += ou_t
                drow["act_usd_m"] += act_m
                drow["theo_in"] += theo_in
                drow["theo_ca"] += theo_ca
                drow["theo_usd_m"] += theo_m
                drow["waste_in"] += waste_in
                drow["waste_usd_m"] += waste_m
                if is_miss:
                    drow["miss_events"] += 1
                if mult_x10 > drow["max_mult_x10"]:
                    drow["max_mult_x10"] = mult_x10
                dm = drow["models"].setdefault(canon, [0, 0, 0, 0, 0, 0])
                dm[0] += 1
                dm[1] += in_t
                dm[2] += ca_t
                dm[3] += ou_t
                dm[4] += act_m
                dm[5] += waste_m
                if cause and waste_in > 0:
                    dc = drow["causes"].setdefault(cause, [0, 0, 0])
                    dc[0] += 1 if is_miss else 0
                    dc[1] += waste_in
                    dc[2] += waste_m

                # Per-minute bin row:
                # [min_ep, calls, in, ca, out, act_m, theo_in, theo_ca, theo_m, waste_in, waste_m,
                #  miss_events, top_cause_idx, max_mult_x10, cause_waste_max]
                min_ep = (ts_i // 60) * 60
                c_idx = CAUSE_TO_IDX.get(cause, 0) if waste_in > 0 else 0
                if c_idx and waste_in >= 2000:
                    anomalies_out.append(
                        [
                            ts_i,
                            c_idx,
                            waste_in,
                            waste_m,
                            int(round(dt)),
                            prev_ctx,
                            in_t,
                            ca_t,
                            mult_x10,
                            int(d.get("step_index") or line_no),
                            canon,
                            latest_prompt,
                            prev_canon,
                        ]
                    )
                brow = by_min.get(min_ep)
                if brow is None:
                    by_min[min_ep] = [
                        1,
                        in_t,
                        ca_t,
                        ou_t,
                        act_m,
                        theo_in,
                        theo_ca,
                        theo_m,
                        waste_in,
                        waste_m,
                        1 if is_miss else 0,
                        c_idx,
                        mult_x10,
                        waste_in if c_idx else 0,
                    ]
                else:
                    brow[0] += 1
                    brow[1] += in_t
                    brow[2] += ca_t
                    brow[3] += ou_t
                    brow[4] += act_m
                    brow[5] += theo_in
                    brow[6] += theo_ca
                    brow[7] += theo_m
                    brow[8] += waste_in
                    brow[9] += waste_m
                    if is_miss:
                        brow[10] += 1
                    if c_idx and waste_in >= brow[13]:
                        brow[11] = c_idx
                        brow[13] = waste_in
                    if mult_x10 > brow[12]:
                        brow[12] = mult_x10

                if collect_steps:
                    steps_out.append(
                        {
                            "step_idx": int(d.get("step_index") or line_no),
                            "ts_ms": int(ts * 1000),
                            "model": canon,
                            "in_t": in_t,
                            "ca_t": ca_t,
                            "out_t": ou_t,
                            "act_usd": round(act_m / 1_000_000.0, 4),
                            "theo_in": theo_in,
                            "theo_ca": theo_ca,
                            "theo_usd": round(theo_m / 1_000_000.0, 4),
                            "waste_in": waste_in,
                            "waste_usd": round(waste_m / 1_000_000.0, 4),
                            "cause": cause,
                            "cause_label": CAUSE_LABELS.get(cause, ""),
                            "mult": mult,
                            "is_spike": is_spike,
                            "is_reset": is_natural_reset,
                            "prompt_idx": cur_prompt_idx,
                        }
                    )
                    if cur_prompt_idx >= 0:
                        pr = prompts_out[cur_prompt_idx]
                        pr["calls"] += 1
                        pr["waste_in"] += waste_in
                        pr["waste_usd_m"] += waste_m
                        pr["waste_usd"] = round(pr["waste_usd_m"] / 1_000_000.0, 4)
                        if is_miss:
                            pr["miss_events"] += 1
                        if cause and waste_in > 0:
                            pr["causes"][cause] = pr["causes"].get(cause, 0) + waste_in

                prev_canon = canon
                prev_ctx = curr_ctx
                prev_ca = ca_t
                prev_ts = ts
    except OSError:
        return {}

    primary_cause = ""
    if summary_causes:
        primary_cause = max(summary_causes.items(), key=lambda kv: kv[1][1])[0]

    compact_bins = [[m, *v[:13]] for m, v in sorted(by_min.items())]
    summary = {
        "calls": tot_calls,
        "in": tot_in,
        "ca": tot_ca,
        "out": tot_out,
        "act_usd_m": tot_act_m,
        "theo_in": tot_theo_in,
        "theo_ca": tot_theo_ca,
        "theo_usd_m": tot_theo_m,
        "waste_in": tot_waste_in,
        "waste_usd_m": tot_waste_m,
        "miss_events": tot_miss,
        "max_mult_x10": max_mult_x10,
        "primary_cause": primary_cause,
        "models": summary_models,
        "causes": summary_causes,
    }

    res: dict[str, Any] = {
        "mtime": mtime,
        "first_ts": first_ts,
        "last_ts": last_ts,
        "title_hint": title_hint,
        "bins": compact_bins,
        "days": days,
        "summary": summary,
        "anomalies": anomalies_out,
    }
    if collect_steps:
        for pr in prompts_out:
            pr.pop("waste_usd_m", None)
        res["steps"] = steps_out
        res["prompts"] = prompts_out
    return res
