---
name: quota-matrix
description: 使用「额度监控 (Quota Monitor)」插件。当用户想查看当前或各个 Antigravity 账号的 Gemini 5h/周限实时额度、双时间线恢复进度、燃速 ETA、智能切号建议、开关隐私脱敏（遮挡用户名与头像防录屏泄露）或切换聚焦/全景视图时使用。
---

# 额度监控 (Quota Monitor)

面向 Google Antigravity 的全自动、极简 **Gemini 额度监控**看板：融合 `GetUserStatus` 与 `RetrieveUserQuotaSummary({"forceRefresh": true})`，全自动 1:1 实时同步各账号 Gemini 的 **5h 与 1week 双桶余量**，配合独立双时间线视图、对话生命周期 Hook 即时拉取以及**一键隐私脱敏模式**。

## 可用工具（server: `quota-matrix_tracker`）

- `open_quota_matrix`：打开「额度监控」极简看板（支持右侧辅助栏聚焦当前账号与左侧全局全景视图）。
- `refresh_quota_now`：立即强刷当前登录账号的实时 Gemini 5h 与周限额度。
- `set_quota_config(poll_interval, theme_mode, sort_mode, view_mode, privacy_mode)`：调整后台保底轮询周期、主题、排序、聚焦/全景视图与隐私脱敏模式。
- `set_account_meta(email, alias, pinned)`：为指定账号设置自定义备注或置顶状态。
