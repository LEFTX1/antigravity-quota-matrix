---
name: quota-matrix
description: 使用「额度监控 (Quota Monitor)」插件。当用户想查看当前或各个 Antigravity 账号的 Gemini 模型额度、燃速 ETA、智能切号调度建议、刷新倒计时、手动标注 5h 或周额度用完（距刷新 day/h）、切换聚焦/全景视图、设置账号备注置顶或开关刷新/低额度弹窗提醒时使用。
---

# 额度监控 (Quota Monitor)

面向 Google Antigravity 的极简 **Gemini 额度监控**看板：融合本机 Language Server 的 `GetUserStatus` 与 `RetrieveUserQuotaSummary`（只读），专注追踪各账号 **Gemini（含 Orchestrator）** 的 5h 与每周（Weekly）双桶真实余量，并通过对话生命周期 Hook 即时拉取、配合低频后台保底与到期闹钟发送 Windows Toast 提醒。

## 可用工具（server: `quota-matrix_tracker`）

- `open_quota_matrix`：打开「额度监控」极简看板（支持右侧辅助栏 `aux_pane` 聚焦当前账号与左侧栏全景看板）。
- `refresh_quota_now`：立即读取当前登录账号的 Gemini 额度并更新快照。
- `set_quota_config(notify_on_reset, notify_on_switch, notify_on_low, low_threshold, notify_sound, poll_interval, theme_mode, sort_mode, view_mode)`：配置提醒弹窗、低额阈值、轮询周期与界面主题/排序/视图（`focus` | `all`）。
- `set_account_meta(email, alias, pinned)`：为指定账号设置备注名称或置顶状态。
- `mark_quota_exhausted(email)` / `clear_quota_exhausted(email)`：手动标记/取消指定账号的 Gemini 5h 额度已用完。
- `mark_weekly_exhausted(email, days, hours)` / `clear_weekly_exhausted(email)`：手动标注/取消指定账号的一周额度已用完，并设置距下一次刷新的天数与小时数。
- `send_quota_test_notification`：发送测试弹窗。

## 核心机制说明

- **5h 与周限双桶实时对齐**：优先采用 `RetrieveUserQuotaSummary` 的 `gemini-5h` 与 `gemini-weekly` 分桶，与设置页 Models & Usage 保持 1:1 一致；周限耗尽时自动识别并展示周刷新倒计时。
- **Hook 驱动 + 低频保底**：配置 `SessionStart`、`PreInvocation`、`PostInvocation`、`Stop` Hook 在每次发消息与模型响应后即时同步（带 1.2s–2.5s 防抖），后台低频保底轮询（默认 30s）兼顾到期准点弹窗。
- **聚焦与全景双视图**：顶部一键切换「聚焦」（仅展示当前活跃账号 + 备用提示）与「全景」（多账号对比、算力汇总、恢复时间轴与调度建议）。
