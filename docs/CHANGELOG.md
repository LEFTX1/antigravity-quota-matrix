# Changelog

All notable changes to `antigravity-quota-matrix` are documented in this file.

## [3.5.3] - 2026-12-29

### Added
- **新增 `quota-matrix --statusline` CLI 状态栏（适配 `agy v1.6.5+` `model.quota_bucket`）**：
  - 新增 `rust/src/statusline.rs` 与 `--statusline` / `--statusline-no-color`（支持 `NO_COLOR`）命令行入口：直接读取 `agy v1.6.5` 注入的 `model.quota_bucket`（旧版自动按模型家族回退至最紧启用桶并按最近未来重置打破平局），按 `terminal_width` 自适应输出单行 ANSI 状态栏（模型与思考档位、三档色阶配额与倒计时、次窗口提示、上下文占比、会话花费及低配额 `<20%` 车队切号建议）。
  - 内置零子进程被动额度同步（非阻塞 `<=10ms` 文件锁 + `>=30s` 节流，额度变化 `>=1%` 或切号立即落盘并唤醒悬浮条），安全剥离 Windows PowerShell UTF-8 BOM，任何异常或空输入均退出码 `0` 确保 `agy` 永不禁用状态栏。
  - 设置抽屉新增一键「复制 CLI 状态栏命令」入口，按平台生成 `/statusline "... --statusline"` 配置命令。

### Fixed & Improved
- **全面适配 `agy v1.6.5` 无头刷新、无邮箱登录态与禁用配额桶**：
  - 精确解析配额桶 `disabled: true` 标记（避免将周限触发后 `3p-5h` 的虚拟 `remaining_fraction: 1` 误判为可用额度）；在 `analytics.rs` 中规范化新旧缓存记录并对齐最紧启用桶规则。
  - 兼容 `agy v1.6.5` 静默登录邮箱拉取超时 / 无邮箱会话：当 `agy usage --json` 成功且桌面端统一会话文件 `mtime` 未变更时安全回退更新当前账号（带 `state_lock()` 下二次 TOCTOU 校验防切号串台），否则返回清晰提示而不误判 `logged_out`。
  - 利用 `agy v1.6.5` 无头模式与带 `session_mtime` 校验的登录哨兵缓存复用，减少高频刷新期间冗余 `agy login --status` 子进程拉起。
  - 补全 `Gemini Helium` / `Orchestrator (Helium)` 等模型标签与短别名定价（`constants.rs` / `hud_data.rs`），并修复 `is_suspension_text` 对浮点数中 `403` 子串的误判。
- **修复 `agy` CLI 后台更新完成后同步横幅死循环与悬浮条自愈**：
  - 修复 `updater.rs` 在后台更新完成快照中残留 `update_progress: running/syncing` 及缓存未失效导致的横幅反复轮询死循环。
  - 新增悬浮条自动重拉起防抖（`hud_ctl.rs` / `mcp_stdio.rs`）、DWM cloaked 窗口判定与自动更新期间的拉起抑制锁。
- **净化仪表盘、Reset 调研弹窗与悬浮条（纯 Gemini 视图）**：
  - 移除账号卡片、Reset 调研弹窗与右上角悬浮条中的 GPT / Claude (3P) 配额展示，恢复简洁的 Gemini 燃速/待命提示与平衡双列实测探针网格。

## [3.5.2] - 2026-12-27

### Fixed & Improved
- **修复一键安装/更新 `agy` CLI 超时并支持断点续传与实时进度展示**（[#1](https://github.com/LEFTX1/antigravity-quota-matrix/pull/1)，感谢 `@zh1297846353-byte`）：
  - 下载引擎（`proxy.rs`）为大文件下载新增独立空闲读/写超时策略（15s 连接 / 30s 读 / 15s 写），解除原 `ureq` 180s 总耗时硬上限，解决 ~335 MB Windows `agy.exe` 慢网必超时问题。
  - 更新器（`updater.rs`）升级为 64 KiB 流式分块下载 + HTTP `Range`（`206`/`416`）断点续传（最多 6 次重试，按 SHA-512 缓存于 `%TEMP%\qm_agy_upd_cache`，续传校验失败自动回退从 0 重下）。
  - MCP 服务端（`mcp_stdio.rs`）为 `apply_agy_cli_update` 新增向后兼容的 `background` / `status_only` 异步进度模式与并发去重，彻底规避 MCP 前端 60s `callServerTool` 超时。
  - 前端面板与更新弹窗（`ui/app.js` / `ui/styles.css`）支持 `650ms` 进度轮询（实时展示已下 MB / 下载速度 / 百分比进度条），并将失败诊断与「代理与详情」入口直接外显在主横幅，不再静默吞错。

## [3.5.1] - 2026-12-26

### Performance & Architecture
- **悬浮条零 UIA + 事件驱动贴靠深度优化（`uia_probe.rs` / `hud_win.rs` / `hud_data.rs`）**：
  - 默认启用 **Zero-UIA 模式**（零后台 UIA 线程、零跨进程 `IUIAutomation` 遍历），彻底消除触发 Antigravity/Electron Chromium `AXTree` 导致的主渲染器高 CPU 与流式吐字卡顿（保留 `QUOTA_MATRIX_ENABLE_UIA=1` 环境变量按需回退）。
  - 窗口贴靠升级为 **`SetWinEventHook` 事件驱动**（全局切窗/缩放/最小化 + 仅绑定 Antigravity PID 的移动/改尺寸/标题变更事件）+ **`MsgWaitForMultipleObjects` 零空转消息循环**；消除每 2s 全桌面 `EnumWindows` 扫描，安全心跳降至 `1.5s–2.5s`，数据刷新自适应 `2.5s–10s`，目录重扫 TTL 提至 `30s`。
  - 实测悬浮条稳态空载 CPU 降至 **`0.00%`**、内存由 `~171 MB` 压降至 **`~79 MB`（−53%）**。

## [3.5.0] - 2026-12-26

### Fixed & Hardened (100-Point Audit Remediation)
- **P0 关键缺陷清零**：
  - 修复前端 `snap.error` vs 后端 `snap.last_error` 字段错配，恢复离线/失步/受限诊断横幅及一键更新 `agy` 按钮。
  - 修复右上角浮条遮挡「额度监控」顶栏按钮与窄窗左越界问题；新增顶栏避让开关、标题栏磁吸、右键归位、空闲紧凑收起、`eta`/`next` 可选模块及宿主退出 45s 自动回收。
  - 修复 `theme_mode = "auto"` 时浮条硬锁暗色的问题（联动宿主 `hud_resolved_theme` 并回退 Windows `AppsUseLightTheme`）。
  - 修复可用时间线 `明天 +1` 双重计入今日 `5h` 恢复、50% 边界色档错位、残血号提示、删除确认绑定易变下标 `idx` 导致的误删风险，以及 `render()` 销毁 `#ag-toast`。
  - 修复 `state_lock()` 超时无锁覆盖与非原子 `fs::copy` 风险（升级 OS 原生 `LockFileEx`/`flock`、`MoveFileExW`、`state.json.bak` 滚动备份、坏文件隔离恢复、`conv_accounts` 90d/5000 条滚动清理、UTF-8 换行安全日志截断）。
  - 剥离代理 URL 明文账密（`redact_proxy_url`），支持按目标域名记忆通道、IPv6 loopback 探测与「测试连接」延迟测速。
- **架构并发、算法与安全升级**：
  - MCP 服务端升级为多线程并发分发，彻底消除慢网/CLI 调用阻塞快读与界面偏好；UDP Hook 唤醒增加随机 Token 校验与快路径内联绑定。
  - 燃速引擎升级为 5m 突发 + 30m 平滑双窗衰减模型（解除 `95%/h` 硬截断并加入停用衰减），新增 `1w` 周额日均安全预算、临期周刷优先调度、`third_party` 3P 配额池保留、`stale_synthetic` 标识、12h 接力排班与零可用空窗检测。
  - 新增 5 个 MCP 工具：`get_quota_budget_hint`、`test_proxy_connectivity`、`get_diagnostics_report`、`export_quota_backup`、`import_quota_backup`；`propagate/revert_global_reset` 支持指定 `emails` 局部操作、`banked`/模型范围区分与 ETag 条件抓取。
  - 插件内更新新增事务备份自动回滚、SHA-512 校验入口与浮条平滑重启；补充 `.github/workflows/release.yml` 多平台预编译工作流。
- **体验、无障碍与性能**：
  - 卡片直接外显 `Ultra / Pro` 等级、一键复制邮箱、平衡底部信息条、`3P` 余量、健康状态、多色头像、`>=5` 号搜索与状态筛选。
  - 可用时间线补齐今日周刷、`<2h` 相对倒计时、前缀撞车消歧、点击定位账号卡与「全部 / 仅解锁」筛选；UIA 探测支持中/英文无障碍名称并对非对话页退避缓存。
  - 修复 `Tab` 焦点陷阱双触发/逃逸、`Escape` 双重关闭、设置抽屉外点关闭、时间线点击锁定 hover、`execCommand` 剪贴板回退、键盘快捷键（`R/P/F/T/S`）与焦点提示气泡。
  - `token_log` 默认优先解析紧凑型 `transcript.jsonl` 并定期 GC 孤儿缓存；`cache_diag` 支持 `pricing_override.json` 热覆盖与 `gemini-4-helium` 等新模型定价并降低 Skill/附件前缀变更误报。

## [3.4.0] - 2026-12-13

### Added & Changed
- **官方 `agy` CLI 版本抓取与无弹窗一键更新**：
  - 新增 MCP 工具 `check_agy_cli_update` 与 `apply_agy_cli_update`：自动抓取 Google 官方 `agy` 发布清单与 `agy changelog` 更新日志，支持插件内一键下载、纯 Rust FIPS 180-4 SHA-512 完整性校验、跨进程锁保护原子替换（零 Windows Terminal 弹窗，失败自动回退静默 `agy update`），升级后自动重新同步登录态与实时额度。
  - 更新弹窗升级为「插件 (`quota-matrix`) + 官方 CLI (`agy`)」双卡更新中心，顶栏 `NEW` 徽标与设置面板同步感知两者的版本更新状态。
- **智能多路代理与网络墙自动穿透引擎（`proxy.rs`）**：
  - 全面升级网络通道：按「自定义代理 → 记住的可用通道 → Windows/macOS 系统代理 → 环境变量代理 → 并行探测本机常见代理端口（Clash Verge `7897` / Clash `7890` / v2rayN `10809`/`10808` / sing-box / Surge 等）→ 直连（适配 TUN）」自动择优与故障切换，同时支持在设置与更新弹窗手动配置自定义代理。
  - 所有 `agy` CLI 子进程调用同步注入已验证的活跃代理环境变量并在遇到网络重置/EOF/超时时自动切换通道重试；插件 GitHub 更新与 X Reset 调研同步接入智能代理容灾。
- **登录态失步自愈防线**：
  - 当桌面端大版本更新导致旧版 `agy` CLI 报 `not signed in` 时，自动检测官方新版 CLI：开启「CLI 失步自动更新」（默认开启）时自动完成静默升级与重连恢复，关闭或受阻时在横幅给出明确诊断与「一键更新 agy CLI」快捷按钮；同时监听桌面端统一会话标记变更时间戳，登录后立即唤醒恢复同步。

### Fixed & Refactored
- **悬浮条未同步状态误显旧号修复**：修复 `status_state == "logged_out"` / 离线无当前账号时，右上角悬浮条回退展示列表首号（如旧号 `周限 / 0% 1w`）的问题，改为清晰展示 `未同步` / `需更新` 警示态。
- **全仓冗余代码与死 CSS 清理**：移除 5 处未使用 Rust 辅助函数（`agy_client.rs` / `cache_diag.rs` / `proxy.rs`）、3 处废弃前端绘图函数（`ui/app.js`）及 31 段无引用 CSS 规则（`ui/styles.css`），全 crate 零编译警告。

## [3.3.0] - 2026-12-10

### Added & Changed
- **100% 合规路线 A（官方 `agy` CLI 实时额度同步）**：
  - 彻底移除私有 Language Server RPC（`ls_client.rs`、`RetrieveUserQuotaSummary`、`GetUserStatus`、`RefreshMcpServers`）与后台常驻定时轮询。
  - 全新 `agy_client.rs` 基于官方 `agy usage --json` 与 `agy login --status` 实现真实时精度同步，内置递归防重入守卫（`QUOTA_MATRIX_AGY_PROBE=1`）、Win32 Job Object 零孤儿进程回收、单飞并发锁、`1970-01-01` 纪元校验及 403/ToS 账号受限熔断保护。
  - 新增多号轮转优化：`open_quota_matrix` / `SessionStart` / `Stop` 自动执行轻量切号哨兵检测（切号瞬间破冷却、自动解除旧受限熔断并绑定新账号防归因串台），低余量区间（`1% < 5h < 25%`）自动收紧 Stop Hook 冷却至 60s。
- **Windows 原生右上角零侵入贴靠悬浮条（Floating HUD）**：
  - 新增 `hud_win.rs` / `hud_data.rs` / `hud_ctl.rs` / `uia_probe.rs`（纯本地磁盘 `state.json` + `annotations/*.pbtxt` + `transcript.jsonl`，零私有 RPC），支持自定义外显项（5h/1w/上下文/速度/Token）、500K/1M 尺度与主/侧边对话自动跟随。
- **全组件去冗余瘦身与弹簧微交互升级**：
  - 「可用时间线」将 `今天 / 明天 / 后天 / x天后 · MM/DD` 上移至曲线时间轴节点，卡片彻底瘦身仅保留各账号的 `5h` / `周解` / `周刷` 事件胶囊，空闲日零占位卡片，整体高度压降约 45%。
  - 同步精简账号卡片重复状态徽标（避免与下方进度条重复标注）与双限额折叠条文案，保留 `5h & 1w` 满限自动折叠与弹簧物理过渡。

### Fixed
- **插件 Logo 修复**：恢复根目录 `assets/logo.svg` 并对齐 `plugin.json` 官方路径规范；全 crate 0 编译警告。

## [3.2.0] - 2026-12-06

### Added
- **X 官方 Reset 调研与全账号一键扩散**：
  - 新增 `scripts/quota_matrix/reset_audit.py` 与 MCP 工具 `research_quota_reset`、`propagate_global_reset`、`revert_global_reset_propagation`：自动追踪 Antigravity 负责人 Varun Mohan（`@_mohansolo`）发布的官方全局 Reset 公告与历史记录（`varunreset.com` / `api.fxtwitter.com`，内置本地缓存 `reset_research.json`）。
  - 在 `ls_client.py` 新增三源实测探测（`probe_quota_sources`：对比单飞 `RetrieveUserQuotaSummary`、5m `GetUserStatus` 缓存偏差与 `BankedQuotaReset` 备用重置券）。
  - 结合账号最后活跃时间、本地实测跳变（含早于 X 公告约 `18m+` 的灰度推送检测）与双轨分裂统计，区分「已实测命中 / 已扩散待校准 / 待扩散同步」，支持一键扩散解除离线陈旧锁定、展示 `Reset推算` / `推算已满` 卡片徽标，并支持一键撤回未校准扩散与切号实测后自动转正（`verified_live`）。
- **顶栏 `Reset调研` 快捷入口与专属弹窗**：顶栏新增 `(()) Reset调研` 按钮（存在未同步或待校准账号时高亮提示），点击即打开 X 公告原文与中文摘要、LS 三源探针、全账号对照矩阵及历史全局 Reset 列表。

### Fixed
- **双轨分裂振荡时间线毛刺剥离**：在 `timeline.py`（`_clean_quota_history`）新增全局推送窗口前后 `±3600s` 双轨分裂振荡清洗逻辑，自动平滑同一轮回落中的跨轨锯齿毛刺（如 `0.86 <-> 0.88` 交替回弹），不再误判为多次虚假消耗或重置。

## [3.1.2] - 2026-12-02

### Added
- **缓存异常明细与换号诊断归因**：在 `cache_diag.py` 与 `timeline.py` 中补充 `anomalies` 明细（含换号前/后账号、触发 Prompt 与上下文跳变），在时间线与异常抽屉中呈现精准诊断提示。

### Fixed
- **更新弹窗 Markdown 渲染与完整日志展示**：将更新日志容器由 `<pre>` 升级为结构化 Markdown 渲染器（分区徽标、嵌套列表、行内代码软换行与安全外链），优化 `extract_changelog_section` 按行完整截断并在手动「检查更新」时刷新旧版缓存。

## [3.1.1] - 2026-12-01

### Changed
- **看板信息降噪与双线直观重设计**：
  - 默认「曲线对照」仅画 **2 条清晰对比曲线**（橙红实线实际花费 vs 翠绿虚线理想缓存花费 + 淡红差额阴影），彻底分离「实际vs理论」、「账号接力」与「5h水位」视图，避免多条颜色接近的虚实线互相交叉看不清。
  - 右图移除重叠的冗余平滑重影线，默认显示平滑「实际速率 vs 理想速率」，通过 `[速率对比 | 5h水位]` 一键干净切换，不再与绿虚线混在一起。
  - 合并顶部冗余切换栏（`[有效Token | 含缓存 | 等效$ | 额度%]`），移除中段多层重复文字横幅，将关键结论浓缩进 4 张大字卡片与可点击排查的主要浪费原因卡。

## [3.1.0] - 2026-12-01

### Added & Changed
- **实际消耗 vs 理论缓存命中双曲线拟合诊断**：
  - 按步骤识别用户任务自然上下文增长（`max(0, curr_ctx - prev_ctx)`）与自然重置（Turn 0 / 压缩 / `CHECKPOINT` / TTL 到期），精准剥离非任务负担引起的额外新输入（`waste_in`）与费用浪费（`waste_usd`），严格保证 `实际 == 理论 + 浪费`。
  - 自动归类 5 类缓存未命中根因：`model_switch`（Orchestrator 切模型掉缓存）、`idle_ttl_300s`（5m–1h 闲置过期）、`boundary_cut`（前缀重切）、`cold_reload`（整段冷重装）与 `cache_evict`（服务端高频驱逐），并计算 5 步滚动突发倍率 `M5`。
  - 在「双曲线对照」图表中保留 `v3.0.0` 账号接力、时段波峰与 `5h` 水位线同时，支持 `[理论对照]` 开关叠加绿色虚线理论曲线、红色浪费差值阴影、`14d/30d` 窗口及 `[自动 | 分桶 | 按天]` 粒度切换。
- **可展开每日账号 Token 明细（`账号每日明细`）**：
  - 支持全船队合并、每个独立账号与「未归属历史」手风琴展开至本地 `YYYY-MM-DD` 日历天（`7/14/30 天`），展示四段构成条（健康新增 / 输出 / 缓存 / 浪费）、Top 模型与根因，并支持一键或逐个认领未归属历史对话。
- **差距最大对话与 Prompt 取证（`异常对话与 Prompt`）**：
  - 按节省/浪费金额排行 Top 异常对话，支持按根因筛选、按对话绑定的 Hook 精确归因与手动改绑，点击展开步骤级实际 vs 理论 Sparkline 与涉及的用户 `<USER_REQUEST>` Prompt 明细（隐私脱敏模式下自动隐藏正文）。
- **设置面板新增计价口径与 TTL 开关**：支持 `12/01` Promo / 正式定价切换及 `5m 严格 / 1h 告警` 缓存判定窗口配置。

## [3.0.0] - 2026-12-01

### Added & Changed
- **保留现有多维度能力同时重设计「高价值决策型」双图体系**：
  - **左图升级为「账号接力与累计曲线」（一键切换 `[接力累计 | 时段波峰]`）**：不再画与右图同形的重复波形，多账号模式下直接绘制总累计曲线及 Top 活跃账号各自的彩色累计接力曲线，一眼看清何时切号接棒、谁扛了多少输出；单账号或切换「时段波峰」则完整保留平滑时段波动视图。
  - **右图叠加「5h 额度剩余水位线 (%)」（右轴独立刻度，支持 `[5h 水位]` 开关）**：基于账户历史与在线采样记录自动切分 5h 重置周期，直接在消耗速率波形上叠加各账号真实的 `100% ↘ 0%` 掉电与冷却回血轨迹，直观对照“高燃速爆发如何拉低 5h 额度”。
  - **耐烧效能与缓存效率洞察**：新增 `5h 满额耐烧效能`（每 `100%` 5h 额度等效消耗 Token / `$`）、`Cache 命中率`、活跃时长、账号接力次数及顶部单行智能摘要条；悬停读数同步展示对应时段各账号 `5h 水位` 余量。

## [2.3.0] - 2026-12-01

### Changed
- **双面板高精度连续平滑曲线重设计（`100x` 曲线升级）**：
  - **自然无省略号 X 轴**：完全移除中间竖向灰色遮挡柱、`···` 胶囊及底部 `···` 省略号，保持一条完整自然的水平基准轴线与刻度短线，直接通过活跃采样点的疏密排布与跳动时间戳标注（如 `22:30 -> 19:00`）呈现非线性时间跨度。
  - **高分辨率分钟级采样与高斯趋势平滑**：`1h / 6h / 24h / 7d` 时间窗口分别加密至 `60s / 300s / 600s / 3600s` 细粒度采样，配合高斯平滑滤波在保留长空闲零基线的同时消除单步锯齿，使真实工作波形舒展流畅。
  - **双曲线协同视觉与多账号色调渐变**：左图由粗犷柱状块彻底升级为「时段消耗平滑面积曲线（按时段主耗账号动态平滑渐变着彩）+ 累计消耗平滑趋势虚线」，右图呈现高精度瞬时速率波形、均值参考线、峰值光晕标点与双图联动悬停追踪圆点。
  - **整数倍优雅 Y 轴刻度**：采用 `niceAxis` 自适应步长，告别 `7.81M` / `3.9M` 等生硬小数刻度。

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
