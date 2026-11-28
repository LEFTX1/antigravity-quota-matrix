"""额度监控核心：读取 Antigravity LS 额度 → Gemini 5h/周限双桶融合与燃速预测 → 多账号智能调度 → 弹窗与持久化。

数据来源：本机 Language Server 的 GetUserStatus 与 RetrieveUserQuotaSummary（只读）。
"""
import json
import os
import re
import sys
import threading
import time
import urllib.request
from contextlib import contextmanager
from datetime import datetime, timezone

SCRIPT_DIR = os.path.dirname(os.path.abspath(__file__))
PLUGIN_ROOT = os.path.dirname(SCRIPT_DIR)
if SCRIPT_DIR not in sys.path:
    sys.path.insert(0, SCRIPT_DIR)

import notify  # noqa: E402

LEVEL_RE = re.compile(r"\s*\((low|medium|high|xhigh|minimal|max)\)\s*$", re.I)
AVATAR_RE = re.compile(r"^data:image/(?:png|jpeg|jpg|webp|gif);base64,[A-Za-z0-9+/=]+$")

FULL_THRESHOLD = 0.999  # 剩余 >=99.9% 视为未消耗，刷新时不弹窗
MAX_EVENTS = 200
SHORT_WINDOW_SEC = 5 * 3600  # 18000s
WEEKLY_DETECT_THRESHOLD_SEC = int(6.5 * 3600)  # 23400s：5h 窗口上限为 5h，超过 6.5h 即为周限
WEEKLY_LIMIT_THRESHOLD = 0.05  # 周额度剩余 <= 5% 视为已达周限制
MAX_HISTORY_POINTS = 120
HISTORY_RETENTION_SEC = 7 * 86400
MAX_AVATAR_LEN = 12000
MAX_LOG_BYTES = 200 * 1024
TRIM_LOG_BYTES = 100 * 1024

DEFAULT_CONFIG = {
    "poll_interval": 30,
    "notify_on_reset": True,
    "notify_on_switch": True,
    "notify_on_low": True,
    "low_threshold": 0.15,
    "notify_sound": True,
    "theme_mode": "auto",   # "auto" | "dark" | "light"
    "sort_mode": "smart",   # "smart" | "quota" | "reset"
    "view_mode": "all",     # "focus" (仅当前账号) | "all" (全景)
    "privacy_mode": False,  # 隐私脱敏模式：遮挡用户名、邮箱与头像
}

VALID_POOLS = ("gemini",)

_PROC_LOCK = threading.RLock()
_PROC_START = time.time()
_ACTIVE_EP = None


class LoggedOutError(RuntimeError):
    """Language Server 在线但当前未登录 Antigravity 账号。"""


# ---------------------------------------------------------------- 存储与并发锁
def get_data_dir():
    env_dir = os.environ.get("QUOTA_MATRIX_DATA_DIR")
    d = os.path.abspath(env_dir) if env_dir else os.path.join(PLUGIN_ROOT, "data")
    os.makedirs(d, exist_ok=True)
    return d


def log_msg(msg):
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
    except Exception:
        pass


@contextmanager
def state_lock(timeout=8.0):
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
                    if time.time() - os.path.getmtime(path) > 15:
                        os.remove(path)
                        continue
                except OSError:
                    pass
                if time.time() - start > timeout:
                    raise TimeoutError("state.lock acquisition timed out")
                time.sleep(0.05)
            except OSError as e:
                raise TimeoutError(f"state.lock error: {e}") from e
        try:
            yield
        finally:
            if held:
                try:
                    os.remove(path)
                except OSError:
                    pass


def _default_state():
    return {
        "version": 3,
        "current": None,
        "accounts": {},
        "events": [],
        "config": dict(DEFAULT_CONFIG),
        "connected": False,
        "status_state": "offline",
        "consecutive_errors": 0,
        "last_error": "",
        "last_poll": 0,
    }


def _normalize_account(acct):
    acct.pop("weekly", None)
    acct.pop("weekly_auto", None)
    acct.setdefault("families", {})
    acct.setdefault("alias", "")
    acct["pinned"] = bool(acct.get("pinned", False))
    av = acct.get("avatar") or ""
    if av and (len(av) > MAX_AVATAR_LEN or not AVATAR_RE.match(av)):
        av = ""
    acct["avatar"] = av
    acct.setdefault("tier_id", "")
    if not isinstance(acct.get("history"), list):
        acct["history"] = []
    if not isinstance(acct.get("weekly_info_by_pool"), dict):
        acct["weekly_info_by_pool"] = {}
    if not isinstance(acct.get("manual_exhausted_pools"), dict):
        acct["manual_exhausted_pools"] = {}
    acct["weekly_info_by_pool"].pop("claude", None)
    acct["manual_exhausted_pools"].pop("claude", None)
    if not isinstance(acct.get("low_announced"), dict):
        acct["low_announced"] = {}

    # 兼容迁移：旧版 manual_exhausted / weekly_info 同步到 pools 结构
    me = acct.get("manual_exhausted")
    if isinstance(me, dict) and me.get("reset") and "gemini" not in acct["manual_exhausted_pools"]:
        acct["manual_exhausted_pools"]["gemini"] = dict(me)
    elif "gemini" in acct["manual_exhausted_pools"] and not me:
        acct["manual_exhausted"] = dict(acct["manual_exhausted_pools"]["gemini"])

    wi = acct.get("weekly_info")
    if isinstance(wi, dict) and wi.get("reset") and "gemini" not in acct["weekly_info_by_pool"]:
        acct["weekly_info_by_pool"]["gemini"] = dict(wi)
    elif "gemini" in acct["weekly_info_by_pool"] and not wi:
        acct["weekly_info"] = dict(acct["weekly_info_by_pool"]["gemini"])

    for key in list(acct["families"].keys()):
        f = acct["families"][key]
        if not isinstance(f, dict) or not is_gemini_label(f.get("label") or key):
            acct["families"].pop(key, None)
            continue
        f["pool"] = "gemini"
        f.setdefault("tags", [])
        f.setdefault("thinking_levels", [])


def load_state():
    path = os.path.join(get_data_dir(), "state.json")
    try:
        with open(path, "r", encoding="utf-8") as f:
            st = json.load(f)
    except Exception:
        st = _default_state()
    if not isinstance(st, dict):
        st = _default_state()
    base = _default_state()
    for k, v in base.items():
        st.setdefault(k, v)
    if not isinstance(st.get("config"), dict):
        st["config"] = dict(DEFAULT_CONFIG)
    for k, v in DEFAULT_CONFIG.items():
        st["config"].setdefault(k, v)
    if not isinstance(st.get("accounts"), dict):
        st["accounts"] = {}
    if not isinstance(st.get("events"), list):
        st["events"] = []

    if st.get("version", 1) < 2 and st["config"].get("poll_interval") == 30:
        st["config"]["poll_interval"] = 10
    st["version"] = 3
    if st.get("status_state") not in ("connected", "switching", "offline"):
        st["status_state"] = "connected" if st.get("connected") else "offline"

    for acct in st["accounts"].values():
        if isinstance(acct, dict):
            _normalize_account(acct)
    return st


def save_state(st):
    path = os.path.join(get_data_dir(), "state.json")
    tmp = f"{path}.{os.getpid()}.{threading.get_ident()}.tmp"
    try:
        with open(tmp, "w", encoding="utf-8") as f:
            json.dump(st, f, ensure_ascii=False, indent=1)
        last_err = None
        for _ in range(6):
            try:
                os.replace(tmp, path)
                return
            except PermissionError as e:
                last_err = e
                time.sleep(0.025)
        if last_err:
            raise last_err
    finally:
        if os.path.exists(tmp):
            try:
                os.remove(tmp)
            except OSError:
                pass


def update_config(**kw):
    with state_lock():
        st = load_state()
        for k, v in kw.items():
            if v is None or k not in DEFAULT_CONFIG:
                continue
            if k == "poll_interval":
                v = max(5, min(600, int(v)))
            elif k == "low_threshold":
                v = round(max(0.05, min(0.50, float(v))), 3)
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


def is_gemini_label(label):
    return bool(re.match(r"(?i)^(gemini|orchestrator)", str(label or "").strip()))


def classify_pool(label):
    s = str(label or "").strip()
    if is_gemini_label(s):
        return "gemini"
    if re.match(r"(?i)^(claude|gpt|openai)", s):
        return "claude"
    return "other"


def _pool_display_name(pool):
    return "Gemini" if pool == "gemini" else "其他"


def remove_account(email):
    with state_lock():
        st = load_state()
        removed = st["accounts"].pop(email, None) is not None
        save_state(st)
        return removed


def set_account_meta(email, alias=None, pinned=None):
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


def mark_exhausted(email=None, hours=5.0, pool="gemini"):
    """手动标记指定账号（默认当前账号）指定模型池的 5h 额度已用完。"""
    pool = str(pool or "gemini").lower()
    if pool not in VALID_POOLS:
        raise RuntimeError(f"不支持的模型池：{pool}")
    with state_lock():
        st = load_state()
        email = email or st.get("current")
        if not email or email not in st["accounts"]:
            raise RuntimeError("找不到该账号记录，请先记录账号")
        acct = st["accounts"][email]
        now = time.time()
        fams = acct.setdefault("families", {})
        pool_keys = [k for k, f in fams.items() if classify_pool(f.get("label") or k) == pool]

        # 仅沿用真实的 5h 未来刷新时刻（避免把剩余 <6.5h 的周刷新误当 5h）
        future_resets = []
        for k in pool_keys:
            f = fams[k]
            r = float(f.get("reset") or 0)
            if f.get("window") != "weekly" and r and 0 < (r - now) <= WEEKLY_DETECT_THRESHOLD_SEC:
                future_resets.append(r)
        target_reset = min(future_resets) if future_resets else (now + float(hours) * 3600)

        if not pool_keys:
            default_label = "Gemini" if pool == "gemini" else "Claude"
            fams[default_label] = {
                "label": default_label,
                "pool": pool,
                "models": [default_label],
                "tags": [],
                "thinking_levels": [],
                "fraction": 0.0,
                "reset": target_reset,
                "window": "5h",
                "announced": None,
                "updated": now,
                "api_fraction": 1.0,
                "api_reset": 0.0,
                "api_window": "5h",
            }
        else:
            for k in pool_keys:
                f = fams[k]
                f["pool"] = pool
                if "api_fraction" not in f:
                    f["api_fraction"] = f.get("fraction", 0.0)
                if "api_reset" not in f:
                    f["api_reset"] = f.get("reset", 0.0)
                if "api_window" not in f:
                    f["api_window"] = f.get("window", "5h")
                f["fraction"] = 0.0
                f["reset"] = target_reset
                f["window"] = "5h"
                f["announced"] = None
                f["updated"] = now

        entry = {"ts": now, "reset": target_reset}
        acct.setdefault("manual_exhausted_pools", {})[pool] = entry
        if pool == "gemini":
            acct["manual_exhausted"] = dict(entry)
        _add_event(
            st,
            now,
            "exhaust",
            email,
            f"已手动标记 {email} {_pool_display_name(pool)} 5h 已用完（预计 {_fmt_time(target_reset)} 刷新）",
        )
        save_state(st)
        return st


def clear_manual_exhausted(email=None, pool="gemini"):
    """取消指定账号（默认当前账号）指定模型池的手动用完标记，恢复记录的接口原始额度。"""
    pool = str(pool or "gemini").lower()
    if pool not in VALID_POOLS:
        raise RuntimeError(f"不支持的模型池：{pool}")
    with state_lock():
        st = load_state()
        email = email or st.get("current")
        acct = st["accounts"].get(email or "")
        if not acct:
            return st, False
        pools_map = acct.get("manual_exhausted_pools") or {}
        had_legacy = (pool == "gemini" and bool(acct.get("manual_exhausted")))
        if pool not in pools_map and not had_legacy:
            return st, False

        now = time.time()
        pools_map.pop(pool, None)
        if pool == "gemini":
            acct.pop("manual_exhausted", None)

        fams = acct.get("families", {})
        for k in list(fams.keys()):
            f = fams[k]
            if classify_pool(f.get("label") or k) != pool:
                continue
            if "api_fraction" in f:
                f["fraction"] = f.pop("api_fraction")
            if "api_reset" in f:
                f["reset"] = f.pop("api_reset")
            if "api_window" in f:
                f["window"] = f.pop("api_window")
            f["updated"] = now

        _add_event(st, now, "start", email, f"已取消 {email} {_pool_display_name(pool)} 的手动用完标记")
        save_state(st)
        return st, True


def mark_weekly_exhausted(email=None, days=0, hours=0):
    """手动标注指定账号（默认当前账号）的一周额度已用完，并设置距离下一次刷新的天数与小时数。"""
    with state_lock():
        st = load_state()
        email = email or st.get("current")
        if not email or email not in st["accounts"]:
            raise RuntimeError("找不到该账号记录，请先记录账号")
        try:
            d_in = int(days or 0)
            h_in = float(hours or 0)
        except (TypeError, ValueError) as e:
            raise RuntimeError("刷新倒计时格式无效") from e
        if d_in < 0 or h_in < 0:
            raise RuntimeError("刷新倒计时不能为负数")
        total_sec = d_in * 86400 + int(round(h_in * 3600))
        if total_sec <= 0:
            raise RuntimeError("请输入大于 0 的刷新倒计时（day / h）")
        if total_sec > 31 * 86400:
            raise RuntimeError("刷新倒计时不能超过 31 天")

        acct = st["accounts"][email]
        now = time.time()
        target_reset = now + total_sec
        acct["weekly_exhausted"] = {"ts": now, "reset": target_reset}

        dur = _fmt_dh(total_sec, include_minutes=(total_sec % 3600) != 0)
        _add_event(
            st,
            now,
            "weekly_exhaust",
            email,
            f"已标注 {email} 周额度已用完（距刷新 {dur}，预计 {_fmt_dt(target_reset)}）",
        )
        save_state(st)
        return st


def clear_weekly_exhausted(email=None):
    """取消指定账号（默认当前账号）的一周额度已用完标注。"""
    with state_lock():
        st = load_state()
        email = email or st.get("current")
        acct = st["accounts"].get(email or "")
        if not acct or not acct.get("weekly_exhausted"):
            return st, False
        now = time.time()
        acct.pop("weekly_exhausted", None)
        _add_event(st, now, "start", email, f"已取消 {email} 的周额度用完标注")
        save_state(st)
        return st, True


# ---------------------------------------------------------------- 读取额度
def _norm_addr(addr):
    if not addr:
        return ""
    return re.sub(r"^localhost(?=:)", "127.0.0.1", str(addr).strip(), flags=re.I)


def _pid_alive(pid):
    try:
        pid = int(pid)
        if pid <= 0:
            return False
    except Exception:
        return False
    if os.name == "nt":
        try:
            import ctypes
            k32 = ctypes.windll.kernel32
            h = k32.OpenProcess(0x1000, False, pid)
            if not h:
                return ctypes.GetLastError() == 5
            code = ctypes.c_ulong()
            ok = k32.GetExitCodeProcess(h, ctypes.byref(code))
            k32.CloseHandle(h)
            return bool(ok and code.value == 259)
        except Exception:
            return True
    try:
        os.kill(pid, 0)
        return True
    except OSError:
        return False


def _daemon_endpoints():
    home = os.path.expanduser("~")
    files = []
    for sub in ("antigravity", "antigravity-ide"):
        d = os.path.join(home, ".gemini", sub, "daemon")
        if not os.path.isdir(d):
            continue
        try:
            for name in os.listdir(d):
                if name.endswith(".json"):
                    fp = os.path.join(d, name)
                    try:
                        files.append((os.path.getmtime(fp), fp))
                    except OSError:
                        pass
        except OSError:
            pass
    files.sort(reverse=True)
    found = []
    for _, fp in files[:24]:
        try:
            with open(fp, "r", encoding="utf-8") as f:
                info = json.load(f)
            port = info.get("httpPort")
            csrf = info.get("csrfToken")
            if port and csrf and _pid_alive(info.get("pid")):
                found.append((f"127.0.0.1:{port}", csrf, True))
        except Exception:
            continue
    return found


def _endpoints():
    """候选 LS 端点（优先 127.0.0.1 避免 Windows localhost IPv6 2s 延迟）：已验证缓存 -> 新 hint -> 环境变量 -> 存活 daemon。"""
    out = []
    seen = set()

    def add(addr, csrf, persist):
        na = _norm_addr(addr)
        if na and csrf and (na, csrf) not in seen:
            seen.add((na, csrf))
            out.append((na, csrf, persist))

    if _ACTIVE_EP:
        add(_ACTIVE_EP[0], _ACTIVE_EP[1], False)

    env_addr = _norm_addr(os.environ.get("ANTIGRAVITY_LS_ADDRESS"))
    env_csrf = os.environ.get("ANTIGRAVITY_CSRF_TOKEN") or ""
    hint = None
    try:
        with open(os.path.join(get_data_dir(), "ls_endpoint.json"), "r", encoding="utf-8") as f:
            h = json.load(f)
        ha = _norm_addr(h.get("addr"))
        hc = h.get("csrf") or ""
        if ha and hc:
            hint = (ha, hc, float(h.get("ts") or 0))
    except Exception:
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


def _save_hint(addr, csrf):
    try:
        with open(os.path.join(get_data_dir(), "ls_endpoint.json"), "w", encoding="utf-8") as f:
            json.dump({"addr": _norm_addr(addr), "csrf": csrf, "ts": time.time()}, f)
    except Exception:
        pass


def fetch_user_status(timeout=2.0, force_refresh=True):
    global _ACTIVE_EP
    eps = _endpoints()
    if not eps:
        raise RuntimeError("未找到 Antigravity Language Server 地址（缺少 ANTIGRAVITY_LS_ADDRESS / CSRF 环境变量）")
    last = None
    saw_logged_out = False
    for addr, csrf, persist in eps:
        req = urllib.request.Request(
            f"http://{addr}/exa.language_server_pb.LanguageServerService/GetUserStatus",
            data=b"{}",
            headers={"Content-Type": "application/json", "x-codeium-csrf-token": csrf},
        )
        try:
            with urllib.request.urlopen(req, timeout=timeout) as r:
                data = json.load(r)
            email = ((data or {}).get("userStatus") or {}).get("email") or ""
            if email:
                _ACTIVE_EP = (addr, csrf)
                if persist:
                    _save_hint(addr, csrf)
                summary_bodies = [b'{"forceRefresh": true}', b"{}"] if force_refresh else [b"{}"]
                summary_timeout = max(float(timeout), 3.5) if force_refresh else float(timeout)
                for sbody in summary_bodies:
                    try:
                        sreq = urllib.request.Request(
                            f"http://{addr}/exa.language_server_pb.LanguageServerService/RetrieveUserQuotaSummary",
                            data=sbody,
                            headers={"Content-Type": "application/json", "x-codeium-csrf-token": csrf},
                        )
                        with urllib.request.urlopen(sreq, timeout=summary_timeout) as sr:
                            data["_quotaSummary"] = json.load(sr)
                        break
                    except Exception:
                        continue
                return data
            # 该端点已断登或属于闲置实例：清除缓存并继续探测其余候选端点
            saw_logged_out = True
            if _ACTIVE_EP == (addr, csrf):
                _ACTIVE_EP = None
        except Exception as e:  # noqa: BLE001
            if _ACTIVE_EP == (addr, csrf):
                _ACTIVE_EP = None
            last = e
    if saw_logged_out:
        raise LoggedOutError("当前未登录 Antigravity 账号")
    raise RuntimeError(f"读取额度失败：{last}")


def _iso_to_epoch(s):
    try:
        return datetime.fromisoformat(str(s).replace("Z", "+00:00")).astimezone(timezone.utc).timestamp()
    except Exception:
        return 0.0


def _clean_avatar(url):
    s = str(url or "").strip()
    if s and len(s) <= MAX_AVATAR_LEN and AVATAR_RE.match(s):
        return s
    return ""


def _is_sticky_weekly(pool, key, reset, now, prev_acct):
    if not reset or not prev_acct or reset <= now:
        return False
    prev_f = (prev_acct.get("families") or {}).get(key) or {}
    if prev_f.get("window") == "weekly":
        prev_r = float(prev_f.get("api_reset", prev_f.get("reset") or 0))
        if prev_r > now and abs(reset - prev_r) <= 180:
            return True
    wi = (prev_acct.get("weekly_info_by_pool") or {}).get(pool)
    if not wi and pool == "gemini":
        wi = prev_acct.get("weekly_info")
    if wi:
        wi_r = float(wi.get("reset") or 0)
        if wi_r > now and abs(reset - wi_r) <= 180:
            return True
    return False


def parse_status(d, prev_acct=None):
    u = (d or {}).get("userStatus") or {}
    email = u.get("email") or ""
    if not email:
        raise LoggedOutError("当前未登录 Antigravity 账号")
    plan = (u.get("planStatus") or {})
    info = plan.get("planInfo") or {}
    tier = u.get("userTier") or {}
    fams = {}
    now = time.time()
    for m in (u.get("cascadeModelConfigData") or {}).get("clientModelConfigs") or []:
        q = m.get("quotaInfo")
        if not q:
            continue
        label = m.get("label") or m.get("modelId") or "?"
        if not is_gemini_label(label):
            continue
        m_level = LEVEL_RE.search(label)
        thinking = m_level.group(1).title() if m_level else ""
        key = LEVEL_RE.sub("", label).strip() or label
        pool = classify_pool(key)
        frac = float(q.get("remainingFraction") or 0.0)
        reset = _iso_to_epoch(q.get("resetTime")) if q.get("resetTime") else 0.0
        tag = str(m.get("tagTitle") or "").strip()

        if reset and (reset - now) > WEEKLY_DETECT_THRESHOLD_SEC:
            win = "weekly"
        elif _is_sticky_weekly(pool, key, reset, now, prev_acct):
            win = "weekly"
        else:
            win = "5h"

        f = fams.get(key)
        if f is None:
            fams[key] = {
                "label": key,
                "pool": pool,
                "models": [label],
                "tags": [tag] if tag else [],
                "thinking_levels": [thinking] if thinking else [],
                "fraction": frac,
                "reset": reset,
                "window": win,
            }
        else:
            f["models"].append(label)
            if tag and tag not in f["tags"]:
                f["tags"].append(tag)
            if thinking and thinking not in f["thinking_levels"]:
                f["thinking_levels"].append(thinking)
            if frac < f["fraction"]:
                f["fraction"] = frac
                if win == "weekly":
                    f["window"] = "weekly"
            if reset and (not f["reset"] or reset < f["reset"]):
                f["reset"] = reset
                f["window"] = win
            elif reset and f["reset"] == reset and win == "weekly":
                f["window"] = "weekly"

    # 优先采用 RetrieveUserQuotaSummary 返回的实时 5h 与周限桶（与 Antigravity 设置页 Models & Usage 保持 1:1 一致）
    summary_5h = None
    summary_wk = None
    for grp in ((d or {}).get("_quotaSummary") or {}).get("response", {}).get("groups") or []:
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

    if summary_wk and summary_wk["reset"] > now and (
        summary_wk["fraction"] <= 0.001 or (summary_wk["fraction"] <= WEEKLY_LIMIT_THRESHOLD and not summary_5h)
    ):
        for f in fams.values():
            f["fraction"] = 0.0
            f["reset"] = summary_wk["reset"]
            f["window"] = "weekly"
    elif summary_5h:
        for f in fams.values():
            f["fraction"] = summary_5h["fraction"]
            if summary_5h["reset"]:
                f["reset"] = summary_5h["reset"]
            f["window"] = "5h"

    credits = {
        "prompt": plan.get("availablePromptCredits"),
        "prompt_max": info.get("monthlyPromptCredits"),
        "flow": plan.get("availableFlowCredits"),
        "flow_max": info.get("monthlyFlowCredits"),
    }
    return {
        "email": email,
        "name": u.get("name") or "",
        "plan": tier.get("name") or info.get("planName") or "",
        "tier_id": tier.get("id") or "",
        "avatar": _clean_avatar(u.get("profilePictureUrl")),
        "credits": credits,
        "gemini_weekly": summary_wk,
        "families": fams,
    }


# ---------------------------------------------------------------- 事件与告警
def _add_event(st, now, etype, email, text):
    st["events"].append({"ts": now, "type": etype, "email": email, "text": text})
    del st["events"][:-MAX_EVENTS]


def _brief(parsed):
    fams = [f for f in parsed["families"].values() if is_gemini_label(f.get("label"))]
    if not fams:
        return "暂无 Gemini 额度数据"
    frac = min(float(f["fraction"]) for f in fams)
    return f"Gemini 剩余 {frac * 100:.0f}%"


def _fmt_time(ts):
    return datetime.fromtimestamp(ts).strftime("%H:%M")


def _fmt_dt(ts):
    return datetime.fromtimestamp(ts).strftime("%m/%d %H:%M")


def _fmt_dh(sec, include_minutes=False):
    sec = max(0, int(sec))
    d = sec // 86400
    h = (sec % 86400) // 3600
    m = (sec % 3600) // 60
    if d > 0 or h > 0:
        if include_minutes and m > 0:
            return f"{d}d {h}h {m}m"
        return f"{d}d {h}h"
    return f"0d 0h {m}m" if m > 0 else "<1m"


def _short(names, n=3):
    names = list(names)
    return "、".join(names[:n]) + (f" 等{len(names)}项" if len(names) > n else "")


def _check_due(st, now, toasts):
    """所有账号：到点（resetTime 已过）且此前有消耗 → 记为"已刷新"，只播报一次。"""
    for email, acct in st["accounts"].items():
        due = []
        for key, fam in acct.get("families", {}).items():
            reset = fam.get("reset") or 0
            if reset and reset <= now and fam.get("announced") != reset:
                fam["announced"] = reset
                if fam.get("fraction", 1) < FULL_THRESHOLD:
                    due.append((key, reset))
        if due:
            late = now - max(r for _, r in due) > 90
            names = _short(k for k, _ in due)
            when = f"（{_fmt_time(max(r for _, r in due))} 已刷新）" if late else ""
            text = f"{email} 的额度已刷新：{names}{when}"
            _add_event(st, now, "reset", email, text)
            toasts.append(("额度已刷新", text, "info", "reset"))

        pools_map = acct.setdefault("manual_exhausted_pools", {})
        for pool_name in list(pools_map.keys()):
            me = pools_map[pool_name]
            if me and now >= float(me.get("reset") or 0):
                pools_map.pop(pool_name, None)
                if pool_name == "gemini":
                    acct.pop("manual_exhausted", None)
                for k, f in acct.get("families", {}).items():
                    if classify_pool(f.get("label") or k) == pool_name:
                        f.pop("api_fraction", None)
                        f.pop("api_reset", None)
                        f.pop("api_window", None)
        me_legacy = acct.get("manual_exhausted")
        if me_legacy and now >= float(me_legacy.get("reset") or 0):
            acct.pop("manual_exhausted", None)

        we = acct.get("weekly_exhausted")
        we_fired = False
        if we and now >= float(we.get("reset") or 0):
            w_reset = float(we.get("reset") or 0)
            acct.pop("weekly_exhausted", None)
            late = now - w_reset > 90
            when = f"（{_fmt_dt(w_reset)} 已刷新）" if late else ""
            text = f"{email} 的周额度已刷新{when}"
            _add_event(st, now, "reset", email, text)
            toasts.append(("周额度已刷新", text, "info", "reset"))
            we_fired = True

        wi_map = acct.setdefault("weekly_info_by_pool", {})
        for pool_name in list(wi_map.keys()):
            wi = wi_map[pool_name]
            if wi and now >= float(wi.get("reset") or 0):
                wi_reset = float(wi.get("reset") or 0)
                wi_map.pop(pool_name, None)
                if pool_name == "gemini":
                    acct.pop("weekly_info", None)
                already_due = we_fired or any(abs(r - wi_reset) < 5 for _, r in due)
                if not already_due and float(wi.get("fraction", 1.0)) < FULL_THRESHOLD:
                    late = now - wi_reset > 90
                    when = f"（{_fmt_dt(wi_reset)} 已刷新）" if late else ""
                    label = "周额度" if pool_name == "gemini" else f"{_pool_display_name(pool_name)} 周额度"
                    text = f"{email} 的{label}已刷新{when}"
                    _add_event(st, now, "reset", email, text)
                    toasts.append(("周额度已刷新", text, "info", "reset"))


def _raw_pool_summary(families, pool_name):
    fams = [f for k, f in families.items() if classify_pool(f.get("label") or k) == pool_name]
    if not fams:
        return None
    frac = min(float(f.get("api_fraction", f.get("fraction", 0.0))) for f in fams)
    resets = [float(f.get("api_reset", f.get("reset", 0.0))) for f in fams if f.get("api_reset", f.get("reset"))]
    reset = min(resets) if resets else 0.0
    win = "weekly" if any((f.get("api_window") or f.get("window")) == "weekly" for f in fams) else "5h"
    return (frac, reset, win)


def _record_history(acct, now):
    g = _raw_pool_summary(acct.get("families", {}), "gemini")
    if not g:
        return
    hist = acct.setdefault("history", [])
    sample = {"ts": int(now), "g": round(g[0], 4), "gr": int(g[1]), "gw": g[2]}

    should_append = True
    if hist:
        last = hist[-1]
        g_changed = (
            "g" not in last
            or abs(g[0] - float(last.get("g", 1))) >= 0.005
            or int(g[1]) != int(last.get("gr", 0))
            or g[2] != last.get("gw")
        )
        elapsed = now - float(last.get("ts", 0))
        should_append = g_changed or elapsed >= 1800

    if should_append:
        hist.append(sample)
        cutoff = int(now - HISTORY_RETENTION_SEC)
        if len(hist) > MAX_HISTORY_POINTS or (hist and hist[0].get("ts", 0) < cutoff):
            hist[:] = [pt for pt in hist if pt.get("ts", 0) >= cutoff][-MAX_HISTORY_POINTS:]


def _best_backup_email(st, exclude_email, now):
    best_score = -1.0
    best_email = None
    for e, a in st["accounts"].items():
        if e == exclude_email:
            continue
        we = a.get("weekly_exhausted")
        if we and float(we.get("reset") or 0) > now:
            continue
        p = _effective_pool(a, "gemini", now)
        if not p or p["is_weekly_out"] or p["manual_exhausted"]:
            continue
        if p["window"] == "weekly" and not p["is_refreshed"]:
            continue
        score = p["fraction"] + (0.05 if p["is_refreshed"] else 0.0)
        if score > best_score and p["fraction"] > 0.15:
            best_score = score
            best_email = (e, p["fraction"])
    return best_email


def _apply_record(st, parsed, now, toasts):
    email = parsed["email"]
    acct = st["accounts"].get(email)
    new_acct = acct is None
    if new_acct:
        acct = {"email": email, "first_seen": now, "families": {}}
        _normalize_account(acct)
        st["accounts"][email] = acct

    prev_email = st.get("current")
    if prev_email != email:
        if prev_email:
            text = f"账号已切换：{prev_email} → {email}"
            _add_event(st, now, "switch", email, text)
            toasts.append(("账号已切换，已抓取额度", f"{email}\n{_brief(parsed)}", "info", "switch"))
        else:
            _add_event(st, now, "start", email, f"开始记录账号 {email}")
        st["current"] = email
    elif new_acct:
        _add_event(st, now, "start", email, f"开始记录账号 {email}")

    pools_map = acct.setdefault("manual_exhausted_pools", {})
    if parsed.get("gemini_weekly"):
        pools_map.clear()
        acct.pop("manual_exhausted", None)
        acct.pop("weekly_exhausted", None)
    recovered_pools = set()
    for pool_name in VALID_POOLS:
        me = pools_map.get(pool_name)
        if not me:
            continue
        recovered = False
        for key, nf in parsed["families"].items():
            if classify_pool(nf.get("label") or key) != pool_name:
                continue
            pf = acct["families"].get(key) or {}
            prev_api = float(pf.get("api_fraction", pf.get("fraction", 1.0)))
            if (nf["fraction"] > prev_api + 0.15 and nf["fraction"] >= 0.95) or now >= float(me.get("reset") or 0):
                recovered = True
                break
        if recovered:
            pools_map.pop(pool_name, None)
            if pool_name == "gemini":
                acct.pop("manual_exhausted", None)
            recovered_pools.add(pool_name)

    for key, nf in parsed["families"].items():
        nf["api_fraction"] = nf["fraction"]
        nf["api_reset"] = nf["reset"]
        nf["api_window"] = nf.get("window", "5h")

    # 额度提前恢复（resetTime 未到但剩余明显回升）
    early = []
    for key, nf in parsed["families"].items():
        pf = acct["families"].get(key)
        pool_name = classify_pool(nf.get("label") or key)
        active_me = bool(pools_map.get(pool_name))
        if pf and not active_me:
            prev_cmp = (
                float(pf.get("api_fraction", pf.get("fraction", 0)))
                if pool_name in recovered_pools
                else float(pf.get("fraction", 0))
            )
            if nf["fraction"] > prev_cmp + 0.05 and prev_cmp < FULL_THRESHOLD:
                if pf.get("announced") != pf.get("reset"):
                    early.append(key)
        nf["announced"] = (pf or {}).get("announced")
        if pf and key in early:
            nf["announced"] = pf.get("reset")
    if early:
        text = f"{email} 的额度已恢复：{_short(early)}"
        _add_event(st, now, "reset", email, text)
        toasts.append(("额度已刷新", text, "info", "reset"))

    # 保持手动用完覆盖：沿用更早的未来 5h reset（或保留手动 5h reset）
    for pool_name, me in list(pools_map.items()):
        m_reset = float(me.get("reset") or 0)
        api_resets = [
            float(nf["reset"])
            for key, nf in parsed["families"].items()
            if classify_pool(nf.get("label") or key) == pool_name
            and nf.get("window") != "weekly"
            and nf.get("reset")
            and 0 < float(nf["reset"]) - now <= WEEKLY_DETECT_THRESHOLD_SEC
            and nf.get("fraction", 1.0) < FULL_THRESHOLD
        ]
        eff_reset = min(api_resets) if api_resets else m_reset
        me["reset"] = eff_reset
        if pool_name == "gemini":
            acct["manual_exhausted"] = dict(me)
        for key, nf in parsed["families"].items():
            if classify_pool(nf.get("label") or key) == pool_name:
                pf = acct["families"].get(key) or {}
                nf["fraction"] = 0.0
                nf["reset"] = eff_reset
                nf["window"] = "5h"
                if pf.get("reset") != eff_reset:
                    nf["announced"] = None

    acct["name"] = parsed["name"]
    acct["plan"] = parsed["plan"]
    acct["tier_id"] = parsed.get("tier_id", "")
    if parsed.get("avatar"):
        acct["avatar"] = parsed["avatar"]
    acct["credits"] = parsed["credits"]
    acct["families"] = parsed["families"]
    acct["last_seen"] = now
    for fam in acct["families"].values():
        fam["updated"] = now

    wi_map = acct.setdefault("weekly_info_by_pool", {})
    gw = parsed.get("gemini_weekly")
    if gw and (gw.get("reset") or 0) > now:
        info_obj = {
            "fraction": float(gw.get("fraction", 0.0)),
            "reset": float(gw.get("reset", 0.0)),
            "updated": now,
        }
        wi_map["gemini"] = info_obj
        acct["weekly_info"] = dict(info_obj)
    else:
        for pool_name in VALID_POOLS:
            wk_fams = [
                nf
                for key, nf in parsed["families"].items()
                if classify_pool(nf.get("label") or key) == pool_name
                and nf.get("window") == "weekly"
                and float(nf.get("reset") or 0) > now
            ]
            if wk_fams:
                info_obj = {
                    "fraction": min(float(nf.get("api_fraction", nf.get("fraction", 0))) for nf in wk_fams),
                    "reset": min(float(nf.get("api_reset", nf.get("reset", 0))) for nf in wk_fams),
                    "updated": now,
                }
                wi_map[pool_name] = info_obj
                if pool_name == "gemini":
                    acct["weekly_info"] = dict(info_obj)

    _record_history(acct, now)

    # 低额度预警（当前登录账号 Gemini 池跌破 low_threshold 且此前未播报过当前周期）
    cfg = st["config"]
    low_thresh = float(cfg.get("low_threshold", 0.15))
    we = acct.get("weekly_exhausted")
    is_we = bool(we and float(we.get("reset") or 0) > now)
    if cfg.get("notify_on_low", True) and not pools_map.get("gemini") and not is_we:
        gem = _raw_pool_summary(acct["families"], "gemini")
        if gem and gem[1] > now and 0.001 < gem[0] <= low_thresh:
            la = acct.setdefault("low_announced", {})
            if la.get("gemini") != int(gem[1]):
                la["gemini"] = int(gem[1])
                backup = _best_backup_email(st, email, now)
                hint = f"，可切至 {backup[0]}（余 {backup[1]*100:.0f}%）" if backup else ""
                text = f"{email} Gemini 剩余 {gem[0]*100:.0f}%（预计 {_fmt_time(gem[1])} 刷新{hint}）"
                _add_event(st, now, "low_warn", email, text)
                toasts.append(("低额度预警", text, "warn", "low"))


def tick(do_notify=False, force_refresh=True):
    """读一次当前账号额度 + 检查所有账号到点刷新（网络请求不占用状态锁）。返回最新 state。"""
    toasts = []
    parsed = None
    fetch_err = None

    # 先读取上次缓存的账号信息，供粘性周限识别（无需持锁）
    prev_st = load_state()
    prev_current = prev_st.get("accounts", {}).get(prev_st.get("current") or "")
    try:
        raw = fetch_user_status(force_refresh=force_refresh)
        raw_email = ((raw or {}).get("userStatus") or {}).get("email") or ""
        prev_for_email = prev_st.get("accounts", {}).get(raw_email) or prev_current
        parsed = parse_status(raw, prev_acct=prev_for_email)
    except Exception as e:  # noqa: BLE001
        fetch_err = e

    with state_lock():
        st = load_state()
        now = time.time()
        _check_due(st, now, toasts)
        if parsed is not None:
            _apply_record(st, parsed, now, toasts)
            st["connected"] = True
            st["status_state"] = "connected"
            st["consecutive_errors"] = 0
            st["last_error"] = ""
        else:
            st["connected"] = False
            errs = int(st.get("consecutive_errors") or 0) + 1
            st["consecutive_errors"] = errs
            if isinstance(fetch_err, LoggedOutError) and errs <= 2:
                st["status_state"] = "switching"
            else:
                st["status_state"] = "offline"
            msg = str(fetch_err)[:200]
            if msg != st.get("last_error"):
                log_msg(f"fetch error: {msg}")
            st["last_error"] = msg
        st["last_poll"] = now
        save_state(st)

    if do_notify:
        cfg = st["config"]
        for title, text, level, kind in toasts:
            if kind == "reset" and not cfg.get("notify_on_reset"):
                continue
            if kind == "switch" and not cfg.get("notify_on_switch"):
                continue
            if kind == "low" and not cfg.get("notify_on_low", True):
                continue
            notify.send_toast_async(title, text, sound=cfg.get("notify_sound", True), level=level)
    return st


def next_due(st, now=None):
    """最近一个未播报的刷新时刻（用于精确唤醒）。"""
    now = now or time.time()
    best = None
    for acct in st["accounts"].values():
        for fam in acct.get("families", {}).values():
            r = fam.get("reset") or 0
            if r and fam.get("announced") != r and fam.get("fraction", 1) < FULL_THRESHOLD:
                if best is None or r < best:
                    best = r
        we = acct.get("weekly_exhausted")
        if we:
            wr = float(we.get("reset") or 0)
            if wr and (best is None or wr < best):
                best = wr
        for wi in (acct.get("weekly_info_by_pool") or {}).values():
            wr = float(wi.get("reset") or 0)
            if wr and float(wi.get("fraction", 1.0)) < FULL_THRESHOLD and (best is None or wr < best):
                best = wr
    return best


# ---------------------------------------------------------------- 分析与快照
def _compute_burn(acct, pool_name, eff_pool, now):
    if not eff_pool:
        return None
    reset = eff_pool["reset"]
    win = eff_pool["window"]
    frac = eff_pool["fraction"]
    win_sec = 7 * 86400 if win == "weekly" else SHORT_WINDOW_SEC
    used_frac = max(0.0, 1.0 - frac)
    elapsed_pct = 0.0
    if reset and reset > now:
        rem = max(0.0, reset - now)
        elapsed_pct = max(0.0, min(100.0, (1.0 - rem / win_sec) * 100.0))

    val_key = "g" if pool_name == "gemini" else "c"
    rst_key = "gr" if pool_name == "gemini" else "cr"
    hist = acct.get("history") or []
    pts = [
        (float(h["ts"]), float(h[val_key]))
        for h in hist
        if val_key in h and (not reset or abs(int(h.get(rst_key) or 0) - int(reset)) <= 120)
    ]

    rate_per_hour = 0.0
    if len(pts) >= 2:
        t0, f0 = pts[0]
        t1, f1 = pts[-1]
        # 从本周期内最近一次满额/峰值起点计算，避免跨重置或空窗稀释
        for idx in range(len(pts) - 1, 0, -1):
            if pts[idx][1] > pts[idx - 1][1] + 0.15:
                t0, f0 = pts[idx]
                break
        dt_h = (t1 - t0) / 3600.0
        df = f0 - f1
        if dt_h >= 0.02 and df > 0.002:
            rate_per_hour = df / dt_h

    rem_hours = max(0.0, (reset - now) / 3600.0) if (reset and reset > now) else 0.0
    safe_rate = (frac / rem_hours) if rem_hours > 0.02 else 0.0
    eta_ms = None
    will_survive = True
    if rate_per_hour > 0.002 and frac > 0.001:
        hours_left = frac / rate_per_hour
        if reset and reset > now and hours_left < rem_hours:
            will_survive = False
        eta_ms = int((now + hours_left * 3600.0) * 1000)

    sparkline = [[int(t * 1000), round(v, 4)] for t, v in pts[-24:]]
    return {
        "used_frac": round(used_frac, 4),
        "elapsed_pct": round(elapsed_pct, 1),
        "rate_per_hour": round(rate_per_hour, 4),
        "safe_rate_per_hour": round(safe_rate, 4),
        "eta_deplete_ms": eta_ms,
        "will_survive": will_survive,
        "sample_count": len(pts),
        "sparkline": sparkline,
    }


def _effective_pool(acct, pool_name, now):
    fams = []
    names = []
    for key, f in (acct.get("families") or {}).items():
        if classify_pool(f.get("label") or key) == pool_name:
            fams.append(f)
            names.append(f.get("label") or key)
    if not fams:
        return None

    frac = None
    reset = 0.0
    updated = 0.0
    is_weekly = False
    for f in fams:
        ff = float(f.get("fraction") or 0.0)
        fr = float(f.get("reset") or 0.0)
        fu = float(f.get("updated") or 0.0)
        fw = (
            f.get("window") == "weekly"
            or (fr > 0 and fu > 0 and (fr - fu) > WEEKLY_DETECT_THRESHOLD_SEC)
        )
        if frac is None or ff < frac:
            frac = ff
            is_weekly = fw
        elif ff == frac and fw:
            is_weekly = True
        if fr and (not reset or fr < reset):
            reset = fr
        if fu > updated:
            updated = fu

    frac = 0.0 if frac is None else frac
    is_refreshed = bool(reset and reset <= now and frac < FULL_THRESHOLD)
    eff_frac = 1.0 if is_refreshed else frac
    wi_obj = (acct.get("weekly_info_by_pool") or {}).get(pool_name) or (acct.get("weekly_info") if pool_name == "gemini" else None)
    wi_locked = bool(wi_obj and float(wi_obj.get("reset") or 0) > now and float(wi_obj.get("fraction", 1.0)) <= WEEKLY_LIMIT_THRESHOLD)
    is_weekly_out = bool((is_weekly and reset > now and eff_frac <= WEEKLY_LIMIT_THRESHOLD) or wi_locked)
    manual_ex = bool((acct.get("manual_exhausted_pools") or {}).get(pool_name))
    if pool_name == "gemini" and acct.get("manual_exhausted"):
        manual_ex = True

    return {
        "key": pool_name,
        "label": _pool_display_name(pool_name),
        "fraction": round(eff_frac, 4),
        "raw_fraction": round(frac, 4),
        "reset": reset,
        "reset_ms": int(reset * 1000),
        "updated_ms": int(updated * 1000),
        "window": "weekly" if is_weekly else "5h",
        "is_refreshed": is_refreshed,
        "is_weekly_out": is_weekly_out,
        "manual_exhausted": manual_ex,
        "family_count": len(fams),
        "families": names,
    }


def _account_status(acct, gem_pool, we_active, now):
    if we_active or (gem_pool and gem_pool["is_weekly_out"]):
        return "week_locked"
    if not gem_pool:
        return "unknown"
    if gem_pool["manual_exhausted"] or (gem_pool["fraction"] <= 0.001 and gem_pool["reset"] > now):
        return "exhausted"
    if gem_pool["window"] == "weekly" and not gem_pool["is_refreshed"]:
        return "weekly_limit"
    if gem_pool["is_refreshed"] or gem_pool["fraction"] >= FULL_THRESHOLD:
        return "refreshed"
    if gem_pool["fraction"] <= 0.20:
        return "low"
    return "ready"


def _dispatch_score(acct_snap):
    """智能调度评分：越高越适合现在使用。"""
    st = acct_snap["status"]
    if st == "week_locked":
        return -1000.0
    if st == "exhausted":
        return -500.0
    gem = (acct_snap.get("pools") or {}).get("gemini")
    if not gem:
        return -900.0
    frac = float(gem["fraction"])
    if st == "weekly_limit":
        return 100.0 + frac * 100.0
    score = 500.0 + frac * 300.0
    if acct_snap.get("is_current"):
        score += 18.0
    if acct_snap.get("pinned"):
        score += 10.0
    if gem.get("is_refreshed") or frac >= FULL_THRESHOLD:
        score += 40.0
    return score


def _reason_for(acct_snap, now):
    gem = (acct_snap.get("pools") or {}).get("gemini")
    parts = []
    if gem:
        if gem["is_refreshed"] or gem["fraction"] >= FULL_THRESHOLD:
            parts.append("Gemini 100% 就绪")
        else:
            parts.append(f"Gemini 余 {gem['fraction']*100:.0f}%")
        if gem["window"] == "weekly":
            parts.append("受周限")
    if acct_snap.get("is_current"):
        parts.append("当前在线免切号")
    return " · ".join(parts) or "可用"


def get_snapshot(st=None):
    st = st or load_state()
    now = time.time()
    now_ms = int(now * 1000)
    accounts = []
    order = []

    for email, a in sorted(st["accounts"].items(), key=lambda kv: kv[1].get("first_seen", 0)):
        fams = {}
        for key, f in a.get("families", {}).items():
            if key not in order:
                order.append(key)
            updated_s = float(f.get("updated") or 0)
            reset_s = float(f.get("reset") or 0)
            fams[key] = {
                "label": f.get("label", key),
                "pool": f.get("pool") or classify_pool(f.get("label", key)),
                "models": f.get("models", []),
                "tags": f.get("tags", []),
                "thinking_levels": f.get("thinking_levels", []),
                "fraction": f.get("fraction", 0),
                "reset_ms": int(reset_s * 1000),
                "updated_ms": int(updated_s * 1000),
                "window": f.get("window") or (
                    "weekly"
                    if (reset_s and updated_s and (reset_s - updated_s) > WEEKLY_DETECT_THRESHOLD_SEC)
                    else "5h"
                ),
            }

        we = a.get("weekly_exhausted")
        we_snap = None
        if we and float(we.get("reset") or 0) > now:
            we_snap = {
                "ts_ms": int(float(we.get("ts") or 0) * 1000),
                "reset_ms": int(float(we.get("reset") or 0) * 1000),
            }

        wi_by_pool_snap = {}
        for p_name, wi in (a.get("weekly_info_by_pool") or {}).items():
            if wi and float(wi.get("reset") or 0) > now:
                wi_by_pool_snap[p_name] = {
                    "fraction": float(wi.get("fraction", 0.0)),
                    "reset_ms": int(float(wi.get("reset") or 0) * 1000),
                    "updated_ms": int(float(wi.get("updated") or 0) * 1000),
                }

        wi = a.get("weekly_info")
        wi_snap = wi_by_pool_snap.get("gemini")
        if not wi_snap and wi and float(wi.get("reset") or 0) > now:
            wi_snap = {
                "fraction": float(wi.get("fraction", 0.0)),
                "reset_ms": int(float(wi.get("reset") or 0) * 1000),
                "updated_ms": int(float(wi.get("updated") or 0) * 1000),
            }
        elif not wi_snap:
            wk_gem = [
                f
                for f in fams.values()
                if is_gemini_label(f.get("label")) and f.get("window") == "weekly" and f.get("reset_ms", 0) > now_ms
            ]
            if wk_gem:
                wi_snap = {
                    "fraction": min(float(f.get("fraction", 0.0)) for f in wk_gem),
                    "reset_ms": min(int(f.get("reset_ms", 0)) for f in wk_gem),
                    "updated_ms": max(int(f.get("updated_ms", 0)) for f in wk_gem),
                }

        pools_snap = {}
        ep = _effective_pool(a, "gemini", now)
        if ep:
            ep_out = dict(ep)
            ep_out.pop("reset", None)
            burn = _compute_burn(a, "gemini", ep, now)
            ep_out["burn"] = burn
            ep_out["sparkline"] = burn["sparkline"] if burn else []
            pools_snap["gemini"] = ep_out

        gem_raw = _effective_pool(a, "gemini", now)
        status_code = _account_status(a, gem_raw, bool(we_snap), now)
        alias = a.get("alias") or ""
        display_name = alias or email.split("@")[0]

        acct_snap = {
            "email": email,
            "alias": alias,
            "display_name": display_name,
            "pinned": bool(a.get("pinned", False)),
            "avatar": _clean_avatar(a.get("avatar")),
            "name": a.get("name", ""),
            "plan": a.get("plan", ""),
            "tier_id": a.get("tier_id", ""),
            "is_current": email == st.get("current"),
            "status": status_code,
            "manual_exhausted": bool((a.get("manual_exhausted_pools") or {}).get("gemini") or a.get("manual_exhausted")),
            "manual_exhausted_pools": {
                k: int(float(v.get("reset") or 0) * 1000)
                for k, v in (a.get("manual_exhausted_pools") or {}).items()
                if float(v.get("reset") or 0) > now
            },
            "weekly_exhausted": we_snap,
            "weekly_info": wi_snap,
            "weekly_info_by_pool": wi_by_pool_snap,
            "last_seen_ms": int((a.get("last_seen") or 0) * 1000),
            "first_seen_ms": int((a.get("first_seen") or 0) * 1000),
            "credits": a.get("credits") or {},
            "pools": pools_snap,
            "families": fams,
        }
        acct_snap["dispatch_score"] = round(_dispatch_score(acct_snap), 1)
        accounts.append(acct_snap)

    # 舰队总览聚合指标
    ready_count = sum(1 for a in accounts if a["status"] in ("ready", "refreshed"))
    week_locked_count = sum(1 for a in accounts if a["status"] == "week_locked")
    exhausted_count = sum(1 for a in accounts if a["status"] == "exhausted")
    weekly_limited_count = sum(1 for a in accounts if a["status"] == "weekly_limit")

    gem_accts = [a for a in accounts if "gemini" in a["pools"]]
    gem_cap = sum(
        0.0 if a["status"] == "week_locked" else float(a["pools"]["gemini"]["fraction"])
        for a in gem_accts
    )
    gem_max = len(gem_accts)
    gem_pct = round((gem_cap / gem_max * 100.0) if gem_max else 0.0, 1)

    # 最近一次刷新时刻（优先 5h 非周锁账号，其次周刷新）
    next_reset = None
    for a in accounts:
        if a["status"] == "week_locked":
            continue
        gp = a["pools"].get("gemini")
        if gp and gp["window"] != "weekly" and gp["reset_ms"] > now_ms and gp["raw_fraction"] < FULL_THRESHOLD:
            if not next_reset or gp["reset_ms"] < next_reset["reset_ms"]:
                next_reset = {
                    "email": a["email"],
                    "display_name": a["display_name"],
                    "pool": "gemini",
                    "reset_ms": gp["reset_ms"],
                    "is_weekly": False,
                }
    if not next_reset:
        for a in accounts:
            wr = (a.get("weekly_exhausted") or {}).get("reset_ms") or 0
            gp = a["pools"].get("gemini")
            if not wr and gp and gp["window"] == "weekly" and gp["reset_ms"] > now_ms:
                wr = gp["reset_ms"]
            if wr > now_ms and (not next_reset or wr < next_reset["reset_ms"]):
                next_reset = {
                    "email": a["email"],
                    "display_name": a["display_name"],
                    "pool": "gemini",
                    "reset_ms": wr,
                    "is_weekly": True,
                }

    ranked = sorted(accounts, key=lambda x: x["dispatch_score"], reverse=True)
    recommended = None
    if ranked and ranked[0]["status"] not in ("week_locked", "exhausted", "unknown"):
        top = ranked[0]
        recommended = {
            "email": top["email"],
            "display_name": top["display_name"],
            "fraction": top["pools"]["gemini"]["fraction"],
            "is_current": top["is_current"],
            "reason": _reason_for(top, now),
        }

    backups = [a for a in ranked if not a["is_current"] and a["status"] not in ("week_locked", "exhausted", "unknown")]
    recommended_backup = None
    if backups:
        b0 = backups[0]
        recommended_backup = {
            "email": b0["email"],
            "display_name": b0["display_name"],
            "fraction": b0["pools"]["gemini"]["fraction"],
            "reason": _reason_for(b0, now),
        }

    cur_acct = next((a for a in accounts if a["is_current"]), None)
    cur_burn = cur_acct["pools"]["gemini"]["burn"] if (cur_acct and "gemini" in cur_acct["pools"]) else None

    events = [
        {"ts_ms": int(e["ts"] * 1000), "type": e["type"], "email": e.get("email", ""), "text": e["text"]}
        for e in st["events"]
        if not re.search(r"(?i)(claude|gpt|已录入每周额度)", e.get("text", ""))
    ][-60:][::-1]

    return {
        "now_ms": now_ms,
        "connected": st.get("connected", False),
        "status_state": st.get("status_state", "connected" if st.get("connected") else "offline"),
        "consecutive_errors": int(st.get("consecutive_errors") or 0),
        "error": st.get("last_error", ""),
        "last_poll_ms": int((st.get("last_poll") or 0) * 1000),
        "current": st.get("current"),
        "family_order": order,
        "fleet": {
            "total_accounts": len(accounts),
            "ready_accounts": ready_count,
            "week_locked_accounts": week_locked_count,
            "exhausted_accounts": exhausted_count,
            "weekly_limited_accounts": weekly_limited_count,
            "gemini_capacity": round(gem_cap, 2),
            "gemini_max": gem_max,
            "gemini_pct": gem_pct,
            "next_reset": next_reset,
            "current_burn": cur_burn,
            "recommended": recommended,
            "recommended_backup": recommended_backup,
        },
        "accounts": accounts,
        "events": events,
        "config": st["config"],
    }


def summary_text(snap):
    if not snap["accounts"]:
        return "尚未记录任何账号额度。" + (f" 错误：{snap['error']}" if snap["error"] else "")
    now = snap["now_ms"]
    fleet = snap.get("fleet") or {}
    lines = [
        f"额度监控：共 {len(snap['accounts'])} 个账号（可用 {fleet.get('ready_accounts', 0)} · 周锁 {fleet.get('week_locked_accounts', 0)}），"
        f"Gemini 算力 {fleet.get('gemini_capacity', 0):.2f}/{fleet.get('gemini_max', 0)} ({fleet.get('gemini_pct', 0):.0f}%)，"
        f"当前：{snap['current'] or '未知'}"
    ]
    rec = fleet.get("recommended")
    if rec:
        lines.append(f"建议调度：{rec['display_name']}（{rec['reason']}）")
    for a in snap["accounts"]:
        parts = []
        p = (a.get("pools") or {}).get("gemini")
        if p:
            reset = p["reset_ms"]
            prefix = "周限 " if p["window"] == "weekly" else ""
            if p["is_refreshed"]:
                state = "已刷新"
            elif reset and reset <= now:
                state = "已刷新"
            elif reset and reset - now >= 24 * 3600 * 1000:
                state = f"{prefix}{_fmt_dh((reset - now) / 1000)} 后刷新"
            elif reset:
                m = int((reset - now) / 60000)
                state = f"{prefix}{m // 60}h{m % 60:02d}m 后刷新"
            else:
                state = "无刷新时间"
            parts.append(f"Gemini {p['fraction'] * 100:.0f}%（{state}）")
        we = a.get("weekly_exhausted")
        if we and we.get("reset_ms", 0) > now:
            parts.append(f"周额度已用完（距刷新 {_fmt_dh((we['reset_ms'] - now) / 1000)}）")
        else:
            wi = a.get("weekly_info")
            gem_p = (a.get("pools") or {}).get("gemini")
            has_gem_wk = bool(gem_p and gem_p["window"] == "weekly" and gem_p["reset_ms"] > now)
            if wi and wi.get("reset_ms", 0) > now and not has_gem_wk:
                wk_note = "·已达周限制" if float(wi.get("fraction", 1.0)) <= WEEKLY_LIMIT_THRESHOLD else ""
                parts.append(
                    f"周限余 {wi['fraction'] * 100:.0f}%{wk_note}（{_fmt_dh((wi['reset_ms'] - now) / 1000)} 后刷新）"
                )
        tag = f" [{a['alias']}]" if a.get("alias") else ""
        lines.append(("▶ " if a["is_current"] else "  ") + a["email"] + tag + "：" + "；".join(parts))
    return "\n".join(lines)


def run_hook():
    """Antigravity 生命周期 Hook 入口：发消息/模型调用后按需即时同步，始终输出合法 JSON。"""
    payload = {}
    try:
        raw = sys.stdin.read()
        if raw and raw.strip():
            payload = json.loads(raw)
    except Exception:
        payload = {}

    ev = str(payload.get("hookEventName") or "")
    inv_num = int(payload.get("invocationNum") or 0)
    try:
        last_poll = float(load_state().get("last_poll") or 0.0)
        elapsed = time.time() - last_poll
        # 发新消息瞬间 (PreInvocation #1)、开新会话、回合结束 (Stop) 放宽到 1.2s 去抖；中间步骤 2.5s 去抖
        min_gap = 1.2 if (ev in ("SessionStart", "Stop") or (ev == "PreInvocation" and inv_num <= 1)) else 2.5
        if elapsed >= min_gap:
            # PreInvocation 仅做本地缓存级切号检查，PostInvocation/Stop/SessionStart 触发 upstream forceRefresh 实时拉取
            tick(do_notify=False, force_refresh=(ev != "PreInvocation"))
    except Exception as e:  # noqa: BLE001
        log_msg(f"hook error ({ev or 'unknown'}): {e}")

    out = {"decision": "allow"} if ev == "Stop" else {}
    print(json.dumps(out))
    sys.stdout.flush()


if __name__ == "__main__":
    if "--hook" in sys.argv:
        run_hook()
        sys.exit(0)
    s = tick(do_notify="--notify" in sys.argv)
    print(summary_text(get_snapshot(s)))
