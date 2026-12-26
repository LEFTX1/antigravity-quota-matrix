use crate::agy_client::probe_agy_quota;
use crate::analytics::{display_name_for, effective_pool, get_snapshot};
use crate::constants::WEEKLY_LIMIT_FRACTION;
use crate::core::apply_record;
use crate::storage::{get_data_dir, load_state, now_epoch, save_state, state_lock};
use chrono::{DateTime, NaiveDateTime};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

const CACHE_VERSION: i64 = 2;
const CACHE_TTL_SEC: f64 = 300.0;
const SOURCE_TIMEOUT_SEC: f64 = 6.0;
const FALLBACK_TIMEOUT_SEC: f64 = 5.0;

const ANTIGRAVITY_RESETS_URL: &str = "https://antigravity-resets.com/api/v1/resets";
const RADARULTRA_ATOM_URL: &str =
    "https://github.com/radarultra/usage-limit-resets/releases.atom";
const GEMINIRESET_APP_URL: &str = "https://geminireset.app/api/v1/resets.json";
const ANTIGRAVITYRESET_ONLINE_URL: &str = "https://antigravityreset.online/api/resets.json";
const VARUN_RESETS_URL: &str = "https://varunreset.com/api/resets";
const VARUN_RSS_URL: &str = "https://varunreset.com/rss.xml";

#[derive(Clone, Debug)]
pub struct NormalizedReset {
    id: String,
    announced_ms: i64,
    source_url: String,
    author: String,
    text: String,
    text_zh: String,
    text_zh_score: u8,
    models: Vec<String>,
    sources: BTreeSet<String>,
    echo_handles: BTreeSet<String>,
    reset_type: String,
    preserves_weekly_clock: bool,
    likes: i64,
    views: i64,
}

#[derive(Clone, Debug)]
struct SourceFetchResult {
    id: &'static str,
    name: &'static str,
    url: &'static str,
    ok: bool,
    count: usize,
    latest_id: String,
    latest_ms: i64,
    latency_ms: i64,
    error: String,
    items: Vec<NormalizedReset>,
}

pub fn reset_cache_path() -> PathBuf {
    get_data_dir().join("reset_research.json")
}

fn lead_info() -> Value {
    json!({
        "handle": "_mohansolo",
        "name": "Varun Mohan",
        "role": "Google DeepMind / Antigravity 负责人",
        "url": "https://x.com/_mohansolo",
        "watched_accounts": ["_mohansolo", "antigravity", "googleaidevs"],
    })
}

fn etag_cache_path() -> PathBuf {
    get_data_dir().join("reset_etags.json")
}

fn load_etag_map() -> HashMap<String, String> {
    let Ok(raw) = fs::read_to_string(etag_cache_path()) else {
        return HashMap::new();
    };
    serde_json::from_str::<HashMap<String, String>>(&raw).unwrap_or_default()
}

fn save_etag_map(map: &HashMap<String, String>) {
    if let Ok(s) = serde_json::to_string(map) {
        let _ = fs::write(etag_cache_path(), s);
    }
}

fn default_fetch_text(url: &str, timeout_sec: f64) -> Result<String, String> {
    let ua = concat!("antigravity-quota-matrix/", env!("CARGO_PKG_VERSION"));
    let mut etags = load_etag_map();
    let prev = etags.get(url).map(String::as_str);
    let (body_opt, new_etag, _route) = crate::proxy::fetch_text_smart_etag(
        url,
        Duration::from_secs_f64(timeout_sec.max(2.0)),
        ua,
        prev,
    )?;
    if let Some(et) = new_etag {
        if etags.get(url).map(String::as_str) != Some(et.as_str()) {
            etags.insert(url.to_string(), et);
            save_etag_map(&etags);
        }
    }
    match body_opt {
        Some(body) => Ok(body),
        None => {
            // 304 Not Modified: caller can reuse cached response via stale_cached path
            Err("304_NOT_MODIFIED".to_string())
        }
    }
}

fn status_url_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)https?://(?:x|twitter)\.com/([A-Za-z0-9_]+)/status/(\d{10,25})").unwrap()
    })
}

fn status_digits_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?:^|[^0-9])(\d{10,25})(?:[^0-9]|$)").unwrap())
}

fn utc_human_date_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"([A-Za-z]{3,9})\s+(\d{1,2}),\s+(\d{4}),\s+(\d{1,2}):(\d{2})\s+UTC").unwrap()
    })
}

fn blockquote_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?is)<blockquote[^>]*>(.*?)</blockquote>").unwrap())
}

fn html_tag_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?is)<[^>]+>").unwrap())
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

fn parse_utc_human_ms(text: &str) -> i64 {
    let Some(caps) = utc_human_date_re().captures(text) else {
        return 0;
    };
    let raw = caps.get(0).map(|m| m.as_str()).unwrap_or("");
    for fmt in ["%b %d, %Y, %H:%M UTC", "%B %d, %Y, %H:%M UTC"] {
        if let Ok(ndt) = NaiveDateTime::parse_from_str(raw, fmt) {
            return ndt.and_utc().timestamp_millis();
        }
    }
    0
}

fn normalize_handle(raw: Option<&str>) -> String {
    let h = raw.unwrap_or("").trim().trim_start_matches('@').trim();
    if h.is_empty() {
        "_mohansolo".to_string()
    } else {
        h.to_string()
    }
}

fn extract_author_and_id(url_or_id: &str) -> (Option<String>, Option<String>) {
    let s = url_or_id.trim();
    if s.is_empty() {
        return (None, None);
    }
    if let Some(caps) = status_url_re().captures(s) {
        let author = caps.get(1).map(|m| m.as_str().to_string());
        let id = caps.get(2).map(|m| m.as_str().to_string());
        return (author, id);
    }
    if s.bytes().all(|b| b.is_ascii_digit()) && (10..=25).contains(&s.len()) {
        return (None, Some(s.to_string()));
    }
    if let Some(rest) = s
        .strip_prefix("x-status-")
        .or_else(|| s.strip_prefix("x-"))
    {
        if rest.bytes().all(|b| b.is_ascii_digit()) && (10..=25).contains(&rest.len()) {
            return (None, Some(rest.to_string()));
        }
    }
    if let Some(caps) = status_digits_re().captures(s) {
        let id = caps.get(1).map(|m| m.as_str().to_string());
        if id.as_deref().map(|d| d.len() >= 15).unwrap_or(false) {
            return (None, id);
        }
    }
    (None, None)
}

fn decode_html_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp..];
        let Some(semi) = after.find(';') else {
            out.push_str(after);
            return out;
        };
        if semi > 12 {
            out.push('&');
            rest = &after[1..];
            continue;
        }
        let ent = &after[1..semi];
        let decoded = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32)
            }
            _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
            _ => None,
        };
        if let Some(ch) = decoded {
            out.push(ch);
            rest = &after[semi + 1..];
        } else {
            out.push('&');
            rest = &after[1..];
        }
    }
    out.push_str(rest);
    out
}

fn html_to_plain_text(html: &str) -> String {
    let with_breaks = html
        .replace("<br>", "\n")
        .replace("<br/>", "\n")
        .replace("<br />", "\n")
        .replace("</p>", "\n")
        .replace("</P>", "\n")
        .replace("</blockquote>", "\n");
    let stripped = html_tag_re().replace_all(&with_breaks, "");
    let decoded = decode_html_entities(&stripped);
    decoded
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn infer_models(explicit: Option<&Value>, hay: &str) -> Vec<String> {
    fn push_uniq(out: &mut Vec<String>, label: &str) {
        let t = label.trim();
        if !t.is_empty() && !out.iter().any(|x| x.eq_ignore_ascii_case(t)) {
            out.push(t.to_string());
        }
    }
    let mut out = Vec::new();
    if let Some(arr) = explicit.and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(s) = item.as_str() {
                push_uniq(&mut out, s);
            }
        }
    }
    if !out.is_empty() {
        return out;
    }
    let low = hay.to_ascii_lowercase();
    if low.contains("all models") || low.contains("across all models") || low.contains("全部模型") {
        push_uniq(&mut out, "All Models");
    }
    if low.contains("gemini") {
        push_uniq(&mut out, "Gemini");
    }
    for (kw, lbl) in [
        ("neon", "Neon"),
        ("carbon", "Carbon"),
        ("hydrogen", "Hydrogen"),
        ("argon", "Argon"),
    ] {
        if low.contains(kw) {
            push_uniq(&mut out, lbl);
        }
    }
    if out.is_empty() {
        push_uniq(&mut out, "Gemini");
    }
    out
}

fn detect_preserves_weekly_clock(text_en: &str, text_zh: &str) -> bool {
    let low = text_en.to_ascii_lowercase();
    low.contains("weekly refresh time is unchanged")
        || low.contains("weekly refresh times stay unchanged")
        || low.contains("weekly refresh schedules remain unchanged")
        || low.contains("weekly clock unchanged")
        || low.contains("weekly refresh unchanged")
        || text_zh.contains("每周刷新时间保持不变")
        || text_zh.contains("每周刷新时间不受影响")
        || text_zh.contains("每周刷新日程保持不变")
        || text_zh.contains("原有每周刷新时间")
}

fn canonical_source_url(author: &str, id: &str, raw_url: &str) -> String {
    if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) {
        return format!("https://x.com/{}/status/{}", normalize_handle(Some(author)), id);
    }
    let trimmed = raw_url.trim();
    if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        trimmed.to_string()
    } else {
        "https://x.com/_mohansolo".to_string()
    }
}

pub fn parse_antigravity_resets_json(raw: &str) -> Result<Vec<NormalizedReset>, String> {
    let v: Value = serde_json::from_str(raw).map_err(|e| format!("JSON 解析失败: {e}"))?;
    let mut items_raw: Vec<&Value> = Vec::new();
    if let Some(arr) = v.get("resets").and_then(|x| x.as_array()) {
        items_raw.extend(arr.iter());
    } else if let Some(latest) = v.get("latest").filter(|x| x.is_object()) {
        items_raw.push(latest);
    }
    let mut out = Vec::new();
    for r in items_raw {
        let raw_url = r
            .get("url")
            .or_else(|| r.get("sourceUrl"))
            .and_then(|x| x.as_str())
            .unwrap_or("");
        let raw_id = r
            .get("tweetId")
            .or_else(|| r.get("id"))
            .and_then(|x| x.as_str())
            .unwrap_or("");
        let (url_author, url_id) = extract_author_and_id(raw_url);
        let (_, id_from_field) = extract_author_and_id(raw_id);
        let id = id_from_field
            .or(url_id)
            .unwrap_or_else(|| raw_id.trim().to_string());
        let announced_ms = parse_iso_ms(
            r.get("timestamp")
                .or_else(|| r.get("announcedAt"))
                .and_then(|x| x.as_str()),
        );
        if id.is_empty() && announced_ms == 0 {
            continue;
        }
        let author = normalize_handle(
            r.get("authorHandle")
                .or_else(|| r.get("author"))
                .and_then(|x| x.as_str())
                .or(url_author.as_deref()),
        );
        let text = r
            .get("quoteText")
            .or_else(|| r.get("text"))
            .or_else(|| r.get("summary").and_then(|s| s.get("en")))
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let (text_zh, text_zh_score) = if let Some(s) = r
            .get("textI18n")
            .and_then(|m| m.get("zh-CN"))
            .and_then(|x| x.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            (s.to_string(), 3)
        } else if let Some(s) = r
            .get("summary")
            .and_then(|m| m.get("zh-CN").or_else(|| m.get("zh")))
            .and_then(|x| x.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            (s.to_string(), 2)
        } else {
            (String::new(), 0)
        };
        let rtype = r
            .get("type")
            .and_then(|x| x.as_str())
            .unwrap_or("regular")
            .to_ascii_lowercase();
        let reset_type = if rtype.contains("banked") {
            "banked".to_string()
        } else {
            "regular".to_string()
        };
        let models = infer_models(r.get("models"), &format!("{text} {text_zh}"));
        let preserves = detect_preserves_weekly_clock(&text, &text_zh);
        let mut sources = BTreeSet::new();
        sources.insert("antigravity_resets".to_string());
        out.push(NormalizedReset {
            source_url: canonical_source_url(&author, &id, raw_url),
            id: if id.is_empty() {
                format!("ag_{}", announced_ms / 1000)
            } else {
                id
            },
            announced_ms,
            author,
            text,
            text_zh,
            text_zh_score,
            models,
            sources,
            echo_handles: BTreeSet::new(),
            reset_type,
            preserves_weekly_clock: preserves,
            likes: r.get("likes").and_then(|x| x.as_i64()).unwrap_or(0),
            views: r.get("views").and_then(|x| x.as_i64()).unwrap_or(0),
        });
    }
    Ok(out)
}

pub fn parse_radarultra_atom(xml_text: &str) -> Result<Vec<NormalizedReset>, String> {
    let doc = roxmltree::Document::parse(xml_text).map_err(|e| format!("Atom 解析失败: {e}"))?;
    let mut out = Vec::new();
    for entry in doc.descendants().filter(|n| n.has_tag_name("entry")) {
        let mut entry_id = String::new();
        let mut title = String::new();
        let mut updated = String::new();
        let mut href = String::new();
        let mut content = String::new();
        for ch in entry.children().filter(|c| c.is_element()) {
            match ch.tag_name().name() {
                "id" => entry_id = ch.text().unwrap_or("").trim().to_string(),
                "title" => title = ch.text().unwrap_or("").trim().to_string(),
                "updated" | "published" => {
                    if updated.is_empty() || ch.tag_name().name() == "published" {
                        updated = ch.text().unwrap_or("").trim().to_string();
                    }
                }
                "link" => {
                    if href.is_empty() {
                        href = ch.attribute("href").unwrap_or("").trim().to_string();
                    }
                }
                "content" => content = ch.text().unwrap_or("").to_string(),
                _ => {}
            }
        }
        let id_low = entry_id.to_ascii_lowercase();
        let href_low = href.to_ascii_lowercase();
        let title_low = title.to_ascii_lowercase();
        let is_antigravity = id_low.contains("antigravity-")
            || href_low.contains("/tag/antigravity-")
            || title_low.starts_with("antigravity");
        if !is_antigravity {
            continue;
        }
        // Skip unconfirmed previews / teasers / retractions so only real resets enter propagation.
        let is_confirmed = id_low.contains("confirmed") || title_low.contains("confirmed");
        let is_non_reset = ["retract", "cancel", "false-alarm", "rumor", "upcoming", "expected", "preview", "teaser"]
            .iter()
            .any(|kw| id_low.contains(kw) || title_low.contains(kw));
        if is_non_reset && !is_confirmed {
            continue;
        }

        let (url_author, tweet_id) = extract_author_and_id(&content);
        let Some(id) = tweet_id.or_else(|| {
            let tag_tail = entry_id.rsplit('/').next().unwrap_or("").trim();
            if tag_tail.is_empty() {
                None
            } else {
                Some(format!("ru_{tag_tail}"))
            }
        }) else {
            continue;
        };
        let author = normalize_handle(url_author.as_deref());
        let plain_all = html_to_plain_text(&content);
        let human_ms = parse_utc_human_ms(&plain_all);
        let updated_ms = parse_iso_ms(Some(&updated));
        let announced_ms = if human_ms > 0 { human_ms } else { updated_ms };
        if announced_ms == 0 {
            continue;
        }

        let quote_raw = blockquote_re()
            .captures(&content)
            .and_then(|c| c.get(1))
            .map(|m| html_to_plain_text(m.as_str()))
            .unwrap_or_default();
        let quote_lines: Vec<&str> = quote_raw
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with("— @") && !l.starts_with("- @"))
            .collect();
        let text = if quote_lines.is_empty() {
            title.clone()
        } else {
            quote_lines.join("\n")
        };
        let raw_url = status_url_re()
            .find(&content)
            .map(|m| m.as_str().to_string())
            .unwrap_or_else(|| canonical_source_url(&author, &id, &href));
        let reset_type = if title_low.contains("banked") || id_low.contains("banked") {
            "banked".to_string()
        } else {
            "regular".to_string()
        };
        let models = infer_models(None, &format!("{title} {text}"));
        let preserves = detect_preserves_weekly_clock(&text, "");
        let mut sources = BTreeSet::new();
        sources.insert("radarultra_releases".to_string());
        out.push(NormalizedReset {
            id,
            announced_ms,
            source_url: raw_url,
            author,
            text,
            text_zh: String::new(),
            text_zh_score: 0,
            models,
            sources,
            echo_handles: BTreeSet::new(),
            reset_type,
            preserves_weekly_clock: preserves,
            likes: 0,
            views: 0,
        });
    }
    Ok(out)
}

pub fn parse_geminireset_app_json(raw: &str) -> Result<Vec<NormalizedReset>, String> {
    let v: Value = serde_json::from_str(raw).map_err(|e| format!("JSON 解析失败: {e}"))?;
    let events = v
        .get("events")
        .and_then(|x| x.as_array())
        .ok_or_else(|| "缺少 events 数组".to_string())?;
    let mut out = Vec::new();
    for ev in events {
        let kind = ev
            .get("kind")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let scope = ev
            .get("scope")
            .and_then(|x| x.as_str())
            .unwrap_or("antigravity")
            .to_ascii_lowercase();
        if kind != "quota_reset" || (!scope.is_empty() && scope != "antigravity") {
            continue;
        }
        let raw_url = ev.get("source").and_then(|x| x.as_str()).unwrap_or("");
        let raw_id = ev.get("id").and_then(|x| x.as_str()).unwrap_or("");
        let (url_author, url_id) = extract_author_and_id(raw_url);
        let (_, id_from_field) = extract_author_and_id(raw_id);
        let id = id_from_field
            .or(url_id)
            .unwrap_or_else(|| raw_id.trim().to_string());
        let announced_ms = parse_iso_ms(ev.get("announcedAt").and_then(|x| x.as_str()));
        if id.is_empty() && announced_ms == 0 {
            continue;
        }
        let author = normalize_handle(
            ev.get("author")
                .and_then(|x| x.as_str())
                .or(url_author.as_deref()),
        );
        let text = ev
            .get("quote")
            .or_else(|| ev.get("summary").and_then(|s| s.get("en")))
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let zh_summary = ev
            .get("summary")
            .and_then(|s| s.get("zh").or_else(|| s.get("zh-CN")))
            .and_then(|x| x.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let zh_title = ev
            .get("title")
            .and_then(|s| s.get("zh").or_else(|| s.get("zh-CN")))
            .and_then(|x| x.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let (text_zh, text_zh_score) = if let Some(s) = zh_summary {
            (s.to_string(), 2)
        } else if let Some(t) = zh_title {
            (t.to_string(), 1)
        } else {
            (String::new(), 0)
        };
        let en_title = ev
            .get("title")
            .and_then(|s| s.get("en"))
            .and_then(|x| x.as_str())
            .unwrap_or("");
        let models = infer_models(ev.get("models"), &format!("{en_title} {text} {text_zh}"));
        let preserves = detect_preserves_weekly_clock(&format!("{en_title} {text}"), &text_zh);
        let mut sources = BTreeSet::new();
        sources.insert("geminireset_app".to_string());
        out.push(NormalizedReset {
            source_url: canonical_source_url(&author, &id, raw_url),
            id: if id.is_empty() {
                format!("gr_{}", announced_ms / 1000)
            } else {
                id
            },
            announced_ms,
            author,
            text,
            text_zh,
            text_zh_score,
            models,
            sources,
            echo_handles: BTreeSet::new(),
            reset_type: "regular".to_string(),
            preserves_weekly_clock: preserves,
            likes: 0,
            views: 0,
        });
    }
    Ok(out)
}

pub fn parse_antigravityreset_online_json(raw: &str) -> Result<Vec<NormalizedReset>, String> {
    let v: Value = serde_json::from_str(raw).map_err(|e| format!("JSON 解析失败: {e}"))?;
    let events = v
        .get("events")
        .or_else(|| v.get("resets"))
        .and_then(|x| x.as_array())
        .ok_or_else(|| "缺少 events 数组".to_string())?;
    let mut out = Vec::new();
    for ev in events {
        if let Some(vs) = ev.get("verification_status").and_then(|x| x.as_str()) {
            let low = vs.to_ascii_lowercase();
            if low != "verified" && low != "confirmed" {
                continue;
            }
        }
        let raw_url = ev
            .get("source_url")
            .or_else(|| ev.get("sourceUrl"))
            .and_then(|x| x.as_str())
            .unwrap_or("");
        let raw_id = ev.get("id").and_then(|x| x.as_str()).unwrap_or("");
        let (url_author, url_id) = extract_author_and_id(raw_url);
        let (_, id_from_field) = extract_author_and_id(raw_id);
        let id = url_id
            .or(id_from_field)
            .unwrap_or_else(|| raw_id.trim().to_string());
        let announced_ms = parse_iso_ms(
            ev.get("announced_at")
                .or_else(|| ev.get("announcedAt"))
                .and_then(|x| x.as_str()),
        );
        if id.is_empty() && announced_ms == 0 {
            continue;
        }
        let author = normalize_handle(
            ev.get("author_handle")
                .or_else(|| ev.get("author"))
                .and_then(|x| x.as_str())
                .or(url_author.as_deref()),
        );
        let text = ev
            .get("quote")
            .or_else(|| ev.get("summary").and_then(|s| s.get("en")))
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let (text_zh, text_zh_score) = if let Some(s) = ev
            .get("summary")
            .and_then(|s| s.get("zh").or_else(|| s.get("zh-CN")))
            .and_then(|x| x.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            (s.to_string(), 2)
        } else {
            (String::new(), 0)
        };
        let mut echo_handles = BTreeSet::new();
        if let Some(rel) = ev.get("related_urls").and_then(|x| x.as_array()) {
            for r in rel {
                if let Some(h) = r.get("handle").and_then(|x| x.as_str()) {
                    let clean = h.trim().trim_start_matches('@');
                    if !clean.is_empty() {
                        echo_handles.insert(clean.to_string());
                    }
                }
            }
        }
        let models = infer_models(ev.get("models"), &format!("{text} {text_zh}"));
        let preserves = detect_preserves_weekly_clock(&text, &text_zh);
        let mut sources = BTreeSet::new();
        sources.insert("antigravityreset_online".to_string());
        out.push(NormalizedReset {
            source_url: canonical_source_url(&author, &id, raw_url),
            id: if id.is_empty() {
                format!("ao_{}", announced_ms / 1000)
            } else {
                id
            },
            announced_ms,
            author,
            text,
            text_zh,
            text_zh_score,
            models,
            sources,
            echo_handles,
            reset_type: "regular".to_string(),
            preserves_weekly_clock: preserves,
            likes: 0,
            views: 0,
        });
    }
    Ok(out)
}

fn parse_legacy_varun_json(raw: &str) -> Result<Vec<NormalizedReset>, String> {
    let v: Value = serde_json::from_str(raw).map_err(|e| format!("JSON 解析失败: {e}"))?;
    let mut items_raw: Vec<&Value> = Vec::new();
    if let Some(arr) = v.get("resets").and_then(|x| x.as_array()) {
        items_raw.extend(arr.iter());
    } else if let Some(latest) = v.get("latest").filter(|x| x.is_object()) {
        items_raw.push(latest);
    }
    let mut out = Vec::new();
    for r in items_raw {
        let raw_url = r
            .get("sourceUrl")
            .or_else(|| r.get("source_url"))
            .and_then(|x| x.as_str())
            .unwrap_or("");
        let raw_id = r.get("id").and_then(|x| x.as_str()).unwrap_or("");
        let (url_author, url_id) = extract_author_and_id(raw_url);
        let (_, id_from_field) = extract_author_and_id(raw_id);
        let id = id_from_field
            .or(url_id)
            .unwrap_or_else(|| raw_id.trim().to_string());
        let announced_ms = r
            .get("announced_ms")
            .and_then(|x| x.as_i64())
            .filter(|&x| x > 0)
            .unwrap_or_else(|| parse_iso_ms(r.get("announcedAt").and_then(|x| x.as_str())));
        if id.is_empty() && announced_ms == 0 {
            continue;
        }
        let author = normalize_handle(
            r.get("author")
                .and_then(|x| x.as_str())
                .or(url_author.as_deref()),
        );
        let text = r.get("text").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let text_zh = r
            .get("textZh")
            .or_else(|| r.get("text_zh"))
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let text_zh_score = if text_zh.is_empty() { 0 } else { 2 };
        let models = infer_models(r.get("models"), &format!("{text} {text_zh}"));
        let preserves = detect_preserves_weekly_clock(&text, &text_zh);
        let mut sources = BTreeSet::new();
        sources.insert("varunreset_legacy".to_string());
        out.push(NormalizedReset {
            source_url: canonical_source_url(&author, &id, raw_url),
            id,
            announced_ms,
            author,
            text,
            text_zh,
            text_zh_score,
            models,
            sources,
            echo_handles: BTreeSet::new(),
            reset_type: "regular".to_string(),
            preserves_weekly_clock: preserves,
            likes: r.get("likes").and_then(|x| x.as_i64()).unwrap_or(0),
            views: r.get("views").and_then(|x| x.as_i64()).unwrap_or(0),
        });
    }
    Ok(out)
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
        let (url_author, url_id) = extract_author_and_id(&link);
        let id_final = url_id.unwrap_or_else(|| format!("rss_{announced_ms}"));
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
        let models = infer_models(None, &format!("{title} {desc}"));
        let author = normalize_handle(url_author.as_deref());
        out.push(json!({
            "id": id_final,
            "announced_ms": announced_ms,
            "source_url": if link.is_empty() { "https://x.com/_mohansolo" } else { link.as_str() },
            "author": author,
            "text": text_en,
            "text_zh": text_zh,
            "models": models,
        }));
    }
    out
}

fn short_err(err: &str) -> String {
    let trimmed = err.trim();
    if trimmed.chars().count() > 90 {
        format!("{}…", trimmed.chars().take(90).collect::<String>())
    } else {
        trimmed.to_string()
    }
}

fn run_source<F, P>(
    id: &'static str,
    name: &'static str,
    url: &'static str,
    timeout_sec: f64,
    fetch_fn: &F,
    parser: P,
) -> SourceFetchResult
where
    F: Fn(&str, f64) -> Result<String, String>,
    P: Fn(&str) -> Result<Vec<NormalizedReset>, String>,
{
    let t0 = Instant::now();
    let res = fetch_fn(url, timeout_sec).and_then(|body| parser(&body));
    let latency_ms = t0.elapsed().as_millis() as i64;
    match res {
        Ok(items) => {
            if items.is_empty() {
                SourceFetchResult {
                    id,
                    name,
                    url,
                    ok: false,
                    count: 0,
                    latest_id: String::new(),
                    latest_ms: 0,
                    latency_ms,
                    error: "返回空列表".to_string(),
                    items,
                }
            } else {
                let latest = items.iter().max_by_key(|x| x.announced_ms).unwrap();
                SourceFetchResult {
                    id,
                    name,
                    url,
                    ok: true,
                    count: items.len(),
                    latest_id: latest.id.clone(),
                    latest_ms: latest.announced_ms,
                    latency_ms,
                    error: String::new(),
                    items,
                }
            }
        }
        Err(e) => SourceFetchResult {
            id,
            name,
            url,
            ok: false,
            count: 0,
            latest_id: String::new(),
            latest_ms: 0,
            latency_ms,
            error: short_err(&e),
            items: Vec::new(),
        },
    }
}

fn prefer_timestamp(cur_ms: i64, cand_ms: i64) -> i64 {
    if cur_ms <= 0 {
        return cand_ms;
    }
    if cand_ms <= 0 {
        return cur_ms;
    }
    let diff = (cur_ms - cand_ms).abs();
    let cur_has_sec = (cur_ms % 60_000) != 0;
    let cand_has_sec = (cand_ms % 60_000) != 0;
    if diff <= 120_000 && !cur_has_sec && cand_has_sec {
        return cand_ms;
    }
    if diff <= 120_000 && cur_has_sec && !cand_has_sec {
        return cur_ms;
    }
    cur_ms.min(cand_ms)
}

fn merge_reset_lists(all_results: &[SourceFetchResult]) -> Vec<NormalizedReset> {
    let mut by_id: HashMap<String, NormalizedReset> = HashMap::new();
    for sr in all_results {
        for item in &sr.items {
            let key = if item.id.bytes().all(|b| b.is_ascii_digit()) && item.id.len() >= 10 {
                item.id.clone()
            } else if item.announced_ms > 0 {
                format!("ts_{}", item.announced_ms / 60_000)
            } else {
                item.id.clone()
            };
            if let Some(existing) = by_id.get_mut(&key) {
                existing.announced_ms = prefer_timestamp(existing.announced_ms, item.announced_ms);
                if item.text.len() > existing.text.len() {
                    existing.text = item.text.clone();
                }
                if item.text_zh_score > existing.text_zh_score
                    || (item.text_zh_score == existing.text_zh_score
                        && item.text_zh.len() > existing.text_zh.len())
                {
                    existing.text_zh = item.text_zh.clone();
                    existing.text_zh_score = item.text_zh_score;
                }
                if existing.author.is_empty() && !item.author.is_empty() {
                    existing.author = item.author.clone();
                }
                for m in &item.models {
                    if !existing.models.iter().any(|x| x.eq_ignore_ascii_case(m)) {
                        existing.models.push(m.clone());
                    }
                }
                for s in &item.sources {
                    existing.sources.insert(s.clone());
                }
                for h in &item.echo_handles {
                    existing.echo_handles.insert(h.clone());
                }
                if item.reset_type == "banked" {
                    existing.reset_type = "banked".to_string();
                }
                if item.preserves_weekly_clock {
                    existing.preserves_weekly_clock = true;
                }
                if item.likes > existing.likes {
                    existing.likes = item.likes;
                }
                if item.views > existing.views {
                    existing.views = item.views;
                }
            } else {
                by_id.insert(key, item.clone());
            }
        }
    }
    let mut merged: Vec<NormalizedReset> = by_id.into_values().collect();
    merged.sort_by(|a, b| {
        b.announced_ms
            .cmp(&a.announced_ms)
            .then_with(|| b.id.cmp(&a.id))
    });
    merged
}

fn round_1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn compute_stats_and_json(merged: &[NormalizedReset], now_ms: i64) -> (Vec<Value>, String, Option<f64>, Option<f64>, Option<f64>) {
    let mut gaps: Vec<f64> = Vec::new();
    for w in merged.windows(2) {
        if w[0].announced_ms > 0 && w[1].announced_ms > 0 && w[0].announced_ms >= w[1].announced_ms {
            let d = (w[0].announced_ms - w[1].announced_ms) as f64 / 86_400_000.0;
            gaps.push(d);
        }
    }
    let last_interval_days = gaps.first().map(|&d| round_1(d));
    let avg_interval_days = if gaps.is_empty() {
        None
    } else {
        Some(round_1(gaps.iter().sum::<f64>() / gaps.len() as f64))
    };
    let median_interval_days = if gaps.is_empty() {
        None
    } else {
        let mut s = gaps.clone();
        s.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mid = s.len() / 2;
        if s.len() % 2 == 1 {
            Some(round_1(s[mid]))
        } else {
            Some(round_1((s[mid - 1] + s[mid]) / 2.0))
        }
    };

    let status_code = if let Some(latest) = merged.first() {
        let elapsed_h = ((now_ms - latest.announced_ms).max(0) as f64) / 3_600_000.0;
        let elapsed_d = elapsed_h / 24.0;
        if elapsed_h < 24.0 {
            "FRESH_RESET".to_string()
        } else if elapsed_h < 168.0 {
            "RECENT_RESET".to_string()
        } else if avg_interval_days.map(|avg| elapsed_d > avg * 1.5).unwrap_or(false) {
            "DROUGHT_WATCH".to_string()
        } else {
            "MONITORING".to_string()
        }
    } else {
        "MONITORING".to_string()
    };

    let mut out = Vec::with_capacity(merged.len());
    for (idx, r) in merged.iter().enumerate() {
        let delta = if idx + 1 < merged.len()
            && r.announced_ms > 0
            && merged[idx + 1].announced_ms > 0
            && r.announced_ms >= merged[idx + 1].announced_ms
        {
            json!(round_1((r.announced_ms - merged[idx + 1].announced_ms) as f64 / 86_400_000.0))
        } else {
            Value::Null
        };
        let srcs: Vec<&str> = r.sources.iter().map(String::as_str).collect();
        let echoes: Vec<&str> = r.echo_handles.iter().map(String::as_str).collect();
        out.push(json!({
            "id": r.id,
            "announced_ms": r.announced_ms,
            "source_url": r.source_url,
            "author": r.author,
            "text": r.text,
            "text_zh": r.text_zh,
            "models": r.models,
            "sources": srcs,
            "echo_handles": echoes,
            "reset_type": r.reset_type,
            "preserves_weekly_clock": r.preserves_weekly_clock,
            "delta_days_from_prev": delta,
            "likes": r.likes,
            "views": r.views,
        }));
    }
    (out, status_code, last_interval_days, avg_interval_days, median_interval_days)
}

fn source_health_json(results: &[SourceFetchResult]) -> Vec<Value> {
    results
        .iter()
        .map(|sr| {
            json!({
                "id": sr.id,
                "name": sr.name,
                "url": sr.url,
                "ok": sr.ok,
                "count": sr.count,
                "latest_id": sr.latest_id,
                "latest_ms": sr.latest_ms,
                "latency_ms": sr.latency_ms,
                "error": sr.error,
            })
        })
        .collect()
}

fn read_cache_if_usable(force: bool, now: f64) -> (Option<Value>, Option<Value>) {
    let cp = reset_cache_path();
    let Ok(raw) = fs::read_to_string(&cp) else {
        return (None, None);
    };
    let Ok(mut cached) = serde_json::from_str::<Value>(&raw) else {
        return (None, None);
    };
    let ver = cached.get("cache_version").and_then(|v| v.as_i64()).unwrap_or(1);
    let fetched_at = cached.get("fetched_at").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let ok = cached.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
    // Invalidate legacy v1 single-source cache automatically so stale varunreset data refreshes immediately.
    if !force && ver == CACHE_VERSION && ok && (now - fetched_at) < CACHE_TTL_SEC {
        if let Some(obj) = cached.as_object_mut() {
            obj.insert("from_cache".into(), json!(true));
            obj.insert("stale".into(), json!(false));
        }
        return (Some(cached), None);
    }
    if ver == CACHE_VERSION {
        (None, Some(cached))
    } else {
        (None, None)
    }
}

fn finalize_multi_source<F>(
    results: Vec<SourceFetchResult>,
    mode: &str,
    stale_cached: Option<Value>,
    now: f64,
    fetch_fn: &F,
) -> Value
where
    F: Fn(&str, f64) -> Result<String, String>,
{
    let mut merged = merge_reset_lists(&results);
    let ok_count = results.iter().filter(|r| r.ok).count();
    let total_count = results.len();

    if merged.is_empty() {
        if let Some(mut stale) = stale_cached {
            if let Some(obj) = stale.as_object_mut() {
                obj.insert("from_cache".into(), json!(true));
                obj.insert("stale".into(), json!(true));
                obj.insert("sources".into(), json!(source_health_json(&results)));
                obj.insert(
                    "sources_summary".into(),
                    json!({"ok": ok_count, "total": total_count, "mode": "stale_cache"}),
                );
                obj.insert(
                    "warning".into(),
                    json!("全部公开 Reset 追踪源暂不可达，已展示本地离线缓存数据"),
                );
            }
            return stale;
        }
        return json!({
            "ok": false,
            "cache_version": CACHE_VERSION,
            "error": "全部公开 Reset 追踪源拉取失败",
            "lead": lead_info(),
            "sources": source_health_json(&results),
            "sources_summary": {"ok": ok_count, "total": total_count, "mode": "failed"},
            "resets": [],
            "latest": Value::Null,
            "from_cache": false,
            "stale": false,
        });
    }

    // Enrich latest numeric status with live likes/views via fxtwitter when reachable.
    if let Some(first) = merged.first_mut() {
        if !first.id.is_empty() && first.id.bytes().all(|b| b.is_ascii_digit()) {
            let author = if first.author.is_empty() {
                "_mohansolo"
            } else {
                first.author.as_str()
            };
            let fx_url = format!("https://api.fxtwitter.com/{author}/status/{}", first.id);
            if let Ok(fx_txt) = fetch_fn(&fx_url, 4.0) {
                if let Ok(fx_json) = serde_json::from_str::<Value>(&fx_txt) {
                    if let Some(tw) = fx_json.get("tweet") {
                        if let Some(likes) = tw.get("likes").and_then(|v| v.as_i64()) {
                            first.likes = likes;
                        }
                        if let Some(views) = tw.get("views").and_then(|v| v.as_i64()) {
                            first.views = views;
                        }
                        if let Some(txt) = tw.get("text").and_then(|v| v.as_str()).map(str::trim) {
                            if txt.len() > first.text.len() {
                                first.text = txt.to_string();
                            }
                        }
                    }
                }
            }
        }
    }

    let now_ms = (now * 1000.0).round() as i64;
    let (resets, status_code, last_interval_days, avg_interval_days, median_interval_days) =
        compute_stats_and_json(&merged, now_ms);

    let failed_names: Vec<String> = results
        .iter()
        .filter(|r| !r.ok)
        .map(|r| {
            if r.error.is_empty() {
                r.name.to_string()
            } else {
                format!("{} ({})", r.name, r.error)
            }
        })
        .collect();
    let warning = if mode == "legacy_fallback" {
        "主多源追踪接口暂不可用，已回退至 varunreset.com 备用源".to_string()
    } else if !failed_names.is_empty() {
        format!(
            "部分源异常（已由 {ok_count}/{total_count} 源并集补全）：{}",
            failed_names.join("；")
        )
    } else {
        String::new()
    };

    let latest = resets.first().cloned().unwrap_or(Value::Null);
    let total_resets = resets.len() as i64;
    let out = json!({
        "ok": true,
        "cache_version": CACHE_VERSION,
        "fetched_at": now,
        "from_cache": false,
        "stale": false,
        "status_code": status_code,
        "total_resets": total_resets,
        "last_interval_days": last_interval_days,
        "avg_interval_days": avg_interval_days,
        "median_interval_days": median_interval_days,
        "drop_likelihood_pct": Value::Null,
        "warning": warning,
        "lead": lead_info(),
        "sources": source_health_json(&results),
        "sources_summary": {"ok": ok_count, "total": total_count, "mode": mode},
        "latest": latest,
        "resets": resets,
    });

    let cp = reset_cache_path();
    if let Some(par) = cp.parent() {
        let _ = fs::create_dir_all(par);
    }
    if let Ok(s) = serde_json::to_string(&out) {
        let _ = fs::write(&cp, s);
    }
    out
}

pub fn fetch_multi_source_resets_concurrent<F>(
    force: bool,
    fetch_fn: F,
    now_override: Option<f64>,
) -> Value
where
    F: Fn(&str, f64) -> Result<String, String> + Sync,
{
    let now = now_override.unwrap_or_else(now_epoch);
    let (hit, stale_cached) = read_cache_if_usable(force, now);
    if let Some(cached) = hit {
        return cached;
    }

    let results: Vec<SourceFetchResult> = thread::scope(|s| {
        let h1 = s.spawn(|| {
            run_source(
                "antigravity_resets",
                "antigravity-resets.com",
                ANTIGRAVITY_RESETS_URL,
                SOURCE_TIMEOUT_SEC,
                &fetch_fn,
                parse_antigravity_resets_json,
            )
        });
        let h2 = s.spawn(|| {
            run_source(
                "radarultra_releases",
                "RadarUltra Atom",
                RADARULTRA_ATOM_URL,
                SOURCE_TIMEOUT_SEC,
                &fetch_fn,
                parse_radarultra_atom,
            )
        });
        let h3 = s.spawn(|| {
            run_source(
                "geminireset_app",
                "geminireset.app",
                GEMINIRESET_APP_URL,
                SOURCE_TIMEOUT_SEC,
                &fetch_fn,
                parse_geminireset_app_json,
            )
        });
        let h4 = s.spawn(|| {
            run_source(
                "antigravityreset_online",
                "antigravityreset.online",
                ANTIGRAVITYRESET_ONLINE_URL,
                SOURCE_TIMEOUT_SEC,
                &fetch_fn,
                parse_antigravityreset_online_json,
            )
        });
        vec![h1, h2, h3, h4]
            .into_iter()
            .filter_map(|h| h.join().ok())
            .collect()
    });

    if results.iter().any(|r| r.ok && !r.items.is_empty()) {
        return finalize_multi_source(results, "multi_source", stale_cached, now, &fetch_fn);
    }

    // Legacy fallback only when all 4 primary sources fail.
    let fb_json = run_source(
        "varunreset_legacy",
        "varunreset.com (备源)",
        VARUN_RESETS_URL,
        FALLBACK_TIMEOUT_SEC,
        &fetch_fn,
        parse_legacy_varun_json,
    );
    let fb = if fb_json.ok {
        fb_json
    } else {
        run_source(
            "varunreset_rss",
            "varunreset RSS (备源)",
            VARUN_RSS_URL,
            FALLBACK_TIMEOUT_SEC,
            &fetch_fn,
            |xml| {
                let parsed = parse_rss_resets(xml);
                let mut items = Vec::new();
                for v in parsed {
                    let id = v["id"].as_str().unwrap_or("").to_string();
                    let announced_ms = v["announced_ms"].as_i64().unwrap_or(0);
                    let author = normalize_handle(v["author"].as_str());
                    let text = v["text"].as_str().unwrap_or("").to_string();
                    let text_zh = v["text_zh"].as_str().unwrap_or("").to_string();
                    let text_zh_score = if text_zh.is_empty() { 0 } else { 2 };
                    let models = infer_models(v.get("models"), &format!("{text} {text_zh}"));
                    let preserves = detect_preserves_weekly_clock(&text, &text_zh);
                    let mut sources = BTreeSet::new();
                    sources.insert("varunreset_rss".to_string());
                    items.push(NormalizedReset {
                        source_url: v["source_url"].as_str().unwrap_or("https://x.com/_mohansolo").to_string(),
                        id,
                        announced_ms,
                        author,
                        text,
                        text_zh,
                        text_zh_score,
                        models,
                        sources,
                        echo_handles: BTreeSet::new(),
                        reset_type: "regular".to_string(),
                        preserves_weekly_clock: preserves,
                        likes: 0,
                        views: 0,
                    });
                }
                Ok(items)
            },
        )
    };
    let mut combined = results;
    let mode = if fb.ok { "legacy_fallback" } else { "failed" };
    combined.push(fb);
    finalize_multi_source(combined, mode, stale_cached, now, &fetch_fn)
}

#[cfg(test)]
pub fn fetch_varun_resets_with<F>(force: bool, fetch_fn: F, now_override: Option<f64>) -> Value
where
    F: Fn(&str, f64) -> Result<String, String> + Sync,
{
    fetch_multi_source_resets_concurrent(force, fetch_fn, now_override)
}

pub fn fetch_varun_resets(force: bool) -> Value {
    fetch_multi_source_resets_concurrent(force, default_fetch_text, None)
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
    let mut hits_by_email = HashMap::new();
    for (em, acct) in raw_accts {
        if let Some(hit) = find_observed_reset_hit(acct, announced_s) {
            let hms = hit
                .get("hit_ms")
                .and_then(|v| v.as_i64())
                .unwrap_or(announced_ms);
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
                "已应用全局 Reset 推算（保留原周刷时间），切号登录将自动校准".to_string(),
            )
        } else if last_seen_s >= effective_s
            || (!reset_id.is_empty() && grs_id == reset_id && grs_verified)
            || hit.is_some()
        {
            cnt_verified += 1;
            let r = if let Some(ref h) = hit {
                let early = h.get("early_sec").and_then(|v| v.as_i64()).unwrap_or(0);
                if early >= 60 {
                    format!("实测捕捉 Reset 跳变（早于公告约 {}m）", early / 60)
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
                    "最后活跃早于全局 Reset 且停留在旧周限锁定，可扩散解除（保留原周刷时间）"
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
    resets
        .first()
        .or_else(|| official.get("latest").filter(|v| v.is_object()))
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
    let selected = pick_reset_item(&official, reset_id)
        .cloned()
        .unwrap_or(Value::Null);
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

pub fn read_cached_reset_badge(now: f64) -> Value {
    let cp = reset_cache_path();
    let Ok(raw) = fs::read_to_string(&cp) else {
        return json!({"has_new_reset": false, "checked_at_ms": 0, "latest_id": ""});
    };
    let Ok(cached) = serde_json::from_str::<Value>(&raw) else {
        return json!({"has_new_reset": false, "checked_at_ms": 0, "latest_id": ""});
    };
    let fetched_at = cached.get("fetched_at").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let latest = cached.get("latest").unwrap_or(&Value::Null);
    let latest_id = latest.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let st = load_state();
    let needs = if latest.is_object() {
        let aud = audit_accounts_against_reset(&st, latest, now);
        aud.get("counts")
            .and_then(|c| c.get("needs_propagation"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0)
    } else {
        0
    };
    json!({
        "has_new_reset": needs > 0,
        "needs_propagation": needs,
        "latest_id": latest_id,
        "checked_at_ms": (fetched_at * 1000.0).round() as i64,
        "stale": (now - fetched_at) > 7200.0,
    })
}

pub fn maybe_silent_reset_check() {
    let st = load_state();
    let auto_chk = st
        .get("config")
        .and_then(|c| c.get("auto_reset_check"))
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    if !auto_chk {
        return;
    }
    let badge = read_cached_reset_badge(now_epoch());
    if badge.get("stale").and_then(|v| v.as_bool()).unwrap_or(true) {
        let _ = fetch_varun_resets(false);
    }
}

pub fn propagate_reset_selective(
    reset_id: &str,
    force_fetch: bool,
    only_emails: Option<&[String]>,
) -> Value {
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
    let rtype = selected
        .get("reset_type")
        .and_then(|v| v.as_str())
        .unwrap_or("regular")
        .to_ascii_lowercase();
    let scoped_models: Vec<String> = selected
        .get("models")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_ascii_lowercase()))
                .collect()
        })
        .unwrap_or_default();
    let matches_all_gemini = scoped_models.is_empty()
        || scoped_models
            .iter()
            .any(|m| m.contains("all") || m == "gemini" || m.contains("all models"));

    if rtype == "banked" {
        return json!({
            "ok": true,
            "applied_count": 0,
            "reset_id": rid,
            "message": "该次公告属于备用重置券（banked），不会自动改写全部账号剩余额度；请切号实测领取。",
            "snapshot": get_snapshot(&load_state(), Some(now)),
            "official": official,
            "audit": audit_accounts_against_reset(&load_state(), &selected, now),
        });
    }

    let filter_set: Option<std::collections::HashSet<String>> = only_emails.and_then(|list| {
        let clean: std::collections::HashSet<String> = list
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if clean.is_empty() {
            None
        } else {
            Some(clean)
        }
    });

    let (applied, snapshot, audit) = {
        let _g = state_lock();
        let mut st = load_state();
        let audit_before = audit_accounts_against_reset(&st, &selected, now);
        let need_emails: Vec<String> = audit_before["accounts"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter(|r| r["correlation_state"] == "needs_propagation")
                    .filter_map(|r| r["email"].as_str().map(String::from))
                    .filter(|em| filter_set.as_ref().map(|fs| fs.contains(em)).unwrap_or(true))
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
                        for (fk, fam) in fams.iter_mut() {
                            let fk_low = fk.to_ascii_lowercase();
                            let hit_model = matches_all_gemini
                                || scoped_models.iter().any(|m| fk_low.contains(m));
                            if !hit_model {
                                continue;
                            }
                            if let Some(fo) = fam.as_object_mut() {
                                fo.insert("fraction".into(), json!(1.0));
                                fo.insert("reset".into(), json!(0.0));
                                fo.insert("window".into(), json!("5h"));
                                fo.insert("updated".into(), json!(now));
                            }
                        }
                    }
                }

                // Preserve existing weekly_info.reset timestamp unchanged per Antigravity's Dec 2026 reset system.
                if let Some(wi) = acct.get_mut("weekly_info").and_then(|v| v.as_object_mut()) {
                    let wf = wi.get("fraction").and_then(|v| v.as_f64()).unwrap_or(1.0);
                    if wf <= WEEKLY_LIMIT_FRACTION && matches_all_gemini {
                        wi.insert("fraction".into(), json!(1.0));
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
                        "preserves_weekly_clock": true,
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
        "applied_count": applied,
        "reset_id": rid,
        "message": if applied > 0 {
            format!("已将全局 Reset 推算应用到 {applied} 个历史账号（已保留原有每周刷新时间，切号登录将自动实测校准）")
        } else {
            "全部账号已同步至最新 Reset 状态，无需扩散".to_string()
        },
        "snapshot": snapshot,
        "official": official,
        "audit": audit,
    })
}

#[cfg(test)]
pub fn propagate_reset_to_all(reset_id: &str, force_fetch: bool) -> Value {
    propagate_reset_selective(reset_id, force_fetch, None)
}

pub fn revert_reset_propagation_selective(reset_id: &str, only_emails: Option<&[String]>) -> Value {
    let now = now_epoch();
    let official = fetch_varun_resets(false);
    let target_rid = reset_id.trim();
    let filter_set: Option<std::collections::HashSet<String>> = only_emails.and_then(|list| {
        let clean: std::collections::HashSet<String> = list
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if clean.is_empty() {
            None
        } else {
            Some(clean)
        }
    });

    let (reverted, snapshot, audit) = {
        let _g = state_lock();
        let mut st = load_state();
        let mut reverted_count = 0usize;

        if let Some(accts) = st.get_mut("accounts").and_then(|v| v.as_object_mut()) {
            for (em, acct) in accts.iter_mut() {
                if let Some(ref fs) = filter_set {
                    if !fs.contains(em) {
                        continue;
                    }
                }
                let Some(obj) = acct.as_object_mut() else {
                    continue;
                };
                let Some(grs) = obj.get("global_reset_sync").cloned() else {
                    continue;
                };
                if grs
                    .get("verified_live")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                {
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
        let sel = pick_reset_item(&official, target_rid)
            .cloned()
            .unwrap_or(Value::Null);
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
pub fn revert_reset_propagation(reset_id: &str) -> Value {
    revert_reset_propagation_selective(reset_id, None)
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

    const SAMPLE_RADARULTRA_ATOM: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <entry>
    <id>tag:github.com,2008:Repository/1483610752/codex-confirmed-2026-12-19</id>
    <updated>2026-12-19T12:00:00Z</updated>
    <link rel="alternate" type="text/html" href="https://github.com/radarultra/usage-limit-resets/releases/tag/codex-confirmed-2026-12-19"/>
    <title>Codex · Hard reset confirmed · Dec 19, 2026</title>
    <content type="html">&lt;blockquote&gt;&lt;p&gt;Codex reset&lt;/p&gt;&lt;p&gt;— @thsottiaux · Dec 19, 2026, 11:55 UTC · &lt;a href="https://x.com/thsottiaux/status/2134000000000000000"&gt;Original post&lt;/a&gt;&lt;/p&gt;&lt;/blockquote&gt;</content>
  </entry>
  <entry>
    <id>tag:github.com,2008:Repository/1483610752/antigravity-confirmed-2026-12-24</id>
    <updated>2026-12-24T22:52:25Z</updated>
    <link rel="alternate" type="text/html" href="https://github.com/radarultra/usage-limit-resets/releases/tag/antigravity-confirmed-2026-12-24"/>
    <title>Antigravity usage limit · Hard reset confirmed · Dec 24, 2026</title>
    <content type="html">&lt;p&gt;&lt;strong&gt;Hard reset confirmed.&lt;/strong&gt;&lt;/p&gt;&lt;blockquote&gt;&lt;p&gt;Santa is in town with gifts, resetting Gemini quota on Antigravity. We&amp;#39;ve changed the reset system so your weekly refresh time is unchanged.&lt;/p&gt;&lt;p&gt;— @_mohansolo · Dec 24, 2026, 22:51 UTC · &lt;a href="https://x.com/_mohansolo/status/2136233307503525904"&gt;Original post&lt;/a&gt;&lt;/p&gt;&lt;/blockquote&gt;</content>
  </entry>
  <entry>
    <id>tag:github.com,2008:Repository/1483610752/antigravity-upcoming-2026-12-31</id>
    <updated>2026-12-25T01:00:00Z</updated>
    <link rel="alternate" type="text/html" href="https://github.com/radarultra/usage-limit-resets/releases/tag/antigravity-upcoming-2026-12-31"/>
    <title>Antigravity · Upcoming reset · Dec 31, 2026</title>
    <content type="html">&lt;p&gt;Expected reset soon&lt;/p&gt;</content>
  </entry>
</feed>"#;

    #[test]
    fn test_multi_source_union_dedup_and_filtering() {
        let _lock = crate::storage::tests::ENV_LOCK.lock().unwrap();
        let tmp = env::temp_dir().join(format!("qm_rust_rst_multi_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        env::set_var(DATA_DIR_ENV, &tmp);

        let now = 1798170000.0;
        let res = fetch_varun_resets_with(
            true,
            |url, _| {
                if url == ANTIGRAVITY_RESETS_URL {
                    Ok(json!({
                        "resets": [{
                            "id": "x-2129336314948681895",
                            "tweetId": "2129336314948681895",
                            "timestamp": "2026-12-05T22:05:13.000Z",
                            "authorHandle": "@_mohansolo",
                            "models": ["Gemini"],
                            "url": "https://x.com/_mohansolo/status/2129336314948681895",
                            "quoteText": "Antigravity hit 5M WAU! Resetting Gemini quota!",
                            "textI18n": {"zh-CN": "突破 500 万周活，已重置全员 Gemini 配额！"}
                        }]
                    })
                    .to_string())
                } else if url == RADARULTRA_ATOM_URL {
                    // Only RadarUltra has the newest Christmas reset (proves zero-miss union!)
                    Ok(SAMPLE_RADARULTRA_ATOM.to_string())
                } else if url == GEMINIRESET_APP_URL {
                    Ok(json!({
                        "events": [
                            {
                                "id": "2136233307503525904",
                                "scope": "antigravity",
                                "kind": "quota_reset",
                                "author": "@_mohansolo",
                                "source": "https://x.com/_mohansolo/status/2136233307503525904",
                                "announcedAt": "2026-12-24T22:51:24.000Z",
                                "quote": "Santa is in town with gifts, resetting Gemini quota on Antigravity. We've changed the reset system so your weekly refresh time is unchanged.",
                                "summary": {"zh": "圣诞全员重置，每周刷新时间保持不变。"}
                            },
                            {
                                "id": "2125641696377712968",
                                "scope": "antigravity",
                                "kind": "policy_change",
                                "author": "@_mohansolo",
                                "source": "https://x.com/_mohansolo/status/2125641696377712968",
                                "announcedAt": "2026-11-25T17:24:07.000Z",
                                "quote": "Neon cache hit rate +4.5%",
                                "summary": {"zh": "缓存效率优化"}
                            }
                        ]
                    })
                    .to_string())
                } else if url == ANTIGRAVITYRESET_ONLINE_URL {
                    Err("timeout".into())
                } else if url.contains("fxtwitter") {
                    Ok(json!({"tweet": {"likes": 11299, "views": 715715}}).to_string())
                } else {
                    Err("unexpected".into())
                }
            },
            Some(now),
        );

        assert_eq!(res["ok"], true);
        assert_eq!(res["cache_version"], CACHE_VERSION);
        assert_eq!(res["sources_summary"]["ok"], 3);
        assert_eq!(res["sources_summary"]["total"], 4);
        assert!(res["warning"].as_str().unwrap().contains("3/4"));
        // Policy change excluded, Codex excluded, Upcoming excluded -> exactly 2 resets!
        assert_eq!(res["total_resets"], 2);
        assert_eq!(res["latest"]["id"], "2136233307503525904");
        assert_eq!(res["latest"]["preserves_weekly_clock"], true);
        assert_eq!(res["latest"]["likes"], 11299);
        assert_eq!(res["latest"]["views"], 715715);
        // Second-level precision from geminireset.app must beat minute-level from RadarUltra Atom
        assert_eq!(res["latest"]["announced_ms"], 1798152684000i64);
        let latest_sources = res["latest"]["sources"].as_array().unwrap();
        assert_eq!(latest_sources.len(), 2);
        assert_eq!(res["status_code"], "FRESH_RESET");
        assert_eq!(res["last_interval_days"], 19.0);

        // Cache hit on fresh v2 cache
        let cached = fetch_varun_resets_with(false, |_, _| Err("should hit cache".into()), Some(now + 10.0));
        assert_eq!(cached["from_cache"], true);

        // Legacy v1 cache must be invalidated automatically
        let cp = reset_cache_path();
        fs::write(&cp, json!({"ok": true, "fetched_at": now + 10.0, "resets": []}).to_string()).unwrap();
        let (hit, stale) = read_cache_if_usable(false, now + 12.0);
        assert!(hit.is_none() && stale.is_none());

        env::remove_var(DATA_DIR_ENV);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_legacy_fallback_and_rss_parser() {
        let _lock = crate::storage::tests::ENV_LOCK.lock().unwrap();
        let tmp = env::temp_dir().join(format!("qm_rust_rst_fb_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        env::set_var(DATA_DIR_ENV, &tmp);

        let now = 1796556000.0;
        let res = fetch_varun_resets_with(
            true,
            |url, _| {
                if url == VARUN_RSS_URL {
                    Ok(SAMPLE_RSS.to_string())
                } else {
                    Err("down".into())
                }
            },
            Some(now),
        );
        assert_eq!(res["ok"], true);
        assert_eq!(res["sources_summary"]["mode"], "legacy_fallback");
        assert_eq!(res["latest"]["id"], "2129336314948681895");

        let parsed_rss = parse_rss_resets(SAMPLE_RSS);
        assert_eq!(parsed_rss.len(), 1);
        assert!(parsed_rss[0]["text_zh"].as_str().unwrap().contains("全体"));

        env::remove_var(DATA_DIR_ENV);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_audit_and_propagate_preserves_weekly_reset_clock() {
        let _lock = crate::storage::tests::ENV_LOCK.lock().unwrap();
        let tmp = env::temp_dir().join(format!("qm_rust_rst_aud_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        env::set_var(DATA_DIR_ENV, &tmp);

        let now = 1798170000.0;
        let ann_s = (now - 3600.0) as i64;
        let orig_wk_reset = now + 2.0 * 86400.0;

        // Seed v2 cache so propagate_reset_to_all runs offline
        let cp = reset_cache_path();
        fs::write(
            &cp,
            json!({
                "ok": true,
                "cache_version": CACHE_VERSION,
                "fetched_at": now,
                "resets": [{"id": "2136233307503525904", "announced_ms": ann_s * 1000}],
                "latest": {"id": "2136233307503525904", "announced_ms": ann_s * 1000}
            })
            .to_string(),
        )
        .unwrap();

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
                    "weekly_info": {"fraction": 0.0, "reset": orig_wk_reset, "updated": now - 86400.0},
                }
            });
            save_state(&st);
        }

        let reset_item = json!({"id": "2136233307503525904", "announced_ms": ann_s * 1000});
        let aud = audit_accounts_against_reset(&load_state(), &reset_item, now);
        assert_eq!(aud["counts"]["verified_reset"], 1);
        assert_eq!(aud["counts"]["needs_propagation"], 1);
        let live_row = aud["accounts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["email"] == "live@example.com")
            .unwrap();
        assert!(!live_row["split_brain"].is_null());

        let prop = propagate_reset_to_all("2136233307503525904", false);
        assert_eq!(prop["ok"], true);
        assert_eq!(prop["applied_count"], 1);
        let st_after = load_state();
        let stale_wi = &st_after["accounts"]["stale@example.com"]["weekly_info"];
        assert_eq!(stale_wi["fraction"], 1.0);
        assert_eq!(stale_wi["estimated"], true);
        assert_eq!(stale_wi["reset"].as_f64().unwrap(), orig_wk_reset);
        assert_eq!(
            st_after["accounts"]["stale@example.com"]["global_reset_sync"]["preserves_weekly_clock"],
            true
        );

        let rev = revert_reset_propagation("2136233307503525904");
        assert_eq!(rev["reverted_count"], 1);
        let st_rev = load_state();
        assert_eq!(
            st_rev["accounts"]["stale@example.com"]["weekly_info"]["fraction"],
            0.0
        );
        assert_eq!(
            st_rev["accounts"]["stale@example.com"]["weekly_info"]["reset"]
                .as_f64()
                .unwrap(),
            orig_wk_reset
        );

        env::remove_var(DATA_DIR_ENV);
        let _ = fs::remove_dir_all(&tmp);
    }
}
