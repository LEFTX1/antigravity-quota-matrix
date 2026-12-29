use crate::agy_client::is_inside_agy_probe;
use crate::analytics::{get_snapshot, summary_text};
use crate::constants::{
    ACTIVE_CONV_STALE_SEC, ACTIVE_TRANSCRIPT_WINDOW_SEC, MAX_STOP_COOLDOWN_SEC,
    WORKER_HEARTBEAT_SEC,
};
use crate::core::{
    apply_record, extract_conv_id, needs_reset_crossing_poll, process_hook_event,
    should_trigger_active_poll, tick, tick_active_poll, tick_panel_open, tick_reset_check,
};
use crate::hud_ctl::{hud_status, maybe_autostart_hud, toggle_hud};
use crate::proxy::{current_route_summary, invalidate_proxy_cache, probe_proxy_connectivity};
use crate::reset_audit::{
    maybe_silent_reset_check, propagate_reset_selective, read_cached_reset_badge,
    research_quota_reset, revert_reset_propagation_selective,
};
use crate::storage::{
    export_backup_json, get_data_dir, import_backup_json, load_state, load_state_arc, log_msg,
    now_epoch, plugin_root, read_recent_logs_sanitized, remove_account, save_notify_port,
    set_account_meta, set_conversation_account, state_path, token_cache_bin_path, update_config,
    verify_notify_token,
};
use crate::timeline::{
    build_account_daily_matrix, build_conversation_gap_detail, build_gap_leaderboard,
    build_usage_timeline,
};
use crate::token_log::has_recent_transcript_activity;
use crate::updater::{
    apply_agy_cli_update, apply_plugin_update, check_agy_cli_update, check_plugin_update,
    read_agy_cli_update_job_status, read_cached_agy_cli_summary, start_agy_cli_update_background,
};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io::{self, BufRead, Write};
use std::net::UdpSocket;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

const APP_URI: &str = "ui://quota-matrix/app.html";
const PROTOCOL_VERSION: &str = "2025-11-25";

pub(crate) struct SharedState {
    server_version: String,
    wake_pair: (Mutex<bool>, Condvar),
    hook_events: Mutex<VecDeque<Value>>,
    pending_open_refresh: AtomicBool,
    stop: AtomicBool,
    udp_port: AtomicU16,
    ui_html_cache: Mutex<Option<(SystemTime, String)>>,
}

impl SharedState {
    fn new(server_version: String) -> Arc<Self> {
        Arc::new(Self {
            server_version,
            wake_pair: (Mutex::new(false), Condvar::new()),
            hook_events: Mutex::new(VecDeque::with_capacity(64)),
            pending_open_refresh: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            udp_port: AtomicU16::new(0),
            ui_html_cache: Mutex::new(None),
        })
    }

    fn wake_udp(&self) {
        let port = self.udp_port.load(Ordering::Relaxed);
        if port > 0 {
            if let Ok(s) = UdpSocket::bind("127.0.0.1:0") {
                let _ = s.send_to(b"", ("127.0.0.1", port));
            }
        }
    }

    fn read_ui_html_cached(&self) -> Result<String, String> {
        let html_path = plugin_root().join("ui").join("app.html");
        let mtime = fs::metadata(&html_path)
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        if let Ok(g) = self.ui_html_cache.lock() {
            if let Some((mt, ref cached)) = *g {
                if mt == mtime {
                    return Ok(cached.clone());
                }
            }
        }
        let html = fs::read_to_string(&html_path)
            .map_err(|e| format!("Failed reading {}: {e}", html_path.display()))?;
        if let Ok(mut g) = self.ui_html_cache.lock() {
            *g = Some((mtime, html.clone()));
        }
        Ok(html)
    }

    fn wake(&self) {
        let (lock, cvar) = &self.wake_pair;
        if let Ok(mut w) = lock.lock() {
            *w = true;
            cvar.notify_all();
        }
    }

    fn wait_wake_or_timeout(&self, timeout: Duration) {
        let (lock, cvar) = &self.wake_pair;
        if let Ok(mut g) = lock.lock() {
            if !*g && !self.stop.load(Ordering::Relaxed) {
                let (ng, _) = cvar.wait_timeout(g, timeout).unwrap();
                g = ng;
            }
            *g = false;
        }
    }

    fn stamp_snapshot(&self, snap: Value) -> Value {
        stamp_snapshot_with_version(&self.server_version, snap)
    }
}

fn stamp_snapshot_with_version(server_version: &str, mut snap: Value) -> Value {
    if let Some(obj) = snap.as_object_mut() {
        if !server_version.is_empty() {
            obj.insert("server_version".into(), json!(server_version));
        }
        obj.insert("hud".into(), hud_status());
        obj.insert("agy_cli".into(), read_cached_agy_cli_summary());
        obj.insert("reset_badge".into(), read_cached_reset_badge(now_epoch()));
    }
    snap
}

fn spawn_udp_listener(shared: Arc<SharedState>) {
    let Ok(sock) = UdpSocket::bind("127.0.0.1:0") else {
        log_msg("quota-matrix UDP bind failed");
        return;
    };
    let Ok(addr) = sock.local_addr() else {
        return;
    };
    save_notify_port(addr.port());
    shared.udp_port.store(addr.port(), Ordering::Relaxed);
    let _ = sock.set_read_timeout(Some(Duration::from_millis(200)));

    thread::spawn(move || {
        let mut buf = [0u8; 8192];
        while !shared.stop.load(Ordering::Relaxed) {
            match sock.recv_from(&mut buf) {
                Ok((n, peer)) => {
                    if n == 0 || shared.stop.load(Ordering::Relaxed) {
                        break;
                    }
                    if let Ok(mut v) = serde_json::from_slice::<Value>(&buf[..n]) {
                        let tok = v
                            .as_object_mut()
                            .and_then(|o| o.remove("_qm_tok"))
                            .and_then(|x| x.as_str().map(String::from))
                            .unwrap_or_default();
                        if !verify_notify_token(&tok) {
                            continue;
                        }
                        let _ = sock.send_to(b"ok", peer);
                        // Fast-path inline conversation binding so slow `agy` network calls never delay attribution
                        if let Some(cid) = extract_conv_id(&v) {
                            crate::core::bind_hook_conv_fast(Some(&cid), None);
                        }
                        if let Ok(mut q) = shared.hook_events.lock() {
                            if q.len() >= 64 {
                                q.pop_front();
                            }
                            q.push_back(v);
                        }
                        shared.wake();
                    }
                }
                Err(_) => continue,
            }
        }
    });
}

/// Event- and activity-driven worker:
/// - Immediately handles SessionStart / PreInvocation / Stop hooks and panel-open refreshes.
/// - Watches Antigravity Desktop's unified-session marker mtime every heartbeat so account
///   switches sync within ~1-2s even when idle.
/// - Runs silent Reset badge check (>2h stale) on panel open when enabled.
fn spawn_hook_worker(shared: Arc<SharedState>) {
    thread::spawn(move || {
        let mut active_convs: HashMap<String, f64> = HashMap::new();
        let mut last_heartbeat = Instant::now();
        let mut last_session_mt = crate::core::unified_session_mtime_epoch();
        let mut last_hud_respawn: Option<Instant> = None;
        let hb_interval = Duration::from_secs(WORKER_HEARTBEAT_SEC.min(4));

        while !shared.stop.load(Ordering::Relaxed) {
            let mut did_work = false;
            loop {
                let next_ev = shared
                    .hook_events
                    .lock()
                    .ok()
                    .and_then(|mut q| q.pop_front());
                let Some(ev) = next_ev else {
                    break;
                };
                did_work = true;
                let hook_name = ev
                    .get("hookEventName")
                    .or_else(|| ev.get("event"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                let cid = extract_conv_id(&ev);
                if hook_name == "PreInvocation" {
                    let key = cid.unwrap_or_else(|| "_active".to_string());
                    active_convs.insert(key, now_epoch());
                } else if hook_name == "Stop" {
                    if let Some(c) = cid {
                        active_convs.remove(&c);
                    } else {
                        active_convs.clear();
                    }
                    active_convs.remove("_active");
                }
                let _ = process_hook_event(&ev);
            }

            if shared.pending_open_refresh.swap(false, Ordering::AcqRel) {
                did_work = true;
                crate::hud_ctl::maybe_respawn_hud(&mut last_hud_respawn, true);
                let _ = tick_panel_open();
                thread::spawn(|| maybe_silent_reset_check());
            }

            if last_heartbeat.elapsed() >= hb_interval {
                last_heartbeat = Instant::now();
                let now = now_epoch();
                crate::hud_ctl::maybe_respawn_hud(&mut last_hud_respawn, false);
                let cur_session_mt = crate::core::unified_session_mtime_epoch();
                if cur_session_mt > last_session_mt + 0.5 {
                    last_session_mt = cur_session_mt;
                    let _ = tick_panel_open();
                    crate::hud_ctl::wake_hud();
                }
                active_convs.retain(|_, ts| now - *ts <= ACTIVE_CONV_STALE_SEC);
                let st = load_state_arc();
                if should_trigger_active_poll(&st, now, 0.0)
                    && (!active_convs.is_empty()
                        || has_recent_transcript_activity(ACTIVE_TRANSCRIPT_WINDOW_SEC, now))
                {
                    let _ = tick_active_poll(None);
                } else if needs_reset_crossing_poll(&st, now, 0.0) {
                    let _ = tick_reset_check();
                }
            }

            if !did_work {
                let wait_for = hb_interval
                    .saturating_sub(last_heartbeat.elapsed())
                    .max(Duration::from_millis(200));
                shared.wait_wake_or_timeout(wait_for);
            }
        }
    });
}

fn app_only_meta() -> Value {
    json!({"ui": {"visibility": ["app"]}})
}

fn both_meta() -> Value {
    json!({"ui": {"visibility": ["model", "app"]}})
}

fn pane_meta() -> Value {
    json!({
        "ui": {"resourceUri": APP_URI},
        "com.google.antigravity/ui": {
            "entrypoints": [
                {"type": "aux_pane", "title": "额度监控"},
                {"type": "global", "title": "额度监控"}
            ]
        }
    })
}

fn ui_prefs_properties() -> Value {
    json!({
        "theme_mode": {"type": "string"},
        "hud_resolved_theme": {"type": "string", "enum": ["auto", "dark", "light"]},
        "sort_mode": {"type": "string"},
        "view_mode": {"type": "string"},
        "privacy_mode": {"type": "boolean"},
        "timeline_open": {"type": "boolean"},
        "timeline_scope": {"type": "string"},
        "timeline_metric": {"type": "string"},
        "timeline_token_unit": {"type": "string"},
        "timeline_range": {"type": "string"},
        "timeline_granularity": {"type": "string"},
        "timeline_subtab": {"type": "string"},
        "timeline_show_theo": {"type": "boolean"},
        "timeline_left_mode": {"type": "string"},
        "timeline_right_mode": {"type": "string"},
        "timeline_relay_style": {"type": "string"},
        "timeline_theo_style": {"type": "string"},
        "timeline_gap_zoom": {"type": "boolean"},
        "cal_horizon": {"type": "string", "enum": ["7d", "14d"]},
        "cal_event_filter": {"type": "string", "enum": ["all", "unlock"]},
        "pricing_mode": {"type": "string"},
        "cache_ttl_sec": {"type": "integer"},
        "usable_floor": {"type": "number"},
        "dispatch_prefer_expiring_weekly": {"type": "boolean"},
        "hud_enabled": {"type": "boolean"},
        "hud_offset_right": {"type": "integer"},
        "hud_offset_top": {"type": "integer"},
        "hud_ctx_scale": {"type": "string", "enum": ["500k", "1m"]},
        "hud_side_follow": {"type": "boolean"},
        "hud_compact_idle": {"type": "boolean"},
        "hud_avoid_plugin_page": {"type": "boolean"},
        "hud_pill_items": {
            "type": "array",
            "items": {"type": "string", "enum": ["q5", "q1", "ctx", "tps", "io", "eta", "next"]}
        },
        "auto_update_agy_cli": {"type": "boolean"},
        "auto_reset_check": {"type": "boolean"},
        "notify_enabled": {"type": "boolean"},
        "notify_low_5h": {"type": "number"},
        "notify_low_1w": {"type": "number"},
        "notify_on_recover": {"type": "boolean"},
        "notify_quiet_start": {"type": "integer"},
        "notify_quiet_end": {"type": "integer"},
        "low_quota_guard": {"type": "boolean"},
        "lang": {"type": "string", "enum": ["auto", "zh", "en"]},
        "account_groups": {"type": "object"},
        "pinned_order": {"type": "array", "items": {"type": "string"}},
        "proxy_url": {"type": "string"}
    })
}

pub fn list_tools_value() -> Value {
    let mut cfg_props = ui_prefs_properties().as_object().unwrap().clone();
    cfg_props.insert(
        "poll_interval".into(),
        json!({"type": "integer", "minimum": 0, "maximum": MAX_STOP_COOLDOWN_SEC}),
    );

    json!([
        {
            "name": "open_quota_matrix",
            "title": "额度监控",
            "description": "打开「额度监控 (Quota Monitor)」看板，查看当前及历史 Antigravity 账号 Gemini 5h 与周限余量、可用时间线、Token 缓存诊断与 Reset 调研。",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
            "_meta": pane_meta(),
        },
        {
            "name": "get_quota_snapshot",
            "title": "获取额度快照",
            "description": "返回当前多账号 Gemini 额度与车队调度快照。",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
            "_meta": app_only_meta(),
        },
        {
            "name": "refresh_quota_now",
            "title": "同步实时额度",
            "description": "立即通过官方 agy usage --json 同步当前账号实时 Gemini 5h 与周限额度。",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
            "_meta": both_meta(),
        },
        {
            "name": "set_quota_config",
            "title": "更新配置",
            "description": "配置自动同步冷却间隔（0=仅手动，60-1800s，用于任务进行中轮询与对话结束同步，低余量/近周限自动加密至60s）、主题、排序、视图、隐私脱敏、时间线面板及缓存诊断计价偏好。",
            "inputSchema": {"type": "object", "properties": Value::Object(cfg_props), "additionalProperties": false},
            "_meta": both_meta(),
        },
        {
            "name": "save_ui_prefs",
            "title": "保存界面偏好",
            "description": "保存前端界面主题、排序、脱敏及时间线偏好设置。",
            "inputSchema": {"type": "object", "properties": ui_prefs_properties(), "additionalProperties": false},
            "_meta": app_only_meta(),
        },
        {
            "name": "set_account_meta",
            "title": "设置账号备注与置顶",
            "description": "为指定账号设置显示别名备注或置顶状态。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "email": {"type": "string"},
                    "alias": {"type": ["string", "null"]},
                    "pinned": {"type": ["boolean", "null"]}
                },
                "required": ["email"],
                "additionalProperties": false
            },
            "_meta": both_meta(),
        },
        {
            "name": "remove_quota_account",
            "title": "移除历史账号",
            "description": "从本地历史记录中移除指定非当前账号。",
            "inputSchema": {
                "type": "object",
                "properties": {"email": {"type": "string"}},
                "required": ["email"],
                "additionalProperties": false
            },
            "_meta": app_only_meta(),
        },
        {
            "name": "get_usage_timeline",
            "title": "获取消耗与速率时间线",
            "description": "聚合单账号或全部账号合并的 Token、等效花费、缓存浪费诊断与 5h 水位时间线。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "scope": {"type": "string", "default": "all"},
                    "metric": {"type": "string", "default": "tokens"},
                    "token_unit": {"type": "string", "default": "total"},
                    "range_key": {"type": "string", "default": "24h"},
                    "granularity": {"type": "string", "default": "auto"}
                },
                "additionalProperties": false
            },
            "_meta": app_only_meta(),
        },
        {
            "name": "get_account_daily_breakdown",
            "title": "获取账号每日明细",
            "description": "按自然日统计各账号及未归属历史的 Token 与缓存兑现明细。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "days": {"type": "integer", "default": 14},
                    "scope": {"type": "string", "default": "all"}
                },
                "additionalProperties": false
            },
            "_meta": app_only_meta(),
        },
        {
            "name": "get_cache_gap_report",
            "title": "获取缓存差距排行",
            "description": "返回指定窗口内掉缓存损失最大的对话排行及根因分布。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "scope": {"type": "string", "default": "all"},
                    "range_key": {"type": "string", "default": "7d"},
                    "cause_filter": {"type": "string", "default": "all"},
                    "limit": {"type": "integer", "default": 25}
                },
                "additionalProperties": false
            },
            "_meta": app_only_meta(),
        },
        {
            "name": "get_conversation_gap_detail",
            "title": "获取单场对话缓存详情",
            "description": "返回指定对话的缓存诊断总览、异常步骤与用户 Prompt。",
            "inputSchema": {
                "type": "object",
                "properties": {"cid": {"type": "string"}},
                "required": ["cid"],
                "additionalProperties": false
            },
            "_meta": app_only_meta(),
        },
        {
            "name": "set_conversation_account",
            "title": "设置对话归属账号",
            "description": "将一条或多条历史对话手动认领或改绑至指定账号。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "cids": {"type": "array", "items": {"type": "string"}},
                    "email": {"type": "string"}
                },
                "required": ["cids", "email"],
                "additionalProperties": false
            },
            "_meta": app_only_meta(),
        },
        {
            "name": "research_quota_reset",
            "title": "调研官方 Reset",
            "description": "并发聚合多源公开 Antigravity Reset 追踪源（antigravity-resets.com / RadarUltra Atom / geminireset.app / antigravityreset.online，含 varunreset 备用兜底），按 X 原帖 ID 去重，对比官方 agy CLI 实时额度与全部账号待扩散状态。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "force": {"type": "boolean", "default": true},
                    "probe_ls": {"type": "boolean", "default": true},
                    "reset_id": {"type": "string", "default": ""}
                },
                "additionalProperties": false
            },
            "_meta": both_meta(),
        },
        {
            "name": "propagate_global_reset",
            "title": "全账号扩散 Reset",
            "description": "将官方全局 Gemini Reset 同步扩散至最后活跃早于 Reset 的离线账号（支持指定 emails 局部扩散），并保留可撤销快照。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "reset_id": {"type": "string", "default": ""},
                    "force_fetch": {"type": "boolean", "default": false},
                    "emails": {"type": "array", "items": {"type": "string"}}
                },
                "additionalProperties": false
            },
            "_meta": both_meta(),
        },
        {
            "name": "revert_global_reset_propagation",
            "title": "撤销 Reset 扩散",
            "description": "撤销尚未切号实测校准的 Reset 扩散（支持指定 emails 单号撤销），恢复原始配额快照。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "reset_id": {"type": "string", "default": ""},
                    "emails": {"type": "array", "items": {"type": "string"}}
                },
                "additionalProperties": false
            },
            "_meta": both_meta(),
        },
        {
            "name": "check_plugin_update",
            "title": "检查插件更新",
            "description": "检查 GitHub 远端是否存在新版本并拉取更新日志。",
            "inputSchema": {
                "type": "object",
                "properties": {"force": {"type": "boolean", "default": false}},
                "additionalProperties": false
            },
            "_meta": app_only_meta(),
        },
        {
            "name": "apply_plugin_update",
            "title": "应用插件更新",
            "description": "从 GitHub 下载最新插件包并安全热更新（保留本地账号数据，自动穿透代理）。",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
            "_meta": app_only_meta(),
        },
        {
            "name": "check_agy_cli_update",
            "title": "检查 agy CLI 更新",
            "description": "抓取 Google 官方 agy CLI 发布清单（支持自动代理穿透/直连回退），对比本机 agy 版本并拉取更新日志。",
            "inputSchema": {
                "type": "object",
                "properties": {"force": {"type": "boolean", "default": false}},
                "additionalProperties": false
            },
            "_meta": both_meta(),
        },
        {
            "name": "apply_agy_cli_update",
            "title": "一键更新 agy CLI",
            "description": "通过智能代理下载官方最新版 agy CLI（支持断点续传与实时进度），严格校验 SHA-512 并无弹窗原子替换（失败自动回退静默 agy update），升级完成后自动重新同步登录态与实时额度。传入 background=true 可立即在后台启动并返回进度，传入 status_only=true 查询当前后台安装进度。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "background": {"type": "boolean", "default": false},
                    "status_only": {"type": "boolean", "default": false}
                },
                "additionalProperties": false
            },
            "_meta": both_meta(),
        },
        {
            "name": "toggle_floating_hud",
            "title": "开关右上角悬浮条",
            "description": "一键开启或取消 Antigravity 右上角零侵入原生贴靠悬浮条（同步显示账号级 5h/1w 配额与对话级上下文/输入输出 Token/速率，点击展开 4 页签浮卡）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "enabled": {"type": ["boolean", "null"]}
                },
                "additionalProperties": false
            },
            "_meta": both_meta(),
        },
        {
            "name": "get_quota_budget_hint",
            "title": "并发额度自检",
            "description": "轻量只读检查当前账号 Gemini 5h/1w 余量、突发燃速、预计耗尽分钟数与备用推荐号，供 Agent 在启动多代理并发前预判 429 风险。",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
            "_meta": both_meta(),
        },
        {
            "name": "test_proxy_connectivity",
            "title": "测试代理连通性",
            "description": "测试当前或指定代理地址访问 GitHub 的连通性与延迟。",
            "inputSchema": {
                "type": "object",
                "properties": {"proxy_url": {"type": "string"}},
                "additionalProperties": false
            },
            "_meta": app_only_meta(),
        },
        {
            "name": "get_diagnostics_report",
            "title": "运行自检诊断",
            "description": "汇总 agy 版本/路径冲突、代理通道、UDP Hook 端口、UIA 状态、状态/缓存体积与最近脱敏日志。",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
            "_meta": app_only_meta(),
        },
        {
            "name": "export_quota_backup",
            "title": "导出配置备份",
            "description": "导出本地多账号配置与配额历史 JSON 备份（可选脱敏）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "include_history": {"type": "boolean", "default": true},
                    "redact": {"type": "boolean", "default": false}
                },
                "additionalProperties": false
            },
            "_meta": app_only_meta(),
        },
        {
            "name": "import_quota_backup",
            "title": "导入配置备份",
            "description": "合并导入未脱敏的 quota-matrix 备份 JSON。",
            "inputSchema": {
                "type": "object",
                "properties": {"backup": {"type": "object"}},
                "required": ["backup"],
                "additionalProperties": false
            },
            "_meta": app_only_meta(),
        }
    ])
}

fn tool_ok_with_text(text: String, sc: Value) -> Value {
    json!({
        "content": [{"type": "text", "text": text}],
        "structuredContent": sc,
        "isError": false
    })
}

fn tool_ok(sc: Value) -> Value {
    let text = serde_json::to_string(&sc).unwrap_or_else(|_| "{}".into());
    tool_ok_with_text(text, sc)
}

fn tool_err(msg: &str) -> Value {
    json!({
        "content": [{"type": "text", "text": msg}],
        "isError": true
    })
}

pub fn call_tool_inner(name: &str, args: &Map<String, Value>, shared: &SharedState) -> Value {
    let _ = apply_record as fn(&mut Value, &Value, f64, Option<&str>);
    match name {
        "open_quota_matrix" => {
            let cur_st = load_state();
            // Always wake the async worker so the lightweight `agy login --status` sentinel can
            // detect account switches immediately while `open_quota_matrix` returns in <10ms.
            shared.pending_open_refresh.store(true, Ordering::Release);
            shared.wake();
            let snap = shared.stamp_snapshot(get_snapshot(&cur_st, None));
            tool_ok_with_text(summary_text(&snap), snap)
        }
        "get_quota_snapshot" => {
            let st = load_state_arc();
            let snap = shared.stamp_snapshot(get_snapshot(&st, None));
            tool_ok_with_text(summary_text(&snap), snap)
        }
        "refresh_quota_now" => {
            let st = tick(true, None);
            let snap = shared.stamp_snapshot(get_snapshot(&st, None));
            tool_ok_with_text(summary_text(&snap), snap)
        }
        "set_quota_config" => {
            if args.contains_key("proxy_url") {
                invalidate_proxy_cache();
            }
            let _cfg = update_config(args);
            shared.wake();
            crate::hud_ctl::wake_hud();
            let st = load_state();
            let snap = shared.stamp_snapshot(get_snapshot(&st, None));
            tool_ok_with_text(summary_text(&snap), snap)
        }
        "save_ui_prefs" => {
            if args.contains_key("proxy_url") {
                invalidate_proxy_cache();
            }
            let mut filtered = Map::new();
            for (k, v) in args {
                if k != "poll_interval" {
                    filtered.insert(k.clone(), v.clone());
                }
            }
            let _cfg = update_config(&filtered);
            crate::hud_ctl::wake_hud();
            let st = load_state();
            let snap = shared.stamp_snapshot(get_snapshot(&st, None));
            tool_ok_with_text(summary_text(&snap), snap)
        }
        "set_account_meta" => {
            let Some(email) = args.get("email").and_then(|v| v.as_str()) else {
                return tool_err("email is required");
            };
            let alias = args.get("alias").and_then(|v| v.as_str());
            let pinned = args.get("pinned").and_then(|v| v.as_bool());
            let st = set_account_meta(email, alias, pinned);
            let snap = shared.stamp_snapshot(get_snapshot(&st, None));
            tool_ok_with_text(summary_text(&snap), snap)
        }
        "remove_quota_account" => {
            let Some(email) = args.get("email").and_then(|v| v.as_str()) else {
                return tool_err("email is required");
            };
            if !remove_account(email) {
                return tool_err("无法移除当前账号或未找到该账号记录");
            }
            let st = load_state();
            let snap = shared.stamp_snapshot(get_snapshot(&st, None));
            tool_ok_with_text(summary_text(&snap), snap)
        }
        "get_usage_timeline" => {
            let scope = args.get("scope").and_then(|v| v.as_str()).unwrap_or("all");
            let metric = args.get("metric").and_then(|v| v.as_str()).unwrap_or("tokens");
            let token_unit = args
                .get("token_unit")
                .and_then(|v| v.as_str())
                .unwrap_or("total");
            let range_key = args
                .get("range_key")
                .and_then(|v| v.as_str())
                .unwrap_or("24h");
            let granularity = args
                .get("granularity")
                .and_then(|v| v.as_str())
                .unwrap_or("auto");
            let st = load_state_arc();
            let tl = build_usage_timeline(&st, scope, metric, token_unit, range_key, granularity, None);
            tool_ok(tl)
        }
        "get_account_daily_breakdown" => {
            let days = args.get("days").and_then(|v| v.as_i64()).unwrap_or(14);
            let scope = args.get("scope").and_then(|v| v.as_str()).unwrap_or("all");
            let st = load_state_arc();
            tool_ok(build_account_daily_matrix(&st, days, scope, None))
        }
        "get_cache_gap_report" => {
            let scope = args.get("scope").and_then(|v| v.as_str()).unwrap_or("all");
            let range_key = args.get("range_key").and_then(|v| v.as_str()).unwrap_or("7d");
            let cause_filter = args
                .get("cause_filter")
                .and_then(|v| v.as_str())
                .unwrap_or("all");
            let limit = args.get("limit").and_then(|v| v.as_i64()).unwrap_or(25) as usize;
            let st = load_state_arc();
            tool_ok(build_gap_leaderboard(&st, scope, range_key, cause_filter, limit, None))
        }
        "get_conversation_gap_detail" => {
            let cid = args.get("cid").and_then(|v| v.as_str()).unwrap_or("");
            let st = load_state_arc();
            tool_ok(build_conversation_gap_detail(cid, &st, None))
        }
        "set_conversation_account" => {
            let cids: Vec<String> = args
                .get("cids")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            let email = args.get("email").and_then(|v| v.as_str()).unwrap_or("");
            tool_ok(set_conversation_account(&cids, email))
        }
        "research_quota_reset" => {
            let force = args.get("force").and_then(|v| v.as_bool()).unwrap_or(true);
            let probe_ls = args.get("probe_ls").and_then(|v| v.as_bool()).unwrap_or(true);
            let reset_id = args.get("reset_id").and_then(|v| v.as_str()).unwrap_or("");
            tool_ok(research_quota_reset(force, probe_ls, reset_id))
        }
        "propagate_global_reset" => {
            let reset_id = args.get("reset_id").and_then(|v| v.as_str()).unwrap_or("");
            let force_fetch = args
                .get("force_fetch")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let emails: Option<Vec<String>> = args
                .get("emails")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                });
            let mut out = propagate_reset_selective(reset_id, force_fetch, emails.as_deref());
            if let Some(snap) = out.get("snapshot").cloned() {
                out["snapshot"] = shared.stamp_snapshot(snap);
            }
            tool_ok(out)
        }
        "revert_global_reset_propagation" => {
            let reset_id = args.get("reset_id").and_then(|v| v.as_str()).unwrap_or("");
            let emails: Option<Vec<String>> = args
                .get("emails")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                });
            let mut out = revert_reset_propagation_selective(reset_id, emails.as_deref());
            if let Some(snap) = out.get("snapshot").cloned() {
                out["snapshot"] = shared.stamp_snapshot(snap);
            }
            tool_ok(out)
        }
        "check_plugin_update" => {
            let force = args.get("force").and_then(|v| v.as_bool()).unwrap_or(false);
            let (mut plugin_res, agy_res) = thread::scope(|s| {
                let h_plug = s.spawn(|| check_plugin_update(force));
                let h_agy = s.spawn(|| check_agy_cli_update(force));
                (
                    h_plug.join().unwrap_or_else(|_| json!({"ok": false})),
                    h_agy.join().unwrap_or_else(|_| json!({"ok": false})),
                )
            });
            if let Some(obj) = plugin_res.as_object_mut() {
                obj.insert("agy_cli".into(), agy_res);
            }
            tool_ok(plugin_res)
        }
        "apply_plugin_update" => tool_ok(apply_plugin_update()),
        "check_agy_cli_update" => {
            let force = args.get("force").and_then(|v| v.as_bool()).unwrap_or(false);
            tool_ok(check_agy_cli_update(force))
        }
        "apply_agy_cli_update" => {
            let status_only = args
                .get("status_only")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if status_only {
                return tool_ok(read_agy_cli_update_job_status());
            }
            let background = args
                .get("background")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if background {
                let ver = shared.server_version.clone();
                let res = start_agy_cli_update_background(move |out| {
                    let st = tick(true, None);
                    let snap = stamp_snapshot_with_version(&ver, get_snapshot(&st, None));
                    if let Some(obj) = out.as_object_mut() {
                        obj.insert("snapshot".into(), snap);
                    }
                    crate::hud_ctl::wake_hud();
                });
                return tool_ok(res);
            }
            let mut res = apply_agy_cli_update();
            if res.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
                let st = tick(true, None);
                let snap = shared.stamp_snapshot(get_snapshot(&st, None));
                if let Some(obj) = res.as_object_mut() {
                    obj.insert("snapshot".into(), snap);
                }
                crate::hud_ctl::wake_hud();
            }
            tool_ok(res)
        }
        "toggle_floating_hud" => {
            let en = args.get("enabled").and_then(|v| v.as_bool());
            let mut res = toggle_hud(en);
            let st = load_state();
            let snap = shared.stamp_snapshot(get_snapshot(&st, None));
            if let Some(obj) = res.as_object_mut() {
                obj.insert("snapshot".into(), snap);
            }
            tool_ok(res)
        }
        "get_quota_budget_hint" => {
            let st = load_state_arc();
            let snap = get_snapshot(&st, None);
            let now_ms = (now_epoch() * 1000.0).round() as i64;
            let cur = snap
                .get("accounts")
                .and_then(|v| v.as_array())
                .and_then(|arr| arr.iter().find(|a| a.get("is_current") == Some(&json!(true))));
            let f5 = cur
                .and_then(|a| a.get("pools"))
                .and_then(|p| p.get("gemini"))
                .and_then(|g| g.get("fraction"))
                .and_then(|v| v.as_f64());
            let f1 = cur
                .and_then(|a| a.get("weekly_info"))
                .and_then(|w| w.get("fraction"))
                .and_then(|v| v.as_f64());
            let burn = cur
                .and_then(|a| a.get("pools"))
                .and_then(|p| p.get("gemini"))
                .and_then(|g| g.get("burn"));
            let rate = burn
                .and_then(|b| b.get("rate_per_hour"))
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0);
            let burst = burn
                .and_then(|b| b.get("burst_rate_per_hour"))
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0);
            let eta_min = burn
                .and_then(|b| b.get("eta_deplete_ms"))
                .and_then(|v| v.as_i64())
                .map(|ms| (ms - now_ms).max(0) / 60_000);
            let safe_parallel = f5.unwrap_or(0.0) >= 0.20
                && f1.unwrap_or(1.0) > 0.10
                && eta_min.map(|m| m >= 15).unwrap_or(true);
            let hint = json!({
                "current": snap.get("current").cloned().unwrap_or(Value::Null),
                "fraction_5h": f5,
                "fraction_1w": f1,
                "rate_per_hour": rate,
                "burst_rate_per_hour": burst,
                "eta_minutes": eta_min,
                "safe_for_parallel_subagents": safe_parallel,
                "recommended_backup": snap.get("fleet").and_then(|f| f.get("recommended_backup")).cloned().unwrap_or(Value::Null),
                "blackout_windows": snap.get("fleet").and_then(|f| f.get("blackout_windows")).cloned().unwrap_or_else(|| json!([])),
            });
            tool_ok(hint)
        }
        "test_proxy_connectivity" => {
            let p_ov = args.get("proxy_url").and_then(|v| v.as_str());
            tool_ok(probe_proxy_connectivity(p_ov))
        }
        "get_diagnostics_report" => {
            let (bin_opt, agy_ver) = crate::agy_client::detect_local_agy_version();
            let conflicts = crate::agy_client::detect_agy_path_conflicts();
            let st_bytes = fs::metadata(state_path()).map(|m| m.len()).unwrap_or(0);
            let cache_bytes = fs::metadata(token_cache_bin_path()).map(|m| m.len()).unwrap_or(0);
            let logs = read_recent_logs_sanitized(25);
            let report = json!({
                "server_version": shared.server_version,
                "data_dir": get_data_dir().display().to_string(),
                "agy_bin": bin_opt.map(|p| p.display().to_string()).unwrap_or_default(),
                "agy_version": agy_ver,
                "agy_path_conflicts": conflicts,
                "proxy_route": current_route_summary(),
                "udp_port": shared.udp_port.load(Ordering::Relaxed),
                "hud": hud_status(),
                "state_bytes": st_bytes,
                "token_cache_bytes": cache_bytes,
                "recent_logs": logs,
            });
            tool_ok(report)
        }
        "export_quota_backup" => {
            let inc = args
                .get("include_history")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let redact = args.get("redact").and_then(|v| v.as_bool()).unwrap_or(false);
            tool_ok(export_backup_json(inc, redact))
        }
        "import_quota_backup" => {
            let Some(backup) = args.get("backup") else {
                return tool_err("backup object is required");
            };
            tool_ok(import_backup_json(backup))
        }
        _ => tool_err(&format!("Unknown tool: {name}")),
    }
}

pub fn handle_jsonrpc_message(req: &Value, shared: &SharedState) -> Option<Value> {
    let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
    let id = req.get("id").cloned();

    // JSON-RPC notifications have no id -> no reply
    if id.is_none() || method.starts_with("notifications/") {
        return None;
    }

    let req_id = id.unwrap();
    let params = req.get("params").unwrap_or(&Value::Null);

    let result = match method {
        "initialize" => {
            let client_ver = params
                .get("protocolVersion")
                .and_then(|v| v.as_str())
                .unwrap_or(PROTOCOL_VERSION);
            let neg_ver = if client_ver.starts_with("2025-") || client_ver.starts_with("2024-") {
                client_ver
            } else {
                PROTOCOL_VERSION
            };
            Ok(json!({
                "protocolVersion": neg_ver,
                "capabilities": {
                    "experimental": {},
                    "resources": {"subscribe": false, "listChanged": false},
                    "tools": {"listChanged": false}
                },
                "serverInfo": {
                    "name": "quota-matrix",
                    "version": shared.server_version
                }
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": list_tools_value()})),
        "tools/call" => {
            let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let empty_args = Map::new();
            let args = params
                .get("arguments")
                .and_then(|v| v.as_object())
                .unwrap_or(&empty_args);
            Ok(call_tool_inner(name, args, shared))
        }
        "resources/list" => Ok(json!({
            "resources": [{
                "name": "额度监控",
                "uri": APP_URI,
                "mimeType": "text/html;profile=mcp-app",
                "_meta": {"ui": {"prefersBorder": false}}
            }]
        })),
        "resources/templates/list" => Ok(json!({"resourceTemplates": []})),
        "resources/read" => {
            let uri = params.get("uri").and_then(|v| v.as_str()).unwrap_or("");
            if uri != APP_URI {
                Err((-32602, format!("Resource not found: {uri}")))
            } else {
                match shared.read_ui_html_cached() {
                    Ok(html) => Ok(json!({
                        "contents": [{
                            "uri": APP_URI,
                            "mimeType": "text/html;profile=mcp-app",
                            "text": html,
                            "_meta": {"ui": {"prefersBorder": false}}
                        }]
                    })),
                    Err(e) => Err((-32603, e)),
                }
            }
        }
        _ => Err((-32601, format!("Method not found: {method}"))),
    };

    Some(match result {
        Ok(res) => json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": res,
        }),
        Err((code, message)) => json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "error": {"code": code, "message": message},
        }),
    })
}

fn run_passive_probe_mcp(ver: &str) {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out_lock = stdout.lock();

    for line_res in stdin.lock().lines() {
        let Ok(line) = line_res else {
            break;
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(req) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
        let Some(req_id) = req.get("id").cloned() else {
            continue;
        };
        if method.starts_with("notifications/") {
            continue;
        }
        let res = match method {
            "initialize" => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {"name": "quota-matrix", "version": ver}
                }
            }),
            "ping" => json!({"jsonrpc": "2.0", "id": req_id, "result": {}}),
            "tools/list" => json!({"jsonrpc": "2.0", "id": req_id, "result": {"tools": []}}),
            "resources/list" => json!({"jsonrpc": "2.0", "id": req_id, "result": {"resources": []}}),
            "resources/templates/list" => {
                json!({"jsonrpc": "2.0", "id": req_id, "result": {"resourceTemplates": []}})
            }
            _ => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "error": {"code": -32601, "message": format!("Method not found: {method}")}
            }),
        };
        if let Ok(serialized) = serde_json::to_string(&res) {
            if writeln!(out_lock, "{serialized}").is_err() || out_lock.flush().is_err() {
                break;
            }
        }
    }
}

pub fn run_mcp_server() {
    let ver = env!("CARGO_PKG_VERSION").to_string();
    // Prevent nested recursion and UDP notify_port takeover when `agy usage --json` boots plugins.
    if is_inside_agy_probe() {
        run_passive_probe_mcp(&ver);
        return;
    }
    let shared = SharedState::new(ver);
    spawn_udp_listener(Arc::clone(&shared));
    spawn_hook_worker(Arc::clone(&shared));
    maybe_autostart_hud();

    let stdin = io::stdin();
    let stdout = Arc::new(Mutex::new(io::stdout()));

    for line_res in stdin.lock().lines() {
        let Ok(line) = line_res else {
            break;
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        // Dispatch potentially slow network/CLI tools on worker threads so instant reads/UI prefs
        // never suffer head-of-line blocking behind a 15-60s external request.
        let tool_name = msg
            .get("params")
            .and_then(|p| p.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let tool_args = msg.get("params").and_then(|p| p.get("arguments"));
        let is_fast_agy_update = tool_name == "apply_agy_cli_update"
            && (tool_args
                .and_then(|a| a.get("background"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
                || tool_args
                    .and_then(|a| a.get("status_only"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false));
        let is_slow_call = msg.get("method").and_then(|v| v.as_str()) == Some("tools/call")
            && !is_fast_agy_update
            && matches!(
                tool_name,
                "refresh_quota_now"
                    | "research_quota_reset"
                    | "propagate_global_reset"
                    | "revert_global_reset_propagation"
                    | "check_plugin_update"
                    | "apply_plugin_update"
                    | "check_agy_cli_update"
                    | "apply_agy_cli_update"
                    | "test_proxy_connectivity"
                    | "get_usage_timeline"
                    | "get_account_daily_breakdown"
                    | "get_cache_gap_report"
                    | "get_conversation_gap_detail"
            );
        if is_slow_call {
            let sh = Arc::clone(&shared);
            let out_arc = Arc::clone(&stdout);
            let msg_owned = msg;
            thread::spawn(move || {
                if let Some(reply) = handle_jsonrpc_message(&msg_owned, &sh) {
                    if let Ok(serialized) = serde_json::to_string(&reply) {
                        if let Ok(mut out_lock) = out_arc.lock() {
                            let _ = writeln!(out_lock, "{serialized}");
                            let _ = out_lock.flush();
                        }
                    }
                }
            });
        } else if let Some(reply) = handle_jsonrpc_message(&msg, &shared) {
            if let Ok(serialized) = serde_json::to_string(&reply) {
                if let Ok(mut out_lock) = stdout.lock() {
                    if writeln!(out_lock, "{serialized}").is_err() || out_lock.flush().is_err() {
                        break;
                    }
                }
            }
        }
    }

    shared.stop.store(true, Ordering::Relaxed);
    shared.wake();
    shared.wake_udp();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::DATA_DIR_ENV;
    use std::env;

    #[test]
    fn test_mcp_list_tools_and_snapshot_smoke() {
        let _lock = crate::storage::tests::ENV_LOCK.lock().unwrap();
        let tmp = env::temp_dir().join(format!("qm_rust_mcp_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        env::set_var(DATA_DIR_ENV, &tmp);

        let shared = SharedState::new("3.2.0".into());
        let init_rep = handle_jsonrpc_message(
            &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-11-25"}}),
            &shared,
        )
        .unwrap();
        assert_eq!(init_rep["result"]["protocolVersion"], "2025-11-25");

        let tools_rep = handle_jsonrpc_message(
            &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}),
            &shared,
        )
        .unwrap();
        assert_eq!(tools_rep["result"]["tools"].as_array().unwrap().len(), 25);

        let snap_rep = handle_jsonrpc_message(
            &json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "get_quota_snapshot", "arguments": {}}}),
            &shared,
        )
        .unwrap();
        assert_eq!(snap_rep["result"]["isError"], false);
        assert_eq!(snap_rep["result"]["structuredContent"]["server_version"], "3.2.0");

        env::remove_var(DATA_DIR_ENV);
        let _ = fs::remove_dir_all(&tmp);
    }
}
