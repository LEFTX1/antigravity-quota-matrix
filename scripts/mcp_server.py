"""FastMCP stdio server exposing Antigravity Quota Monitor tools and UI resource."""
from __future__ import annotations

import os
import sys
import threading
import time
from typing import Any

from mcp import types
from mcp.server.fastmcp import FastMCP

SCRIPT_DIR = os.path.dirname(os.path.abspath(__file__))
PLUGIN_ROOT = os.path.dirname(SCRIPT_DIR)
if SCRIPT_DIR not in sys.path:
    sys.path.insert(0, SCRIPT_DIR)

import quota_core as qc  # noqa: E402
from quota_matrix import updater as qm_updater  # noqa: E402

UI_HTML_PATH = os.environ.get("QUOTA_MATRIX_HTML") or os.path.join(PLUGIN_ROOT, "ui", "app.html")
APP_URI = "ui://quota-matrix/app.html"
SERVER_VERSION = str(qm_updater.BOOT_VERSION or qm_updater.read_local_manifest(PLUGIN_ROOT).get("version") or "").strip()

PANE_META: dict[str, Any] = {
    "ui": {"resourceUri": APP_URI},
    "com.google.antigravity/ui": {
        "entrypoints": [
            {"type": "aux_pane", "title": "额度监控"},
            {"type": "global", "title": "额度监控"},
        ]
    },
}
APP_ONLY_META: dict[str, Any] = {"ui": {"visibility": ["app"]}}
BOTH_META: dict[str, Any] = {"ui": {"visibility": ["model", "app"]}}

mcp = FastMCP("quota-matrix")
_WAKE = threading.Event()


def _result(st: dict[str, Any] | None = None) -> types.CallToolResult:
    snap = qc.get_snapshot(st)
    if SERVER_VERSION:
        snap["server_version"] = SERVER_VERSION
    return types.CallToolResult(
        content=[types.TextContent(type="text", text=qc.summary_text(snap))],
        structuredContent=snap,
    )


@mcp.resource(
    APP_URI,
    name="额度监控看板",
    description="多账号 Antigravity Gemini 5h/1w 额度、可用时间线与解锁倒计时看板。",
    mime_type="text/html;profile=mcp-app",
    meta={"ui": {"prefersBorder": False}},
)
def app_html() -> str:
    """Serve the self-contained bundled MCP App HTML page."""
    with open(UI_HTML_PATH, "r", encoding="utf-8") as f:
        return f.read()


@mcp.tool(
    name="open_quota_matrix",
    title="打开额度监控",
    description="打开多账号 Antigravity Gemini 额度监控看板（可用时间线、三色梯度与双额解锁倒计时）。",
    meta=PANE_META,
)
def open_quota_matrix() -> types.CallToolResult:
    """Open the quota dashboard, refreshing live data if state is older than 1.5s."""
    st = qc.load_state()
    if st.get("connected") and (time.time() - float(st.get("last_poll") or 0)) <= 1.5:
        _WAKE.set()
        return _result(st)
    try:
        st = qc.tick(force_refresh=True)
    except TimeoutError:
        st = qc.load_state()
    _WAKE.set()
    return _result(st)


@mcp.tool(
    name="get_quota_snapshot",
    title="获取额度快照",
    description="供界面轮询：返回全部账号 Gemini 5h/1w 实时额度、可用性与平滑燃速。",
    meta=APP_ONLY_META,
)
def get_quota_snapshot() -> types.CallToolResult:
    """Return latest structured snapshot for UI polling with 15s cloud refresh throttling."""
    st = qc.load_state()
    age = time.time() - float(st.get("last_poll") or 0)
    if age >= 3.0:
        try:
            # 常规轮询每 15s 强刷一次云端，兼顾实时性与限流保护
            st = qc.tick(force_refresh=(age >= 15.0))
        except TimeoutError:
            pass
    return _result(st)


@mcp.tool(
    name="get_usage_timeline",
    title="获取消耗与速率时间线",
    description="供界面拉取指定账号或全部账号合并的实际/理论 Token 曲线、消耗速率及 5h 水位时间线。",
    meta=APP_ONLY_META,
)
def get_usage_timeline(
    scope: str = "all",
    metric: str = "tokens",
    token_unit: str = "fresh",
    range_key: str = "24h",
    granularity: str = "auto",
) -> types.CallToolResult:
    """Build and return spend & rate timeline series for the expanded timeline drawer."""
    st = qc.load_state()
    tl = qc.build_usage_timeline(
        st,
        scope=scope,
        metric=metric,
        token_unit=token_unit,
        range_key=range_key,
        granularity=granularity,
    )
    return types.CallToolResult(
        content=[types.TextContent(type="text", text=f"timeline:{tl['scope']}:{tl['metric']}:{tl['range_key']}")],
        structuredContent=tl,
    )


@mcp.tool(
    name="get_account_daily_breakdown",
    title="获取账号每日消耗明细",
    description="供界面拉取全船队合并与每个账号可展开的每日 Token 消耗、理论曲线对比与缓存浪费明细。",
    meta=APP_ONLY_META,
)
def get_account_daily_breakdown(
    days: int = 14,
    scope: str = "all",
) -> types.CallToolResult:
    """Build per-account expandable daily breakdown and unattributed conversation list."""
    st = qc.load_state()
    mat = qc.build_account_daily_matrix(st, days=days, scope=scope)
    return types.CallToolResult(
        content=[types.TextContent(type="text", text=f"daily:{mat['days']}d:{len(mat['accounts'])}accts")],
        structuredContent=mat,
    )


@mcp.tool(
    name="get_cache_gap_report",
    title="获取缓存异常差距榜",
    description="供界面拉取实际消耗与理论缓存命中曲线差距最大的对话任务排行榜及根因归类。",
    meta=APP_ONLY_META,
)
def get_cache_gap_report(
    scope: str = "all",
    range_key: str = "7d",
    cause_filter: str = "all",
    limit: int = 25,
) -> types.CallToolResult:
    """Build ranked top-gap conversation report for cache waste investigation."""
    st = qc.load_state()
    rep = qc.build_gap_leaderboard(
        st,
        scope=scope,
        range_key=range_key,
        cause_filter=cause_filter,
        limit=limit,
    )
    return types.CallToolResult(
        content=[types.TextContent(type="text", text=f"gaps:{rep['scope']}:{len(rep['conversations'])}")],
        structuredContent=rep,
    )


@mcp.tool(
    name="get_conversation_gap_detail",
    title="获取单对话缓存取证与Prompt明细",
    description="供界面拉取单个对话任务每步实际vs理论走势及涉及的用户 <USER_REQUEST> Prompt。",
    meta=APP_ONLY_META,
)
def get_conversation_gap_detail(cid: str) -> types.CallToolResult:
    """Return step-level forensic trace and <USER_REQUEST> prompts for one conversation."""
    st = qc.load_state()
    detail = qc.build_conversation_gap_detail(cid, st=st)
    if not detail.get("found"):
        return types.CallToolResult(
            isError=True,
            content=[types.TextContent(type="text", text=f"找不到对话记录：{cid}")],
        )
    return types.CallToolResult(
        content=[types.TextContent(type="text", text=f"conv:{cid[:8]}:{len(detail.get('steps') or [])}steps")],
        structuredContent=detail,
    )


@mcp.tool(
    name="set_conversation_account",
    title="补认历史对话归属账号",
    description="将一个或多个历史对话（包括未归属对话）绑定到指定账号或清除手动绑定。",
    meta=APP_ONLY_META,
)
def set_conversation_account(cids: list[str], email: str) -> types.CallToolResult:
    """Assign manual account overrides for one or more conversation IDs."""
    try:
        res = qc.set_conversation_account(cids, email)
    except Exception as exc:  # noqa: BLE001
        return types.CallToolResult(isError=True, content=[types.TextContent(type="text", text=str(exc))])
    return types.CallToolResult(
        content=[types.TextContent(type="text", text=f"已更新 {res['updated']} 个对话的账号归属")],
        structuredContent=res,
    )


@mcp.tool(
    name="refresh_quota_now",
    title="立即强刷当前账号额度",
    description="立即从云端强刷当前登录账号的最新 Gemini 5h 与周限额度。",
    meta=BOTH_META,
)
def refresh_quota_now() -> types.CallToolResult:
    """Force-refresh current account quotas from Language Server."""
    st = qc.tick(force_refresh=True)
    _WAKE.set()
    return _result(st)


@mcp.tool(
    name="set_quota_config",
    title="配置轮询与界面偏好",
    description="调整轮询间隔（5–600秒）、主题、排序、视图、隐私脱敏、计价口径及缓存诊断阈值等偏好。",
    meta=BOTH_META,
)
def set_quota_config(
    poll_interval: int | None = None,
    theme_mode: str | None = None,
    sort_mode: str | None = None,
    view_mode: str | None = None,
    privacy_mode: bool | None = None,
    timeline_open: bool | None = None,
    timeline_scope: str | None = None,
    timeline_metric: str | None = None,
    timeline_token_unit: str | None = None,
    timeline_range: str | None = None,
    timeline_granularity: str | None = None,
    timeline_subtab: str | None = None,
    timeline_show_theo: bool | None = None,
    pricing_mode: str | None = None,
    cache_ttl_sec: int | None = None,
) -> types.CallToolResult:
    """Persist configuration updates and wake background poller."""
    qc.update_config(
        poll_interval=poll_interval,
        theme_mode=theme_mode,
        sort_mode=sort_mode,
        view_mode=view_mode,
        privacy_mode=privacy_mode,
        timeline_open=timeline_open,
        timeline_scope=timeline_scope,
        timeline_metric=timeline_metric,
        timeline_token_unit=timeline_token_unit,
        timeline_range=timeline_range,
        timeline_granularity=timeline_granularity,
        timeline_subtab=timeline_subtab,
        timeline_show_theo=timeline_show_theo,
        pricing_mode=pricing_mode,
        cache_ttl_sec=cache_ttl_sec,
    )
    _WAKE.set()
    return _result()


@mcp.tool(
    name="save_ui_prefs",
    title="保存界面视觉与排序偏好",
    description="持久化前端主题模式、视图模式、隐私脱敏、时间线与缓存对照诊断偏好。",
    meta=APP_ONLY_META,
)
def save_ui_prefs(
    theme_mode: str | None = None,
    sort_mode: str | None = None,
    view_mode: str | None = None,
    privacy_mode: bool | None = None,
    timeline_open: bool | None = None,
    timeline_scope: str | None = None,
    timeline_metric: str | None = None,
    timeline_token_unit: str | None = None,
    timeline_range: str | None = None,
    timeline_granularity: str | None = None,
    timeline_subtab: str | None = None,
    timeline_show_theo: bool | None = None,
    pricing_mode: str | None = None,
    cache_ttl_sec: int | None = None,
) -> types.CallToolResult:
    """Save UI visual preferences triggered directly from toolbar buttons."""
    cfg = qc.update_config(
        theme_mode=theme_mode,
        sort_mode=sort_mode,
        view_mode=view_mode,
        privacy_mode=privacy_mode,
        timeline_open=timeline_open,
        timeline_scope=timeline_scope,
        timeline_metric=timeline_metric,
        timeline_token_unit=timeline_token_unit,
        timeline_range=timeline_range,
        timeline_granularity=timeline_granularity,
        timeline_subtab=timeline_subtab,
        timeline_show_theo=timeline_show_theo,
        pricing_mode=pricing_mode,
        cache_ttl_sec=cache_ttl_sec,
    )
    return types.CallToolResult(
        content=[
            types.TextContent(
                type="text",
                text=(
                    f"已保存偏好：theme={cfg.get('theme_mode')} "
                    f"view={cfg.get('view_mode')} sort={cfg.get('sort_mode')} "
                    f"privacy={cfg.get('privacy_mode')}"
                ),
            )
        ],
        structuredContent=cfg,
    )


@mcp.tool(
    name="set_account_meta",
    title="设置账号备注与置顶",
    description="为指定账号设置自定义备注名称（alias）或置顶状态（pinned）。",
    meta=BOTH_META,
)
def set_account_meta(
    email: str,
    alias: str | None = None,
    pinned: bool | None = None,
) -> types.CallToolResult:
    """Set custom display alias or pin state on a tracked account."""
    try:
        st = qc.set_account_meta(email, alias=alias, pinned=pinned)
    except Exception as exc:  # noqa: BLE001
        return types.CallToolResult(isError=True, content=[types.TextContent(type="text", text=str(exc))])
    return _result(st)


@mcp.tool(
    name="remove_quota_account",
    title="删除账号记录",
    description="从监控面板删除某个账号的历史记录（不影响账号本身）。",
    meta=APP_ONLY_META,
)
def remove_quota_account(email: str) -> types.CallToolResult:
    """Remove a non-active account record from local storage."""
    qc.remove_account(email)
    return _result()


@mcp.tool(
    name="check_plugin_update",
    title="检查插件版本更新",
    description="检查 GitHub 仓库是否存在新版本，用于界面展示 NEW 徽标与更新说明。",
    meta=APP_ONLY_META,
)
def check_plugin_update(force: bool = False) -> types.CallToolResult:
    """Check remote GitHub plugin.json for newer versions."""
    info = qc.check_plugin_update(force=bool(force))
    txt = (
        f"发现新版 v{info.get('latest_version')}（当前 v{info.get('current_version')}）"
        if info.get("has_update")
        else f"当前版本 v{info.get('current_version')}"
    )
    return types.CallToolResult(
        content=[types.TextContent(type="text", text=txt)],
        structuredContent=info,
    )


@mcp.tool(
    name="apply_plugin_update",
    title="一键安装插件更新",
    description="从 GitHub 拉取最新插件文件并安全替换本地插件文件（严格保留 data/ 用户数据）。",
    meta=APP_ONLY_META,
)
def apply_plugin_update() -> types.CallToolResult:
    """Download and apply the latest plugin version from GitHub while preserving data/."""
    res = qc.apply_plugin_update()
    return types.CallToolResult(
        isError=not bool(res.get("ok")),
        content=[types.TextContent(type="text", text=str(res.get("message") or res.get("error") or ""))],
        structuredContent=res,
    )


def _poller() -> None:
    while True:
        wait = 30.0
        try:
            st = qc.tick(force_refresh=True)
            wait = float(st["config"].get("poll_interval", 30))
        except TimeoutError as exc:
            qc.log_msg(f"poller lock timeout: {exc}")
            wait = 3.0
        except Exception as exc:  # noqa: BLE001
            qc.log_msg(f"poller error: {exc}")
        _WAKE.wait(wait)
        _WAKE.clear()


def main() -> None:
    """Start the background fallback poller and run FastMCP stdio server."""
    threading.Thread(target=_poller, daemon=True).start()
    mcp.run(transport="stdio")


if __name__ == "__main__":
    main()
