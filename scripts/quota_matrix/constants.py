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
EXHAUSTED_THRESHOLD = 0.005

MAX_HISTORY_POINTS = 120
HISTORY_RETENTION_SEC = 7 * 86400
MAX_AVATAR_LEN = 12000
MAX_LOG_BYTES = 100 * 1024
TRIM_LOG_BYTES = 50 * 1024

STATE_VERSION = 4
DATA_DIR_ENV = "QUOTA_MATRIX_DATA_DIR"

DEFAULT_CONFIG: dict[str, Any] = {
    "poll_interval": 30,
    "theme_mode": "auto",   # "auto" | "dark" | "light"
    "sort_mode": "smart",   # "smart" | "quota" | "reset"
    "view_mode": "all",     # "focus" | "all"
    "privacy_mode": False,  # 防录屏脱敏
}


def clean_avatar(url: object) -> str:
    """Validate base64 avatar URI and bound payload size."""
    s = str(url or "").strip()
    return s if (s and len(s) <= MAX_AVATAR_LEN and AVATAR_RE.match(s)) else ""


def is_gemini_label(label: object) -> bool:
    """Return True if the model label belongs to Gemini / Orchestrator."""
    return bool(GEMINI_LABEL_RE.match(str(label or "").strip()))
