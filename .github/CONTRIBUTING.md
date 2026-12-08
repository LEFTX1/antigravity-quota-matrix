# Contributing & Engineering Standards

本文档约定本仓库的目录组织、代码风格、隐私约束与提交流程。**后续任何功能改动与缺陷修复均须严格遵守以下规范。**

---

## 1. 模块边界（Module Boundaries）

禁止继续把新逻辑直接堆进 `quota_core.py` 或无序新建顶层脚本，请按职责归位：

- `scripts/quota_matrix/constants.py`：仅放常量、阈值、正则与默认配置 Schema；纯辅助校验函数应短小无副作用。
- `scripts/quota_matrix/storage.py`：仅负责数据目录解析（支持 `QUOTA_MATRIX_DATA_DIR` 测试隔离）、文件锁 `state_lock`、滚动日志、Schema 归一化与持久化。
- `scripts/quota_matrix/ls_client.py`：仅负责本地 Language Server 端点探测、HTTP 请求与原始响应解析（`parse_status`、`probe_quota_sources` 等保持纯函数或可注入时间以便单测）。
- `scripts/quota_matrix/analytics.py`：仅负责有效池归并（含周限联动归零与 `global_reset_sync` 推算标记）、平滑燃速估算、调度评分与快照格式化；禁止直接做网络请求或阻塞 I/O。
- `scripts/quota_matrix/token_log.py`：仅负责读取本机转录步级 Token 账本与只读统计；禁止网络请求与状态写操作。
- `scripts/quota_matrix/cache_diag.py`：仅负责步级理论缓存对比与浪费归因（`model_switch`、`idle_ttl_300s`、`boundary_cut`、`cold_reload`、`cache_evict`）。
- `scripts/quota_matrix/timeline.py`：仅负责按时段归并单账号或全部账号的 Token/额度花费、速率序列与双轨分裂历史清洗（`_clean_quota_history`）。
- `scripts/quota_matrix/reset_audit.py`：仅负责 X 官方 `@_mohansolo` 全局 Reset 跟踪（含本地缓存）、账号实测相关性审计及全账号安全扩散/回滚。
- `scripts/quota_matrix/updater.py`：仅负责 GitHub 发布版检测与安全原地更新（严格保留本地 `data/` 目录）。
- `scripts/quota_core.py`：轻量化门面与 `--hook` CLI 入口，协调上述领域模块并保持对外导出符号兼容。
- `scripts/mcp_server.py`：FastMCP 工具注册、资源服务（固定 `APP_URI = "ui://quota-matrix/app.html"`）与后台保底轮询。
- `scripts/build_ui.py`：将 `ui/styles.css`、`ui/vendor/ext-apps-sdk.js`、`ui/app.js` 确定性地打包为 `ui/app.html`；提交前必须确保 `--check` 通过。
- `ui/`：零外部构建工具，样式 tokens 统一放在顶部暗/亮主题变量中；所有卡片与列表均需兼容超窄边栏（`265px`）至宽屏全窗（`1100px+`）。

---

## 2. 编码规范（Code Style）

1. **Python（>= 3.10）**：
   - 统一 `from __future__ import annotations`，所有模块顶层与函数具备类型注解与简洁明确的 docstring；
   - 保持标准库零额外运行时依赖（仅依赖 `mcp>=1.2.0`）；
   - 使用 `ruff` / `py_compile` 检查（行宽 <= 120，无未使用导入与死代码）；
   - 通过环境变量 `QUOTA_MATRIX_DATA_DIR` 隔离所有测试读写，严禁污染真实运行目录 `data/`。
2. **JavaScript & CSS**：
   - 严禁未转义的用户字符串直拼 HTML（统一经 `esc(...)`）；
   - 所有 UI 展示个人账号处必须经过 `pubName` / `pubAvatarCode` / `maskText`，保证 `privacyMode = true` 时 DOM 零真名/邮箱泄露；
   - 不保留未被 CSS/JS 引用的死样式类、重复排序比较器或废弃调试代码；
   - 修改 `ui/app.js` 或 `ui/styles.css` 后必须执行 `python scripts/build_ui.py` 同步 `ui/app.html`。
3. **Hooks & 性能红线**：
   - 保持 `hooks.json` 精简非阻塞：`PreInvocation` 仅首次输入且距上次同步超阈值时做轻量本地检测，严禁高耗时阻塞。
4. **隐私与提交前检查**：
   - 提交前确认 `git status` 不含 `data/`、真实邮箱、个人前缀或令牌信息；
   - `ui/app.html` 与源文件保持严格同步；
   - 本地与 CI 全部测试通过后方可推送到 `main`。

---

## 3. 提交前自检命令

```bash
python -m compileall -q scripts tests
node --check ui/app.js
python scripts/build_ui.py --check
python -m unittest discover -s tests -v
node tests/test_ui_bundle.js
```
