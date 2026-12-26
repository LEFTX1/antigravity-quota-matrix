---
name: quota-matrix
description: 使用「额度监控 (Quota Monitor)」插件。当用户想查看当前或各个 Antigravity 账号的 Gemini 5h/周限实时额度、可用时间线（几点可切哪个账号）、X 负责人 Reset 调研与全账号扩散同步、单账号或全部账号合并的 Token/额度花费与速率时间线、三色额度梯度、平滑燃速 ETA、开关隐私脱敏（防录屏遮挡账号与头像）或切换聚焦/全景视图时使用。
---

# 额度监控 (Quota Monitor)

面向 Google Antigravity 的极简 **Gemini 额度监控、可用时间线与官方 Reset 扩散** MCP App：通过官方文档化的 **`agy usage --json` + `agy login --status`**（无私有内部 RPC、无空闲盲目空转、仅在任务运行中按间隔自动同步 / 对话结束 / 到点回血 / 开面板 / 手动触发），实时记录多账号 Gemini 的 **5h 与 1w 双桶余量**（周限 <= 5% 时自动联动归零 5h 与燃速）；支持跟踪 X 上 `@_mohansolo`（Varun Mohan）发布的全局 Reset 公告并扩散至离线旧账号，以及展开查看 **单账号 / 全部账号合并的 Token、缓存浪费诊断与 5h 水位时间线**。

## 可用工具（server: `quota-matrix_tracker`）

- `open_quota_matrix`：打开「额度监控」极简看板（支持右侧 `aux_pane` 辅助栏与 `global` 全局视图；瞬时渲染并在需要时异步通过官方 `agy` CLI 刷新）。
- `refresh_quota_now`：立即通过官方 `agy usage --json` 同步当前账号实时 Gemini 5h 与周限额度。
- `research_quota_reset(force, probe_ls, reset_id)`：调研 X 上 `@_mohansolo` 发布的全局 Reset 公告与历史，对比官方 `agy` CLI 实时额度与全部账号待扩散状态。
- `propagate_global_reset(reset_id, force_fetch)`：将官方全局 Gemini Reset 同步扩散至最后活跃早于 Reset 的离线账号，并保留可撤销快照。
- `revert_global_reset_propagation(reset_id)`：撤销尚未切号实测校准的 Reset 扩散，恢复原始配额快照。
- `set_quota_config(poll_interval, theme_mode, sort_mode, view_mode, privacy_mode, timeline_open, timeline_scope, timeline_metric, timeline_token_unit, timeline_range)`：配置活跃任务轮询与 Stop Hook 同步冷却间隔（`0` = 仅手动，`60–1800s`，低余量或周限 `<15%` 自动缩至 `60s`）、主题、排序、聚焦/全景视图、防录屏脱敏及时间线面板偏好。
- `set_account_meta(email, alias, pinned)`：为指定账号设置备注名称或置顶状态。
- `remove_quota_account(email)`：从本地历史记录中移除指定非当前账号。
- `get_quota_budget_hint`：轻量只读自检当前 5h/1w 余量、突发燃速、预计可用分钟数及多代理并发安全性。
- `test_proxy_connectivity(proxy_url)`：测试当前或自定义代理访问连通性与延迟。
- `get_diagnostics_report`：获取 `agy` 版本/路径冲突、代理路由、UDP 端口、状态/缓存体积与最近脱敏日志。
- `export_quota_backup(include_history, redact)` / `import_quota_backup(backup)`：导出/合并导入本地多账号配置备份。
