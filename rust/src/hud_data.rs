use crate::analytics::get_snapshot;
use crate::cache_diag::{
    calc_step_usd_micros, canonical_model_id, load_conversation_titles_cached,
    resolve_pricing_mode,
};
use crate::storage::{get_data_dir, load_state_arc};
use crate::token_log::transcript_roots;
use chrono::{DateTime, Datelike, Local, TimeZone};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const WEEKLY_LIMIT_THRESHOLD: f64 = 0.05;

#[allow(dead_code)]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HudMiniAccount {
    pub name: String,
    pub is_current: bool,
    pub usable: bool,
    pub week_locked: bool,
    pub frac_5h: Option<f64>,
    pub frac_1w: Option<f64>,
    pub reset_5h_ms: i64,
    pub reset_1w_ms: i64,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HudQuota {
    pub connected: bool,
    pub status_state: String,
    pub agy_has_update: bool,
    pub account_name: String,
    pub ready_accounts: usize,
    pub total_accounts: usize,
    pub recommended_name: String,
    pub frac_5h: Option<f64>,
    pub reset_5h_ms: i64,
    pub done_5h: bool,
    pub week_locked: bool,
    pub frac_1w: Option<f64>,
    pub reset_1w_ms: i64,
    pub burn_rate_per_hour: Option<f64>,
    pub eta_deplete_ms: Option<i64>,
    pub other_accounts: Vec<HudMiniAccount>,
    pub pool_tags: Vec<String>,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HudConv {
    pub cid: String,
    pub title: String,
    pub is_side: bool,
    pub parent_cid: String,
    pub is_running: bool,
    pub is_post_compact: bool,
    pub matched_window: bool,
    pub last_activity_ms: i64,
    pub model_raw: String,
    pub model_label: String,
    pub ctx_used: i64,
    pub ctx_limit: i64,
    pub ctx_pct: f64,
    pub latest_input: i64,
    pub latest_cache_read: i64,
    pub latest_output: i64,
    pub sum_input: i64,
    pub sum_cache_read: i64,
    pub sum_output: i64,
    pub sum_total: i64,
    pub cache_hit_pct: f64,
    pub turn_count: usize,
    pub step_count: usize,
    pub compaction_count: usize,
    pub est_usd: f64,
    pub latest_tps: f64,
    pub avg_tps: f64,
    pub peak_tps: f64,
    pub latest_duration_s: f64,
    pub recent_ctx_tokens: Vec<i64>,
    pub recent_ctx_series: Vec<f64>,
    pub recent_tps_series: Vec<(f64, i64)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HudToday {
    pub conv_count: usize,
    pub sum_input: i64,
    pub sum_cache_read: i64,
    pub sum_output: i64,
    pub sum_total: i64,
    pub cache_hit_pct: f64,
    pub est_usd: f64,
    pub saved_usd: f64,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HudSnapshot {
    pub now_ms: i64,
    pub updated_hms: String,
    pub theme_dark: bool,
    pub privacy_mode: bool,
    pub minimized: bool,
    pub offset_right: i32,
    pub offset_top: i32,
    pub ctx_scale: String,
    pub side_follow: bool,
    pub compact_idle: bool,
    pub avoid_plugin_page: bool,
    pub pill_items: Vec<String>,
    pub quota: HudQuota,
    pub conv: HudConv,
    pub sides: Vec<HudConv>,
    pub today: HudToday,
}

pub const HUD_PILL_ORDER: &[&str] = &["q5", "q1", "ctx", "tps", "io", "eta", "next"];

pub fn sanitize_pill_items(raw: Option<&Value>) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(arr) = raw.and_then(|v| v.as_array()) {
        for &k in HUD_PILL_ORDER {
            if arr.iter().any(|x| x.as_str() == Some(k)) {
                out.push(k.to_string());
            }
        }
    }
    if out.is_empty() {
        out = vec!["q5", "q1", "ctx", "tps", "io"]
            .into_iter()
            .map(String::from)
            .collect();
    }
    out
}

#[cfg(windows)]
pub fn read_windows_apps_light_theme() -> Option<bool> {
    #[link(name = "advapi32")]
    extern "system" {
        fn RegOpenKeyExW(
            hKey: isize,
            lpSubKey: *const u16,
            ulOptions: u32,
            samDesired: u32,
            phkResult: *mut isize,
        ) -> i32;
        fn RegQueryValueExW(
            hKey: isize,
            lpValueName: *const u16,
            lpReserved: *mut u32,
            lpType: *mut u32,
            lpData: *mut u8,
            lpcbData: *mut u32,
        ) -> i32;
        fn RegCloseKey(hKey: isize) -> i32;
    }
    const HKEY_CURRENT_USER: isize = -0x7fff_ffff_isize;
    const KEY_READ: u32 = 0x20019;
    let to_w = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    unsafe {
        let sub = to_w(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
        let mut hkey: isize = 0;
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return None;
        }
        let name = to_w("AppsUseLightTheme");
        let mut val: u32 = 0;
        let mut len: u32 = std::mem::size_of::<u32>() as u32;
        let mut ty: u32 = 0;
        let rc = RegQueryValueExW(
            hkey,
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut ty,
            (&mut val as *mut u32).cast::<u8>(),
            &mut len,
        );
        RegCloseKey(hkey);
        if rc == 0 {
            Some(val != 0)
        } else {
            None
        }
    }
}

#[cfg(not(windows))]
pub fn read_windows_apps_light_theme() -> Option<bool> {
    None
}

impl HudSnapshot {
    pub fn apply_ctx_scale(&mut self, ctx_scale: &str) {
        self.ctx_scale = if ctx_scale == "1m" {
            "1m".to_string()
        } else {
            "500k".to_string()
        };
        let scale_str = self.ctx_scale.clone();
        self.conv.apply_ctx_scale(&scale_str);
        for s in &mut self.sides {
            s.apply_ctx_scale(&scale_str);
        }
    }

    pub fn has_pill_item(&self, key: &str) -> bool {
        if self.pill_items.is_empty() {
            return true;
        }
        self.pill_items.iter().any(|k| k == key)
    }

    pub fn has_same_display_as(&self, other: &HudSnapshot, include_hms: bool) -> bool {
        if include_hms && self.updated_hms != other.updated_hms {
            return false;
        }
        self.theme_dark == other.theme_dark
            && self.privacy_mode == other.privacy_mode
            && self.minimized == other.minimized
            && self.offset_right == other.offset_right
            && self.offset_top == other.offset_top
            && self.ctx_scale == other.ctx_scale
            && self.side_follow == other.side_follow
            && self.compact_idle == other.compact_idle
            && self.avoid_plugin_page == other.avoid_plugin_page
            && self.pill_items == other.pill_items
            && self.quota == other.quota
            && self.conv == other.conv
            && self.sides == other.sides
            && self.today == other.today
    }

    pub fn toggle_pill_item(&mut self, key: &str) -> bool {
        if !HUD_PILL_ORDER.contains(&key) {
            return false;
        }
        if self.pill_items.is_empty() {
            self.pill_items = HUD_PILL_ORDER.iter().map(|s| (*s).to_string()).collect();
        }
        let exists = self.pill_items.iter().any(|k| k == key);
        if exists {
            if self.pill_items.len() <= 1 {
                return false;
            }
            self.pill_items.retain(|k| k != key);
        } else {
            let mut next = Vec::new();
            for &k in HUD_PILL_ORDER {
                if k == key || self.pill_items.iter().any(|x| x == k) {
                    next.push(k.to_string());
                }
            }
            self.pill_items = next;
        }
        true
    }
}

#[derive(Deserialize)]
struct TranscriptStep {
    #[serde(default, rename = "type")]
    step_type: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    content: String,
    #[serde(default)]
    input_tokens: Option<i64>,
    #[serde(default)]
    cache_read_tokens: Option<i64>,
    #[serde(default)]
    output_tokens: Option<i64>,
}

fn is_compaction_step(st: &TranscriptStep) -> bool {
    if st.step_type == "CONTEXT_COMPACTION" {
        return true;
    }
    if st.step_type == "CHECKPOINT" {
        let low = st.content.to_ascii_lowercase();
        if low.contains("browser session checkpoint") {
            return false;
        }
        return low.contains("resuming from a compaction")
            || low.contains("compaction")
            || st.output_tokens.unwrap_or(0) > 0;
    }
    false
}

fn estimate_post_compact_overhead(
    first_planner_ctx: Option<i64>,
    last_compact_overhead: Option<i64>,
) -> i64 {
    if let Some(ov) = last_compact_overhead {
        return ov.clamp(8_000, 120_000);
    }
    if let Some(fc) = first_planner_ctx {
        if fc < 120_000 {
            return (fc + 8_000).clamp(20_000, 65_000);
        }
    }
    40_000
}

#[derive(Clone)]
struct CachedConvParse {
    path: PathBuf,
    mtime_ms: u64,
    size: u64,
    eff_mode: &'static str,
    conv: HudConv,
}

fn conv_parse_cache() -> &'static Mutex<HashMap<String, CachedConvParse>> {
    static C: OnceLock<Mutex<HashMap<String, CachedConvParse>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn model_context_limit(model_raw: &str) -> i64 {
    let low = model_raw.trim().to_ascii_lowercase();
    if low.contains("2m") {
        return 2_000_000;
    }
    if low.contains("1m")
        || low.contains("gemini")
        || low.contains("orchestrator")
        || low.is_empty()
    {
        return 1_000_000;
    }
    if low.contains("claude") || low.contains("sonnet") || low.contains("opus") {
        return 200_000;
    }
    if low.contains("gpt-5") || low.contains("o3") || low.contains("o4") {
        return 400_000;
    }
    200_000
}

pub fn effective_ctx_limit(model_raw: &str, ctx_scale: &str) -> i64 {
    let native = model_context_limit(model_raw);
    if ctx_scale == "500k" {
        native.min(500_000)
    } else {
        native
    }
}

impl HudConv {
    pub fn apply_ctx_scale(&mut self, ctx_scale: &str) {
        let limit = effective_ctx_limit(&self.model_raw, ctx_scale).max(1);
        self.ctx_limit = limit;
        self.ctx_pct = ((self.ctx_used as f64) / (limit as f64) * 100.0).clamp(0.0, 100.0);
        if !self.recent_ctx_tokens.is_empty() {
            self.recent_ctx_series = self
                .recent_ctx_tokens
                .iter()
                .map(|t| ((*t as f64) / (limit as f64) * 100.0).clamp(0.0, 100.0))
                .collect();
        }
    }
}

pub fn pretty_model_label(model_raw: &str) -> String {
    let raw = model_raw.trim();
    if raw.is_empty() {
        return "Gemini".to_string();
    }
    let low = raw.to_ascii_lowercase();
    let tier = if low.ends_with("-xhigh") || low.ends_with("-extra-high") {
        " (xHigh)"
    } else if low.ends_with("-high") {
        " (High)"
    } else if low.ends_with("-medium") {
        " (Med)"
    } else if low.ends_with("-low") {
        " (Low)"
    } else {
        ""
    };
    let canon = canonical_model_id(raw);
    let base = match canon.as_str() {
        "gemini-4-helium" => "Gemini 4 Helium".to_string(),
        "gemini-helium" => "Gemini Helium".to_string(),
        "orchestrator-helium" => "Orchestrator (Helium)".to_string(),
        "gemini-4-neon" => "Gemini 4 Neon".to_string(),
        "orchestrator-neon" => "Orchestrator (Neon)".to_string(),
        "gemini-4-carbon" => "Gemini 4 Carbon".to_string(),
        "orchestrator-carbon" => "Orchestrator (Carbon)".to_string(),
        "gemini-4-hydrogen" => "Gemini 4 Hydrogen".to_string(),
        "orchestrator-hydrogen" => "Orchestrator (Hydrogen)".to_string(),
        "gemini-4-argon" => "Gemini 4 Argon".to_string(),
        "orchestrator-argon" => "Orchestrator (Argon)".to_string(),
        "gemini-3.8-pro" => "Gemini 3.8 Pro".to_string(),
        "gemini-3.8-flash" => "Gemini 3.8 Flash".to_string(),
        "gemini-2.5-pro" => "Gemini 2.5 Pro".to_string(),
        "gemini-2.5-flash" => "Gemini 2.5 Flash".to_string(),
        other => other
            .split('-')
            .map(|part| {
                let mut ch = part.chars();
                match ch.next() {
                    Some(c) => format!("{}{}", c.to_uppercase(), ch.as_str()),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" "),
    };
    format!("{base}{tier}")
}

fn clean_window_title(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    // Strip leading conversation-monitor status emojis and whitespace
    loop {
        let trimmed = s
            .trim_start_matches(|c: char| {
                c.is_whitespace()
                    || matches!(
                        c,
                        '🟢' | '🔵' | '🟡' | '🔴' | '⚡' | '●' | '•' | '·' | '⏳' | '✅'
                    )
            })
            .to_string();
        if trimmed.len() == s.len() {
            break;
        }
        s = trimmed;
    }
    // Strip common Antigravity suffixes & side prefixes
    for pre in ["Side Question:", "Side Question："] {
        if let Some(tail) = s.strip_prefix(pre) {
            s = tail.trim().to_string();
        }
    }
    for suf in [" - Antigravity", " — Antigravity", " | Antigravity"] {
        if let Some(head) = s.strip_suffix(suf) {
            s = head.trim().to_string();
        }
    }
    s.trim_end_matches(&['.', '…'][..]).trim().to_string()
}

#[derive(Default)]
struct TrajRelations {
    is_side: HashSet<String>,
    side_to_parent: HashMap<String, String>,
    parent_to_sides: HashMap<String, Vec<String>>,
    titles: HashMap<String, String>,
    running: HashSet<String>,
    mod_ms: HashMap<String, i64>,
    view_ms: HashMap<String, i64>,
}

#[cfg(test)]
fn parse_iso_ms(s: &str) -> i64 {
    DateTime::parse_from_rfc3339(s.trim())
        .ok()
        .map(|dt| dt.timestamp_millis())
        .unwrap_or(0)
}

#[cfg(test)]
fn extract_traj_relations(trajs: &HashMap<String, Value>) -> TrajRelations {
    let mut rel = TrajRelations::default();
    for (cid, v) in trajs {
        let Some(obj) = v.as_object() else {
            continue;
        };
        if obj.get("trajectoryType").and_then(|x| x.as_str())
            == Some("CORTEX_TRAJECTORY_TYPE_SIDE_QUESTION")
        {
            rel.is_side.insert(cid.clone());
        }
        if obj.get("status").and_then(|x| x.as_str()) == Some("CASCADE_RUN_STATUS_RUNNING") {
            rel.running.insert(cid.clone());
        }
        let m_ms = obj
            .get("lastModifiedTime")
            .and_then(|x| x.as_str())
            .map(parse_iso_ms)
            .unwrap_or(0)
            .max(
                obj.get("createdTime")
                    .and_then(|x| x.as_str())
                    .map(parse_iso_ms)
                    .unwrap_or(0),
            );
        if m_ms > 0 {
            rel.mod_ms.insert(cid.clone(), m_ms);
        }
        if let Some(ann) = obj.get("annotations").and_then(|x| x.as_object()) {
            let v_ms = ann
                .get("lastUserViewTime")
                .and_then(|x| x.as_str())
                .map(parse_iso_ms)
                .unwrap_or(0);
            if v_ms > 0 {
                rel.view_ms.insert(cid.clone(), v_ms);
            }
            if let Some(t) = ann
                .get("title")
                .and_then(|x| x.as_str())
                .or_else(|| obj.get("summary").and_then(|x| x.as_str()))
            {
                let tc = clean_window_title(t);
                if !tc.is_empty() {
                    rel.titles.entry(cid.clone()).or_insert(tc);
                }
            }
            let mut side_ids: Vec<String> = Vec::new();
            if let Some(arr) = ann.get("sideQuestionCascadeIds").and_then(|x| x.as_array()) {
                for item in arr {
                    if let Some(s) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        side_ids.push(s.to_string());
                    }
                }
            } else if let Some(s) = ann
                .get("sideQuestionCascadeIds")
                .and_then(|x| x.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                side_ids.push(s.to_string());
            }
            if let Some(sq_titles) = ann.get("sideQuestionTitles").and_then(|x| x.as_object()) {
                for (sid, tv) in sq_titles {
                    let s_id = sid.trim();
                    if s_id.is_empty() {
                        continue;
                    }
                    if !side_ids.iter().any(|x| x == s_id) {
                        side_ids.push(s_id.to_string());
                    }
                    if let Some(ts) = tv.as_str().map(clean_window_title).filter(|x| !x.is_empty()) {
                        rel.titles.insert(s_id.to_string(), ts);
                    }
                }
            }
            if !side_ids.is_empty() {
                let entry = rel.parent_to_sides.entry(cid.clone()).or_default();
                for sid in side_ids {
                    rel.is_side.insert(sid.clone());
                    rel.side_to_parent.insert(sid.clone(), cid.clone());
                    if !entry.iter().any(|x| x == &sid) {
                        entry.push(sid);
                    }
                }
            }
        } else if let Some(sum) = obj.get("summary").and_then(|x| x.as_str()) {
            let tc = clean_window_title(sum);
            if !tc.is_empty() {
                rel.titles.entry(cid.clone()).or_insert(tc);
            }
        }
    }
    rel
}

/// Unescape protobuf text-format string literal (UTF-8 octal escapes + `\"` / `\\`).
fn unescape_pbtxt_str(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'n' => {
                    out.push(b'\n');
                    i += 2;
                }
                b'r' => {
                    out.push(b'\r');
                    i += 2;
                }
                b't' => {
                    out.push(b'\t');
                    i += 2;
                }
                b'"' => {
                    out.push(b'"');
                    i += 2;
                }
                b'\\' => {
                    out.push(b'\\');
                    i += 2;
                }
                c if (b'0'..=b'7').contains(&c) => {
                    let mut val: u32 = 0;
                    let mut n = 0;
                    let mut j = i + 1;
                    while j < bytes.len() && n < 3 && (b'0'..=b'7').contains(&bytes[j]) {
                        val = (val << 3) | ((bytes[j] - b'0') as u32);
                        j += 1;
                        n += 1;
                    }
                    out.push((val & 0xFF) as u8);
                    i = j;
                }
                other => {
                    out.push(other);
                    i += 2;
                }
            }
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_pbtxt_quoted_after(s: &str, key: &str) -> Vec<String> {
    let mut results = Vec::new();
    let mut rest = s;
    while let Some(pos) = rest.find(key) {
        rest = &rest[pos + key.len()..];
        let mut end = 0usize;
        let b = rest.as_bytes();
        while end < b.len() {
            if b[end] == b'\\' {
                end += 2;
                continue;
            }
            if b[end] == b'"' {
                break;
            }
            end += 1;
        }
        if end < b.len() {
            results.push(unescape_pbtxt_str(&rest[..end]));
            rest = &rest[end + 1..];
        } else {
            break;
        }
    }
    results
}

const ANN_RESCAN_TTL: Duration = Duration::from_secs(30);
const COMPACT_SCAN_TTL: Duration = Duration::from_secs(30);

#[derive(Clone, Default)]
struct ParsedAnnotation {
    title: Option<String>,
    view_ms: Option<i64>,
    side_ids: Vec<String>,
    side_titles: Vec<(String, String)>,
}

struct CachedAnnFile {
    mtime: Option<SystemTime>,
    size: u64,
    cid: String,
    parsed: ParsedAnnotation,
}

struct CachedAnnDir {
    dir_mtime: Option<SystemTime>,
    last_scan: Instant,
    files: HashMap<PathBuf, CachedAnnFile>,
}

fn ann_cache() -> &'static Mutex<HashMap<PathBuf, CachedAnnDir>> {
    static C: OnceLock<Mutex<HashMap<PathBuf, CachedAnnDir>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

fn parse_pbtxt_annotation_entry(raw: &str) -> ParsedAnnotation {
    let mut out = ParsedAnnotation::default();
    if let Some(t) = parse_pbtxt_quoted_after(raw, "title:\"").into_iter().next() {
        let tc = clean_window_title(&t);
        if !tc.is_empty() {
            out.title = Some(tc);
        }
    }
    if let Some(pos) = raw.find("last_user_view_time:{") {
        let slice = &raw[pos..raw.len().min(pos + 96)];
        if let Some(sp) = slice.find("seconds:") {
            let digits: String = slice[sp + 8..]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(sec) = digits.parse::<i64>() {
                if sec > 0 {
                    out.view_ms = Some(sec * 1000);
                }
            }
        }
    }
    let mut side_ids = parse_pbtxt_quoted_after(raw, "side_question_cascade_ids:\"");
    let mut rest = raw;
    while let Some(pos) = rest.find("side_question_titles:{") {
        rest = &rest[pos + 22..];
        let block = match rest.find('}') {
            Some(e) => {
                let b = &rest[..e];
                rest = &rest[e + 1..];
                b
            }
            None => break,
        };
        let sid = parse_pbtxt_quoted_after(block, "key:\"")
            .into_iter()
            .next()
            .unwrap_or_default();
        let sval = parse_pbtxt_quoted_after(block, "value:\"")
            .into_iter()
            .next()
            .unwrap_or_default();
        if !sid.is_empty() {
            if !side_ids.iter().any(|x| x == &sid) {
                side_ids.push(sid.clone());
            }
            let tc = clean_window_title(&sval);
            if !tc.is_empty() {
                out.side_titles.push((sid, tc));
            }
        }
    }
    out.side_ids = side_ids;
    out
}

fn merge_annotation_into(cid: &str, ann: &ParsedAnnotation, rel: &mut TrajRelations) {
    if let Some(ref tc) = ann.title {
        rel.titles.entry(cid.to_string()).or_insert_with(|| tc.clone());
    }
    if let Some(vms) = ann.view_ms {
        rel.view_ms.insert(cid.to_string(), vms);
    }
    for (sid, tc) in &ann.side_titles {
        rel.titles.insert(sid.clone(), tc.clone());
    }
    if !ann.side_ids.is_empty() {
        let entry = rel.parent_to_sides.entry(cid.to_string()).or_default();
        for sid in &ann.side_ids {
            rel.is_side.insert(sid.clone());
            rel.side_to_parent.insert(sid.clone(), cid.to_string());
            if !entry.iter().any(|x| x == sid) {
                entry.push(sid.clone());
            }
        }
    }
}

/// Pure local-disk reader for `~/.gemini/antigravity/annotations/*.pbtxt` (zero private LS RPCs).
/// Uses dir mtime + per-file `(mtime, size)` cache with a 15s safety re-stat so steady-state polls
/// perform ~2 metadata checks instead of re-reading every `.pbtxt` file.
fn load_local_annotation_relations(
    tx_map: &HashMap<String, (PathBuf, f64)>,
    now_ms: i64,
    active_main_cid: Option<&str>,
) -> TrajRelations {
    let mut rel = TrajRelations::default();
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));

    if let Ok(mut cache) = ann_cache().lock() {
        for sub in ["antigravity", "antigravity-ide"] {
            let ann_dir = home.join(".gemini").join(sub).join("annotations");
            let dir_meta = fs::metadata(&ann_dir).ok();
            let Some(dm) = dir_meta else {
                cache.remove(&ann_dir);
                continue;
            };
            let dir_mtime = dm.modified().ok();
            let need_rescan = match cache.get(&ann_dir) {
                Some(cd) => {
                    cd.dir_mtime != dir_mtime || cd.last_scan.elapsed() >= ANN_RESCAN_TTL
                }
                None => true,
            };

            if need_rescan {
                let mut next_files: HashMap<PathBuf, CachedAnnFile> = HashMap::new();
                let prev_files = cache.remove(&ann_dir).map(|c| c.files).unwrap_or_default();
                if let Ok(rd) = fs::read_dir(&ann_dir) {
                    for entry in rd.flatten() {
                        let path = entry.path();
                        if path.extension().and_then(|e| e.to_str()) != Some("pbtxt") {
                            continue;
                        }
                        let Some(cid) = path
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .map(|s| s.to_string())
                        else {
                            continue;
                        };
                        if cid.is_empty() {
                            continue;
                        }
                        let Ok(meta) = entry.metadata().or_else(|_| fs::metadata(&path)) else {
                            continue;
                        };
                        let mtime = meta.modified().ok();
                        let size = meta.len();
                        if let Some(prev) = prev_files.get(&path) {
                            if prev.mtime == mtime && prev.size == size {
                                next_files.insert(
                                    path,
                                    CachedAnnFile {
                                        mtime,
                                        size,
                                        cid: prev.cid.clone(),
                                        parsed: prev.parsed.clone(),
                                    },
                                );
                                continue;
                            }
                        }
                        if let Ok(raw) = fs::read_to_string(&path) {
                            next_files.insert(
                                path,
                                CachedAnnFile {
                                    mtime,
                                    size,
                                    cid,
                                    parsed: parse_pbtxt_annotation_entry(&raw),
                                },
                            );
                        }
                    }
                }
                cache.insert(
                    ann_dir.clone(),
                    CachedAnnDir {
                        dir_mtime,
                        last_scan: Instant::now(),
                        files: next_files,
                    },
                );
            } else if let Some(mc) = active_main_cid.map(str::trim).filter(|s| !s.is_empty()) {
                // NTFS does not always bump parent dir_mtime when an existing .pbtxt is edited in place;
                // directly stat the active conversation's annotation file so new /btw side chats appear immediately.
                let active_path = ann_dir.join(format!("{mc}.pbtxt"));
                if let Ok(meta) = fs::metadata(&active_path) {
                    let mtime = meta.modified().ok();
                    let size = meta.len();
                    if let Some(cd) = cache.get_mut(&ann_dir) {
                        let unchanged = cd
                            .files
                            .get(&active_path)
                            .is_some_and(|prev| prev.mtime == mtime && prev.size == size);
                        if !unchanged {
                            if let Ok(raw) = fs::read_to_string(&active_path) {
                                cd.files.insert(
                                    active_path,
                                    CachedAnnFile {
                                        mtime,
                                        size,
                                        cid: mc.to_string(),
                                        parsed: parse_pbtxt_annotation_entry(&raw),
                                    },
                                );
                            }
                        }
                    }
                }
            }

            if let Some(cd) = cache.get(&ann_dir) {
                for f in cd.files.values() {
                    merge_annotation_into(&f.cid, &f.parsed, &mut rel);
                }
            }
        }
    }

    for (cid, (_p, mtime_sec)) in tx_map {
        let m_ms = (*mtime_sec * 1000.0) as i64;
        if m_ms > 0 {
            rel.mod_ms.insert(cid.clone(), m_ms);
            // Treat a transcript written within the last 12 seconds as actively running locally
            if now_ms > 0 && now_ms.saturating_sub(m_ms) <= 12_000 {
                rel.running.insert(cid.clone());
            }
        }
    }
    rel
}

fn is_generic_title(clean: &str) -> bool {
    let head = clean.split(" - ").next().unwrap_or(clean).trim();
    let low = head.to_ascii_lowercase();
    clean.chars().count() < 3
        || matches!(
            low.as_str(),
            "antigravity"
                | "settings"
                | "plugins"
                | "automations"
                | "new conversation"
                | "额度监控"
                | "token 热力图"
                | "对话状态监控"
                | "插件"
                | "设置"
                | "自动化"
                | "新建对话"
        )
}

fn parse_iso_sec(s: &str) -> Option<f64> {
    if s.is_empty() {
        return None;
    }
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|dt| dt.timestamp() as f64 + (dt.timestamp_subsec_millis() as f64) / 1000.0)
}

fn parse_transcript_conv(
    cid: &str,
    path: &Path,
    title: &str,
    eff_mode: &'static str,
) -> HudConv {
    let meta = fs::metadata(path).ok();
    let mtime_ms = meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);

    if let Ok(guard) = conv_parse_cache().lock() {
        if let Some(hit) = guard.get(cid) {
            if hit.path == path
                && hit.mtime_ms == mtime_ms
                && hit.size == size
                && hit.eff_mode == eff_mode
            {
                let mut c = hit.conv.clone();
                if !title.is_empty() {
                    c.title = title.to_string();
                }
                return c;
            }
        }
    }

    let mut conv = HudConv {
        cid: cid.to_string(),
        title: if title.is_empty() {
            cid.chars().take(8).collect()
        } else {
            title.to_string()
        },
        ctx_limit: 1_000_000,
        ..Default::default()
    };

    let Ok(file) = File::open(path) else {
        return conv;
    };
    let reader = BufReader::with_capacity(64 * 1024, file);
    let mut pending_planner: Option<(f64, i64)> = None;
    let mut first_planner_ctx: Option<i64> = None;
    let mut pending_compact_out: Option<i64> = None;
    let mut last_compact_overhead: Option<i64> = None;
    let mut total_usd_micros: i64 = 0;
    let mut tps_samples: Vec<(f64, i64)> = Vec::new();
    let mut ctx_token_samples: Vec<i64> = Vec::new();
    let mut ctx_samples: Vec<f64> = Vec::new();

    for line in reader.lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() || !trimmed.starts_with('{') {
            continue;
        }
        let Ok(st) = serde_json::from_str::<TranscriptStep>(trimmed) else {
            continue;
        };
        let ts = parse_iso_sec(&st.created_at);

        // Close out any previous model generation step when the immediate next non-user step starts
        if let Some((p_ts, p_out)) = pending_planner.take() {
            if st.step_type != "USER_INPUT" {
                if let Some(t_next) = ts {
                    let dt = t_next - p_ts;
                    if (0.5..=240.0).contains(&dt) && p_out >= 15 {
                        let tps = ((p_out as f64) / dt).clamp(1.0, 1500.0);
                        conv.latest_tps = tps;
                        conv.latest_duration_s = dt;
                        tps_samples.push((tps, p_out));
                    }
                }
            }
        }

        let is_compact = is_compaction_step(&st);
        let compact_done = is_compact && (st.status.is_empty() || st.status == "DONE");
        if st.step_type == "USER_INPUT" {
            conv.turn_count += 1;
        } else if compact_done {
            conv.compaction_count += 1;
        }

        let inp = st.input_tokens.unwrap_or(0).max(0);
        let ca = st.cache_read_tokens.unwrap_or(0).max(0);
        let out = st.output_tokens.unwrap_or(0).max(0);
        let compact_has_payload = compact_done && (out > 0 || !st.content.is_empty());
        if inp > 0 || ca > 0 || out > 0 {
            conv.step_count += 1;
            conv.sum_input += inp;
            conv.sum_cache_read += ca;
            conv.sum_output += out;
            if !st.model.trim().is_empty() {
                conv.model_raw = st.model.trim().to_string();
            }
            let limit = model_context_limit(&conv.model_raw);
            conv.ctx_limit = limit;

            if compact_has_payload {
                // In compaction checkpoints, input+cache is the pre-compaction summarizer prompt,
                // while output_tokens is the compacted summary seeded into the reset window.
                let summary_tok = if out > 0 {
                    out
                } else {
                    ((st.content.len() as i64) / 3).max(2_500)
                };
                let est_overhead =
                    estimate_post_compact_overhead(first_planner_ctx, last_compact_overhead);
                let post_ctx = summary_tok + est_overhead;
                pending_compact_out = Some(summary_tok);
                conv.is_post_compact = true;
                conv.ctx_used = post_ctx;
                conv.latest_input = post_ctx;
                conv.latest_cache_read = 0;
                conv.latest_output = summary_tok;
                conv.ctx_pct =
                    ((conv.ctx_used as f64) / (limit.max(1) as f64) * 100.0).clamp(0.0, 100.0);
                ctx_token_samples.push(conv.ctx_used);
                ctx_samples.push(conv.ctx_pct);
            } else if inp + ca > 0 {
                let ctx_now = inp + ca;
                if first_planner_ctx.is_none() {
                    first_planner_ctx = Some(ctx_now);
                }
                if let Some(prev_sum_tok) = pending_compact_out.take() {
                    last_compact_overhead = Some((ctx_now - prev_sum_tok).clamp(8_000, 120_000));
                }
                conv.is_post_compact = false;
                conv.latest_input = inp;
                conv.latest_cache_read = ca;
                conv.latest_output = out;
                conv.ctx_used = ctx_now;
                conv.ctx_pct =
                    ((conv.ctx_used as f64) / (limit.max(1) as f64) * 100.0).clamp(0.0, 100.0);
                ctx_token_samples.push(conv.ctx_used);
                ctx_samples.push(conv.ctx_pct);
            }

            total_usd_micros += calc_step_usd_micros(&conv.model_raw, inp, ca, out, eff_mode);

            if st.step_type == "PLANNER_RESPONSE" && out >= 15 {
                if let Some(t_cur) = ts {
                    pending_planner = Some((t_cur, out));
                }
            }
        } else if compact_has_payload {
            let limit = model_context_limit(&conv.model_raw);
            conv.ctx_limit = limit;
            let summary_tok = ((st.content.len() as i64) / 3).max(2_500);
            let est_overhead =
                estimate_post_compact_overhead(first_planner_ctx, last_compact_overhead);
            let post_ctx = summary_tok + est_overhead;
            pending_compact_out = Some(summary_tok);
            conv.is_post_compact = true;
            conv.ctx_used = post_ctx;
            conv.latest_input = post_ctx;
            conv.latest_cache_read = 0;
            conv.latest_output = summary_tok;
            conv.ctx_pct =
                ((conv.ctx_used as f64) / (limit.max(1) as f64) * 100.0).clamp(0.0, 100.0);
            ctx_token_samples.push(conv.ctx_used);
            ctx_samples.push(conv.ctx_pct);
        }
    }
    conv.last_activity_ms = mtime_ms as i64;

    conv.sum_total = conv.sum_input + conv.sum_cache_read + conv.sum_output;
    let prompt_tot = conv.sum_input + conv.sum_cache_read;
    conv.cache_hit_pct = if prompt_tot > 0 {
        (conv.sum_cache_read as f64 / prompt_tot as f64) * 100.0
    } else {
        0.0
    };
    conv.est_usd = (total_usd_micros as f64) / 1_000_000.0;
    conv.model_label = pretty_model_label(&conv.model_raw);

    if !tps_samples.is_empty() {
        let sum_t: f64 = tps_samples.iter().map(|(t, _)| *t).sum();
        conv.avg_tps = sum_t / (tps_samples.len() as f64);
        conv.peak_tps = tps_samples
            .iter()
            .map(|(t, _)| *t)
            .fold(0.0f64, f64::max);
    }
    let ctx_keep = ctx_samples.len().saturating_sub(24);
    conv.recent_ctx_tokens = ctx_token_samples[ctx_keep..].to_vec();
    conv.recent_ctx_series = ctx_samples[ctx_keep..].to_vec();
    let tps_keep = tps_samples.len().saturating_sub(16);
    conv.recent_tps_series = tps_samples[tps_keep..].to_vec();

    if let Ok(mut guard) = conv_parse_cache().lock() {
        if guard.len() > 64 {
            guard.clear();
        }
        guard.insert(
            cid.to_string(),
            CachedConvParse {
                path: path.to_path_buf(),
                mtime_ms,
                size,
                eff_mode,
                conv: conv.clone(),
            },
        );
    }
    conv
}

struct CompactScanCache {
    last_full_scan: Instant,
    dir_mtimes: Vec<(PathBuf, Option<SystemTime>)>,
    list: Vec<(String, PathBuf, f64)>,
}

fn compact_scan_cache() -> &'static Mutex<Option<CompactScanCache>> {
    static C: OnceLock<Mutex<Option<CompactScanCache>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(None))
}

fn stat_file_mtime_sec(path: &Path) -> Option<f64> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let mt = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    Some(mt)
}

fn scan_compact_transcripts_with_hints(hint_cids: &[&str]) -> Vec<(String, PathBuf, f64)> {
    let roots = transcript_roots();
    let custom_env = std::env::var(crate::constants::TRANSCRIPT_ROOTS_ENV)
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let dir_mtimes: Vec<(PathBuf, Option<SystemTime>)> = roots
        .iter()
        .map(|r| {
            let brain = r.join("brain");
            let mt = fs::metadata(&brain).ok().and_then(|m| m.modified().ok());
            (brain, mt)
        })
        .collect();

    if !custom_env {
        if let Ok(mut guard) = compact_scan_cache().lock() {
            if let Some(ref mut cached) = *guard {
                if cached.dir_mtimes == dir_mtimes
                    && cached.last_full_scan.elapsed() < COMPACT_SCAN_TTL
                {
                    let mut touched = false;
                    // Refresh only top 8 most recent convs + UI-hinted active CIDs (~10 stats vs 2,200+)
                    let top_n = cached.list.len().min(8);
                    for i in 0..top_n {
                        if let Some(mt) = stat_file_mtime_sec(&cached.list[i].1) {
                            if (mt - cached.list[i].2).abs() > 1e-4 {
                                cached.list[i].2 = mt;
                                touched = true;
                            }
                        }
                    }
                    for &hc in hint_cids {
                        if hc.is_empty() {
                            continue;
                        }
                        if let Some(idx) = cached.list.iter().position(|(c, _, _)| c == hc) {
                            if idx >= top_n {
                                if let Some(mt) = stat_file_mtime_sec(&cached.list[idx].1) {
                                    if (mt - cached.list[idx].2).abs() > 1e-4 {
                                        cached.list[idx].2 = mt;
                                        touched = true;
                                    }
                                }
                            }
                        }
                    }
                    if touched {
                        cached
                            .list
                            .sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));
                    }
                    return cached.list.clone();
                }
            }
        }
    }

    let mut best: HashMap<String, (PathBuf, f64)> = HashMap::new();
    for root in roots {
        let brain = root.join("brain");
        let Ok(rd) = fs::read_dir(&brain) else {
            continue;
        };
        for entry in rd.flatten() {
            if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let cid = entry.file_name().to_string_lossy().to_string();
            let logs = entry.path().join(".system_generated").join("logs");
            let compact = logs.join("transcript.jsonl");
            let full = logs.join("transcript_full.jsonl");
            let (path, mtime) = if let Some(mt) = stat_file_mtime_sec(&compact) {
                (compact, mt)
            } else if let Some(mt) = stat_file_mtime_sec(&full) {
                (full, mt)
            } else {
                continue;
            };
            best.entry(cid)
                .and_modify(|cur| {
                    if mtime > cur.1 {
                        *cur = (path.clone(), mtime);
                    }
                })
                .or_insert((path, mtime));
        }
    }
    let mut out: Vec<(String, PathBuf, f64)> = best
        .into_iter()
        .map(|(cid, (p, m))| (cid, p, m))
        .collect();
    out.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));

    if !custom_env {
        if let Ok(mut guard) = compact_scan_cache().lock() {
            *guard = Some(CompactScanCache {
                last_full_scan: Instant::now(),
                dir_mtimes,
                list: out.clone(),
            });
        }
    }
    out
}

/// Fast title-only lookup resolving the active Main conversation ID (used by zero-UIA app_storage probe).
pub fn resolve_main_cid_from_window_title(window_title_hint: &str) -> Option<String> {
    let hint_clean = clean_window_title(window_title_hint);
    if is_generic_title(&hint_clean) {
        return None;
    }
    let transcripts = scan_compact_transcripts_with_hints(&[]);
    let tx_map: HashMap<String, (PathBuf, f64)> = transcripts
        .iter()
        .map(|(cid, p, m)| (cid.clone(), (p.clone(), *m)))
        .collect();
    let (_sig, db_titles) = load_conversation_titles_cached();
    let rel = load_local_annotation_relations(&tx_map, Local::now().timestamp_millis(), None);
    let hint_low = hint_clean.to_ascii_lowercase();
    let mut best_score = 0u32;
    let mut best_cid: Option<String> = None;
    for (cid, _path, _mtime) in &transcripts {
        let t_clean = if let Some(t) = rel.titles.get(cid) {
            if !t.is_empty() { t.clone() } else { String::new() }
        } else {
            String::new()
        };
        let t_clean = if !t_clean.is_empty() {
            t_clean
        } else if let Some(t) = db_titles.get(cid) {
            clean_window_title(t)
        } else {
            String::new()
        };
        if t_clean.is_empty() {
            continue;
        }
        let t_low = t_clean.to_ascii_lowercase();
        let base_score = if t_low == hint_low {
            100
        } else if t_low.starts_with(&hint_low) && hint_low.chars().count() >= 4 {
            85
        } else if hint_low.starts_with(&t_low) && t_low.chars().count() >= 4 {
            75
        } else if t_low.contains(&hint_low) && hint_low.chars().count() >= 6 {
            60
        } else {
            0
        };
        if base_score > 0 {
            let eff_score = base_score + if rel.is_side.contains(cid) { 0 } else { 10 };
            if eff_score > best_score {
                best_score = eff_score;
                best_cid = Some(cid.clone());
            }
        }
    }
    if let Some(ref cid) = best_cid {
        if let Some(parent) = rel.side_to_parent.get(cid) {
            return Some(parent.clone());
        }
    }
    best_cid
}

#[allow(dead_code)]
pub fn collect_hud_snapshot(window_title_hint: Option<&str>) -> HudSnapshot {
    collect_hud_snapshot_with_uia(window_title_hint, None, None, None)
}

pub fn collect_hud_snapshot_with_uia(
    window_title_hint: Option<&str>,
    ui_main_cid: Option<&str>,
    ui_side_cid: Option<&str>,
    ui_side_title: Option<&str>,
) -> HudSnapshot {
    let st = load_state_arc();
    let snap = get_snapshot(&st, None);
    let now_dt = Local::now();
    let now_ms = now_dt.timestamp_millis();
    let cfg = snap.get("config").and_then(|v| v.as_object());

    let theme_mode = cfg
        .and_then(|c| c.get("theme_mode"))
        .and_then(|v| v.as_str())
        .unwrap_or("auto");
    let hud_resolved = cfg
        .and_then(|c| c.get("hud_resolved_theme"))
        .and_then(|v| v.as_str())
        .unwrap_or("auto");
    let theme_dark = match theme_mode {
        "light" => false,
        "dark" => true,
        _ => match hud_resolved {
            "light" => false,
            "dark" => true,
            _ => !read_windows_apps_light_theme().unwrap_or(false),
        },
    };
    let compact_idle = cfg
        .and_then(|c| c.get("hud_compact_idle"))
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let avoid_plugin_page = cfg
        .and_then(|c| c.get("hud_avoid_plugin_page"))
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let privacy_mode = cfg
        .and_then(|c| c.get("privacy_mode"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let minimized = cfg
        .and_then(|c| c.get("hud_minimized"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let offset_right = cfg
        .and_then(|c| c.get("hud_offset_right"))
        .and_then(|v| v.as_i64())
        .unwrap_or(248) as i32;
    let offset_top = cfg
        .and_then(|c| c.get("hud_offset_top"))
        .and_then(|v| v.as_i64())
        .unwrap_or(5) as i32;
    let ctx_scale = match cfg.and_then(|c| c.get("hud_ctx_scale")).and_then(|v| v.as_str()) {
        Some("1m") => "1m".to_string(),
        _ => "500k".to_string(),
    };
    let side_follow = cfg
        .and_then(|c| c.get("hud_side_follow"))
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let pill_items = sanitize_pill_items(cfg.and_then(|c| c.get("hud_pill_items")));
    let cfg_pricing = cfg
        .and_then(|c| c.get("pricing_mode"))
        .and_then(|v| v.as_str())
        .unwrap_or("auto");
    let (_, eff_mode) = resolve_pricing_mode(cfg_pricing);

    // Privacy label mapping (matches ui/app.js buildPrivacyMap ordering)
    let raw_accounts = snap
        .get("accounts")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut priv_order: Vec<&Value> = raw_accounts.iter().collect();
    priv_order.sort_by(|a, b| {
        let fa = a.get("first_seen_ms").and_then(|v| v.as_i64()).unwrap_or(0);
        let fb = b.get("first_seen_ms").and_then(|v| v.as_i64()).unwrap_or(0);
        fa.cmp(&fb).then_with(|| {
            let ea = a.get("email").and_then(|v| v.as_str()).unwrap_or("");
            let eb = b.get("email").and_then(|v| v.as_str()).unwrap_or("");
            ea.cmp(eb)
        })
    });
    let mut priv_map: HashMap<String, String> = HashMap::new();
    for (idx, a) in priv_order.iter().enumerate() {
        if let Some(em) = a.get("email").and_then(|v| v.as_str()) {
            priv_map.insert(em.to_string(), format!("账号 {}", idx + 1));
        }
    }
    let pub_name = |a: &Value| -> String {
        let email = a.get("email").and_then(|v| v.as_str()).unwrap_or("");
        if privacy_mode {
            return priv_map
                .get(email)
                .cloned()
                .unwrap_or_else(|| "账号 •".to_string());
        }
        a.get("display_name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| email.split('@').next().unwrap_or("未登录").to_string())
    };

    let fleet = snap.get("fleet");
    let status_state = snap
        .get("status_state")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let agy_summary = crate::updater::read_cached_agy_cli_summary();
    let agy_has_update = agy_summary
        .get("has_update")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let mut quota = HudQuota {
        connected: snap
            .get("connected")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        status_state: status_state.clone(),
        agy_has_update,
        ready_accounts: fleet
            .and_then(|f| f.get("ready_accounts"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as usize,
        total_accounts: fleet
            .and_then(|f| f.get("total_accounts"))
            .and_then(|v| v.as_u64())
            .unwrap_or(raw_accounts.len() as u64) as usize,
        pool_tags: vec!["Gemini".into()],
        ..Default::default()
    };

    if let Some(rec) = fleet.and_then(|f| f.get("recommended")) {
        quota.recommended_name = pub_name(rec);
    }

    let explicit_cur = raw_accounts
        .iter()
        .find(|a| a.get("is_current").and_then(|v| v.as_bool()).unwrap_or(false));
    let is_unsynced_state =
        explicit_cur.is_none() && (status_state == "logged_out" || (!quota.connected && status_state == "offline"));
    let cur_acct = if is_unsynced_state {
        None
    } else {
        explicit_cur.or_else(|| raw_accounts.first())
    };

    if let Some(a) = cur_acct {
        let mut tags: Vec<String> = a
            .get("families")
            .and_then(|f| f.as_object())
            .map(|m| {
                let mut ks: Vec<String> = m
                    .keys()
                    .filter(|k| {
                        let low = k.to_ascii_lowercase();
                        !low.contains("claude") && !low.contains("gpt") && !low.contains("3p")
                    })
                    .cloned()
                    .collect();
                ks.sort();
                ks
            })
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| vec!["Gemini".into()]);
        tags.truncate(6);
        quota.pool_tags = tags;

        quota.account_name = pub_name(a);
        let gem = a.get("pools").and_then(|p| p.get("gemini"));
        let wi = a.get("weekly_info");
        let f1 = wi.and_then(|w| w.get("fraction")).and_then(|v| v.as_f64());
        let r1 = wi.and_then(|w| w.get("reset_ms")).and_then(|v| v.as_i64()).unwrap_or(0);
        let status = a.get("status").and_then(|v| v.as_str()).unwrap_or("");
        let wk_locked = status == "week_locked"
            || gem
                .and_then(|g| g.get("is_weekly_out"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            || f1.is_some_and(|v| v <= WEEKLY_LIMIT_THRESHOLD && r1 > now_ms);

        quota.week_locked = wk_locked;
        quota.frac_1w = f1;
        quota.reset_1w_ms = r1;
        quota.frac_5h = if wk_locked {
            Some(0.0)
        } else {
            gem.and_then(|g| g.get("fraction")).and_then(|v| v.as_f64())
        };
        quota.reset_5h_ms = gem
            .and_then(|g| g.get("reset_ms"))
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        quota.done_5h = !wk_locked
            && (gem
                .and_then(|g| g.get("is_refreshed"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
                || (quota.frac_5h.unwrap_or(0.0) >= 0.999 && quota.reset_5h_ms <= now_ms));

        if !wk_locked {
            if let Some(burn) = gem.and_then(|g| g.get("burn")) {
                quota.burn_rate_per_hour = burn.get("rate_per_hour").and_then(|v| v.as_f64());
                quota.eta_deplete_ms = burn.get("eta_deplete_ms").and_then(|v| v.as_i64());
            }
        }
    } else if is_unsynced_state {
        quota.account_name = if agy_has_update {
            "agy CLI 待更新".to_string()
        } else if status_state == "logged_out" {
            "未同步登录态".to_string()
        } else {
            "同步离线".to_string()
        };
    } else {
        quota.account_name = "未同步账号".to_string();
    }

    // Populate compact backup/fleet account list
    let mut mini_pairs: Vec<(bool, bool, HudMiniAccount)> = raw_accounts
        .iter()
        .map(|a| {
            let gem = a.get("pools").and_then(|p| p.get("gemini"));
            let wi = a.get("weekly_info");
            let f1 = wi.and_then(|w| w.get("fraction")).and_then(|v| v.as_f64());
            let r1 = wi.and_then(|w| w.get("reset_ms")).and_then(|v| v.as_i64()).unwrap_or(0);
            let status = a.get("status").and_then(|v| v.as_str()).unwrap_or("");
            let wk_locked = status == "week_locked"
                || gem
                    .and_then(|g| g.get("is_weekly_out"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                || f1.is_some_and(|v| v <= WEEKLY_LIMIT_THRESHOLD && r1 > now_ms);
            let f5 = if wk_locked {
                Some(0.0)
            } else {
                gem.and_then(|g| g.get("fraction")).and_then(|v| v.as_f64())
            };
            let r5 = gem
                .and_then(|g| g.get("reset_ms"))
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let usable = !wk_locked && f5.unwrap_or(0.0) > 0.01;
            let pinned = a.get("pinned").and_then(|v| v.as_bool()).unwrap_or(false);
            let is_cur = a.get("is_current").and_then(|v| v.as_bool()).unwrap_or(false);
            (
                is_cur,
                pinned,
                HudMiniAccount {
                    name: pub_name(a),
                    is_current: is_cur,
                    usable,
                    week_locked: wk_locked,
                    frac_5h: f5,
                    frac_1w: f1,
                    reset_5h_ms: r5,
                    reset_1w_ms: r1,
                },
            )
        })
        .collect();
    let sort_mode = cfg
        .and_then(|c| c.get("sort_mode"))
        .and_then(|v| v.as_str())
        .unwrap_or("smart");
    mini_pairs.sort_by(|(ca, pa, a), (cb, pb, b)| {
        cb.cmp(ca)
            .then_with(|| pb.cmp(pa))
            .then_with(|| match sort_mode {
                "quota" => b
                    .frac_5h
                    .unwrap_or(-1.0)
                    .partial_cmp(&a.frac_5h.unwrap_or(-1.0))
                    .unwrap_or(std::cmp::Ordering::Equal),
                "reset" => {
                    let ra = if a.week_locked { a.reset_1w_ms } else { a.reset_5h_ms.max(a.reset_1w_ms) };
                    let rb = if b.week_locked { b.reset_1w_ms } else { b.reset_5h_ms.max(b.reset_1w_ms) };
                    ra.cmp(&rb)
                }
                _ => b
                    .usable
                    .cmp(&a.usable)
                    .then_with(|| a.week_locked.cmp(&b.week_locked))
                    .then_with(|| {
                        b.frac_1w
                            .unwrap_or(-1.0)
                            .partial_cmp(&a.frac_1w.unwrap_or(-1.0))
                            .unwrap_or(std::cmp::Ordering::Equal)
                    }),
            })
            .then_with(|| a.reset_1w_ms.cmp(&b.reset_1w_ms))
    });
    let minis: Vec<HudMiniAccount> = mini_pairs.into_iter().map(|(_, _, m)| m).collect();
    quota.other_accounts = minis;

    // Resolve active main conversation + linked /btw side conversations + today's fleet totals
    let mut hints: Vec<&str> = Vec::with_capacity(2);
    if let Some(mc) = ui_main_cid {
        hints.push(mc);
    }
    if let Some(sc) = ui_side_cid {
        hints.push(sc);
    }
    let transcripts = scan_compact_transcripts_with_hints(&hints);
    let tx_map: HashMap<String, (PathBuf, f64)> = transcripts
        .iter()
        .map(|(cid, p, m)| (cid.clone(), (p.clone(), *m)))
        .collect();
    let (_sig, db_titles) = load_conversation_titles_cached();
    let rel = load_local_annotation_relations(&tx_map, now_ms, ui_main_cid);
    let lookup_title = |cid: &str| -> String {
        if let Some(t) = rel.titles.get(cid) {
            if !t.is_empty() {
                return t.clone();
            }
        }
        if let Some(t) = db_titles.get(cid) {
            let tc = clean_window_title(t);
            if !tc.is_empty() {
                return tc;
            }
        }
        String::new()
    };

    let hint_clean = window_title_hint.map(clean_window_title).unwrap_or_default();
    let mut chosen_cid: Option<String> = None;
    let mut matched_win = false;
    let mut preferred_side_cid: Option<String> = ui_side_cid
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());

    if let Some(umc) = ui_main_cid.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        if let Some(parent) = rel.side_to_parent.get(umc) {
            if preferred_side_cid.is_none() {
                preferred_side_cid = Some(umc.to_string());
            }
            chosen_cid = Some(parent.clone());
        } else {
            chosen_cid = Some(umc.to_string());
        }
        matched_win = true;
    }

    if chosen_cid.is_none() && !is_generic_title(&hint_clean) {
        let hint_low = hint_clean.to_ascii_lowercase();
        let mut best_score = 0u32;
        for (cid, _path, _mtime) in &transcripts {
            let t_clean = lookup_title(cid);
            if t_clean.is_empty() {
                continue;
            }
            let t_low = t_clean.to_ascii_lowercase();
            let base_score = if t_low == hint_low {
                100
            } else if t_low.starts_with(&hint_low) && hint_low.chars().count() >= 4 {
                85
            } else if hint_low.starts_with(&t_low) && t_low.chars().count() >= 4 {
                75
            } else if t_low.contains(&hint_low) && hint_low.chars().count() >= 6 {
                60
            } else {
                0
            };
            if base_score > 0 {
                // Slightly prefer main conversations over side questions on tie
                let eff_score = base_score + if rel.is_side.contains(cid) { 0 } else { 10 };
                if eff_score > best_score {
                    best_score = eff_score;
                    chosen_cid = Some(cid.clone());
                    matched_win = true;
                }
            }
        }
    }

    // If matched a /btw side question directly, resolve up to its parent Main conversation
    if let Some(ref cid) = chosen_cid.clone() {
        if let Some(parent) = rel.side_to_parent.get(cid) {
            preferred_side_cid = Some(cid.clone());
            chosen_cid = Some(parent.clone());
        }
    }

    if chosen_cid.is_none() {
        // Fallback: prefer most recently viewed/modified main conversation (skip side questions)
        let best_main = transcripts
            .iter()
            .filter(|(cid, _, _)| !rel.is_side.contains(cid))
            .max_by_key(|(cid, _, mt)| {
                let vms = rel.view_ms.get(cid).copied().unwrap_or(0);
                let mms = rel.mod_ms.get(cid).copied().unwrap_or(0);
                let tms = (*mt * 1000.0).round() as i64;
                vms.max(mms).max(tms)
            })
            .or_else(|| transcripts.first());
        if let Some((cid, _, _)) = best_main {
            let mut resolved = cid.clone();
            if let Some(parent) = rel.side_to_parent.get(&resolved) {
                preferred_side_cid = Some(resolved);
                resolved = parent.clone();
            }
            chosen_cid = Some(resolved);
        }
    }

    let mut conv = if let Some(ref cid) = chosen_cid {
        if let Some((path, mtime)) = tx_map.get(cid) {
            let title = lookup_title(cid);
            let mut c = parse_transcript_conv(cid, path, &title, eff_mode);
            c.matched_window = matched_win;
            c.is_side = false;
            c.is_running = rel.running.contains(cid);
            c.last_activity_ms = rel
                .mod_ms
                .get(cid)
                .copied()
                .unwrap_or(0)
                .max((*mtime * 1000.0).round() as i64);
            c
        } else {
            HudConv {
                cid: cid.clone(),
                title: {
                    let t = lookup_title(cid);
                    if t.is_empty() {
                        cid.chars().take(8).collect()
                    } else {
                        t
                    }
                },
                is_running: rel.running.contains(cid),
                matched_window: matched_win,
                ctx_limit: 1_000_000,
                ..Default::default()
            }
        }
    } else {
        HudConv {
            title: "暂无对话记录".into(),
            model_label: "Gemini".into(),
            ctx_limit: 1_000_000,
            ..Default::default()
        }
    };
    if privacy_mode {
        conv.title = "当前主对话（已脱敏）".into();
    }
    conv.apply_ctx_scale(&ctx_scale);

    // Collect & separate linked /btw side conversations belonging to the active Main conversation
    let mut sides: Vec<HudConv> = Vec::new();
    let mut side_id_list: Vec<String> = rel
        .parent_to_sides
        .get(&conv.cid)
        .cloned()
        .unwrap_or_default();
    if let Some(ref psid) = preferred_side_cid {
        if !side_id_list.iter().any(|x| x == psid) {
            side_id_list.push(psid.clone());
        }
    }
    let ui_side_t_clean = ui_side_title.map(|s| s.trim()).unwrap_or("");
    for (idx, sid) in side_id_list.iter().enumerate() {
        let is_ui_pref = preferred_side_cid.as_deref() == Some(sid.as_str());
        if let Some((path, mtime)) = tx_map.get(sid) {
            let raw_t = lookup_title(sid);
            let s_title = if privacy_mode {
                format!("侧边对话 #{}（已脱敏）", idx + 1)
            } else if !raw_t.is_empty() {
                raw_t
            } else if is_ui_pref && !ui_side_t_clean.is_empty() {
                ui_side_t_clean.to_string()
            } else {
                "侧边对话 /btw".into()
            };
            let mut sc = parse_transcript_conv(sid, path, &s_title, eff_mode);
            sc.is_side = true;
            sc.parent_cid = conv.cid.clone();
            sc.is_running = rel.running.contains(sid);
            sc.matched_window = conv.matched_window;
            sc.last_activity_ms = rel
                .mod_ms
                .get(sid)
                .copied()
                .unwrap_or(0)
                .max((*mtime * 1000.0).round() as i64);
            sc.apply_ctx_scale(&ctx_scale);
            sides.push(sc);
        } else if is_ui_pref {
            let raw_t = lookup_title(sid);
            let s_title = if privacy_mode {
                format!("侧边对话 #{}（已脱敏）", idx + 1)
            } else if !ui_side_t_clean.is_empty() {
                ui_side_t_clean.to_string()
            } else if !raw_t.is_empty() {
                raw_t
            } else {
                "新建侧边对话 /btw".into()
            };
            let mut sc = HudConv {
                cid: sid.clone(),
                title: s_title,
                is_side: true,
                parent_cid: conv.cid.clone(),
                is_running: rel.running.contains(sid),
                matched_window: conv.matched_window,
                model_raw: conv.model_raw.clone(),
                model_label: conv.model_label.clone(),
                ctx_limit: conv.ctx_limit,
                ..Default::default()
            };
            sc.apply_ctx_scale(&ctx_scale);
            sides.push(sc);
        }
    }
    sides.sort_by(|a, b| {
        let ap = preferred_side_cid.as_deref() == Some(a.cid.as_str());
        let bp = preferred_side_cid.as_deref() == Some(b.cid.as_str());
        let at = !ui_side_t_clean.is_empty() && a.title.eq_ignore_ascii_case(ui_side_t_clean);
        let bt = !ui_side_t_clean.is_empty() && b.title.eq_ignore_ascii_case(ui_side_t_clean);
        bp.cmp(&ap)
            .then_with(|| bt.cmp(&at))
            .then_with(|| b.is_running.cmp(&a.is_running))
            .then_with(|| b.last_activity_ms.cmp(&a.last_activity_ms))
    });

    // Accurate per-day Today aggregate using cache_diag day rollups (no 48-conv cap, no multi-day bleed,
    // and exact per-step multi-model pricing).
    let today_key = now_dt.format("%Y-%m-%d").to_string();
    let midnight_ts = Local
        .with_ymd_and_hms(
            now_dt.year(),
            now_dt.month(),
            now_dt.day(),
            0,
            0,
            0,
        )
        .single()
        .map(|dt| dt.timestamp() as f64)
        .unwrap_or(0.0);

    let mut today = HudToday::default();
    let diag = crate::token_log::load_token_diagnostics(&st);
    if let Some(convs) = diag.get("conversations").and_then(|v| v.as_object()) {
        for rec in convs.values() {
            let last_ts = rec.get("last_ts").and_then(|v| v.as_f64()).unwrap_or(0.0);
            if last_ts < midnight_ts {
                continue;
            }
            if let Some(d_obj) = rec.get("days").and_then(|d| d.get(&today_key)) {
                let d_in = d_obj.get("in").and_then(|v| v.as_i64()).unwrap_or(0);
                let d_ca = d_obj.get("ca").and_then(|v| v.as_i64()).unwrap_or(0);
                let d_out = d_obj.get("out").and_then(|v| v.as_i64()).unwrap_or(0);
                let d_tot = d_in + d_ca + d_out;
                if d_tot <= 0 {
                    continue;
                }
                let act_usd = (d_obj.get("act_usd_m").and_then(|v| v.as_i64()).unwrap_or(0) as f64) / 1_000_000.0;
                // Compute accurate no-cache baseline per model inside today's rollup
                let mut full_usd = act_usd;
                if let Some(models) = d_obj.get("models").and_then(|v| v.as_object()) {
                    let mut sum_full = 0i64;
                    for (mid, arr_v) in models {
                        if let Some(arr) = arr_v.as_array() {
                            if arr.len() >= 4 {
                                let m_in = arr[1].as_i64().unwrap_or(0);
                                let m_ca = arr[2].as_i64().unwrap_or(0);
                                let m_out = arr[3].as_i64().unwrap_or(0);
                                sum_full += calc_step_usd_micros(mid, m_in + m_ca, 0, m_out, eff_mode);
                            }
                        }
                    }
                    if sum_full > 0 {
                        full_usd = (sum_full as f64) / 1_000_000.0;
                    }
                }
                today.conv_count += 1;
                today.sum_input += d_in;
                today.sum_cache_read += d_ca;
                today.sum_output += d_out;
                today.sum_total += d_tot;
                today.est_usd += act_usd;
                today.saved_usd += (full_usd - act_usd).max(0.0);
            }
        }
    }
    let tp = today.sum_input + today.sum_cache_read;
    today.cache_hit_pct = if tp > 0 {
        (today.sum_cache_read as f64 / tp as f64) * 100.0
    } else {
        0.0
    };

    HudSnapshot {
        now_ms,
        updated_hms: now_dt.format("%H:%M:%S").to_string(),
        theme_dark,
        privacy_mode,
        minimized,
        offset_right,
        offset_top,
        ctx_scale,
        side_follow,
        compact_idle,
        avoid_plugin_page,
        pill_items,
        quota,
        conv,
        sides,
        today,
    }
}

pub fn fmt_tokens_compact(n: i64) -> String {
    let v = n.max(0) as f64;
    if v >= 1_000_000_000.0 {
        format!("{:.2}B", v / 1_000_000_000.0)
    } else if v >= 100_000_000.0 {
        format!("{:.0}M", v / 1_000_000.0)
    } else if v >= 10_000_000.0 {
        format!("{:.1}M", v / 1_000_000.0)
    } else if v >= 1_000_000.0 {
        format!("{:.2}M", v / 1_000_000.0)
    } else if v >= 10_000.0 {
        format!("{:.0}K", v / 1_000.0)
    } else if v >= 1_000.0 {
        format!("{:.1}K", v / 1_000.0)
    } else {
        format!("{}", n.max(0))
    }
}

pub fn fmt_duration_zh(ms_diff: i64) -> String {
    let sec = (ms_diff / 1000).max(0);
    let d = sec / 86400;
    let h = (sec % 86400) / 3600;
    let m = (sec % 3600) / 60;
    if d > 0 {
        format!("{d}天 {h}小时")
    } else if h > 0 {
        format!("{h}小时 {m}分")
    } else {
        format!("{m}分钟")
    }
}

pub fn fmt_pct_opt(f: Option<f64>) -> String {
    let Some(v) = f else {
        return "—".to_string();
    };
    if v >= 0.9995 {
        "100%".to_string()
    } else if v <= 0.0005 {
        "0%".to_string()
    } else if v < 0.01 {
        "<1%".to_string()
    } else {
        format!("{}%", (v * 100.0).round() as i64)
    }
}

pub fn hud_pid_path() -> PathBuf {
    get_data_dir().join("hud_pid.json")
}

#[allow(dead_code)]
pub fn state_file_mtime_ms() -> u64 {
    let p = get_data_dir().join("state.json");
    fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn build_sample_hud_snapshot(theme_dark: bool) -> HudSnapshot {
    let now_dt = Local::now();
    let now_ms = now_dt.timestamp_millis();
    HudSnapshot {
        now_ms,
        updated_hms: now_dt.format("%H:%M:%S").to_string(),
        theme_dark,
        privacy_mode: false,
        minimized: false,
        offset_right: 248,
        offset_top: 5,
        ctx_scale: "500k".into(),
        side_follow: true,
        compact_idle: true,
        avoid_plugin_page: true,
        pill_items: vec!["q5", "q1", "ctx", "tps", "io"]
            .into_iter()
            .map(String::from)
            .collect(),
        quota: HudQuota {
            connected: true,
            status_state: "connected".into(),
            agy_has_update: false,
            account_name: "01052497864sk".into(),
            ready_accounts: 4,
            total_accounts: 8,
            recommended_name: "hyx75885".into(),
            frac_5h: Some(0.84),
            reset_5h_ms: now_ms + (1 * 3600 + 54 * 60) * 1000,
            done_5h: false,
            week_locked: false,
            frac_1w: Some(0.36),
            reset_1w_ms: now_ms + (3 * 86400 + 14 * 3600) * 1000,
            burn_rate_per_hour: Some(0.38),
            eta_deplete_ms: Some(now_ms + 2 * 3600 * 1000),
            pool_tags: vec![
                "Gemini 4 Neon".into(),
                "Gemini 4 Carbon".into(),
                "Gemini 4 Hydrogen".into(),
                "Gemini 4 Argon".into(),
            ],
            other_accounts: vec![
                HudMiniAccount {
                    name: "hyx75885".into(),
                    is_current: false,
                    usable: true,
                    week_locked: false,
                    frac_5h: Some(1.0),
                    frac_1w: Some(1.0),
                    reset_5h_ms: 0,
                    reset_1w_ms: now_ms + 3 * 86400 * 1000,
                },
                HudMiniAccount {
                    name: "zh2603167476".into(),
                    is_current: false,
                    usable: true,
                    week_locked: false,
                    frac_5h: Some(1.0),
                    frac_1w: Some(1.0),
                    reset_5h_ms: 0,
                    reset_1w_ms: now_ms + 3 * 86400 * 1000,
                },
                HudMiniAccount {
                    name: "zh1297846353".into(),
                    is_current: false,
                    usable: true,
                    week_locked: false,
                    frac_5h: Some(1.0),
                    frac_1w: Some(0.74),
                    reset_5h_ms: 0,
                    reset_1w_ms: now_ms + 6 * 86400 * 1000,
                },
                HudMiniAccount {
                    name: "tomammdkd938".into(),
                    is_current: false,
                    usable: false,
                    week_locked: true,
                    frac_5h: Some(0.0),
                    frac_1w: Some(0.006),
                    reset_5h_ms: 0,
                    reset_1w_ms: now_ms + (3 * 86400 + 7 * 3600) * 1000,
                },
            ],
        },
        conv: HudConv {
            cid: "demo-cid".into(),
            title: "rust语言可以用来做什么 我们的插件重构".into(),
            is_side: false,
            parent_cid: String::new(),
            is_running: true,
            is_post_compact: false,
            matched_window: true,
            last_activity_ms: now_ms,
            model_raw: "gemini-4-neon-xhigh".into(),
            model_label: "Gemini 4 Neon (xHigh)".into(),
            ctx_used: 396_445,
            ctx_limit: 500_000,
            ctx_pct: 79.3,
            latest_input: 3_772,
            latest_cache_read: 392_673,
            latest_output: 1_240,
            sum_input: 412_500,
            sum_cache_read: 42_180_000,
            sum_output: 186_400,
            sum_total: 42_778_900,
            cache_hit_pct: 99.0,
            turn_count: 18,
            step_count: 146,
            compaction_count: 1,
            est_usd: 11.42,
            latest_tps: 168.4,
            avg_tps: 142.8,
            peak_tps: 260.4,
            latest_duration_s: 7.4,
            recent_ctx_tokens: vec![
                62_000, 85_000, 114_000, 140_000, 168_000, 192_000, 221_000, 245_000, 268_000,
                289_000, 312_000, 334_000, 351_000, 378_000, 396_445,
            ],
            recent_ctx_series: vec![
                12.4, 17.0, 22.8, 28.0, 33.6, 38.4, 44.2, 49.0, 53.6, 57.8, 62.4, 66.8, 70.2, 75.6,
                79.3,
            ],
            recent_tps_series: vec![
                (112.0, 420),
                (138.0, 680),
                (156.0, 910),
                (128.0, 510),
                (184.0, 1120),
                (210.0, 1450),
                (149.0, 640),
                (165.0, 890),
                (260.4, 1820),
                (132.0, 490),
                (158.0, 770),
                (168.4, 1240),
            ],
        },
        sides: vec![HudConv {
            cid: "demo-side-1".into(),
            title: "Casual Greeting".into(),
            is_side: true,
            parent_cid: "demo-cid".into(),
            is_running: false,
            is_post_compact: false,
            matched_window: true,
            last_activity_ms: now_ms - 60_000,
            model_raw: "gemini-4-neon-xhigh".into(),
            model_label: "Gemini 4 Neon (xHigh)".into(),
            ctx_used: 141_795,
            ctx_limit: 500_000,
            ctx_pct: 28.4,
            latest_input: 12_400,
            latest_cache_read: 129_395,
            latest_output: 486,
            sum_input: 129_135,
            sum_cache_read: 154_455,
            sum_output: 567,
            sum_total: 284_157,
            cache_hit_pct: 54.5,
            turn_count: 2,
            step_count: 4,
            compaction_count: 0,
            est_usd: 0.31,
            latest_tps: 92.5,
            avg_tps: 84.2,
            peak_tps: 108.0,
            latest_duration_s: 5.2,
            recent_ctx_tokens: vec![120_400, 128_900, 136_200, 141_795],
            recent_ctx_series: vec![24.1, 25.8, 27.2, 28.4],
            recent_tps_series: vec![(76.0, 210), (88.4, 340), (108.0, 510), (92.5, 486)],
        }],
        today: HudToday {
            conv_count: 5,
            sum_input: 1_280_000,
            sum_cache_read: 96_400_000,
            sum_output: 420_000,
            sum_total: 98_100_000,
            cache_hit_pct: 98.7,
            est_usd: 26.8,
            saved_usd: 82.4,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_clean_window_title_and_model_helpers() {
        assert_eq!(
            clean_window_title("🟢 nanobanana3出了 和pro有什么提... - Antigravity"),
            "nanobanana3出了 和pro有什么提"
        );
        assert!(is_generic_title("Antigravity"));
        assert!(is_generic_title("额度监控"));
        assert!(!is_generic_title("nanobanana3出了"));
        assert_eq!(model_context_limit("gemini-4-neon-xhigh"), 1_000_000);
        assert_eq!(model_context_limit("claude-sonnet-4-6"), 200_000);
        assert_eq!(
            pretty_model_label("gemini-4-carbon-high"),
            "Gemini 4 Carbon (High)"
        );
        assert_eq!(pretty_model_label("gemini-4-helium"), "Gemini 4 Helium");
        assert_eq!(
            pretty_model_label("gemini-4-helium-xhigh"),
            "Gemini 4 Helium (xHigh)"
        );
        assert_eq!(
            pretty_model_label("orchestrator-helium"),
            "Orchestrator (Helium)"
        );
        assert_eq!(
            pretty_model_label("orchestrator-neon"),
            "Orchestrator (Neon)"
        );
        assert_eq!(
            pretty_model_label("orchestrator-carbon"),
            "Orchestrator (Carbon)"
        );
        assert_eq!(
            pretty_model_label("orchestrator-hydrogen"),
            "Orchestrator (Hydrogen)"
        );
        assert_eq!(
            pretty_model_label("orchestrator-argon"),
            "Orchestrator (Argon)"
        );
        assert_eq!(model_context_limit("gemini-4-helium"), 1_000_000);
        assert_eq!(model_context_limit("orchestrator-helium"), 1_000_000);
        assert_eq!(fmt_tokens_compact(42_778_900), "42.8M");
        assert_eq!(fmt_tokens_compact(3_772), "3.8K");
        assert_eq!(fmt_duration_zh((3 * 86400 + 14 * 3600) * 1000), "3天 14小时");
    }

    #[test]
    fn test_parse_transcript_conv_metrics() {
        let dir = std::env::temp_dir().join(format!("qm_hud_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let p = dir.join("transcript.jsonl");
        let content = concat!(
            "{\"type\":\"USER_INPUT\",\"created_at\":\"2026-12-09T14:00:00Z\"}\n",
            "{\"type\":\"PLANNER_RESPONSE\",\"model\":\"gemini-4-neon-xhigh\",\"created_at\":\"2026-12-09T14:00:05Z\",\"input_tokens\":100000,\"cache_read_tokens\":0,\"output_tokens\":500}\n",
            "{\"type\":\"GENERIC\",\"created_at\":\"2026-12-09T14:00:10Z\"}\n",
            "{\"type\":\"PLANNER_RESPONSE\",\"model\":\"gemini-4-neon-xhigh\",\"created_at\":\"2026-12-09T14:00:11Z\",\"input_tokens\":5000,\"cache_read_tokens\":105000,\"output_tokens\":800}\n",
            "{\"type\":\"CONTEXT_COMPACTION\",\"created_at\":\"2026-12-09T14:00:21Z\"}\n"
        );
        fs::write(&p, content).unwrap();
        let conv = parse_transcript_conv("cid_unit_test", &p, "测试对话", "promo");
        assert_eq!(conv.turn_count, 1);
        assert_eq!(conv.step_count, 2);
        assert_eq!(conv.compaction_count, 1);
        assert_eq!(conv.ctx_used, 110_000);
        assert!((conv.ctx_pct - 11.0).abs() < 0.01);
        assert_eq!(conv.sum_input, 105_000);
        assert_eq!(conv.sum_cache_read, 105_000);
        assert_eq!(conv.sum_output, 1_300);
        assert!((conv.cache_hit_pct - 50.0).abs() < 0.1);
        // Step 2: 800 tokens over 10s (14:00:11 -> 14:00:21) = 80 tok/s
        assert!((conv.latest_tps - 80.0).abs() < 0.5);
        assert!((conv.peak_tps - 100.0).abs() < 0.5);
        assert_eq!(conv.model_label, "Gemini 4 Neon (xHigh)");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_ctx_scale_500k_and_1m() {
        let mut snap = build_sample_hud_snapshot(true);
        snap.conv.apply_ctx_scale("500k");
        assert_eq!(snap.conv.ctx_limit, 500_000);
        assert!((snap.conv.ctx_pct - 79.289).abs() < 0.1);
        assert!((snap.conv.recent_ctx_series.last().copied().unwrap_or(0.0) - 79.289).abs() < 0.1);

        snap.conv.apply_ctx_scale("1m");
        assert_eq!(snap.conv.ctx_limit, 1_000_000);
        assert!((snap.conv.ctx_pct - 39.6445).abs() < 0.1);
        assert!((snap.conv.recent_ctx_series.last().copied().unwrap_or(0.0) - 39.6445).abs() < 0.1);

        snap.conv.ctx_used = 520_000;
        snap.conv.apply_ctx_scale("500k");
        assert_eq!(snap.conv.ctx_pct, 100.0);

        snap.conv.model_raw = "claude-sonnet-4-6".into();
        snap.conv.apply_ctx_scale("500k");
        assert_eq!(snap.conv.ctx_limit, 200_000);
    }

    #[test]
    fn test_pill_items_sanitize_and_toggle() {
        let mut snap = build_sample_hud_snapshot(true);
        assert!(snap.side_follow);
        assert!(snap.has_pill_item("tps"));
        assert!(snap.has_pill_item("io"));
        assert!(snap.toggle_pill_item("io"));
        assert!(!snap.has_pill_item("io"));
        assert_eq!(snap.pill_items, vec!["q5", "q1", "ctx", "tps"]);

        // Cannot remove the last remaining item
        assert!(snap.toggle_pill_item("q5"));
        assert!(snap.toggle_pill_item("q1"));
        assert!(snap.toggle_pill_item("ctx"));
        assert_eq!(snap.pill_items, vec!["tps"]);
        assert!(!snap.toggle_pill_item("tps"));
        assert_eq!(snap.pill_items, vec!["tps"]);

        // Re-adding preserves canonical order
        assert!(snap.toggle_pill_item("q5"));
        assert_eq!(snap.pill_items, vec!["q5", "tps"]);

        // Sanitize filters unknowns (including legacy "side") and falls back when empty
        assert_eq!(
            sanitize_pill_items(Some(&serde_json::json!(["tps", "side", "bad", "q5", "tps"]))),
            vec!["q5", "tps"]
        );
        assert_eq!(
            sanitize_pill_items(Some(&serde_json::json!([]))),
            vec!["q5", "q1", "ctx", "tps", "io"]
        );
    }

    #[test]
    fn test_extract_traj_relations_and_side_linking() {
        let mut trajs = HashMap::new();
        trajs.insert(
            "main-cid".to_string(),
            serde_json::json!({
                "trajectoryType": "CORTEX_TRAJECTORY_TYPE_CASCADE",
                "status": "CASCADE_RUN_STATUS_RUNNING",
                "lastModifiedTime": "2026-12-09T15:55:00Z",
                "annotations": {
                    "title": "🟢 主对话标题",
                    "sideQuestionCascadeIds": ["side-1", "side-2"],
                    "sideQuestionTitles": {
                        "side-1": "Casual Greeting",
                        "side-2": "Architecture Check"
                    }
                }
            }),
        );
        trajs.insert(
            "side-1".to_string(),
            serde_json::json!({
                "trajectoryType": "CORTEX_TRAJECTORY_TYPE_SIDE_QUESTION",
                "status": "CASCADE_RUN_STATUS_IDLE",
                "lastModifiedTime": "2026-12-09T15:54:00Z"
            }),
        );

        let rel = extract_traj_relations(&trajs);
        assert!(!rel.is_side.contains("main-cid"));
        assert!(rel.is_side.contains("side-1"));
        assert!(rel.is_side.contains("side-2"));
        assert!(rel.running.contains("main-cid"));
        assert_eq!(
            rel.side_to_parent.get("side-1").map(String::as_str),
            Some("main-cid")
        );
        assert_eq!(
            rel.titles.get("side-1").map(String::as_str),
            Some("Casual Greeting")
        );
        assert_eq!(
            rel.titles.get("main-cid").map(String::as_str),
            Some("主对话标题")
        );
        assert_eq!(
            rel.parent_to_sides.get("main-cid").map(Vec::len),
            Some(2)
        );
    }

    #[test]
    fn test_compaction_resets_ctx_and_learns_overhead() {
        let dir = std::env::temp_dir().join("quota_matrix_test_compact");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("transcript.jsonl");
        let lines = vec![
            serde_json::json!({
                "type": "USER_INPUT",
                "created_at": "2026-12-09T10:00:00Z"
            })
            .to_string(),
            serde_json::json!({
                "type": "PLANNER_RESPONSE",
                "model": "gemini-4-neon-xhigh",
                "created_at": "2026-12-09T10:00:02Z",
                "input_tokens": 25000,
                "cache_read_tokens": 0,
                "output_tokens": 400
            })
            .to_string(),
            serde_json::json!({
                "type": "PLANNER_RESPONSE",
                "model": "gemini-4-neon-xhigh",
                "created_at": "2026-12-09T10:10:00Z",
                "input_tokens": 12000,
                "cache_read_tokens": 480000,
                "output_tokens": 800
            })
            .to_string(),
            // Browser checkpoint must NOT count as compaction
            serde_json::json!({
                "type": "CHECKPOINT",
                "status": "DONE",
                "created_at": "2026-12-09T10:11:00Z",
                "content": "# Browser Session Checkpoint\nSaved state"
            })
            .to_string(),
            // Auto compaction #1
            serde_json::json!({
                "type": "CHECKPOINT",
                "status": "DONE",
                "created_at": "2026-12-09T10:12:00Z",
                "input_tokens": 8000,
                "cache_read_tokens": 495000,
                "output_tokens": 6000,
                "content": "# Resuming from a compaction\nSummary 1"
            })
            .to_string(),
            // Next planner calibrates true post-compact overhead = (46000 - 6000) = 40000
            serde_json::json!({
                "type": "PLANNER_RESPONSE",
                "model": "gemini-4-neon-xhigh",
                "created_at": "2026-12-09T10:13:00Z",
                "input_tokens": 46000,
                "cache_read_tokens": 0,
                "output_tokens": 500
            })
            .to_string(),
            // Grows to 420K again
            serde_json::json!({
                "type": "PLANNER_RESPONSE",
                "model": "gemini-4-neon-xhigh",
                "created_at": "2026-12-09T10:20:00Z",
                "input_tokens": 10000,
                "cache_read_tokens": 410000,
                "output_tokens": 900
            })
            .to_string(),
            // Manual /compact at EOF
            serde_json::json!({
                "type": "USER_INPUT",
                "created_at": "2026-12-09T10:21:00Z"
            })
            .to_string(),
            serde_json::json!({
                "type": "CHECKPOINT",
                "status": "DONE",
                "created_at": "2026-12-09T10:21:30Z",
                "input_tokens": 420500,
                "cache_read_tokens": 0,
                "output_tokens": 7000,
                "content": "# Resuming from a compaction\nSummary 2"
            })
            .to_string(),
        ];
        fs::write(&p, lines.join("\n")).unwrap();

        let mut c = parse_transcript_conv("cmp-test", &p, "Test Compact", "auto");
        c.apply_ctx_scale("500k");
        assert_eq!(c.compaction_count, 2);
        assert!(c.is_post_compact);
        // Must reset from 420500 to learned overhead (40000) + summary_tok (7000) = 47000 (~9.4% of 500K)
        assert_eq!(c.ctx_used, 47_000);
        assert!((c.ctx_pct - 9.4).abs() < 0.05);
        assert_eq!(c.recent_ctx_tokens.last().copied(), Some(47_000));
        // Billing ledger still counts the checkpoint input+output tokens
        assert_eq!(c.sum_output, 400 + 800 + 6000 + 500 + 900 + 7000);

        // Once the next turn completes, is_post_compact flips false & exact token count applies
        let mut appended = lines;
        appended.push(
            serde_json::json!({
                "type": "PLANNER_RESPONSE",
                "model": "gemini-4-neon-xhigh",
                "created_at": "2026-12-09T10:22:00Z",
                "input_tokens": 51200,
                "cache_read_tokens": 0,
                "output_tokens": 350
            })
            .to_string(),
        );
        let p2 = dir.join("transcript_next.jsonl");
        fs::write(&p2, appended.join("\n")).unwrap();
        let mut c2 = parse_transcript_conv("cmp-test-2", &p2, "Test Compact", "auto");
        c2.apply_ctx_scale("500k");
        assert!(!c2.is_post_compact);
        assert_eq!(c2.ctx_used, 51_200);
        assert!((c2.ctx_pct - 10.24).abs() < 0.05);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_logged_out_hud_never_shows_stale_first_account() {
        let _lock = crate::storage::tests::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("qm_hud_logged_out_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        std::env::set_var(crate::constants::DATA_DIR_ENV, &tmp);

        let st = serde_json::json!({
            "version": 7,
            "current": null,
            "connected": false,
            "status_state": "logged_out",
            "last_error": "not signed in",
            "accounts": {
                "old_locked@example.com": {
                    "email": "old_locked@example.com",
                    "first_seen": 1700000000.0,
                    "last_seen": 1700000100.0,
                    "weekly_info": {"fraction": 0.0, "reset": 2999999999.0, "updated": 1700000100.0},
                    "families": {
                        "Gemini 4 Carbon": {"label": "Gemini 4 Carbon", "fraction": 0.0, "reset": 2999999999.0, "window": "weekly", "updated": 1700000100.0}
                    }
                }
            }
        });
        crate::storage::save_state(&st);
        let hud_snap = collect_hud_snapshot(None);
        assert!(!hud_snap.quota.connected);
        assert!(!hud_snap.quota.week_locked);
        assert!(hud_snap.quota.frac_5h.is_none());
        assert!(hud_snap.quota.frac_1w.is_none());
        assert_ne!(hud_snap.quota.account_name, "old_locked");

        std::env::remove_var(crate::constants::DATA_DIR_ENV);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_display_eq_and_pbtxt_entry_cache_parser() {
        let mut s1 = build_sample_hud_snapshot(true);
        let mut s2 = s1.clone();
        s2.now_ms += 2_000;
        s2.updated_hms = "23:59:59".into();
        assert!(s1.has_same_display_as(&s2, false));
        assert!(!s1.has_same_display_as(&s2, true));
        s1.offset_right += 1;
        assert!(!s1.has_same_display_as(&s2, false));

        let raw = r#"title:"Main Chat" last_user_view_time:{seconds:1700000123} side_question_cascade_ids:"side-1" side_question_titles:{key:"side-1" value:"Side Chat"}"#;
        let parsed = parse_pbtxt_annotation_entry(raw);
        let mut rel = TrajRelations::default();
        merge_annotation_into("main-1", &parsed, &mut rel);
        assert_eq!(rel.titles.get("main-1").map(String::as_str), Some("Main Chat"));
        assert_eq!(rel.titles.get("side-1").map(String::as_str), Some("Side Chat"));
        assert_eq!(rel.view_ms.get("main-1").copied(), Some(1_700_000_123_000));
        assert_eq!(
            rel.side_to_parent.get("side-1").map(String::as_str),
            Some("main-1")
        );
    }

    #[test]
    fn test_is_generic_title_plugin_vs_conv() {
        assert!(is_generic_title("额度监控 - new - Antigravity"));
        assert!(is_generic_title("Token 热力图 - new"));
        assert!(is_generic_title("New Conversation"));
        assert!(is_generic_title("新建对话"));
        assert!(!is_generic_title("额度监控报错问题排查 - new - Antigr"));
        assert!(!is_generic_title("青溪山第二季净化交接审计 - new - Anti"));
    }

    #[test]
    fn test_hud_pool_tags_omit_third_party_claude_gpt() {
        let _lock = crate::storage::tests::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("qm_hud_no_tp_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        std::env::set_var(crate::constants::DATA_DIR_ENV, &tmp);

        let st = serde_json::json!({
            "version": 7,
            "current": "tp_test@example.com",
            "connected": true,
            "status_state": "connected",
            "accounts": {
                "tp_test@example.com": {
                    "email": "tp_test@example.com",
                    "first_seen": 1700000000.0,
                    "last_seen": 1700000100.0,
                    "weekly_info": {"fraction": 0.8, "reset": 2999999999.0, "updated": 1700000100.0},
                    "families": {
                        "Gemini 4 Helium": {"label": "Gemini 4 Helium", "fraction": 0.8, "reset": 2999999999.0, "window": "5h", "updated": 1700000100.0}
                    },
                    "third_party": {
                        "fraction_5h": 0.75,
                        "raw_fraction_5h": 0.75,
                        "disabled_5h": false,
                        "fraction_1w": 0.50,
                        "reset_1w": 2999999999.0,
                        "week_locked": false,
                        "effective_fraction": 0.50,
                        "effective_window": "weekly"
                    }
                }
            }
        });
        crate::storage::save_state(&st);
        let hud_snap = collect_hud_snapshot(None);
        assert_eq!(hud_snap.quota.pool_tags, vec!["Gemini 4 Helium"]);
        for tag in &hud_snap.quota.pool_tags {
            let low = tag.to_ascii_lowercase();
            assert!(!low.contains("3p") && !low.contains("claude") && !low.contains("gpt"));
        }

        std::env::remove_var(crate::constants::DATA_DIR_ENV);
        let _ = fs::remove_dir_all(&tmp);
    }
}
