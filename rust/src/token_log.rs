use crate::cache_diag::{
    analyze_transcript_file, load_conversation_titles_cached, resolve_pricing_mode,
};
use crate::constants::{TOKEN_CACHE_VERSION, TRANSCRIPT_ROOTS_ENV};
use crate::storage::{get_data_dir, load_token_cache, save_token_cache};
use ahash::AHashMap;
use serde_json::{json, Map, Value};
use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

static SCAN_CACHE: Mutex<Option<(Instant, Vec<(String, PathBuf, f64, u64)>)>> = Mutex::new(None);

#[derive(PartialEq, Eq)]
struct DiagCacheKey {
    data_dir: PathBuf,
    max_ttl_sec: i64,
    cfg_mode: &'static str,
    eff_mode: &'static str,
    scan_count: usize,
    scan_sum_size: u64,
    scan_max_mtime_ms: u64,
    titles_sig: Vec<(PathBuf, u64, SystemTime)>,
}

fn diag_mem_cache() -> &'static Mutex<Option<(DiagCacheKey, Arc<Value>)>> {
    static C: OnceLock<Mutex<Option<(DiagCacheKey, Arc<Value>)>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(None))
}

fn raw_token_cache_mem() -> &'static Mutex<Option<(PathBuf, Value)>> {
    static C: OnceLock<Mutex<Option<(PathBuf, Value)>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(None))
}

pub fn transcript_roots() -> Vec<PathBuf> {
    if let Ok(raw) = env::var(TRANSCRIPT_ROOTS_ENV) {
        let roots: Vec<PathBuf> = raw
            .split(|c| c == ';' || (cfg!(not(windows)) && c == ':'))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .collect();
        if !roots.is_empty() {
            return roots;
        }
    }
    let home = env::var_os("USERPROFILE")
        .or_else(|| env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    vec![
        home.join(".gemini").join("antigravity"),
        home.join(".gemini").join("antigravity-ide"),
        home.join(".gemini").join("antigravity-cli"),
    ]
}

struct ActivityCache {
    last_hot: Option<PathBuf>,
    last_false_at: Option<Instant>,
    last_false_window: f64,
}

fn activity_cache() -> &'static Mutex<ActivityCache> {
    static C: OnceLock<Mutex<ActivityCache>> = OnceLock::new();
    C.get_or_init(|| {
        Mutex::new(ActivityCache {
            last_hot: None,
            last_false_at: None,
            last_false_window: 0.0,
        })
    })
}

fn is_file_modified_within(p: &PathBuf, cutoff: f64, max_ts: f64) -> bool {
    if let Ok(meta) = fs::metadata(p) {
        if meta.is_file() {
            if let Ok(mt) = meta.modified() {
                let m_sec = mt
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs_f64();
                return m_sec >= cutoff && m_sec <= max_ts;
            }
        }
    }
    false
}

/// Fast local-disk check for whether any conversation transcript was modified within `window_sec`.
/// Short-circuits via cached hot transcript (1 stat op) and caches negative scans for 10s.
pub fn has_recent_transcript_activity(window_sec: f64, now: f64) -> bool {
    if window_sec <= 0.0 || now <= 0.0 {
        return false;
    }
    let cutoff = now - window_sec;
    let max_ts = now + 15.0;
    let custom_env = env::var(TRANSCRIPT_ROOTS_ENV)
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);

    if !custom_env {
        if let Ok(g) = activity_cache().lock() {
            if let Some(ref hot) = g.last_hot {
                if is_file_modified_within(hot, cutoff, max_ts) {
                    return true;
                }
            }
            if let Some(at) = g.last_false_at {
                if at.elapsed().as_secs_f64() < 10.0
                    && (g.last_false_window - window_sec).abs() < 1.0
                {
                    return false;
                }
            }
        }
    }

    let mut found: Option<PathBuf> = None;
    'outer: for root in transcript_roots() {
        let brain = root.join("brain");
        let Ok(rd) = fs::read_dir(&brain) else {
            continue;
        };
        for entry in rd.flatten() {
            if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let logs = entry.path().join(".system_generated").join("logs");
            for fname in ["transcript.jsonl", "transcript_full.jsonl"] {
                let p = logs.join(fname);
                if is_file_modified_within(&p, cutoff, max_ts) {
                    found = Some(p);
                    break 'outer;
                }
            }
        }
    }

    if !custom_env {
        if let Ok(mut g) = activity_cache().lock() {
            if found.is_some() {
                g.last_hot = found.clone();
                g.last_false_at = None;
            } else {
                g.last_hot = None;
                g.last_false_at = Some(Instant::now());
                g.last_false_window = window_sec;
            }
        }
    }
    found.is_some()
}

fn scan_transcript_files_mode(compact_first: bool) -> Vec<(String, PathBuf, f64, u64)> {
    let custom_env = env::var(TRANSCRIPT_ROOTS_ENV)
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    if !custom_env && compact_first {
        if let Ok(guard) = SCAN_CACHE.lock() {
            if let Some((ts, ref list)) = *guard {
                if ts.elapsed().as_secs_f64() < 3.0 {
                    return list.clone();
                }
            }
        }
    }

    let mut by_cid: AHashMap<String, (PathBuf, f64, u64, bool)> = AHashMap::new();
    for root in transcript_roots() {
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
            let full_p = logs.join("transcript_full.jsonl");
            let compact_p = logs.join("transcript.jsonl");
            // Prefer compact transcript.jsonl (5-20x faster) when enabled; fall back to full.
            let (first_p, first_pref, second_p, second_pref) = if compact_first {
                (compact_p, true, full_p, false)
            } else {
                (full_p, true, compact_p, false)
            };
            let (chosen, is_pref, meta) = if let Ok(m) = fs::metadata(&first_p) {
                if m.is_file() {
                    (first_p, first_pref, m)
                } else if let Ok(m2) = fs::metadata(&second_p) {
                    if m2.is_file() {
                        (second_p, second_pref, m2)
                    } else {
                        continue;
                    }
                } else {
                    continue;
                }
            } else if let Ok(m2) = fs::metadata(&second_p) {
                if m2.is_file() {
                    (second_p, second_pref, m2)
                } else {
                    continue;
                }
            } else {
                continue;
            };
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs_f64())
                .unwrap_or(0.0);
            let size = meta.len();
            by_cid
                .entry(cid)
                .and_modify(|cur| {
                    if (is_pref && !cur.3) || (is_pref == cur.3 && mtime > cur.1) {
                        *cur = (chosen.clone(), mtime, size, is_pref);
                    }
                })
                .or_insert((chosen, mtime, size, is_pref));
        }
    }

    let mut out: Vec<(String, PathBuf, f64, u64)> = by_cid
        .into_iter()
        .map(|(cid, (p, m, sz, _))| (cid, p, m, sz))
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));

    if !custom_env && compact_first {
        if let Ok(mut guard) = SCAN_CACHE.lock() {
            *guard = Some((Instant::now(), out.clone()));
        }
    }
    out
}

fn scan_transcript_files() -> Vec<(String, PathBuf, f64, u64)> {
    scan_transcript_files_mode(true)
}

pub fn find_conversation_transcript_path(cid: &str) -> Option<PathBuf> {
    let target = cid.trim();
    if target.is_empty() {
        return None;
    }
    for root in transcript_roots() {
        let logs = root
            .join("brain")
            .join(target)
            .join(".system_generated")
            .join("logs");
        let full_p = logs.join("transcript_full.jsonl");
        if full_p.is_file() {
            return Some(full_p);
        }
        let compact_p = logs.join("transcript.jsonl");
        if compact_p.is_file() {
            return Some(compact_p);
        }
    }
    None
}

pub fn load_token_diagnostics(st: &Value) -> Arc<Value> {
    let cfg = st.get("config").unwrap_or(&Value::Null);
    let max_ttl_sec = cfg
        .get("cache_ttl_sec")
        .and_then(|v| v.as_i64())
        .unwrap_or(3600)
        .clamp(300, 3600);
    let raw_price_mode = cfg
        .get("pricing_mode")
        .and_then(|v| v.as_str())
        .unwrap_or("auto");
    let (cfg_mode, eff_mode) = resolve_pricing_mode(raw_price_mode);
    let expected_cfg = json!([max_ttl_sec, cfg_mode, eff_mode]);

    let dd = get_data_dir();
    let scanned = scan_transcript_files();
    let (titles_sig, titles) = load_conversation_titles_cached();

    let mut scan_sum_size = 0u64;
    let mut scan_max_mt = 0.0f64;
    for (_, _, mt, sz) in &scanned {
        scan_sum_size = scan_sum_size.saturating_add(*sz);
        if *mt > scan_max_mt {
            scan_max_mt = *mt;
        }
    }
    let diag_key = DiagCacheKey {
        data_dir: dd.clone(),
        max_ttl_sec,
        cfg_mode,
        eff_mode,
        scan_count: scanned.len(),
        scan_sum_size,
        scan_max_mtime_ms: (scan_max_mt * 1000.0).round() as u64,
        titles_sig,
    };

    let custom_env = env::var(TRANSCRIPT_ROOTS_ENV)
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    if !custom_env {
        if let Ok(g) = diag_mem_cache().lock() {
            if let Some((ref ck, ref arc_v)) = *g {
                if *ck == diag_key {
                    return Arc::clone(arc_v);
                }
            }
        }
    }

    let mut cache = {
        let mem_hit = if !custom_env {
            raw_token_cache_mem()
                .lock()
                .ok()
                .and_then(|mut g| g.take().filter(|(p, _)| *p == dd).map(|(_, v)| v))
        } else {
            None
        };
        mem_hit.unwrap_or_else(load_token_cache)
    };
    if !cache.get("files").is_some_and(|x| x.is_object()) {
        cache = json!({"v": TOKEN_CACHE_VERSION, "files": {}});
    }
    let files_map = cache
        .get_mut("files")
        .and_then(|v| v.as_object_mut())
        .expect("token cache files object");

    // Partition into cache hits vs stale/missing files
    let mut misses: Vec<(usize, &str, &PathBuf, u64)> = Vec::new();
    for (idx, (cid, path, mtime, size)) in scanned.iter().enumerate() {
        let hit = files_map.get(cid).is_some_and(|entry| {
            let same_mtime =
                (entry.get("mtime").and_then(|v| v.as_f64()).unwrap_or(-1.0) - *mtime).abs() < 1e-4;
            let same_size = entry.get("size").and_then(|v| v.as_u64()) == Some(*size);
            let same_v = entry.get("anom_v").and_then(|v| v.as_i64()) == Some(2);
            let same_cfg = entry.get("cfg") == Some(&expected_cfg);
            same_mtime && same_size && same_v && same_cfg
        });
        if !hit {
            misses.push((idx, cid.as_str(), path, *size));
        }
    }

    let scanned_set: ahash::AHashSet<&str> = scanned.iter().map(|(cid, _, _, _)| cid.as_str()).collect();
    let pre_len = files_map.len();
    // Garbage-collect orphaned conversation entries deleted from disk
    files_map.retain(|k, _| scanned_set.contains(k.as_str()));
    let mut dirty = files_map.len() != pre_len;
    if !misses.is_empty() {
        // LPT scheduling: parse largest transcripts first across all CPU cores!
        misses.sort_by(|a, b| b.3.cmp(&a.3));
        let fresh_rows: Vec<(String, Value)> = if misses.len() == 1 {
            let (_, cid, path, _) = misses[0];
            if let Some(mut fresh) = analyze_transcript_file(path, max_ttl_sec, eff_mode) {
                if let Some(obj) = fresh.as_object_mut() {
                    obj.insert("cfg".into(), expected_cfg.clone());
                }
                vec![(cid.to_string(), fresh)]
            } else {
                Vec::new()
            }
        } else {
            let n_threads = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(8)
                .min(misses.len());
            let next_i = AtomicUsize::new(0);
            let out_mu: Mutex<Vec<(String, Value)>> = Mutex::new(Vec::with_capacity(misses.len()));
            std::thread::scope(|s| {
                for _ in 0..n_threads {
                    s.spawn(|| {
                        let mut local = Vec::new();
                        loop {
                            let j = next_i.fetch_add(1, Ordering::Relaxed);
                            if j >= misses.len() {
                                break;
                            }
                            let (_, cid, path, _) = misses[j];
                            if let Some(mut fresh) =
                                analyze_transcript_file(path, max_ttl_sec, eff_mode)
                            {
                                if let Some(obj) = fresh.as_object_mut() {
                                    obj.insert("cfg".into(), expected_cfg.clone());
                                }
                                local.push((cid.to_string(), fresh));
                            }
                        }
                        if !local.is_empty() {
                            if let Ok(mut g) = out_mu.lock() {
                                g.extend(local);
                            }
                        }
                    });
                }
            });
            out_mu.into_inner().unwrap_or_default()
        };

        for (cid, fresh) in fresh_rows {
            files_map.insert(cid, fresh);
            dirty = true;
        }
    }

    let mut convs_out = Map::with_capacity(scanned.len());
    for (cid, _, _, _) in &scanned {
        let Some(entry) = files_map.get(cid) else {
            continue;
        };
        let mut rec = entry.clone();
        let title = titles
            .get(cid)
            .cloned()
            .filter(|s| !s.is_empty())
            .or_else(|| {
                rec.get("title_hint")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_else(|| cid.chars().take(8).collect());
        if let Some(obj) = rec.as_object_mut() {
            obj.insert("title".into(), json!(title));
        }
        convs_out.insert(cid.clone(), rec);
    }

    if dirty {
        cache["v"] = json!(TOKEN_CACHE_VERSION);
        save_token_cache(&cache);
    }

    if !custom_env {
        if let Ok(mut g) = raw_token_cache_mem().lock() {
            *g = Some((dd, cache));
        }
    }

    let result = Arc::new(json!({
        "conversations": Value::Object(convs_out),
        "pricing_mode": eff_mode,
        "cache_ttl_sec": max_ttl_sec,
    }));

    if !custom_env {
        if let Ok(mut g) = diag_mem_cache().lock() {
            *g = Some((diag_key, Arc::clone(&result)));
        }
    }
    result
}

pub fn load_conversation_detail(st: &Value, cid: &str) -> Option<Value> {
    let clean_cid = cid.trim();
    if clean_cid.is_empty() {
        return None;
    }
    let diag = load_token_diagnostics(st);
    diag.get("conversations")
        .and_then(|c| c.get(clean_cid))
        .cloned()
        .or_else(|| {
            let path = find_conversation_transcript_path(clean_cid)?;
            let cfg = st.get("config").unwrap_or(&Value::Null);
            let max_ttl_sec = cfg
                .get("cache_ttl_sec")
                .and_then(|v| v.as_i64())
                .unwrap_or(3600)
                .clamp(300, 3600);
            let raw_mode = cfg
                .get("pricing_mode")
                .and_then(|v| v.as_str())
                .unwrap_or("auto");
            let (_, eff_mode) = resolve_pricing_mode(raw_mode);
            let mut rec = analyze_transcript_file(&path, max_ttl_sec, eff_mode)?;
            let (_, titles) = load_conversation_titles_cached();
            let title = titles
                .get(clean_cid)
                .cloned()
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    rec.get("title_hint")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                })
                .unwrap_or_else(|| clean_cid.chars().take(8).collect());
            if let Some(obj) = rec.as_object_mut() {
                obj.insert("title".into(), json!(title));
            }
            Some(rec)
        })
}
