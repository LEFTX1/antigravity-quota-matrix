"""Incremental local transcript.jsonl parser and per-minute token bin aggregator."""
from __future__ import annotations

import glob
import json
import os
import threading
from datetime import datetime
from typing import Any

from .constants import (
    DEFAULT_APP_DATA_ROOTS,
    DEFAULT_PRICING_PER_M,
    MODEL_PRICING_PER_M,
    TRANSCRIPT_ROOTS_ENV,
)
from .storage import get_data_dir, load_token_cache, save_token_cache

_CACHE_LOCK = threading.Lock()
_MEM_BINS_CACHE: dict[str, Any] = {}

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


def _transcript_roots() -> list[str]:
    """Resolve Antigravity transcript data roots, honoring QUOTA_MATRIX_TRANSCRIPT_ROOTS."""
    override = os.environ.get(TRANSCRIPT_ROOTS_ENV)
    if override is not None:
        return [p.strip() for p in override.split(os.pathsep) if p.strip()]
    return list(DEFAULT_APP_DATA_ROOTS)


def canonical_model_id(model_id: object) -> str:
    """Normalize thinking-effort model suffixes into base pricing family ID."""
    low = str(model_id or "").strip().lower()
    if not low or low == "unknown":
        return "orchestrator-neon"
    for suf in _EFFORT_SUFFIXES:
        if low.endswith(suf):
            return low[: -len(suf)]
    return low


def calc_step_usd_micros(canon_id: str, inp: int, ca: int, out: int) -> int:
    """Compute API-equivalent actual cost in integer micro-dollars ($1e-6)."""
    r_in, r_ca, r_out = MODEL_PRICING_PER_M.get(canon_id, DEFAULT_PRICING_PER_M)
    return round(inp * r_in + ca * r_ca + out * r_out)


def _parse_iso_ts(raw_ts: object, fallback: float) -> float:
    s = str(raw_ts or "").strip()
    if s:
        try:
            return datetime.fromisoformat(s.replace("Z", "+00:00")).timestamp()
        except Exception:  # noqa: BLE001
            pass
    return fallback


def _parse_transcript_bins(path: str, mtime: float) -> list[list[int]]:
    """Parse one transcript.jsonl into sorted per-minute token bins."""
    by_min: dict[int, list[int]] = {}
    last_model = ""
    try:
        with open(path, "r", encoding="utf-8", errors="ignore") as f:
            for line in f:
                if '"input_tokens"' not in line and '"output_tokens"' not in line and '"cache_read_tokens"' not in line:
                    continue
                try:
                    d = json.loads(line)
                except Exception:  # noqa: BLE001
                    continue
                if not isinstance(d, dict):
                    continue
                if d.get("model"):
                    last_model = str(d["model"])

                in_t = int(d.get("input_tokens") or 0)
                ca_t = int(d.get("cache_read_tokens") or 0)
                ou_t = int(d.get("output_tokens") or 0)
                if not (in_t or ca_t or ou_t):
                    continue

                ts = _parse_iso_ts(d.get("created_at"), mtime)
                min_ep = (int(ts) // 60) * 60
                canon = canonical_model_id(d.get("model") or last_model)
                usd_micros = calc_step_usd_micros(canon, in_t, ca_t, ou_t)

                row = by_min.get(min_ep)
                if row is None:
                    by_min[min_ep] = [1, in_t, ca_t, ou_t, usd_micros]
                else:
                    row[0] += 1
                    row[1] += in_t
                    row[2] += ca_t
                    row[3] += ou_t
                    row[4] += usd_micros
    except OSError:
        return []

    return [[m, v[0], v[1], v[2], v[3], v[4]] for m, v in sorted(by_min.items())]


def _scan_transcript_files(roots: list[str]) -> tuple[list[tuple[str, str, float, int]], tuple[Any, ...]]:
    """Scan roots for deduplicated transcript.jsonl files and build a fast stat signature."""
    found: list[tuple[str, str, float, int]] = []
    seen_cids: set[str] = set()
    sum_size = 0
    max_mtime = 0.0

    for root in roots:
        if not os.path.isdir(root):
            continue
        pattern = os.path.join(root, "brain", "*", ".system_generated", "logs", "transcript.jsonl")
        for fp in glob.glob(pattern):
            cid = os.path.basename(os.path.dirname(os.path.dirname(os.path.dirname(fp))))
            if not cid or cid in seen_cids:
                continue
            seen_cids.add(cid)
            try:
                st = os.stat(fp)
            except OSError:
                continue
            found.append((cid, fp, float(st.st_mtime), int(st.st_size)))
            sum_size += int(st.st_size)
            if st.st_mtime > max_mtime:
                max_mtime = float(st.st_mtime)

    sig = (tuple(roots), len(found), sum_size, max_mtime)
    return found, sig


def load_minute_bins(min_ts: int | None = None) -> list[tuple[int, int, int, int, int, int]]:
    """Return sorted combined per-minute token bins across all transcripts.

    Each tuple is (minute_epoch, calls, input_tokens, cache_read_tokens, output_tokens, usd_micros).
    Uses incremental mtime+size disk cache and in-memory memoization for sub-10ms warm queries.
    """
    roots = _transcript_roots()
    data_dir = get_data_dir()
    files_list, sig = _scan_transcript_files(roots)

    with _CACHE_LOCK:
        mem_key = (data_dir, sig)
        if _MEM_BINS_CACHE.get("key") == mem_key:
            merged: list[tuple[int, int, int, int, int, int]] = _MEM_BINS_CACHE["bins"]
        else:
            disk = load_token_cache()
            cached_files: dict[str, Any] = disk.get("files") if isinstance(disk.get("files"), dict) else {}
            dirty = False
            live_cids: set[str] = set()

            for cid, fp, mt, sz in files_list:
                live_cids.add(cid)
                ent = cached_files.get(cid)
                if (
                    not isinstance(ent, dict)
                    or float(ent.get("mtime") or 0.0) != mt
                    or int(ent.get("size") or -1) != sz
                    or not isinstance(ent.get("bins"), list)
                ):
                    cached_files[cid] = {
                        "mtime": mt,
                        "size": sz,
                        "bins": _parse_transcript_bins(fp, mt),
                    }
                    dirty = True

            for stale in [k for k in cached_files if k not in live_cids]:
                cached_files.pop(stale, None)
                dirty = True

            if dirty:
                disk["files"] = cached_files
                save_token_cache(disk)

            by_min: dict[int, list[int]] = {}
            for cid in live_cids:
                for b in cached_files[cid].get("bins") or []:
                    if not isinstance(b, list) or len(b) < 6:
                        continue
                    m = int(b[0])
                    acc = by_min.get(m)
                    if acc is None:
                        by_min[m] = [int(b[1]), int(b[2]), int(b[3]), int(b[4]), int(b[5])]
                    else:
                        acc[0] += int(b[1])
                        acc[1] += int(b[2])
                        acc[2] += int(b[3])
                        acc[3] += int(b[4])
                        acc[4] += int(b[5])

            merged = [(m, v[0], v[1], v[2], v[3], v[4]) for m, v in sorted(by_min.items())]
            _MEM_BINS_CACHE["key"] = mem_key
            _MEM_BINS_CACHE["bins"] = merged

    if min_ts is None:
        return merged
    return [row for row in merged if row[0] >= min_ts]
