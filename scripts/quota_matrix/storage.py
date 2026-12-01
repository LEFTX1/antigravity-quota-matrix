"""Local JSON state persistence, cross-process file lock, and rotating logger."""
from __future__ import annotations

import json
import os
import shutil
import threading
import time
from contextlib import contextmanager
from datetime import datetime
from typing import Any, Iterator

from .constants import (
    DATA_DIR_ENV,
    DEFAULT_CONFIG,
    MAX_LOG_BYTES,
    PLUGIN_ROOT,
    STATE_VERSION,
    TIMELINE_RANGES,
    TOKEN_CACHE_FILENAME,
    TOKEN_CACHE_VERSION,
    TRIM_LOG_BYTES,
    clean_avatar,
    is_gemini_label,
)

_PROC_LOCK = threading.RLock()
_OBSOLETE_ACCOUNT_KEYS = (
    "weekly",
    "weekly_auto",
    "weekly_exhausted",
    "manual_exhausted",
    "manual_exhausted_pools",
    "weekly_info_by_pool",
    "low_announced",
    "credits",
)


def get_data_dir() -> str:
    """Return runtime data directory, honoring QUOTA_MATRIX_DATA_DIR then PLUGIN_DATA."""
    env_dir = os.environ.get(DATA_DIR_ENV)
    if env_dir:
        target = os.path.abspath(env_dir)
        os.makedirs(target, exist_ok=True)
        return target

    plugin_data = os.environ.get("PLUGIN_DATA")
    if plugin_data:
        target = os.path.abspath(plugin_data)
        os.makedirs(target, exist_ok=True)
        legacy_dir = os.path.join(PLUGIN_ROOT, "data")
        if os.path.normcase(target) != os.path.normcase(os.path.abspath(legacy_dir)):
            for fname in ("state.json", TOKEN_CACHE_FILENAME):
                src = os.path.join(legacy_dir, fname)
                dst = os.path.join(target, fname)
                if os.path.isfile(src) and not os.path.exists(dst):
                    try:
                        shutil.copy2(src, dst)
                    except OSError:
                        pass
        return target

    target = os.path.join(PLUGIN_ROOT, "data")
    os.makedirs(target, exist_ok=True)
    return target


def log_msg(msg: str) -> None:
    """Append a timestamped log line with automatic tail truncation."""
    try:
        path = os.path.join(get_data_dir(), "quota.log")
        if os.path.exists(path) and os.path.getsize(path) > MAX_LOG_BYTES:
            with open(path, "rb") as rf:
                rf.seek(-TRIM_LOG_BYTES, os.SEEK_END)
                tail = rf.read()
            nl = tail.find(b"\n")
            if nl != -1:
                tail = tail[nl + 1:]
            with open(path, "wb") as wf:
                wf.write(tail)
        with open(path, "a", encoding="utf-8") as f:
            f.write(f"{datetime.now().isoformat(timespec='seconds')} {msg}\n")
    except OSError:
        pass


@contextmanager
def state_lock(timeout: float = 6.0) -> Iterator[None]:
    """Acquire a reentrant thread + exclusive lockfile guard around state.json."""
    path = os.path.join(get_data_dir(), "state.lock")
    with _PROC_LOCK:
        start = time.time()
        held = False
        while True:
            try:
                os.close(os.open(path, os.O_CREAT | os.O_EXCL | os.O_WRONLY))
                held = True
                break
            except FileExistsError:
                try:
                    if time.time() - os.path.getmtime(path) > 12:
                        os.remove(path)
                        continue
                except OSError:
                    pass
                if time.time() - start > timeout:
                    raise TimeoutError("state.lock acquisition timed out")
                time.sleep(0.05)
            except OSError as exc:
                raise TimeoutError(f"state.lock error: {exc}") from exc
        try:
            yield
        finally:
            if held:
                try:
                    os.remove(path)
                except OSError:
                    pass


def default_state() -> dict[str, Any]:
    """Create a fresh state dictionary matching the current schema."""
    return {
        "version": STATE_VERSION,
        "current": None,
        "accounts": {},
        "spans": [],
        "config": dict(DEFAULT_CONFIG),
        "connected": False,
        "status_state": "offline",
        "consecutive_errors": 0,
        "last_error": "",
        "last_poll": 0,
    }


def normalize_account(acct: dict[str, Any]) -> None:
    """Migrate legacy account keys in place and sanitize family entries."""
    for key in _OBSOLETE_ACCOUNT_KEYS:
        acct.pop(key, None)
    acct.setdefault("families", {})
    acct.setdefault("alias", "")
    acct["pinned"] = bool(acct.get("pinned", False))
    acct["avatar"] = clean_avatar(acct.get("avatar"))
    acct.setdefault("tier_id", "")
    if not isinstance(acct.get("history"), list):
        acct["history"] = []
    wi = acct.get("weekly_info")
    if not isinstance(wi, dict) or not wi.get("reset"):
        acct.pop("weekly_info", None)
    for fam_key in list(acct["families"].keys()):
        fam = acct["families"][fam_key]
        if not isinstance(fam, dict) or not is_gemini_label(fam.get("label") or fam_key):
            acct["families"].pop(fam_key, None)


def load_state() -> dict[str, Any]:
    """Read and normalize state.json from the data directory."""
    path = os.path.join(get_data_dir(), "state.json")
    try:
        with open(path, "r", encoding="utf-8") as f:
            st = json.load(f)
    except Exception:  # noqa: BLE001
        st = default_state()
    if not isinstance(st, dict):
        st = default_state()

    st.pop("events", None)
    for k, v in default_state().items():
        st.setdefault(k, v)

    raw_cfg = st.get("config") if isinstance(st.get("config"), dict) else {}
    st["config"] = {k: raw_cfg.get(k, DEFAULT_CONFIG[k]) for k in DEFAULT_CONFIG}

    if not isinstance(st.get("accounts"), dict):
        st["accounts"] = {}
    raw_spans = st.get("spans")
    clean_spans: list[dict[str, Any]] = []
    if isinstance(raw_spans, list):
        for sp in raw_spans:
            if not isinstance(sp, dict):
                continue
            em = str(sp.get("email") or "").strip()
            s0 = int(sp.get("start") or 0)
            s1 = int(sp.get("end") or 0)
            if em and s0 > 0 and s1 >= s0:
                clean_spans.append({"email": em, "start": s0, "end": s1})
    st["spans"] = clean_spans
    st["version"] = STATE_VERSION
    if st.get("status_state") not in ("connected", "switching", "offline"):
        st["status_state"] = "connected" if st.get("connected") else "offline"

    for acct in st["accounts"].values():
        if isinstance(acct, dict):
            normalize_account(acct)
    return st


def _atomic_write_json(path: str, payload: Any, indent: int | None = None) -> None:
    """Atomically write JSON payload with brief retry on Windows lock contention."""
    tmp = f"{path}.{os.getpid()}.{threading.get_ident()}.tmp"
    try:
        with open(tmp, "w", encoding="utf-8") as f:
            json.dump(payload, f, ensure_ascii=False, indent=indent)
        last_err: PermissionError | None = None
        for _ in range(6):
            try:
                os.replace(tmp, path)
                return
            except PermissionError as exc:
                last_err = exc
                time.sleep(0.025)
        if last_err is not None:
            raise last_err
    finally:
        if os.path.exists(tmp):
            try:
                os.remove(tmp)
            except OSError:
                pass


def save_state(st: dict[str, Any]) -> None:
    """Atomically write state.json with brief retry on Windows lock contention."""
    path = os.path.join(get_data_dir(), "state.json")
    _atomic_write_json(path, st, indent=1)


def load_token_cache() -> dict[str, Any]:
    """Load incremental transcript token bin cache from the active data directory."""
    path = os.path.join(get_data_dir(), TOKEN_CACHE_FILENAME)
    try:
        with open(path, "r", encoding="utf-8") as f:
            data = json.load(f)
        if isinstance(data, dict) and data.get("v") == TOKEN_CACHE_VERSION and isinstance(data.get("files"), dict):
            return data
    except Exception:  # noqa: BLE001
        pass
    return {"v": TOKEN_CACHE_VERSION, "files": {}}


def save_token_cache(cache: dict[str, Any]) -> None:
    """Atomically persist incremental transcript token bin cache."""
    path = os.path.join(get_data_dir(), TOKEN_CACHE_FILENAME)
    try:
        _atomic_write_json(path, cache, indent=None)
    except OSError:
        pass


def update_config(**kwargs: Any) -> dict[str, Any]:
    """Validate and persist UI/poller configuration fields."""
    with state_lock():
        st = load_state()
        for k, v in kwargs.items():
            if v is None or k not in DEFAULT_CONFIG:
                continue
            if k == "poll_interval":
                v = max(5, min(600, int(v)))
            elif k == "theme_mode":
                v = str(v) if str(v) in ("auto", "dark", "light") else "auto"
            elif k == "sort_mode":
                v = str(v) if str(v) in ("smart", "quota", "reset") else "smart"
            elif k == "view_mode":
                v = str(v) if str(v) in ("focus", "all") else "all"
            elif k == "timeline_metric":
                v = str(v) if str(v) in ("tokens", "quota") else "tokens"
            elif k == "timeline_token_unit":
                v = str(v) if str(v) in ("fresh", "total", "usd") else "fresh"
            elif k == "timeline_range":
                v = str(v) if str(v) in TIMELINE_RANGES else "24h"
            elif k == "timeline_scope":
                v = str(v).strip()[:128] or "all"
            elif isinstance(DEFAULT_CONFIG[k], bool):
                v = bool(v)
            st["config"][k] = v
        save_state(st)
        return st["config"]


def remove_account(email: str) -> bool:
    """Delete a stored account record from state.json."""
    with state_lock():
        st = load_state()
        removed = st["accounts"].pop(email, None) is not None
        if st.get("spans"):
            st["spans"] = [sp for sp in st["spans"] if sp.get("email") != email]
        if st.get("config", {}).get("timeline_scope") == email:
            st["config"]["timeline_scope"] = "all"
        save_state(st)
        return removed


def set_account_meta(
    email: str,
    alias: str | None = None,
    pinned: bool | None = None,
) -> dict[str, Any]:
    """Update alias and/or pinned flag for a tracked account."""
    with state_lock():
        st = load_state()
        if not email or email not in st["accounts"]:
            raise RuntimeError("找不到该账号记录")
        acct = st["accounts"][email]
        if alias is not None:
            acct["alias"] = str(alias).strip()[:32]
        if pinned is not None:
            acct["pinned"] = bool(pinned)
        save_state(st)
        return st
