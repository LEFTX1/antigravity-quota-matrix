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
TIMELINE_SPAN_RETENTION_SEC = 45 * 86400
CONV_SPAN_RETENTION_SEC = 45 * 86400
MAX_ACCOUNT_SPANS = 4000
MAX_CONV_ACCOUNTS = 5000
SPAN_MERGE_GAP_SEC = 900
MAX_AVATAR_LEN = 12000
MAX_LOG_BYTES = 100 * 1024
TRIM_LOG_BYTES = 50 * 1024

STATE_VERSION = 5
DATA_DIR_ENV = "QUOTA_MATRIX_DATA_DIR"
TRANSCRIPT_ROOTS_ENV = "QUOTA_MATRIX_TRANSCRIPT_ROOTS"

TOKEN_CACHE_VERSION = 2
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
    "14d": (14 * 86400, 86400),
    "30d": (30 * 86400, 86400),
}

# Promotional pricing cutoff date (local YYYY-MM-DD); after this date "auto" switches to standard rates.
PROMO_PRICING_CUTOFF_DATE = "2026-12-01"

# Public API benchmark promo pricing ($ per 1M tokens: input, cache_read, output)
MODEL_PRICING_PER_M: dict[str, tuple[float, float, float]] = {
    "claude-opus-5-5": (15.0, 1.50, 75.0),
    "claude-opus-4-6": (5.00, 0.50, 25.0),
    "claude-sonnet-5-5": (3.00, 0.30, 15.0),
    "claude-sonnet-4-6": (3.00, 0.30, 15.0),
    "gemini-4-hydrogen": (1.25, 0.31, 10.0),
    "gemini-4-neon": (2.00, 0.20, 12.0),
    "gemini-4-carbon": (2.00, 0.20, 12.0),
    "gemini-3.5-pro": (2.00, 0.20, 12.0),
    "gemini-3-pro": (2.00, 0.20, 12.0),
    "gemini-3-flash": (0.50, 0.05, 3.00),
    "orchestrator-neon": (2.00, 0.20, 10.0),
    "gemini-4-argon": (0.30, 0.075, 2.50),
    "gemini-3.8-flash": (0.30, 0.075, 2.50),
    "gemini-flash-worker-agy": (0.30, 0.075, 2.50),
}
STANDARD_PRICING_OVERRIDES_PER_M: dict[str, tuple[float, float, float]] = {
    "gemini-4-carbon": (4.00, 0.20, 20.0),
    "gemini-4-argon": (0.80, 0.08, 4.00),
    "orchestrator-neon": (4.00, 0.20, 20.0),
}
DEFAULT_PRICING_PER_M: tuple[float, float, float] = (1.50, 0.20, 8.00)

# Step-level cache baseline & spike detection thresholds
CACHE_TTL_WARN_SEC = 300
CACHE_TTL_HARD_SEC = 3600
COMPACTION_DROP_RATIO = 0.65
COMPACTION_MIN_CTX = 20000
TAIL_SLACK_TOKENS = 2048
MIN_CACHE_MISS_RATIO = 0.015
MAX_CACHE_MISS_RATIO = 0.030
BOUNDARY_CUT_MIN_TOKENS = 5000
BOUNDARY_CUT_MAX_TOKENS = 28000
SPIKE_MULTIPLIER_THRESHOLD = 1.8
SPIKE_MIN_WASTE_TOKENS = 15000
STEP_WASTE_ALERT_TOKENS = 10000
DEFAULT_GAP_LIMIT = 25

DEFAULT_CONFIG: dict[str, Any] = {
    "poll_interval": 30,
    "theme_mode": "auto",           # "auto" | "dark" | "light"
    "sort_mode": "smart",           # "smart" | "quota" | "reset"
    "view_mode": "all",             # "focus" | "all"
    "privacy_mode": False,          # 防录屏脱敏
    "timeline_open": False,         # 消耗与速率时间线展开状态
    "timeline_scope": "all",        # "all" | <account email> | "__unattributed__"
    "timeline_metric": "tokens",    # "tokens" | "quota"
    "timeline_token_unit": "fresh", # "fresh" | "total" | "usd"
    "timeline_range": "24h",        # "1h" | "6h" | "24h" | "7d" | "14d" | "30d"
    "timeline_granularity": "auto", # "auto" | "bucket" | "day"
    "timeline_subtab": "curves",    # "curves" | "daily" | "gaps"
    "timeline_show_theo": True,     # 叠加命中缓存理论曲线与浪费差值阴影
    "pricing_mode": "auto",         # "auto" | "promo" | "standard"
    "cache_ttl_sec": CACHE_TTL_HARD_SEC,  # 活跃缓存判断最大间隔（300~3600 秒）
}


def clean_avatar(url: object) -> str:
    """Validate base64 avatar URI and bound payload size."""
    s = str(url or "").strip()
    return s if (s and len(s) <= MAX_AVATAR_LEN and AVATAR_RE.match(s)) else ""


def is_gemini_label(label: object) -> bool:
    """Return True if the model label belongs to Gemini / Orchestrator."""
    return bool(GEMINI_LABEL_RE.match(str(label or "").strip()))
