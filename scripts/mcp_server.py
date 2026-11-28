import os
import sys
import threading
import time

from mcp import types
from mcp.server.fastmcp import FastMCP

SCRIPT_DIR = os.path.dirname(os.path.abspath(__file__))
PLUGIN_ROOT = os.path.dirname(SCRIPT_DIR)
if SCRIPT_DIR not in sys.path:
    sys.path.insert(0, SCRIPT_DIR)

import notify  # noqa: E402
import quota_core as qc  # noqa: E402

UI_HTML_PATH = os.environ.get("QUOTA_MATRIX_HTML") or os.path.join(PLUGIN_ROOT, "ui", "app.html")
APP_URI = "ui://quota-matrix/app.html"

PANE_META = {
    "ui": {"resourceUri": APP_URI},
    "com.google.antigravity/ui": {
        "entrypoints": [
            {"type": "aux_pane", "title": "额度监控"},
            {"type": "global", "title": "额度监控"},
        ]
    },
}
APP_ONLY_META = {"ui": {"visibility": ["app"]}}
BOTH_META = {"ui": {"visibility": ["model", "app"]}}

mcp = FastMCP("quota-matrix")
_WAKE = threading.Event()


def _result(st=None) -> types.CallToolResult:
    snap = qc.get_snapshot(st)
    return types.CallToolResult(
        content=[types.TextContent(type="text", text=qc.summary_text(snap))],
        structuredContent=snap,
    )


@mcp.resource(
    APP_URI,
    name="额度监控看板",
    description="多账号 Antigravity Gemini 额度监控、燃速与刷新倒计时极简看板。",
    mime_type="text/html;profile=mcp-app",
    meta={"ui": {"prefersBorder": False}},
)
def app_html() -> str:
    with open(UI_HTML_PATH, "r", encoding="utf-8") as f:
        return f.read()


@mcp.tool(
    name="open_quota_matrix",
    title="打开额度监控",
    description="打开多账号 Antigravity Gemini 额度监控极简看板（实时余量、智能调度与刷新倒计时）。",
    meta=PANE_META,
)
def open_quota_matrix() -> types.CallToolResult:
    st = qc.load_state()
    if st.get("connected") and (time.time() - float(st.get("last_poll") or 0)) <= 1.5:
        _WAKE.set()
        return _result(st)
    try:
        st = qc.tick(do_notify=True)
    except TimeoutError:
        st = qc.load_state()
    _WAKE.set()
    return _result(st)


@mcp.tool(
    name="get_quota_snapshot",
    title="获取额度快照",
    description="供界面轮询：返回已记录的全部账号 Gemini 额度、调度聚合与事件记录。",
    meta=APP_ONLY_META,
)
def get_quota_snapshot() -> types.CallToolResult:
    st = qc.load_state()
    age = time.time() - float(st.get("last_poll") or 0)
    if age >= 2.8:
        try:
            st = qc.tick(do_notify=True, force_refresh=(age >= 5.0))
        except TimeoutError:
            pass
    return _result(st)


@mcp.tool(
    name="refresh_quota_now",
    title="立即记录当前账号额度",
    description="立即读取当前登录账号的额度并写入矩阵（切换账号后可手动触发，通常 10 秒内会自动识别）。",
    meta=BOTH_META,
)
def refresh_quota_now() -> types.CallToolResult:
    st = qc.tick(do_notify=True, force_refresh=True)
    _WAKE.set()
    return _result(st)


@mcp.tool(
    name="set_quota_config",
    title="配置额度提醒与偏好",
    description="开关刷新/切号/低额度弹窗与提示音，调整轮询间隔（10-600秒）、低额阈值或界面主题/排序。",
    meta=BOTH_META,
)
def set_quota_config(
    notify_on_reset: bool | None = None,
    notify_on_switch: bool | None = None,
    notify_on_low: bool | None = None,
    low_threshold: float | None = None,
    notify_sound: bool | None = None,
    poll_interval: int | None = None,
    theme_mode: str | None = None,
    sort_mode: str | None = None,
    view_mode: str | None = None,
    privacy_mode: bool | None = None,
) -> types.CallToolResult:
    qc.update_config(
        notify_on_reset=notify_on_reset,
        notify_on_switch=notify_on_switch,
        notify_on_low=notify_on_low,
        low_threshold=low_threshold,
        notify_sound=notify_sound,
        poll_interval=poll_interval,
        theme_mode=theme_mode,
        sort_mode=sort_mode,
        view_mode=view_mode,
        privacy_mode=privacy_mode,
    )
    _WAKE.set()
    return _result()


@mcp.tool(
    name="save_ui_prefs",
    title="保存界面视觉与排序偏好",
    description="持久化前端主题模式、视图模式、隐私脱敏与账号排序偏好，跨会话记忆。",
    meta=APP_ONLY_META,
)
def save_ui_prefs(
    theme_mode: str | None = None,
    sort_mode: str | None = None,
    view_mode: str | None = None,
    privacy_mode: bool | None = None,
) -> types.CallToolResult:
    cfg = qc.update_config(theme_mode=theme_mode, sort_mode=sort_mode, view_mode=view_mode, privacy_mode=privacy_mode)
    return types.CallToolResult(
        content=[types.TextContent(type="text", text=f"已保存偏好：theme={cfg.get('theme_mode')} view={cfg.get('view_mode')} sort={cfg.get('sort_mode')} privacy={cfg.get('privacy_mode')}")],
        structuredContent=cfg,
    )


@mcp.tool(
    name="set_account_meta",
    title="设置账号备注与置顶",
    description="为指定账号设置自定义备注名称（alias）或置顶状态（pinned）。",
    meta=BOTH_META,
)
def set_account_meta(email: str, alias: str | None = None, pinned: bool | None = None) -> types.CallToolResult:
    try:
        st = qc.set_account_meta(email, alias=alias, pinned=pinned)
    except Exception as e:  # noqa: BLE001
        return types.CallToolResult(isError=True, content=[types.TextContent(type="text", text=str(e))])
    return _result(st)


@mcp.tool(
    name="remove_quota_account",
    title="删除账号记录",
    description="从矩阵中删除某个账号的历史记录（不影响账号本身）。",
    meta=APP_ONLY_META,
)
def remove_quota_account(email: str) -> types.CallToolResult:
    qc.remove_account(email)
    return _result()


@mcp.tool(
    name="mark_quota_exhausted",
    title="标记5h额度已用完",
    description="手动将指定账号（省略则为当前账号）的 Gemini 5h 额度标记为已用完（0%），并保留或启动 5h 刷新倒计时。",
    meta=BOTH_META,
)
def mark_quota_exhausted(email: str | None = None, pool: str = "gemini") -> types.CallToolResult:
    try:
        st = qc.mark_exhausted(email, pool="gemini")
    except Exception as e:  # noqa: BLE001
        return types.CallToolResult(isError=True, content=[types.TextContent(type="text", text=str(e))])
    _WAKE.set()
    return _result(st)


@mcp.tool(
    name="clear_quota_exhausted",
    title="取消手动用完标记",
    description="取消指定账号（省略则为当前账号）的 Gemini 手动已用完标记，恢复显示实际额度。",
    meta=BOTH_META,
)
def clear_quota_exhausted(email: str | None = None, pool: str = "gemini") -> types.CallToolResult:
    try:
        st, changed = qc.clear_manual_exhausted(email, pool="gemini")
    except Exception as e:  # noqa: BLE001
        return types.CallToolResult(isError=True, content=[types.TextContent(type="text", text=str(e))])
    if changed and (email is None or email == st.get("current")):
        try:
            st = qc.tick(do_notify=False)
        except TimeoutError:
            pass
    _WAKE.set()
    return _result(st)


@mcp.tool(
    name="mark_weekly_exhausted",
    title="标注周额度已用完",
    description="手动将指定账号（省略则为当前账号）的一周额度标注为已用完，并设置距离下一次刷新的天数（days）和小时数（hours）。",
    meta=BOTH_META,
)
def mark_weekly_exhausted(email: str | None = None, days: int = 0, hours: float = 0) -> types.CallToolResult:
    try:
        st = qc.mark_weekly_exhausted(email, days=days, hours=hours)
    except Exception as e:  # noqa: BLE001
        return types.CallToolResult(isError=True, content=[types.TextContent(type="text", text=str(e))])
    _WAKE.set()
    return _result(st)


@mcp.tool(
    name="clear_weekly_exhausted",
    title="取消周额度用完标注",
    description="取消指定账号（省略则为当前账号）的一周额度已用完标注。",
    meta=BOTH_META,
)
def clear_weekly_exhausted(email: str | None = None) -> types.CallToolResult:
    st, _ = qc.clear_weekly_exhausted(email)
    _WAKE.set()
    return _result(st)


@mcp.tool(
    name="send_quota_test_notification",
    title="发送测试弹窗",
    description="发送一条 Windows 弹窗，验证刷新提醒通道。",
    meta=BOTH_META,
)
def send_quota_test_notification() -> types.CallToolResult:
    cfg = qc.load_state()["config"]
    ok = notify.send_toast_async("额度已刷新（测试）", "这是一条额度监控测试提醒", sound=cfg.get("notify_sound", True))
    return types.CallToolResult(
        content=[types.TextContent(type="text", text="已发送测试弹窗" if ok else "弹窗发送失败")]
    )


def _poller():
    while True:
        wait = 30.0
        try:
            st = qc.tick(do_notify=True, force_refresh=True)
            wait = float(st["config"].get("poll_interval", 30))
            nd = qc.next_due(st)
            if nd:
                # 在刷新时刻到来时精确唤醒，保证弹窗不延迟
                wait = min(wait, max(1.0, nd - time.time() + 1.5))
        except TimeoutError as e:
            qc.log_msg(f"poller lock timeout: {e}")
            wait = 2.0
        except Exception as e:  # noqa: BLE001
            qc.log_msg(f"poller error: {e}")
        _WAKE.wait(wait)
        _WAKE.clear()


def main():
    threading.Thread(target=_poller, daemon=True).start()
    mcp.run(transport="stdio")


if __name__ == "__main__":
    main()
