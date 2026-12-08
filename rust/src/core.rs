use crate::analytics::{
    get_snapshot, record_active_span, record_conv_account_span, record_history, summary_text,
};
use crate::constants::POLL_FAIL_THRESHOLD;
use crate::ls_client::{fetch_user_status_opts, parse_status, LsError};
use crate::storage::{load_state, log_msg, now_epoch, save_state, send_hook_wakeup, state_lock};
use serde_json::{json, Map, Value};
use std::io::{self, Read};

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

pub fn tick(force_refresh: bool, conv_id: Option<&str>) -> Value {
    let now = now_epoch();
    if !force_refresh {
        let st = load_state();
        let last = st.get("last_poll").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let interval = st
            .get("config")
            .and_then(|c| c.get("poll_interval"))
            .and_then(|v| v.as_f64())
            .unwrap_or(30.0);
        if now - last < (interval * 0.4).clamp(3.0, 12.0) {
            if conv_id.is_some() {
                bind_hook_conv_fast(conv_id, Some(now));
            }
            return load_state();
        }
    }

    let timeout = if force_refresh { 5.0 } else { 3.0 };
    match fetch_user_status_opts(timeout, force_refresh) {
        Ok(payload) => match parse_status(&payload, now) {
            Ok(rec) => {
                let _g = state_lock();
                let mut st = load_state();
                apply_record(&mut st, &rec, now, conv_id);
                save_state(&st);
                st
            }
            Err(LsError::LoggedOut(msg)) => {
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
        },
        Err(LsError::LoggedOut(msg)) => {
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
            let inv_num = ev
                .get("invocationNum")
                .and_then(|v| v.as_i64())
                .unwrap_or(1);
            if inv_num <= 1 {
                let st = load_state();
                let last_poll = st.get("last_poll").and_then(|v| v.as_f64()).unwrap_or(0.0);
                if now_epoch() - last_poll > 10.0 {
                    tick_fn(false, cid_ref);
                } else {
                    bind_hook_conv_fast(cid_ref, None);
                }
            } else {
                bind_hook_conv_fast(cid_ref, None);
            }
            json!({})
        }
        "SessionStart" => {
            let st = load_state();
            let last_poll = st.get("last_poll").and_then(|v| v.as_f64()).unwrap_or(0.0);
            if now_epoch() - last_poll > 10.0 {
                tick_fn(false, cid_ref);
            } else {
                bind_hook_conv_fast(cid_ref, None);
            }
            json!({})
        }
        "Stop" => {
            let st = load_state();
            let last_poll = st.get("last_poll").and_then(|v| v.as_f64()).unwrap_or(0.0);
            if now_epoch() - last_poll > 3.0 {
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
    process_hook_event_with(ev, |force, cid| {
        let _ = tick(force, cid);
    })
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

    let woken = if let Some(obj) = ev.as_object() {
        let mut msg: Map<String, Value> = obj.clone();
        msg.entry("hookEventName")
            .or_insert_with(|| json!(hook_name));
        send_hook_wakeup(&msg)
    } else {
        false
    };

    let reply = if woken {
        if hook_name == "Stop" {
            json!({"decision": "allow"})
        } else {
            json!({})
        }
    } else {
        process_hook_event(&ev)
    };
    println!("{}", reply);
}

pub fn run_oneshot_cli() {
    let st = tick(false, None);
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
            st["last_poll"] = json!(now_epoch() - 30.0);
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
        assert_eq!(called, vec![false]);
        assert_eq!(r1, json!({}));

        called.clear();
        let rs = process_hook_event_with(
            &json!({"hookEventName": "Stop"}),
            |f, _| called.push(f),
        );
        assert_eq!(called, vec![true]);
        assert_eq!(rs, json!({"decision": "allow"}));

        let check_st = load_state();
        assert_eq!(check_st["version"], 6);

        env::remove_var(DATA_DIR_ENV);
        let _ = fs::remove_dir_all(&tmp);
    }
}
