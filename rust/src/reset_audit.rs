use crate::agy_client::probe_agy_quota;
use crate::analytics::{display_name_for, effective_pool, get_snapshot};
use crate::constants::WEEKLY_LIMIT_FRACTION;
use crate::core::apply_record;
use crate::proxy::build_external_agent;
use crate::storage::{get_data_dir, load_state, now_epoch, save_state, state_lock};
use chrono::DateTime;
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

const CACHE_TTL_SEC: f64 = 300.0;
const VARUN_STATUS_URL: &str = "https://varunreset.com/api/status";
const VARUN_RESETS_URL: &str = "https://varunreset.com/api/resets";
const VARUN_RSS_URL: &str = "https://varunreset.com/rss.xml";

pub fn reset_cache_path() -> PathBuf {
    get_data_dir().join("reset_research.json")
}

fn lead_info() -> Value {
    json!({
        "handle": "_mohansolo",
        "name": "Varun Mohan",
        "role": "Google DeepMind / Antigravity 负责人",
        "url": "https://x.com/_mohansolo",
    })
}

fn default_fetch_text(url: &str, timeout_sec: f64) -> Result<String, String> {
    let agent = build_external_agent(Duration::from_secs_f64(timeout_sec.max(2.0)));
    let resp = agent
        .get(url)
        .set("User-Agent", "antigravity-quota-matrix/3.2.0")
        .call()
        .map_err(|e| format!("GET {url}: {e}"))?;
    resp.into_string().map_err(|e| format!("read {url}: {e}"))
}

fn parse_iso_ms(raw: Option<&str>) -> i64 {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return 0;
    };
    DateTime::parse_from_rfc3339(s)
        .map(|dt| dt.timestamp_millis())
        .or_else(|_| DateTime::parse_from_rfc2822(s).map(|dt| dt.timestamp_millis()))
        .unwrap_or(0)
}

pub fn parse_rss_resets(xml_text: &str) -> Vec<Value> {
    let Ok(doc) = roxmltree::Document::parse(xml_text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in doc.descendants().filter(|n| n.has_tag_name("item")) {
        let mut title = String::new();
        let mut link = String::new();
        let mut pub_date = String::new();
        let mut desc = String::new();
        for ch in item.children().filter(|c| c.is_element()) {
            let txt = ch.text().unwrap_or("").trim().to_string();
            match ch.tag_name().name() {
                "title" => title = txt,
                "link" => link = txt,
                "pubDate" => pub_date = txt,
                "description" => desc = txt,
                _ => {}
            }
        }
        let announced_ms = parse_iso_ms(Some(&pub_date));
        let id = link
            .rsplit('/')
            .next()
            .unwrap_or("")
            .split('?')
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        let id_final = if id.is_empty() {
            format!("rss_{}", announced_ms)
        } else {
            id
        };
        let lines: Vec<String> = desc
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(String::from)
            .collect();
        let text_zh = lines
            .iter()
            .find(|l| l.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)))
            .cloned()
            .unwrap_or_default();
        let text_en = lines
            .iter()
            .find(|l| *l != &text_zh)
            .cloned()
            .unwrap_or_else(|| title.clone());
        let mut models = Vec::new();
        let hay = format!("{title} {desc}").to_ascii_lowercase();
        if hay.contains("gemini") {
            models.push(json!("Gemini"));
        }
        if hay.contains("neon") {
            models.push(json!("Neon"));
        }
        if models.is_empty() {
            models.push(json!("Gemini"));
        }
        out.push(json!({
            "id": id_final,
            "announced_ms": announced_ms,
            "source_url": if link.is_empty() { "https://x.com/_mohansolo" } else { link.as_str() },
            "author": "_mohansolo",
            "text": text_en,
            "text_zh": text_zh,
            "models": models,
        }));
    }
    out
}

pub fn fetch_varun_resets_with<F>(force: bool, mut fetch_fn: F, now_override: Option<f64>) -> Value
where
    F: FnMut(&str, f64) -> Result<String, String>,
{
    let now = now_override.unwrap_or_else(now_epoch);
    let cp = reset_cache_path();

    let mut stale_cached: Option<Value> = None;
    if let Ok(raw) = fs::read_to_string(&cp) {
        if let Ok(mut cached) = serde_json::from_str::<Value>(&raw) {
            let fetched_at = cached.get("fetched_at").and_then(|v| v.as_f64()).unwrap_or(0.0);
            if !force && cached.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) && (now - fetched_at) < CACHE_TTL_SEC {
                if let Some(obj) = cached.as_object_mut() {
                    obj.insert("from_cache".into(), json!(true));
                    obj.insert("stale".into(), json!(false));
                }
                return cached;
            }
            stale_cached = Some(cached);
        }
    }

    let timeout = 7.0;
    let status_res = fetch_fn(VARUN_STATUS_URL, timeout)
        .and_then(|s| serde_json::from_str::<Value>(&s).map_err(|e| e.to_string()));
    let resets_res = fetch_fn(VARUN_RESETS_URL, timeout)
        .and_then(|s| serde_json::from_str::<Value>(&s).map_err(|e| e.to_string()));

    let mut resets: Vec<Value> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut status_code = "MONITORING".to_string();
    let mut total_resets = 0i64;
    let mut last_interval_days: Option<f64> = None;
    let mut avg_interval_days: Option<f64> = None;
    let mut drop_likelihood_pct: Option<i64> = None;

    if let Ok(ref st_json) = status_res {
        if let Some(sc) = st_json.get("statusCode").and_then(|v| v.as_str()) {
            status_code = sc.to_string();
        }
        total_resets = st_json.get("totalResets").and_then(|v| v.as_i64()).unwrap_or(0);
        last_interval_days = st_json.get("lastIntervalDays").and_then(|v| v.as_f64());
        avg_interval_days = st_json.get("avgIntervalDays").and_then(|v| v.as_f64());
        drop_likelihood_pct = st_json.get("dropLikelihoodPct").and_then(|v| v.as_i64());
    }

    let normalize_reset = |r: &Value| -> Value {
        let ann_ms = r
            .get("announced_ms")
            .and_then(|v| v.as_i64())
            .filter(|&x| x > 0)
            .unwrap_or_else(|| parse_iso_ms(r.get("announcedAt").and_then(|v| v.as_str())));
        json!({
            "id": r.get("id").and_then(|v| v.as_str()).unwrap_or(""),
            "announced_ms": ann_ms,
            "source_url": r.get("sourceUrl").or_else(|| r.get("source_url")).and_then(|v| v.as_str()).unwrap_or("https://x.com/_mohansolo"),
            "author": r.get("author").and_then(|v| v.as_str()).unwrap_or("_mohansolo"),
            "text": r.get("text").and_then(|v| v.as_str()).unwrap_or(""),
            "text_zh": r.get("textZh").or_else(|| r.get("text_zh")).and_then(|v| v.as_str()).unwrap_or(""),
            "models": r.get("models").cloned().unwrap_or_else(|| json!(["Gemini"])),
            "delta_days_from_prev": r.get("deltaDaysFromPrev").or_else(|| r.get("delta_days_from_prev")).cloned().unwrap_or(Value::Null),
            "likes": r.get("likes").and_then(|v| v.as_i64()).unwrap_or(0),
            "views": r.get("views").and_then(|v| v.as_i64()).unwrap_or(0),
        })
    };

    if let Ok(ref r_json) = resets_res {
        if let Some(arr) = r_json.get("resets").and_then(|v| v.as_array()) {
            for item in arr {
                resets.push(normalize_reset(item));
            }
        }
    }
    if resets.is_empty() {
        if let Ok(ref st_json) = status_res {
            if let Some(latest) = st_json.get("latest") {
                if !latest.is_null() {
                    resets.push(normalize_reset(latest));
                }
            }
        }
    }

    if resets.is_empty() {
        if let Ok(rss_xml) = fetch_fn(VARUN_RSS_URL, timeout) {
            let parsed = parse_rss_resets(&rss_xml);
            if !parsed.is_empty() {
                resets = parsed;
                status_code = "RSS_FALLBACK".to_string();
            }
        }
    }

    if resets.is_empty() {
        if let Some(mut stale) = stale_cached {
            if let Some(obj) = stale.as_object_mut() {
                obj.insert("from_cache".into(), json!(true));
                obj.insert("stale".into(), json!(true));
                obj.insert(
                    "warning".into(),
                    json!("无法连接 varunreset.com，已展示本地离线缓存数据"),
                );
            }
            return stale;
        }
        return json!({
            "ok": false,
            "error": "拉取 varunreset.com Reset 数据失败",
            "lead": lead_info(),
            "resets": [],
            "latest": Value::Null,
            "from_cache": false,
            "stale": false,
        });
    }

    if let Some(first) = resets.first_mut() {
        if let Some(id) = first.get("id").and_then(|v| v.as_str()).map(str::to_string) {
            if !id.is_empty() && !id.starts_with("rss_") {
                let fx_url = format!("https://api.fxtwitter.com/_mohansolo/status/{id}");
                if let Ok(fx_txt) = fetch_fn(&fx_url, 4.0) {
                    if let Ok(fx_json) = serde_json::from_str::<Value>(&fx_txt) {
                        if let Some(tw) = fx_json.get("tweet") {
                            if let Some(likes) = tw.get("likes").and_then(|v| v.as_i64()) {
                                first["likes"] = json!(likes);
                            }
                            if let Some(views) = tw.get("views").and_then(|v| v.as_i64()) {
                                first["views"] = json!(views);
                            }
                        }
                    }
                }
            }
        }
    }

    if total_resets == 0 {
        total_resets = resets.len() as i64;
    }
    if status_res.is_err() && resets_res.is_err() {
        warnings.push("API 不可用，已通过 RSS 备源解析 Reset".into());
    }

    let latest = resets.first().cloned().unwrap_or(Value::Null);
    let out = json!({
        "ok": true,
        "fetched_at": now,
        "from_cache": false,
        "stale": false,
        "status_code": status_code,
        "total_resets": total_resets,
        "last_interval_days": last_interval_days,
        "avg_interval_days": avg_interval_days,
        "drop_likelihood_pct": drop_likelihood_pct,
        "warning": warnings.join("；"),
        "lead": lead_info(),
        "latest": latest,
        "resets": resets,
    });

    if let Some(par) = cp.parent() {
        let _ = fs::create_dir_all(par);
    }
    if let Ok(s) = serde_json::to_string(&out) {
        let _ = fs::write(&cp, s);
    }
    out
}

pub fn fetch_varun_resets(force: bool) -> Value {
    fetch_varun_resets_with(force, default_fetch_text, None)
}

pub fn detect_split_brain_around(hist: &[Value], center_ts: i64) -> Option<Value> {
    let mut pts: Vec<(i64, i64)> = Vec::new();
    for h in hist {
        if h.get("gw").and_then(|v| v.as_str()).unwrap_or("5h") != "5h" {
            continue;
        }
        let ts = h.get("ts").and_then(|v| v.as_i64()).unwrap_or(0);
        let gr = h.get("gr").and_then(|v| v.as_i64()).unwrap_or(0);
        if ts >= center_ts - 7200 && ts <= center_ts + 43200 && gr > 0 {
            pts.push((ts, gr));
        }
    }
    if pts.len() < 3 {
        return None;
    }
    pts.sort_by_key(|p| p.0);
    let mut cycles = 0i64;
    let mut first_ms = 0i64;
    let mut last_ms = 0i64;
    for w in pts.windows(2) {
        if (w[1].1 - w[0].1).abs() > 120 && (w[1].0 - w[0].0) <= 3600 {
            cycles += 1;
            if first_ms == 0 {
                first_ms = w[0].0 * 1000;
            }
            last_ms = w[1].0 * 1000;
        }
    }
    if cycles >= 1 {
        Some(json!({
            "cycles": cycles,
            "first_ts_ms": first_ms,
            "last_ts_ms": last_ms,
        }))
    } else {
        None
    }
}

pub fn find_observed_reset_hit(acct: &Value, announced_ts: i64) -> Option<Value> {
    let hist = acct.get("history").and_then(|v| v.as_array())?;
    let mut pts: Vec<(i64, f64, i64)> = Vec::new();
    for h in hist {
        if h.get("gw").and_then(|v| v.as_str()).unwrap_or("5h") != "5h" {
            continue;
        }
        let ts = h.get("ts").and_then(|v| v.as_i64()).unwrap_or(0);
        let g = h.get("g").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let gr = h.get("gr").and_then(|v| v.as_i64()).unwrap_or(0);
        if ts >= announced_ts - 7200 && ts <= announced_ts + 86400 {
            pts.push((ts, g, gr));
        }
    }
    pts.sort_by_key(|p| p.0);
    for w in pts.windows(2) {
        let (t0, g0, gr0) = w[0];
        let (t1, g1, gr1) = w[1];
        let jumped = (g1 - g0 >= 0.15 && g1 >= 0.90) || (gr1 > gr0 + 3600 && gr0 > 0);
        if jumped {
            let early_sec = (announced_ts - t1).max(0);
            return Some(json!({
                "hit_ms": t1 * 1000,
                "prev_g": g0,
                "new_g": g1,
                "early_sec": early_sec,
            }));
        }
        let _ = t0;
    }
    None
}

pub fn audit_accounts_against_reset(st: &Value, reset_item: &Value, now: f64) -> Value {
    let reset_id = reset_item.get("id").and_then(|v| v.as_str()).unwrap_or("");
    let announced_ms = reset_item
        .get("announced_ms")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let announced_s = announced_ms / 1000;
    let current = st.get("current").and_then(|v| v.as_str()).unwrap_or("");
    let empty_accts = serde_json::Map::new();
    let raw_accts = st
        .get("accounts")
        .and_then(|v| v.as_object())
        .unwrap_or(&empty_accts);

    let mut effective_ms = announced_ms;
    let mut hits_by_email = std::collections::HashMap::new();
    for (em, acct) in raw_accts {
        if let Some(hit) = find_observed_reset_hit(acct, announced_s) {
            let hms = hit.get("hit_ms").and_then(|v| v.as_i64()).unwrap_or(announced_ms);
            if hms > 0 && hms < effective_ms {
                effective_ms = hms;
            }
            hits_by_email.insert(em.clone(), hit);
        }
    }
    let effective_s = effective_ms / 1000;

    let mut rows = Vec::new();
    let mut cnt_verified = 0usize;
    let mut cnt_pending = 0usize;
    let mut cnt_need = 0usize;
    let mut revertible_count = 0usize;

    let mut emails: Vec<String> = raw_accts.keys().cloned().collect();
    emails.sort();

    for em in emails {
        let acct = &raw_accts[&em];
        let is_cur = !current.is_empty() && current == em;
        let last_seen = acct.get("last_seen").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let last_seen_s = last_seen.round() as i64;
        let ep = effective_pool(acct, now);
        let frac_5h = ep
            .as_ref()
            .and_then(|e| e.get("fraction").and_then(|v| v.as_f64()));
        let wi = acct.get("weekly_info");
        let frac_1w = wi.and_then(|w| w.get("fraction")).and_then(|v| v.as_f64());
        let wk_est = wi
            .and_then(|w| w.get("estimated"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let grs = acct.get("global_reset_sync");
        let grs_id = grs
            .and_then(|g| g.get("reset_id"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let grs_verified = grs
            .and_then(|g| g.get("verified_live"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if grs.is_some() && !grs_verified {
            revertible_count += 1;
        }

        let sb = acct
            .get("history")
            .and_then(|v| v.as_array())
            .and_then(|h| detect_split_brain_around(h, announced_s));
        let hit = hits_by_email.get(&em).cloned();

        let (state_str, reason) = if !reset_id.is_empty() && grs_id == reset_id && !grs_verified {
            cnt_pending += 1;
            (
                "propagated_pending",
                "已应用全局 Reset 推算，切号登录后将自动实测校准".to_string(),
            )
        } else if last_seen_s >= effective_s || (!reset_id.is_empty() && grs_id == reset_id && grs_verified) || hit.is_some() {
            cnt_verified += 1;
            let r = if let Some(ref h) = hit {
                let early = h.get("early_sec").and_then(|v| v.as_i64()).unwrap_or(0);
                if early >= 60 {
                    format!("实测捕捉 Reset 跳变（早于 X 公告约 {}m）", early / 60)
                } else {
                    "已实测验证 Reset 后配额状态".to_string()
                }
            } else {
                "Reset 发布后已在线同步实时配额".to_string()
            };
            ("verified_reset", r)
        } else {
            let needs_sync = frac_1w.map(|w| w <= WEEKLY_LIMIT_FRACTION).unwrap_or(false)
                || frac_5h.map(|f| f < 0.99).unwrap_or(true);
            if needs_sync {
                cnt_need += 1;
                let msg = if frac_1w.map(|w| w <= WEEKLY_LIMIT_FRACTION).unwrap_or(false) {
                    "最后活跃早于全局 Reset 且停留在旧周限锁定，可扩散解除"
                } else {
                    "最后活跃早于全局 Reset，本地仍为旧配额快照，待扩散同步"
                };
                ("needs_propagation", msg.to_string())
            } else {
                cnt_verified += 1;
                ("verified_reset", "5h 已恢复满额".to_string())
            }
        };

        rows.push(json!({
            "email": em,
            "display_name": display_name_for(acct, &em),
            "is_current": is_cur,
            "last_seen_ms": (last_seen * 1000.0).round() as i64,
            "frac_5h": frac_5h,
            "frac_1w": frac_1w,
            "weekly_estimated": wk_est,
            "correlation_state": state_str,
            "reason": reason,
            "split_brain": sb.unwrap_or(Value::Null),
            "observed_hit": hit.unwrap_or(Value::Null),
        }));
    }

    rows.sort_by(|a, b| {
        let ord = |s: &str| match s {
            "needs_propagation" => 0,
            "propagated_pending" => 1,
            _ => 2,
        };
        ord(a["correlation_state"].as_str().unwrap_or(""))
            .cmp(&ord(b["correlation_state"].as_str().unwrap_or("")))
            .then_with(|| a["email"].as_str().cmp(&b["email"].as_str()))
    });

    json!({
        "reset_id": reset_id,
        "effective_ms": effective_ms,
        "revertible_count": revertible_count,
        "counts": {
            "verified_reset": cnt_verified,
            "propagated_pending": cnt_pending,
            "needs_propagation": cnt_need,
        },
        "accounts": rows,
    })
}

fn pick_reset_item<'a>(official: &'a Value, reset_id: &str) -> Option<&'a Value> {
    let resets = official.get("resets").and_then(|v| v.as_array())?;
    if !reset_id.trim().is_empty() {
        if let Some(hit) = resets
            .iter()
            .find(|r| r.get("id").and_then(|v| v.as_str()) == Some(reset_id.trim()))
        {
            return Some(hit);
        }
    }
    resets.first().or_else(|| {
        official
            .get("latest")
            .filter(|v| v.is_object())
    })
}

pub fn research_quota_reset(force: bool, probe_ls: bool, reset_id: &str) -> Value {
    let now = now_epoch();
    let official = fetch_varun_resets(force);
    let mut live_probe = if probe_ls {
        probe_agy_quota(18.0)
    } else {
        Value::Null
    };
    if let Some(rec) = live_probe
        .as_object_mut()
        .and_then(|o| o.remove("_record"))
    {
        let _g = state_lock();
        let mut st = load_state();
        apply_record(&mut st, &rec, now, None);
        save_state(&st);
    }
    let st = load_state();
    let selected = pick_reset_item(&official, reset_id).cloned().unwrap_or(Value::Null);
    let audit = if selected.is_object() {
        audit_accounts_against_reset(&st, &selected, now)
    } else {
        json!({
            "reset_id": "",
            "effective_ms": 0,
            "revertible_count": 0,
            "counts": {"verified_reset": 0, "propagated_pending": 0, "needs_propagation": 0},
            "accounts": [],
        })
    };

    json!({
        "ok": official.get("ok").and_then(|v| v.as_bool()).unwrap_or(false),
        "official": official,
        "selected_reset": selected,
        "audit": audit,
        "live_probe": live_probe,
    })
}

pub fn propagate_reset_to_all(reset_id: &str, force_fetch: bool) -> Value {
    let now = now_epoch();
    let official = fetch_varun_resets(force_fetch);
    let Some(selected) = pick_reset_item(&official, reset_id).cloned() else {
        return json!({"ok": false, "error": "未找到可用的官方 Reset 记录"});
    };
    let rid = selected
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let ann_ms = selected
        .get("announced_ms")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);

    let (_applied, snapshot, audit) = {
        let _g = state_lock();
        let mut st = load_state();
        let audit_before = audit_accounts_against_reset(&st, &selected, now);
        let need_emails: Vec<String> = audit_before["accounts"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter(|r| r["correlation_state"] == "needs_propagation")
                    .filter_map(|r| r["email"].as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();

        let mut applied_count = 0usize;
        if let Some(accts) = st.get_mut("accounts").and_then(|v| v.as_object_mut()) {
            for em in need_emails {
                let Some(acct) = accts.get_mut(&em).and_then(|v| v.as_object_mut()) else {
                    continue;
                };
                if !acct.contains_key("_snapshot_before_reset") {
                    acct.insert(
                        "_snapshot_before_reset".into(),
                        json!({
                            "families": acct.get("families").cloned().unwrap_or_else(|| json!({})),
                            "weekly_info": acct.get("weekly_info").cloned().unwrap_or(Value::Null),
                        }),
                    );
                }

                if let Some(fams) = acct.get_mut("families").and_then(|v| v.as_object_mut()) {
                    if fams.is_empty() {
                        fams.insert(
                            "Gemini".into(),
                            json!({"label": "Gemini", "fraction": 1.0, "reset": 0.0, "window": "5h", "updated": now}),
                        );
                    } else {
                        for fam in fams.values_mut() {
                            if let Some(fo) = fam.as_object_mut() {
                                fo.insert("fraction".into(), json!(1.0));
                                fo.insert("reset".into(), json!(0.0));
                                fo.insert("window".into(), json!("5h"));
                                fo.insert("updated".into(), json!(now));
                            }
                        }
                    }
                }

                if let Some(wi) = acct.get_mut("weekly_info").and_then(|v| v.as_object_mut()) {
                    let wf = wi.get("fraction").and_then(|v| v.as_f64()).unwrap_or(1.0);
                    if wf <= WEEKLY_LIMIT_FRACTION {
                        wi.insert("fraction".into(), json!(1.0));
                        wi.insert("reset".into(), json!(now + 7.0 * 86400.0));
                        wi.insert("updated".into(), json!(now));
                        wi.insert("estimated".into(), json!(true));
                    }
                }

                acct.insert(
                    "global_reset_sync".into(),
                    json!({
                        "reset_id": rid,
                        "announced_ms": ann_ms,
                        "propagated_at": now,
                        "verified_live": false,
                    }),
                );
                applied_count += 1;
            }
        }
        save_state(&st);
        let snap = get_snapshot(&st, Some(now));
        let audit_after = audit_accounts_against_reset(&st, &selected, now);
        (applied_count, snap, audit_after)
    };

    json!({
        "ok": true,
        "applied_count": _applied,
        "reset_id": rid,
        "message": if _applied > 0 {
            format!("已将全局 Reset 推算应用到 {_applied} 个历史账号（切号登录时将自动实测校准）")
        } else {
            "全部账号已同步至最新 Reset 状态，无需扩散".to_string()
        },
        "snapshot": snapshot,
        "official": official,
        "audit": audit,
    })
}

pub fn revert_reset_propagation(reset_id: &str) -> Value {
    let now = now_epoch();
    let official = fetch_varun_resets(false);
    let target_rid = reset_id.trim();

    let (reverted, snapshot, audit) = {
        let _g = state_lock();
        let mut st = load_state();
        let mut reverted_count = 0usize;

        if let Some(accts) = st.get_mut("accounts").and_then(|v| v.as_object_mut()) {
            for acct in accts.values_mut() {
                let Some(obj) = acct.as_object_mut() else {
                    continue;
                };
                let Some(grs) = obj.get("global_reset_sync").cloned() else {
                    continue;
                };
                if grs.get("verified_live").and_then(|v| v.as_bool()).unwrap_or(false) {
                    continue;
                }
                let rid = grs.get("reset_id").and_then(|v| v.as_str()).unwrap_or("");
                if !target_rid.is_empty() && rid != target_rid {
                    continue;
                }
                if let Some(prev) = obj.remove("_snapshot_before_reset") {
                    if let Some(fams) = prev.get("families") {
                        obj.insert("families".into(), fams.clone());
                    }
                    if let Some(wi) = prev.get("weekly_info") {
                        if wi.is_null() {
                            obj.remove("weekly_info");
                        } else {
                            obj.insert("weekly_info".into(), wi.clone());
                        }
                    }
                }
                obj.remove("global_reset_sync");
                reverted_count += 1;
            }
        }
        save_state(&st);
        let snap = get_snapshot(&st, Some(now));
        let sel = pick_reset_item(&official, target_rid).cloned().unwrap_or(Value::Null);
        let audit_after = if sel.is_object() {
            audit_accounts_against_reset(&st, &sel, now)
        } else {
            json!({"counts": {"verified_reset": 0, "propagated_pending": 0, "needs_propagation": 0}, "accounts": [], "revertible_count": 0})
        };
        (reverted_count, snap, audit_after)
    };

    json!({
        "ok": true,
        "reverted_count": reverted,
        "message": format!("已撤销 {reverted} 个账号的 Reset 推算，恢复原始快照"),
        "snapshot": snapshot,
        "official": official,
        "audit": audit,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::DATA_DIR_ENV;
    use crate::storage::{default_state, load_state, save_state, state_lock};
    use std::env;

    const SAMPLE_RSS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0"><channel><item>
  <title><![CDATA[Varun Reset (Gemini) — 2026-12-05]]></title>
  <link>https://x.com/_mohansolo/status/2129336314948681895</link>
  <pubDate>Sat, 05 Dec 2026 22:05:13 GMT</pubDate>
  <description><![CDATA[Antigravity hit 5M WAU! Resetting Gemini quota for everyone!

已为全体 Antigravity 用户重置 Gemini 配额！]]></description>
</item></channel></rss>"#;

    #[test]
    fn test_fetch_varun_resets_cache_and_rss_fallback() {
        let _lock = crate::storage::tests::ENV_LOCK.lock().unwrap();
        let tmp = env::temp_dir().join(format!("qm_rust_rst_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        env::set_var(DATA_DIR_ENV, &tmp);

        let now = 1796556000.0;
        let mut calls = Vec::new();
        let res1 = fetch_varun_resets_with(
            true,
            |url, _| {
                calls.push(url.to_string());
                if url.contains("api/status") {
                    Ok(json!({
                        "ok": true, "statusCode": "FRESH_RESET", "totalResets": 9,
                        "lastIntervalDays": 4.7, "avgIntervalDays": 6.2, "dropLikelihoodPct": 3,
                        "latest": {"id": "2129336314948681895", "announcedAt": "2026-12-05T22:05:13.000Z", "author": "_mohansolo", "text": "Resetting Gemini quota!", "models": ["Gemini"]}
                    }).to_string())
                } else if url.contains("api/resets") {
                    Ok(json!({
                        "ok": true,
                        "resets": [{"id": "2129336314948681895", "announcedAt": "2026-12-05T22:05:13.000Z", "author": "_mohansolo", "text": "Resetting Gemini quota!", "models": ["Gemini"]}]
                    }).to_string())
                } else if url.contains("fxtwitter") {
                    Ok(json!({"tweet": {"likes": 21000, "views": 1450000}}).to_string())
                } else {
                    Err("unused".into())
                }
            },
            Some(now),
        );
        assert_eq!(res1["ok"], true);
        assert_eq!(res1["latest"]["likes"], 21000);
        assert_eq!(calls.len(), 3);

        let res2 = fetch_varun_resets_with(false, |_, _| Err("should hit cache".into()), Some(now + 10.0));
        assert_eq!(res2["from_cache"], true);

        let parsed_rss = parse_rss_resets(SAMPLE_RSS);
        assert_eq!(parsed_rss.len(), 1);
        assert_eq!(parsed_rss[0]["id"], "2129336314948681895");
        assert!(parsed_rss[0]["text_zh"].as_str().unwrap().contains("全体"));

        env::remove_var(DATA_DIR_ENV);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_audit_and_split_brain_and_revert() {
        let _lock = crate::storage::tests::ENV_LOCK.lock().unwrap();
        let tmp = env::temp_dir().join(format!("qm_rust_rst_aud_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        env::set_var(DATA_DIR_ENV, &tmp);

        let now = 1796556000.0;
        let ann_s = (now - 3600.0) as i64;
        {
            let _g = state_lock();
            let mut st = default_state();
            st["current"] = json!("live@example.com");
            st["accounts"] = json!({
                "live@example.com": {
                    "email": "live@example.com",
                    "last_seen": now,
                    "families": {"Gemini": {"label": "Gemini", "fraction": 0.9, "reset": now + 10000.0, "window": "5h"}},
                    "history": [
                        {"ts": ann_s - 60, "g": 0.4, "gr": ann_s + 5000, "gw": "5h"},
                        {"ts": ann_s + 10, "g": 1.0, "gr": ann_s + 18000, "gw": "5h"},
                        {"ts": ann_s + 30, "g": 0.4, "gr": ann_s + 5000, "gw": "5h"},
                    ]
                },
                "stale@example.com": {
                    "email": "stale@example.com",
                    "last_seen": now - 86400.0,
                    "families": {"Gemini": {"label": "Gemini", "fraction": 0.0, "reset": now - 70000.0, "window": "5h"}},
                    "weekly_info": {"fraction": 0.0, "reset": now + 3.0 * 86400.0, "updated": now - 86400.0},
                }
            });
            save_state(&st);
        }

        let reset_item = json!({"id": "r1", "announced_ms": ann_s * 1000});
        let aud = audit_accounts_against_reset(&load_state(), &reset_item, now);
        assert_eq!(aud["counts"]["verified_reset"], 1);
        assert_eq!(aud["counts"]["needs_propagation"], 1);
        let live_row = aud["accounts"].as_array().unwrap().iter().find(|r| r["email"] == "live@example.com").unwrap();
        assert!(!live_row["split_brain"].is_null());

        env::remove_var(DATA_DIR_ENV);
        let _ = fs::remove_dir_all(&tmp);
    }
}
