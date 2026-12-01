"""Shared constants, thresholds, regexes, and default configuration schema."""
from __future__ import annotations

import os
import re
from typing import Any

PACKAGE_DIR = os.path.dirname(os.path.abspath(__file__))
SCRIPTS_DIR = os.path.dirname(PACKAGE_DIR)
PLUGIN_ROOT = os.path.dirname(SCRIPTS_DIR)

LEVEL_RE = re.compile(r"\s*\((low|medium|high|xhigh|minimal|max)\)\s*$", re.I)
AVATAR_RE = re.compile(r"^data:image/(?:png|jpeg|jpg|webp|gif);base64,[A-Za-z0-9+/=]+$")
GEMINI_LABEL_RE = re.compile(r"^(?:gemini|orchestrator)", re.I)

FULL_THRESHOLD = 0.999
WEEKLY_DETECT_THRESHOLD_SEC = int(6.5 * 3600)
WEEKLY_LIMIT_THRESHOLD = 0.05  # 周额度 <= 5% 视为已达周限制
EXHAUSTED_THRESHOLD = 0.01  # 5h 额度 <= 1%（含 <1%）视为已进入 5h 限制/冷却

MAX_HISTORY_POINTS = 1000
HISTORY_RETENTION_SEC = 7 * 86400
TIMELINE_SPAN_RETENTION_SEC = 14 * 86400
MAX_ACCOUNT_SPANS = 2000
SPAN_MERGE_GAP_SEC = 900
MAX_AVATAR_LEN = 12000
MAX_LOG_BYTES = 100 * 1024
TRIM_LOG_BYTES = 50 * 1024

STATE_VERSION = 4
DATA_DIR_ENV = "QUOTA_MATRIX_DATA_DIR"
TRANSCRIPT_ROOTS_ENV = "QUOTA_MATRIX_TRANSCRIPT_ROOTS"

TOKEN_CACHE_VERSION = 1
TOKEN_CACHE_FILENAME = f"token_cache_v{TOKEN_CACHE_VERSION}.json"

DEFAULT_APP_DATA_ROOTS: tuple[str, ...] = (
    os.path.join(os.path.expanduser("~"), ".gemini", "antigravity"),
    os.path.join(os.path.expanduser("~"), ".gemini", "antigravity-ide"),
    os.path.join(os.path.expanduser("~"), ".gemini", "antigravity-cli"),
)

TIMELINE_RANGES: dict[str, tuple[int, int]] = {
    "1h": (3600, 60),
    "6h": (6 * 3600, 300),
    "24h": (86400, 600),
    "7d": (7 * 86400, 3600),
}

# Public API benchmark pricing ($ per 1M tokens: input, cache_read, output)
MODEL_PRICING_PER_M: dict[str, tuple[float, float, float]] = {
    "claude-opus-5-5": (15.0, 1.50, 75.0),
    "claude-sonnet-5-5": (3.0, 0.30, 15.0),
    "claude-sonnet-4-6": (3.0, 0.30, 15.0),
    "gemini-4-hydrogen": (1.25, 0.31, 10.0),
    "gemini-4-neon": (1.25, 0.31, 10.0),
    "gemini-4-carbon": (1.25, 0.31, 10.0),
    "orchestrator-neon": (2.00, 0.25, 10.0),
    "gemini-4-argon": (0.30, 0.075, 2.50),
    "gemini-3.8-flash": (0.30, 0.075, 2.50),
    "gemini-flash-worker-agy": (0.30, 0.075, 2.50),
}
DEFAULT_PRICING_PER_M: tuple[float, float, float] = (1.50, 0.20, 8.00)

DEFAULT_CONFIG: dict[str, Any] = {
    "poll_interval": 30,
    "theme_mode": "auto",           # "auto" | "dark" | "light"
    "sort_mode": "smart",           # "smart" | "quota" | "reset"
    "view_mode": "all",             # "focus" | "all"
    "privacy_mode": False,          # 防录屏脱敏
    "timeline_open": False,         # 消耗与速率时间线展开状态
    "timeline_scope": "all",        # "all" | <account email>
    "timeline_metric": "tokens",    # "tokens" | "quota"
    "timeline_token_unit": "fresh", # "fresh" | "total" | "usd"
    "timeline_range": "24h",        # "1h" | "6h" | "24h" | "7d"
}


def clean_avatar(url: object) -> str:
    """Validate base64 avatar URI and bound payload size."""
    s = str(url or "").strip()
    return s if (s and len(s) <= MAX_AVATAR_LEN and AVATAR_RE.match(s)) else ""


def is_gemini_label(label: object) -> bool:
    """Return True if the model label belongs to Gemini / Orchestrator."""
    return bool(GEMINI_LABEL_RE.match(str(label or "").strip()))
