---
name: quota-matrix
description: 使用「额度矩阵 (Quota Matrix)」插件。当用户想查看当前或各个 Antigravity 账号的模型额度（Antigravity 额度 / quota matrix / multi-account quota）、额度何时刷新、刷新倒计时、切换账号后的额度对比、手动标注 5h 或周额度用完（距刷新 day/h），或开关额度刷新弹窗提醒时使用。
---

# 额度矩阵

插件常驻后台，每 10 秒读取一次当前登录账号的额度并按账号保存；切换账号后约 10 秒内自动抓取一次并新增一张卡片（同时弹窗提示）。
所有账号的刷新时间各自计时，到点（且之前有消耗）时弹出 Windows 提醒。

## 可用工具（server: `quota-matrix_tracker`）

- `open_quota_matrix`：打开「账号 × 模型」矩阵看板（侧栏/左侧栏均可打开）。
- `refresh_quota_now`：切换账号后立即记录，不必等待轮询。
- `set_quota_config(notify_on_reset, notify_on_switch, notify_sound, poll_interval)`：配置弹窗与轮询。
- `mark_quota_exhausted(email)` / `clear_quota_exhausted(email)`：手动标记/取消指定账号的 Gemini 5h 额度已用完。
- `mark_weekly_exhausted(email, days, hours)` / `clear_weekly_exhausted(email)`：手动标注/取消指定账号的一周额度已用完，并设置距下一次刷新的天数与小时数（`days` / `hours`）。
- `send_quota_test_notification`：发送测试弹窗。

## 说明

- 数据来自本机 Language Server 的 `GetUserStatus`（只读），保存在插件目录 `data/state.json`。
- 非当前账号只能显示上次记录的快照；其刷新时间一过即显示「已刷新（估算 100%）」，下次切回该账号后以真实值覆盖。
- 每个账号一张圆角卡片，显示 Gemini 5h 额度剩余环形图、HH:MM:SS 数字时钟倒计时及「用完 / 周用完」手动标注栏；剩余比例与刷新时间相同的模型合并为一个额度池。
- 接口目前只返回每个模型当前生效的一个限额（5 小时或每周，取决于哪个在起限制作用）；当触发每周限额或希望记录周限额耗尽时，可在卡片底部点击「周用完」填入距下次刷新的 `day` 和 `h` 进行倒计时与到点提醒。
