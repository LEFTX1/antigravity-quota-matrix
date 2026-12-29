pub use crate::agy_client::unified_session_mtime_epoch;
use crate::agy_client::{
    check_agy_login_status, fetch_agy_status_with_known_login, is_inside_agy_probe,
    safe_fallback_email_for_state, AgyError, LoginInfo, EMAIL_LOOKUP_TIMEOUT_ERR,
};
use crate::analytics::{
    effective_pool, get_snapshot, record_active_span, record_conv_account_span, record_history,
    summary_text,
};
use crate::constants::{
    DEFAULT_STOP_COOLDOWN_SEC, EXHAUSTED_THRESHOLD, LOW_QUOTA_STOP_COOLDOWN_SEC,
    LOW_QUOTA_THRESHOLD, LOW_WEEKLY_THRESHOLD, MIN_STOP_COOLDOWN_SEC, PANEL_OPEN_COOLDOWN_SEC,
    POLL_FAIL_THRESHOLD, RESET_CROSSING_GRACE_SEC, RESET_CROSSING_RETRY_COOLDOWN_SEC,
    RESET_CROSSING_WINDOW_SEC, WEEKLY_LIMIT_FRACTION,
};
use crate::storage::{load_state, log_msg, now_epoch, save_state, send_hook_wakeup, state_lock};
use crate::updater::{apply_agy_cli_update, check_agy_cli_update};
use serde_json::{json, Map, Value};
use std::env;
use std::io::{self, Read};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const SELF_HEAL_COOLDOWN_SEC: u64 = 600;

fn self_heal_guard() -> &'static Mutex<Option<(Instant, String)>> {
    static G: OnceLock<Mutex<Option<(Instant, String)>>> = OnceLock::new();
    G.get_or_init(|| Mutex::new(None))
}

fn error_backoff_sec(st: &Value) -> f64 {
    let errs = st
        .get("consecutive_errors")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    if errs == 0 {
        return 0.0;
    }
    let exp = (errs.saturating_sub(1)).min(5) as u32;
    (30.0 * (1u64 << exp) as f64).min(600.0)
}

/// When `agy` reports `not signed in` (often right after Antigravity Desktop updates its unified
/// sign-in format while `agy` CLI is still on an older version), check the official CLI manifest.
/// - If `auto_update_agy_cli` is enabled and a newer `agy` CLI exists, update silently (SHA-512
///   verified via smart proxy) and immediately re-probe login + quota.
/// - Otherwise return a rich diagnostic error hinting the exact upgrade available.
fn try_self_heal_logged_out(
    blocking: bool,
    conv_id: Option<&str>,
    now: f64,
    orig_msg: &str,
) -> Result<Value, String> {
    let st_snap = load_state();
    let auto_upd = st_snap
        .get("config")
        .and_then(|c| c.get("auto_update_agy_cli"))
        .and_then(|v| v.as_bool())
        .unwrap_or(true);

    let chk = check_agy_cli_update(blocking);
    let has_upd = chk.get("has_update").and_then(|v| v.as_bool()).unwrap_or(false);
    let cur_ver = chk
        .get("current_version")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let latest_ver = chk
        .get("latest_version")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();

    if !has_upd || latest_ver.is_empty() {
        return Err(orig_msg.to_string());
    }

    if !auto_upd {
        return Err(format!(
            "登录态未同步：检测到官方 agy CLI 有新版本 (v{cur_ver} → v{latest_ver})，桌面端升级后旧版 CLI 可能无法读取新登录态，请点击「一键更新 agy CLI」修复。"
        ));
    }

    let skip_due_to_cooldown = {
        let g = self_heal_guard().lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, ref ver)) = *g {
            ver == &latest_ver && at.elapsed() < Duration::from_secs(SELF_HEAL_COOLDOWN_SEC)
        } else {
            false
        }
    };
    if skip_due_to_cooldown {
        return Err(format!(
            "登录态未同步：agy CLI 存在新版 v{latest_ver}（当前 v{cur_ver}），请点击「一键更新 agy CLI」或检查代理后重试。"
        ));
    }
    if let Ok(mut g) = self_heal_guard().lock() {
        *g = Some((Instant::now(), latest_ver.clone()));
    }

    log_msg(&format!(
        "logged_out with outdated agy CLI (v{cur_ver} -> v{latest_ver}); starting auto-update self-heal"
    ));
    let upd_res = apply_agy_cli_update();
    if !upd_res.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
        let uerr = upd_res
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("自动更新失败");
        return Err(format!(
            "登录态未同步：检测到 agy CLI 新版 v{latest_ver}（当前 v{cur_ver}），自动更新未完成（{uerr}），请点击「一键更新 agy CLI」重试。"
        ));
    }

    let timeout = if blocking { 20.0 } else { 18.0 };
    match fetch_agy_status_with_known_login(timeout, false, None) {
        Ok(rec) => {
            let _g = state_lock();
            let mut st = load_state();
            if let Err(err_msg) = apply_fetched_record_checked(
                &mut st,
                &rec,
                now,
                conv_id,
                unified_session_mtime_epoch(),
            ) {
                record_transient_poll_error(&mut st, &err_msg, now);
                save_state(&st);
                crate::hud_ctl::wake_hud();
                return Err(err_msg);
            }
            save_state(&st);
            crate::hud_ctl::wake_hud();
            log_msg(&format!(
                "self-heal succeeded after agy CLI upgrade to v{latest_ver}"
            ));
            Ok(st)
        }
        Err(AgyError::Cli(msg)) if msg == EMAIL_LOOKUP_TIMEOUT_ERR => Err(msg),
        Err(_) => Err(format!(
            "已自动将 agy CLI 升级至 v{latest_ver}，但当前仍未检测到登录态（请在 Antigravity 登录或在终端执行 `agy login`）。"
        )),
    }
}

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
            if wi.is_null() {
                obj.remove("weekly_info");
            } else {
                obj.insert("weekly_info".into(), wi.clone());
            }
        }
        if let Some(tp) = rec.get("third_party") {
            if tp.is_null() {
                obj.remove("third_party");
            } else {
                obj.insert("third_party".into(), tp.clone());
            }
        }
        // Reset per-account health indicators on successful live poll
        obj.insert("consecutive_errors".into(), json!(0));
        obj.remove("suspended");
        obj.remove("last_error");

        // Live calibration: if this account had an unverified global reset propagation, mark it live-verified
        // and record any large mismatch (e.g. predicted 100% but actually still depleted).
        if let Some(grs) = obj.get_mut("global_reset_sync").and_then(|v| v.as_object_mut()) {
            if !grs.get("verified_live").and_then(|v| v.as_bool()).unwrap_or(false) {
                grs.insert("verified_live".into(), json!(true));
                grs.insert("verified_at".into(), json!(now));
                let live_wk = rec
                    .get("weekly_info")
                    .and_then(|w| w.get("fraction"))
                    .and_then(|v| v.as_f64());
                let live_5h = rec
                    .get("families")
                    .and_then(|f| f.as_object())
                    .and_then(|m| m.values().next())
                    .and_then(|x| x.get("fraction"))
                    .and_then(|v| v.as_f64());
                if live_wk.is_some_and(|w| w <= WEEKLY_LIMIT_FRACTION)
                    || live_5h.is_some_and(|f| f < 0.50)
                {
                    grs.insert("calibration_mismatch".into(), json!(true));
                    grs.insert(
                        "calibration_note".into(),
                        json!("实测额度明显低于全局 Reset 推算，该账号可能未命中本次重置"),
                    );
                }
            }
            obj.remove("_snapshot_before_reset");
        }

        record_history(entry, now);
    }

    let is_email_fallback = rec
        .get("email_fallback")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let rec_smt = rec.get("_session_mtime").and_then(|v| v.as_f64());

    st["current"] = json!(email);
    st["connected"] = json!(true);
    st["last_error"] = json!("");
    st["last_poll"] = json!(now);
    st["status_state"] = json!("connected");
    st["consecutive_errors"] = json!(0);
    if !is_email_fallback {
        let smt = rec_smt.unwrap_or_else(unified_session_mtime_epoch);
        st["session_mtime"] = json!(smt);
        st["last_verified_poll"] = json!(now);
    } else {
        if st.get("session_mtime").is_none() {
            if let Some(smt) = rec_smt {
                st["session_mtime"] = json!(smt);
            }
        }
        log_msg(&format!(
            "usage synced via email_fallback for {email} (unified-session mtime unchanged)"
        ));
    }

    record_active_span(st, email, now);
    if let Some(cid) = conv_id.map(str::trim).filter(|s| !s.is_empty()) {
        record_conv_account_span(st, cid, email, now);
    }

    if !prev_current.is_empty() && prev_current != email {
        log_msg(&format!("account switched: {prev_current} -> {email}"));
    }
}

/// Applies a freshly fetched record while performing a final TOCTOU guard under `state_lock()`
/// for `email_fallback: true` records so a concurrent account switch can never misattribute quota.
pub fn apply_fetched_record_checked(
    st: &mut Value,
    rec: &Value,
    now: f64,
    conv_id: Option<&str>,
    cur_session_mt: f64,
) -> Result<(), String> {
    if rec
        .get("email_fallback")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        let fetched_mt = rec
            .get("_session_mtime")
            .and_then(|v| v.as_f64())
            .unwrap_or(cur_session_mt);
        let safe_em = safe_fallback_email_for_state(st, fetched_mt, cur_session_mt);
        let rec_em = rec.get("email").and_then(|v| v.as_str()).map(str::trim);
        if safe_em.as_deref() != rec_em || rec_em.is_none() {
            return Err(EMAIL_LOOKUP_TIMEOUT_ERR.to_string());
        }
    }
    apply_record(st, rec, now, conv_id);
    Ok(())
}

fn record_transient_poll_error(st: &mut Value, err_msg: &str, now: f64) {
    let errs = st
        .get("consecutive_errors")
        .and_then(|v| v.as_u64())
        .unwrap_or(0)
        + 1;
    let cur = st
        .get("current")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if !cur.is_empty() {
        if let Some(a) = st
            .get_mut("accounts")
            .and_then(|m| m.get_mut(&cur))
            .and_then(|v| v.as_object_mut())
        {
            a.insert("consecutive_errors".into(), json!(errs));
            a.insert("last_error".into(), json!(err_msg));
        }
    }
    st["consecutive_errors"] = json!(errs);
    st["last_error"] = json!(err_msg);
    st["last_poll"] = json!(now);
    if errs as usize >= POLL_FAIL_THRESHOLD {
        st["connected"] = json!(false);
        st["status_state"] = json!("offline");
    } else {
        st["status_state"] = json!("switching");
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

/// Computes the effective automatic sync cooldown in seconds (shared by Stop Hook & active-task poll).
/// - Returns `0.0` when user selected manual-only (`poll_interval == 0`).
/// - Automatically tightens to `60s` while the active account's 5h quota is between `1%` and `25%`,
///   or while its 1w weekly quota is approaching the `5%` lock cliff (`5% < 1w < 15%`),
///   so depletion & reset timestamps are captured promptly before hitting the lock.
/// - Relaxes back to the configured cooldown once already exhausted / week-locked or comfortable.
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
                if !wk_out {
                    if let Some(wf) = acct
                        .get("weekly_info")
                        .and_then(|w| w.get("fraction"))
                        .and_then(|v| v.as_f64())
                    {
                        if wf > WEEKLY_LIMIT_FRACTION + 1e-6 && wf < LOW_WEEKLY_THRESHOLD {
                            return base.min(LOW_QUOTA_STOP_COOLDOWN_SEC);
                        }
                    }
                }
            }
        }
    }
    base
}

/// Returns true when an active task should trigger a background `agy usage --json` poll.
/// Respects manual-only (`poll_interval == 0`), suspended/logged_out states, and adaptive cooldown.
pub fn should_trigger_active_poll(st: &Value, now: f64, extra_delay_sec: f64) -> bool {
    let status = st
        .get("status_state")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if status == "suspended" {
        return false;
    }
    let last = st.get("last_poll").and_then(|v| v.as_f64()).unwrap_or(0.0);
    if status == "logged_out" {
        // Wake up automatically when Antigravity Desktop refreshes its unified-session marker.
        let marker_mt = unified_session_mtime_epoch();
        return marker_mt > last + 1.0 && now - last >= 15.0;
    }
    let cd = effective_stop_cooldown(st, now);
    if cd <= 0.0 {
        return false;
    }
    let backoff = error_backoff_sec(st);
    let eff_cd = cd.max(backoff);
    now - last >= eff_cd + extra_delay_sec.max(0.0)
}

/// Returns true once a non-full 5h or 1w bucket has just crossed its recorded reset timestamp
/// (plus a short settle grace) — even after sleep/resume longer than `RESET_CROSSING_WINDOW_SEC`!
pub fn needs_reset_crossing_poll(st: &Value, now: f64, extra_grace_sec: f64) -> bool {
    let configured = st
        .get("config")
        .and_then(|c| c.get("poll_interval"))
        .and_then(|v| v.as_f64())
        .unwrap_or(DEFAULT_STOP_COOLDOWN_SEC as f64);
    if configured <= 0.0 {
        return false;
    }
    let status = st
        .get("status_state")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if status == "suspended" || status == "logged_out" {
        return false;
    }
    let cur = st
        .get("current")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    if cur.is_empty() {
        return false;
    }
    let Some(acct) = st.get("accounts").and_then(|a| a.get(cur)) else {
        return false;
    };
    let last_poll = st.get("last_poll").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let grace = RESET_CROSSING_GRACE_SEC + extra_grace_sec.max(0.0);
    let retry_cd = RESET_CROSSING_RETRY_COOLDOWN_SEC.max(error_backoff_sec(st));

    let bucket_crossed = |frac: f64, reset: f64| -> bool {
        if reset <= 0.0 || frac >= 0.995 {
            return false;
        }
        let grace_at = reset + grace;
        if now < grace_at {
            return false;
        }
        // Trigger immediately on first check past reset+grace, or retry slowly if machine woke from sleep.
        let _ = RESET_CROSSING_WINDOW_SEC;
        last_poll < grace_at || now - last_poll >= retry_cd
    };

    let mut week_still_locked = false;
    if let Some(wi) = acct.get("weekly_info") {
        let wf = wi.get("fraction").and_then(|v| v.as_f64()).unwrap_or(1.0);
        let wr = wi.get("reset").and_then(|v| v.as_f64()).unwrap_or(0.0);
        if bucket_crossed(wf, wr) {
            return true;
        }
        if wf <= WEEKLY_LIMIT_FRACTION && (wr <= 0.0 || wr > now) {
            week_still_locked = true;
        }
    }

    if week_still_locked {
        return false;
    }

    if let Some(fams) = acct.get("families").and_then(|v| v.as_object()) {
        for fam in fams.values() {
            let ff = fam.get("fraction").and_then(|v| v.as_f64()).unwrap_or(1.0);
            let fr = fam.get("reset").and_then(|v| v.as_f64()).unwrap_or(0.0);
            if bucket_crossed(ff, fr) {
                return true;
            }
        }
    }
    false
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
        st["session_mtime"] = json!(unified_session_mtime_epoch());
        st["last_verified_poll"] = json!(now);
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
            if let Err(err_msg) = apply_fetched_record_checked(
                &mut st,
                &rec,
                now,
                conv_id,
                unified_session_mtime_epoch(),
            ) {
                record_transient_poll_error(&mut st, &err_msg, now);
            }
            save_state(&st);
            crate::hud_ctl::wake_hud();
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
            crate::hud_ctl::wake_hud();
            st
        }
        Err(AgyError::LoggedOut(msg)) => {
            match try_self_heal_logged_out(blocking, conv_id, now, &msg) {
                Ok(healed_st) => healed_st,
                Err(final_msg) => {
                    let _g = state_lock();
                    let mut st = load_state();
                    st["current"] = Value::Null;
                    st["connected"] = json!(false);
                    st["status_state"] = json!("logged_out");
                    st["last_error"] = json!(final_msg);
                    st["last_poll"] = json!(now);
                    save_state(&st);
                    crate::hud_ctl::wake_hud();
                    st
                }
            }
        }
        Err(AgyError::Suspended(msg)) => {
            let _g = state_lock();
            let mut st = load_state();
            let cur = st.get("current").and_then(|v| v.as_str()).unwrap_or("").to_string();
            if !cur.is_empty() {
                if let Some(a) = st.get_mut("accounts").and_then(|m| m.get_mut(&cur)).and_then(|v| v.as_object_mut()) {
                    a.insert("suspended".into(), json!(true));
                    a.insert("last_error".into(), json!(msg));
                }
            }
            st["connected"] = json!(false);
            st["status_state"] = json!("suspended");
            st["last_error"] = json!(msg);
            st["last_poll"] = json!(now);
            save_state(&st);
            crate::hud_ctl::wake_hud();
            st
        }
        Err(e) => {
            let _g = state_lock();
            let mut st = load_state();
            record_transient_poll_error(&mut st, &e.to_string(), now);
            save_state(&st);
            crate::hud_ctl::wake_hud();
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
    ActivePoll,
    ResetCheck,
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

    // Strictly respect manual-only mode (`poll_interval == 0`) during background hooks & polls.
    if configured_cooldown <= 0.0 && trigger != SentinelTrigger::PanelOpen {
        if conv_id.is_some() {
            bind_hook_conv_fast(conv_id, Some(now));
        }
        return load_state();
    }

    // Fast-path gate before spawning any `agy` subprocess for mid-task / reset-crossing polls.
    match trigger {
        SentinelTrigger::ActivePoll => {
            if !should_trigger_active_poll(&st, now, 0.0) {
                if conv_id.is_some() {
                    bind_hook_conv_fast(conv_id, Some(now));
                }
                return load_state();
            }
        }
        SentinelTrigger::ResetCheck => {
            if !needs_reset_crossing_poll(&st, now, 0.0) {
                return st;
            }
        }
        _ => {}
    }

    let bypass_cache = trigger == SentinelTrigger::PanelOpen;
    match login_fn(bypass_cache) {
        Ok(login) => {
            let emailless = login.email.trim().is_empty();
            let switched = if emailless {
                if conv_id.is_some() {
                    bind_hook_conv_fast(conv_id, Some(now));
                }
                false
            } else {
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
            let status_str = cur_st
                .get("status_state")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if status_str == "suspended" {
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
                SentinelTrigger::SessionStart => {
                    if emailless && status_str == "logged_out" {
                        usage_fn(Some(login), conv_id)
                    } else {
                        cur_st
                    }
                }
                SentinelTrigger::PanelOpen => {
                    if !connected || now - last >= PANEL_OPEN_COOLDOWN_SEC {
                        usage_fn(Some(login), conv_id)
                    } else {
                        cur_st
                    }
                }
                SentinelTrigger::ActivePoll => {
                    if should_trigger_active_poll(&cur_st, now, 0.0) {
                        usage_fn(Some(login), conv_id)
                    } else {
                        cur_st
                    }
                }
                SentinelTrigger::ResetCheck => {
                    if needs_reset_crossing_poll(&cur_st, now, 0.0) {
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
            crate::hud_ctl::wake_hud();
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
            crate::hud_ctl::wake_hud();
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
            crate::hud_ctl::wake_hud();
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
                SentinelTrigger::ActivePoll => {
                    if should_trigger_active_poll(&cur_st, now, 0.0) {
                        usage_fn(None, conv_id)
                    } else {
                        cur_st
                    }
                }
                SentinelTrigger::ResetCheck => {
                    if needs_reset_crossing_poll(&cur_st, now, 0.0) {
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

fn post_process_sentinel_logged_out(st: Value, blocking: bool, conv_id: Option<&str>, now: f64) -> Value {
    if st.get("status_state").and_then(|v| v.as_str()) != Some("logged_out") {
        return st;
    }
    let orig_msg = st
        .get("last_error")
        .and_then(|v| v.as_str())
        .unwrap_or("当前未登录 Antigravity 账号（请在 Antigravity 登录或运行 `agy login`）")
        .to_string();
    match try_self_heal_logged_out(blocking, conv_id, now, &orig_msg) {
        Ok(healed_st) => healed_st,
        Err(final_msg) => {
            if final_msg != orig_msg {
                let _g = state_lock();
                let mut cur_st = load_state();
                cur_st["last_error"] = json!(final_msg);
                save_state(&cur_st);
                crate::hud_ctl::wake_hud();
                return cur_st;
            }
            st
        }
    }
}

pub fn tick_panel_open() -> Value {
    if is_inside_agy_probe() {
        return load_state();
    }
    let now = now_epoch();
    let st = sentinel_probe_and_sync_with(
        SentinelTrigger::PanelOpen,
        None,
        now,
        |bypass| check_agy_login_status(6.0, bypass),
        |known, cid| run_agy_fetch_and_apply_with_login(false, cid, now, known),
    );
    post_process_sentinel_logged_out(st, false, None, now)
}

pub fn tick_active_poll(conv_id: Option<&str>) -> Value {
    if is_inside_agy_probe() {
        return load_state();
    }
    let now = now_epoch();
    let st = sentinel_probe_and_sync_with(
        SentinelTrigger::ActivePoll,
        conv_id,
        now,
        |bypass| check_agy_login_status(6.0, bypass),
        |known, cid| run_agy_fetch_and_apply_with_login(false, cid, now, known),
    );
    post_process_sentinel_logged_out(st, false, conv_id, now)
}

pub fn tick_reset_check() -> Value {
    if is_inside_agy_probe() {
        return load_state();
    }
    let now = now_epoch();
    let st = sentinel_probe_and_sync_with(
        SentinelTrigger::ResetCheck,
        None,
        now,
        |bypass| check_agy_login_status(6.0, bypass),
        |known, cid| run_agy_fetch_and_apply_with_login(false, cid, now, known),
    );
    post_process_sentinel_logged_out(st, false, None, now)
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
    F: FnMut(SentinelTrigger, Option<&str>),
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
            let now = now_epoch();
            let st = load_state();
            if should_trigger_active_poll(&st, now, 0.0) {
                tick_fn(SentinelTrigger::ActivePoll, cid_ref);
            } else {
                bind_hook_conv_fast(cid_ref, Some(now));
            }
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
                tick_fn(SentinelTrigger::SessionStart, cid_ref);
            } else {
                bind_hook_conv_fast(cid_ref, None);
            }
            json!({})
        }
        "Stop" => {
            let st = load_state();
            let cooldown = effective_stop_cooldown(&st, now_epoch());
            if cooldown > 0.0 {
                tick_fn(SentinelTrigger::Stop, cid_ref);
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
    process_hook_event_with(ev, |trigger, cid| {
        let st = sentinel_probe_and_sync_with(
            trigger,
            cid,
            now,
            |bypass| check_agy_login_status(6.0, bypass),
            |known, c| run_agy_fetch_and_apply_with_login(false, c, now, known),
        );
        let _ = post_process_sentinel_logged_out(st, false, cid, now);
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

    if hook_name == "PreInvocation" {
        let woken = if let Some(obj) = ev.as_object() {
            let mut msg: Map<String, Value> = obj.clone();
            msg.entry("hookEventName")
                .or_insert_with(|| json!(hook_name));
            send_hook_wakeup(&msg)
        } else {
            false
        };
        if !woken {
            let cid = extract_conv_id(&ev);
            let now = now_epoch();
            bind_hook_conv_fast(cid.as_deref(), Some(now));
            let st = load_state();
            if should_trigger_active_poll(&st, now, 0.0) {
                let _ = spawn_detached_bg_event(&ev);
            }
        }
        println!("{}", json!({}));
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

        // Inside cooldown (last_poll = 10s ago): PreInvocation must NOT trigger ActivePoll
        {
            let _g = state_lock();
            let mut st = default_state();
            st["last_poll"] = json!(now_epoch() - 10.0);
            save_state(&st);
        }

        let mut called: Vec<SentinelTrigger> = Vec::new();
        let r_cool = process_hook_event_with(
            &json!({"hookEventName": "PreInvocation", "invocationNum": 2}),
            |tr, _| called.push(tr),
        );
        assert!(called.is_empty());
        assert_eq!(r_cool, json!({}));

        // Outside cooldown (last_poll = 300s ago): PreInvocation triggers ActivePoll
        {
            let _g = state_lock();
            let mut st = load_state();
            st["last_poll"] = json!(now_epoch() - 300.0);
            save_state(&st);
        }

        let r_due = process_hook_event_with(
            &json!({"hookEventName": "PreInvocation", "invocationNum": 3}),
            |tr, _| called.push(tr),
        );
        assert_eq!(called, vec![SentinelTrigger::ActivePoll]);
        assert_eq!(r_due, json!({}));

        called.clear();
        let rs0 = process_hook_event_with(
            &json!({"hookEventName": "SessionStart"}),
            |tr, _| called.push(tr),
        );
        assert_eq!(called, vec![SentinelTrigger::SessionStart]);
        assert_eq!(rs0, json!({}));

        called.clear();
        let rs = process_hook_event_with(
            &json!({"hookEventName": "Stop"}),
            |tr, _| called.push(tr),
        );
        assert_eq!(called, vec![SentinelTrigger::Stop]);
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

        // 50% 5h & 40% 1w -> normal 180s cooldown
        st["accounts"]["rot@example.com"] = json!({
            "email": "rot@example.com",
            "families": {"Gemini": {"label": "Gemini", "fraction": 0.50, "reset": now + 7200.0, "window": "5h", "updated": now}},
            "weekly_info": {"fraction": 0.40, "reset": now + 86400.0 * 4.0, "updated": now},
        });
        assert_eq!(effective_stop_cooldown(&st, now), 180.0);

        // 5h healthy (70%) BUT 1w approaching 5% cliff (12% < 15%) -> automatically tightens to 60s
        st["accounts"]["rot@example.com"]["families"]["Gemini"]["fraction"] = json!(0.70);
        st["accounts"]["rot@example.com"]["weekly_info"]["fraction"] = json!(0.12);
        assert_eq!(effective_stop_cooldown(&st, now), 60.0);

        // 1w already locked (<= 5%) -> relaxes back to 180s
        st["accounts"]["rot@example.com"]["weekly_info"]["fraction"] = json!(0.048);
        assert_eq!(effective_stop_cooldown(&st, now), 180.0);

        // 1w healthy again, 5h 18% remaining (< 25%) -> tightens to 60s before depletion
        st["accounts"]["rot@example.com"]["weekly_info"]["fraction"] = json!(0.60);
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
    fn test_active_poll_and_reset_crossing_gates() {
        let _lock = crate::storage::tests::ENV_LOCK.lock().unwrap();
        let tmp = env::temp_dir().join(format!("qm_rust_active_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        env::set_var(DATA_DIR_ENV, &tmp);

        let now = 1_800_000_000.0;
        let reset_at = now - 25.0; // crossed 25s ago (> 15s grace)

        {
            let _g = state_lock();
            let mut st = default_state();
            st["current"] = json!("active@example.com");
            st["connected"] = json!(true);
            st["status_state"] = json!("connected");
            st["config"]["poll_interval"] = json!(180);
            st["last_poll"] = json!(now - 40.0); // inside 180s cooldown, BEFORE reset+15s!
            st["accounts"]["active@example.com"] = json!({
                "email": "active@example.com",
                "families": {
                    "Gemini": {"label": "Gemini", "fraction": 0.45, "reset": reset_at, "window": "5h", "updated": now - 40.0}
                },
                "weekly_info": {"fraction": 0.60, "reset": now + 86400.0 * 3.0, "updated": now - 40.0},
            });
            save_state(&st);
        }

        // 1. ActivePoll inside cooldown must NOT even invoke login_fn or usage_fn
        let mut login_calls = 0usize;
        let mut usage_calls = 0usize;
        let _ = sentinel_probe_and_sync_with(
            SentinelTrigger::ActivePoll,
            Some("cid-act"),
            now,
            |_| {
                login_calls += 1;
                Ok(LoginInfo {
                    email: "active@example.com".into(),
                    auth_method: "Google OAuth".into(),
                })
            },
            |_, _| {
                usage_calls += 1;
                load_state()
            },
        );
        assert_eq!(login_calls, 0);
        assert_eq!(usage_calls, 0);

        // 2. ResetCheck sees 5h reset crossed (> 15s grace, last_poll before grace_at) -> triggers once
        let st_check = load_state();
        assert!(needs_reset_crossing_poll(&st_check, now, 0.0));
        assert!(!needs_reset_crossing_poll(&st_check, reset_at + 10.0, 0.0)); // before grace
        assert!(needs_reset_crossing_poll(&st_check, reset_at + 700.0, 0.0)); // still triggers after sleep/resume!

        let _ = sentinel_probe_and_sync_with(
            SentinelTrigger::ResetCheck,
            None,
            now,
            |_| {
                login_calls += 1;
                Ok(LoginInfo {
                    email: "active@example.com".into(),
                    auth_method: "Google OAuth".into(),
                })
            },
            |_, _| {
                usage_calls += 1;
                load_state()
            },
        );
        assert_eq!(login_calls, 1);
        assert_eq!(usage_calls, 1);

        // 3. When weekly bucket is still locked (<=5% & future reset), 5h reset crossing does NOT poll
        let mut st_wk = load_state();
        st_wk["accounts"]["active@example.com"]["weekly_info"]["fraction"] = json!(0.03);
        assert!(!needs_reset_crossing_poll(&st_wk, now, 0.0));

        // 4. When weekly lock itself crosses reset + 15s, it DOES poll
        st_wk["accounts"]["active@example.com"]["weekly_info"]["reset"] = json!(now - 25.0);
        assert!(needs_reset_crossing_poll(&st_wk, now, 0.0));

        // 5. Manual-only (poll_interval == 0) disables both ActivePoll & ResetCheck
        st_wk["config"]["poll_interval"] = json!(0);
        st_wk["last_poll"] = json!(now - 9999.0);
        assert!(!should_trigger_active_poll(&st_wk, now, 0.0));
        assert!(!needs_reset_crossing_poll(&st_wk, now, 0.0));

        env::remove_var(DATA_DIR_ENV);
        let _ = fs::remove_dir_all(&tmp);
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

    #[test]
    fn test_apply_fetched_record_checked_email_fallback_safety() {
        let now = 1_800_000_000.0;
        let mut st = default_state();
        let initial_rec = json!({
            "email": "alice@example.com",
            "families": {"Gemini": {"label": "Gemini", "fraction": 0.90, "reset": now + 10000.0, "window": "5h", "updated": now - 60.0}},
            "weekly_info": {"fraction": 0.80, "reset": now + 500000.0, "updated": now - 60.0},
            "_session_mtime": 1_799_999_000.0,
        });
        apply_record(&mut st, &initial_rec, now - 60.0, None);
        assert_eq!(st["session_mtime"], 1_799_999_000.0);
        assert_eq!(st["last_verified_poll"], now - 60.0);

        // 1. Safe fallback with unchanged session mtime updates Alice cleanly
        let fb_rec = json!({
            "email": "alice@example.com",
            "email_fallback": true,
            "_session_mtime": 1_799_999_000.0,
            "families": {"Gemini": {"label": "Gemini", "fraction": 0.72, "reset": now + 9940.0, "window": "5h", "updated": now}},
            "weekly_info": {"fraction": 0.78, "reset": now + 500000.0, "updated": now},
        });
        apply_fetched_record_checked(&mut st, &fb_rec, now, None, 1_799_999_000.0).unwrap();
        assert_eq!(st["current"], "alice@example.com");
        assert_eq!(st["status_state"], "connected");
        assert_eq!(st["accounts"]["alice@example.com"]["families"]["Gemini"]["fraction"], 0.72);
        // `last_verified_poll` stays at the last truly verified poll timestamp
        assert_eq!(st["last_verified_poll"], now - 60.0);

        // 2. Concurrent desktop session mtime change rejects fallback (no misattribution!)
        let fb_race = json!({
            "email": "alice@example.com",
            "email_fallback": true,
            "_session_mtime": 1_799_999_000.0,
            "families": {"Gemini": {"label": "Gemini", "fraction": 0.10, "reset": now + 5000.0, "window": "5h", "updated": now + 10.0}},
        });
        let err = apply_fetched_record_checked(&mut st, &fb_race, now + 10.0, None, 1_799_999_999.0)
            .unwrap_err();
        assert_eq!(err, EMAIL_LOOKUP_TIMEOUT_ERR);
        assert_eq!(st["accounts"]["alice@example.com"]["families"]["Gemini"]["fraction"], 0.72);

        // 3. Transient error recording NEVER sets status_state to "logged_out" or clears `current`
        record_transient_poll_error(&mut st, &err, now + 10.0);
        assert_eq!(st["status_state"], "switching");
        assert_eq!(st["current"], "alice@example.com");
        assert_eq!(st["last_error"], EMAIL_LOOKUP_TIMEOUT_ERR);

        // 4. Legacy state after switch: bumping `last_poll` on error MUST NOT unlock fallback on retry!
        let mut legacy = default_state();
        legacy["current"] = json!("alice@example.com");
        legacy["status_state"] = json!("connected");
        legacy["last_poll"] = json!(now - 100.0);
        legacy["accounts"]["alice@example.com"] = json!({
            "email": "alice@example.com",
            "last_seen": now - 100.0,
            "families": {"Gemini": {"label": "Gemini", "fraction": 0.80, "reset": now + 9000.0, "window": "5h"}},
        });
        let switch_mt = now - 50.0; // switched after last_seen!
        assert!(safe_fallback_email_for_state(&legacy, switch_mt, switch_mt).is_none());
        record_transient_poll_error(&mut legacy, EMAIL_LOOKUP_TIMEOUT_ERR, now);
        assert_eq!(legacy["last_poll"], now); // last_poll advanced past switch_mt
        assert_ne!(legacy["status_state"], "logged_out");
        // Retry must STILL refuse fallback because `last_seen` did not advance!
        assert!(safe_fallback_email_for_state(&legacy, switch_mt, switch_mt).is_none());
    }

    #[test]
    fn test_sentinel_emailless_signed_in_session_handling() {
        let _lock = crate::storage::tests::ENV_LOCK.lock().unwrap();
        let tmp = env::temp_dir().join(format!("qm_rust_emailless_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        env::set_var(DATA_DIR_ENV, &tmp);

        let now = 1_800_000_000.0;
        {
            let _g = state_lock();
            let mut st = default_state();
            st["current"] = json!("alice@example.com");
            st["connected"] = json!(true);
            st["status_state"] = json!("connected");
            st["last_poll"] = json!(now - 300.0);
            st["accounts"]["alice@example.com"] = json!({
                "email": "alice@example.com",
                "last_seen": now - 300.0,
                "families": {"Gemini": {"label": "Gemini", "fraction": 0.65, "reset": now + 8000.0, "window": "5h"}},
            });
            save_state(&st);
        }

        // 1. ActivePoll with signed-in empty-email LoginInfo passes Some(login) to usage_fn
        //    and NEVER marks status_state = "logged_out" or clears `current`.
        let mut got_login: Option<LoginInfo> = None;
        let _ = sentinel_probe_and_sync_with(
            SentinelTrigger::ActivePoll,
            Some("cid-el"),
            now,
            |_| {
                Ok(LoginInfo {
                    email: String::new(),
                    auth_method: "Google OAuth".into(),
                })
            },
            |known, _| {
                got_login = known;
                load_state()
            },
        );
        let li = got_login.expect("usage_fn should receive empty-email LoginInfo");
        assert_eq!(li.email, "");
        assert_eq!(li.auth_method, "Google OAuth");
        let after = load_state();
        assert_eq!(after["current"], "alice@example.com");
        assert_ne!(after["status_state"], "logged_out");

        // 2. SessionStart when previously logged_out + now signed-in without email triggers usage_fn
        {
            let _g = state_lock();
            let mut st = load_state();
            st["current"] = Value::Null;
            st["connected"] = json!(false);
            st["status_state"] = json!("logged_out");
            save_state(&st);
        }
        let mut recovery_calls = 0usize;
        let _ = sentinel_probe_and_sync_with(
            SentinelTrigger::SessionStart,
            None,
            now + 10.0,
            |_| {
                Ok(LoginInfo {
                    email: String::new(),
                    auth_method: "Google OAuth".into(),
                })
            },
            |_, _| {
                recovery_calls += 1;
                load_state()
            },
        );
        assert_eq!(recovery_calls, 1);

        env::remove_var(DATA_DIR_ENV);
        let _ = fs::remove_dir_all(&tmp);
    }
}
