"""Public orchestrator facade, hook handler, and CLI entrypoint for Antigravity Quota Monitor."""
from __future__ import annotations

import json
import os
import sys
import time
from typing import Any

SCRIPT_DIR = os.path.dirname(os.path.abspath(__file__))
if SCRIPT_DIR not in sys.path:
    sys.path.insert(0, SCRIPT_DIR)

from quota_matrix import (  # noqa: E402
    DEFAULT_CONFIG,
    EXHAUSTED_THRESHOLD,
    FULL_THRESHOLD,
    WEEKLY_DETECT_THRESHOLD_SEC,
    WEEKLY_LIMIT_THRESHOLD,
    LoggedOutError,
    account_status,
    apply_plugin_update,
    build_usage_timeline,
    check_plugin_update,
    clean_avatar,
    compute_burn,
    default_state,
    dispatch_score,
    effective_pool,
    fetch_user_status,
    get_data_dir,
    get_snapshot,
    is_gemini_label,
    load_state,
    log_msg,
    normalize_account,
    parse_status,
    record_active_span,
    record_history,
    remove_account,
    save_state,
    set_account_meta,
    state_lock,
    summary_text,
    update_config,
)

# Backwards-compatible internal aliases for test suites and diagnostics
_account_status = account_status
_compute_burn = compute_burn
_default_state = default_state
_dispatch_score = dispatch_score
_effective_pool = effective_pool
_normalize_account = normalize_account


def _apply_record(st: dict[str, Any], parsed: dict[str, Any], now: float) -> None:
    email = parsed["email"]
    acct = st["accounts"].get(email)
    if acct is None:
        acct = {"email": email, "first_seen": now, "families": {}}
        normalize_account(acct)
        st["accounts"][email] = acct

    st["current"] = email
    acct["name"] = parsed["name"]
    acct["plan"] = parsed["plan"]
    acct["tier_id"] = parsed.get("tier_id", "")
    if parsed.get("avatar"):
        acct["avatar"] = parsed["avatar"]
    acct["families"] = parsed["families"]
    acct["last_seen"] = now
    for fam in acct["families"].values():
        fam["updated"] = now

    gw = parsed.get("gemini_weekly")
    if gw and (gw.get("reset") or 0) > now:
        acct["weekly_info"] = {
            "fraction": float(gw.get("fraction", 0.0)),
            "reset": float(gw.get("reset", 0.0)),
            "updated": now,
        }
    record_history(acct, now)
    record_active_span(st, email, now)


def tick(force_refresh: bool = True) -> dict[str, Any]:
    """Poll the local Language Server once and persist updated quota state."""
    parsed: dict[str, Any] | None = None
    fetch_err: Exception | None = None
    try:
        raw = fetch_user_status(force_refresh=force_refresh)
        parsed = parse_status(raw)
    except Exception as exc:  # noqa: BLE001
        fetch_err = exc

    with state_lock():
        st = load_state()
        now = time.time()
        if parsed is not None:
            _apply_record(st, parsed, now)
            st["connected"] = True
            st["status_state"] = "connected"
            st["consecutive_errors"] = 0
            st["last_error"] = ""
        else:
            st["connected"] = False
            errs = int(st.get("consecutive_errors") or 0) + 1
            st["consecutive_errors"] = errs
            st["status_state"] = "switching" if (isinstance(fetch_err, LoggedOutError) and errs <= 2) else "offline"
            msg = str(fetch_err)[:200]
            if msg != st.get("last_error"):
                log_msg(f"fetch error: {msg}")
            st["last_error"] = msg
        st["last_poll"] = now
        save_state(st)
    return st


def run_hook() -> None:
    """Handle Antigravity SessionStart, PreInvocation, and Stop lifecycle hooks."""
    payload: dict[str, Any] = {}
    try:
        raw = sys.stdin.read()
        if raw and raw.strip():
            payload = json.loads(raw)
    except Exception:  # noqa: BLE001
        payload = {}

    ev = str(payload.get("hookEventName") or "")
    inv_num = int(payload.get("invocationNum") or 0)
    try:
        last_poll = float(load_state().get("last_poll") or 0.0)
        elapsed = time.time() - last_poll
        if ev == "PreInvocation":
            # 仅首次输入且超过 2s 间隔做轻量本地缓存检测（~4ms），后续轮次零阻塞跳过
            if inv_num <= 1 and elapsed >= 2.0:
                tick(force_refresh=False)
        elif elapsed >= 1.5:
            tick(force_refresh=True)
    except Exception as exc:  # noqa: BLE001
        log_msg(f"hook error ({ev or 'unknown'}): {exc}")

    print(json.dumps({"decision": "allow"} if ev == "Stop" else {}))
    sys.stdout.flush()


__all__ = [
    "DEFAULT_CONFIG",
    "EXHAUSTED_THRESHOLD",
    "FULL_THRESHOLD",
    "LoggedOutError",
    "WEEKLY_DETECT_THRESHOLD_SEC",
    "WEEKLY_LIMIT_THRESHOLD",
    "apply_plugin_update",
    "build_usage_timeline",
    "check_plugin_update",
    "clean_avatar",
    "fetch_user_status",
    "get_data_dir",
    "get_snapshot",
    "is_gemini_label",
    "load_state",
    "log_msg",
    "parse_status",
    "remove_account",
    "run_hook",
    "save_state",
    "set_account_meta",
    "state_lock",
    "summary_text",
    "tick",
    "update_config",
]


if __name__ == "__main__":
    if "--hook" in sys.argv:
        run_hook()
        sys.exit(0)
    state = tick(force_refresh=True)
    print(summary_text(get_snapshot(state)))
