use crate::constants::{
    ACTIVE_HEARTBEAT_SEC, BURN_HORIZON_SEC, BURN_IDLE_DECAY_GRACE_SEC, BURN_MAX_RATE,
    BURN_MIN_SPAN_SEC, BURN_SHORT_HORIZON_SEC, EXHAUSTED_THRESHOLD, MAX_SPANS, RECOMMEND_FLOOR,
    RESIDUAL_THRESHOLD, SPAN_HEARTBEAT_SEC, SPAN_MERGE_GAP_SEC, WEEKLY_LIMIT_FRACTION,
};
use crate::storage::now_epoch;
use serde_json::{json, Map, Value};
use std::cmp::Ordering;

/// Selects the tightest enabled quota bucket per `agy v1.6.5`'s `model.quota_bucket` rule:
/// lowest remaining fraction wins; ties break by soonest future reset (`reset > now`).
pub fn pick_tightest_bucket(
    b5h: Option<(f64, f64)>,
    bwk: Option<(f64, f64)>,
    now: f64,
) -> Option<(f64, f64, &'static str)> {
    match (b5h, bwk) {
        (Some((f5, r5)), None) => Some((f5, r5, "5h")),
        (None, Some((fw, rw))) => Some((fw, rw, "weekly")),
        (None, None) => None,
        (Some((f5, r5)), Some((fw, rw))) => {
            if f5 < fw - 1e-6 {
                Some((f5, r5, "5h"))
            } else if fw < f5 - 1e-6 {
                Some((fw, rw, "weekly"))
            } else {
                let r5_fut = if r5 > now { Some(r5) } else { None };
                let rw_fut = if rw > now { Some(rw) } else { None };
                match (r5_fut, rw_fut) {
                    (Some(a), Some(b)) if b < a - 1e-6 => Some((fw, rw, "weekly")),
                    (None, Some(_)) => Some((fw, rw, "weekly")),
                    _ => Some((f5, r5, "5h")),
                }
            }
        }
    }
}

/// Builds a backward-compatible `third_party` quota pool object following the `agy v1.6.5`
/// disabled-bucket and tightest-enabled-bucket semantics.
pub fn build_third_party_pool(
    en_5h: Option<(f64, f64)>,
    raw_fraction_5h: Option<f64>,
    disabled_5h: bool,
    en_1w: Option<(f64, f64)>,
    disabled_1w: bool,
    now: f64,
    updated: f64,
) -> Value {
    let en_5h = if disabled_5h {
        None
    } else {
        en_5h.map(|(f, r)| (f.clamp(0.0, 1.0), r))
    };
    let en_1w = if disabled_1w {
        None
    } else {
        en_1w.map(|(f, r)| (f.clamp(0.0, 1.0), r))
    };
    let raw_f5 = raw_fraction_5h
        .or_else(|| en_5h.map(|x| x.0))
        .map(|f| f.clamp(0.0, 1.0));
    let reset_5h = en_5h.map(|x| x.1).unwrap_or(0.0);
    let reset_1w = en_1w.map(|x| x.1).unwrap_or(0.0);
    let fraction_1w = en_1w.map(|x| x.0);

    let week_locked = en_1w
        .map(|(wf, wr)| wf <= WEEKLY_LIMIT_FRACTION && (wr <= 0.0 || wr > now))
        .unwrap_or(false);

    let fraction_5h = if disabled_5h {
        None
    } else if week_locked {
        Some(0.0)
    } else {
        en_5h.map(|x| x.0)
    };

    let (effective_fraction, effective_window, effective_reset) = if week_locked {
        (Some(0.0), Some("weekly"), reset_1w)
    } else if let Some((ef, er, ew)) = pick_tightest_bucket(en_5h, en_1w, now) {
        (Some(ef), Some(ew), er)
    } else {
        (None, None, 0.0)
    };

    json!({
        "fraction_5h": fraction_5h,
        "raw_fraction_5h": raw_f5,
        "disabled_5h": disabled_5h,
        "reset_5h": reset_5h,
        "fraction_1w": fraction_1w,
        "disabled_1w": disabled_1w,
        "reset_1w": reset_1w,
        "week_locked": week_locked,
        "effective_fraction": effective_fraction,
        "effective_window": effective_window,
        "effective_reset": effective_reset,
        "updated": updated,
    })
}

/// Normalizes both current (`agy v1.6.5+`) and legacy persisted `third_party` records so
/// old cached state with `fraction_1w <= WEEKLY_LIMIT_FRACTION` never presents dummy `100%` 5h quota.
pub fn normalize_third_party(tp: &Value, now: f64) -> Option<Value> {
    let obj = tp.as_object()?;
    if obj.is_empty() {
        return None;
    }
    let disabled_5h = obj
        .get("disabled_5h")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let disabled_1w = obj
        .get("disabled_1w")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let raw_fraction_5h = obj
        .get("raw_fraction_5h")
        .and_then(|v| v.as_f64())
        .or_else(|| obj.get("fraction_5h").and_then(|v| v.as_f64()))
        .map(|f| f.clamp(0.0, 1.0));

    let r5 = if disabled_5h {
        0.0
    } else {
        obj.get("reset_5h").and_then(|v| v.as_f64()).unwrap_or(0.0)
    };
    let en_5h = if disabled_5h {
        None
    } else {
        obj.get("fraction_5h")
            .and_then(|v| v.as_f64())
            .map(|f| (f.clamp(0.0, 1.0), r5))
    };

    let r1 = if disabled_1w {
        0.0
    } else {
        obj.get("reset_1w").and_then(|v| v.as_f64()).unwrap_or(0.0)
    };
    let en_1w = if disabled_1w {
        None
    } else {
        obj.get("fraction_1w")
            .and_then(|v| v.as_f64())
            .map(|f| (f.clamp(0.0, 1.0), r1))
    };

    let updated = obj.get("updated").and_then(|v| v.as_f64()).unwrap_or(0.0);

    Some(build_third_party_pool(
        en_5h,
        raw_fraction_5h,
        disabled_5h,
        en_1w,
        disabled_1w,
        now,
        updated,
    ))
}

pub fn effective_pool(acct: &Value, now: f64) -> Option<Value> {
    let fams = acct.get("families").and_then(|v| v.as_object())?;
    let enabled_fams: Vec<(&String, &Value)> = fams
        .iter()
        .filter(|(_, v)| !v.get("disabled").and_then(|d| d.as_bool()).unwrap_or(false))
        .collect();
    if enabled_fams.is_empty() {
        // Fallback when only weekly_info exists
        let wi = acct
            .get("weekly_info")
            .filter(|w| !w.get("disabled").and_then(|d| d.as_bool()).unwrap_or(false))?;
        let wf = wi.get("fraction").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let wr = wi.get("reset").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let is_wk_out = wf <= WEEKLY_LIMIT_FRACTION && (wr <= 0.0 || wr > now);
        let f = if is_wk_out { 0.0 } else { wf };
        return Some(json!({
            "label": "Gemini",
            "fraction": f,
            "raw_fraction": f,
            "reset": wr,
            "reset_ms": (wr * 1000.0).round() as i64,
            "window": "weekly",
            "is_weekly_out": is_wk_out,
            "is_refreshed": false,
        }));
    }

    // Prefer lowest remaining fraction among enabled Gemini families; break ties by soonest future reset
    let mut chosen: Option<(&String, &Value)> = None;
    for (k, v) in enabled_fams {
        let vf = v.get("fraction").and_then(|x| x.as_f64()).unwrap_or(1.0);
        let vr = v.get("reset").and_then(|x| x.as_f64()).unwrap_or(0.0);
        match chosen {
            None => chosen = Some((k, v)),
            Some((_, prev)) => {
                let pf = prev.get("fraction").and_then(|x| x.as_f64()).unwrap_or(1.0);
                let pr = prev.get("reset").and_then(|x| x.as_f64()).unwrap_or(0.0);
                if vf < pf - 1e-6 {
                    chosen = Some((k, v));
                } else if (vf - pf).abs() <= 1e-6 && vr > now && (pr <= now || vr < pr - 1e-6) {
                    chosen = Some((k, v));
                }
            }
        }
    }
    let (label, fam) = chosen?;
    let fam_frac = fam
        .get("fraction")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0)
        .clamp(0.0, 1.0);
    let fam_reset = fam.get("reset").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let fam_win = fam.get("window").and_then(|v| v.as_str()).unwrap_or("5h");

    let wi = acct
        .get("weekly_info")
        .filter(|w| !w.get("disabled").and_then(|d| d.as_bool()).unwrap_or(false));
    let wi_frac = wi.and_then(|w| w.get("fraction")).and_then(|v| v.as_f64());
    let wi_reset = wi
        .and_then(|w| w.get("reset"))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);

    let week_locked = if let Some(wf) = wi_frac {
        wf <= WEEKLY_LIMIT_FRACTION && (wi_reset <= 0.0 || wi_reset > now)
    } else {
        fam_win == "weekly" && fam_frac <= WEEKLY_LIMIT_FRACTION && (fam_reset <= 0.0 || fam_reset > now)
    };

    if week_locked {
        let rst = if wi_reset > now { wi_reset } else { fam_reset };
        return Some(json!({
            "label": fam.get("label").and_then(|v| v.as_str()).unwrap_or(label),
            "fraction": 0.0,
            "raw_fraction": 0.0,
            "reset": rst,
            "reset_ms": if rst > 0.0 { (rst * 1000.0).round() as i64 } else { 0 },
            "window": "weekly",
            "is_weekly_out": true,
            "is_refreshed": false,
        }));
    }

    let is_wk = fam_win == "weekly" && fam_reset > now;
    let is_refreshed = !is_wk && (fam_reset <= 0.0 || fam_reset <= now);
    let last_seen = acct.get("last_seen").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let stale_synthetic = is_refreshed
        && (fam_reset > 0.0 && last_seen < fam_reset || (now - last_seen) > 12.0 * 3600.0);
    let eff_frac = if is_refreshed { 1.0 } else { fam_frac };
    let eff_reset = if is_refreshed { 0.0 } else { fam_reset };

    Some(json!({
        "label": fam.get("label").and_then(|v| v.as_str()).unwrap_or(label),
        "fraction": eff_frac,
        "raw_fraction": eff_frac,
        "reset": eff_reset,
        "reset_ms": if eff_reset > 0.0 { (eff_reset * 1000.0).round() as i64 } else { 0 },
        "window": if is_wk { "weekly" } else { "5h" },
        "is_weekly_out": false,
        "is_refreshed": is_refreshed,
        "stale_synthetic": stale_synthetic,
    }))
}

pub fn record_history(acct: &mut Value, now: f64) {
    let Some(ep) = effective_pool(acct, now) else {
        return;
    };
    let g = ep.get("fraction").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let gr = ep.get("reset").and_then(|v| v.as_f64()).unwrap_or(0.0).round() as i64;
    let gw = ep.get("window").and_then(|v| v.as_str()).unwrap_or("5h").to_string();

    let wf_opt = acct
        .get("weekly_info")
        .and_then(|w| w.get("fraction"))
        .and_then(|v| v.as_f64())
        .map(|v| (v * 10000.0).round() / 10000.0);
    if !acct.get("history").map(|v| v.is_array()).unwrap_or(false) {
        if let Some(obj) = acct.as_object_mut() {
            obj.insert("history".into(), json!([]));
        }
    }
    let Some(hist) = acct.get_mut("history").and_then(|v| v.as_array_mut()) else {
        return;
    };

    if let Some(last) = hist.last() {
        let last_ts = last.get("ts").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let last_g = last.get("g").and_then(|v| v.as_f64()).unwrap_or(-1.0);
        let last_gr = last.get("gr").and_then(|v| v.as_i64()).unwrap_or(0);
        let last_gw = last.get("gw").and_then(|v| v.as_str()).unwrap_or("");
        if last_gw == gw && now - last_ts < ACTIVE_HEARTBEAT_SEC {
            if g >= 0.999 && last_g >= 0.999 {
                return;
            }
            if (g - last_g).abs() < 0.002 && (gr - last_gr).abs() <= 90 {
                return;
            }
        }
    }

    let rounded_g = (g * 10000.0).round() / 10000.0;
    let mut pt = json!({
        "ts": now.round() as i64,
        "g": rounded_g,
        "gr": gr,
        "gw": gw,
    });
    if let Some(wf) = wf_opt {
        pt["wf"] = json!(wf);
    }
    hist.push(pt);

    if hist.len() > 2400 {
        let keep_from = hist.len() - 2400;
        hist.drain(0..keep_from);
    }
}

pub fn record_active_span(st: &mut Value, email: &str, now: f64) {
    let clean = email.trim();
    if clean.is_empty() {
        return;
    }
    let ts_i = now.round() as i64;
    if !st.get("spans").map(|v| v.is_array()).unwrap_or(false) {
        st["spans"] = json!([]);
    }
    let Some(spans) = st.get_mut("spans").and_then(|v| v.as_array_mut()) else {
        return;
    };

    if let Some(last) = spans.last_mut() {
        let same_email = last.get("email").and_then(|v| v.as_str()) == Some(clean);
        let end_ts = last.get("end").and_then(|v| v.as_i64()).unwrap_or(0);
        if same_email && ts_i - end_ts <= SPAN_MERGE_GAP_SEC {
            if ts_i > end_ts || end_ts - ts_i <= SPAN_HEARTBEAT_SEC {
                last["end"] = json!(ts_i.max(end_ts));
            }
            return;
        }
    }
    spans.push(json!({
        "email": clean,
        "start": ts_i,
        "end": ts_i,
    }));
    if spans.len() > MAX_SPANS {
        let keep_from = spans.len() - MAX_SPANS;
        spans.drain(0..keep_from);
    }
}

pub fn record_conv_account_span(st: &mut Value, cid: &str, email: &str, ts: f64) {
    let clean_cid = cid.trim();
    let clean_em = email.trim();
    if clean_cid.is_empty() || clean_em.is_empty() {
        return;
    }
    let ts_i = ts.round() as i64;
    if !st
        .get("conv_accounts")
        .map(|v| v.is_object())
        .unwrap_or(false)
    {
        st["conv_accounts"] = json!({});
    }
    let Some(ca_map) = st.get_mut("conv_accounts").and_then(|v| v.as_object_mut()) else {
        return;
    };
    let entry = ca_map.entry(clean_cid.to_string()).or_insert_with(|| json!([]));
    let Some(arr) = entry.as_array_mut() else {
        return;
    };
    if let Some(last) = arr.last_mut().and_then(|v| v.as_array_mut()) {
        if last.len() >= 3 && last[2].as_str() == Some(clean_em) {
            let end_ts = last[1].as_i64().unwrap_or(ts_i);
            if ts_i - end_ts <= SPAN_MERGE_GAP_SEC {
                last[1] = json!(end_ts.max(ts_i));
                return;
            }
        }
    }
    arr.push(json!([ts_i, ts_i, clean_em]));
}

pub fn compute_burn(acct: &Value, ep_opt: Option<&Value>, now: f64) -> Option<Value> {
    let ep = ep_opt?;
    if ep.get("is_weekly_out").and_then(|v| v.as_bool()).unwrap_or(false) {
        return None;
    }
    if ep.get("window").and_then(|v| v.as_str()) == Some("weekly") {
        return None;
    }
    if ep.get("is_refreshed").and_then(|v| v.as_bool()).unwrap_or(false) {
        return None;
    }
    let curr_frac = ep.get("fraction").and_then(|v| v.as_f64()).unwrap_or(0.0);
    if curr_frac <= EXHAUSTED_THRESHOLD {
        return None;
    }
    let ep_reset = ep.get("reset").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let cutoff = now - BURN_HORIZON_SEC;

    let hist = acct.get("history").and_then(|v| v.as_array())?;
    let mut pts: Vec<(f64, f64)> = Vec::new();
    for h in hist {
        let gw = h.get("gw").and_then(|v| v.as_str()).unwrap_or("5h");
        if gw != "5h" {
            continue;
        }
        let ts = h.get("ts").and_then(|v| v.as_f64()).unwrap_or(0.0);
        if ts < cutoff || ts > now + 5.0 {
            continue;
        }
        let gr = h.get("gr").and_then(|v| v.as_f64()).unwrap_or(0.0);
        if ep_reset > 0.0 && gr > 0.0 && (gr - ep_reset).abs() > 600.0 {
            continue;
        }
        if let Some(g) = h.get("g").and_then(|v| v.as_f64()) {
            pts.push((ts, g));
        }
    }
    if pts.len() < 2 {
        return None;
    }
    pts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(Ordering::Equal));

    // Keep trailing monotonic non-increasing segment so reset jumps don't taint burn rate
    let mut start_idx = 0usize;
    for i in (1..pts.len()).rev() {
        if pts[i].1 - pts[i - 1].1 > 0.05 {
            start_idx = i;
            break;
        }
    }
    let seg = &pts[start_idx..];
    if seg.len() < 2 {
        return Some(json!({"rate_per_hour": 0.0, "eta_deplete_ms": Value::Null}));
    }
    let (t0, g0) = seg[0];
    let (t1, g1) = seg[seg.len() - 1];
    let span = t1 - t0;
    if span < BURN_MIN_SPAN_SEC {
        return Some(json!({
            "rate_per_hour": 0.0,
            "burst_rate_per_hour": 0.0,
            "idle_since_sec": (now - t1).max(0.0).round() as i64,
            "eta_deplete_ms": Value::Null
        }));
    }

    // Decay burn rate smoothly with idle time after the last observed drop so stopped accounts
    // don't keep displaying a ghost burn rate for 30 minutes.
    let idle_sec = (now - t1).max(0.0);
    let eff_span = if idle_sec > BURN_IDLE_DECAY_GRACE_SEC {
        (now - t0).max(span)
    } else {
        span
    };
    let drop_frac = (g0 - curr_frac).max(0.0);
    let raw_rate = drop_frac / (eff_span / 3600.0);
    let rate = raw_rate.min(BURN_MAX_RATE);

    // 5-minute short-window burst rate to warn about multi-subagent spikes
    let burst_cutoff = now - BURN_SHORT_HORIZON_SEC;
    let burst_rate = seg
        .iter()
        .find(|&&(ts, _)| ts >= burst_cutoff)
        .and_then(|&(bt, bg)| {
            let bspan = (t1 - bt).max(30.0);
            let bdrop = (bg - g1.min(curr_frac)).max(0.0);
            if bdrop <= 0.002 || idle_sec > BURN_IDLE_DECAY_GRACE_SEC {
                None
            } else {
                Some((bdrop / (bspan / 3600.0)).min(BURN_MAX_RATE))
            }
        })
        .unwrap_or(0.0);

    if rate <= 0.005 {
        return Some(json!({
            "rate_per_hour": 0.0,
            "burst_rate_per_hour": 0.0,
            "idle_since_sec": idle_sec.round() as i64,
            "eta_deplete_ms": Value::Null
        }));
    }
    let eta_rate = rate.max(burst_rate * 0.65);
    let hours_left = curr_frac / eta_rate;
    let eta_sec = now + hours_left * 3600.0;
    let clamped_eta = if ep_reset > now && eta_sec > ep_reset {
        ep_reset
    } else {
        eta_sec
    };
    Some(json!({
        "rate_per_hour": (rate * 10000.0).round() / 10000.0,
        "burst_rate_per_hour": (burst_rate * 10000.0).round() / 10000.0,
        "idle_since_sec": idle_sec.round() as i64,
        "eta_deplete_ms": (clamped_eta * 1000.0).round() as i64,
    }))
}

pub fn compute_weekly_burn(acct: &Value, now: f64) -> Option<Value> {
    let wi = acct.get("weekly_info")?;
    let wf = wi.get("fraction").and_then(|v| v.as_f64())?;
    let wr = wi.get("reset").and_then(|v| v.as_f64()).unwrap_or(0.0);
    if wr <= now {
        return None;
    }
    let days_left = ((wr - now) / 86_400.0).max(0.05);
    let usable_wk = (wf - WEEKLY_LIMIT_FRACTION).max(0.0);
    let safe_daily_budget = (usable_wk / days_left).min(1.0);

    let mut wk_rate_per_day = 0.0f64;
    if let Some(hist) = acct.get("history").and_then(|v| v.as_array()) {
        let mut wk_pts: Vec<(f64, f64)> = hist
            .iter()
            .filter_map(|h| {
                let ts = h.get("ts").and_then(|v| v.as_f64())?;
                let gw = h.get("gw").and_then(|v| v.as_str()).unwrap_or("5h");
                let wf_h = h.get("wf").and_then(|v| v.as_f64()).or_else(|| {
                    if gw == "weekly" {
                        h.get("g").and_then(|v| v.as_f64())
                    } else {
                        None
                    }
                })?;
                if ts >= now - 3.0 * 86_400.0 && ts <= now + 5.0 {
                    Some((ts, wf_h))
                } else {
                    None
                }
            })
            .collect();
        wk_pts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(Ordering::Equal));
        if let (Some(&(t0, w0)), Some(&(t1, w1))) = (wk_pts.first(), wk_pts.last()) {
            let span_d = (t1 - t0) / 86_400.0;
            if span_d >= 0.08 && w0 > w1 {
                wk_rate_per_day = ((w0 - w1) / span_d).clamp(0.0, 2.0);
            }
        }
    }
    // Fallback estimate from total week consumption elapsed so far (assuming 7d cycle)
    if wk_rate_per_day <= 0.001 && wf < 0.99 && days_left < 6.8 {
        let elapsed_d = (7.0 - days_left).max(0.25);
        wk_rate_per_day = ((1.0 - wf) / elapsed_d).clamp(0.0, 2.0);
    }

    let eta_lock_ms = if wk_rate_per_day > 0.005 && usable_wk > 0.0 {
        let eta_s = now + (usable_wk / wk_rate_per_day) * 86_400.0;
        if eta_s < wr {
            json!((eta_s * 1000.0).round() as i64)
        } else {
            Value::Null
        }
    } else {
        Value::Null
    };

    Some(json!({
        "safe_daily_budget": (safe_daily_budget * 10000.0).round() / 10000.0,
        "weekly_rate_per_day": (wk_rate_per_day * 10000.0).round() / 10000.0,
        "days_left": (days_left * 100.0).round() / 100.0,
        "eta_weekly_lock_ms": eta_lock_ms,
    }))
}

pub fn account_status_with_floor(ep_opt: Option<&Value>, usable_floor: f64) -> &'static str {
    let Some(ep) = ep_opt else {
        return "unknown";
    };
    if ep.get("is_weekly_out").and_then(|v| v.as_bool()).unwrap_or(false) {
        return "week_locked";
    }
    let f = ep.get("fraction").and_then(|v| v.as_f64()).unwrap_or(0.0);
    if f <= usable_floor + 1e-6 {
        "exhausted"
    } else if f < RECOMMEND_FLOOR {
        "low"
    } else if f < 0.50 {
        "medium"
    } else {
        "ready"
    }
}

#[cfg(test)]
pub fn account_status(ep_opt: Option<&Value>) -> &'static str {
    account_status_with_floor(ep_opt, EXHAUSTED_THRESHOLD)
}

pub fn dispatch_score_detailed(
    acct: &Value,
    ep_opt: Option<&Value>,
    is_current: bool,
    now: f64,
    prefer_expiring_weekly: bool,
) -> (f64, String) {
    let Some(ep) = ep_opt else {
        return (-10000.0, "暂无配额数据".into());
    };
    let week_locked = ep.get("is_weekly_out").and_then(|v| v.as_bool()).unwrap_or(false);
    let frac = ep.get("fraction").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let reset = ep.get("reset").and_then(|v| v.as_f64()).unwrap_or(0.0);

    if week_locked {
        let wait_h = if reset > now { (reset - now) / 3600.0 } else { 999.0 };
        return (-5000.0 - wait_h, "周限锁定中".into());
    }
    if frac <= EXHAUSTED_THRESHOLD + 1e-6 {
        let wait_h = if reset > now { (reset - now) / 3600.0 } else { 99.0 };
        return (-1000.0 - wait_h, "5h 冷却中".into());
    }
    let mut sc = frac * 100.0;
    let mut reason = if frac >= 0.99 {
        "满额待命".to_string()
    } else if frac >= 0.50 {
        "余量充足".to_string()
    } else if frac >= RECOMMEND_FLOOR {
        "中等余量".to_string()
    } else {
        "残余额度".to_string()
    };
    if frac >= RECOMMEND_FLOOR {
        sc += 50.0;
    } else if frac <= RESIDUAL_THRESHOLD {
        sc -= 25.0;
    }
    if is_current {
        sc += 10.0;
    }

    // Factor in weekly quota safety cushion & expiring-soon weekly bonus
    if let Some(wi) = acct.get("weekly_info") {
        let wf = wi.get("fraction").and_then(|v| v.as_f64()).unwrap_or(1.0);
        let wr = wi.get("reset").and_then(|v| v.as_f64()).unwrap_or(0.0);
        if wf > WEEKLY_LIMIT_FRACTION && wf < 0.15 {
            sc -= 22.0;
            reason = "1w 临近锁线".into();
        }
        if prefer_expiring_weekly && wf > 0.15 && wr > now {
            let hours_to_wk = (wr - now) / 3600.0;
            if hours_to_wk <= 48.0 {
                let urgency = (48.0 - hours_to_wk) / 48.0;
                sc += wf * urgency * 40.0;
                if hours_to_wk <= 24.0 {
                    reason = "临近周刷优先消耗".into();
                }
            }
        }
        if wi.get("estimated").and_then(|v| v.as_bool()).unwrap_or(false) {
            sc -= 15.0;
            reason = format!("{reason} (推算待校准)");
        }
    }
    if acct
        .get("global_reset_sync")
        .and_then(|g| g.get("verified_live"))
        .and_then(|v| v.as_bool())
        == Some(false)
    {
        sc -= 12.0;
        if !reason.contains("推算") {
            reason = format!("{reason} (Reset推算)");
        }
    }
    (sc, reason)
}

#[allow(dead_code)]
#[cfg(test)]
pub fn dispatch_score(ep_opt: Option<&Value>, is_current: bool, now: f64) -> f64 {
    dispatch_score_detailed(&Value::Null, ep_opt, is_current, now, false).0
}

pub fn display_name_for(acct: &Value, email: &str) -> String {
    if let Some(s) = acct.get("alias").and_then(|v| v.as_str()) {
        let t = s.trim();
        if !t.is_empty() {
            return t.to_string();
        }
    }
    email.split('@').next().unwrap_or(email).to_string()
}

pub fn get_snapshot(st: &Value, now_override: Option<f64>) -> Value {
    let now = now_override.unwrap_or_else(now_epoch);
    let current = st.get("current").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let empty_map = serde_json::Map::new();
    let raw_accounts = st
        .get("accounts")
        .and_then(|v| v.as_object())
        .unwrap_or(&empty_map);

    let mut accounts = Vec::new();
    let mut ready_accounts = 0usize;
    let mut residual_accounts = 0usize;
    let mut week_locked_accounts = 0usize;
    let mut reset_est_accounts = 0usize;
    let mut gemini_capacity = 0.0f64;

    let cfg = st.get("config").unwrap_or(&Value::Null);
    let usable_floor = cfg
        .get("usable_floor")
        .and_then(|v| v.as_f64())
        .unwrap_or(EXHAUSTED_THRESHOLD)
        .clamp(EXHAUSTED_THRESHOLD, RESIDUAL_THRESHOLD);
    let prefer_expiring_weekly = cfg
        .get("dispatch_prefer_expiring_weekly")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);

    let mut best_rec: Option<(f64, Value)> = None;
    let mut backup_rec: Option<(f64, Value)> = None;
    let mut next_reset_5h: Option<(f64, Value)> = None;
    let mut next_reset_wk: Option<(f64, Value)> = None;
    let mut blackout_events: Vec<(f64, f64, bool)> = Vec::new(); // (deplete_at, reset_at, usable_now)

    for (email, acct) in raw_accounts {
        let is_cur = !current.is_empty() && current == *email;
        let ep_raw = effective_pool(acct, now);
        let status = account_status_with_floor(ep_raw.as_ref(), usable_floor);
        let (score, rec_reason) =
            dispatch_score_detailed(acct, ep_raw.as_ref(), is_cur, now, prefer_expiring_weekly);

        let ep_with_burn = ep_raw.map(|mut ep| {
            let burn = compute_burn(acct, Some(&ep), now);
            ep["burn"] = burn.unwrap_or(Value::Null);
            ep
        });

        let wk_burn = compute_weekly_burn(acct, now);
        let dname = display_name_for(acct, email);
        let first_seen = acct.get("first_seen").and_then(|v| v.as_f64()).unwrap_or(now);
        let last_seen = acct.get("last_seen").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let fam_map = acct.get("families").and_then(|v| v.as_object());
        let family_count = fam_map.map(|f| f.len()).unwrap_or(0);
        let families_out: Map<String, Value> = fam_map
            .map(|f| {
                f.iter()
                    .map(|(k, v)| {
                        (
                            k.clone(),
                            json!({
                                "fraction": v.get("fraction").and_then(|x| x.as_f64()).unwrap_or(0.0),
                                "reset_ms": ((v.get("reset").and_then(|x| x.as_f64()).unwrap_or(0.0)) * 1000.0).round() as i64,
                                "window": v.get("window").and_then(|x| x.as_str()).unwrap_or("5h"),
                            }),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();

        let tp_pool = acct
            .get("third_party")
            .and_then(|v| normalize_third_party(v, now));

        let wi = acct.get("weekly_info").map(|w| {
            let wf = w.get("fraction").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let wr = w.get("reset").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let wu = w.get("updated").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let mut out = json!({
                "fraction": wf,
                "reset": wr,
                "reset_ms": if wr > 0.0 { (wr * 1000.0).round() as i64 } else { 0 },
                "updated_ms": if wu > 0.0 { (wu * 1000.0).round() as i64 } else { 0 },
            });
            if w.get("estimated").and_then(|v| v.as_bool()).unwrap_or(false) {
                out["estimated"] = json!(true);
            }
            out
        });

        let grs = acct.get("global_reset_sync").cloned().filter(|v| !v.is_null());
        if let Some(ref g) = grs {
            if !g.get("verified_live").and_then(|v| v.as_bool()).unwrap_or(false) {
                reset_est_accounts += 1;
            }
        }

        let health = json!({
            "consecutive_errors": acct.get("consecutive_errors").and_then(|v| v.as_u64()).unwrap_or(0),
            "suspended": acct.get("suspended").and_then(|v| v.as_bool()).unwrap_or(false),
            "last_error": acct.get("last_error").and_then(|v| v.as_str()).unwrap_or(""),
        });

        let item = json!({
            "email": email,
            "display_name": dname,
            "name": acct.get("name").and_then(|v| v.as_str()).unwrap_or(""),
            "alias": acct.get("alias").and_then(|v| v.as_str()).unwrap_or(""),
            "plan": acct.get("plan").and_then(|v| v.as_str()).unwrap_or(""),
            "avatar": acct.get("avatar").and_then(|v| v.as_str()).unwrap_or(""),
            "pinned": acct.get("pinned").and_then(|v| v.as_bool()).unwrap_or(false),
            "is_current": is_cur,
            "first_seen_ms": (first_seen * 1000.0).round() as i64,
            "last_seen_ms": if last_seen > 0.0 { (last_seen * 1000.0).round() as i64 } else { 0 },
            "family_count": family_count,
            "families": Value::Object(families_out),
            "status": status,
            "dispatch_score": (score * 100.0).round() / 100.0,
            "dispatch_reason": rec_reason,
            "weekly_info": wi.unwrap_or(Value::Null),
            "weekly_burn": wk_burn.unwrap_or(Value::Null),
            "global_reset_sync": grs.unwrap_or(Value::Null),
            "health": health,
            "pools": {
                "gemini": ep_with_burn.clone().unwrap_or(Value::Null),
                "third_party": tp_pool.unwrap_or(Value::Null),
            }
        });

        if let Some(ref ep) = ep_with_burn {
            let is_wl = ep.get("is_weekly_out").and_then(|v| v.as_bool()).unwrap_or(false);
            let frac = ep.get("fraction").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let rst = ep.get("reset").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let rst_ms = ep.get("reset_ms").and_then(|v| v.as_i64()).unwrap_or(0);
            let win = ep.get("window").and_then(|v| v.as_str()).unwrap_or("5h");
            let eta_ms = ep
                .get("burn")
                .and_then(|b| b.get("eta_deplete_ms"))
                .and_then(|v| v.as_i64())
                .unwrap_or(0);

            if is_wl {
                week_locked_accounts += 1;
                blackout_events.push((now, rst, false));
                if rst > now {
                    let cand = json!({
                        "email": email,
                        "display_name": dname,
                        "reset_ms": rst_ms,
                        "is_weekly": true,
                    });
                    if next_reset_wk.as_ref().map(|x| rst < x.0).unwrap_or(true) {
                        next_reset_wk = Some((rst, cand));
                    }
                }
            } else if frac > usable_floor + 1e-6 {
                ready_accounts += 1;
                if frac <= RESIDUAL_THRESHOLD {
                    residual_accounts += 1;
                }
                gemini_capacity += frac;
                if is_cur && eta_ms > 0 {
                    blackout_events.push(((eta_ms as f64) / 1000.0, rst, true));
                } else {
                    blackout_events.push((f64::MAX, rst, true));
                }
                let mini = json!({
                    "email": email,
                    "display_name": dname,
                    "fraction": frac,
                    "status": status,
                    "is_current": is_cur,
                    "reason": rec_reason,
                });
                if best_rec.as_ref().map(|(bs, _)| score > *bs).unwrap_or(true) {
                    best_rec = Some((score, mini.clone()));
                }
                if !is_cur
                    && backup_rec
                        .as_ref()
                        .map(|(bks, _)| score > *bks)
                        .unwrap_or(true)
                {
                    backup_rec = Some((score, mini));
                }
            } else {
                if frac > EXHAUSTED_THRESHOLD + 1e-6 && frac <= usable_floor + 1e-6 {
                    residual_accounts += 1;
                }
                blackout_events.push((now, rst, false));
                if rst > now {
                    let cand = json!({
                        "email": email,
                        "display_name": dname,
                        "reset_ms": rst_ms,
                        "is_weekly": win == "weekly",
                    });
                    if win == "weekly" {
                        if next_reset_wk.as_ref().map(|x| rst < x.0).unwrap_or(true) {
                            next_reset_wk = Some((rst, cand));
                        }
                    } else if next_reset_5h.as_ref().map(|x| rst < x.0).unwrap_or(true) {
                        next_reset_5h = Some((rst, cand));
                    }
                }
            }
        }

        accounts.push((first_seen, email.clone(), item));
    }

    accounts.sort_by(|a, b| {
        a.0.partial_cmp(&b.0)
            .unwrap_or(Ordering::Equal)
            .then_with(|| a.1.cmp(&b.1))
    });
    let account_list: Vec<Value> = accounts.into_iter().map(|x| x.2).collect();
    let total_accounts = account_list.len();
    let next_reset = next_reset_5h.or(next_reset_wk).map(|x| x.1);
    let last_poll = st.get("last_poll").and_then(|v| v.as_f64()).unwrap_or(0.0);

    // Detect imminent zero-availability blackout windows (when no account is ready & next reset > now)
    let mut blackout_windows: Vec<Value> = Vec::new();
    if ready_accounts == 0 {
        if let Some(nr_ms) = next_reset
            .as_ref()
            .and_then(|nr| nr.get("reset_ms"))
            .and_then(|v| v.as_i64())
        {
            let now_ms = (now * 1000.0).round() as i64;
            if nr_ms > now_ms {
                blackout_windows.push(json!({
                    "start_ms": now_ms,
                    "end_ms": nr_ms,
                    "duration_sec": (nr_ms - now_ms) / 1000,
                }));
            }
        }
    }

    // Build next-12h rotation planner sequence (current -> top backups -> earliest upcoming unlocks)
    let mut rotation_plan: Vec<Value> = Vec::new();
    let mut rot_candidates: Vec<(f64, i64, Value)> = account_list
        .iter()
        .filter_map(|a| {
            let score = a.get("dispatch_score").and_then(|v| v.as_f64()).unwrap_or(-9999.0);
            let status = a.get("status").and_then(|v| v.as_str()).unwrap_or("");
            let em = a.get("email").and_then(|v| v.as_str()).unwrap_or("");
            let dn = a.get("display_name").and_then(|v| v.as_str()).unwrap_or(em);
            let gp = a.get("pools").and_then(|p| p.get("gemini"))?;
            let f5 = gp.get("fraction").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let rst_ms = gp.get("reset_ms").and_then(|v| v.as_i64()).unwrap_or(0);
            let is_cur = a.get("is_current").and_then(|v| v.as_bool()).unwrap_or(false);
            let eta_ms = gp
                .get("burn")
                .and_then(|b| b.get("eta_deplete_ms"))
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let reason = a.get("dispatch_reason").and_then(|v| v.as_str()).unwrap_or("");
            if status == "week_locked" {
                let hrs = (rst_ms as f64 / 1000.0 - now) / 3600.0;
                if !(0.0..=12.0).contains(&hrs) {
                    return None;
                }
            }
            Some((
                if is_cur { 9999.0 } else { score },
                rst_ms,
                json!({
                    "email": em,
                    "display_name": dn,
                    "is_current": is_cur,
                    "fraction": f5,
                    "status": status,
                    "reset_ms": rst_ms,
                    "eta_deplete_ms": if eta_ms > 0 { json!(eta_ms) } else { Value::Null },
                    "reason": reason,
                }),
            ))
        })
        .collect();
    rot_candidates.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(Ordering::Equal)
            .then_with(|| a.1.cmp(&b.1))
    });
    for (_, _, item) in rot_candidates.into_iter().take(4) {
        rotation_plan.push(item);
    }

    let _ = blackout_events;

    json!({
        "connected": st.get("connected").and_then(|v| v.as_bool()).unwrap_or(false),
        "status_state": st.get("status_state").and_then(|v| v.as_str()).unwrap_or("offline"),
        "last_error": st.get("last_error").and_then(|v| v.as_str()).unwrap_or(""),
        "last_poll_ms": if last_poll > 0.0 { (last_poll * 1000.0).round() as i64 } else { 0 },
        "current": if current.is_empty() { Value::Null } else { json!(current) },
        "config": st.get("config").cloned().unwrap_or(Value::Object(serde_json::Map::new())),
        "accounts": account_list,
        "fleet": {
            "total_accounts": total_accounts,
            "ready_accounts": ready_accounts,
            "residual_accounts": residual_accounts,
            "usable_floor": usable_floor,
            "week_locked_accounts": week_locked_accounts,
            "reset_est_accounts": reset_est_accounts,
            "gemini_capacity": (gemini_capacity * 100.0).round() / 100.0,
            "gemini_max": total_accounts,
            "recommended": best_rec.map(|x| x.1).unwrap_or(Value::Null),
            "recommended_backup": backup_rec.map(|x| x.1).unwrap_or(Value::Null),
            "next_reset": next_reset.unwrap_or(Value::Null),
            "blackout_windows": blackout_windows,
            "rotation_plan": rotation_plan,
        }
    })
}

pub fn summary_text(snap: &Value) -> String {
    let fleet = snap.get("fleet").unwrap_or(&Value::Null);
    let ready = fleet.get("ready_accounts").and_then(|v| v.as_u64()).unwrap_or(0);
    let total = fleet.get("total_accounts").and_then(|v| v.as_u64()).unwrap_or(0);
    let cur = snap.get("current").and_then(|v| v.as_str()).unwrap_or("未登录");
    let mut parts = vec![format!("额度监控：{ready}/{total} 可用 · 当前 {cur}")];

    if let Some(accts) = snap.get("accounts").and_then(|v| v.as_array()) {
        for a in accts {
            let em = a.get("email").and_then(|v| v.as_str()).unwrap_or("");
            let gp = a.get("pools").and_then(|p| p.get("gemini"));
            let pct_str = if let Some(g) = gp.filter(|v| !v.is_null()) {
                let f = g.get("fraction").and_then(|v| v.as_f64()).unwrap_or(0.0);
                if f <= 0.0005 {
                    "0%".into()
                } else if f < 0.01 {
                    "<1%".into()
                } else {
                    format!("{}%", (f * 100.0).round() as i64)
                }
            } else {
                "—".into()
            };
            let wk_str = a
                .get("weekly_info")
                .filter(|v| !v.is_null())
                .and_then(|w| w.get("fraction").and_then(|v| v.as_f64()))
                .map(|wf| format!(" / 1w {}%", (wf * 100.0).round() as i64))
                .unwrap_or_default();
            parts.push(format!("{em}：5h {pct_str}{wk_str}"));
        }
    }
    parts.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::default_state;

    #[test]
    fn test_weekly_lock_zeroes_stale_5h_and_suppresses_burn() {
        let now = 1_800_000_000.0;
        let reset_5h = now + 4.0 * 3600.0;
        let reset_wk = now + 4.0 * 86400.0;
        let acct = json!({
            "email": "locked@example.com",
            "families": {"Gemini": {"label": "Gemini", "fraction": 0.76, "reset": reset_5h, "window": "5h", "updated": now - 60.0}},
            "weekly_info": {"fraction": 0.0, "reset": reset_wk, "updated": now - 60.0},
            "history": [
                {"ts": (now - 900.0) as i64, "g": 0.99, "gr": reset_5h as i64, "gw": "5h"},
                {"ts": (now - 600.0) as i64, "g": 0.88, "gr": reset_5h as i64, "gw": "5h"},
                {"ts": (now - 300.0) as i64, "g": 0.76, "gr": reset_5h as i64, "gw": "5h"},
            ],
        });
        let ep = effective_pool(&acct, now).unwrap();
        assert_eq!(ep["fraction"], 0.0);
        assert_eq!(ep["raw_fraction"], 0.0);
        assert_eq!(ep["window"], "weekly");
        assert_eq!(ep["is_weekly_out"], true);
        assert!(compute_burn(&acct, Some(&ep), now).is_none());
        assert_eq!(account_status(Some(&ep)), "week_locked");
    }

    #[test]
    fn test_burn_smoothing_requires_span_and_caps_spike() {
        let now = 1_800_000_000.0;
        let reset_5h = now + 4.0 * 3600.0;
        let acct_short = json!({
            "families": {"Gemini": {"label": "Gemini", "fraction": 0.60, "reset": reset_5h, "window": "5h", "updated": now}},
            "history": [
                {"ts": (now - 120.0) as i64, "g": 0.90, "gr": reset_5h as i64, "gw": "5h"},
                {"ts": (now - 60.0) as i64, "g": 0.75, "gr": reset_5h as i64, "gw": "5h"},
                {"ts": now as i64, "g": 0.60, "gr": reset_5h as i64, "gw": "5h"},
            ],
        });
        let ep_short = effective_pool(&acct_short, now).unwrap();
        let burn_short = compute_burn(&acct_short, Some(&ep_short), now).unwrap();
        assert_eq!(burn_short["rate_per_hour"], 0.0);
        assert!(burn_short["eta_deplete_ms"].is_null());

        let acct_valid = json!({
            "families": {"Gemini": {"label": "Gemini", "fraction": 0.50, "reset": reset_5h, "window": "5h", "updated": now}},
            "history": [
                {"ts": (now - 900.0) as i64, "g": 0.80, "gr": reset_5h as i64, "gw": "5h"},
                {"ts": (now - 450.0) as i64, "g": 0.65, "gr": reset_5h as i64, "gw": "5h"},
                {"ts": now as i64, "g": 0.50, "gr": reset_5h as i64, "gw": "5h"},
            ],
        });
        let ep_valid = effective_pool(&acct_valid, now).unwrap();
        let burn_valid = compute_burn(&acct_valid, Some(&ep_valid), now).unwrap();
        let rate = burn_valid["rate_per_hour"].as_f64().unwrap();
        assert!(rate > 1.1 && rate <= BURN_MAX_RATE);
        assert!(!burn_valid["eta_deplete_ms"].is_null());

        // Idle decay: if last observed drop was 30 min ago, burn rate must decay down instead of freezing
        let acct_idle = json!({
            "families": {"Gemini": {"label": "Gemini", "fraction": 0.50, "reset": reset_5h, "window": "5h", "updated": now}},
            "history": [
                {"ts": (now - 1800.0) as i64, "g": 0.80, "gr": reset_5h as i64, "gw": "5h"},
                {"ts": (now - 900.0) as i64, "g": 0.50, "gr": reset_5h as i64, "gw": "5h"},
            ],
        });
        let ep_idle = effective_pool(&acct_idle, now).unwrap();
        let burn_idle = compute_burn(&acct_idle, Some(&ep_idle), now).unwrap();
        assert!(burn_idle["rate_per_hour"].as_f64().unwrap() < 0.75);
        assert!(burn_idle["idle_since_sec"].as_i64().unwrap() >= 890);
    }

    #[test]
    fn test_snapshot_prefers_5h_cooldown_for_next_reset() {
        let now = 1_800_000_000.0;
        let mut st = default_state();
        st["current"] = json!("locked@example.com");
        st["connected"] = json!(true);
        st["accounts"]["locked@example.com"] = json!({
            "email": "locked@example.com",
            "first_seen": now - 2000.0,
            "last_seen": now - 10.0,
            "families": {"Gemini": {"label": "Gemini", "fraction": 0.76, "reset": now + 3600.0, "window": "5h", "updated": now - 10.0}},
            "weekly_info": {"fraction": 0.0, "reset": now + 4.0 * 86400.0, "updated": now - 10.0},
        });
        st["accounts"]["cooling@example.com"] = json!({
            "email": "cooling@example.com",
            "first_seen": now - 1000.0,
            "last_seen": now - 60.0,
            "families": {"Gemini": {"label": "Gemini", "fraction": 0.0, "reset": now + 5400.0, "window": "5h", "updated": now - 60.0}},
            "weekly_info": {"fraction": 0.72, "reset": now + 6.0 * 86400.0, "updated": now - 60.0},
        });
        let snap = get_snapshot(&st, Some(now));
        assert_eq!(snap["fleet"]["week_locked_accounts"], 1);
        assert_eq!(snap["fleet"]["next_reset"]["email"], "cooling@example.com");
        assert_eq!(snap["fleet"]["next_reset"]["is_weekly"], false);
        assert!(summary_text(&snap).contains("locked@example.com：5h 0%"));
    }

    #[test]
    fn test_sub_one_percent_5h_is_exhausted_and_low_is_ready() {
        let now = 1_800_000_000.0;
        let mut st = default_state();
        st["current"] = json!("sub1@example.com");
        st["connected"] = json!(true);
        st["accounts"]["sub1@example.com"] = json!({
            "email": "sub1@example.com",
            "first_seen": now - 2000.0,
            "last_seen": now - 10.0,
            "families": {"Gemini": {"label": "Gemini", "fraction": 0.0066, "reset": now + 3600.0, "window": "5h", "updated": now - 10.0}},
            "weekly_info": {"fraction": 0.75, "reset": now + 5.0 * 86400.0, "updated": now - 10.0},
        });
        st["accounts"]["exact1@example.com"] = json!({
            "email": "exact1@example.com",
            "first_seen": now - 1500.0,
            "last_seen": now - 20.0,
            "families": {"Gemini": {"label": "Gemini", "fraction": 0.01, "reset": now + 5400.0, "window": "5h", "updated": now - 20.0}},
            "weekly_info": {"fraction": 0.80, "reset": now + 5.0 * 86400.0, "updated": now - 20.0},
        });
        st["accounts"]["low15@example.com"] = json!({
            "email": "low15@example.com",
            "first_seen": now - 1000.0,
            "last_seen": now - 30.0,
            "families": {"Gemini": {"label": "Gemini", "fraction": 0.15, "reset": now + 7200.0, "window": "5h", "updated": now - 30.0}},
            "weekly_info": {"fraction": 0.85, "reset": now + 5.0 * 86400.0, "updated": now - 30.0},
        });

        let snap = get_snapshot(&st, Some(now));
        let mut by_email = std::collections::HashMap::new();
        for a in snap["accounts"].as_array().unwrap() {
            by_email.insert(a["email"].as_str().unwrap().to_string(), a.clone());
        }
        assert_eq!(by_email["sub1@example.com"]["status"], "exhausted");
        assert_eq!(by_email["exact1@example.com"]["status"], "exhausted");
        assert_eq!(by_email["low15@example.com"]["status"], "low");
        assert!(by_email["sub1@example.com"]["pools"]["gemini"]["burn"].is_null());
        assert_eq!(snap["fleet"]["ready_accounts"], 1);
        assert_eq!(snap["fleet"]["recommended"]["email"], "low15@example.com");
        assert_eq!(by_email["low15@example.com"]["family_count"], 1);
    }

    #[test]
    fn test_record_history_ignores_sliding_reset_drift_when_idle_full() {
        let now = 1_800_000_000.0;
        let mut acct = json!({
            "families": {
                "Gemini 4 Hydrogen": {
                    "label": "Gemini 4 Hydrogen",
                    "fraction": 1.0,
                    "reset": now + 18000.0,
                    "window": "5h",
                }
            }
        });
        record_history(&mut acct, now);
        assert_eq!(acct["history"].as_array().unwrap().len(), 1);
        for step in 1..20 {
            let t = now + (step as f64) * 10.0;
            acct["families"]["Gemini 4 Hydrogen"]["reset"] = json!(t + 18000.0);
            record_history(&mut acct, t);
        }
        assert_eq!(acct["history"].as_array().unwrap().len(), 1);

        acct["families"]["Gemini 4 Hydrogen"]["fraction"] = json!(0.98);
        acct["families"]["Gemini 4 Hydrogen"]["reset"] = json!(now + 18000.0);
        record_history(&mut acct, now + 300.0);
        assert_eq!(acct["history"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn test_display_name_prefers_alias_then_email_handle_not_profile_name() {
        let acct_with_name = json!({"name": "Google Profile Name", "alias": ""});
        assert_eq!(
            display_name_for(&acct_with_name, "user123@gmail.com"),
            "user123"
        );
        let acct_with_alias = json!({"name": "Google Profile Name", "alias": "主力号"});
        assert_eq!(
            display_name_for(&acct_with_alias, "user123@gmail.com"),
            "主力号"
        );
    }

    #[test]
    fn test_recommended_backup_never_returns_current_account() {
        let now = 1_800_000_000.0;
        let mut st = default_state();
        st["current"] = json!("cur40@example.com");
        st["connected"] = json!(true);
        st["accounts"]["cur40@example.com"] = json!({
            "email": "cur40@example.com",
            "first_seen": now - 2000.0,
            "last_seen": now - 5.0,
            "families": {"Gemini 4 Hydrogen": {"label": "Gemini 4 Hydrogen", "fraction": 0.40, "reset": now + 3600.0, "window": "5h", "updated": now - 5.0}},
        });
        st["accounts"]["full100@example.com"] = json!({
            "email": "full100@example.com",
            "first_seen": now - 1000.0,
            "last_seen": now - 300.0,
            "families": {"Gemini 4 Hydrogen": {"label": "Gemini 4 Hydrogen", "fraction": 1.0, "reset": now + 18000.0, "window": "5h", "updated": now - 300.0}},
        });
        let snap = get_snapshot(&st, Some(now));
        assert_eq!(snap["fleet"]["recommended"]["email"], "full100@example.com");
        assert_eq!(
            snap["fleet"]["recommended_backup"]["email"],
            "full100@example.com"
        );
    }

    #[test]
    fn test_normalize_third_party_legacy_week_locked_and_disabled() {
        let now = 1_800_000_000.0;
        let reset_1w = now + 14.0 * 3600.0;

        // Legacy persisted state: dummy 1.0 on 5h while 1w is 0.0 (week-locked)
        let legacy = json!({
            "fraction_5h": 1.0,
            "reset_5h": 0.0,
            "fraction_1w": 0.0,
            "reset_1w": reset_1w,
            "updated": now - 30.0,
        });
        let norm = normalize_third_party(&legacy, now).unwrap();
        assert_eq!(norm["week_locked"], true);
        assert_eq!(norm["fraction_5h"], 0.0);
        assert_eq!(norm["raw_fraction_5h"], 1.0);
        assert_eq!(norm["disabled_5h"], false);
        assert_eq!(norm["fraction_1w"], 0.0);
        assert_eq!(norm["disabled_1w"], false);
        assert_eq!(norm["effective_fraction"], 0.0);
        assert_eq!(norm["effective_window"], "weekly");
        assert_eq!(norm["effective_reset"], reset_1w);

        // Legacy persisted state at <= 0.05 without reset_1w
        let legacy_no_rst = json!({
            "fraction_5h": 0.92,
            "fraction_1w": 0.04,
            "updated": now,
        });
        let norm_nr = normalize_third_party(&legacy_no_rst, now).unwrap();
        assert_eq!(norm_nr["week_locked"], true);
        assert_eq!(norm_nr["fraction_5h"], 0.0);
        assert_eq!(norm_nr["raw_fraction_5h"], 0.92);
        assert_eq!(norm_nr["effective_fraction"], 0.0);
        assert_eq!(norm_nr["effective_window"], "weekly");

        // v1.6.5 live persisted state: disabled_5h = true, dummy raw_fraction_5h = 1.0
        let v165 = json!({
            "fraction_5h": Value::Null,
            "raw_fraction_5h": 1.0,
            "disabled_5h": true,
            "reset_5h": 0.0,
            "fraction_1w": 0.0,
            "disabled_1w": false,
            "reset_1w": reset_1w,
            "week_locked": true,
            "effective_fraction": 0.0,
            "effective_window": "weekly",
            "effective_reset": reset_1w,
            "updated": now,
        });
        let norm_v = normalize_third_party(&v165, now).unwrap();
        assert!(norm_v["fraction_5h"].is_null());
        assert_eq!(norm_v["raw_fraction_5h"], 1.0);
        assert_eq!(norm_v["disabled_5h"], true);
        assert_eq!(norm_v["week_locked"], true);
        assert_eq!(norm_v["effective_fraction"], 0.0);
        assert_eq!(norm_v["effective_window"], "weekly");
        assert_eq!(norm_v["effective_reset"], reset_1w);
    }

    #[test]
    fn test_normalize_third_party_tightest_and_tie_break() {
        let now = 1_800_000_000.0;

        // 1w tighter than 5h (not week-locked)
        let wk_tighter = json!({
            "fraction_5h": 0.85,
            "reset_5h": now + 3600.0,
            "fraction_1w": 0.42,
            "reset_1w": now + 86400.0,
            "updated": now,
        });
        let n1 = normalize_third_party(&wk_tighter, now).unwrap();
        assert_eq!(n1["week_locked"], false);
        assert_eq!(n1["effective_fraction"], 0.42);
        assert_eq!(n1["effective_window"], "weekly");
        assert_eq!(n1["effective_reset"], now + 86400.0);

        // Tie on remaining_fraction breaks by soonest future reset (weekly resets sooner than 5h)
        let tie_wk_sooner = json!({
            "fraction_5h": 0.50,
            "reset_5h": now + 14400.0,
            "fraction_1w": 0.50,
            "reset_1w": now + 3600.0,
            "updated": now,
        });
        let n2 = normalize_third_party(&tie_wk_sooner, now).unwrap();
        assert_eq!(n2["effective_fraction"], 0.50);
        assert_eq!(n2["effective_window"], "weekly");
        assert_eq!(n2["effective_reset"], now + 3600.0);

        // Tie on remaining_fraction breaks by soonest future reset (5h resets sooner than weekly)
        let tie_5h_sooner = json!({
            "fraction_5h": 0.50,
            "reset_5h": now + 3600.0,
            "fraction_1w": 0.50,
            "reset_1w": now + 86400.0,
            "updated": now,
        });
        let n3 = normalize_third_party(&tie_5h_sooner, now).unwrap();
        assert_eq!(n3["effective_fraction"], 0.50);
        assert_eq!(n3["effective_window"], "5h");
        assert_eq!(n3["effective_reset"], now + 3600.0);

        // disabled_1w ignores dummy 0.0 on 1w so it does NOT trigger week_locked
        let dis_1w = json!({
            "fraction_5h": 0.65,
            "reset_5h": now + 7200.0,
            "fraction_1w": 0.0,
            "disabled_1w": true,
            "reset_1w": now + 86400.0,
            "updated": now,
        });
        let n4 = normalize_third_party(&dis_1w, now).unwrap();
        assert_eq!(n4["week_locked"], false);
        assert!(n4["fraction_1w"].is_null());
        assert_eq!(n4["effective_fraction"], 0.65);
        assert_eq!(n4["effective_window"], "5h");
    }

    #[test]
    fn test_snapshot_normalizes_legacy_third_party() {
        let now = 1_800_000_000.0;
        let reset_1w = now + 50_000.0;
        let mut st = default_state();
        st["current"] = json!("u@example.com");
        st["connected"] = json!(true);
        st["accounts"]["u@example.com"] = json!({
            "email": "u@example.com",
            "first_seen": now - 1000.0,
            "last_seen": now - 10.0,
            "families": {"Gemini": {"label": "Gemini", "fraction": 0.88, "reset": now + 10000.0, "window": "5h", "updated": now - 10.0}},
            "weekly_info": {"fraction": 0.73, "reset": now + 500000.0, "updated": now - 10.0},
            "third_party": {"fraction_5h": 1.0, "reset_5h": 0.0, "fraction_1w": 0.0, "reset_1w": reset_1w, "updated": now - 10.0},
        });
        let snap = get_snapshot(&st, Some(now));
        let tp = &snap["accounts"][0]["pools"]["third_party"];
        assert_eq!(tp["week_locked"], true);
        assert_eq!(tp["effective_fraction"], 0.0);
        assert_eq!(tp["fraction_5h"], 0.0);
        assert_eq!(tp["raw_fraction_5h"], 1.0);
        assert_eq!(tp["effective_window"], "weekly");
        assert_eq!(tp["effective_reset"], reset_1w);
    }
}
