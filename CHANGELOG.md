# Changelog

All notable changes to `antigravity-quota-matrix` are documented in this file.

## [2.2.2] - 2026-12-01

### Fixed
- **更新后自动热重载 MCP Server**：`apply_plugin_update` 与 `install.ps1` / `install.sh` 在更新插件后自动触发 Antigravity Language Server 的 `RefreshMcpServers`，避免旧进程驻留导致 `tool "check_plugin_update" not found` 等报错。
- **进程级重载状态追踪**：通过 `applied_by_pid` 与启动版本 `BOOT_VERSION` / `server_version` 校验，重启后自动清理过期的 `待重载` 缓存标记，并在后端未重载时展示清晰友好的中文指引。

## [2.2.1] - 2026-12-01

### Changed
- **消耗与速率时间线升级为连续平滑曲线 + 非线性 X 轴**：移除旧版图表中央的黑色打断胶囊块与分段折线，采用过冲抑制的单调三次样条曲线（Monotone Cubic Spline）绘制端到端连续累计曲线、连续速率曲线与面积渐变；长空闲时段仍保留在 X 轴底部 `···` 非线性压缩标注及悬浮明细，兼顾连续视觉趋势与高信息密度。

## [2.2.0] - 2026-12-01

### Added
- **GitHub 版本检测与 `NEW` 新版徽标**：顶栏与设置面板新增「检查更新」入口；当远端存在更高版本时，顶栏紧凑亮起渐变 `NEW` 徽标，弹窗支持展示版本对比、更新摘要、一键复制安装命令与插件内安全更新（保留 `data/` 用户数据）。
- **宿主 `PLUGIN_DATA` 持久化兼容**：`get_data_dir()` 兼容 `PLUGIN_DATA` 环境变量并自动平滑迁移旧 `data/state.json`，避免 `agy plugin install` 覆盖升级时丢失本地记录。

## [2.1.0] - 2026-11-30

### Added
- **消耗与速率时间线空闲折叠 (`···`)**：连续 `>= 4` 个零消耗桶自动折叠为紧凑 `···` 空闲间隙列并支持悬浮/点击查看起止时段与累计汇总。
- **工程化模块重构与跨宽度溢出防护**：拆分为 `quota_matrix/{constants,storage,ls_client,analytics,timeline,token_log}`，并通过 `220px–1080px` 无溢出与无重叠校验。
