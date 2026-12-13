<div align="center">

<img src="docs/assets/logo.svg" width="84" height="84" alt="Antigravity 额度监控 Logo" />

# Antigravity 额度监控 (Quota Monitor)

> **面向 Google Antigravity 的极简 Gemini 多账号额度监控、X 官方 Reset 扩散与缓存浪费诊断看板（MCP App）**
>
> Available-at Time Rail · 3-Tier Gradient (`Green / Yellow / Red`) · `@_mohansolo` Global Reset Research & Propagation · Actual vs Theoretical Cache Dual-Curves · Prompt Forensics · Privacy Masking

</div>

---

## 一句话发送给 Antigravity 安装它 · One-Prompt Install

打开 **Google Antigravity** 对话框，直接把下面这句话发给它，自动完成拉取、编译原生 Rust 插件、热重载并打开面板：

```text
帮我安装 Google Antigravity 插件 https://github.com/LEFTX1/antigravity-quota-matrix ，装完后重载插件并帮我打开「额度监控」面板。
```

**English:**

```text
Install the Google Antigravity plugin https://github.com/LEFTX1/antigravity-quota-matrix, reload it, and open the Quota Monitor panel.
```

---

## 实机界面预览 · Visual Preview

<p align="center">
  <img src="docs/assets/preview-overview.png" alt="Antigravity Quota Monitor v3.2.0 Overview Dashboard" width="100%" />
</p>

<p align="center">
  <img src="docs/assets/preview-reset-research.png" alt="X Global Reset Research and All-Account Propagation Modal" width="100%" /><br />
  <sub><strong>🔭 X 官方 Reset 调研 &amp; 全账号一键扩散（v3.2.0）</strong><br />追踪 <code>@_mohansolo</code> 全局 Reset 公告与历史记录 · 对比本地三源探测与各号实测命中/双轨分裂状态 · 一键扩散离线旧号并支持随时撤回</sub>
</p>

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/assets/preview-timeline.png" alt="Actual vs Theoretical Cache Dual-Curves & 5h Waterline" width="100%" /><br />
      <sub><strong>📈 实际 vs 理论缓存双曲线 &amp; 5h 额度水位</strong><br />剥离切模型/冷重装/超 5m TTL 浪费 · 一键切换速率对比与 5h 额度剩余水位线</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/assets/preview-cache-diag.png" alt="Inline Anomaly Hover & Prompt Forensics Drawer" width="100%" /><br />
      <sub><strong>🔍 点击异常标记直出 Prompt 逐轮取证</strong><br />定位掉缓存根因与美元浪费估算 · 展开对应对话标题、上下文跳变与触发 Prompt</sub>
    </td>
  </tr>
  <tr>
    <td align="center" colspan="2">
      <img src="docs/assets/preview-focus-privacy.png" alt="Focus Light View and Privacy Masking Mode" width="100%" /><br />
      <sub><strong>🌗 窄栏聚焦（暖白主题） &amp; 一键防录屏隐私脱敏</strong><br />侧边栏紧凑聚焦当前/推荐接力号 · 脱敏模式彻底隐藏邮箱与头像，同时清晰标注 <code>Reset推算</code> 待校准账号</sub>
    </td>
  </tr>
</table>

---

## 命令行极速安装 / CLI Install

#### Windows (PowerShell)

```powershell
irm https://raw.githubusercontent.com/LEFTX1/antigravity-quota-matrix/main/scripts/install.ps1 | iex
```

#### macOS / Linux (Bash)

```bash
curl -fsSL https://raw.githubusercontent.com/LEFTX1/antigravity-quota-matrix/main/scripts/install.sh | bash
```

#### Antigravity CLI (`agy`)

```bash
agy plugin install https://github.com/LEFTX1/antigravity-quota-matrix
cargo build --release --manifest-path ~/.gemini/config/plugins/quota-matrix/rust/Cargo.toml
```

> **纯原生 Rust 二进制（零 Python 依赖）**，安装与升级均会保留本地 `~/.gemini/config/plugins/quota-matrix/data/state.json`。安装后在 Antigravity **Customizations > Installed** 重载插件或重启客户端即可生效。

---

## 核心特性 / Features

- **X 全局 Reset 调研与全账号一键扩散（v3.2.0）**：
  - 顶栏内置 **Reset调研** 入口（当检测到未同步或待校准账号时自动高亮指示点），按需查询 Antigravity 负责人 Varun Mohan（[`@_mohansolo`](https://x.com/_mohansolo)）发布的官方全局 Reset 公告、间隔统计与历史记录。
  - 自动关联官方 `agy usage --json` 实时探针与全部历史账号状态，精准识别官方先于 X 公告推全的灰度起点以及双轨分裂轮数。
  - 支持将全局 Gemini Reset 一键扩散至离线陈旧/旧周限锁定账号（标注 `Reset推算`），支持一键撤回未实测扩散，并在切号真实登录后自动校准转正为 `verified_live`。
- **可用时间线（几点用谁一目了然）**：按「现在可用 → 5h 冷却恢复 → 周限解锁」顺序排列，直接标注精确钟点（`现在可用` / `HH:MM` / `MM/DD HH:MM`）与对应账号；窄侧栏（`<= 640px`）自动切换为双行无重叠纵轨，账号名完整可读。
- **双额三色梯度与周限联动**：
  - 额度充裕度统一采用 **绿（>=50%） / 黄（中等余量） / 红（紧张或 <=5% 周限）** 三档；可用状态采用 **绿（可用）/ 红（不可用）**。
  - 与官方 *Models & Usage* 行为一致：当周限剩余 `<= 5%`（或 `0%`）时，自动将对应账号的 `5h` 余量同步归 `0%` 并抑制燃速预测，消除过期残留读数干扰。
- **实际 vs 理论缓存双曲线 & 5h 额度水位（v3.0–v3.2）**：
  - 按步骤识别自然上下文增长与重置，剥离非任务负担导致的额外重算浪费（`实际 == 理论 + 浪费`），自动归因 `model_switch`（切模型）、`idle_ttl_300s`（闲置过期）、`boundary_cut`、`cold_reload` 与 `cache_evict` 五类缓存异常，并在时间线自动剥离全局推送期间 `±3600s` 双轨分裂毛刺。
  - 同屏提供「分段少用差值（含 `应有vs实际 / 时段波峰 / 账号接力`）」「产出速率 / `5h水位` 切换」与点击曲线节点即开的 **内联 Prompt 逐轮取证抽屉**。
- **聚焦 | 全景 双视图 & 平滑燃速**：
  - **聚焦模式**：突出当前登录账号与最快可切换账号时间点，适合狭长侧边栏；
  - **全景模式**：同屏查看「可用时间线」「双额与解锁总览」「消耗与缓存诊断」与账号详情卡片；内置滑动窗口燃速估算（`%/h` + ETA，避免冷启动虚高尖刺）。
- **100% 官方 CLI 合规同步 & 运行态按需轮询**：所有额度与当前账号识别全部通过官方文档化的 **`agy usage --json` + `agy login --status`**（要求 `agy >= v1.5.28`）完成，**零私有内部 RPC、零空闲空转、零凭据抓取**；支持 `agy login --status`（~0.5s）切号秒感知（换号立即打破冷却、防对话串号、自动解除受限熔断），任务运行期间通过 `PreInvocation` 非阻塞唤醒 + 运行态心跳按冷却间隔自动同步（5h `<25%` 或周限 `<15%` 自动缩至 `1m`，到点回血自动校准一次），空闲时零子进程空转，内置跨进程单飞锁、防嵌套递归与 403/受限自动熔断保护。
- **一键防录屏脱敏**：开启右上角隐私开关后，完整遮挡所有面板（时间线、总览、卡片、Reset 对照、异常 Prompt 与错误横幅）中的真实邮箱、别名与头像，DOM 中不残留真实账户标识。

---

## 项目结构 / Project Structure

```text
antigravity-quota-matrix/
├── .github/                   # CI 工作流（ci.yml）与贡献指南（CONTRIBUTING.md）
├── docs/                      # CHANGELOG.md 与视觉资源（docs/assets/logo.svg, preview-*.png）
├── rust/                      # 纯原生 Rust 后端 Crate（Cargo.toml, Cargo.lock, src/）
│   └── src/                   # constants / storage / agy_client / analytics / timeline / token_log / cache_diag / reset_audit / updater / build_ui / mcp_stdio
├── scripts/                   # 跨平台安装脚本（install.ps1, install.sh）与前端自动化校验（test_ui_bundle.js）
├── skills/quota-matrix/       # Agent Skill 描述（SKILL.md）
├── ui/
│   ├── vendor/ext-apps-sdk.js # MCP Ext-Apps SDK
│   ├── styles.css             # 极简暗炭 / 暖白双主题响应式样式
│   ├── app.js                 # 前端状态机与无框架视图渲染
│   └── app.html               # 由 --build-ui 生成的单文件产物
├── hooks.json                 # Antigravity 生命周期 Hook 声明
├── mcp_config.json            # MCP stdio 启动配置
├── plugin.json                # Antigravity 插件清单
├── LICENSE
└── README.md
```

---

## 可用 MCP 工具 / MCP Tools (`quota-matrix_tracker`)

| 工具名 | 可见性 | 说明 |
| :--- | :--- | :--- |
| `open_quota_matrix` | Model + App | 打开「额度监控」看板（`aux_pane` 与 `global` 入口） |
| `refresh_quota_now` | Model + App | 调用官方 `agy usage --json` 与 `agy login --status` 立即同步当前账号实时额度 |
| `research_quota_reset` | Model + App | 拉取 X 上 `@_mohansolo` 全局 Reset 公告与历史记录，结合官方 `agy` CLI 实时探针审计各账号同步状态 |
| `propagate_global_reset` | Model + App | 将官方全局 Gemini Reset 同步扩散到最后活跃早于 Reset 的离线账号（解除陈旧锁定并标记待校准） |
| `revert_global_reset_propagation` | Model + App | 将尚未切号实测校准的账号恢复至 Reset 扩散前的原始配额与周限快照 |
| `set_quota_config` | Model + App | 调整活跃任务轮询与 `Stop` Hook 冷却（`0`=仅手动，`60–1800s`）、主题、排序、视图、隐私脱敏、计价口径及时间线偏好 |
| `set_account_meta` | Model + App | 设置账号自定义备注（`alias`）或置顶（`pinned`） |
| `remove_quota_account` | App | 移除非当前账号的历史记录（不影响账号本身） |
| `get_quota_snapshot` | App | 读取本地缓存快照供前端展示与倒计时刷新（纯本地读盘，不发任何外部请求） |
| `get_usage_timeline` | App | 拉取单账号或合并视角的实际/理论 Token 曲线、消耗速率及 5h 水位线 |
| `get_account_daily_breakdown` | App | 供前端按需拉取账号每日消耗明细与未归属历史列表 |
| `get_cache_gap_report` | App | 供前端查询缓存浪费异常对话排行与归因摘要 |
| `get_conversation_gap_detail` | App | 供前端展开单对话每步实际 vs 理论走势及触发 `<USER_REQUEST>` Prompt 取证 |
| `set_conversation_account` | App | 手动补认或解除历史对话的归属账号 |
| `save_ui_prefs` | App | 持久化主题、排序、视图、脱敏与消耗时间线筛选偏好 |
| `check_plugin_update` | App | 检测 GitHub 仓库最新插件版本与变更日志摘要 |
| `apply_plugin_update` | App | 从 GitHub 拉取最新文件并安全原地更新（严格保留 `data/` 目录） |

---

## 开发与测试 / Development & Testing

改动前端源码（`ui/styles.css` 或 `ui/app.js`）后，须重新生成单文件产物 [app.html](ui/app.html) 并运行完整校验；具体规范见 [CONTRIBUTING.md](.github/CONTRIBUTING.md)。

```bash
# 1. 打包前端产物（或使用 --check-ui 校验一致性）
cargo run --manifest-path rust/Cargo.toml -- --build-ui
cargo run --manifest-path rust/Cargo.toml -- --check-ui

# 2. 运行 Rust 单元测试与发布版构建
cargo test --manifest-path rust/Cargo.toml
cargo build --release --manifest-path rust/Cargo.toml

# 3. 运行前端自动化测试
node --check ui/app.js
node scripts/test_ui_bundle.js
```

---

## 本地隐私与安全 / Privacy & Security

- **100% 官方合规通道**：额度查询仅调用本机未修改的官方 `agy usage --json` 与 `agy login --status`（需安装官方 Antigravity CLI `v1.5.28+`），**不调用任何未公开的内部 Language Server RPC、不提取 OAuth Token、不在空闲态盲目轮询**；对话 Token 取证仅在本地只读解析本机日志。
- **可选只读外部查询**：仅当触发版本更新检测或「Reset 调研」时，才会向 GitHub Release / `varunreset.com` / `api.fxtwitter.com` 发起公开只读 GET 请求；**绝不上传任何用户邮箱、别名、头像或账户令牌**。
- **数据完全隔离**：全部历史与配置仅保存在本地 `data/state.json`，`data/` 已纳入 `.gitignore`，仓库中不含任何真实个人账户数据。

---

## 支持作者 / Sponsor

如果这个插件对你有帮助，欢迎请作者喝杯咖啡 ☕

<p align="center">
  <table>
    <tr>
      <td align="center">
        <img src="docs/assets/alipay.jpg" width="220" alt="支付宝 Alipay" />
        <br />
        <sub><b>支付宝 (Alipay)</b></sub>
      </td>
      <td align="center">
        <img src="docs/assets/wechat.png" width="220" alt="微信支付 WeChat Pay" />
        <br />
        <sub><b>微信支付 (WeChat Pay)</b></sub>
      </td>
    </tr>
  </table>
</p>

---

## ⭐ Star History

[![Star History Chart](https://api.star-history.com/svg?repos=LEFTX1/antigravity-quota-matrix&type=Date)](https://www.star-history.com/#LEFTX1/antigravity-quota-matrix&Date)

---

## License

[MIT](./LICENSE)
