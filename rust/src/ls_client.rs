use crate::constants::{avatar_re, is_gemini_label, normalize_label, WEEKLY_LIMIT_FRACTION};
use crate::storage::{ls_endpoint_path, now_epoch};
use chrono::DateTime;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

#[derive(Debug, Clone)]
pub enum LsError {
    LoggedOut(String),
    Rpc(String),
}

impl std::fmt::Display for LsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LsError::LoggedOut(m) | LsError::Rpc(m) => write!(f, "{m}"),
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct LsEndpoint {
    pub host: String,
    pub port: u16,
    pub csrf_token: String,
    pub pid: Option<u32>,
    pub source: String,
    pub mtime: SystemTime,
}

#[cfg(windows)]
pub fn pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(dwDesiredAccess: u32, bInheritHandle: i32, dwProcessId: u32) -> isize;
        fn GetExitCodeProcess(hProcess: isize, lpExitCode: *mut u32) -> i32;
        fn CloseHandle(hObject: isize) -> i32;
    }
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const STILL_ACTIVE: u32 = 259;
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle == 0 {
            return false;
        }
        let mut exit_code: u32 = 0;
        let ok = GetExitCodeProcess(handle, &mut exit_code);
        CloseHandle(handle);
        ok != 0 && exit_code == STILL_ACTIVE
    }
}

#[cfg(not(windows))]
pub fn pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    PathBuf::from(format!("/proc/{pid}")).exists()
}

fn home_dir() -> PathBuf {
    env::var_os("USERPROFILE")
        .or_else(|| env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn daemon_dirs() -> Vec<PathBuf> {
    let home = home_dir();
    vec![
        home.join(".gemini").join("antigravity").join("daemon"),
        home.join(".gemini").join("antigravity-ide").join("daemon"),
    ]
}

fn parse_port(val: Option<&Value>) -> u16 {
    match val {
        Some(Value::Number(n)) => n.as_u64().unwrap_or(0) as u16,
        Some(Value::String(s)) => s.trim().parse::<u16>().unwrap_or(0),
        _ => 0,
    }
}

#[inline]
fn normalize_host(raw: &str) -> String {
    let h = raw
        .trim()
        .trim_start_matches("http://")
        .trim_start_matches("https://");
    if h.is_empty() || h.eq_ignore_ascii_case("localhost") {
        "127.0.0.1".to_string()
    } else {
        h.to_string()
    }
}

pub fn discover_endpoints() -> Vec<LsEndpoint> {
    let mut found = Vec::new();
    let mut seen: HashSet<(String, u16, String)> = HashSet::new();
    let mut push_unique = |ep: LsEndpoint| {
        if ep.port == 0 {
            return;
        }
        let key = (ep.host.clone(), ep.port, ep.csrf_token.clone());
        if seen.insert(key) {
            found.push(ep);
        }
    };

    if let (Ok(addr), Ok(tok)) = (
        env::var("ANTIGRAVITY_LS_ADDRESS"),
        env::var("ANTIGRAVITY_CSRF_TOKEN"),
    ) {
        let trimmed = addr.trim();
        let tok_t = tok.trim();
        if !trimmed.is_empty() && !tok_t.is_empty() {
            let (host, port) = if let Some((h, p)) = trimmed.rsplit_once(':') {
                (normalize_host(h), p.trim().parse::<u16>().unwrap_or(0))
            } else {
                ("127.0.0.1".to_string(), trimmed.parse::<u16>().unwrap_or(0))
            };
            push_unique(LsEndpoint {
                host,
                port,
                csrf_token: tok_t.to_string(),
                pid: None,
                source: "env".into(),
                mtime: SystemTime::now(),
            });
        }
    }

    if let Ok(raw) = fs::read_to_string(ls_endpoint_path()) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            let cached_pid = v.get("pid").and_then(|x| x.as_u64()).map(|p| p as u32);
            let pid_ok = match cached_pid {
                Some(p) => pid_alive(p),
                None => false, // legacy endpoint without pid may be stale; prefer verified live daemon
            };
            let port = parse_port(v.get("port").or_else(|| v.get("httpPort")));
            let csrf = v
                .get("csrf_token")
                .or_else(|| v.get("csrfToken"))
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let host = normalize_host(
                v.get("host")
                    .and_then(|x| x.as_str())
                    .unwrap_or("127.0.0.1"),
            );
            if pid_ok && port > 0 && !csrf.is_empty() {
                push_unique(LsEndpoint {
                    host,
                    port,
                    csrf_token: csrf,
                    pid: cached_pid,
                    source: "cached_endpoint".into(),
                    mtime: SystemTime::now(),
                });
            }
        }
    }

    let mut daemon_eps = Vec::new();
    for dir in daemon_dirs() {
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let Ok(raw) = fs::read_to_string(&path) else {
                continue;
            };
            let Ok(v) = serde_json::from_str::<Value>(&raw) else {
                continue;
            };
            let pid = v.get("pid").and_then(|x| x.as_u64()).map(|p| p as u32);
            if let Some(p) = pid {
                if !pid_alive(p) {
                    continue;
                }
            }
            let port = parse_port(v.get("httpPort").or_else(|| v.get("port")));
            let csrf = v
                .get("csrfToken")
                .or_else(|| v.get("csrf_token"))
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if port > 0 && !csrf.is_empty() {
                daemon_eps.push(LsEndpoint {
                    host: "127.0.0.1".into(),
                    port,
                    csrf_token: csrf,
                    pid,
                    source: path.display().to_string(),
                    mtime,
                });
            }
        }
    }
    daemon_eps.sort_by(|a, b| b.mtime.cmp(&a.mtime));
    for ep in daemon_eps {
        push_unique(ep);
    }

    found
}

fn shared_ls_agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_millis(250))
            .timeout_read(Duration::from_secs(5))
            .timeout_write(Duration::from_secs(2))
            .build()
    })
}

pub fn post_rpc_timeout(
    agent: &ureq::Agent,
    ep: &LsEndpoint,
    method: &str,
    body: &Value,
    timeout: Duration,
) -> Result<Value, LsError> {
    let url = format!(
        "http://{}:{}/exa.language_server_pb.LanguageServerService/{}",
        ep.host, ep.port, method
    );
    let payload_str = serde_json::to_string(body).map_err(|e| LsError::Rpc(e.to_string()))?;
    let resp = agent
        .post(&url)
        .timeout(timeout)
        .set("Content-Type", "application/json")
        .set("x-codeium-csrf-token", &ep.csrf_token)
        .send_string(&payload_str);
    match resp {
        Ok(r) => {
            let txt = r
                .into_string()
                .map_err(|e| LsError::Rpc(format!("{method} read: {e}")))?;
            serde_json::from_str::<Value>(&txt)
                .map_err(|e| LsError::Rpc(format!("{method} invalid json: {e}")))
        }
        Err(ureq::Error::Status(code, r)) => {
            let txt = r.into_string().unwrap_or_default();
            if code == 401 || code == 403 {
                Err(LsError::LoggedOut(format!("HTTP {code}: {txt}")))
            } else {
                Err(LsError::Rpc(format!("HTTP {code}: {txt}")))
            }
        }
        Err(e) => Err(LsError::Rpc(format!("{method}: {e}"))),
    }
}

#[allow(dead_code)]
pub fn post_rpc(
    agent: &ureq::Agent,
    ep: &LsEndpoint,
    method: &str,
    body: &Value,
) -> Result<Value, LsError> {
    post_rpc_timeout(agent, ep, method, body, Duration::from_secs(4))
}

fn save_last_endpoint(ep: &LsEndpoint) {
    let p = ls_endpoint_path();
    let v = json!({
        "host": normalize_host(&ep.host),
        "port": ep.port,
        "csrf_token": ep.csrf_token,
        "pid": ep.pid,
        "updated": now_epoch(),
    });
    if let Some(par) = p.parent() {
        let _ = fs::create_dir_all(par);
    }
    if let Ok(s) = serde_json::to_string(&v) {
        let _ = fs::write(p, s);
    }
}

pub fn fetch_user_status_opts(timeout_sec: f64, force_refresh: bool) -> Result<Value, LsError> {
    let eps = discover_endpoints();
    if eps.is_empty() {
        return Err(LsError::Rpc(
            "未检测到运行中的 Antigravity Language Server".into(),
        ));
    }
    let agent = shared_ls_agent();
    let timeout = Duration::from_secs_f64(timeout_sec.max(0.5));
    let status_req = json!({
        "metadata": {
            "ideName": "antigravity",
            "extensionName": "antigravity",
            "locale": "en"
        }
    });
    let mut last_err = LsError::Rpc("Language Server 无响应".into());
    for ep in eps {
        match post_rpc_timeout(agent, &ep, "GetUserStatus", &status_req, timeout) {
            Ok(mut payload) => {
                save_last_endpoint(&ep);
                if let Ok(qs) = post_rpc_timeout(
                    agent,
                    &ep,
                    "RetrieveUserQuotaSummary",
                    &json!({"forceRefresh": force_refresh}),
                    timeout,
                ) {
                    if let Some(obj) = payload.as_object_mut() {
                        obj.insert("_quotaSummary".into(), qs);
                    }
                }
                return Ok(payload);
            }
            Err(e) => {
                last_err = e;
            }
        }
    }
    Err(last_err)
}

#[allow(dead_code)]
pub fn fetch_user_status(timeout_sec: f64) -> Result<Value, LsError> {
    fetch_user_status_opts(timeout_sec, true)
}

pub fn iso_to_epoch(raw: Option<&str>) -> f64 {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return 0.0;
    };
    DateTime::parse_from_rfc3339(s)
        .map(|dt| dt.timestamp() as f64 + (dt.timestamp_subsec_nanos() as f64) / 1e9)
        .unwrap_or(0.0)
}

fn extract_summary_groups<'a>(payload: &'a Value) -> Vec<&'a Value> {
    let qs = payload.get("_quotaSummary").or_else(|| {
        if payload.get("groups").is_some() || payload.get("response").is_some() {
            Some(payload)
        } else {
            None
        }
    });
    let Some(qs) = qs else {
        return Vec::new();
    };
    qs.get("response")
        .and_then(|r| r.get("groups"))
        .or_else(|| qs.get("groups"))
        .and_then(|g| g.as_array())
        .map(|arr| arr.iter().collect())
        .unwrap_or_default()
}

fn find_gemini_group<'a>(groups: &[&'a Value]) -> Option<&'a Value> {
    if groups.is_empty() {
        return None;
    }
    for g in groups {
        let name = g
            .get("displayName")
            .or_else(|| g.get("groupId"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if name.contains("gemini") || name.contains("orchestrator") {
            return Some(*g);
        }
    }
    groups.first().copied()
}

fn parse_bucket_window(b: &Value, now: f64) -> (&'static str, f64, f64) {
    let win_raw = b
        .get("window")
        .or_else(|| b.get("bucketId"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let frac = b
        .get("remainingFraction")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0)
        .clamp(0.0, 1.0);
    let reset = iso_to_epoch(b.get("resetTime").and_then(|v| v.as_str()));
    let win = if win_raw.contains("week") || win_raw == "1w" || win_raw.contains("7d") {
        "weekly"
    } else if win_raw.contains("5h") || win_raw.contains("hour") {
        "5h"
    } else if reset > now && reset - now > 24.0 * 3600.0 {
        "weekly"
    } else {
        "5h"
    };
    (win, frac, reset)
}

pub fn extract_summary_gemini_buckets(
    payload: &Value,
    now: f64,
) -> (Option<(f64, f64)>, Option<(f64, f64)>, Vec<Value>) {
    let groups = extract_summary_groups(payload);
    let Some(g) = find_gemini_group(&groups) else {
        let banked = payload
            .get("_quotaSummary")
            .and_then(|q| q.get("response").or(Some(q)))
            .and_then(|r| r.get("bankedResets"))
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        return (None, None, banked);
    };
    let mut b5h: Option<(f64, f64)> = None;
    let mut bwk: Option<(f64, f64)> = None;
    if let Some(buckets) = g.get("buckets").and_then(|v| v.as_array()) {
        for b in buckets {
            let (win, frac, reset) = parse_bucket_window(b, now);
            if win == "weekly" && bwk.is_none() {
                bwk = Some((frac, reset));
            } else if win == "5h" && b5h.is_none() {
                b5h = Some((frac, reset));
            }
        }
    }
    let banked = payload
        .get("_quotaSummary")
        .and_then(|q| q.get("response").or(Some(q)))
        .and_then(|r| r.get("bankedResets"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    (b5h, bwk, banked)
}

pub fn parse_status(payload: &Value, now: f64) -> Result<Value, LsError> {
    let us = payload
        .get("userStatus")
        .ok_or_else(|| LsError::LoggedOut("Missing userStatus".into()))?;
    let email = us
        .get("email")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if email.is_empty() {
        return Err(LsError::LoggedOut("当前未登录 Antigravity 账号".into()));
    }
    let name = us
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let plan = us
        .get("planStatus")
        .and_then(|p| p.get("planInfo"))
        .and_then(|pi| pi.get("planName").or_else(|| pi.get("teamsTier")))
        .or_else(|| us.get("userTier").and_then(|t| t.get("name")))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();

    let mut avatar = String::new();
    for cand in [
        us.get("avatar").and_then(|v| v.as_str()),
        us.get("profileImage").and_then(|v| v.as_str()),
    ] {
        if let Some(s) = cand {
            let t = s.trim();
            if t.len() <= 12000 && avatar_re().is_match(t) {
                avatar = t.to_string();
                break;
            }
        }
    }

    let (b5h, bwk, _banked) = extract_summary_gemini_buckets(payload, now);
    let week_locked = bwk
        .map(|(wf, wr)| wf <= WEEKLY_LIMIT_FRACTION && (wr <= 0.0 || wr > now))
        .unwrap_or(false);

    let mut families = serde_json::Map::new();
    if let Some(configs) = us
        .get("cascadeModelConfigData")
        .and_then(|c| c.get("clientModelConfigs"))
        .and_then(|v| v.as_array())
    {
        for cfg in configs {
            let raw_label = cfg.get("label").and_then(|v| v.as_str()).unwrap_or("");
            if !is_gemini_label(raw_label) {
                continue;
            }
            let norm = normalize_label(raw_label);
            if norm.is_empty() || families.contains_key(&norm) {
                continue;
            }
            let qi = cfg.get("quotaInfo");
            let model_frac = qi
                .and_then(|q| q.get("remainingFraction"))
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0)
                .clamp(0.0, 1.0);
            let model_reset = iso_to_epoch(
                qi.and_then(|q| q.get("resetTime"))
                    .and_then(|v| v.as_str()),
            );

            let (eff_frac, eff_reset, eff_window) = if week_locked {
                let wr = bwk.map(|x| x.1).filter(|&r| r > 0.0).unwrap_or(model_reset);
                (0.0, wr, "weekly")
            } else if let Some((f5, r5)) = b5h {
                let use_r = if r5 > 0.0 { r5 } else { model_reset };
                (f5, use_r, "5h")
            } else if model_reset > now && model_reset - now > 24.0 * 3600.0 {
                (model_frac, model_reset, "weekly")
            } else {
                (model_frac, model_reset, "5h")
            };

            families.insert(
                norm.clone(),
                json!({
                    "label": norm,
                    "fraction": eff_frac,
                    "reset": eff_reset,
                    "window": eff_window,
                    "updated": now,
                }),
            );
        }
    }

    // Fallback when _quotaSummary had 5h bucket but clientModelConfigs was empty
    if families.is_empty() {
        if let Some((f5, r5)) = b5h {
            let (ef, er, ew) = if week_locked {
                (0.0, bwk.map(|x| x.1).unwrap_or(r5), "weekly")
            } else {
                (f5, r5, "5h")
            };
            families.insert(
                "Gemini".into(),
                json!({
                    "label": "Gemini",
                    "fraction": ef,
                    "reset": er,
                    "window": ew,
                    "updated": now,
                }),
            );
        }
    }

    let weekly_info = bwk.map(|(wf, wr)| {
        json!({
            "fraction": wf,
            "reset": wr,
            "updated": now,
        })
    });

    let mut out = json!({
        "email": email,
        "name": name,
        "plan": plan,
        "families": Value::Object(families),
    });
    if !avatar.is_empty() {
        out["avatar"] = json!(avatar);
    }
    if let Some(wi) = weekly_info {
        out["weekly_info"] = wi;
    }
    Ok(out)
}

pub fn probe_quota_sources(timeout_sec: f64) -> Value {
    let now = now_epoch();
    let eps = discover_endpoints();
    if eps.is_empty() {
        return json!({"connected": false, "error": "未检测到运行中的 Language Server"});
    }
    let agent = shared_ls_agent();
    let timeout = Duration::from_secs_f64(timeout_sec.max(0.5));
    let status_req = json!({"metadata": {"ideName": "antigravity", "extensionName": "antigravity", "locale": "en"}});
    let mut last_err = String::from("Language Server 无响应");

    for ep in eps {
        match post_rpc_timeout(agent, &ep, "GetUserStatus", &status_req, timeout) {
            Ok(status_payload) => {
                let email = status_payload
                    .get("userStatus")
                    .and_then(|u| u.get("email"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if email.is_empty() {
                    return json!({"connected": false, "error": "当前未登录 Antigravity 账号"});
                }
                let mut status_5h: Option<f64> = None;
                if let Some(cfgs) = status_payload
                    .get("userStatus")
                    .and_then(|u| u.get("cascadeModelConfigData"))
                    .and_then(|c| c.get("clientModelConfigs"))
                    .and_then(|v| v.as_array())
                {
                    for c in cfgs {
                        let lbl = c.get("label").and_then(|v| v.as_str()).unwrap_or("");
                        if is_gemini_label(lbl) {
                            if let Some(f) = c
                                .get("quotaInfo")
                                .and_then(|q| q.get("remainingFraction"))
                                .and_then(|v| v.as_f64())
                            {
                                status_5h = Some(f);
                                break;
                            }
                        }
                    }
                }

                let cached_res = post_rpc_timeout(
                    agent,
                    &ep,
                    "RetrieveUserQuotaSummary",
                    &json!({"forceRefresh": false}),
                    timeout,
                )
                .ok();
                let rt_res = post_rpc_timeout(
                    agent,
                    &ep,
                    "RetrieveUserQuotaSummary",
                    &json!({"forceRefresh": true}),
                    timeout,
                )
                .ok();

                let cached_5h = cached_res
                    .as_ref()
                    .and_then(|v| extract_summary_gemini_buckets(v, now).0.map(|x| x.0));
                let (rt_5h, rt_reset_ms, rt_wk, banked) = if let Some(ref rt) = rt_res {
                    let (b5, bw, bk) = extract_summary_gemini_buckets(rt, now);
                    (
                        b5.map(|x| x.0),
                        b5.map(|x| (x.1 * 1000.0).round() as i64).filter(|&ms| ms > 0),
                        bw.map(|x| x.0),
                        bk,
                    )
                } else {
                    (None, None, None, Vec::new())
                };

                return json!({
                    "connected": true,
                    "email": email,
                    "status_5h": status_5h,
                    "cached_5h": cached_5h,
                    "realtime_5h": rt_5h,
                    "realtime_wk": rt_wk,
                    "realtime_reset_ms": rt_reset_ms,
                    "banked_resets": banked,
                    "probed_at_ms": (now * 1000.0).round() as i64,
                });
            }
            Err(e) => {
                last_err = e.to_string();
            }
        }
    }
    json!({"connected": false, "error": last_err})
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn iso(ep: f64) -> String {
        chrono::Utc
            .timestamp_opt(ep as i64, 0)
            .single()
            .unwrap()
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string()
    }

    fn sample_payload(now: f64, frac_5h: f64, frac_wk: f64) -> Value {
        let h5_rst = iso(now + 4.0 * 3600.0 + 30.0 * 60.0);
        let wk_rst = iso(now + 4.0 * 86400.0 + 18.0 * 3600.0);
        json!({
            "userStatus": {
                "email": "alpha_tester@example.com",
                "name": "Alpha",
                "cascadeModelConfigData": {
                    "clientModelConfigs": [
                        {"label": "Gemini 3.0 Pro (High)", "quotaInfo": {"remainingFraction": frac_5h, "resetTime": h5_rst}},
                        {"label": "Claude 4 Sonnet", "quotaInfo": {"remainingFraction": 0.99, "resetTime": wk_rst}},
                    ]
                }
            },
            "_quotaSummary": {
                "response": {
                    "groups": [{
                        "displayName": "Gemini Models",
                        "buckets": [
                            {"bucketId": "gemini-5h", "window": "5h", "remainingFraction": frac_5h, "resetTime": h5_rst},
                            {"bucketId": "gemini-weekly", "window": "weekly", "remainingFraction": frac_wk, "resetTime": wk_rst},
                        ]
                    }]
                }
            }
        })
    }

    #[test]
    fn test_logged_out_raises() {
        let res = parse_status(&json!({"userStatus": {}}), 1_800_000_000.0);
        assert!(matches!(res, Err(LsError::LoggedOut(_))));
    }

    #[test]
    fn test_weekly_zero_and_threshold_zeroes_5h() {
        let now = 1_800_000_000.0;
        let parsed = parse_status(&sample_payload(now, 0.76, 0.0), now).unwrap();
        let keys: Vec<_> = parsed["families"].as_object().unwrap().keys().cloned().collect();
        assert_eq!(keys, vec!["Gemini 3.0 Pro"]);
        let fam = &parsed["families"]["Gemini 3.0 Pro"];
        assert_eq!(fam["fraction"], 0.0);
        assert_eq!(fam["window"], "weekly");

        let parsed5 = parse_status(&sample_payload(now, 0.82, 0.05), now).unwrap();
        assert_eq!(parsed5["families"]["Gemini 3.0 Pro"]["fraction"], 0.0);
        assert_eq!(parsed5["families"]["Gemini 3.0 Pro"]["window"], "weekly");
    }

    #[test]
    fn test_healthy_weekly_preserves_5h_bucket() {
        let now = 1_800_000_000.0;
        let parsed = parse_status(&sample_payload(now, 0.42, 0.75), now).unwrap();
        let fam = &parsed["families"]["Gemini 3.0 Pro"];
        assert!((fam["fraction"].as_f64().unwrap() - 0.42).abs() < 1e-4);
        assert_eq!(fam["window"], "5h");
    }
}
