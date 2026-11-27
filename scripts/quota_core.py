"""额度矩阵核心：读取当前 Antigravity 账号额度 → 按账号持久化 → 检测切换/刷新 → 弹窗。

数据来源：本机 Language Server 的 GetUserStatus（使用 Antigravity 注入的
ANTIGRAVITY_LS_ADDRESS / ANTIGRAVITY_CSRF_TOKEN 环境变量，只读）。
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
FULL_THRESHOLD = 0.999  # 剩余 ≥99.9% 视为未消耗，刷新时不弹窗
MAX_EVENTS = 200

DEFAULT_CONFIG = {
    "poll_interval": 10,
    "notify_on_reset": True,
    "notify_on_switch": True,
    "notify_sound": True,
}

_PROC_LOCK = threading.RLock()
_PROC_START = time.time()
_ACTIVE_EP = None


# ---------------------------------------------------------------- 存储
def get_data_dir():
    d = os.path.join(PLUGIN_ROOT, "data")
    os.makedirs(d, exist_ok=True)
    return d


def log_msg(msg):
    try:
        with open(os.path.join(get_data_dir(), "quota.log"), "a", encoding="utf-8") as f:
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
                    break
                time.sleep(0.05)
            except OSError:
                break
        try:
            yield
        finally:
            if held:
                try:
                    os.remove(path)
                except OSError:
                    pass


def _default_state():
    return {"version": 2, "current": None, "accounts": {}, "events": [], "config": dict(DEFAULT_CONFIG),
            "connected": False, "last_error": "", "last_poll": 0}


def load_state():
    path = os.path.join(get_data_dir(), "state.json")
    try:
        with open(path, "r", encoding="utf-8") as f:
            st = json.load(f)
    except Exception:
        st = _default_state()
    base = _default_state()
    for k, v in base.items():
        st.setdefault(k, v)
    for k, v in DEFAULT_CONFIG.items():
        st["config"].setdefault(k, v)
    # 版本迁移：poll_interval 旧默认 30s → 10s
    if st.get("version", 1) < 2:
        if st["config"].get("poll_interval") == 30:
            st["config"]["poll_interval"] = 10
        st["version"] = 2
    # 清理旧版 weekly / weekly_auto 字段
    for acct in st.get("accounts", {}).values():
        acct.pop("weekly", None)
        acct.pop("weekly_auto", None)
    return st


def save_state(st):
    path = os.path.join(get_data_dir(), "state.json")
    tmp = path + ".tmp"
    with open(tmp, "w", encoding="utf-8") as f:
        json.dump(st, f, ensure_ascii=False, indent=1)
    os.replace(tmp, path)


def update_config(**kw):
    with state_lock():
        st = load_state()
        for k, v in kw.items():
            if v is None or k not in DEFAULT_CONFIG:
                continue
            if k == "poll_interval":
                v = max(10, min(600, int(v)))
            elif isinstance(DEFAULT_CONFIG[k], bool):
                v = bool(v)
            st["config"][k] = v
        save_state(st)
        return st["config"]


def is_gemini_label(label):
    return bool(re.match(r"(?i)(gemini|orchestrator)", label or ""))


def remove_account(email):
    with state_lock():
        st = load_state()
        removed = st["accounts"].pop(email, None) is not None
        save_state(st)
        return removed


def mark_exhausted(email=None, hours=5.0):
    """手动标记指定账号（默认当前账号）的 Gemini 5h 额度已用完。"""
    with state_lock():
        st = load_state()
        email = email or st.get("current")
        if not email or email not in st["accounts"]:
            raise RuntimeError("找不到该账号记录，请先记录账号")
        acct = st["accounts"][email]
        now = time.time()
        fams = acct.setdefault("families", {})
        gem_keys = [k for k, f in fams.items() if is_gemini_label(f.get("label") or k)]

        # 保留现有尚未到点的最早 5h 刷新时间（不采纳超过 30h 的周刷新时间），否则按 5h 窗口推算
        future_resets = [
            float(f["reset"]) for k in gem_keys
            if (f := fams[k]).get("reset") and 0 < float(f["reset"]) - now <= 30 * 3600
        ]
        target_reset = min(future_resets) if future_resets else (now + float(hours) * 3600)

        if not gem_keys:
            fams["Gemini"] = {
                "label": "Gemini",
                "models": ["Gemini"],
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
            for k in gem_keys:
                f = fams[k]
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

        acct["manual_exhausted"] = {"ts": now, "reset": target_reset}
        _add_event(
            st,
            now,
            "exhaust",
            email,
            f"已手动标记 {email} Gemini 5h 已用完（预计 {_fmt_time(target_reset)} 刷新）",
        )
        save_state(st)
        return st


def clear_manual_exhausted(email=None):
    """取消指定账号（默认当前账号）的手动用完标记，恢复记录的接口原始额度。"""
    with state_lock():
        st = load_state()
        email = email or st.get("current")
        acct = st["accounts"].get(email or "")
        if not acct or not acct.get("manual_exhausted"):
            return st, False
        now = time.time()
        acct.pop("manual_exhausted", None)
        fams = acct.get("families", {})
        for k in list(fams.keys()):
            f = fams[k]
            if not is_gemini_label(f.get("label") or k):
                continue
            if "api_fraction" in f:
                f["fraction"] = f.pop("api_fraction")
            if "api_reset" in f:
                f["reset"] = f.pop("api_reset")
            if "api_window" in f:
                f["window"] = f.pop("api_window")
            f["updated"] = now
        _add_event(st, now, "start", email, f"已取消 {email} 的手动用完标记")
        save_state(st)
        return st, True


def mark_weekly_exhausted(email=None, days=0, hours=0):
    """手动标注指定账号（默认当前账号）的一周额度已用完，并设置距下次刷新的天数与小时数。"""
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


def fetch_user_status(timeout=1.5):
    global _ACTIVE_EP
    eps = _endpoints()
    if not eps:
        raise RuntimeError("未找到 Antigravity Language Server 地址（缺少 ANTIGRAVITY_LS_ADDRESS / CSRF 环境变量）")
    last = None
    for addr, csrf, persist in eps:
        req = urllib.request.Request(
            f"http://{addr}/exa.language_server_pb.LanguageServerService/GetUserStatus",
            data=b"{}",
            headers={"Content-Type": "application/json", "x-codeium-csrf-token": csrf},
        )
        try:
            with urllib.request.urlopen(req, timeout=timeout) as r:
                data = json.load(r)
            _ACTIVE_EP = (addr, csrf)
            if persist:
                _save_hint(addr, csrf)
            return data
        except Exception as e:  # noqa: BLE001
            if _ACTIVE_EP == (addr, csrf):
                _ACTIVE_EP = None
            last = e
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
        raise RuntimeError("当前未登录 Antigravity 账号")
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
        key = LEVEL_RE.sub("", label).strip() or label
        frac = float(q.get("remainingFraction") or 0.0)
        reset = _iso_to_epoch(q.get("resetTime")) if q.get("resetTime") else 0.0
        win = "weekly" if (reset and reset - now > 30 * 3600) else "5h"
        f = fams.get(key)
        if f is None:
            fams[key] = {"label": key, "models": [label], "fraction": frac, "reset": reset, "window": win}
        else:
            f["models"].append(label)
            if frac < f["fraction"]:
                f["fraction"] = frac
                if win == "weekly":
                    f["window"] = "weekly"
            if reset and (not f["reset"] or reset < f["reset"]):
                f["reset"] = reset
                f["window"] = win
            elif reset and f["reset"] == reset and win == "weekly":
                f["window"] = "weekly"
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
        "credits": credits,
        "families": fams,
    }


# ---------------------------------------------------------------- 事件
def _add_event(st, now, etype, email, text):
    st["events"].append({"ts": now, "type": etype, "email": email, "text": text})
    del st["events"][:-MAX_EVENTS]


def _brief(parsed):
    pools = {}
    for f in parsed["families"].values():
        lab = f["label"]
        brand = "Gemini" if is_gemini_label(lab) else ("Claude/GPT" if re.match(r"(?i)(claude|gpt)", lab) else "其他")
        pools[brand] = min(pools.get(brand, 1.0), f["fraction"])
    return " · ".join(f"{b} 剩余 {v * 100:.0f}%" for b, v in pools.items()) or "暂无额度数据"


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
        for key, fam in acct["families"].items():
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
        me = acct.get("manual_exhausted")
        if me and now >= float(me.get("reset") or 0):
            acct.pop("manual_exhausted", None)
            for f in acct["families"].values():
                f.pop("api_fraction", None)
                f.pop("api_reset", None)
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
        wi = acct.get("weekly_info")
        if wi and now >= float(wi.get("reset") or 0):
            wi_reset = float(wi.get("reset") or 0)
            acct.pop("weekly_info", None)
            already_due = we_fired or any(abs(r - wi_reset) < 5 for _, r in due)
            if not already_due and float(wi.get("fraction", 1.0)) < FULL_THRESHOLD:
                late = now - wi_reset > 90
                when = f"（{_fmt_dt(wi_reset)} 已刷新）" if late else ""
                text = f"{email} 的周额度已刷新{when}"
                _add_event(st, now, "reset", email, text)
                toasts.append(("周额度已刷新", text, "info", "reset"))


def _apply_record(st, parsed, now, toasts):
    email = parsed["email"]
    acct = st["accounts"].get(email)
    new_acct = acct is None
    if new_acct:
        acct = {"email": email, "first_seen": now, "families": {}}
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

    # 留存接口原始值；若当前处于手动用完标记，仅当接口数值明显回升（说明已真刷新）或到期才解除
    me = acct.get("manual_exhausted")
    recovered_from_manual = False
    for key, nf in parsed["families"].items():
        nf["api_fraction"] = nf["fraction"]
        nf["api_reset"] = nf["reset"]
        nf["api_window"] = nf.get("window", "5h")
        if me and is_gemini_label(nf.get("label") or key):
            pf = acct["families"].get(key) or {}
            prev_api = float(pf.get("api_fraction", pf.get("fraction", 1.0)))
            if (nf["fraction"] > prev_api + 0.15 and nf["fraction"] >= 0.95) or now >= float(me.get("reset") or 0):
                recovered_from_manual = True
    if me and recovered_from_manual:
        acct.pop("manual_exhausted", None)
        me = None

    # 额度提前恢复（resetTime 未到但剩余明显回升）
    early = []
    for key, nf in parsed["families"].items():
        pf = acct["families"].get(key)
        is_gem = is_gemini_label(nf.get("label") or key)
        if pf and not (me and is_gem):
            prev_cmp = float(pf.get("api_fraction", pf.get("fraction", 0))) if recovered_from_manual else float(pf.get("fraction", 0))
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
    if me:
        m_reset = float(me.get("reset") or 0)
        api_resets = [
            float(nf["reset"]) for key, nf in parsed["families"].items()
            if is_gemini_label(nf.get("label") or key) and nf.get("reset") and 0 < float(nf["reset"]) - now <= 30 * 3600 and nf.get("fraction", 1.0) < FULL_THRESHOLD
        ]
        eff_reset = min(api_resets) if api_resets else m_reset
        me["reset"] = eff_reset
        for key, nf in parsed["families"].items():
            if is_gemini_label(nf.get("label") or key):
                pf = acct["families"].get(key) or {}
                nf["fraction"] = 0.0
                nf["reset"] = eff_reset
                nf["window"] = "5h"
                if pf.get("reset") != eff_reset:
                    nf["announced"] = None

    acct["name"] = parsed["name"]
    acct["plan"] = parsed["plan"]
    acct["credits"] = parsed["credits"]
    acct["families"] = parsed["families"]
    acct["last_seen"] = now
    for fam in acct["families"].values():
        fam["updated"] = now

    wk_fams = [
        nf for key, nf in parsed["families"].items()
        if is_gemini_label(nf.get("label") or key)
        and nf.get("window") == "weekly"
        and float(nf.get("reset") or 0) > now
    ]
    if wk_fams:
        acct["weekly_info"] = {
            "fraction": min(float(nf.get("api_fraction", nf.get("fraction", 0))) for nf in wk_fams),
            "reset": min(float(nf.get("api_reset", nf.get("reset", 0))) for nf in wk_fams),
            "updated": now,
        }


def tick(do_notify=True):
    """读一次当前账号额度 + 检查所有账号到点刷新（网络请求不占用状态锁）。返回最新 state。"""
    toasts = []
    parsed = None
    fetch_err = None
    try:
        parsed = parse_status(fetch_user_status())
    except Exception as e:  # noqa: BLE001
        fetch_err = e

    with state_lock():
        st = load_state()
        now = time.time()
        _check_due(st, now, toasts)
        if parsed is not None:
            _apply_record(st, parsed, now, toasts)
            st["connected"] = True
            st["last_error"] = ""
        else:
            st["connected"] = False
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
            notify.send_toast_async(title, text, sound=cfg.get("notify_sound", True), level=level)
    return st


def next_due(st, now=None):
    """最近一个未播报的刷新时刻（用于精确唤醒）。"""
    now = now or time.time()
    best = None
    for acct in st["accounts"].values():
        for fam in acct["families"].values():
            r = fam.get("reset") or 0
            if r and fam.get("announced") != r and fam.get("fraction", 1) < FULL_THRESHOLD:
                if best is None or r < best:
                    best = r
        we = acct.get("weekly_exhausted")
        if we:
            wr = float(we.get("reset") or 0)
            if wr and (best is None or wr < best):
                best = wr
        wi = acct.get("weekly_info")
        if wi:
            wr = float(wi.get("reset") or 0)
            if wr and float(wi.get("fraction", 1.0)) < FULL_THRESHOLD and (best is None or wr < best):
                best = wr
    return best


# ---------------------------------------------------------------- 快照
def get_snapshot(st=None):
    st = st or load_state()
    now = time.time()
    accounts = []
    order = []
    for email, a in sorted(st["accounts"].items(), key=lambda kv: kv[1].get("first_seen", 0)):
        fams = {}
        for key, f in a.get("families", {}).items():
            if key not in order:
                order.append(key)
            fams[key] = {
                "label": f.get("label", key),
                "models": f.get("models", []),
                "fraction": f.get("fraction", 0),
                "reset_ms": int((f.get("reset") or 0) * 1000),
                "updated_ms": int((f.get("updated") or 0) * 1000),
                "window": f.get("window") or (
                    "weekly"
                    if (f.get("reset") and f.get("updated") and (float(f["reset"]) - float(f["updated"])) > 30 * 3600)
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
        wi = a.get("weekly_info")
        wi_snap = None
        if wi and float(wi.get("reset") or 0) > now:
            wi_snap = {
                "fraction": float(wi.get("fraction", 0.0)),
                "reset_ms": int(float(wi.get("reset") or 0) * 1000),
                "updated_ms": int(float(wi.get("updated") or 0) * 1000),
            }
        else:
            now_ms = int(now * 1000)
            wk_gem = [
                f for f in fams.values()
                if is_gemini_label(f.get("label")) and f.get("window") == "weekly" and f.get("reset_ms", 0) > now_ms
            ]
            if wk_gem:
                wi_snap = {
                    "fraction": min(float(f.get("fraction", 0.0)) for f in wk_gem),
                    "reset_ms": min(int(f.get("reset_ms", 0)) for f in wk_gem),
                    "updated_ms": max(int(f.get("updated_ms", 0)) for f in wk_gem),
                }
        accounts.append({
            "email": email,
            "name": a.get("name", ""),
            "plan": a.get("plan", ""),
            "is_current": email == st.get("current"),
            "manual_exhausted": bool(a.get("manual_exhausted")),
            "weekly_exhausted": we_snap,
            "weekly_info": wi_snap,
            "last_seen_ms": int((a.get("last_seen") or 0) * 1000),
            "first_seen_ms": int((a.get("first_seen") or 0) * 1000),
            "credits": a.get("credits") or {},
            "families": fams,
        })
    events = [
        {"ts_ms": int(e["ts"] * 1000), "type": e["type"], "email": e.get("email", ""), "text": e["text"]}
        for e in st["events"][-40:]
    ][::-1]
    return {
        "now_ms": int(now * 1000),
        "connected": st.get("connected", False),
        "error": st.get("last_error", ""),
        "last_poll_ms": int((st.get("last_poll") or 0) * 1000),
        "current": st.get("current"),
        "family_order": order,
        "accounts": accounts,
        "events": events,
        "config": st["config"],
    }


def summary_text(snap):
    if not snap["accounts"]:
        return "尚未记录任何账号额度。" + (f" 错误：{snap['error']}" if snap["error"] else "")
    now = snap["now_ms"]
    lines = [f"已记录 {len(snap['accounts'])} 个账号，当前：{snap['current'] or '未知'}"]
    for a in snap["accounts"]:
        pools = {}
        for f in a["families"].values():
            pools.setdefault((round(f["fraction"], 3), f["reset_ms"], f.get("window", "5h")), []).append(f["label"])
        parts = []
        for (frac, reset, win), names in pools.items():
            prefix = "周限 " if win == "weekly" else ""
            if reset and reset <= now:
                state = "已刷新"
            elif reset and reset - now >= 24 * 3600 * 1000:
                state = f"{prefix}{_fmt_dh((reset - now) / 1000)} 后刷新"
            elif reset:
                m = int((reset - now) / 60000)
                state = f"{prefix}{m // 60}h{m % 60:02d}m 后刷新"
            else:
                state = "无刷新时间"
            parts.append(f"{_short(names, 2)} 剩余 {frac * 100:.0f}%（{state}）")
        we = a.get("weekly_exhausted")
        if we and we.get("reset_ms", 0) > now:
            parts.append(f"周额度已用完（距刷新 {_fmt_dh((we['reset_ms'] - now) / 1000)}）")
        else:
            wi = a.get("weekly_info")
            has_gem_wk = any(
                is_gemini_label(f.get("label")) and f.get("window") == "weekly" and f.get("reset_ms", 0) > now
                for f in a["families"].values()
            )
            if wi and wi.get("reset_ms", 0) > now and not has_gem_wk:
                parts.append(
                    f"已记住周刷新（上次余 {wi['fraction'] * 100:.0f}%，{_fmt_dh((wi['reset_ms'] - now) / 1000)} 后刷新）"
                )
        lines.append(("▶ " if a["is_current"] else "  ") + a["email"] + "：" + "；".join(parts))
    return "\n".join(lines)


if __name__ == "__main__":
    if "--hook" in sys.argv:
        try:
            tick(do_notify=True)
        except Exception as e:  # noqa: BLE001
            log_msg(f"hook error: {e}")
        sys.exit(0)
    s = tick(do_notify="--notify" in sys.argv)
    print(summary_text(get_snapshot(s)))
