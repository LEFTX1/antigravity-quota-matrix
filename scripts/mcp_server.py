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

APP_URI = "ui://quota-matrix/app.html"
UI_HTML_PATH = os.environ.get("QUOTA_MATRIX_HTML") or os.path.join(PLUGIN_ROOT, "ui", "app.html")

PANE_META = {
    "ui": {"resourceUri": APP_URI},
    "com.google.antigravity/ui": {
        "entrypoints": [
            {"type": "aux_pane", "title": "额度矩阵"},
            {"type": "global", "title": "额度矩阵"},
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
    name="额度矩阵看板",
    description="多账号 Antigravity 额度矩阵、刷新倒计时与事件记录。",
    mime_type="text/html;profile=mcp-app",
    meta={"ui": {"prefersBorder": False}},
)
def app_html() -> str:
    with open(UI_HTML_PATH, "r", encoding="utf-8") as f:
        return f.read()


@mcp.tool(
    name="open_quota_matrix",
    title="打开额度矩阵",
    description="打开多账号 Antigravity 额度矩阵看板（账号 × 模型额度，含刷新倒计时）。",
    meta=PANE_META,
)
def open_quota_matrix() -> types.CallToolResult:
    return _result(qc.tick(do_notify=True))


@mcp.tool(
    name="get_quota_snapshot",
    title="获取额度快照",
    description="供界面轮询：返回已记录的全部账号额度（不触发新的读取）。",
    meta=APP_ONLY_META,
)
def get_quota_snapshot() -> types.CallToolResult:
    return _result()


@mcp.tool(
    name="refresh_quota_now",
    title="立即记录当前账号额度",
    description="立即读取当前登录账号的额度并写入矩阵（切换账号后可手动触发，通常 30 秒内会自动识别）。",
    meta=BOTH_META,
)
def refresh_quota_now() -> types.CallToolResult:
    st = qc.tick(do_notify=True)
    _WAKE.set()
    return _result(st)


@mcp.tool(
    name="set_quota_config",
    title="配置额度提醒",
    description="开关刷新弹窗/切换弹窗/提示音，或调整轮询间隔（秒，10-600）。",
    meta=BOTH_META,
)
def set_quota_config(
    notify_on_reset: bool | None = None,
    notify_on_switch: bool | None = None,
    notify_sound: bool | None = None,
    poll_interval: int | None = None,
) -> types.CallToolResult:
    qc.update_config(
        notify_on_reset=notify_on_reset,
        notify_on_switch=notify_on_switch,
        notify_sound=notify_sound,
        poll_interval=poll_interval,
    )
    _WAKE.set()
    return _result()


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
def mark_quota_exhausted(email: str | None = None) -> types.CallToolResult:
    try:
        st = qc.mark_exhausted(email)
    except Exception as e:  # noqa: BLE001
        return types.CallToolResult(isError=True, content=[types.TextContent(type="text", text=str(e))])
    _WAKE.set()
    return _result(st)


@mcp.tool(
    name="clear_quota_exhausted",
    title="取消手动用完标记",
    description="取消指定账号（省略则为当前账号）的手动已用完标记，恢复显示实际额度。",
    meta=BOTH_META,
)
def clear_quota_exhausted(email: str | None = None) -> types.CallToolResult:
    st, changed = qc.clear_manual_exhausted(email)
    if changed and (email is None or email == st.get("current")):
        st = qc.tick(do_notify=False)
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
    ok = notify.send_toast_async("额度已刷新（测试）", "这是一条额度矩阵测试提醒", sound=cfg.get("notify_sound", True))
    return types.CallToolResult(
        content=[types.TextContent(type="text", text="已发送测试弹窗" if ok else "弹窗发送失败")]
    )


def _poller():
    while True:
        wait = 30.0
        try:
            st = qc.tick(do_notify=True)
            wait = float(st["config"].get("poll_interval", 30))
            nd = qc.next_due(st)
            if nd:
                # 在刷新时刻到来时精确唤醒，保证弹窗不延迟
                wait = min(wait, max(1.0, nd - time.time() + 1.5))
        except Exception as e:  # noqa: BLE001
            qc.log_msg(f"poller error: {e}")
        _WAKE.wait(wait)
        _WAKE.clear()


def main():
    threading.Thread(target=_poller, daemon=True).start()
    mcp.run(transport="stdio")


if __name__ == "__main__":
    main()
