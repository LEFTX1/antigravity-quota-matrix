"""Internal domain modules for Antigravity Quota Monitor (额度监控)."""
from __future__ import annotations

from .analytics import (
    account_status,
    compute_burn,
    dispatch_score,
    effective_pool,
    get_snapshot,
    record_active_span,
    record_history,
    summary_text,
)
from .constants import (
    DEFAULT_CONFIG,
    EXHAUSTED_THRESHOLD,
    FULL_THRESHOLD,
    WEEKLY_DETECT_THRESHOLD_SEC,
    WEEKLY_LIMIT_THRESHOLD,
    clean_avatar,
    is_gemini_label,
)
from .ls_client import LoggedOutError, fetch_user_status, parse_status
from .storage import (
    default_state,
    get_data_dir,
    load_state,
    load_token_cache,
    log_msg,
    normalize_account,
    remove_account,
    save_state,
    save_token_cache,
    set_account_meta,
    state_lock,
    update_config,
)
from .timeline import build_account_spans, build_usage_timeline
from .updater import apply_plugin_update, check_plugin_update

__all__ = [
    "DEFAULT_CONFIG",
    "EXHAUSTED_THRESHOLD",
    "FULL_THRESHOLD",
    "LoggedOutError",
    "WEEKLY_DETECT_THRESHOLD_SEC",
    "WEEKLY_LIMIT_THRESHOLD",
    "account_status",
    "apply_plugin_update",
    "build_account_spans",
    "build_usage_timeline",
    "check_plugin_update",
    "clean_avatar",
    "compute_burn",
    "default_state",
    "dispatch_score",
    "effective_pool",
    "fetch_user_status",
    "get_data_dir",
    "get_snapshot",
    "is_gemini_label",
    "load_state",
    "load_token_cache",
    "log_msg",
    "normalize_account",
    "parse_status",
    "record_active_span",
    "record_history",
    "remove_account",
    "save_state",
    "save_token_cache",
    "set_account_meta",
    "state_lock",
    "summary_text",
    "update_config",
]
