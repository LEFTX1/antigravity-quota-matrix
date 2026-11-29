"""Local Antigravity Language Server discovery, HTTP client, and response parser."""
from __future__ import annotations

import json
import os
import re
import time
import urllib.request
from datetime import datetime, timezone
from typing import Any

from .constants import (
    LEVEL_RE,
    WEEKLY_DETECT_THRESHOLD_SEC,
    WEEKLY_LIMIT_THRESHOLD,
    clean_avatar,
    is_gemini_label,
)
from .storage import get_data_dir

_PROC_START = time.time()
_ACTIVE_EP: tuple[str, str] | None = None


class LoggedOutError(RuntimeError):
    """Raised when the Language Server is reachable but no account is signed in."""


def _norm_addr(addr: object) -> str:
    if not addr:
        return ""
    return re.sub(r"^(?:localhost|\[::1\])(?=:)", "127.0.0.1", str(addr).strip(), flags=re.I)


def _pid_alive(pid: object) -> bool:
    try:
        pid_int = int(pid)  # type: ignore[arg-type]
        if pid_int <= 0:
            return False
    except Exception:  # noqa: BLE001
        return False

    if os.name == "nt":
        try:
            import ctypes

            k32 = ctypes.windll.kernel32
            handle = k32.OpenProcess(0x1000, False, pid_int)
            if not handle:
                return ctypes.GetLastError() == 5
            code = ctypes.c_ulong()
            ok = k32.GetExitCodeProcess(handle, ctypes.byref(code))
            k32.CloseHandle(handle)
            return bool(ok and code.value == 259)
        except Exception:  # noqa: BLE001
            return True

    try:
        os.kill(pid_int, 0)
        return True
    except OSError:
        return False


def _daemon_endpoints() -> list[tuple[str, str, bool]]:
    home = os.path.expanduser("~")
    files: list[tuple[float, str]] = []
    for sub in ("antigravity", "antigravity-ide"):
        daemon_dir = os.path.join(home, ".gemini", sub, "daemon")
        if not os.path.isdir(daemon_dir):
            continue
        try:
            for name in os.listdir(daemon_dir):
                if name.endswith(".json"):
                    fp = os.path.join(daemon_dir, name)
                    try:
                        files.append((os.path.getmtime(fp), fp))
                    except OSError:
                        pass
        except OSError:
            pass

    files.sort(reverse=True)
    found: list[tuple[str, str, bool]] = []
    for _, fp in files[:24]:
        try:
            with open(fp, "r", encoding="utf-8") as f:
                info = json.load(f)
            port, csrf = info.get("httpPort"), info.get("csrfToken")
            if port and csrf and _pid_alive(info.get("pid")):
                found.append((f"127.0.0.1:{port}", str(csrf), True))
        except Exception:  # noqa: BLE001
            continue
    return found


def _endpoints() -> list[tuple[str, str, bool]]:
    out: list[tuple[str, str, bool]] = []
    seen: set[tuple[str, str]] = set()

    def add(addr: object, csrf: str, persist: bool) -> None:
        na = _norm_addr(addr)
        if na and csrf and (na, csrf) not in seen:
            seen.add((na, csrf))
            out.append((na, csrf, persist))

    if _ACTIVE_EP:
        add(_ACTIVE_EP[0], _ACTIVE_EP[1], False)

    env_addr = _norm_addr(os.environ.get("ANTIGRAVITY_LS_ADDRESS"))
    env_csrf = os.environ.get("ANTIGRAVITY_CSRF_TOKEN") or ""
    hint: tuple[str, str, float] | None = None
    try:
        with open(os.path.join(get_data_dir(), "ls_endpoint.json"), "r", encoding="utf-8") as f:
            h = json.load(f)
        ha, hc = _norm_addr(h.get("addr")), str(h.get("csrf") or "")
        if ha and hc:
            hint = (ha, hc, float(h.get("ts") or 0))
    except Exception:  # noqa: BLE001
        pass

    if hint and hint[2] > _PROC_START and (hint[0], hint[1]) != (env_addr, env_csrf):
        add(hint[0], hint[1], False)
    if env_addr and env_csrf:
        add(env_addr, env_csrf, True)
    if hint:
        add(hint[0], hint[1], False)
    for da, dc, dp in _daemon_endpoints():
        add(da, dc, dp)
    return out


def _save_hint(addr: str, csrf: str) -> None:
    try:
        with open(os.path.join(get_data_dir(), "ls_endpoint.json"), "w", encoding="utf-8") as f:
            json.dump({"addr": _norm_addr(addr), "csrf": csrf, "ts": time.time()}, f)
    except OSError:
        pass


def fetch_user_status(timeout: float = 2.0, force_refresh: bool = True) -> dict[str, Any]:
    """Fetch GetUserStatus and RetrieveUserQuotaSummary from the active LS instance."""
    global _ACTIVE_EP
    eps = _endpoints()
    if not eps:
        raise RuntimeError("未找到 Antigravity Language Server 地址")

    last_err: Exception | None = None
    saw_logged_out = False

    for addr, csrf, persist in eps:
        req = urllib.request.Request(
            f"http://{addr}/exa.language_server_pb.LanguageServerService/GetUserStatus",
            data=b"{}",
            headers={"Content-Type": "application/json", "x-codeium-csrf-token": csrf},
        )
        try:
            with urllib.request.urlopen(req, timeout=timeout) as resp:
                data: dict[str, Any] = json.load(resp)
            email = ((data or {}).get("userStatus") or {}).get("email") or ""
            if email:
                _ACTIVE_EP = (addr, csrf)
                if persist:
                    _save_hint(addr, csrf)
                summary_bodies = [b'{"forceRefresh": true}', b"{}"] if force_refresh else [b"{}"]
                summary_timeout = max(float(timeout), 3.0) if force_refresh else float(timeout)
                for sbody in summary_bodies:
                    try:
                        sreq = urllib.request.Request(
                            f"http://{addr}/exa.language_server_pb.LanguageServerService/RetrieveUserQuotaSummary",
                            data=sbody,
                            headers={"Content-Type": "application/json", "x-codeium-csrf-token": csrf},
                        )
                        with urllib.request.urlopen(sreq, timeout=summary_timeout) as sresp:
                            data["_quotaSummary"] = json.load(sresp)
                        break
                    except Exception:  # noqa: BLE001
                        continue
                return data
            saw_logged_out = True
            if _ACTIVE_EP == (addr, csrf):
                _ACTIVE_EP = None
        except Exception as exc:  # noqa: BLE001
            if _ACTIVE_EP == (addr, csrf):
                _ACTIVE_EP = None
            last_err = exc

    if saw_logged_out:
        raise LoggedOutError("当前未登录 Antigravity 账号")
    raise RuntimeError(f"读取额度失败：{last_err}")


def _iso_to_epoch(iso_str: object) -> float:
    try:
        return datetime.fromisoformat(str(iso_str).replace("Z", "+00:00")).astimezone(timezone.utc).timestamp()
    except Exception:  # noqa: BLE001
        return 0.0


def parse_status(raw: dict[str, Any], now: float | None = None) -> dict[str, Any]:
    """Normalize raw LS userStatus + _quotaSummary payloads into account quota data."""
    u = (raw or {}).get("userStatus") or {}
    email = u.get("email") or ""
    if not email:
        raise LoggedOutError("当前未登录 Antigravity 账号")

    cur_ts = time.time() if now is None else float(now)
    plan = u.get("planStatus") or {}
    info = plan.get("planInfo") or {}
    tier = u.get("userTier") or {}
    fams: dict[str, dict[str, Any]] = {}

    for m in (u.get("cascadeModelConfigData") or {}).get("clientModelConfigs") or []:
        q = m.get("quotaInfo")
        if not q:
            continue
        label = m.get("label") or m.get("modelId") or "?"
        if not is_gemini_label(label):
            continue
        key = LEVEL_RE.sub("", label).strip() or label
        frac = float(q.get("remainingFraction") or 0.0)
        reset = _iso_to_epoch(q.get("resetTime")) if q.get("resetTime") else 0.0
        win = "weekly" if (reset and (reset - cur_ts) > WEEKLY_DETECT_THRESHOLD_SEC) else "5h"
        fam = fams.get(key)
        if fam is None:
            fams[key] = {"label": key, "fraction": frac, "reset": reset, "window": win}
        else:
            if frac < fam["fraction"]:
                fam["fraction"] = frac
            if reset and (not fam["reset"] or reset < fam["reset"]):
                fam["reset"] = reset
                fam["window"] = win

    summary_5h: dict[str, float] | None = None
    summary_wk: dict[str, float] | None = None
    for grp in ((raw or {}).get("_quotaSummary") or {}).get("response", {}).get("groups") or []:
        gname = str(grp.get("displayName") or "")
        buckets = grp.get("buckets") or []
        if "gemini" not in gname.lower() and not any(
            str(b.get("bucketId") or "").startswith("gemini-") for b in buckets
        ):
            continue
        for b in buckets:
            bid = str(b.get("bucketId") or "").lower()
            win_b = str(b.get("window") or "").lower()
            frac_b = float(b.get("remainingFraction") or 0.0)
            rst_b = _iso_to_epoch(b.get("resetTime")) if b.get("resetTime") else 0.0
            if bid == "gemini-5h" or win_b == "5h":
                summary_5h = {"fraction": frac_b, "reset": rst_b}
            elif bid == "gemini-weekly" or win_b == "weekly":
                summary_wk = {"fraction": frac_b, "reset": rst_b}

    # 周限达成/归零时（<= 5%）同步将 5h 池归 0，覆盖残留 5h 数据
    if summary_wk and summary_wk["reset"] > cur_ts and summary_wk["fraction"] <= WEEKLY_LIMIT_THRESHOLD:
        for fam in fams.values():
            fam["fraction"] = 0.0
            fam["reset"] = summary_wk["reset"]
            fam["window"] = "weekly"
    elif summary_5h:
        for fam in fams.values():
            fam["fraction"] = summary_5h["fraction"]
            if summary_5h["reset"]:
                fam["reset"] = summary_5h["reset"]
            fam["window"] = "5h"
    elif summary_wk and summary_wk["reset"] > cur_ts:
        for fam in fams.values():
            fam["fraction"] = summary_wk["fraction"]
            fam["reset"] = summary_wk["reset"]
            fam["window"] = "weekly"

    return {
        "email": email,
        "name": u.get("name") or "",
        "plan": tier.get("name") or info.get("planName") or "",
        "tier_id": tier.get("id") or "",
        "avatar": clean_avatar(u.get("profilePictureUrl")),
        "gemini_weekly": summary_wk,
        "families": fams,
    }
