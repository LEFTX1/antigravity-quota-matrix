"""Incremental local transcript.jsonl parser, per-conversation diagnostics, and bin loader."""
from __future__ import annotations

import glob
import os
import threading
import time
from typing import Any

from .cache_diag import (
    analyze_transcript_file,
    calc_step_usd_micros,
    canonical_model_id,
    load_conversation_titles,
    resolve_pricing_mode,
)
from .constants import CACHE_TTL_HARD_SEC, DEFAULT_APP_DATA_ROOTS, TRANSCRIPT_ROOTS_ENV
from .storage import get_data_dir, load_token_cache, save_token_cache

_CACHE_LOCK = threading.Lock()
_MEM_DIAG_CACHE: dict[str, Any] = {}


def _transcript_roots() -> list[str]:
    """Resolve Antigravity transcript data roots, honoring QUOTA_MATRIX_TRANSCRIPT_ROOTS."""
    override = os.environ.get(TRANSCRIPT_ROOTS_ENV)
    if override is not None:
        return [p.strip() for p in override.split(os.pathsep) if p.strip()]
    return list(DEFAULT_APP_DATA_ROOTS)


def _scan_transcript_files(
    roots: list[str],
    use_full: bool = False,
) -> tuple[list[tuple[str, str, float, int]], tuple[Any, ...]]:
    """Scan roots for deduplicated transcript JSONL files and build a fast stat signature."""
    found: list[tuple[str, str, float, int]] = []
    seen_cids: set[str] = set()
    sum_size = 0
    max_mtime = 0.0
    target_name = "transcript_full.jsonl" if use_full else "transcript.jsonl"

    for root in roots:
        if not os.path.isdir(root):
            continue
        pattern = os.path.join(root, "brain", "*", ".system_generated", "logs", target_name)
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


def find_conversation_transcript_path(cid: str) -> str | None:
    """Resolve the fullest available local transcript path for one conversation ID."""
    cid_s = str(cid or "").strip()
    if not cid_s or "/" in cid_s or "\\" in cid_s or ".." in cid_s:
        return None
    for root in _transcript_roots():
        base = os.path.join(root, "brain", cid_s, ".system_generated", "logs")
        full_p = os.path.join(base, "transcript_full.jsonl")
        if os.path.isfile(full_p):
            return full_p
        compact_p = os.path.join(base, "transcript.jsonl")
        if os.path.isfile(compact_p):
            return compact_p
    return None


def load_token_diagnostics(
    max_ttl_sec: int = CACHE_TTL_HARD_SEC,
    pricing_mode: str = "auto",
    now: float | None = None,
) -> dict[str, Any]:
    """Return cached per-conversation diagnostics (bins, daily rollups, summaries, and titles)."""
    roots = _transcript_roots()
    data_dir = get_data_dir()
    files_list, sig = _scan_transcript_files(roots, use_full=False)
    cur_ts = time.time() if now is None else float(now)
    cfg_mode, eff_mode = resolve_pricing_mode(pricing_mode, now=cur_ts)
    cfg_key = [int(max_ttl_sec), cfg_mode, eff_mode]

    with _CACHE_LOCK:
        mem_key = (data_dir, sig, tuple(cfg_key))
        cached_mem = _MEM_DIAG_CACHE.get(mem_key)
        if cached_mem is not None:
            return cached_mem

        disk = load_token_cache()
        cached_files: dict[str, Any] = disk.get("files") if isinstance(disk.get("files"), dict) else {}
        dirty = False
        live_cids: list[str] = []

        for cid, fp, mt, sz in files_list:
            live_cids.append(cid)
            ent = cached_files.get(cid)
            if (
                not isinstance(ent, dict)
                or float(ent.get("mtime") or 0.0) != mt
                or int(ent.get("size") or -1) != sz
                or ent.get("cfg") != cfg_key
                or not isinstance(ent.get("bins"), list)
                or not isinstance(ent.get("days"), dict)
                or not isinstance(ent.get("summary"), dict)
                or not isinstance(ent.get("anomalies"), list)
                or int(ent.get("anom_v") or 0) != 2
            ):
                parsed = analyze_transcript_file(
                    fp,
                    mt,
                    max_ttl_sec=max_ttl_sec,
                    pricing_mode=cfg_mode,
                    now=cur_ts,
                    collect_steps=False,
                )
                cached_files[cid] = {
                    "mtime": mt,
                    "size": sz,
                    "cfg": cfg_key,
                    "anom_v": 2,
                    "first_ts": parsed.get("first_ts", 0),
                    "last_ts": parsed.get("last_ts", 0),
                    "title_hint": parsed.get("title_hint", ""),
                    "bins": parsed.get("bins", []),
                    "days": parsed.get("days", {}),
                    "summary": parsed.get("summary", {}),
                    "anomalies": parsed.get("anomalies", []),
                }
                dirty = True

        live_set = set(live_cids)
        for stale in [k for k in cached_files if k not in live_set]:
            cached_files.pop(stale, None)
            dirty = True

        if dirty:
            disk["files"] = cached_files
            save_token_cache(disk)

        titles = load_conversation_titles(roots)
        convs_out: dict[str, dict[str, Any]] = {}
        for cid in live_cids:
            ent = cached_files[cid]
            tinfo = titles.get(cid) or {}
            title = str(tinfo.get("title") or "").strip() or str(ent.get("title_hint") or "").strip() or cid[:8]
            convs_out[cid] = {
                "cid": cid,
                "title": title,
                "has_db_title": bool(tinfo.get("title")),
                "first_ts": int(ent.get("first_ts") or 0),
                "last_ts": int(ent.get("last_ts") or 0),
                "title_hint": str(ent.get("title_hint") or ""),
                "bins": ent.get("bins") or [],
                "days": ent.get("days") or {},
                "summary": ent.get("summary") or {},
                "anomalies": ent.get("anomalies") or [],
            }

        result = {
            "pricing_mode": cfg_mode,
            "effective_pricing_mode": eff_mode,
            "max_ttl_sec": int(max_ttl_sec),
            "conversations": convs_out,
        }
        _MEM_DIAG_CACHE.clear()
        _MEM_DIAG_CACHE[mem_key] = result
        return result


def load_conversation_detail(
    cid: str,
    max_ttl_sec: int = CACHE_TTL_HARD_SEC,
    pricing_mode: str = "auto",
    now: float | None = None,
) -> dict[str, Any]:
    """Load step-by-step cache forensics and exact <USER_REQUEST> prompts for one conversation."""
    fp = find_conversation_transcript_path(cid)
    if not fp:
        return {"found": False, "cid": cid}
    try:
        mt = float(os.path.getmtime(fp))
    except OSError:
        return {"found": False, "cid": cid}
    parsed = analyze_transcript_file(
        fp,
        mt,
        max_ttl_sec=max_ttl_sec,
        pricing_mode=pricing_mode,
        now=now,
        collect_steps=True,
    )
    titles = load_conversation_titles(_transcript_roots())
    tinfo = titles.get(cid) or {}
    title = str(tinfo.get("title") or "").strip() or str(parsed.get("title_hint") or "").strip() or cid[:8]
    return {
        "found": True,
        "cid": cid,
        "title": title,
        "first_ts": parsed.get("first_ts", 0),
        "last_ts": parsed.get("last_ts", 0),
        "summary": parsed.get("summary", {}),
        "days": parsed.get("days", {}),
        "steps": parsed.get("steps", []),
        "prompts": parsed.get("prompts", []),
    }


def load_minute_bins(min_ts: int | None = None) -> list[tuple[int, int, int, int, int, int]]:
    """Return sorted combined per-minute legacy 6-tuples for backwards compatibility."""
    diag = load_token_diagnostics()
    by_min: dict[int, list[int]] = {}
    for ent in (diag.get("conversations") or {}).values():
        for b in ent.get("bins") or []:
            if not isinstance(b, list) or len(b) < 6:
                continue
            m = int(b[0])
            if min_ts is not None and m < min_ts:
                continue
            acc = by_min.get(m)
            if acc is None:
                by_min[m] = [int(b[1]), int(b[2]), int(b[3]), int(b[4]), int(b[5])]
            else:
                acc[0] += int(b[1])
                acc[1] += int(b[2])
                acc[2] += int(b[3])
                acc[3] += int(b[4])
                acc[4] += int(b[5])
    return [(m, v[0], v[1], v[2], v[3], v[4]) for m, v in sorted(by_min.items())]


__all__ = [
    "calc_step_usd_micros",
    "canonical_model_id",
    "find_conversation_transcript_path",
    "load_conversation_detail",
    "load_minute_bins",
    "load_token_diagnostics",
]
