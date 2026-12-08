---
name: quota-matrix
description: 使用「额度监控 (Quota Monitor)」插件。当用户想查看当前或各个 Antigravity 账号的 Gemini 5h/周限实时额度、可用时间线（几点可切哪个账号）、X 负责人 Reset 调研与全账号扩散同步、单账号或全部账号合并的 Token/额度花费与速率时间线、三色额度梯度、平滑燃速 ETA、开关隐私脱敏（防录屏遮挡账号与头像）或切换聚焦/全景视图时使用。
---

# 额度监控 (Quota Monitor)

面向 Google Antigravity 的极简 **Gemini 额度监控、可用时间线与官方 Reset 扩散** MCP App：融合本地只读 `GetUserStatus` 与 `RetrieveUserQuotaSummary({"forceRefresh": true})`，实时同步多账号 Gemini 的 **5h 与 1w 双桶余量**（周限 <= 5% 时自动联动归零 5h 与燃速）；支持跟踪 X 上 `@_mohansolo`（Varun Mohan）发布的全局 Reset 公告并扩散至离线旧账号，以及展开查看 **单账号 / 全部账号合并的 Token、缓存浪费诊断与 5h 水位时间线**。

## 可用工具（server: `quota-matrix_tracker`）

- `open_quota_matrix`：打开「额度监控」极简看板（支持右侧 `aux_pane` 辅助栏与 `global` 全局视图）。
- `refresh_quota_now`：立即向本地 Language Server 强刷当前账号实时 Gemini 5h 与周限额度。
- `research_quota_reset(force, probe_ls, reset_id)`：调研 X 上 `@_mohansolo` 发布的全局 Reset 公告与历史，对比本地三源探测与全部账号待扩散状态。
- `propagate_global_reset(reset_id, force_fetch)`：将官方全局 Gemini Reset 同步扩散至最后活跃早于 Reset 的离线账号，并保留可撤销快照。
- `revert_global_reset_propagation(reset_id)`：撤销尚未切号实测校准的 Reset 扩散，恢复原始配额快照。
- `set_quota_config(poll_interval, theme_mode, sort_mode, view_mode, privacy_mode, timeline_open, timeline_scope, timeline_metric, timeline_token_unit, timeline_range)`：配置后台保底轮询间隔（`5–600s`）、主题、排序、聚焦/全景视图、防录屏脱敏及时间线面板偏好。
- `set_account_meta(email, alias, pinned)`：为指定账号设置备注名称或置顶状态。
- `remove_quota_account(email)`：从本地历史记录中移除指定非当前账号。
