<div align="center">

<img src="assets/logo.svg" width="84" height="84" alt="Antigravity 额度监控 Logo" />

# Antigravity 额度监控 (Quota Monitor)

> **面向 Google Antigravity 的极简 Gemini 额度监控与倒计时看板（MCP App）**
>
> Claude-inspired warm minimalist UI · Dual-bucket real-time sync (`5h` + `Weekly`) · Focus / Overview views · Conversation Hook auto-sync · Burn rate ETA & desktop reset notifications.

</div>

---

## 一键安装 / One-Line Install

### Windows (PowerShell)

```powershell
irm https://raw.githubusercontent.com/LEFTX1/antigravity-quota-matrix/main/install.ps1 | iex
```

### macOS / Linux (Bash)

```bash
curl -fsSL https://raw.githubusercontent.com/LEFTX1/antigravity-quota-matrix/main/install.sh | bash
```

### Antigravity CLI (`agy`)

```bash
agy plugin install https://github.com/LEFTX1/antigravity-quota-matrix
python -m pip install mcp
```

> 安装脚本会自动将插件写入 `~/.gemini/config/plugins/quota-matrix`，检查并安装 `mcp` 依赖，且升级覆盖时完整保留本地 `data/state.json` 记录。安装完成后重启 Antigravity（或在 **Customizations > Installed** 重载插件）即可使用。

---

## 核心特性 / Key Features

- **Claude 极简风格 UI**：暖米 / 暖炭双主题随系统或手动切换，克制的线性进度条替代冗余卡片，专注于剩余百分比、刷新倒计时与燃速预测（`%/h` + ETA）。
- **聚焦 | 全景 双视图切换**：
  - **聚焦模式（适合右侧辅助栏 `aux_pane`）**：仅显示当前活跃账号与备用切号提示，挂在对话右侧不占空间。
  - **全景模式（适合全局看板）**：集中对比全部账号余量、总算力汇总、恢复时间轴与最近动态。
- **5h + 周限（Weekly）双桶 1:1 实时对齐**：
  - 融合本地 Language Server `GetUserStatus` 与 `RetrieveUserQuotaSummary`（只读），与 Antigravity **Settings → Models & Usage** 实时数值保持 1:1 一致。
  - 自动识别与记忆每周限额重置倒计时；同时也支持手动标注 5h「用完」或「周用完」（`day` + `h` 快捷输入与撤销）。
- **对话 Hook 主导 + 低频后台兜底**：
  - 通过 `SessionStart`、`PreInvocation`、`PostInvocation`、`Stop` 生命周期 Hook 在发对话前与模型响应后即时拉取额度（带短窗口防抖，无感不卡顿）；
  - 后台保留 30 秒低频保底轮询与到期精确唤醒（支持 `10s / 30s / 1m / 3m`），确保未发对话时账号满血刷新也能准点弹出 Windows 桌面通知。

---

## 可用 MCP 工具 / MCP Tools (`quota-matrix_tracker`)

| 工具名 | 说明 |
| :--- | :--- |
| `open_quota_matrix` | 打开「额度监控」极简看板（支持右侧辅助栏与左侧全局入口） |
| `refresh_quota_now` | 立即向本地 Language Server 同步当前登录账号额度 |
| `mark_quota_exhausted` | 手动标记指定账号（或当前账号）Gemini 5h 额度已用完 |
| `clear_quota_exhausted` | 取消 5h 手动用完标记，恢复接口真实额度 |
| `mark_weekly_exhausted` | 手动标注一周额度已用完，设置距下次刷新的 `days` 与 `hours` |
| `clear_weekly_exhausted` | 取消一周额度已用完标注 |
| `set_account_meta` | 为指定账号设置自定义备注名称（`alias`）或置顶（`pinned`） |
| `set_quota_config` | 配置刷新/切号/低额弹窗、提示音、轮询间隔（`5–600s`）、主题、排序与视图 |
| `send_quota_test_notification` | 发送一条 Windows 测试弹窗验证通知通道 |

---

## 本地隐私与安全 / Privacy & Security

- **100% 本地只读采集**：仅连接本机 Antigravity Language Server 的本地 `GetUserStatus` 与 `RetrieveUserQuotaSummary` 接口。
- **零云端上传**：所有账号快照与历史燃速仅保存在本机 `~/.gemini/config/plugins/quota-matrix/data/state.json`，仓库中不包含任何个人账号或令牌信息。

---

## 卸载 / Uninstall

在 Antigravity 的 **Customizations > Installed** 页面卸载 **额度监控 (`quota-matrix`)**，或直接删除目录：

- Windows: `Remove-Item -Recurse -Force "$env:USERPROFILE\.gemini\config\plugins\quota-matrix"`
- macOS / Linux: `rm -rf ~/.gemini/config/plugins/quota-matrix`

---

## 支持作者 / Sponsor

如果这个插件对你有帮助，欢迎请作者喝杯咖啡 ☕

<p align="center">
  <table>
    <tr>
      <td align="center">
        <img src="./docs/alipay.jpg" width="220" alt="支付宝 Alipay" />
        <br />
        <sub><b>支付宝 (Alipay)</b></sub>
      </td>
      <td align="center">
        <img src="./docs/wechat.png" width="220" alt="微信支付 WeChat Pay" />
        <br />
        <sub><b>微信支付 (WeChat Pay)</b></sub>
      </td>
    </tr>
  </table>
</p>

---

## License

[MIT](./LICENSE)
