"""Local JSON state persistence, cross-process file lock, and rotating logger."""
from __future__ import annotations

import json
import os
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
    """Return the runtime data directory, honoring QUOTA_MATRIX_DATA_DIR."""
    env_dir = os.environ.get(DATA_DIR_ENV)
    target = os.path.abspath(env_dir) if env_dir else os.path.join(PLUGIN_ROOT, "data")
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
    st["version"] = STATE_VERSION
    if st.get("status_state") not in ("connected", "switching", "offline"):
        st["status_state"] = "connected" if st.get("connected") else "offline"

    for acct in st["accounts"].values():
        if isinstance(acct, dict):
            normalize_account(acct)
    return st


def save_state(st: dict[str, Any]) -> None:
    """Atomically write state.json with brief retry on Windows lock contention."""
    path = os.path.join(get_data_dir(), "state.json")
    tmp = f"{path}.{os.getpid()}.{threading.get_ident()}.tmp"
    try:
        with open(tmp, "w", encoding="utf-8") as f:
            json.dump(st, f, ensure_ascii=False, indent=1)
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
