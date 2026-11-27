# Antigravity 额度矩阵 (Quota Matrix)

> **Google Antigravity 多账号模型额度监控与刷新倒计时插件（MCP App 看板）**
>
> Multi-account quota monitor, 5-hour reset timeline, weekly quota exhausted countdown (`day` + `h`), and desktop reset notifications for **Google Antigravity**.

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

> 安装脚本会自动将插件写入 `~/.gemini/config/plugins/quota-matrix`，检查并安装 `mcp` 依赖，且更新插件时会完整保留本地 `data/` 记录。安装完成后重启 Antigravity（或在 **Customizations > Installed** 重载插件）即可使用。

---

## 核心特性 / Key Features

- **多账号自动识别与切换快照**：后台每 10 秒轮询本机 Language Server（`GetUserStatus`，只读），切换 Antigravity 账号后自动抓取并保存独立卡片。
- **5h 额度环形图 + 按键数字时钟**：直观展示各账号 Gemini 额度剩余百分比与 `HH:MM:SS` 倒计时，顶部提供 5 小时全局时间轴总览。
- **手动标记 5h 已用完**：支持在卡片上手动点击「用完 / 撤销」，本地锁定 0% 并推算 5h 刷新时间。
- **每周额度用完标注（`day` + `h` 倒计时）**：
  - 每张账号卡片底部提供 **「周用完」** 按钮，可内联填入距离下一次刷新的 **天数（`day`）与小时数（`h`）**，提供 `1d / 3d / 5d / 7d` 快捷预设与预计刷新时间预览。
  - 实时显示 `X day Y h` 倒计时、支持修改与撤销，到达刷新时刻自动清除标记并发送提醒。
- **到点桌面通知（Windows Toast）**：支持刷新提醒、切号提醒与提示音开关，并在到点时刻精确唤醒播报。
- **macOS Sonoma 控制中心质感 UI**：支持跟随系统 / 浅色 / 夜间模式无缝切换。

---

## 可用 MCP 工具 / MCP Tools (`quota-matrix_tracker`)

| 工具名 | 说明 |
| :--- | :--- |
| `open_quota_matrix` | 打开「账号 × 模型」额度矩阵看板（支持侧栏 / 全局入口） |
| `refresh_quota_now` | 立即向本地 Language Server 同步当前登录账号额度 |
| `mark_quota_exhausted` | 手动标记指定账号（或当前账号）Gemini 5h 额度已用完 |
| `clear_quota_exhausted` | 取消 5h 手动用完标记，恢复接口真实额度 |
| `mark_weekly_exhausted` | 手动标注一周额度已用完，设置距下次刷新的 `days` 与 `hours` |
| `clear_weekly_exhausted` | 取消一周额度已用完标注 |
| `set_quota_config` | 配置刷新弹窗、切号弹窗、提示音与轮询间隔（10–600s） |
| `send_quota_test_notification` | 发送一条 Windows 测试弹窗验证通知通道 |

---

## 本地隐私与安全 / Privacy & Security

- **100% 本地只读采集**：仅连接本机 Antigravity Language Server 的本地 `GetUserStatus` 接口。
- **零云端上传**：所有账号快照与倒计时状态仅保存在本机 `~/.gemini/config/plugins/quota-matrix/data/state.json`，仓库中不包含任何个人账号或令牌信息。

---

## 卸载 / Uninstall

在 Antigravity 的 **Customizations > Installed** 页面卸载 **额度矩阵 (`quota-matrix`)**，或直接删除目录：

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
