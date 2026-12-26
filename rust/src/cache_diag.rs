use crate::constants::{model_pricing_per_m, PROMO_PRICING_CUTOFF_DATE};
use ahash::AHashMap;
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone};
use memchr::memmem;
use regex::Regex;
use rusqlite::{Connection, OpenFlags};
use serde::de::{self, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::env;
use std::fmt;
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

pub const CAUSE_NAMES: &[(&str, &str)] = &[
    ("model_switch", "模型切换掉缓存"),
    ("idle_ttl_300s", "空闲超 5m 缓存过期"),
    ("boundary_cut", "系统前缀边界重切"),
    ("cold_reload", "历史窗口冷重装"),
    ("cache_evict", "服务端高频驱逐"),
];

pub fn idx_to_cause(idx: i64) -> &'static str {
    match idx {
        1 => "model_switch",
        2 => "idle_ttl_300s",
        3 => "boundary_cut",
        4 => "cold_reload",
        5 => "cache_evict",
        _ => "",
    }
}

pub fn canonical_model_id(raw: &str) -> String {
    let low = raw.trim().to_ascii_lowercase();
    if low.is_empty() || low == "unknown" {
        return "orchestrator-neon".to_string();
    }
    let suffixes = [
        "-tiered-xhigh",
        "-tiered-high",
        "-tiered-medium",
        "-tiered-low",
        "-tiered",
        "-extra-high",
        "-xhigh",
        "-high",
        "-medium",
        "-low",
        "-xlow",
        "-minimal",
        "-max",
    ];
    for suf in suffixes {
        if let Some(stripped) = low.strip_suffix(suf) {
            return stripped.to_string();
        }
    }
    low
}

pub fn resolve_pricing_mode(cfg_mode: &str) -> (&'static str, &'static str) {
    let clean = cfg_mode.trim().to_ascii_lowercase();
    if clean == "promo" {
        return ("promo", "promo");
    }
    if clean == "standard" {
        return ("standard", "standard");
    }
    let today = Local::now().format("%Y-%m-%d").to_string();
    let eff = if today.as_str() >= PROMO_PRICING_CUTOFF_DATE {
        "standard"
    } else {
        "promo"
    };
    ("auto", eff)
}

pub fn resolve_pricing_rates(model_id: &str, eff_mode: &str) -> (f64, f64, f64) {
    let canon = canonical_model_id(model_id);
    if let Some(ov) = lookup_pricing_override(&canon, eff_mode) {
        return ov;
    }
    model_pricing_per_m(&canon, eff_mode)
}

fn pricing_override_cache() -> &'static Mutex<Option<(PathBuf, u64, SystemTime, AHashMap<String, (f64, f64, f64)>)>> {
    static C: OnceLock<Mutex<Option<(PathBuf, u64, SystemTime, AHashMap<String, (f64, f64, f64)>)>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(None))
}

fn lookup_pricing_override(canon: &str, eff_mode: &str) -> Option<(f64, f64, f64)> {
    let p = crate::storage::get_data_dir().join("pricing_override.json");
    let meta = fs::metadata(&p).ok()?;
    let sz = meta.len();
    let mt = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    let mut map_opt = None;
    if let Ok(g) = pricing_override_cache().lock() {
        if let Some((ref cp, csz, cmt, ref cmap)) = *g {
            if *cp == p && csz == sz && cmt == mt {
                map_opt = Some(cmap.clone());
            }
        }
    }
    let map = match map_opt {
        Some(m) => m,
        None => {
            let mut parsed = AHashMap::new();
            if let Ok(raw) = fs::read_to_string(&p) {
                if let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(&raw) {
                    for (k, v) in obj {
                        if let Some(arr) = v.as_array() {
                            if arr.len() >= 3 {
                                if let (Some(a), Some(b), Some(c)) =
                                    (arr[0].as_f64(), arr[1].as_f64(), arr[2].as_f64())
                                {
                                    parsed.insert(k.to_ascii_lowercase(), (a, b, c));
                                }
                            }
                        }
                    }
                }
            }
            if let Ok(mut g) = pricing_override_cache().lock() {
                *g = Some((p, sz, mt, parsed.clone()));
            }
            parsed
        }
    };
    let mode_key = format!("{canon}:{eff_mode}");
    map.get(&mode_key).or_else(|| map.get(canon)).copied()
}

pub fn calc_step_usd_micros(
    model_id: &str,
    inp: i64,
    ca: i64,
    out: i64,
    eff_mode: &str,
) -> i64 {
    let (r_in, r_ca, r_out) = resolve_pricing_rates(model_id, eff_mode);
    let cost =
        (inp.max(0) as f64) * r_in + (ca.max(0) as f64) * r_ca + (out.max(0) as f64) * r_out;
    cost.round() as i64
}

fn user_request_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?is)<USER_REQUEST>\s*(.*?)\s*</USER_REQUEST>").unwrap())
}

fn ws_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\s+").unwrap())
}

pub fn extract_user_request_text(raw: &str) -> String {
    let extracted = if raw.contains("<USER_REQUEST>") || raw.contains("<user_request>") {
        if let Some(cap) = user_request_re().captures(raw) {
            cap.get(1).map(|m| m.as_str()).unwrap_or("")
        } else {
            raw
        }
    } else {
        raw
    };
    let collapsed = ws_re().replace_all(extracted.trim(), " ");
    let mut s = collapsed.into_owned();
    if s.chars().count() > 240 {
        s = s.chars().take(239).collect::<String>() + "…";
    }
    s
}

type TitlesCache = (Vec<(PathBuf, u64, SystemTime)>, Arc<AHashMap<String, String>>);

fn titles_cache() -> &'static Mutex<Option<TitlesCache>> {
    static CACHE: OnceLock<Mutex<Option<TitlesCache>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

pub fn load_conversation_titles_cached() -> (Vec<(PathBuf, u64, SystemTime)>, Arc<AHashMap<String, String>>) {
    let home = env::var_os("USERPROFILE")
        .or_else(|| env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let db_paths = [
        home.join(".gemini").join("antigravity").join("conversation_summaries.db"),
        home.join(".gemini").join("antigravity-ide").join("conversation_summaries.db"),
    ];
    let mut sig: Vec<(PathBuf, u64, SystemTime)> = Vec::with_capacity(2);
    for p in &db_paths {
        if let Ok(meta) = fs::metadata(p) {
            if meta.is_file() {
                sig.push((
                    p.clone(),
                    meta.len(),
                    meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                ));
            }
        }
    }
    if let Ok(g) = titles_cache().lock() {
        if let Some((ref csig, ref cmap)) = *g {
            if *csig == sig {
                return (sig, Arc::clone(cmap));
            }
        }
    }

    let mut out = AHashMap::new();
    for (db_path, _, _) in &sig {
        let Ok(conn) = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY) else {
            continue;
        };
        let Ok(mut stmt) =
            conn.prepare("SELECT conversation_id, title FROM conversation_summaries")
        else {
            continue;
        };
        let Ok(rows) = stmt.query_map([], |row| {
            let cid: String = row.get(0)?;
            let title: String = row.get(1)?;
            Ok((cid, title))
        }) else {
            continue;
        };
        for r in rows.flatten() {
            if !r.0.trim().is_empty() && !r.1.trim().is_empty() {
                out.entry(r.0.trim().to_string())
                    .or_insert_with(|| r.1.trim().to_string());
            }
        }
    }
    let arc = Arc::new(out);
    if let Ok(mut g) = titles_cache().lock() {
        *g = Some((sig.clone(), Arc::clone(&arc)));
    }
    (sig, arc)
}

// ---------- Zero-Allocation RFC3339 & O(1) Civil Calendar ----------

#[inline]
fn fixed_local_offset_secs() -> Option<i64> {
    static FIXED_OFF: OnceLock<Option<i64>> = OnceLock::new();
    *FIXED_OFF.get_or_init(|| {
        let jan = Local.with_ymd_and_hms(2026, 1, 15, 12, 0, 0).single()?;
        let jul = Local.with_ymd_and_hms(2026, 7, 15, 12, 0, 0).single()?;
        let o1 = jan.offset().local_minus_utc() as i64;
        let o2 = jul.offset().local_minus_utc() as i64;
        if o1 == o2 {
            Some(o1)
        } else {
            None
        }
    })
}

#[inline]
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let mp = if m > 2 { m - 3 } else { m + 9 } as u64;
    let doy = (153 * mp + 2) / 5 + d as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

#[inline]
fn civil_from_days(z: i64) -> (i32, u8, u8) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let yr = y + if m <= 2 { 1 } else { 0 };
    (yr as i32, m as u8, d as u8)
}

#[inline]
fn parse_2d(b: &[u8], i: usize) -> Option<u32> {
    let d0 = b[i].wrapping_sub(b'0');
    let d1 = b[i + 1].wrapping_sub(b'0');
    if d0 < 10 && d1 < 10 {
        Some((d0 as u32) * 10 + d1 as u32)
    } else {
        None
    }
}

#[inline]
fn parse_4d(b: &[u8], i: usize) -> Option<i64> {
    Some((parse_2d(b, i)? as i64) * 100 + (parse_2d(b, i + 2)? as i64))
}

#[inline]
fn parse_iso_fast_epoch(s: &str) -> Option<f64> {
    let b = s.trim().as_bytes();
    if b.len() < 19 {
        return None;
    }
    if b[4] != b'-'
        || b[7] != b'-'
        || (b[10] != b'T' && b[10] != b't' && b[10] != b' ')
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }
    let year = parse_4d(b, 0)?;
    let month = parse_2d(b, 5)?;
    let day = parse_2d(b, 8)?;
    let hour = parse_2d(b, 11)?;
    let min = parse_2d(b, 14)?;
    let sec = parse_2d(b, 17)?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || min > 59 || sec > 60 {
        return None;
    }
    let mut idx = 19usize;
    let mut nanos: u32 = 0;
    if idx < b.len() && b[idx] == b'.' {
        idx += 1;
        let mut mul: u32 = 100_000_000;
        let mut digits = 0usize;
        while idx < b.len() && b[idx].is_ascii_digit() {
            if mul > 0 {
                nanos += (b[idx] - b'0') as u32 * mul;
                mul /= 10;
            }
            idx += 1;
            digits += 1;
        }
        if digits == 0 {
            return None;
        }
    }
    let base_secs = days_from_civil(year, month, day) * 86_400
        + (hour as i64) * 3600
        + (min as i64) * 60
        + (sec.min(59) as i64);

    if idx == b.len() {
        if let Some(off) = fixed_local_offset_secs() {
            return Some((base_secs - off) as f64 + (nanos as f64) * 1e-9);
        }
        let nd = NaiveDate::from_ymd_opt(year as i32, month, day)?;
        let ndt = nd.and_hms_nano_opt(hour, min, sec.min(59), nanos)?;
        let dt = Local.from_local_datetime(&ndt).single()?;
        return Some(dt.timestamp() as f64 + (dt.timestamp_subsec_nanos() as f64) * 1e-9);
    }

    match b[idx] {
        b'Z' | b'z' if idx + 1 == b.len() => Some(base_secs as f64 + (nanos as f64) * 1e-9),
        b'+' | b'-' => {
            let sign: i64 = if b[idx] == b'+' { 1 } else { -1 };
            idx += 1;
            let (oh, om) = if idx + 5 == b.len() && b[idx + 2] == b':' {
                (parse_2d(b, idx)?, parse_2d(b, idx + 3)?)
            } else if idx + 4 == b.len() {
                (parse_2d(b, idx)?, parse_2d(b, idx + 2)?)
            } else {
                return None;
            };
            if oh > 23 || om > 59 {
                return None;
            }
            let tz_off = sign * ((oh as i64) * 3600 + (om as i64) * 60);
            Some((base_secs - tz_off) as f64 + (nanos as f64) * 1e-9)
        }
        _ => None,
    }
}

#[inline]
fn parse_step_ts(created_at: Option<&str>, fallback_mtime: f64) -> f64 {
    if let Some(s) = created_at.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(ep) = parse_iso_fast_epoch(s) {
            return ep;
        }
        if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
            return dt.timestamp() as f64 + (dt.timestamp_subsec_nanos() as f64) / 1e9;
        }
        if let Ok(ndt) = NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f") {
            return Local
                .from_local_datetime(&ndt)
                .single()
                .map(|d| d.timestamp() as f64)
                .unwrap_or(fallback_mtime);
        }
    }
    fallback_mtime
}

#[inline]
fn local_day_into(ts: f64, cached_day_num: &mut i64, cached_day_str: &mut String) {
    let sec = ts.floor() as i64;
    if let Some(off) = fixed_local_offset_secs() {
        let day_num = (sec + off).div_euclid(86_400);
        if day_num == *cached_day_num && !cached_day_str.is_empty() {
            return;
        }
        *cached_day_num = day_num;
        let (y, m, d) = civil_from_days(day_num);
        let yr = y.clamp(0, 9999) as u32;
        let buf = [
            b'0' + ((yr / 1000) % 10) as u8,
            b'0' + ((yr / 100) % 10) as u8,
            b'0' + ((yr / 10) % 10) as u8,
            b'0' + (yr % 10) as u8,
            b'-',
            b'0' + (m / 10),
            b'0' + (m % 10),
            b'-',
            b'0' + (d / 10),
            b'0' + (d % 10),
        ];
        cached_day_str.clear();
        cached_day_str.push_str(std::str::from_utf8(&buf).unwrap_or("1970-01-01"));
        return;
    }
    cached_day_str.clear();
    let s = Local
        .timestamp_opt(sec, 0)
        .single()
        .map(|dt| dt.format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| "1970-01-01".to_string());
    cached_day_str.push_str(&s);
}

// ---------- SIMD Byte Pre-Filter & Zero-Copy Typed JSONL Deserializer ----------

struct DiagFinders {
    planner: memmem::Finder<'static>,
    user_input: memmem::Finder<'static>,
    checkpoint: memmem::Finder<'static>,
    compaction: memmem::Finder<'static>,
}

fn diag_finders() -> &'static DiagFinders {
    static F: OnceLock<DiagFinders> = OnceLock::new();
    F.get_or_init(|| DiagFinders {
        planner: memmem::Finder::new(b"\"PLANNER_RESPONSE\""),
        user_input: memmem::Finder::new(b"\"USER_INPUT\""),
        checkpoint: memmem::Finder::new(b"\"CHECKPOINT\""),
        compaction: memmem::Finder::new(b"\"CONTEXT_COMPACTION\""),
    })
}

#[derive(Default)]
struct OptStr<'a>(Option<Cow<'a, str>>);

impl<'de: 'a, 'a> Deserialize<'de> for OptStr<'a> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = OptStr<'de>;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                write!(f, "opt str")
            }
            fn visit_borrowed_str<E: de::Error>(self, v: &'de str) -> Result<Self::Value, E> {
                Ok(OptStr(Some(Cow::Borrowed(v))))
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(OptStr(Some(Cow::Owned(v.to_string()))))
            }
            fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(OptStr(Some(Cow::Owned(v))))
            }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> { Ok(OptStr(None)) }
            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> { Ok(OptStr(None)) }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> { Ok(OptStr(None)) }
            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> { Ok(OptStr(None)) }
            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> { Ok(OptStr(None)) }
            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> { Ok(OptStr(None)) }
            fn visit_seq<A: SeqAccess<'de>>(self, mut s: A) -> Result<Self::Value, A::Error> {
                while s.next_element::<IgnoredAny>()?.is_some() {}
                Ok(OptStr(None))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<Self::Value, A::Error> {
                while m.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(OptStr(None))
            }
        }
        d.deserialize_any(V)
    }
}

#[derive(Default, Clone, Copy)]
struct OptI64(Option<i64>);

impl<'de> Deserialize<'de> for OptI64 {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = OptI64;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                write!(f, "opt i64")
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> { Ok(OptI64(Some(v))) }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> { Ok(OptI64(Some(v as i64))) }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> { Ok(OptI64(Some(v as i64))) }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> { Ok(OptI64(None)) }
            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> { Ok(OptI64(None)) }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> { Ok(OptI64(None)) }
            fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> { Ok(OptI64(None)) }
            fn visit_seq<A: SeqAccess<'de>>(self, mut s: A) -> Result<Self::Value, A::Error> {
                while s.next_element::<IgnoredAny>()?.is_some() {}
                Ok(OptI64(None))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<Self::Value, A::Error> {
                while m.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(OptI64(None))
            }
        }
        d.deserialize_any(V)
    }
}

#[derive(Default)]
struct RawDiagLine<'a> {
    typ: Option<Cow<'a, str>>,
    content: Option<Cow<'a, str>>,
    text: Option<Cow<'a, str>>,
    created_at: Option<Cow<'a, str>>,
    model: Option<Cow<'a, str>>,
    step_index: Option<i64>,
    input_tokens: i64,
    cache_read_tokens: i64,
    output_tokens: i64,
}

impl<'de: 'a, 'a> Deserialize<'de> for RawDiagLine<'a> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = RawDiagLine<'de>;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                write!(f, "diag json line")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut out = RawDiagLine::default();
                while let Some(key) = map.next_key::<Cow<'de, str>>()? {
                    match key.as_ref() {
                        "type" => out.typ = map.next_value::<OptStr<'de>>()?.0,
                        "content" => out.content = map.next_value::<OptStr<'de>>()?.0,
                        "text" => out.text = map.next_value::<OptStr<'de>>()?.0,
                        "created_at" => out.created_at = map.next_value::<OptStr<'de>>()?.0,
                        "model" => out.model = map.next_value::<OptStr<'de>>()?.0,
                        "step_index" => out.step_index = map.next_value::<OptI64>()?.0,
                        "input_tokens" => out.input_tokens = map.next_value::<OptI64>()?.0.unwrap_or(0),
                        "cache_read_tokens" => out.cache_read_tokens = map.next_value::<OptI64>()?.0.unwrap_or(0),
                        "output_tokens" => out.output_tokens = map.next_value::<OptI64>()?.0.unwrap_or(0),
                        _ => {
                            let _ = map.next_value::<IgnoredAny>()?;
                        }
                    }
                }
                Ok(out)
            }
        }
        d.deserialize_map(V)
    }
}

#[derive(Default, Clone)]
struct BinAccum {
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
    cause_waste: [i64; 6],
}

#[derive(Default, Clone)]
struct RollupAccum {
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
    models: BTreeMap<String, [i64; 6]>, // calls, in, ca, out, act_usd_m, waste_usd_m
    causes: BTreeMap<String, [i64; 3]>, // events, waste_in, waste_usd_m
}

impl RollupAccum {
    fn to_json(&self) -> Value {
        let mut primary = String::new();
        let mut best_w = 0i64;
        for (c, arr) in &self.causes {
            if arr[2] > best_w || (arr[2] == best_w && arr[1] > 0 && primary.is_empty()) {
                best_w = arr[2];
                primary = c.clone();
            }
        }
        let mut m_map = Map::new();
        for (k, v) in &self.models {
            m_map.insert(k.clone(), json!(v));
        }
        let mut c_map = Map::new();
        for (k, v) in &self.causes {
            c_map.insert(k.clone(), json!(v));
        }
        json!({
            "calls": self.calls,
            "in": self.in_t,
            "ca": self.ca_t,
            "out": self.out_t,
            "act_usd_m": self.act_usd_m,
            "theo_in": self.theo_in,
            "theo_ca": self.theo_ca,
            "theo_usd_m": self.theo_usd_m,
            "waste_in": self.waste_in,
            "waste_usd_m": self.waste_usd_m,
            "miss_events": self.miss_events,
            "max_mult_x10": self.max_mult_x10,
            "primary_cause": primary,
            "models": Value::Object(m_map),
            "causes": Value::Object(c_map),
        })
    }
}

pub fn load_user_prompts(path: &Path) -> Vec<(String, i64)> {
    let Ok(file) = File::open(path) else {
        return Vec::new();
    };
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let ui_finder = &diag_finders().user_input;
    let mut buf = Vec::with_capacity(4096);
    let mut utf8_tmp = String::new();
    let mut out = Vec::new();
    loop {
        buf.clear();
        let Ok(n) = reader.read_until(b'\n', &mut buf) else {
            break;
        };
        if n == 0 {
            break;
        }
        if ui_finder.find(&buf).is_none() {
            continue;
        }
        let s: &str = match std::str::from_utf8(&buf) {
            Ok(x) => x,
            Err(_) => {
                utf8_tmp.clear();
                utf8_tmp.push_str(&String::from_utf8_lossy(&buf));
                &utf8_tmp
            }
        };
        let Ok(obj) = serde_json::from_str::<RawDiagLine<'_>>(s.trim()) else {
            continue;
        };
        if obj.typ.as_deref() != Some("USER_INPUT") {
            continue;
        }
        let content = obj
            .content
            .as_deref()
            .or(obj.text.as_deref())
            .unwrap_or("");
        let txt = extract_user_request_text(content);
        if !txt.is_empty() {
            let ts = parse_step_ts(obj.created_at.as_deref(), 0.0);
            out.push((txt, (ts * 1000.0).round() as i64));
        }
    }
    out
}

pub fn analyze_transcript_file(
    path: &Path,
    max_ttl_sec: i64,
    eff_mode: &str,
) -> Option<Value> {
    let meta = fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    let file = File::open(path).ok()?;
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let df = diag_finders();

    let mut first_ts: Option<i64> = None;
    let mut last_ts: i64 = 0;
    let mut title_hint = String::new();
    let mut current_prompt = String::new();

    let mut prev_ctx: i64 = 0;
    let mut prev_ts: Option<f64> = None;
    let mut prev_model = String::new();
    let mut recent_healthy_in: f64 = 0.0;
    let mut saw_checkpoint = false;
    let mut saw_prefix_update = false;

    let mut bins: BTreeMap<i64, BinAccum> = BTreeMap::new();
    let mut days: BTreeMap<String, RollupAccum> = BTreeMap::new();
    let mut summary = RollupAccum::default();
    summary.max_mult_x10 = 10;
    let mut anomalies: Vec<Value> = Vec::new();

    let mut raw_buf = Vec::with_capacity(8192);
    let mut utf8_tmp = String::new();
    let mut line_no = 0usize;
    let mut cached_day_num = i64::MIN;
    let mut cached_day_str = String::with_capacity(10);

    loop {
        raw_buf.clear();
        let Ok(n) = reader.read_until(b'\n', &mut raw_buf) else {
            break;
        };
        if n == 0 {
            break;
        }
        let cur_line_no = line_no;
        line_no += 1;

        // SIMD fast pre-filter: skip 80%+ of transcript bytes (TOOL_RESULT, SYSTEM, etc.)
        let hit_planner = df.planner.find(&raw_buf).is_some();
        if !hit_planner
            && df.user_input.find(&raw_buf).is_none()
            && df.checkpoint.find(&raw_buf).is_none()
            && df.compaction.find(&raw_buf).is_none()
        {
            continue;
        }

        let s: &str = match std::str::from_utf8(&raw_buf) {
            Ok(x) => x,
            Err(_) => {
                utf8_tmp.clear();
                utf8_tmp.push_str(&String::from_utf8_lossy(&raw_buf));
                &utf8_tmp
            }
        };
        let trimmed = s.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(obj) = serde_json::from_str::<RawDiagLine<'_>>(trimmed) else {
            continue;
        };
        let stype = obj.typ.as_deref().unwrap_or("");
        if stype == "USER_INPUT" {
            let content = obj
                .content
                .as_deref()
                .or(obj.text.as_deref())
                .unwrap_or("");
            if content.contains("SKILL.md")
                || content.contains("image(s):")
                || content.contains(".user_uploaded")
            {
                saw_prefix_update = true;
            }
            let cleaned = extract_user_request_text(content);
            if !cleaned.is_empty() {
                if title_hint.is_empty() {
                    title_hint = cleaned.chars().take(80).collect();
                }
                current_prompt = cleaned;
            }
            continue;
        }
        if stype == "CHECKPOINT" || stype == "CONTEXT_COMPACTION" {
            saw_checkpoint = true;
            prev_ctx = 0;
            continue;
        }
        if stype != "PLANNER_RESPONSE" {
            continue;
        }

        let in_t = obj.input_tokens.max(0);
        let ca_t = obj.cache_read_tokens.max(0);
        let out_t = obj.output_tokens.max(0);
        if in_t == 0 && ca_t == 0 && out_t == 0 {
            continue;
        }

        let step_ts = parse_step_ts(obj.created_at.as_deref(), mtime);
        let ts_i = step_ts.round() as i64;
        if first_ts.is_none() {
            first_ts = Some(ts_i);
        }
        last_ts = last_ts.max(ts_i);

        let raw_model = obj.model.as_deref().unwrap_or("unknown");
        let model = canonical_model_id(raw_model);
        let step_index = obj.step_index.unwrap_or(cur_line_no as i64);

        let curr_ctx = in_t + ca_t;
        let gap_sec = prev_ts
            .map(|pt| (step_ts - pt).max(0.0).round() as i64)
            .unwrap_or(0);
        let natural_reset = saw_checkpoint
            || prev_ctx <= 0
            || prev_ts
                .map(|pt| (step_ts - pt) > max_ttl_sec as f64)
                .unwrap_or(true)
            || (ca_t == 0 && curr_ctx < (prev_ctx * 55) / 100);

        let expected_ca = if natural_reset {
            0
        } else {
            (prev_ctx - 2048).max(0).min(curr_ctx)
        };
        let waste_in = if expected_ca > ca_t {
            expected_ca - ca_t
        } else {
            0
        };
        let theo_in = (in_t - waste_in).max(0);
        let theo_ca = ca_t + waste_in;

        let act_usd_m = calc_step_usd_micros(&model, in_t, ca_t, out_t, eff_mode);
        let theo_usd_m = calc_step_usd_micros(&model, theo_in, theo_ca, out_t, eff_mode);
        let waste_usd_m = (act_usd_m - theo_usd_m).max(0);

        let base_in = if recent_healthy_in > 200.0 {
            recent_healthy_in
        } else {
            in_t.max(3000) as f64
        };
        let mult_x10 = ((in_t as f64 / base_in.max(1000.0)) * 10.0)
            .round()
            .clamp(10.0, 999.0) as i64;
        if waste_in == 0 && in_t > 0 {
            recent_healthy_in = if recent_healthy_in <= 0.0 {
                in_t as f64
            } else {
                recent_healthy_in * 0.7 + (in_t as f64) * 0.3
            };
        }

        let cause_idx = if waste_in > 0 {
            if !prev_model.is_empty() && model != prev_model {
                1
            } else if gap_sec > 300 {
                2
            } else if ca_t == 0
                && ((mult_x10 >= 20 && prev_ctx >= 30_000) || (in_t >= 50_000 && gap_sec >= 120))
            {
                4
            } else if ca_t > 0 && ca_t >= prev_ctx / 4 && waste_in >= 4000 {
                3
            } else {
                5
            }
        } else {
            0
        };

        let suppressed_prefix = saw_prefix_update && cause_idx == 3 && waste_in < 18_000;
        let is_miss = waste_in >= 4000 && !suppressed_prefix;
        if waste_in >= 2000 && !suppressed_prefix {
            anomalies.push(json!([
                ts_i,
                cause_idx,
                waste_in,
                waste_usd_m,
                gap_sec,
                prev_ctx,
                in_t,
                ca_t,
                mult_x10,
                step_index,
                model,
                current_prompt,
                if prev_model.is_empty() { model.as_str() } else { prev_model.as_str() }
            ]));
        }

        let bin_ep = (ts_i / 60) * 60;
        let b_acc = bins.entry(bin_ep).or_insert_with(|| BinAccum {
            max_mult_x10: 10,
            ..Default::default()
        });
        b_acc.calls += 1;
        b_acc.in_t += in_t;
        b_acc.ca_t += ca_t;
        b_acc.out_t += out_t;
        b_acc.act_usd_m += act_usd_m;
        b_acc.theo_in += theo_in;
        b_acc.theo_ca += theo_ca;
        b_acc.theo_usd_m += theo_usd_m;
        b_acc.waste_in += waste_in;
        b_acc.waste_usd_m += waste_usd_m;
        if is_miss {
            b_acc.miss_events += 1;
        }
        b_acc.max_mult_x10 = b_acc.max_mult_x10.max(mult_x10);
        if (1..=5).contains(&cause_idx) {
            b_acc.cause_waste[cause_idx as usize] += waste_in;
        }

        local_day_into(step_ts, &mut cached_day_num, &mut cached_day_str);
        if !days.contains_key(cached_day_str.as_str()) {
            days.insert(
                cached_day_str.clone(),
                RollupAccum {
                    max_mult_x10: 10,
                    ..Default::default()
                },
            );
        }
        let d_acc = days.get_mut(cached_day_str.as_str()).unwrap();
        for acc in [d_acc, &mut summary] {
            acc.calls += 1;
            acc.in_t += in_t;
            acc.ca_t += ca_t;
            acc.out_t += out_t;
            acc.act_usd_m += act_usd_m;
            acc.theo_in += theo_in;
            acc.theo_ca += theo_ca;
            acc.theo_usd_m += theo_usd_m;
            acc.waste_in += waste_in;
            acc.waste_usd_m += waste_usd_m;
            if is_miss {
                acc.miss_events += 1;
            }
            acc.max_mult_x10 = acc.max_mult_x10.max(mult_x10);
            if let Some(m_entry) = acc.models.get_mut(model.as_str()) {
                m_entry[0] += 1;
                m_entry[1] += in_t;
                m_entry[2] += ca_t;
                m_entry[3] += out_t;
                m_entry[4] += act_usd_m;
                m_entry[5] += waste_usd_m;
            } else {
                acc.models
                    .insert(model.clone(), [1, in_t, ca_t, out_t, act_usd_m, waste_usd_m]);
            }
            if waste_in > 0 && cause_idx >= 1 {
                let cname = idx_to_cause(cause_idx);
                if let Some(c_entry) = acc.causes.get_mut(cname) {
                    if is_miss {
                        c_entry[0] += 1;
                    }
                    c_entry[1] += waste_in;
                    c_entry[2] += waste_usd_m;
                } else {
                    acc.causes
                        .insert(cname.to_string(), [if is_miss { 1 } else { 0 }, waste_in, waste_usd_m]);
                }
            }
        }

        prev_ctx = curr_ctx;
        prev_ts = Some(step_ts);
        prev_model = model;
        saw_checkpoint = false;
        saw_prefix_update = false;
    }

    if summary.calls == 0 {
        return None;
    }

    let bins_arr: Vec<Value> = bins
        .into_iter()
        .map(|(ep, b)| {
            let mut top_c = 0i64;
            let mut best_cw = 0i64;
            for idx in 1..=5usize {
                if b.cause_waste[idx] > best_cw {
                    best_cw = b.cause_waste[idx];
                    top_c = idx as i64;
                }
            }
            json!([
                ep,
                b.calls,
                b.in_t,
                b.ca_t,
                b.out_t,
                b.act_usd_m,
                b.theo_in,
                b.theo_ca,
                b.theo_usd_m,
                b.waste_in,
                b.waste_usd_m,
                b.miss_events,
                top_c,
                b.max_mult_x10,
            ])
        })
        .collect();

    let mut days_map = Map::new();
    for (k, v) in days {
        days_map.insert(k, v.to_json());
    }

    Some(json!({
        "mtime": mtime,
        "size": meta.len(),
        "anom_v": 2,
        "first_ts": first_ts.unwrap_or(0),
        "last_ts": last_ts,
        "title_hint": title_hint,
        "bins": bins_arr,
        "days": Value::Object(days_map),
        "summary": summary.to_json(),
        "anomalies": anomalies,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn test_canonical_model_and_usd_micros() {
        assert_eq!(canonical_model_id("gemini-2.5-pro-high"), "gemini-2.5-pro");
        assert_eq!(canonical_model_id("unknown"), "orchestrator-neon");
        let cost = calc_step_usd_micros("gemini-2.5-pro", 1_000_000, 0, 0, "standard");
        assert!(cost > 0);
        assert_eq!(
            extract_user_request_text("<USER_REQUEST>  Hello\n  world </USER_REQUEST>"),
            "Hello world"
        );
    }

    #[test]
    fn test_analyze_transcript_idle_ttl_and_cold_reload() {
        let now = 1_800_000_000.0;
        let iso = |t: f64| -> String {
            chrono::Utc
                .timestamp_opt(t as i64, 0)
                .single()
                .unwrap()
                .format("%Y-%m-%dT%H:%M:%SZ")
                .to_string()
        };
        let dir = env::temp_dir().join(format!("qm_rust_diag_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let fp = dir.join("transcript.jsonl");
        let lines = vec![
            json!({"step_index": 0, "type": "USER_INPUT", "created_at": iso(now), "content": "<USER_REQUEST>Test cache</USER_REQUEST>"}),
            json!({"step_index": 1, "type": "PLANNER_RESPONSE", "created_at": iso(now + 2.0), "model": "gemini-4-hydrogen-xhigh", "input_tokens": 120_000, "cache_read_tokens": 0, "output_tokens": 300}),
            json!({"step_index": 2, "type": "PLANNER_RESPONSE", "created_at": iso(now + 10.0), "model": "gemini-4-hydrogen-xhigh", "input_tokens": 2_000, "cache_read_tokens": 120_000, "output_tokens": 300}),
            json!({"step_index": 3, "type": "USER_INPUT", "created_at": iso(now + 180.0), "content": "<USER_REQUEST>Continue</USER_REQUEST>"}),
            json!({"step_index": 4, "type": "PLANNER_RESPONSE", "created_at": iso(now + 182.0), "model": "gemini-4-hydrogen-xhigh", "input_tokens": 126_000, "cache_read_tokens": 0, "output_tokens": 400}),
        ];
        let body = lines
            .into_iter()
            .map(|l| l.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(&fp, body).unwrap();

        let out = analyze_transcript_file(&fp, 3600, "standard").unwrap();
        assert!(out["summary"]["waste_in"].as_i64().unwrap() > 100_000);
        assert_eq!(out["summary"]["miss_events"], 1);
        assert_eq!(out["anomalies"][0][1], 4); // cold_reload

        let _ = fs::remove_dir_all(&dir);
    }
}
