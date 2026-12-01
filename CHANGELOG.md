# Changelog

All notable changes to `antigravity-quota-matrix` are documented in this file.

## [2.2.0] - 2026-12-01

### Added
- **GitHub 版本检测与 `NEW` 新版徽标**：顶栏与设置面板新增「检查更新」入口；当远端存在更高版本时，顶栏紧凑亮起渐变 `NEW` 徽标，弹窗支持展示版本对比、更新摘要、一键复制安装命令与插件内安全更新（保留 `data/` 用户数据）。
- **宿主 `PLUGIN_DATA` 持久化兼容**：`get_data_dir()` 兼容 `PLUGIN_DATA` 环境变量并自动平滑迁移旧 `data/state.json`，避免 `agy plugin install` 覆盖升级时丢失本地记录。

## [2.1.0] - 2026-11-30

### Added
- **消耗与速率时间线空闲折叠 (`···`)**：连续 `>= 4` 个零消耗桶自动折叠为紧凑 `···` 空闲间隙列并支持悬浮/点击查看起止时段与累计汇总。
- **工程化模块重构与跨宽度溢出防护**：拆分为 `quota_matrix/{constants,storage,ls_client,analytics,timeline,token_log}`，并通过 `220px–1080px` 无溢出与无重叠校验。
