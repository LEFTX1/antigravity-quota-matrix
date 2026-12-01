---
name: quota-matrix
description: 使用「额度监控 (Quota Monitor)」插件。当用户想查看当前或各个 Antigravity 账号的 Gemini 5h/周限实时额度、可用时间线（几点可切哪个账号）、单账号或全部账号合并的 Token/额度花费与速率时间线、三色额度梯度、平滑燃速 ETA、开关隐私脱敏（防录屏遮挡账号与头像）或切换聚焦/全景视图时使用。
---

# 额度监控 (Quota Monitor)

面向 Google Antigravity 的极简 **Gemini 额度监控与可用时间线** MCP App：融合本地只读 `GetUserStatus` 与 `RetrieveUserQuotaSummary({"forceRefresh": true})`，实时同步多账号 Gemini 的 **5h 与 1w 双桶余量**（周限 <= 5% 时自动联动归零 5h 与燃速），并支持展开查看 **单账号 / 全部账号合并的 Token 与额度消耗时间线及速率时间线**。

## 可用工具（server: `quota-matrix_tracker`）

- `open_quota_matrix`：打开「额度监控」极简看板（支持右侧 `aux_pane` 辅助栏与 `global` 全局视图）。
- `refresh_quota_now`：立即向本地 Language Server 强刷当前账号实时 Gemini 5h 与周限额度。
- `set_quota_config(poll_interval, theme_mode, sort_mode, view_mode, privacy_mode, timeline_open, timeline_scope, timeline_metric, timeline_token_unit, timeline_range)`：配置后台保底轮询间隔（`5–600s`）、主题、排序、聚焦/全景视图、防录屏脱敏及时间线面板偏好。
- `set_account_meta(email, alias, pinned)`：为指定账号设置备注名称或置顶状态。
- `remove_quota_account(email)`：从本地历史记录中移除指定非当前账号。
