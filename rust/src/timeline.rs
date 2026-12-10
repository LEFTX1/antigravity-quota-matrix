use crate::analytics::display_name_for;
use crate::cache_diag::{idx_to_cause, load_user_prompts, CAUSE_NAMES};
use crate::constants::{timeline_range_spec, SPAN_MERGE_GAP_SEC};
use crate::storage::now_epoch;
use crate::token_log::{find_conversation_transcript_path, load_conversation_detail, load_token_diagnostics};
use chrono::{Local, TimeZone};
use serde_json::{json, Map, Value};
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};

pub const UNATTRIBUTED_KEY: &str = "__unattributed__";
const ATTR_PAD_SEC: i64 = 180;

#[derive(Clone, Debug)]
pub struct AccountSpan {
    pub email: String,
    pub start: i64,
    pub end: i64,
}

fn infer_history_spans(st: &Value) -> Vec<(i64, i64, String, i32)> {
    let mut out = Vec::new();
    let Some(accts) = st.get("accounts").and_then(|v| v.as_object()) else {
        return out;
    };
    for (email, acct) in accts {
        let em = email.trim();
        if em.is_empty() {
            continue;
        }
        let Some(hist) = acct.get("history").and_then(|v| v.as_array()) else {
            continue;
        };
        let mut ts_list: Vec<i64> = hist
            .iter()
            .filter_map(|h| h.get("ts").and_then(|v| v.as_i64()).filter(|&t| t > 0))
            .collect();
        if ts_list.is_empty() {
            continue;
        }
        ts_list.sort_unstable();
        ts_list.dedup();
        let mut seg_s = ts_list[0];
        let mut seg_e = ts_list[0];
        for &ts in &ts_list[1..] {
            if ts - seg_e <= 1800 {
                seg_e = ts;
            } else {
                out.push((seg_s, seg_e, em.to_string(), 0));
                seg_s = ts;
                seg_e = ts;
            }
        }
        out.push((seg_s, seg_e, em.to_string(), 0));
    }
    out
}

pub fn build_account_spans(st: &Value) -> Vec<AccountSpan> {
    let mut raw: Vec<(i64, i64, String, i32)> = Vec::new();
    if let Some(arr) = st.get("spans").and_then(|v| v.as_array()) {
        for item in arr {
            let em = item
                .get("email")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if em.is_empty() {
                continue;
            }
            let s = item.get("start").and_then(|v| v.as_i64()).unwrap_or(0);
            let e = item.get("end").and_then(|v| v.as_i64()).unwrap_or(s);
            if s > 0 {
                raw.push((s.min(e), s.max(e), em.to_string(), 1));
            }
        }
    }
    raw.extend(infer_history_spans(st));
    if raw.is_empty() {
        return Vec::new();
    }
    raw.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.3.cmp(&a.3)).then_with(|| a.1.cmp(&b.1)));

    let mut merged: Vec<(i64, i64, String, i32)> = Vec::with_capacity(raw.len());
    for (mut s0, s1, em, pri) in raw {
        if let Some(prev) = merged.last_mut() {
            if prev.2 == em && s0 <= prev.1 + SPAN_MERGE_GAP_SEC {
                prev.1 = prev.1.max(s1);
                prev.3 = prev.3.max(pri);
                continue;
            }
            if s0 <= prev.1 {
                if prev.3 > pri {
                    s0 = prev.1 + 1;
                    if s0 > s1 {
                        continue;
                    }
                } else if pri > prev.3 {
                    prev.1 = s0 - 1;
                    if prev.0 > prev.1 {
                        merged.pop();
                    }
                } else {
                    let mid = (prev.1 + s0) / 2;
                    prev.1 = mid;
                    s0 = mid + 1;
                    if s0 > s1 {
                        continue;
                    }
                }
            }
        }
        if s0 <= s1 {
            merged.push((s0, s1, em, pri));
        }
    }

    merged
        .into_iter()
        .filter(|x| x.0 <= x.1)
        .map(|(start, end, email, _)| AccountSpan { email, start, end })
        .collect()
}

pub fn attribute_timestamp(ts: i64, spans: &[AccountSpan]) -> String {
    if spans.is_empty() {
        return UNATTRIBUTED_KEY.to_string();
    }
    // Binary search last span with start <= ts
    let pos = spans.partition_point(|sp| sp.start <= ts);
    if pos > 0 {
        let idx = pos - 1;
        let sp = &spans[idx];
        if ts >= sp.start && ts <= sp.end {
            return sp.email.clone();
        }
        let mut right_lim = sp.end + ATTR_PAD_SEC;
        if idx + 1 < spans.len() {
            right_lim = right_lim.min((sp.end + spans[idx + 1].start) / 2);
        }
        if ts <= right_lim {
            return sp.email.clone();
        }
    }
    if pos < spans.len() {
        let next_sp = &spans[pos];
        let mut left_lim = next_sp.start - ATTR_PAD_SEC;
        if pos > 0 {
            left_lim = left_lim.max((spans[pos - 1].end + next_sp.start) / 2 + 1);
        }
        if ts >= left_lim {
            return next_sp.email.clone();
        }
    }
    UNATTRIBUTED_KEY.to_string()
}

pub fn attribute_conv_info(
    cid: &str,
    ts: i64,
    st: &Value,
    spans: &[AccountSpan],
) -> (String, &'static str) {
    if !cid.is_empty() {
        if let Some(ov) = st
            .get("conv_account_overrides")
            .and_then(|v| v.get(cid))
            .and_then(|v| v.as_str())
        {
            let clean = ov.trim();
            if !clean.is_empty() {
                return (clean.to_string(), "override");
            }
        }
        if let Some(arr) = st
            .get("conv_accounts")
            .and_then(|v| v.get(cid))
            .and_then(|v| v.as_array())
        {
            let slack = SPAN_MERGE_GAP_SEC;
            for item in arr.iter().rev() {
                if let Some(tuple) = item.as_array() {
                    if tuple.len() >= 3 {
                        let s = tuple[0].as_i64().unwrap_or(0);
                        let e = tuple[1].as_i64().unwrap_or(s);
                        let em = tuple[2].as_str().unwrap_or("").trim();
                        if !em.is_empty() && ts >= s - slack && ts <= e + slack {
                            return (em.to_string(), "hook_cid");
                        }
                    }
                }
            }
        }
    }
    let by_span = attribute_timestamp(ts, spans);
    if by_span != UNATTRIBUTED_KEY {
        return (by_span, "timestamp_span");
    }
    (UNATTRIBUTED_KEY.to_string(), "unattributed")
}

#[derive(Clone, Debug)]
pub struct CleanHistPt {
    pub ts: i64,
    pub g: f64,
    pub gr: i64,
    #[allow(dead_code)]
    pub gw: String,
}

pub fn clean_quota_history(hist: &[Value]) -> Vec<CleanHistPt> {
    let mut raw: Vec<CleanHistPt> = Vec::new();
    for h in hist {
        let gw = h
            .get("gw")
            .and_then(|v| v.as_str())
            .unwrap_or("5h")
            .to_string();
        if gw != "5h" {
            continue;
        }
        let ts = h.get("ts").and_then(|v| v.as_i64()).unwrap_or(0);
        let g = h.get("g").and_then(|v| v.as_f64()).unwrap_or(-1.0);
        let gr = h.get("gr").and_then(|v| v.as_i64()).unwrap_or(0);
        if ts > 0 && g >= 0.0 {
            raw.push(CleanHistPt { ts, g, gr, gw });
        }
    }
    raw.sort_by_key(|p| p.ts);
    if raw.len() <= 2 {
        return raw;
    }

    // Identify newer reset cohorts appearing near an older cohort within +/-3600s and strip stale interleaved bounces
    let mut max_gr_after_ts: Vec<(i64, i64)> = Vec::new(); // (first_seen_ts, max_gr)
    let mut cur_max_gr = 0i64;
    for pt in &raw {
        if pt.gr > cur_max_gr + 120 {
            cur_max_gr = pt.gr;
            max_gr_after_ts.push((pt.ts, pt.gr));
        }
    }

    let mut cleaned: Vec<CleanHistPt> = Vec::with_capacity(raw.len());
    for pt in raw {
        let mut stale_oscillation = false;
        for &(jump_ts, new_gr) in &max_gr_after_ts {
            if pt.ts >= jump_ts && new_gr > pt.gr + 120 && pt.ts - jump_ts <= 3600 {
                stale_oscillation = true;
                break;
            }
        }
        if !stale_oscillation {
            cleaned.push(pt);
        }
    }
    cleaned
}

pub fn extract_quota_deltas(acct: &Value) -> Vec<(i64, i64, f64)> {
    let Some(hist) = acct.get("history").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let pts = clean_quota_history(hist);
    let mut deltas = Vec::new();
    for w in pts.windows(2) {
        let prev = &w[0];
        let curr = &w[1];
        if (curr.gr - prev.gr).abs() <= 600 || (curr.gr == 0 && prev.gr == 0) {
            if prev.g > curr.g {
                let pct = ((prev.g - curr.g) * 100.0).clamp(0.0, 100.0);
                if pct > 1e-4 {
                    deltas.push((prev.ts, curr.ts, pct));
                }
            }
        }
    }
    deltas
}

pub fn smooth_series(series: &[f64]) -> Vec<f64> {
    let n = series.len();
    if n == 0 {
        return Vec::new();
    }
    let mut active = vec![false; n];
    for i in 0..n {
        if series[i] > 0.0 {
            active[i] = true;
        } else if i > 0 && i + 1 < n && series[i - 1] > 0.0 && series[i + 1] > 0.0 {
            active[i] = true;
        }
    }
    let mut out = vec![0.0; n];
    for i in 0..n {
        if !active[i] {
            continue;
        }
        let l = if i > 0 { series[i - 1] } else { series[i] };
        let r = if i + 1 < n { series[i + 1] } else { series[i] };
        out[i] = 0.2 * l + 0.6 * series[i] + 0.2 * r;
    }
    out
}

fn day_bucket_bounds(range_sec: i64, now_sec: i64) -> (i64, Vec<(i64, i64)>) {
    let days = (range_sec / 86400).max(1);
    let today_local = Local
        .timestamp_opt(now_sec, 0)
        .single()
        .map(|dt| dt.date_naive())
        .unwrap_or_else(|| Local::now().date_naive());
    let mut out = Vec::with_capacity(days as usize);
    for off in (0..days).rev() {
        let d = today_local - chrono::Duration::days(off);
        let ndt = d.and_hms_opt(0, 0, 0).unwrap();
        let start = Local
            .from_local_datetime(&ndt)
            .single()
            .map(|dt| dt.timestamp())
            .unwrap_or(now_sec - (off + 1) * 86400);
        let end = start + 86400;
        out.push((start, end));
    }
    let win_start = out.first().map(|x| x.0).unwrap_or(now_sec - range_sec);
    (win_start, out)
}

#[derive(Clone, Default)]
struct BucketWork {
    start_s: i64,
    end_s: i64,
    calls: i64,
    in_t: i64,
    ca_t: i64,
    out_t: i64,
    act_usd_m: i64,
    theo_in: i64,
    theo_ca: i64,
    theo_usd_m: i64,
    waste_in: i64,
    waste_usd_m: i64,
    miss_events: i64,
    max_mult_x10: i64,
    quota_spent: f64,
    by_acct_val: HashMap<String, f64>,
    causes: HashMap<String, (i64, i64, i64)>, // events, waste_in, waste_usd_m
    anomalies: Vec<Value>,
}

pub fn build_usage_timeline(
    st: &Value,
    scope: &str,
    metric: &str,
    token_unit: &str,
    range_key: &str,
    granularity: &str,
    now_override: Option<f64>,
) -> Value {
    let diag = load_token_diagnostics(st);
    build_usage_timeline_from_ref(
        st,
        scope,
        metric,
        token_unit,
        range_key,
        granularity,
        now_override,
        Some(diag.as_ref()),
        None,
    )
}

#[allow(dead_code, clippy::too_many_arguments)]
pub fn build_usage_timeline_from_sources(
    st: &Value,
    raw_scope: &str,
    raw_metric: &str,
    raw_token_unit: &str,
    raw_range_key: &str,
    raw_granularity: &str,
    now_override: Option<f64>,
    diag_override: Option<Value>,
    minute_bins_override: Option<Vec<(i64, i64, i64, i64, i64, i64)>>,
) -> Value {
    build_usage_timeline_from_ref(
        st,
        raw_scope,
        raw_metric,
        raw_token_unit,
        raw_range_key,
        raw_granularity,
        now_override,
        diag_override.as_ref(),
        minute_bins_override,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_usage_timeline_from_ref(
    st: &Value,
    raw_scope: &str,
    raw_metric: &str,
    raw_token_unit: &str,
    raw_range_key: &str,
    raw_granularity: &str,
    now_override: Option<f64>,
    diag_override: Option<&Value>,
    minute_bins_override: Option<Vec<(i64, i64, i64, i64, i64, i64)>>,
) -> Value {
    let now = now_override.unwrap_or_else(now_epoch);
    let now_s = now.round() as i64;
    let scope = if raw_scope.trim().is_empty() {
        "all"
    } else {
        raw_scope.trim()
    };
    let metric = if raw_metric == "quota" { "quota" } else { "tokens" };
    let token_unit = match raw_token_unit {
        "fresh" | "usd" => raw_token_unit,
        _ => "total",
    };
    let (range_key, range_sec, default_bsec) = timeline_range_spec(raw_range_key);
    let is_day_gran = (raw_granularity == "day" && (range_key == "24h" || range_key == "7d" || range_key == "14d" || range_key == "30d"))
        || (raw_granularity == "auto" && (range_key == "14d" || range_key == "30d"));
    let granularity = if is_day_gran { "day" } else { "bucket" };

    let (win_start, ranges): (i64, Vec<(i64, i64)>) = if is_day_gran {
        day_bucket_bounds(range_sec, now_s)
    } else {
        let n_buckets = (range_sec / default_bsec).max(1) as usize;
        let end_aligned = ((now_s / default_bsec) + 1) * default_bsec;
        let ws = end_aligned - (n_buckets as i64) * default_bsec;
        let mut r = Vec::with_capacity(n_buckets);
        for i in 0..n_buckets {
            let s = ws + (i as i64) * default_bsec;
            r.push((s, s + default_bsec));
        }
        (ws, r)
    };
    let bucket_sec = if is_day_gran { 86400 } else { default_bsec };
    let win_end = ranges.last().map(|x| x.1).unwrap_or(now_s);
    let n_buckets = ranges.len();
    let mut buckets: Vec<BucketWork> = ranges
        .iter()
        .map(|&(s, e)| BucketWork {
            start_s: s,
            end_s: e,
            ..Default::default()
        })
        .collect();

    let bucket_index_for = |ts: i64| -> Option<usize> {
        if ts < win_start || ts >= win_end {
            return None;
        }
        if !is_day_gran {
            let idx = ((ts - win_start) / bucket_sec) as usize;
            if idx < n_buckets {
                Some(idx)
            } else {
                None
            }
        } else {
            ranges
                .iter()
                .position(|&(s, e)| ts >= s && ts < e)
        }
    };

    let empty_accts = Map::new();
    let raw_accts = st
        .get("accounts")
        .and_then(|v| v.as_object())
        .unwrap_or(&empty_accts);
    let spans = build_account_spans(st);

    // Deterministic color assignment by first_seen / email
    let mut acct_order: Vec<(f64, String)> = raw_accts
        .iter()
        .map(|(em, v)| {
            (
                v.get("first_seen").and_then(|x| x.as_f64()).unwrap_or(0.0),
                em.clone(),
            )
        })
        .collect();
    acct_order.sort_by(|a, b| {
        a.0.partial_cmp(&b.0)
            .unwrap_or(Ordering::Equal)
            .then_with(|| a.1.cmp(&b.1))
    });
    let mut color_map: HashMap<String, usize> = HashMap::new();
    for (idx, (_, em)) in acct_order.iter().enumerate() {
        color_map.insert(em.clone(), idx);
    }

    // Track quota deltas & coverage window per account (plus fleet-wide quota spend for scope_share_pct)
    let mut fleet_quota_by_acct: HashMap<String, f64> = HashMap::new();
    let mut quota_spent_by_acct: HashMap<String, f64> = HashMap::new();
    let mut hist_cov_by_acct: HashMap<String, (i64, i64, f64)> = HashMap::new(); // (min_ts, max_ts, pct)
    let mut quota_waterlines: Map<String, Value> = Map::new();

    for (em, acct) in raw_accts {
        let deltas = extract_quota_deltas(acct);
        let mut fleet_q_sum = 0.0f64;
        for (t0, t1, pct) in &deltas {
            let mid = (t0 + t1) / 2;
            if mid >= win_start && mid < win_end {
                fleet_q_sum += *pct;
                if metric == "quota" && (scope == "all" || scope == em) {
                    if let Some(bi) = bucket_index_for(mid) {
                        buckets[bi].quota_spent += *pct;
                        *buckets[bi].by_acct_val.entry(em.clone()).or_insert(0.0) += *pct;
                    }
                }
            }
        }
        if fleet_q_sum > 0.0 {
            fleet_quota_by_acct.insert(em.clone(), fleet_q_sum);
            if scope == "all" || scope == em {
                quota_spent_by_acct.insert(em.clone(), fleet_q_sum);
            }
        }
        if scope != "all" && scope != em {
            continue;
        }

        if let Some(hist) = acct.get("history").and_then(|v| v.as_array()) {
            let mut cleaned = clean_quota_history(hist);
            let last_seen = acct
                .get("last_seen")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0)
                .round() as i64;
            if last_seen >= win_start && last_seen <= win_end.min(now_s) {
                if let Some(ep) = crate::analytics::effective_pool(acct, now) {
                    let is_wk = ep.get("window").and_then(|v| v.as_str()) == Some("weekly");
                    let is_ref = ep.get("is_refreshed").and_then(|v| v.as_bool()).unwrap_or(false);
                    if !is_wk && !is_ref {
                        let frac = ep.get("fraction").and_then(|v| v.as_f64()).unwrap_or(0.0);
                        let rst = ep.get("reset").and_then(|v| v.as_f64()).unwrap_or(0.0).round() as i64;
                        if cleaned.last().map(|p| last_seen - p.ts > 60).unwrap_or(true) {
                            cleaned.push(CleanHistPt {
                                ts: last_seen,
                                g: frac,
                                gr: rst,
                                gw: "5h".to_string(),
                            });
                        }
                    }
                }
            }
            let mut in_win: Vec<&CleanHistPt> = cleaned
                .iter()
                .filter(|p| p.ts >= win_start && p.ts <= win_end)
                .collect();
            if !in_win.is_empty() {
                let min_t = in_win.first().unwrap().ts;
                let max_t = in_win.last().unwrap().ts.max(now_s);
                let mut cov_pct = 0.0f64;
                for w in in_win.windows(2) {
                    if ((w[1].gr - w[0].gr).abs() <= 600 || (w[1].gr == 0 && w[0].gr == 0))
                        && w[0].g > w[1].g
                    {
                        cov_pct += (w[0].g - w[1].g) * 100.0;
                    }
                }
                hist_cov_by_acct.insert(em.clone(), (min_t, max_t, cov_pct));

                let mut segs: Vec<Vec<Value>> = Vec::new();
                let mut cur_seg: Vec<Value> = Vec::new();
                let mut prev_gr = in_win[0].gr;
                for p in in_win.drain(..) {
                    if !cur_seg.is_empty() && (p.gr - prev_gr).abs() > 600 {
                        segs.push(cur_seg);
                        cur_seg = Vec::new();
                    }
                    let fidx = if is_day_gran {
                        bucket_index_for(p.ts).unwrap_or(0) as f64
                    } else {
                        ((p.ts - win_start) as f64 / bucket_sec as f64).clamp(0.0, (n_buckets - 1) as f64)
                    };
                    let pct_val = ((p.g * 100.0) * 10.0).round() / 10.0;
                    cur_seg.push(json!([(fidx * 100.0).round() / 100.0, pct_val]));
                    prev_gr = p.gr;
                }
                if !cur_seg.is_empty() {
                    segs.push(cur_seg);
                }
                if !segs.is_empty() {
                    quota_waterlines.insert(em.clone(), json!(segs));
                }
            }
        }
    }

    // Track per-account token accumulators across whole range AND within history-covered window
    #[derive(Default)]
    struct ShareAccum {
        calls: i64,
        in_t: i64,
        ca_t: i64,
        out_t: i64,
        act_usd_m: i64,
        waste_in: i64,
        val: f64,
        cov_fresh: i64,
        cov_total: i64,
        cov_usd_m: i64,
        cov_calls: i64,
        cov_theo_in: i64,
        cov_theo_ca: i64,
    }
    let mut fleet_token_by_acct: HashMap<String, f64> = HashMap::new();
    let mut share_by_acct: HashMap<String, ShareAccum> = HashMap::new();
    let mut conv_anomalies_in_bucket: Vec<HashSet<String>> = vec![HashSet::new(); n_buckets];
    let mut bucket_switches: Vec<Vec<(String, String)>> = vec![Vec::new(); n_buckets];

    let mut add_bin = |cid: &str,
                       title: &str,
                       b_arr: &[i64],
                       anoms_for_bin: &[&Value]| {
        if b_arr.len() < 6 {
            return;
        }
        let bin_ep = b_arr[0];
        let Some(bi) = bucket_index_for(bin_ep) else {
            return;
        };
        let (acct_key, _) = attribute_conv_info(cid, bin_ep, st, &spans);
        let calls = b_arr[1];
        let in_t = b_arr[2];
        let ca_t = b_arr[3];
        let out_t = b_arr[4];
        let act_usd_m = b_arr[5];
        let b_val_for_fleet = match metric {
            "tokens" => match token_unit {
                "fresh" => (in_t + out_t) as f64,
                "usd" => act_usd_m as f64 / 1e6,
                _ => (in_t + ca_t + out_t) as f64,
            },
            _ => 0.0,
        };
        if metric == "tokens" && b_val_for_fleet > 0.0 {
            *fleet_token_by_acct.entry(acct_key.clone()).or_insert(0.0) += b_val_for_fleet;
        }
        if scope != "all" && scope != acct_key {
            return;
        }
        let theo_in = *b_arr.get(6).unwrap_or(&in_t);
        let theo_ca = *b_arr.get(7).unwrap_or(&ca_t);
        let theo_usd_m = *b_arr.get(8).unwrap_or(&act_usd_m);
        let waste_in = *b_arr.get(9).unwrap_or(&0);
        let waste_usd_m = *b_arr.get(10).unwrap_or(&0);
        let miss_ev = *b_arr.get(11).unwrap_or(&0);
        let top_c_idx = *b_arr.get(12).unwrap_or(&0);
        let max_mx10 = *b_arr.get(13).unwrap_or(&10);

        let bw = &mut buckets[bi];
        bw.calls += calls;
        bw.in_t += in_t;
        bw.ca_t += ca_t;
        bw.out_t += out_t;
        bw.act_usd_m += act_usd_m;
        bw.theo_in += theo_in;
        bw.theo_ca += theo_ca;
        bw.theo_usd_m += theo_usd_m;
        bw.waste_in += waste_in;
        bw.waste_usd_m += waste_usd_m;
        bw.miss_events += miss_ev;
        bw.max_mult_x10 = bw.max_mult_x10.max(max_mx10);
        if waste_in > 0 && top_c_idx >= 1 {
            let cname = idx_to_cause(top_c_idx).to_string();
            let ce = bw.causes.entry(cname).or_insert((0, 0, 0));
            ce.0 += miss_ev;
            ce.1 += waste_in;
            ce.2 += waste_usd_m;
        }

        let b_val = match metric {
            "tokens" => match token_unit {
                "fresh" => (in_t + out_t) as f64,
                "usd" => act_usd_m as f64 / 1e6,
                _ => (in_t + ca_t + out_t) as f64,
            },
            _ => 0.0,
        };
        if metric == "tokens" {
            *bw.by_acct_val.entry(acct_key.clone()).or_insert(0.0) += b_val;
        }

        let sa = share_by_acct.entry(acct_key.clone()).or_default();
        sa.calls += calls;
        sa.in_t += in_t;
        sa.ca_t += ca_t;
        sa.out_t += out_t;
        sa.act_usd_m += act_usd_m;
        sa.waste_in += waste_in;
        sa.val += if metric == "tokens" { b_val } else { 0.0 };

        if let Some(&(cov_s, cov_e, _)) = hist_cov_by_acct.get(&acct_key) {
            if bin_ep >= cov_s - 60 && bin_ep <= cov_e {
                sa.cov_fresh += in_t + out_t;
                sa.cov_total += in_t + ca_t + out_t;
                sa.cov_usd_m += act_usd_m;
                sa.cov_calls += calls;
                sa.cov_theo_in += theo_in;
                sa.cov_theo_ca += theo_ca;
            }
        }

        for av in anoms_for_bin {
            if let Some(arr) = av.as_array() {
                if arr.len() >= 12 {
                    let ats = arr[0].as_i64().unwrap_or(bin_ep);
                    let c_idx = arr[1].as_i64().unwrap_or(5);
                    let w_in = arr[2].as_i64().unwrap_or(0);
                    let w_usd_m = arr[3].as_i64().unwrap_or(0);
                    let gap_sec = arr[4].as_i64().unwrap_or(0);
                    let prev_ctx = arr[5].as_i64().unwrap_or(0);
                    let s_in = arr[6].as_i64().unwrap_or(0);
                    let s_ca = arr[7].as_i64().unwrap_or(0);
                    let mult_x10 = arr[8].as_i64().unwrap_or(10);
                    let step_idx = arr[9].as_i64().unwrap_or(0);
                    let mod_s = arr[10].as_str().unwrap_or("");
                    let prompt = arr[11].as_str().unwrap_or("");
                    let prev_mod_s = arr.get(12).and_then(|v| v.as_str()).unwrap_or(mod_s);
                    let cause_str = idx_to_cause(c_idx);
                    let cause_lbl = CAUSE_NAMES
                        .iter()
                        .find(|&&(k, _)| k == cause_str)
                        .map(|x| x.1)
                        .unwrap_or(cause_str);

                    let (to_acct, _) = attribute_conv_info(cid, ats, st, &spans);
                    let pre_ts = (ats - gap_sec.max(10)).max(0);
                    let (from_acct, _) = attribute_conv_info(cid, pre_ts, st, &spans);
                    let mut switch_from = Value::Null;
                    let mut switch_to = Value::Null;
                    if to_acct != UNATTRIBUTED_KEY
                        && from_acct != UNATTRIBUTED_KEY
                        && from_acct != to_acct
                    {
                        switch_from = json!(from_acct);
                        switch_to = json!(to_acct);
                        bucket_switches[bi].push((from_acct, to_acct.clone()));
                    }
                    conv_anomalies_in_bucket[bi].insert(cid.to_string());
                    bw.anomalies.push(json!({
                        "cid": cid,
                        "title": title,
                        "prompt": prompt,
                        "cause": cause_str,
                        "label": cause_lbl,
                        "waste_tokens": w_in,
                        "waste_usd": (w_usd_m as f64) / 1e6,
                        "ts_ms": ats * 1000,
                        "prev_ctx": prev_ctx,
                        "in_t": s_in,
                        "ca_t": s_ca,
                        "dt_sec": gap_sec,
                        "gap_sec": gap_sec,
                        "mult": (mult_x10 as f64) / 10.0,
                        "mult_x10": mult_x10,
                        "step_idx": step_idx,
                        "model": mod_s,
                        "prev_model": prev_mod_s,
                        "account_key": to_acct,
                        "switch_from": switch_from,
                        "switch_to": switch_to,
                    }));
                }
            }
        }
    };

    if let Some(mb) = minute_bins_override {
        for b in mb {
            let arr = [b.0, b.1, b.2, 0, b.4, b.5, b.2, 0, b.5, 0, 0, 0, 0, 10];
            // Fallback tuple: (bin_ep, calls, in_t, out_t, ...? wait test_timeline passes (bin_ep, calls, inp, ca, out, usd_m))
            let arr_full = [b.0, b.1, b.2, b.3, b.4, b.5, b.2, b.3, b.5, 0, 0, 0, 0, 10];
            let _ = arr;
            add_bin("__mock__", "Mock", &arr_full, &[]);
        }
    } else if let Some(diag) = diag_override {
        if let Some(convs) = diag.get("conversations").and_then(|v| v.as_object()) {
            let empty_anoms: Vec<Value> = Vec::new();
            let mut matching_anoms: Vec<&Value> = Vec::new();
            for (cid, crec) in convs {
                // Fast time-window culling: skip entire conversations outside [win_start, win_end)
                if let Some(last_ts) = crec.get("last_ts").and_then(|v| v.as_i64()) {
                    if last_ts > 0 && last_ts + 60 < win_start {
                        continue;
                    }
                }
                if let Some(first_ts) = crec.get("first_ts").and_then(|v| v.as_i64()) {
                    if first_ts >= win_end {
                        continue;
                    }
                }
                let title = crec
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or(cid.as_str());
                let anoms = crec
                    .get("anomalies")
                    .and_then(|v| v.as_array())
                    .unwrap_or(&empty_anoms);
                if let Some(bins_arr) = crec.get("bins").and_then(|v| v.as_array()) {
                    for b in bins_arr {
                        if let Some(nums) = b.as_array() {
                            let Some(bin_ep) = nums.first().and_then(|x| x.as_i64()) else {
                                continue;
                            };
                            if bin_ep < win_start || bin_ep >= win_end {
                                continue;
                            }
                            let mut parsed = [0i64; 14];
                            let mut plen = 0usize;
                            for x in nums.iter().take(14) {
                                if let Some(v) = x.as_i64() {
                                    parsed[plen] = v;
                                    plen += 1;
                                }
                            }
                            if plen >= 6 {
                                matching_anoms.clear();
                                if !anoms.is_empty() {
                                    for a in anoms {
                                        if let Some(ts) = a
                                            .as_array()
                                            .and_then(|arr| arr.first())
                                            .and_then(|v| v.as_i64())
                                        {
                                            if ts >= bin_ep && ts < bin_ep + 60 {
                                                matching_anoms.push(a);
                                            }
                                        }
                                    }
                                }
                                add_bin(cid, title, &parsed[..plen], &matching_anoms);
                            }
                        }
                    }
                }
            }
        }
    }

    // Build series values and theo curves
    let theo_direction = if metric == "tokens" && token_unit == "total" {
        "capacity"
    } else {
        "cost"
    };

    let mut actual_vals = Vec::with_capacity(n_buckets);
    let mut theo_vals = Vec::with_capacity(n_buckets);
    let mut rate_raw = Vec::with_capacity(n_buckets);
    let mut theo_rate_raw = Vec::with_capacity(n_buckets);

    let mut eff_secs = Vec::with_capacity(n_buckets);
    for (i, bw) in buckets.iter().enumerate() {
        let full_s = (bw.end_s - bw.start_s).max(1) as f64;
        let eff_s = if now_s > bw.start_s && now_s < bw.end_s {
            ((now_s - bw.start_s) as f64).clamp(60.0_f64.min(full_s), full_s)
        } else {
            full_s
        };
        eff_secs.push(eff_s);
        let dur_h = eff_s / 3600.0;
        let qa = bw.in_t as f64 + 0.1 * (bw.ca_t as f64) + 8.0 * (bw.out_t as f64);
        let qt = bw.theo_in as f64 + 0.1 * (bw.theo_ca as f64) + 8.0 * (bw.out_t as f64);
        let (act, theo) = if metric == "quota" {
            let act_q = bw.quota_spent;
            let theo_q = if qa > 0.0 && qt > 0.0 && qt < qa {
                act_q * (qt / qa)
            } else {
                act_q
            };
            (act_q, theo_q)
        } else {
            match token_unit {
                "fresh" => (
                    (bw.in_t + bw.out_t) as f64,
                    (bw.theo_in + bw.out_t) as f64,
                ),
                "usd" => (bw.act_usd_m as f64 / 1e6, bw.theo_usd_m as f64 / 1e6),
                _ => {
                    let act_t = (bw.in_t + bw.ca_t + bw.out_t) as f64;
                    let should_t = if qt > 0.0 && qa > qt {
                        (act_t * (qa / qt)).round()
                    } else {
                        act_t
                    };
                    (act_t, should_t)
                }
            }
        };
        let _ = i;
        actual_vals.push(act);
        theo_vals.push(theo);
        rate_raw.push(act / dur_h);
        theo_rate_raw.push(theo / dur_h);
    }

    let rate_smoothed = smooth_series(&rate_raw);
    let theo_rate_smoothed = smooth_series(&theo_rate_raw);

    let mut cum_act = 0.0f64;
    let mut cum_theo = 0.0f64;
    let mut total_in = 0i64;
    let mut total_ca = 0i64;
    let mut total_out = 0i64;
    let mut total_theo_in = 0i64;
    let mut total_act_usd_m = 0i64;
    let mut total_waste_in = 0i64;
    let mut total_waste_usd_m = 0i64;
    let mut total_calls = 0i64;
    let mut total_miss = 0i64;
    let mut active_buckets = 0i64;
    let mut active_sec_sum = 0.0f64;
    let mut peak_rate = 0.0f64;
    let mut latest_active_rate = 0.0f64;
    let mut global_causes: HashMap<String, (i64, i64, i64)> = HashMap::new();
    let mut handoffs = 0i64;
    let mut prev_dom_real = String::new();

    let mut out_buckets = Vec::with_capacity(n_buckets);
    for (i, bw) in buckets.iter().enumerate() {
        let act = actual_vals[i];
        let theo = theo_vals[i];
        cum_act += act;
        cum_theo += theo;
        total_in += bw.in_t;
        total_ca += bw.ca_t;
        total_out += bw.out_t;
        total_theo_in += bw.theo_in;
        total_act_usd_m += bw.act_usd_m;
        total_waste_in += bw.waste_in;
        total_waste_usd_m += bw.waste_usd_m;
        total_calls += bw.calls;
        total_miss += bw.miss_events;
        if act > 0.0 || bw.calls > 0 {
            active_buckets += 1;
            active_sec_sum += eff_secs[i];
            if act > 0.0 {
                latest_active_rate = rate_raw[i];
            }
        }
        peak_rate = peak_rate.max(rate_raw[i]);

        let waste_val = if theo_direction == "capacity" {
            (theo - act).max(0.0)
        } else {
            (act - theo).max(0.0)
        };

        let dom_key = bw
            .by_acct_val
            .iter()
            .filter(|(_, v)| **v > 0.0)
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(Ordering::Equal))
            .map(|(k, _)| k.clone())
            .unwrap_or_default();
        if !dom_key.is_empty() && dom_key != UNATTRIBUTED_KEY {
            if !prev_dom_real.is_empty() && prev_dom_real != dom_key {
                handoffs += 1;
            }
            prev_dom_real = dom_key.clone();
        }

        let tot_bw_waste_in: i64 = bw.causes.values().map(|c| c.1).sum();
        let mut b_causes: Vec<Value> = bw
            .causes
            .iter()
            .map(|(c, &(ev, wi, wu))| {
                let g = global_causes.entry(c.clone()).or_insert((0, 0, 0));
                g.0 += ev;
                g.1 += wi;
                g.2 += wu;
                let pct = if tot_bw_waste_in > 0 {
                    (wi as f64 / tot_bw_waste_in as f64) * 100.0
                } else {
                    0.0
                };
                json!({
                    "cause": c,
                    "waste_tokens": wi,
                    "waste_usd": wu as f64 / 1e6,
                    "events": ev,
                    "pct": (pct * 10.0).round() / 10.0,
                })
            })
            .collect();
        b_causes.sort_by(|a, b| {
            b["waste_tokens"]
                .as_i64()
                .unwrap_or(0)
                .cmp(&a["waste_tokens"].as_i64().unwrap_or(0))
        });
        let top_cause = b_causes
            .first()
            .and_then(|c| c["cause"].as_str())
            .unwrap_or("")
            .to_string();

        let mut diag_notes = Vec::new();
        if !bucket_switches[i].is_empty() {
            diag_notes.push("触发原因：本时段发生切换账号（跨账号 KV Cache 不互通）".to_string());
        } else {
            let distinct_convs = conv_anomalies_in_bucket[i].len();
            if distinct_convs >= 2 {
                diag_notes.push(format!("同窗 {distinct_convs} 个对话触发缓存重算"));
            }
        }

        let mut sorted_anoms = bw.anomalies.clone();
        sorted_anoms.sort_by(|a, b| {
            b["waste_tokens"]
                .as_i64()
                .unwrap_or(0)
                .cmp(&a["waste_tokens"].as_i64().unwrap_or(0))
                .then_with(|| {
                    b["ts_ms"]
                        .as_i64()
                        .unwrap_or(0)
                        .cmp(&a["ts_ms"].as_i64().unwrap_or(0))
                })
        });
        let anom_total_cnt = sorted_anoms.len();
        sorted_anoms.truncate(8);

        let mut by_acct_json = Map::new();
        for (k, v) in &bw.by_acct_val {
            if *v > 0.0 {
                by_acct_json.insert(
                    k.clone(),
                    if metric == "tokens" && token_unit != "usd" {
                        json!(v.round() as i64)
                    } else {
                        json!((*v * 1000.0).round() / 1000.0)
                    },
                );
            }
        }

        let round_val = |v: f64| -> Value {
            if metric == "tokens" && token_unit != "usd" {
                json!(v.round() as i64)
            } else {
                json!((v * 1000.0).round() / 1000.0)
            }
        };

        out_buckets.push(json!({
            "start_ms": bw.start_s * 1000,
            "end_ms": bw.end_s * 1000,
            "total": round_val(act),
            "cum": round_val(cum_act),
            "theo_total": round_val(theo),
            "theo_cum": round_val(cum_theo),
            "waste": round_val(waste_val),
            "waste_tokens": bw.waste_in,
            "waste_usd": (bw.waste_usd_m as f64 / 1e6 * 1000.0).round() / 1000.0,
            "rate_per_hour": (rate_raw[i] * 100.0).round() / 100.0,
            "rate_smooth": (rate_smoothed[i] * 100.0).round() / 100.0,
            "theo_rate_per_hour": (theo_rate_raw[i] * 100.0).round() / 100.0,
            "theo_rate_smooth": (theo_rate_smoothed[i] * 100.0).round() / 100.0,
            "calls": bw.calls,
            "input": bw.in_t,
            "cache": bw.ca_t,
            "output": bw.out_t,
            "usd": (bw.act_usd_m as f64 / 1e6 * 1000.0).round() / 1000.0,
            "dominant_key": dom_key,
            "by_account": Value::Object(by_acct_json),
            "top_cause": top_cause,
            "causes": b_causes,
            "diag_notes": diag_notes,
            "anomalies": sorted_anoms,
            "anomaly_total_count": anom_total_cnt,
            "miss_events": bw.miss_events,
            "max_mult_x10": bw.max_mult_x10,
        }));
    }

    // Account shares
    let tot_share_val: f64 = if metric == "quota" {
        quota_spent_by_acct.values().sum()
    } else {
        share_by_acct.values().map(|s| s.val).sum()
    };
    let mut attr_val = 0.0f64;
    let mut account_shares: Vec<Value> = Vec::new();
    let mut covered_q_pct = 0.0f64;
    let mut cov_fresh_sum = 0i64;
    let mut cov_total_sum = 0i64;
    let mut cov_usd_m_sum = 0i64;
    let mut cov_calls_sum = 0i64;
    let mut cov_theo_in_sum = 0i64;
    let mut cov_theo_ca_sum = 0i64;
    let _ = &mut cov_theo_in_sum;
    let _ = &mut cov_theo_ca_sum;

    let mut share_keys: HashSet<String> = share_by_acct.keys().cloned().collect();
    for k in quota_spent_by_acct.keys() {
        share_keys.insert(k.clone());
    }
    for key in share_keys {
        let sa = share_by_acct.get(&key);
        let q_pct = quota_spent_by_acct.get(&key).copied().unwrap_or(0.0);
        let val = if metric == "quota" {
            q_pct
        } else {
            sa.map(|s| s.val).unwrap_or(0.0)
        };
        if val <= 0.0 && q_pct <= 0.0 {
            continue;
        }
        let is_unattr = key == UNATTRIBUTED_KEY;
        if !is_unattr {
            attr_val += val;
            if let Some(&(_, _, h_q)) = hist_cov_by_acct.get(&key) {
                if h_q > 0.0 {
                    covered_q_pct += h_q;
                    if let Some(s) = sa {
                        cov_fresh_sum += s.cov_fresh;
                        cov_total_sum += s.cov_total;
                        cov_usd_m_sum += s.cov_usd_m;
                        cov_calls_sum += s.cov_calls;
                    }
                }
            }
        }
        let acct_obj = raw_accts.get(&key);
        let dname = if is_unattr {
            "未归属历史".to_string()
        } else if let Some(a) = acct_obj {
            display_name_for(a, &key)
        } else {
            key.split('@').next().unwrap_or(&key).to_string()
        };
        let fam_cnt = acct_obj
            .and_then(|a| a.get("families"))
            .and_then(|v| v.as_object())
            .map(|f| f.len())
            .unwrap_or(0);
        let in_t = sa.map(|s| s.in_t).unwrap_or(0);
        let ca_t = sa.map(|s| s.ca_t).unwrap_or(0);
        let out_t = sa.map(|s| s.out_t).unwrap_or(0);
        let calls = sa.map(|s| s.calls).unwrap_or(0);
        let act_usd = sa.map(|s| s.act_usd_m as f64 / 1e6).unwrap_or(0.0);
        let tot_toks = in_t + ca_t + out_t;
        let cache_hit_pct = if in_t + ca_t > 0 {
            (ca_t as f64 / (in_t + ca_t) as f64) * 100.0
        } else {
            0.0
        };
        let pct = if tot_share_val > 0.0 {
            (val / tot_share_val * 1000.0).round() / 10.0
        } else {
            0.0
        };
        account_shares.push(json!({
            "key": key,
            "email": if is_unattr { "" } else { key.as_str() },
            "display_name": dname,
            "color_idx": if is_unattr { -1 } else { color_map.get(&key).copied().unwrap_or(0) as i64 },
            "is_unattributed": is_unattr,
            "value": if metric == "tokens" && token_unit != "usd" { json!(val.round() as i64) } else { json!((val * 100.0).round() / 100.0) },
            "pct": pct,
            "calls": calls,
            "fresh_tokens": in_t + out_t,
            "total_tokens": tot_toks,
            "usd": (act_usd * 1000.0).round() / 1000.0,
            "cache_hit_pct": (cache_hit_pct * 10.0).round() / 10.0,
            "quota_spent_5h_pct": (q_pct * 10.0).round() / 10.0,
            "family_count": fam_cnt,
        }));
    }
    account_shares.sort_by(|a, b| {
        b["pct"]
            .as_f64()
            .unwrap_or(0.0)
            .partial_cmp(&a["pct"].as_f64().unwrap_or(0.0))
            .unwrap_or(Ordering::Equal)
    });

    let accounts_meta: Vec<Value> = acct_order
        .iter()
        .map(|(_, em)| {
            let a = &raw_accts[em];
            json!({
                "key": em,
                "email": em,
                "display_name": display_name_for(a, em),
                "color_idx": color_map.get(em).copied().unwrap_or(0),
            })
        })
        .collect();

    let total_waste_val = if theo_direction == "capacity" {
        (cum_theo - cum_act).max(0.0)
    } else {
        (cum_act - cum_theo).max(0.0)
    };
    let (realization_pct, waste_pct) = if cum_theo > 1e-9 && theo_direction == "capacity" {
        let real = (cum_act / cum_theo * 100.0).clamp(0.0, 100.0);
        (
            (real * 10.0).round() / 10.0,
            ((100.0 - real) * 10.0).round() / 10.0,
        )
    } else if cum_act > 1e-9 {
        let wp = (total_waste_val / cum_act * 100.0).clamp(0.0, 100.0);
        (
            ((100.0 - wp) * 10.0).round() / 10.0,
            (wp * 10.0).round() / 10.0,
        )
    } else {
        (100.0, 0.0)
    };

    let active_dur_sec = if active_sec_sum > 0.0 {
        active_sec_sum.round() as i64
    } else {
        active_buckets * bucket_sec
    };
    let active_hours = (active_dur_sec.max(60) as f64) / 3600.0;
    let avg_rate = if cum_act > 0.0 { cum_act / active_hours } else { 0.0 };
    let theo_avg_rate = if cum_theo > 0.0 { cum_theo / active_hours } else { 0.0 };
    let latest_rate = latest_active_rate;
    let cache_hit_pct = if total_in + total_ca > 0 {
        (total_ca as f64 / (total_in + total_ca) as f64) * 100.0
    } else {
        0.0
    };
    let theo_cache_hit_pct = if total_in + total_ca > 0 {
        ((total_ca + total_waste_in) as f64 / (total_in + total_ca) as f64) * 100.0
    } else {
        0.0
    };
    let tot_tokens_all = total_in + total_ca + total_out;
    let (fleet_tot_val, fleet_attr_val): (f64, f64) = if metric == "quota" {
        let s: f64 = fleet_quota_by_acct.values().sum();
        (s, s)
    } else {
        let mut tot_f = 0.0f64;
        let mut att_f = 0.0f64;
        for (k, &v) in &fleet_token_by_acct {
            tot_f += v;
            if k != UNATTRIBUTED_KEY {
                att_f += v;
            }
        }
        (tot_f, att_f)
    };
    let attributed_pct = if fleet_tot_val > 0.0 {
        (fleet_attr_val / fleet_tot_val * 100.0).clamp(0.0, 100.0)
    } else if tot_share_val > 0.0 {
        (attr_val / tot_share_val * 100.0).clamp(0.0, 100.0)
    } else {
        100.0
    };
    let scope_share_pct = if scope == "all" {
        100.0
    } else if fleet_tot_val > 0.0 {
        (cum_act / fleet_tot_val * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };

    let q_spent_all: f64 = quota_spent_by_acct.values().sum();
    let cov_frac = covered_q_pct / 100.0;
    let (toks_cycle, tot_toks_cycle, theo_toks_cycle, usd_cycle, calls_cycle) = if cov_frac >= 0.01 {
        let ratio = if cum_act > 0.0 { cum_theo / cum_act } else { 1.0 };
        let cov_tot = cov_total_sum as f64;
        (
            (cov_fresh_sum as f64 / cov_frac).round(),
            (cov_tot / cov_frac).round(),
            ((cov_tot * ratio) / cov_frac).round(),
            ((cov_usd_m_sum as f64 / 1e6) / cov_frac * 100.0).round() / 100.0,
            (cov_calls_sum as f64 / cov_frac * 10.0).round() / 10.0,
        )
    } else {
        (0.0, 0.0, 0.0, 0.0, 0.0)
    };

    let scope_family_count = if scope != "all" {
        raw_accts
            .get(scope)
            .and_then(|a| a.get("families"))
            .and_then(|v| v.as_object())
            .map(|f| f.len())
            .unwrap_or(0)
    } else {
        raw_accts
            .values()
            .filter_map(|a| a.get("families").and_then(|v| v.as_object()).map(|f| f.len()))
            .max()
            .unwrap_or(0)
    };

    let tot_global_w: i64 = global_causes.values().map(|c| c.1).sum();
    let mut causes_list: Vec<Value> = global_causes
        .into_iter()
        .map(|(c, (ev, wi, wu))| {
            let pct = if tot_global_w > 0 {
                (wi as f64 / tot_global_w as f64) * 100.0
            } else {
                0.0
            };
            json!({
                "cause": c,
                "label": CAUSE_NAMES.iter().find(|&&(k, _)| k == c).map(|x| x.1).unwrap_or(c.as_str()),
                "waste_tokens": wi,
                "waste_usd": (wu as f64 / 1e6 * 1000.0).round() / 1000.0,
                "events": ev,
                "pct": (pct * 10.0).round() / 10.0,
            })
        })
        .collect();
    causes_list.sort_by(|a, b| {
        b["waste_tokens"]
            .as_i64()
            .unwrap_or(0)
            .cmp(&a["waste_tokens"].as_i64().unwrap_or(0))
    });

    let round_sum = |v: f64| -> Value {
        if metric == "tokens" && token_unit != "usd" {
            json!(v.round() as i64)
        } else {
            json!((v * 100.0).round() / 100.0)
        }
    };

    let token_totals_json = json!({
        "input": total_in,
        "theo_input": total_theo_in,
        "cache": total_ca,
        "output": total_out,
        "fresh": total_in + total_out,
        "total": tot_tokens_all,
        "usd": (total_act_usd_m as f64 / 1e6 * 1000.0).round() / 1000.0,
        "waste_tokens": total_waste_in,
        "waste_usd": (total_waste_usd_m as f64 / 1e6 * 1000.0).round() / 1000.0,
        "calls": total_calls,
    });
    let summary_json = json!({
        "theo_direction": theo_direction,
        "total_spend": round_sum(cum_act),
        "theo_total": round_sum(cum_theo),
        "waste_total": round_sum(total_waste_val),
        "waste_pct": waste_pct,
        "realization_pct": realization_pct,
        "avg_rate_per_hour": (avg_rate * 100.0).round() / 100.0,
        "theo_avg_rate_per_hour": (theo_avg_rate * 100.0).round() / 100.0,
        "peak_rate_per_hour": (peak_rate * 100.0).round() / 100.0,
        "latest_rate_per_hour": (latest_rate * 100.0).round() / 100.0,
        "active_duration_sec": active_dur_sec,
        "active_buckets": active_buckets,
        "attributed_pct": (attributed_pct * 10.0).round() / 10.0,
        "scope_share_pct": (scope_share_pct * 10.0).round() / 10.0,
        "scope_family_count": scope_family_count,
        "account_handoffs": handoffs,
        "miss_events": total_miss,
        "cache_hit_pct": (cache_hit_pct * 10.0).round() / 10.0,
        "theo_cache_hit_pct": (theo_cache_hit_pct * 10.0).round() / 10.0,
        "avg_tokens_per_call": if total_calls > 0 { tot_tokens_all / total_calls } else { 0 },
        "covered_quota_5h_pct": (covered_q_pct * 10.0).round() / 10.0,
        "quota_spent_5h_pct": (q_spent_all * 10.0).round() / 10.0,
        "tokens_per_full_cycle": toks_cycle,
        "total_tokens_per_full_cycle": tot_toks_cycle,
        "theo_tokens_per_full_cycle": theo_toks_cycle,
        "usd_per_full_cycle": usd_cycle,
        "calls_per_full_cycle": calls_cycle,
        "causes_list": causes_list,
        "token_totals": token_totals_json,
    });

    json!({
        "scope": scope,
        "metric": metric,
        "token_unit": token_unit,
        "range_key": range_key,
        "granularity": granularity,
        "bucket_sec": bucket_sec,
        "accounts_meta": accounts_meta,
        "account_shares": account_shares,
        "quota_waterlines": Value::Object(quota_waterlines),
        "buckets": out_buckets,
        "summary": summary_json,
    })
}

pub fn build_account_daily_matrix(
    st: &Value,
    days: i64,
    scope: &str,
    now_override: Option<f64>,
) -> Value {
    let now = now_override.unwrap_or_else(now_epoch);
    let now_s = now.round() as i64;
    let clamped_days = days.clamp(1, 60);
    let (_, day_ranges) = day_bucket_bounds(clamped_days * 86400, now_s);
    let min_ts = day_ranges.first().map(|x| x.0).unwrap_or(now_s - clamped_days * 86400);

    let diag = load_token_diagnostics(st);
    let spans = build_account_spans(st);
    let empty_accts = Map::new();
    let raw_accts = st
        .get("accounts")
        .and_then(|v| v.as_object())
        .unwrap_or(&empty_accts);

    #[derive(Clone, Default)]
    struct DayAcc {
        calls: i64,
        in_t: i64,
        ca_t: i64,
        out_t: i64,
        theo_in: i64,
        theo_ca: i64,
        waste_in: i64,
        act_usd_m: i64,
        waste_usd_m: i64,
    }
    let mut by_acct_day: HashMap<String, BTreeMap<String, DayAcc>> = HashMap::new();
    let mut by_acct_tot: HashMap<String, DayAcc> = HashMap::new();
    let mut unattributed: HashMap<String, Value> = HashMap::new();

    if let Some(convs) = diag.get("conversations").and_then(|v| v.as_object()) {
        for (cid, crec) in convs {
            let title = crec
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or(cid.as_str());
            let Some(bins) = crec.get("bins").and_then(|v| v.as_array()) else {
                continue;
            };
            let mut cid_last_ts = 0i64;
            let mut cid_calls = 0i64;
            let mut cid_fresh = 0i64;
            let mut cid_total = 0i64;
            let mut cid_usd_m = 0i64;
            let mut has_unattr = false;

            for b in bins {
                let Some(arr) = b.as_array() else {
                    continue;
                };
                if arr.len() < 6 {
                    continue;
                }
                let ep = arr[0].as_i64().unwrap_or(0);
                if ep < min_ts {
                    continue;
                }
                let (acct_key, _) = attribute_conv_info(cid, ep, st, &spans);
                if scope != "all" && scope != acct_key {
                    continue;
                }
                let calls = arr[1].as_i64().unwrap_or(0);
                let in_t = arr[2].as_i64().unwrap_or(0);
                let ca_t = arr[3].as_i64().unwrap_or(0);
                let out_t = arr[4].as_i64().unwrap_or(0);
                let act_usd_m = arr[5].as_i64().unwrap_or(0);
                let theo_in = arr.get(6).and_then(|v| v.as_i64()).unwrap_or(in_t);
                let theo_ca = arr.get(7).and_then(|v| v.as_i64()).unwrap_or(ca_t);
                let waste_in = arr.get(9).and_then(|v| v.as_i64()).unwrap_or(0);
                let waste_usd_m = arr.get(10).and_then(|v| v.as_i64()).unwrap_or(0);

                let day_str = Local
                    .timestamp_opt(ep, 0)
                    .single()
                    .map(|dt| dt.format("%Y-%m-%d").to_string())
                    .unwrap_or_else(|| "1970-01-01".into());

                for acc in [
                    by_acct_day
                        .entry(acct_key.clone())
                        .or_default()
                        .entry(day_str)
                        .or_default(),
                    by_acct_tot.entry(acct_key.clone()).or_default(),
                ] {
                    acc.calls += calls;
                    acc.in_t += in_t;
                    acc.ca_t += ca_t;
                    acc.out_t += out_t;
                    acc.theo_in += theo_in;
                    acc.theo_ca += theo_ca;
                    acc.waste_in += waste_in;
                    acc.act_usd_m += act_usd_m;
                    acc.waste_usd_m += waste_usd_m;
                }

                if acct_key == UNATTRIBUTED_KEY {
                    has_unattr = true;
                    cid_last_ts = cid_last_ts.max(ep);
                    cid_calls += calls;
                    cid_fresh += in_t + out_t;
                    cid_total += in_t + ca_t + out_t;
                    cid_usd_m += act_usd_m;
                }
            }

            if has_unattr {
                unattributed.insert(
                    cid.clone(),
                    json!({
                        "cid": cid,
                        "title": title,
                        "calls": cid_calls,
                        "fresh": cid_fresh,
                        "total": cid_total,
                        "usd": (cid_usd_m as f64 / 1e6 * 1000.0).round() / 1000.0,
                        "last_ts_ms": cid_last_ts * 1000,
                    }),
                );
            }
        }
    }

    let finish_tot = |acc: &DayAcc| -> Value {
        let total = acc.in_t + acc.ca_t + acc.out_t;
        let qa = acc.in_t as f64 + 0.1 * (acc.ca_t as f64) + 8.0 * (acc.out_t as f64);
        let qt = acc.theo_in as f64 + 0.1 * (acc.theo_ca as f64) + 8.0 * (acc.out_t as f64);
        let should_total = if qt > 0.0 && qa > qt {
            (total as f64 * (qa / qt)).round() as i64
        } else {
            total
        };
        let real_pct = if should_total > 0 {
            ((total as f64 / should_total as f64) * 1000.0).round() / 10.0
        } else {
            100.0
        };
        json!({
            "calls": acc.calls,
            "fresh": acc.in_t + acc.out_t,
            "input": acc.in_t,
            "cache": acc.ca_t,
            "output": acc.out_t,
            "total": total,
            "should_total": should_total,
            "theo_input": acc.theo_in,
            "waste_tokens": acc.waste_in,
            "usd": (acc.act_usd_m as f64 / 1e6 * 1000.0).round() / 1000.0,
            "waste_usd": (acc.waste_usd_m as f64 / 1e6 * 1000.0).round() / 1000.0,
            "realization_pct": real_pct,
        })
    };

    let mut keys: Vec<String> = raw_accts.keys().cloned().collect();
    if by_acct_tot.contains_key(UNATTRIBUTED_KEY) {
        keys.push(UNATTRIBUTED_KEY.to_string());
    }
    let mut rows = Vec::new();
    for key in keys {
        if scope != "all" && scope != key {
            continue;
        }
        let tot = by_acct_tot.get(&key).cloned().unwrap_or_default();
        let days_map = by_acct_day.get(&key);
        let mut day_rows = Vec::new();
        if let Some(dm) = days_map {
            for (dstr, acc) in dm.iter().rev() {
                let mut v = finish_tot(acc);
                v["date"] = json!(dstr);
                day_rows.push(v);
            }
        }
        let dname = if key == UNATTRIBUTED_KEY {
            "未归属历史".into()
        } else if let Some(a) = raw_accts.get(&key) {
            display_name_for(a, &key)
        } else {
            key.clone()
        };
        rows.push(json!({
            "key": key,
            "email": if key == UNATTRIBUTED_KEY { "" } else { key.as_str() },
            "display_name": dname,
            "totals": finish_tot(&tot),
            "days": day_rows,
        }));
    }

    let mut unattr_list: Vec<Value> = unattributed.into_values().collect();
    unattr_list.sort_by(|a, b| {
        b["last_ts_ms"]
            .as_i64()
            .unwrap_or(0)
            .cmp(&a["last_ts_ms"].as_i64().unwrap_or(0))
    });

    json!({
        "days": clamped_days,
        "scope": scope,
        "accounts": rows,
        "unattributed_cids": unattr_list,
    })
}

pub fn build_gap_leaderboard(
    st: &Value,
    scope: &str,
    range_key: &str,
    cause_filter: &str,
    limit: usize,
    now_override: Option<f64>,
) -> Value {
    let now = now_override.unwrap_or_else(now_epoch);
    let now_s = now.round() as i64;
    let (rk, range_sec, _) = timeline_range_spec(range_key);
    let min_ts = now_s - range_sec;
    let diag = load_token_diagnostics(st);
    let spans = build_account_spans(st);
    let empty_accts = Map::new();
    let raw_accts = st
        .get("accounts")
        .and_then(|v| v.as_object())
        .unwrap_or(&empty_accts);

    let mut total_tokens = 0i64;
    let mut total_should = 0i64;
    let mut total_waste_tok = 0i64;
    let mut total_waste_usd_m = 0i64;
    let mut cause_acc: HashMap<String, (i64, i64, i64)> = HashMap::new();
    let mut rows: Vec<Value> = Vec::new();

    if let Some(convs) = diag.get("conversations").and_then(|v| v.as_object()) {
        for (cid, crec) in convs {
            let Some(bins) = crec.get("bins").and_then(|v| v.as_array()) else {
                continue;
            };
            let mut calls = 0i64;
            let mut in_t = 0i64;
            let mut ca_t = 0i64;
            let mut out_t = 0i64;
            let mut theo_in = 0i64;
            let mut theo_ca = 0i64;
            let mut waste_in = 0i64;
            let mut waste_usd_m = 0i64;
            let mut miss_ev = 0i64;
            let mut last_ts = 0i64;
            let mut local_causes: HashMap<String, i64> = HashMap::new();

            for b in bins {
                let Some(arr) = b.as_array() else {
                    continue;
                };
                if arr.len() < 6 {
                    continue;
                }
                let ep = arr[0].as_i64().unwrap_or(0);
                if ep < min_ts {
                    continue;
                }
                calls += arr[1].as_i64().unwrap_or(0);
                let bi = arr[2].as_i64().unwrap_or(0);
                let bc = arr[3].as_i64().unwrap_or(0);
                let bo = arr[4].as_i64().unwrap_or(0);
                in_t += bi;
                ca_t += bc;
                out_t += bo;
                theo_in += arr.get(6).and_then(|v| v.as_i64()).unwrap_or(bi);
                theo_ca += arr.get(7).and_then(|v| v.as_i64()).unwrap_or(bc);
                let wi = arr.get(9).and_then(|v| v.as_i64()).unwrap_or(0);
                let wu = arr.get(10).and_then(|v| v.as_i64()).unwrap_or(0);
                let mv = arr.get(11).and_then(|v| v.as_i64()).unwrap_or(0);
                let tc = arr.get(12).and_then(|v| v.as_i64()).unwrap_or(0);
                waste_in += wi;
                waste_usd_m += wu;
                miss_ev += mv;
                last_ts = last_ts.max(ep);
                if wi > 0 && tc >= 1 {
                    let cn = idx_to_cause(tc).to_string();
                    *local_causes.entry(cn.clone()).or_insert(0) += wi;
                    let gc = cause_acc.entry(cn).or_insert((0, 0, 0));
                    gc.0 += mv;
                    gc.1 += wi;
                    gc.2 += wu;
                }
            }
            if calls == 0 || last_ts == 0 {
                continue;
            }
            let (acct_key, _) = attribute_conv_info(cid, last_ts, st, &spans);
            if scope != "all" && scope != acct_key {
                continue;
            }
            let primary_cause = local_causes
                .into_iter()
                .max_by_key(|x| x.1)
                .map(|x| x.0)
                .unwrap_or_default();
            if cause_filter != "all" && !cause_filter.is_empty() && primary_cause != cause_filter {
                continue;
            }

            let tot = in_t + ca_t + out_t;
            let qa = in_t as f64 + 0.1 * ca_t as f64 + 8.0 * out_t as f64;
            let qt = theo_in as f64 + 0.1 * theo_ca as f64 + 8.0 * out_t as f64;
            let should_tot = if qt > 0.0 && qa > qt {
                (tot as f64 * (qa / qt)).round() as i64
            } else {
                tot
            };
            let lost = (should_tot - tot).max(0);
            total_tokens += tot;
            total_should += should_tot;
            total_waste_tok += waste_in;
            total_waste_usd_m += waste_usd_m;

            let title = crec
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or(cid.as_str());
            let dname = if acct_key == UNATTRIBUTED_KEY {
                "未归属".into()
            } else if let Some(a) = raw_accts.get(&acct_key) {
                display_name_for(a, &acct_key)
            } else {
                acct_key.clone()
            };
            rows.push(json!({
                "cid": cid,
                "title": title,
                "account_key": acct_key,
                "display_name": dname,
                "calls": calls,
                "input": in_t,
                "cache": ca_t,
                "output": out_t,
                "fresh": in_t + out_t,
                "total": tot,
                "should_total": should_tot,
                "lost_tokens": lost,
                "waste_tokens": waste_in,
                "waste_usd": (waste_usd_m as f64 / 1e6 * 1000.0).round() / 1000.0,
                "primary_cause": primary_cause,
                "miss_events": miss_ev,
                "last_ts_ms": last_ts * 1000,
            }));
        }
    }

    rows.sort_by(|a, b| {
        b["lost_tokens"]
            .as_i64()
            .unwrap_or(0)
            .cmp(&a["lost_tokens"].as_i64().unwrap_or(0))
            .then_with(|| {
                b["waste_tokens"]
                    .as_i64()
                    .unwrap_or(0)
                    .cmp(&a["waste_tokens"].as_i64().unwrap_or(0))
            })
    });
    rows.truncate(limit.clamp(1, 200));

    let mut cause_summary: Vec<Value> = cause_acc
        .into_iter()
        .map(|(c, (ev, wi, wu))| {
            json!({
                "cause": c,
                "label": CAUSE_NAMES.iter().find(|&&(k, _)| k == c).map(|x| x.1).unwrap_or(c.as_str()),
                "events": ev,
                "waste_tokens": wi,
                "waste_usd": (wu as f64 / 1e6 * 1000.0).round() / 1000.0,
            })
        })
        .collect();
    cause_summary.sort_by(|a, b| {
        b["waste_tokens"]
            .as_i64()
            .unwrap_or(0)
            .cmp(&a["waste_tokens"].as_i64().unwrap_or(0))
    });

    json!({
        "scope": scope,
        "range_key": rk,
        "cause_filter": cause_filter,
        "total_tokens": total_tokens,
        "total_should_tokens": total_should,
        "total_lost_tokens": (total_should - total_tokens).max(0),
        "total_waste_tokens": total_waste_tok,
        "total_waste_usd": (total_waste_usd_m as f64 / 1e6 * 1000.0).round() / 1000.0,
        "cause_summary": cause_summary,
        "conversations": rows,
    })
}

pub fn build_conversation_gap_detail(
    cid: &str,
    st: &Value,
    _now_override: Option<f64>,
) -> Value {
    let Some(crec) = load_conversation_detail(st, cid) else {
        return json!({"found": false, "cid": cid, "error": "Conversation not found"});
    };
    let spans = build_account_spans(st);
    let last_ts = crec.get("last_ts").and_then(|v| v.as_i64()).unwrap_or(0);
    let (acct_key, _) = attribute_conv_info(cid, last_ts, st, &spans);
    let sm = crec.get("summary").unwrap_or(&Value::Null);
    let in_t = sm.get("in").and_then(|v| v.as_i64()).unwrap_or(0);
    let ca_t = sm.get("ca").and_then(|v| v.as_i64()).unwrap_or(0);
    let out_t = sm.get("out").and_then(|v| v.as_i64()).unwrap_or(0);
    let theo_in = sm.get("theo_in").and_then(|v| v.as_i64()).unwrap_or(in_t);
    let theo_ca = sm.get("theo_ca").and_then(|v| v.as_i64()).unwrap_or(ca_t);
    let tot = in_t + ca_t + out_t;
    let qa = in_t as f64 + 0.1 * ca_t as f64 + 8.0 * out_t as f64;
    let qt = theo_in as f64 + 0.1 * theo_ca as f64 + 8.0 * out_t as f64;
    let should_tot = if qt > 0.0 && qa > qt {
        (tot as f64 * (qa / qt)).round() as i64
    } else {
        tot
    };
    let real_pct = if should_tot > 0 {
        ((tot as f64 / should_tot as f64) * 1000.0).round() / 10.0
    } else {
        100.0
    };

    let mut prompts = Vec::new();
    if let Some(tpath) = find_conversation_transcript_path(cid) {
        for (txt, ts_ms) in load_user_prompts(&tpath) {
            prompts.push(json!({
                "text": txt,
                "ts_ms": ts_ms,
            }));
        }
    }
    let mut anom_objs = Vec::new();
    if let Some(anoms) = crec.get("anomalies").and_then(|v| v.as_array()) {
        for a in anoms {
            if let Some(arr) = a.as_array() {
                if arr.len() >= 12 {
                    let ts = arr[0].as_i64().unwrap_or(0);
                    let c = idx_to_cause(arr[1].as_i64().unwrap_or(0));
                    let w_in = arr[2].as_i64().unwrap_or(0);
                    let w_usd = arr[3].as_i64().unwrap_or(0) as f64 / 1e6;
                    let txt = arr[11].as_str().unwrap_or("");
                    if prompts.is_empty() && !txt.is_empty() {
                        prompts.push(json!({
                            "text": txt,
                            "ts_ms": ts * 1000,
                            "waste_tokens": w_in,
                            "cause": c,
                        }));
                    }
                    anom_objs.push(json!({
                        "ts_ms": ts * 1000,
                        "cause": c,
                        "waste_tokens": w_in,
                        "waste_usd": (w_usd * 1000.0).round() / 1000.0,
                        "dt_sec": arr[4].as_i64().unwrap_or(0),
                        "gap_sec": arr[4].as_i64().unwrap_or(0),
                        "prev_ctx": arr[5].as_i64().unwrap_or(0),
                        "in_t": arr[6].as_i64().unwrap_or(0),
                        "ca_t": arr[7].as_i64().unwrap_or(0),
                        "mult": (arr[8].as_i64().unwrap_or(10) as f64) / 10.0,
                        "step_idx": arr[9].as_i64().unwrap_or(0),
                        "model": arr[10].as_str().unwrap_or(""),
                        "prompt": txt,
                    }));
                }
            }
        }
    }

    json!({
        "found": true,
        "cid": cid,
        "title": crec.get("title").and_then(|v| v.as_str()).unwrap_or(cid),
        "account_key": acct_key,
        "overview": {
            "calls": sm.get("calls").and_then(|v| v.as_i64()).unwrap_or(0),
            "input": in_t,
            "cache": ca_t,
            "output": out_t,
            "fresh": in_t + out_t,
            "total": tot,
            "should_total": should_tot,
            "waste_tokens": sm.get("waste_in").and_then(|v| v.as_i64()).unwrap_or(0),
            "waste_usd": sm.get("waste_usd_m").and_then(|v| v.as_i64()).unwrap_or(0) as f64 / 1e6,
            "realization_pct": real_pct,
            "miss_events": sm.get("miss_events").and_then(|v| v.as_i64()).unwrap_or(0),
            "primary_cause": sm.get("primary_cause").and_then(|v| v.as_str()).unwrap_or(""),
        },
        "prompts": prompts,
        "anomalies": anom_objs,
        "bins": crec.get("bins").cloned().unwrap_or_else(|| json!([])),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analytics::record_conv_account_span;
    use crate::constants::{DATA_DIR_ENV, TRANSCRIPT_ROOTS_ENV};
    use crate::storage::{default_state, load_state, save_state, set_conversation_account, state_lock};
    use chrono::TimeZone;
    use std::env;
    use std::fs;

    #[test]
    fn test_span_attribution_and_quota_timeline() {
        let now = 1_800_000_000.0;
        let mut st = default_state();
        st["current"] = json!("alpha@example.com");
        st["spans"] = json!([{"email": "alpha@example.com", "start": (now - 7200.0) as i64, "end": now as i64}]);
        st["accounts"]["alpha@example.com"] = json!({
            "email": "alpha@example.com",
            "first_seen": now - 10000.0,
            "families": {
                "Gemini 4 Hydrogen": {"label": "Gemini 4 Hydrogen", "fraction": 0.4, "reset": now + 12000.0, "window": "5h"}
            },
            "history": [
                {"ts": (now - 5400.0) as i64, "g": 1.0, "gr": (now + 12000.0) as i64, "gw": "5h"},
                {"ts": (now - 3600.0) as i64, "g": 0.65, "gr": (now + 12000.0) as i64, "gw": "5h"},
                {"ts": (now - 1800.0) as i64, "g": 0.40, "gr": (now + 12000.0) as i64, "gw": "5h"},
            ],
        });
        let spans = build_account_spans(&st);
        assert_eq!(attribute_timestamp((now - 3600.0) as i64, &spans), "alpha@example.com");

        let tl_q = build_usage_timeline(&st, "all", "quota", "total", "6h", "auto", Some(now));
        assert_eq!(tl_q["metric"], "quota");
        assert!((tl_q["summary"]["total_spend"].as_f64().unwrap() - 60.0).abs() < 0.1);

        let bin_ep = ((now - 3600.0) as i64 / 60) * 60;
        let tl_t = build_usage_timeline_from_sources(
            &st,
            "alpha@example.com",
            "tokens",
            "fresh",
            "24h",
            "auto",
            Some(now),
            None,
            Some(vec![(bin_ep, 2, 1000, 500, 200, 3500)]),
        );
        assert_eq!(tl_t["summary"]["total_spend"], 1200);
        assert_eq!(tl_t["summary"]["attributed_pct"], 100.0);
        assert_eq!(tl_t["bucket_sec"], 600);
        assert_eq!(tl_t["buckets"].as_array().unwrap().len(), 144);
        assert!((tl_t["summary"]["quota_spent_5h_pct"].as_f64().unwrap() - 60.0).abs() < 0.1);
        assert!((tl_t["summary"]["tokens_per_full_cycle"].as_f64().unwrap() - 2000.0).abs() < 1.0);
        assert!(tl_t["summary"]["cache_hit_pct"].as_f64().unwrap() > 0.0);
        let segs = &tl_t["quota_waterlines"]["alpha@example.com"].as_array().unwrap();
        assert_eq!(segs.len(), 1);
        assert!((segs[0][0][1].as_f64().unwrap() - 100.0).abs() < 0.1);
        assert!((segs[0].as_array().unwrap().last().unwrap()[1].as_f64().unwrap() - 40.0).abs() < 0.1);
    }

    #[test]
    fn test_gaussian_smoothing_and_later_hook_cid_precedence() {
        let series = [0.0, 0.0, 0.0, 100.0, 0.0, 120.0, 0.0, 0.0, 0.0];
        let smoothed = smooth_series(&series);
        assert_eq!(smoothed[0], 0.0);
        assert_eq!(smoothed[1], 0.0);
        assert!(smoothed[4] > 0.0);
        assert_eq!(smoothed[7], 0.0);
        assert_eq!(smoothed[8], 0.0);

        let now = 1_800_000_000.0;
        let mut st = default_state();
        let t_green_start = (now - 7200.0) as i64;
        let t_green_end = (now - 5400.0) as i64;
        let t_purple_start = (now - 1800.0) as i64;
        let t_purple_end = (now - 600.0) as i64;
        st["spans"] = json!([
            {"email": "green@example.com", "start": t_green_start, "end": t_green_end},
            {"email": "purple@example.com", "start": t_purple_start, "end": t_purple_end},
        ]);
        st["conv_accounts"] = json!({
            "cid-long": [[t_purple_start, t_purple_end, "purple@example.com"]]
        });
        let spans = build_account_spans(&st);
        let (ag, sg) = attribute_conv_info("cid-long", t_green_start + 600, &st, &spans);
        assert_eq!(ag, "green@example.com");
        assert_eq!(sg, "timestamp_span");

        let (ap, sp) = attribute_conv_info("cid-long", t_purple_start + 300, &st, &spans);
        assert_eq!(ap, "purple@example.com");
        assert_eq!(sp, "hook_cid");

        let (ao, so) = attribute_conv_info("cid-long", (now - 5.0 * 86400.0) as i64, &st, &spans);
        assert_eq!(ao, UNATTRIBUTED_KEY);
        assert_eq!(so, "unattributed");
    }

    #[test]
    fn test_dual_track_split_brain_clean_preserves_deltas() {
        let t0 = 1796507179i64;
        let old_r = 1796521407i64;
        let new_r = 1796525218i64;
        let acct = json!({
            "history": [
                {"ts": t0, "g": 0.4506, "gr": old_r, "gw": "5h"},
                {"ts": t0 + 5, "g": 1.0000, "gr": new_r - 34, "gw": "5h"},
                {"ts": t0 + 26, "g": 0.4506, "gr": old_r, "gw": "5h"},
                {"ts": t0 + 37, "g": 0.4409, "gr": old_r, "gw": "5h"},
                {"ts": t0 + 48, "g": 0.9984, "gr": new_r, "gw": "5h"},
                {"ts": t0 + 59, "g": 0.4047, "gr": old_r, "gw": "5h"},
                {"ts": t0 + 90, "g": 0.9360, "gr": new_r, "gw": "5h"},
                {"ts": t0 + 120, "g": 0.3643, "gr": old_r, "gw": "5h"},
                {"ts": t0 + 700, "g": 0.9259, "gr": new_r, "gw": "5h"},
            ]
        });
        let cleaned = clean_quota_history(acct["history"].as_array().unwrap());
        assert_eq!(cleaned.len(), 5);
        let deltas = extract_quota_deltas(&acct);
        let total_pct: f64 = deltas.iter().map(|d| d.2).sum();
        assert!((total_pct - 7.41).abs() < 0.01);
    }

    #[test]
    fn test_capacity_mode_and_full_cycle_metrics() {
        let now = 1_800_000_000.0;
        let mut st = default_state();
        st["current"] = json!("alpha@example.com");
        st["spans"] = json!([{"email": "alpha@example.com", "start": (now - 3600.0) as i64, "end": now as i64}]);
        st["accounts"]["alpha@example.com"] = json!({
            "email": "alpha@example.com",
            "first_seen": now - 7200.0,
            "families": {"Gemini 4 Hydrogen": {"label": "Gemini 4 Hydrogen", "fraction": 0.6, "reset": now + 14400.0, "window": "5h"}},
            "history": [
                {"ts": (now - 1200.0) as i64, "g": 1.0, "gr": (now + 14400.0) as i64, "gw": "5h"},
                {"ts": (now - 600.0) as i64, "g": 0.6, "gr": (now + 14400.0) as i64, "gw": "5h"},
            ]
        });
        let bin_ep = ((now - 900.0) as i64 / 60) * 60;
        let mock_diag = json!({
            "conversations": {
                "cid_cap": {
                    "title": "CapTest",
                    "bins": [[bin_ep, 4, 300_000, 650_000, 50_000, 3_000_000, 50_000, 900_000, 1_500_000, 250_000, 1_500_000, 1, 1, 60]],
                    "anomalies": []
                }
            }
        });
        let tl_cap = build_usage_timeline_from_sources(
            &st, "alpha@example.com", "tokens", "total", "1h", "auto", Some(now), Some(mock_diag.clone()), None,
        );
        let tl_q = build_usage_timeline_from_sources(
            &st, "alpha@example.com", "quota", "total", "1h", "auto", Some(now), Some(mock_diag), None,
        );
        assert_eq!(tl_cap["summary"]["theo_direction"], "capacity");
        assert_eq!(tl_cap["summary"]["total_spend"], 1_000_000);
        let expected_should = (1_000_000.0_f64 * (765_000.0 / 540_000.0)).round() as i64;
        assert!((tl_cap["summary"]["theo_total"].as_i64().unwrap() - expected_should).abs() <= 2);

        assert_eq!(tl_q["summary"]["theo_direction"], "cost");
        assert!((tl_q["summary"]["total_spend"].as_f64().unwrap() - 40.0).abs() < 0.01);
        let expected_tq = 40.0 * (540_000.0 / 765_000.0);
        assert!((tl_q["summary"]["theo_total"].as_f64().unwrap() - expected_tq).abs() < 0.05);
    }

    #[test]
    fn test_end_to_end_daily_matrix_gaps_and_switch_forensics() {
        let _lock = crate::storage::tests::ENV_LOCK.lock().unwrap();
        let now = 1_800_000_000.0;
        let iso = |t: f64| -> String {
            chrono::Utc
                .timestamp_opt(t as i64, 0)
                .single()
                .unwrap()
                .format("%Y-%m-%dT%H:%M:%SZ")
                .to_string()
        };
        let tmp = env::temp_dir().join(format!("qm_rust_tl_e2e_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let data_dir = tmp.join("data");
        let roots_dir = tmp.join("roots");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(roots_dir.join("brain").join("conv_bound").join(".system_generated").join("logs")).unwrap();
        fs::create_dir_all(roots_dir.join("brain").join("conv_legacy").join(".system_generated").join("logs")).unwrap();

        let lines1 = vec![
            json!({"type": "USER_INPUT", "created_at": iso(now - 600.0), "content": "<USER_REQUEST>Fix cache drift</USER_REQUEST>"}),
            json!({"type": "PLANNER_RESPONSE", "created_at": iso(now - 590.0), "model": "gemini-4-neon", "input_tokens": 60_000, "cache_read_tokens": 0, "output_tokens": 500}),
            json!({"type": "USER_INPUT", "created_at": iso(now - 520.0), "content": "<USER_REQUEST>Retry cold</USER_REQUEST>"}),
            json!({"type": "PLANNER_RESPONSE", "created_at": iso(now - 500.0), "model": "gemini-4-neon", "input_tokens": 61_000, "cache_read_tokens": 0, "output_tokens": 600}),
        ];
        fs::write(
            roots_dir.join("brain").join("conv_bound").join(".system_generated").join("logs").join("transcript.jsonl"),
            lines1.into_iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n"),
        ).unwrap();

        let lines2 = vec![
            json!({"type": "USER_INPUT", "created_at": iso(now - 7200.0), "content": "<USER_REQUEST>Old pre-hook conversation</USER_REQUEST>"}),
            json!({"type": "PLANNER_RESPONSE", "created_at": iso(now - 7190.0), "model": "gemini-4-neon", "input_tokens": 30_000, "cache_read_tokens": 0, "output_tokens": 300}),
        ];
        fs::write(
            roots_dir.join("brain").join("conv_legacy").join(".system_generated").join("logs").join("transcript.jsonl"),
            lines2.into_iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n"),
        ).unwrap();

        env::set_var(DATA_DIR_ENV, &data_dir);
        env::set_var(TRANSCRIPT_ROOTS_ENV, &roots_dir);

        {
            let _g = state_lock();
            let mut st = default_state();
            st["current"] = json!("alpha@example.com");
            st["accounts"] = json!({
                "alpha@example.com": {"email": "alpha@example.com", "first_seen": now - 1000.0, "families": {}, "alias": "Alpha"},
                "beta@example.com": {"email": "beta@example.com", "first_seen": now - 900.0, "families": {}, "alias": "Beta"},
            });
            record_conv_account_span(&mut st, "conv_bound", "alpha@example.com", now - 585.0);
            st["spans"] = json!([{"email": "beta@example.com", "start": (now - 700.0) as i64, "end": (now - 500.0) as i64}]);
            save_state(&st);
        }

        let mat = build_account_daily_matrix(&load_state(), 7, "all", Some(now));
        let alpha_row = mat["accounts"].as_array().unwrap().iter().find(|r| r["key"] == "alpha@example.com").unwrap();
        assert!(alpha_row["totals"]["fresh"].as_i64().unwrap() > 120_000);
        assert!(alpha_row["totals"]["should_total"].as_i64().unwrap() > alpha_row["totals"]["total"].as_i64().unwrap());
        assert_eq!(mat["unattributed_cids"][0]["cid"], "conv_legacy");

        let res = set_conversation_account(&["conv_legacy".to_string()], "beta@example.com");
        assert_eq!(res["updated"], 1);
        let mat2 = build_account_daily_matrix(&load_state(), 7, "all", Some(now));
        assert!(mat2["unattributed_cids"].as_array().unwrap().is_empty());

        let gaps = build_gap_leaderboard(&load_state(), "all", "7d", "all", 25, Some(now));
        assert_eq!(gaps["conversations"][0]["cid"], "conv_bound");
        let detail = build_conversation_gap_detail("conv_bound", &load_state(), Some(now));
        assert_eq!(detail["found"], true);
        assert_eq!(detail["account_key"], "alpha@example.com");
        assert_eq!(detail["prompts"][0]["text"], "Fix cache drift");

        // Verify scope_share_pct reflects share of fleet rather than always 100%
        let tl_alpha = build_usage_timeline(&load_state(), "alpha@example.com", "tokens", "fresh", "24h", "auto", Some(now));
        let tl_beta = build_usage_timeline(&load_state(), "beta@example.com", "tokens", "fresh", "24h", "auto", Some(now));
        let alpha_share = tl_alpha["summary"]["scope_share_pct"].as_f64().unwrap();
        let beta_share = tl_beta["summary"]["scope_share_pct"].as_f64().unwrap();
        assert!(alpha_share > 70.0 && alpha_share < 90.0);
        assert!(beta_share > 10.0 && beta_share < 30.0);
        assert!((alpha_share + beta_share - 100.0).abs() < 0.5);

        env::remove_var(DATA_DIR_ENV);
        env::remove_var(TRANSCRIPT_ROOTS_ENV);
        let _ = fs::remove_dir_all(&tmp);
    }
}
