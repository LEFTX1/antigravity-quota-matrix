"""额度监控核心：读取 Antigravity LS（GetUserStatus + RetrieveUserQuotaSummary）→ Gemini 5h/1w 实时状态机与平滑燃速。"""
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

LEVEL_RE = re.compile(r"\s*\((low|medium|high|xhigh|minimal|max)\)\s*$", re.I)
AVATAR_RE = re.compile(r"^data:image/(?:png|jpeg|jpg|webp|gif);base64,[A-Za-z0-9+/=]+$")

FULL_THRESHOLD = 0.999
SHORT_WINDOW_SEC = 5 * 3600
WEEKLY_DETECT_THRESHOLD_SEC = int(6.5 * 3600)
WEEKLY_LIMIT_THRESHOLD = 0.05  # 周额度 <= 5% 视为已达周限制
MAX_HISTORY_POINTS = 120
HISTORY_RETENTION_SEC = 7 * 86400
MAX_AVATAR_LEN = 12000
MAX_LOG_BYTES = 100 * 1024
TRIM_LOG_BYTES = 50 * 1024

DEFAULT_CONFIG = {
    "poll_interval": 30,
    "theme_mode": "auto",   # "auto" | "dark" | "light"
    "sort_mode": "smart",   # "smart" | "quota" | "reset"
    "view_mode": "all",     # "focus" | "all"
    "privacy_mode": False,  # 防录屏脱敏
}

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
def state_lock(timeout=6.0):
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
        "version": 4,
        "current": None,
        "accounts": {},
        "config": dict(DEFAULT_CONFIG),
        "connected": False,
        "status_state": "offline",
        "consecutive_errors": 0,
        "last_error": "",
        "last_poll": 0,
    }


def _clean_avatar(url):
    s = str(url or "").strip()
    return s if (s and len(s) <= MAX_AVATAR_LEN and AVATAR_RE.match(s)) else ""


def is_gemini_label(label):
    return bool(re.match(r"(?i)^(gemini|orchestrator)", str(label or "").strip()))


def _normalize_account(acct):
    for obsolete in (
        "weekly", "weekly_auto", "weekly_exhausted", "manual_exhausted",
        "manual_exhausted_pools", "weekly_info_by_pool", "low_announced", "credits",
    ):
        acct.pop(obsolete, None)
    acct.setdefault("families", {})
    acct.setdefault("alias", "")
    acct["pinned"] = bool(acct.get("pinned", False))
    acct["avatar"] = _clean_avatar(acct.get("avatar"))
    acct.setdefault("tier_id", "")
    if not isinstance(acct.get("history"), list):
        acct["history"] = []
    wi = acct.get("weekly_info")
    if not isinstance(wi, dict) or not wi.get("reset"):
        acct.pop("weekly_info", None)
    for key in list(acct["families"].keys()):
        f = acct["families"][key]
        if not isinstance(f, dict) or not is_gemini_label(f.get("label") or key):
            acct["families"].pop(key, None)


def load_state():
    path = os.path.join(get_data_dir(), "state.json")
    try:
        with open(path, "r", encoding="utf-8") as f:
            st = json.load(f)
    except Exception:
        st = _default_state()
    if not isinstance(st, dict):
        st = _default_state()

    st.pop("events", None)
    base = _default_state()
    for k, v in base.items():
        st.setdefault(k, v)

    raw_cfg = st.get("config") if isinstance(st.get("config"), dict) else {}
    st["config"] = {k: raw_cfg.get(k, DEFAULT_CONFIG[k]) for k in DEFAULT_CONFIG}

    if not isinstance(st.get("accounts"), dict):
        st["accounts"] = {}
    st["version"] = 4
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


# ---------------------------------------------------------------- 读取额度
def _norm_addr(addr):
    if not addr:
        return ""
    return re.sub(r"^(?:localhost|\[::1\])(?=:)", "127.0.0.1", str(addr).strip(), flags=re.I)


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
            port, csrf = info.get("httpPort"), info.get("csrfToken")
            if port and csrf and _pid_alive(info.get("pid")):
                found.append((f"127.0.0.1:{port}", csrf, True))
        except Exception:
            continue
    return found


def _endpoints():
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
        ha, hc = _norm_addr(h.get("addr")), h.get("csrf") or ""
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
        raise RuntimeError("未找到 Antigravity Language Server 地址")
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
                summary_timeout = max(float(timeout), 3.0) if force_refresh else float(timeout)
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


def parse_status(d):
    u = (d or {}).get("userStatus") or {}
    email = u.get("email") or ""
    if not email:
        raise LoggedOutError("当前未登录 Antigravity 账号")
    plan = u.get("planStatus") or {}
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
        key = LEVEL_RE.sub("", label).strip() or label
        frac = float(q.get("remainingFraction") or 0.0)
        reset = _iso_to_epoch(q.get("resetTime")) if q.get("resetTime") else 0.0
        win = "weekly" if (reset and (reset - now) > WEEKLY_DETECT_THRESHOLD_SEC) else "5h"
        f = fams.get(key)
        if f is None:
            fams[key] = {"label": key, "fraction": frac, "reset": reset, "window": win}
        else:
            if frac < f["fraction"]:
                f["fraction"] = frac
            if reset and (not f["reset"] or reset < f["reset"]):
                f["reset"] = reset
                f["window"] = win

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

    if summary_wk and summary_wk["reset"] > now and summary_wk["fraction"] <= WEEKLY_LIMIT_THRESHOLD:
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
    elif summary_wk and summary_wk["reset"] > now:
        for f in fams.values():
            f["fraction"] = summary_wk["fraction"]
            f["reset"] = summary_wk["reset"]
            f["window"] = "weekly"

    return {
        "email": email,
        "name": u.get("name") or "",
        "plan": tier.get("name") or info.get("planName") or "",
        "tier_id": tier.get("id") or "",
        "avatar": _clean_avatar(u.get("profilePictureUrl")),
        "gemini_weekly": summary_wk,
        "families": fams,
    }


def _raw_pool_summary(families):
    if not families:
        return None
    fams = list(families.values())
    frac = min(float(f.get("fraction", 0.0)) for f in fams)
    resets = [float(f.get("reset", 0.0)) for f in fams if f.get("reset")]
    reset = min(resets) if resets else 0.0
    win = "weekly" if any(f.get("window") == "weekly" for f in fams) else "5h"
    return (frac, reset, win)


def _record_history(acct, now):
    g = _raw_pool_summary(acct.get("families", {}))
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
        should_append = g_changed or (now - float(last.get("ts", 0))) >= 1800
    if should_append:
        hist.append(sample)
        cutoff = int(now - HISTORY_RETENTION_SEC)
        if len(hist) > MAX_HISTORY_POINTS or (hist and hist[0].get("ts", 0) < cutoff):
            hist[:] = [pt for pt in hist if pt.get("ts", 0) >= cutoff][-MAX_HISTORY_POINTS:]


def _apply_record(st, parsed, now):
    email = parsed["email"]
    acct = st["accounts"].get(email)
    if acct is None:
        acct = {"email": email, "first_seen": now, "families": {}}
        _normalize_account(acct)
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
    _record_history(acct, now)


def tick(force_refresh=True):
    parsed = None
    fetch_err = None
    try:
        raw = fetch_user_status(force_refresh=force_refresh)
        parsed = parse_status(raw)
    except Exception as e:  # noqa: BLE001
        fetch_err = e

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


# ---------------------------------------------------------------- 分析与快照
def _compute_burn(acct, eff_pool, now):
    """平滑燃速：至少需跨越 >=5 分钟且 >=3 个采样点，并限制突发尖刺；周限/归零时抑制燃速。"""
    if (
        not eff_pool
        or eff_pool.get("is_weekly_out")
        or eff_pool.get("is_refreshed")
        or float(eff_pool.get("fraction") or 0.0) <= 0.005
    ):
        return None
    reset = eff_pool["reset"]
    frac = eff_pool["fraction"]
    hist = acct.get("history") or []
    pts = [
        (float(h["ts"]), float(h["g"]))
        for h in hist
        if "g" in h and (not reset or abs(int(h.get("gr") or 0) - int(reset)) <= 120)
    ]

    rate_per_hour = 0.0
    if len(pts) >= 3:
        # 仅保留最近一段单调周期（过滤重置跳变）及最近 30 分钟窗口，避免冷启动瞬间 100%+/h 虚高
        seg = [pts[0]]
        for pt in pts[1:]:
            if pt[1] > seg[-1][1] + 0.15:
                seg = [pt]
            else:
                seg.append(pt)
        if len(seg) >= 3:
            win_start = seg[-1][0] - 1800.0
            recent = [p for p in seg if p[0] >= win_start]
            if len(recent) < 3 or (recent[-1][0] - recent[0][0]) < 300.0:
                recent = seg
            t0, f0 = recent[0]
            t1, f1 = recent[-1]
            dt_sec = t1 - t0
            df = f0 - f1
            if dt_sec >= 300.0 and df >= 0.015:
                rate_per_hour = min(0.95, df / (dt_sec / 3600.0))

    eta_ms = None
    if rate_per_hour > 0.005 and frac > 0.01:
        eta_ms = int((now + (frac / rate_per_hour) * 3600.0) * 1000)

    return {
        "rate_per_hour": round(rate_per_hour, 4),
        "eta_deplete_ms": eta_ms,
        "sample_count": len(pts),
    }


def _effective_pool(acct, now):
    fams = [f for k, f in (acct.get("families") or {}).items() if is_gemini_label(f.get("label") or k)]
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
        fw = f.get("window") == "weekly" or (fr > 0 and fu > 0 and (fr - fu) > WEEKLY_DETECT_THRESHOLD_SEC)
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

    wi = acct.get("weekly_info")
    wi_locked = bool(wi and float(wi.get("reset") or 0) > now and float(wi.get("fraction", 1.0)) <= WEEKLY_LIMIT_THRESHOLD)
    is_weekly_out = bool((is_weekly and reset > now and eff_frac <= WEEKLY_LIMIT_THRESHOLD) or wi_locked)
    if is_weekly_out:
        frac = 0.0
        eff_frac = 0.0
        is_weekly = True
        is_refreshed = False
        if wi and float(wi.get("reset") or 0) > now:
            reset = float(wi.get("reset"))

    return {
        "fraction": round(eff_frac, 4),
        "raw_fraction": round(frac, 4),
        "reset": reset,
        "reset_ms": int(reset * 1000),
        "updated_ms": int(updated * 1000),
        "window": "weekly" if is_weekly else "5h",
        "is_refreshed": is_refreshed,
        "is_weekly_out": is_weekly_out,
    }


def _account_status(gem_pool):
    if not gem_pool:
        return "unknown"
    if gem_pool["is_weekly_out"]:
        return "week_locked"
    if gem_pool["fraction"] <= 0.005:
        return "exhausted"
    if gem_pool["window"] == "weekly" and not gem_pool["is_refreshed"]:
        return "weekly_limit"
    if gem_pool["is_refreshed"] or gem_pool["fraction"] >= FULL_THRESHOLD:
        return "refreshed"
    if gem_pool["fraction"] <= 0.20:
        return "low"
    return "ready"


def _dispatch_score(acct_snap):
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


def _fmt_dh(sec):
    sec = max(0, int(sec))
    d, rem = divmod(sec, 86400)
    h, m = divmod(rem, 3600)[0], (rem % 3600) // 60
    return f"{d}d {h}h" if (d > 0 or h > 0) else (f"0d 0h {m}m" if m > 0 else "<1m")


def get_snapshot(st=None):
    st = st or load_state()
    now = time.time()
    now_ms = int(now * 1000)
    accounts = []

    for email, a in st["accounts"].items():
        ep = _effective_pool(a, now)
        status_code = _account_status(ep)
        pools_snap = {}
        if ep:
            ep_out = dict(ep)
            ep_out.pop("reset", None)
            ep_out["burn"] = _compute_burn(a, ep, now)
            pools_snap["gemini"] = ep_out

        wi = a.get("weekly_info")
        wi_snap = None
        if wi and float(wi.get("reset") or 0) > now:
            wi_snap = {
                "fraction": float(wi.get("fraction", 0.0)),
                "reset_ms": int(float(wi.get("reset") or 0) * 1000),
                "updated_ms": int(float(wi.get("updated") or 0) * 1000),
            }

        alias = a.get("alias") or ""
        acct_snap = {
            "email": email,
            "alias": alias,
            "display_name": alias or email.split("@")[0],
            "pinned": bool(a.get("pinned", False)),
            "avatar": _clean_avatar(a.get("avatar")),
            "plan": a.get("plan", ""),
            "is_current": email == st.get("current"),
            "status": status_code,
            "weekly_info": wi_snap,
            "last_seen_ms": int((a.get("last_seen") or 0) * 1000),
            "first_seen_ms": int((a.get("first_seen") or 0) * 1000),
            "pools": pools_snap,
        }
        acct_snap["dispatch_score"] = round(_dispatch_score(acct_snap), 1)
        accounts.append(acct_snap)

    ready_count = sum(1 for a in accounts if a["status"] in ("ready", "refreshed", "weekly_limit"))
    week_locked_count = sum(1 for a in accounts if a["status"] == "week_locked")
    gem_accts = [a for a in accounts if "gemini" in a["pools"]]
    gem_cap = sum(0.0 if a["status"] == "week_locked" else float(a["pools"]["gemini"]["fraction"]) for a in gem_accts)
    gem_max = len(gem_accts)
    gem_pct = round((gem_cap / gem_max * 100.0) if gem_max else 0.0, 1)

    # 最早解锁时间（未达周限制的 5h 刷新优先，否则取周刷新）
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
                    "reset_ms": gp["reset_ms"],
                    "is_weekly": False,
                }
    if not next_reset:
        for a in accounts:
            wi = a.get("weekly_info")
            wr = wi["reset_ms"] if wi else 0
            if wr > now_ms and (not next_reset or wr < next_reset["reset_ms"]):
                next_reset = {
                    "email": a["email"],
                    "display_name": a["display_name"],
                    "reset_ms": wr,
                    "is_weekly": True,
                }

    ranked = sorted(accounts, key=lambda x: x["dispatch_score"], reverse=True)
    usable = [a for a in ranked if a["status"] not in ("week_locked", "exhausted", "unknown")]
    recommended = None
    if usable:
        t0 = usable[0]
        recommended = {
            "email": t0["email"],
            "display_name": t0["display_name"],
            "fraction": t0["pools"]["gemini"]["fraction"],
            "is_current": t0["is_current"],
        }
    backups = [a for a in usable if not a["is_current"]]
    recommended_backup = {
        "email": backups[0]["email"],
        "display_name": backups[0]["display_name"],
        "fraction": backups[0]["pools"]["gemini"]["fraction"],
    } if backups else None

    return {
        "now_ms": now_ms,
        "connected": st.get("connected", False),
        "status_state": st.get("status_state", "connected" if st.get("connected") else "offline"),
        "error": st.get("last_error", ""),
        "last_poll_ms": int((st.get("last_poll") or 0) * 1000),
        "current": st.get("current"),
        "fleet": {
            "total_accounts": len(accounts),
            "ready_accounts": ready_count,
            "week_locked_accounts": week_locked_count,
            "gemini_capacity": round(gem_cap, 2),
            "gemini_max": gem_max,
            "gemini_pct": gem_pct,
            "next_reset": next_reset,
            "recommended": recommended,
            "recommended_backup": recommended_backup,
        },
        "accounts": accounts,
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
        lines.append(f"建议调度：{rec['display_name']}（Gemini 余 {rec['fraction'] * 100:.0f}%）")
    for a in snap["accounts"]:
        parts = []
        p = (a.get("pools") or {}).get("gemini")
        if p:
            reset = p["reset_ms"]
            prefix = "周限 " if p["window"] == "weekly" else ""
            if p["is_refreshed"] or (reset and reset <= now):
                state = "推算已刷新" if not a["is_current"] else "已刷新"
            elif reset and reset - now >= 24 * 3600 * 1000:
                state = f"{prefix}{_fmt_dh((reset - now) / 1000)} 后刷新"
            elif reset:
                m = int((reset - now) / 60000)
                state = f"{prefix}{m // 60}h{m % 60:02d}m 后刷新"
            else:
                state = "无刷新时间"
            parts.append(f"5h {p['fraction'] * 100:.0f}%（{state}）")
        wi = a.get("weekly_info")
        if wi and wi.get("reset_ms", 0) > now:
            wk_note = "·周限制" if float(wi.get("fraction", 1.0)) <= WEEKLY_LIMIT_THRESHOLD else ""
            parts.append(f"1w {wi['fraction'] * 100:.0f}%{wk_note}（{_fmt_dh((wi['reset_ms'] - now) / 1000)}）")
        tag = f" [{a['alias']}]" if a.get("alias") else ""
        lines.append(("▶ " if a["is_current"] else "  ") + a["email"] + tag + "：" + "；".join(parts))
    return "\n".join(lines)


def run_hook():
    """轻量生命周期 Hook：SessionStart/Stop 云端强刷，PreInvocation #1 仅本地缓存检测防阻塞。"""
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
        if ev == "PreInvocation":
            # 仅首次用户输入且距离上次已超 2s 时做轻量本地 LS 检测（~4ms），后续轮次零阻塞跳过
            if inv_num <= 1 and elapsed >= 2.0:
                tick(force_refresh=False)
        elif elapsed >= 1.5:
            tick(force_refresh=True)
    except Exception as e:  # noqa: BLE001
        log_msg(f"hook error ({ev or 'unknown'}): {e}")

    print(json.dumps({"decision": "allow"} if ev == "Stop" else {}))
    sys.stdout.flush()


if __name__ == "__main__":
    if "--hook" in sys.argv:
        run_hook()
        sys.exit(0)
    s = tick(force_refresh=True)
    print(summary_text(get_snapshot(s)))
