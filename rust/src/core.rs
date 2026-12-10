use crate::agy_client::{
    check_agy_login_status, fetch_agy_status_with_known_login, is_inside_agy_probe, AgyError,
    LoginInfo,
};
use crate::analytics::{
    effective_pool, get_snapshot, record_active_span, record_conv_account_span, record_history,
    summary_text,
};
use crate::constants::{
    DEFAULT_STOP_COOLDOWN_SEC, EXHAUSTED_THRESHOLD, LOW_QUOTA_STOP_COOLDOWN_SEC,
    LOW_QUOTA_THRESHOLD, MIN_STOP_COOLDOWN_SEC, PANEL_OPEN_COOLDOWN_SEC, POLL_FAIL_THRESHOLD,
};
use crate::storage::{load_state, log_msg, now_epoch, save_state, send_hook_wakeup, state_lock};
use serde_json::{json, Map, Value};
use std::env;
use std::io::{self, Read};
use std::process::{Command, Stdio};

pub fn apply_record(st: &mut Value, rec: &Value, now: f64, conv_id: Option<&str>) {
    let Some(email) = rec
        .get("email")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return;
    };

    let prev_current = st
        .get("current")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    if !st.get("accounts").map(|v| v.is_object()).unwrap_or(false) {
        st["accounts"] = json!({});
    }
    let accts = st.get_mut("accounts").and_then(|v| v.as_object_mut()).unwrap();
    let entry = accts
        .entry(email.to_string())
        .or_insert_with(|| {
            json!({
                "email": email,
                "first_seen": now,
                "families": {},
                "history": [],
            })
        });

    if let Some(obj) = entry.as_object_mut() {
        obj.insert("email".into(), json!(email));
        if obj.get("first_seen").and_then(|v| v.as_f64()).unwrap_or(0.0) <= 0.0 {
            obj.insert("first_seen".into(), json!(now));
        }
        obj.insert("last_seen".into(), json!(now));
        if let Some(n) = rec.get("name").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
            obj.insert("name".into(), json!(n));
        }
        if let Some(p) = rec.get("plan").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
            obj.insert("plan".into(), json!(p));
        }
        if let Some(tid) = rec
            .get("tier_id")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        {
            obj.insert("tier_id".into(), json!(tid));
        }
        if let Some(av) = rec.get("avatar").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
            obj.insert("avatar".into(), json!(av));
        }
        if let Some(fams) = rec.get("families") {
            obj.insert("families".into(), fams.clone());
        }
        if let Some(wi) = rec.get("weekly_info") {
            obj.insert("weekly_info".into(), wi.clone());
        }

        // Live calibration: if this account had an unverified global reset propagation, mark it live-verified
        if let Some(grs) = obj.get_mut("global_reset_sync").and_then(|v| v.as_object_mut()) {
            if !grs.get("verified_live").and_then(|v| v.as_bool()).unwrap_or(false) {
                grs.insert("verified_live".into(), json!(true));
                grs.insert("verified_at".into(), json!(now));
            }
            obj.remove("_snapshot_before_reset");
        }

        record_history(entry, now);
    }

    st["current"] = json!(email);
    st["connected"] = json!(true);
    st["last_error"] = json!("");
    st["last_poll"] = json!(now);
    st["status_state"] = json!("connected");
    st["consecutive_errors"] = json!(0);

    record_active_span(st, email, now);
    if let Some(cid) = conv_id.map(str::trim).filter(|s| !s.is_empty()) {
        record_conv_account_span(st, cid, email, now);
    }

    if !prev_current.is_empty() && prev_current != email {
        log_msg(&format!("account switched: {prev_current} -> {email}"));
    }
}

pub fn bind_hook_conv_fast(conv_id: Option<&str>, now_override: Option<f64>) {
    let Some(cid) = conv_id.map(str::trim).filter(|s| !s.is_empty()) else {
        return;
    };
    let now = now_override.unwrap_or_else(now_epoch);
    let _g = state_lock();
    let mut st = load_state();
    let cur = st
        .get("current")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if cur.is_empty() {
        return;
    }
    record_conv_account_span(&mut st, cid, &cur, now);
    save_state(&st);
}

/// Computes the effective Stop Hook cooldown in seconds.
/// - Returns `0.0` when user selected manual-only (`poll_interval == 0`).
/// - Automatically tightens to `60s` while the active account's 5h quota is between
///   `1%` and `25%` so the final `0%` depletion & reset timestamp are captured before rotating accounts.
/// - Relaxes back to the configured cooldown once already at `0%` or `>= 25%`.
pub fn effective_stop_cooldown(st: &Value, now: f64) -> f64 {
    let configured = st
        .get("config")
        .and_then(|c| c.get("poll_interval"))
        .and_then(|v| v.as_f64())
        .unwrap_or(DEFAULT_STOP_COOLDOWN_SEC as f64);
    if configured <= 0.0 {
        return 0.0;
    }
    let base = configured.max(MIN_STOP_COOLDOWN_SEC as f64);
    let cur = st
        .get("current")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    if !cur.is_empty() {
        if let Some(acct) = st.get("accounts").and_then(|a| a.get(cur)) {
            if let Some(ep) = effective_pool(acct, now) {
                let wk_out = ep
                    .get("is_weekly_out")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let frac = ep.get("fraction").and_then(|v| v.as_f64()).unwrap_or(1.0);
                if !wk_out && frac > EXHAUSTED_THRESHOLD + 1e-6 && frac < LOW_QUOTA_THRESHOLD {
                    return base.min(LOW_QUOTA_STOP_COOLDOWN_SEC);
                }
            }
        }
    }
    base
}

/// Immediately updates `current`, clears any `suspended` circuit breaker, and attributes `conv_id`
/// to the new email when the lightweight `agy login --status` sentinel detects an account switch.
pub fn record_account_switch_fast(
    st: &mut Value,
    email: &str,
    now: f64,
    conv_id: Option<&str>,
) -> bool {
    let clean = email.trim();
    if clean.is_empty() {
        return false;
    }
    let prev_current = st
        .get("current")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let switched = !prev_current.eq_ignore_ascii_case(clean);

    if switched {
        if !st.get("accounts").map(|v| v.is_object()).unwrap_or(false) {
            st["accounts"] = json!({});
        }
        if let Some(accts) = st.get_mut("accounts").and_then(|v| v.as_object_mut()) {
            let entry = accts.entry(clean.to_string()).or_insert_with(|| {
                json!({
                    "email": clean,
                    "first_seen": now,
                    "last_seen": now,
                    "families": {},
                    "history": [],
                })
            });
            if let Some(obj) = entry.as_object_mut() {
                obj.insert("email".into(), json!(clean));
                if obj.get("first_seen").and_then(|v| v.as_f64()).unwrap_or(0.0) <= 0.0 {
                    obj.insert("first_seen".into(), json!(now));
                }
                obj.insert("last_seen".into(), json!(now));
            }
        }
        st["current"] = json!(clean);
        if st.get("status_state").and_then(|v| v.as_str()) == Some("suspended")
            || st.get("status_state").and_then(|v| v.as_str()) == Some("logged_out")
        {
            st["status_state"] = json!("switching");
            st["consecutive_errors"] = json!(0);
            st["last_error"] = json!("");
        }
        record_active_span(st, clean, now);
        if !prev_current.is_empty() {
            log_msg(&format!(
                "account switched (sentinel): {prev_current} -> {clean}"
            ));
        }
    }

    if let Some(cid) = conv_id.map(str::trim).filter(|s| !s.is_empty()) {
        record_conv_account_span(st, cid, clean, now);
    }

    switched
}

fn run_agy_fetch_and_apply_with_login(
    blocking: bool,
    conv_id: Option<&str>,
    now: f64,
    known_login: Option<LoginInfo>,
) -> Value {
    let timeout = if blocking { 20.0 } else { 18.0 };
    match fetch_agy_status_with_known_login(timeout, !blocking, known_login) {
        Ok(rec) => {
            let _g = state_lock();
            let mut st = load_state();
            apply_record(&mut st, &rec, now, conv_id);
            save_state(&st);
            st
        }
        Err(AgyError::Busy(_)) => {
            if conv_id.is_some() {
                bind_hook_conv_fast(conv_id, Some(now));
            }
            load_state()
        }
        Err(AgyError::NotInstalled(msg)) => {
            let _g = state_lock();
            let mut st = load_state();
            st["connected"] = json!(false);
            st["status_state"] = json!("offline");
            st["last_error"] = json!(msg);
            st["last_poll"] = json!(now);
            save_state(&st);
            st
        }
        Err(AgyError::LoggedOut(msg)) => {
            let _g = state_lock();
            let mut st = load_state();
            st["current"] = Value::Null;
            st["connected"] = json!(false);
            st["status_state"] = json!("logged_out");
            st["last_error"] = json!(msg);
            st["last_poll"] = json!(now);
            save_state(&st);
            st
        }
        Err(AgyError::Suspended(msg)) => {
            let _g = state_lock();
            let mut st = load_state();
            st["connected"] = json!(false);
            st["status_state"] = json!("suspended");
            st["last_error"] = json!(msg);
            st["last_poll"] = json!(now);
            save_state(&st);
            st
        }
        Err(e) => {
            let _g = state_lock();
            let mut st = load_state();
            let errs = st.get("consecutive_errors").and_then(|v| v.as_u64()).unwrap_or(0) + 1;
            st["consecutive_errors"] = json!(errs);
            st["last_error"] = json!(e.to_string());
            st["last_poll"] = json!(now);
            if errs as usize >= POLL_FAIL_THRESHOLD {
                st["connected"] = json!(false);
                st["status_state"] = json!("offline");
            } else {
                st["status_state"] = json!("switching");
            }
            save_state(&st);
            st
        }
    }
}

pub fn tick(force_refresh: bool, conv_id: Option<&str>) -> Value {
    if is_inside_agy_probe() {
        return load_state();
    }
    let now = now_epoch();
    if !force_refresh {
        let st = load_state();
        if st.get("status_state").and_then(|v| v.as_str()) == Some("suspended") {
            return st;
        }
        let last = st.get("last_poll").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let cooldown = effective_stop_cooldown(&st, now);
        if cooldown <= 0.0 || now - last < cooldown {
            if conv_id.is_some() {
                bind_hook_conv_fast(conv_id, Some(now));
            }
            return load_state();
        }
    }
    run_agy_fetch_and_apply_with_login(force_refresh, conv_id, now, None)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SentinelTrigger {
    SessionStart,
    PanelOpen,
    Stop,
}

pub fn sentinel_probe_and_sync_with<L, F>(
    trigger: SentinelTrigger,
    conv_id: Option<&str>,
    now: f64,
    mut login_fn: L,
    mut usage_fn: F,
) -> Value
where
    L: FnMut(bool) -> Result<LoginInfo, AgyError>,
    F: FnMut(Option<LoginInfo>, Option<&str>) -> Value,
{
    let st = load_state();
    let configured_cooldown = st
        .get("config")
        .and_then(|c| c.get("poll_interval"))
        .and_then(|v| v.as_f64())
        .unwrap_or(DEFAULT_STOP_COOLDOWN_SEC as f64);

    // Strictly respect manual-only mode (`poll_interval == 0`) during background chat hooks.
    if configured_cooldown <= 0.0 && trigger != SentinelTrigger::PanelOpen {
        if conv_id.is_some() {
            bind_hook_conv_fast(conv_id, Some(now));
        }
        return load_state();
    }

    let bypass_cache = trigger == SentinelTrigger::PanelOpen;
    match login_fn(bypass_cache) {
        Ok(login) => {
            let switched = {
                let _g = state_lock();
                let mut cur_st = load_state();
                let sw = record_account_switch_fast(&mut cur_st, &login.email, now, conv_id);
                if sw || conv_id.is_some() {
                    save_state(&cur_st);
                }
                sw
            };
            if switched {
                // Account rotated: immediately bypass cooldown & fetch new account quota.
                return usage_fn(Some(login), conv_id);
            }

            let cur_st = load_state();
            let suspended =
                cur_st.get("status_state").and_then(|v| v.as_str()) == Some("suspended");
            if suspended {
                return cur_st;
            }
            let last = cur_st
                .get("last_poll")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0);
            let connected = cur_st
                .get("connected")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);

            match trigger {
                SentinelTrigger::SessionStart => cur_st,
                SentinelTrigger::PanelOpen => {
                    if !connected || now - last >= PANEL_OPEN_COOLDOWN_SEC {
                        usage_fn(Some(login), conv_id)
                    } else {
                        cur_st
                    }
                }
                SentinelTrigger::Stop => {
                    let cd = effective_stop_cooldown(&cur_st, now);
                    if cd > 0.0 && now - last >= cd {
                        usage_fn(Some(login), conv_id)
                    } else {
                        cur_st
                    }
                }
            }
        }
        Err(AgyError::LoggedOut(msg)) => {
            let _g = state_lock();
            let mut cur_st = load_state();
            cur_st["current"] = Value::Null;
            cur_st["connected"] = json!(false);
            cur_st["status_state"] = json!("logged_out");
            cur_st["last_error"] = json!(msg);
            cur_st["last_poll"] = json!(now);
            save_state(&cur_st);
            cur_st
        }
        Err(AgyError::Suspended(msg)) => {
            let _g = state_lock();
            let mut cur_st = load_state();
            cur_st["connected"] = json!(false);
            cur_st["status_state"] = json!("suspended");
            cur_st["last_error"] = json!(msg);
            cur_st["last_poll"] = json!(now);
            save_state(&cur_st);
            cur_st
        }
        Err(AgyError::NotInstalled(msg)) => {
            let _g = state_lock();
            let mut cur_st = load_state();
            cur_st["connected"] = json!(false);
            cur_st["status_state"] = json!("offline");
            cur_st["last_error"] = json!(msg);
            cur_st["last_poll"] = json!(now);
            save_state(&cur_st);
            cur_st
        }
        Err(AgyError::Busy(_)) | Err(AgyError::Cli(_)) => {
            if conv_id.is_some() {
                bind_hook_conv_fast(conv_id, Some(now));
            }
            let cur_st = load_state();
            if cur_st.get("status_state").and_then(|v| v.as_str()) == Some("suspended") {
                return cur_st;
            }
            let last = cur_st
                .get("last_poll")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0);
            let connected = cur_st
                .get("connected")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            match trigger {
                SentinelTrigger::SessionStart => cur_st,
                SentinelTrigger::PanelOpen => {
                    if !connected || now - last >= PANEL_OPEN_COOLDOWN_SEC {
                        usage_fn(None, conv_id)
                    } else {
                        cur_st
                    }
                }
                SentinelTrigger::Stop => {
                    let cd = effective_stop_cooldown(&cur_st, now);
                    if cd > 0.0 && now - last >= cd {
                        usage_fn(None, conv_id)
                    } else {
                        cur_st
                    }
                }
            }
        }
    }
}

pub fn tick_panel_open() -> Value {
    if is_inside_agy_probe() {
        return load_state();
    }
    let now = now_epoch();
    sentinel_probe_and_sync_with(
        SentinelTrigger::PanelOpen,
        None,
        now,
        |bypass| check_agy_login_status(6.0, bypass),
        |known, cid| run_agy_fetch_and_apply_with_login(false, cid, now, known),
    )
}

pub fn extract_conv_id(ev: &Value) -> Option<String> {
    for k in ["conversationId", "conversation_id", "convId", "cid"] {
        if let Some(s) = ev.get(k).and_then(|v| v.as_str()) {
            let t = s.trim();
            if !t.is_empty() {
                return Some(t.to_string());
            }
        }
    }
    None
}

pub fn process_hook_event_with<F>(ev: &Value, mut tick_fn: F) -> Value
where
    F: FnMut(bool, Option<&str>),
{
    let hook_name = ev
        .get("hookEventName")
        .or_else(|| ev.get("event"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let cid = extract_conv_id(ev);
    let cid_ref = cid.as_deref();

    match hook_name {
        "PreInvocation" => {
            bind_hook_conv_fast(cid_ref, None);
            json!({})
        }
        "SessionStart" => {
            let st = load_state();
            let cooldown = st
                .get("config")
                .and_then(|c| c.get("poll_interval"))
                .and_then(|v| v.as_f64())
                .unwrap_or(DEFAULT_STOP_COOLDOWN_SEC as f64);
            if cooldown > 0.0 {
                tick_fn(false, cid_ref);
            } else {
                bind_hook_conv_fast(cid_ref, None);
            }
            json!({})
        }
        "Stop" => {
            let st = load_state();
            let cooldown = effective_stop_cooldown(&st, now_epoch());
            if cooldown > 0.0 {
                tick_fn(true, cid_ref);
            } else {
                bind_hook_conv_fast(cid_ref, None);
            }
            json!({"decision": "allow"})
        }
        _ => json!({}),
    }
}

pub fn process_hook_event(ev: &Value) -> Value {
    let now = now_epoch();
    process_hook_event_with(ev, |is_stop, cid| {
        let trigger = if is_stop {
            SentinelTrigger::Stop
        } else {
            SentinelTrigger::SessionStart
        };
        let _ = sentinel_probe_and_sync_with(
            trigger,
            cid,
            now,
            |bypass| check_agy_login_status(6.0, bypass),
            |known, c| run_agy_fetch_and_apply_with_login(false, c, now, known),
        );
    })
}

fn spawn_detached_bg_event(ev: &Value) -> bool {
    let Ok(exe) = env::current_exe() else {
        return false;
    };
    let Ok(raw) = serde_json::to_string(ev) else {
        return false;
    };
    let mut cmd = Command::new(exe);
    cmd.arg("--bg-event")
        .arg(raw)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
    }
    cmd.spawn().is_ok()
}

pub fn run_hook() {
    let mut raw = String::new();
    let _ = io::stdin().read_to_string(&mut raw);
    let ev: Value = serde_json::from_str(raw.trim()).unwrap_or_else(|_| json!({}));
    let hook_name = ev
        .get("hookEventName")
        .or_else(|| ev.get("event"))
        .and_then(|v| v.as_str())
        .unwrap_or("");

    if is_inside_agy_probe() {
        let reply = if hook_name == "Stop" {
            json!({"decision": "allow"})
        } else {
            json!({})
        };
        println!("{}", reply);
        return;
    }

    if hook_name != "Stop" && hook_name != "SessionStart" {
        let reply = process_hook_event(&ev);
        println!("{}", reply);
        return;
    }

    let woken = if let Some(obj) = ev.as_object() {
        let mut msg: Map<String, Value> = obj.clone();
        msg.entry("hookEventName")
            .or_insert_with(|| json!(hook_name));
        send_hook_wakeup(&msg)
    } else {
        false
    };

    if !woken {
        // Run async so SessionStart / Stop hooks never block Antigravity turns.
        if !spawn_detached_bg_event(&ev) {
            let _ = process_hook_event(&ev);
        }
    }
    if hook_name == "Stop" {
        println!("{}", json!({"decision": "allow"}));
    } else {
        println!("{}", json!({}));
    }
}

pub fn run_oneshot_cli() {
    let st = tick(true, None);
    let snap = get_snapshot(&st, None);
    println!("{}", summary_text(&snap));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::DATA_DIR_ENV;
    use crate::storage::{default_state, load_state, save_state, state_lock};
    use std::env;
    use std::fs;

    #[test]
    fn test_hooks_preinvocation_debounce_and_stop_decision() {
        let _lock = crate::storage::tests::ENV_LOCK.lock().unwrap();
        let tmp = env::temp_dir().join(format!("qm_rust_hook_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        env::set_var(DATA_DIR_ENV, &tmp);

        {
            let _g = state_lock();
            let mut st = default_state();
            st["last_poll"] = json!(now_epoch() - 300.0);
            save_state(&st);
        }

        let mut called: Vec<bool> = Vec::new();
        let r2 = process_hook_event_with(
            &json!({"hookEventName": "PreInvocation", "invocationNum": 2}),
            |f, _| called.push(f),
        );
        assert!(called.is_empty());
        assert_eq!(r2, json!({}));

        let r1 = process_hook_event_with(
            &json!({"hookEventName": "PreInvocation", "invocationNum": 1}),
            |f, _| called.push(f),
        );
        assert!(called.is_empty());
        assert_eq!(r1, json!({}));

        let rs0 = process_hook_event_with(
            &json!({"hookEventName": "SessionStart"}),
            |f, _| called.push(f),
        );
        assert_eq!(called, vec![false]);
        assert_eq!(rs0, json!({}));

        called.clear();
        let rs = process_hook_event_with(
            &json!({"hookEventName": "Stop"}),
            |f, _| called.push(f),
        );
        assert_eq!(called, vec![true]);
        assert_eq!(rs, json!({"decision": "allow"}));

        let check_st = load_state();
        assert_eq!(check_st["version"], crate::constants::STATE_VERSION);

        env::remove_var(DATA_DIR_ENV);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_effective_stop_cooldown_low_quota_and_manual() {
        let now = 1_800_000_000.0;
        let mut st = default_state();
        st["current"] = json!("rot@example.com");
        st["config"]["poll_interval"] = json!(180);

        // 50% remaining -> normal 180s cooldown
        st["accounts"]["rot@example.com"] = json!({
            "email": "rot@example.com",
            "families": {"Gemini": {"label": "Gemini", "fraction": 0.50, "reset": now + 7200.0, "window": "5h", "updated": now}},
        });
        assert_eq!(effective_stop_cooldown(&st, now), 180.0);

        // 18% remaining (< 25%) -> automatically tightens to 60s before depletion
        st["accounts"]["rot@example.com"]["families"]["Gemini"]["fraction"] = json!(0.18);
        assert_eq!(effective_stop_cooldown(&st, now), 60.0);

        // 0% already captured -> relaxes back to 180s
        st["accounts"]["rot@example.com"]["families"]["Gemini"]["fraction"] = json!(0.0);
        assert_eq!(effective_stop_cooldown(&st, now), 180.0);

        // Manual-only (poll_interval == 0) stays 0.0 even when low
        st["accounts"]["rot@example.com"]["families"]["Gemini"]["fraction"] = json!(0.10);
        st["config"]["poll_interval"] = json!(0);
        assert_eq!(effective_stop_cooldown(&st, now), 0.0);
    }

    #[test]
    fn test_sentinel_detects_switch_breaks_cooldown_and_clears_suspension() {
        let _lock = crate::storage::tests::ENV_LOCK.lock().unwrap();
        let tmp = env::temp_dir().join(format!("qm_rust_sentinel_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        env::set_var(DATA_DIR_ENV, &tmp);

        let now = 1_800_000_000.0;
        {
            let _g = state_lock();
            let mut st = default_state();
            st["current"] = json!("old_suspended@example.com");
            st["status_state"] = json!("suspended");
            st["connected"] = json!(false);
            st["last_poll"] = json!(now - 5.0); // deep inside cooldown!
            st["accounts"]["old_suspended@example.com"] = json!({
                "email": "old_suspended@example.com",
                "families": {},
            });
            save_state(&st);
        }

        // 1. Same account on SessionStart: zero usage fetch
        let mut usage_calls = 0usize;
        let _ = sentinel_probe_and_sync_with(
            SentinelTrigger::SessionStart,
            Some("cid-old"),
            now,
            |_| {
                Ok(LoginInfo {
                    email: "old_suspended@example.com".into(),
                    auth_method: "Google OAuth".into(),
                })
            },
            |_, _| {
                usage_calls += 1;
                load_state()
            },
        );
        assert_eq!(usage_calls, 0);

        // 2. Rotated to new healthy account on SessionStart: immediately breaks cooldown,
        //    clears suspended circuit breaker, binds conv_id to NEW account, and triggers usage fetch!
        let mut fetched_email = String::new();
        let _ = sentinel_probe_and_sync_with(
            SentinelTrigger::SessionStart,
            Some("cid-new"),
            now,
            |_| {
                Ok(LoginInfo {
                    email: "fresh_alt@example.com".into(),
                    auth_method: "Google OAuth".into(),
                })
            },
            |known, _| {
                usage_calls += 1;
                fetched_email = known.map(|l| l.email).unwrap_or_default();
                load_state()
            },
        );
        assert_eq!(usage_calls, 1);
        assert_eq!(fetched_email, "fresh_alt@example.com");

        let after = load_state();
        assert_eq!(after["current"], "fresh_alt@example.com");
        assert_eq!(after["status_state"], "switching");
        assert_eq!(
            after["conv_accounts"]["cid-new"][0][2],
            "fresh_alt@example.com"
        );

        // 3. Same account inside Stop cooldown while 5h is low (15%, 70s ago): triggers usage fetch
        {
            let _g = state_lock();
            let mut st = load_state();
            st["connected"] = json!(true);
            st["status_state"] = json!("connected");
            st["last_poll"] = json!(now - 70.0);
            st["accounts"]["fresh_alt@example.com"]["families"] = json!({
                "Gemini": {"label": "Gemini", "fraction": 0.15, "reset": now + 3600.0, "window": "5h", "updated": now - 70.0}
            });
            save_state(&st);
        }
        let mut low_stop_calls = 0usize;
        let _ = sentinel_probe_and_sync_with(
            SentinelTrigger::Stop,
            Some("cid-new"),
            now,
            |_| {
                Ok(LoginInfo {
                    email: "fresh_alt@example.com".into(),
                    auth_method: "Google OAuth".into(),
                })
            },
            |_, _| {
                low_stop_calls += 1;
                load_state()
            },
        );
        assert_eq!(low_stop_calls, 1);

        env::remove_var(DATA_DIR_ENV);
        let _ = fs::remove_dir_all(&tmp);
    }
}
