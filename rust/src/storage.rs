use crate::constants::{
    avatar_re, default_config, is_gemini_label, normalize_label, valid_choice,
    CONV_ACCOUNTS_TTL_SEC, DATA_DIR_ENV, DEFAULT_STOP_COOLDOWN_SEC, MAX_CONV_ACCOUNTS,
    MAX_STOP_COOLDOWN_SEC, MIN_STOP_COOLDOWN_SEC, STATE_VERSION, TOKEN_CACHE_VERSION,
};
use chrono::Local;
use serde_json::{json, Map, Value};
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::net::UdpSocket;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

fn log_mutex() -> &'static Mutex<()> {
    static M: OnceLock<Mutex<()>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(()))
}

fn process_notify_token() -> &'static str {
    static TOK: OnceLock<String> = OnceLock::new();
    TOK.get_or_init(|| {
        let mut seed = std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64;
        seed ^= (std::process::id() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let a = seed.wrapping_add(0xBF58_476D_1CE4_E5B9);
        let b = a ^ (a >> 30);
        let c = b.wrapping_mul(0x94D0_49BB_1331_11EB);
        let d = (c ^ (c >> 31)).wrapping_add(seed.rotate_left(17));
        format!("{c:016x}{d:016x}")
    })
}

fn next_tmp_path(path: &Path, tag: &str) -> PathBuf {
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    path.with_extension(format!("{tag}.{}.{seq}", std::process::id()))
}

type StateCacheEntry = (PathBuf, u64, SystemTime, Arc<Value>);

fn state_mem_cache() -> &'static Mutex<Option<StateCacheEntry>> {
    static CACHE: OnceLock<Mutex<Option<StateCacheEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn invalidate_state_cache() {
    if let Ok(mut g) = state_mem_cache().lock() {
        *g = None;
    }
}

pub fn token_cache_bin_path() -> PathBuf {
    get_data_dir().join(format!("token_cache_v{TOKEN_CACHE_VERSION}.bin"))
}

// Compact lossless binary codec for serde_json::Value (8x-10x faster than parsing 2.65 MB JSON DOM)
const QMB_MAGIC: &[u8; 4] = b"QMB2";

fn enc_val(v: &Value, out: &mut Vec<u8>) {
    match v {
        Value::Null => out.push(0),
        Value::Bool(false) => out.push(1),
        Value::Bool(true) => out.push(2),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                out.push(3);
                out.extend_from_slice(&i.to_le_bytes());
            } else if let Some(u) = n.as_u64() {
                out.push(4);
                out.extend_from_slice(&u.to_le_bytes());
            } else {
                out.push(5);
                out.extend_from_slice(&n.as_f64().unwrap_or(0.0).to_le_bytes());
            }
        }
        Value::String(s) => {
            out.push(6);
            let b = s.as_bytes();
            out.extend_from_slice(&(b.len() as u32).to_le_bytes());
            out.extend_from_slice(b);
        }
        Value::Array(arr) => {
            out.push(7);
            out.extend_from_slice(&(arr.len() as u32).to_le_bytes());
            for el in arr {
                enc_val(el, out);
            }
        }
        Value::Object(map) => {
            out.push(8);
            out.extend_from_slice(&(map.len() as u32).to_le_bytes());
            for (k, val) in map {
                let kb = k.as_bytes();
                out.extend_from_slice(&(kb.len() as u32).to_le_bytes());
                out.extend_from_slice(kb);
                enc_val(val, out);
            }
        }
    }
}

fn dec_u32(buf: &[u8], pos: &mut usize) -> Option<u32> {
    let end = pos.checked_add(4)?;
    if end > buf.len() {
        return None;
    }
    let v = u32::from_le_bytes([buf[*pos], buf[*pos + 1], buf[*pos + 2], buf[*pos + 3]]);
    *pos = end;
    Some(v)
}

fn dec_val(buf: &[u8], pos: &mut usize) -> Option<Value> {
    let tag = *buf.get(*pos)?;
    *pos += 1;
    match tag {
        0 => Some(Value::Null),
        1 => Some(Value::Bool(false)),
        2 => Some(Value::Bool(true)),
        3 => {
            let end = pos.checked_add(8)?;
            if end > buf.len() {
                return None;
            }
            let mut b = [0u8; 8];
            b.copy_from_slice(&buf[*pos..end]);
            *pos = end;
            Some(Value::Number(serde_json::Number::from(i64::from_le_bytes(b))))
        }
        4 => {
            let end = pos.checked_add(8)?;
            if end > buf.len() {
                return None;
            }
            let mut b = [0u8; 8];
            b.copy_from_slice(&buf[*pos..end]);
            *pos = end;
            Some(Value::Number(serde_json::Number::from(u64::from_le_bytes(b))))
        }
        5 => {
            let end = pos.checked_add(8)?;
            if end > buf.len() {
                return None;
            }
            let mut b = [0u8; 8];
            b.copy_from_slice(&buf[*pos..end]);
            *pos = end;
            let f = f64::from_le_bytes(b);
            Some(serde_json::Number::from_f64(f).map(Value::Number).unwrap_or(Value::Null))
        }
        6 => {
            let len = dec_u32(buf, pos)? as usize;
            let end = pos.checked_add(len)?;
            if end > buf.len() {
                return None;
            }
            let s = std::str::from_utf8(&buf[*pos..end]).ok()?.to_string();
            *pos = end;
            Some(Value::String(s))
        }
        7 => {
            let len = dec_u32(buf, pos)? as usize;
            if len > 2_000_000 {
                return None;
            }
            let mut arr = Vec::with_capacity(len.min(4096));
            for _ in 0..len {
                arr.push(dec_val(buf, pos)?);
            }
            Some(Value::Array(arr))
        }
        8 => {
            let len = dec_u32(buf, pos)? as usize;
            if len > 2_000_000 {
                return None;
            }
            let mut m = Map::with_capacity(len.min(4096));
            for _ in 0..len {
                let klen = dec_u32(buf, pos)? as usize;
                let kend = pos.checked_add(klen)?;
                if kend > buf.len() {
                    return None;
                }
                let k = std::str::from_utf8(&buf[*pos..kend]).ok()?.to_string();
                *pos = kend;
                let v = dec_val(buf, pos)?;
                m.insert(k, v);
            }
            Some(Value::Object(m))
        }
        _ => None,
    }
}

pub fn encode_value_bin(v: &Value) -> Vec<u8> {
    let mut out = Vec::with_capacity(64 * 1024);
    out.extend_from_slice(QMB_MAGIC);
    enc_val(v, &mut out);
    out
}

pub fn decode_value_bin(bytes: &[u8]) -> Option<Value> {
    if bytes.len() < 5 || &bytes[..4] != QMB_MAGIC {
        return None;
    }
    let mut pos = 4usize;
    let v = dec_val(bytes, &mut pos)?;
    if pos != bytes.len() {
        return None;
    }
    Some(v)
}

const MAX_LOG_BYTES: u64 = 100 * 1024;
const TRIM_LOG_BYTES: usize = 50 * 1024;
const LOCK_STALE_SEC: u64 = 12;
const LOCK_TIMEOUT_SEC: f64 = 6.0;
const AGY_FETCH_LOCK_STALE_SEC: u64 = 35;

const LEGACY_DATA_FILES: &[&str] = &[
    "state.json",
    "quota.log",
    "reset_research.json",
    "token_cache_v2.json",
];

pub fn now_epoch() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

pub fn plugin_root() -> PathBuf {
    if let Ok(exe) = env::current_exe() {
        let mut dir_opt = exe.parent().map(|p| p.to_path_buf());
        for _ in 0..4 {
            if let Some(dir) = dir_opt.clone() {
                if dir.join("plugin.json").is_file() || dir.join("ui").join("app.html").is_file() {
                    return dir;
                }
                dir_opt = dir.parent().map(|p| p.to_path_buf());
            }
        }
    }
    if let Ok(cwd) = env::current_dir() {
        if cwd.join("plugin.json").is_file() {
            return cwd;
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn migrate_legacy_data_files(src_dir: &Path, dst_dir: &Path) {
    let Ok(src_abs) = fs::canonicalize(src_dir) else {
        return;
    };
    let Ok(dst_abs) = fs::canonicalize(dst_dir) else {
        return;
    };
    if src_abs == dst_abs {
        return;
    }
    for fname in LEGACY_DATA_FILES {
        let src = src_abs.join(fname);
        let dst = dst_abs.join(fname);
        if src.is_file() && !dst.exists() {
            let _ = fs::copy(&src, &dst);
        }
    }
}

pub fn get_data_dir() -> PathBuf {
    if let Ok(env_dir) = env::var(DATA_DIR_ENV) {
        let t = env_dir.trim();
        if !t.is_empty() {
            let p = PathBuf::from(t);
            let _ = fs::create_dir_all(&p);
            return p;
        }
    }
    let root = plugin_root();
    let legacy_dir = root.join("data");
    if let Ok(pdata) = env::var("PLUGIN_DATA") {
        let t = pdata.trim();
        if !t.is_empty() {
            let p = PathBuf::from(t);
            if fs::create_dir_all(&p).is_ok() {
                if legacy_dir.is_dir() {
                    migrate_legacy_data_files(&legacy_dir, &p);
                }
                return p;
            }
        }
    }
    if let Some(home) = env::var_os("USERPROFILE").or_else(|| env::var_os("HOME")) {
        let host_pdata = PathBuf::from(home)
            .join(".gemini")
            .join("antigravity")
            .join("plugin_data")
            .join("quota-matrix");
        if host_pdata.join("state.json").is_file() {
            return host_pdata;
        }
    }
    let _ = fs::create_dir_all(&legacy_dir);
    legacy_dir
}

pub fn state_path() -> PathBuf {
    get_data_dir().join("state.json")
}

pub fn log_path() -> PathBuf {
    get_data_dir().join("quota.log")
}

pub fn lock_path() -> PathBuf {
    get_data_dir().join("state.lock")
}

pub fn agy_fetch_lock_path() -> PathBuf {
    get_data_dir().join("agy_fetch.lock")
}

pub fn notify_port_path() -> PathBuf {
    get_data_dir().join("mcp_notify.json")
}

pub fn token_cache_path() -> PathBuf {
    get_data_dir().join(format!("token_cache_v{TOKEN_CACHE_VERSION}.json"))
}

pub fn log_msg(msg: &str) {
    let _g = log_mutex().lock().unwrap_or_else(|e| e.into_inner());
    let lp = log_path();
    if let Ok(meta) = fs::metadata(&lp) {
        if meta.len() > MAX_LOG_BYTES {
            if let Ok(bytes) = fs::read(&lp) {
                let raw_start = bytes.len().saturating_sub(TRIM_LOG_BYTES);
                // Advance to next newline boundary so UTF-8 multibyte chars & log lines stay intact
                let start = bytes[raw_start..]
                    .iter()
                    .position(|&b| b == b'\n')
                    .map(|p| raw_start + p + 1)
                    .unwrap_or(raw_start);
                let tail = &bytes[start.min(bytes.len())..];
                atomic_write_bytes(&lp, tail);
            }
        }
    }
    let ts = Local::now().format("%Y-%m-%d %H:%M:%S");
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&lp) {
        let _ = writeln!(f, "[{ts}] {msg}");
    }
}

pub fn read_recent_logs_sanitized(limit: usize) -> Vec<String> {
    let lp = log_path();
    let Ok(raw) = fs::read(&lp) else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&raw);
    let email_re = regex::Regex::new(r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}").unwrap();
    let path_user_re = regex::Regex::new(r"(?i)(?:[A-Z]:\\Users\\|/Users/|/home/)[^\\/\s:]+").unwrap();
    let lines: Vec<String> = text
        .lines()
        .rev()
        .take(limit.clamp(1, 200))
        .map(|l| {
            let s1 = email_re.replace_all(l, "<redacted-email>");
            path_user_re.replace_all(&s1, "<user-home>").to_string()
        })
        .collect();
    lines.into_iter().rev().collect()
}

pub struct StateLockGuard {
    file: Option<File>,
    path: PathBuf,
    acquired: bool,
}

impl StateLockGuard {
    #[allow(dead_code)]
    pub fn is_acquired(&self) -> bool {
        self.acquired
    }
}

#[cfg(windows)]
fn try_os_lock_exclusive(file: &File) -> bool {
    use std::os::windows::io::AsRawHandle;
    #[repr(C)]
    struct Overlapped {
        internal: usize,
        internal_high: usize,
        offset: u32,
        offset_high: u32,
        h_event: isize,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn LockFileEx(
            h_file: isize,
            dw_flags: u32,
            dw_reserved: u32,
            n_bytes_low: u32,
            n_bytes_high: u32,
            lp_overlapped: *mut Overlapped,
        ) -> i32;
    }
    const LOCKFILE_EXCLUSIVE_LOCK: u32 = 0x0000_0002;
    const LOCKFILE_FAIL_IMMEDIATELY: u32 = 0x0000_0001;
    let mut ov = Overlapped {
        internal: 0,
        internal_high: 0,
        offset: 0,
        offset_high: 0,
        h_event: 0,
    };
    unsafe {
        LockFileEx(
            file.as_raw_handle() as isize,
            LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
            0,
            1,
            0,
            &mut ov,
        ) != 0
    }
}

#[cfg(windows)]
fn os_unlock_file(file: &File) {
    use std::os::windows::io::AsRawHandle;
    #[repr(C)]
    struct Overlapped {
        internal: usize,
        internal_high: usize,
        offset: u32,
        offset_high: u32,
        h_event: isize,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn UnlockFileEx(
            h_file: isize,
            dw_reserved: u32,
            n_bytes_low: u32,
            n_bytes_high: u32,
            lp_overlapped: *mut Overlapped,
        ) -> i32;
    }
    let mut ov = Overlapped {
        internal: 0,
        internal_high: 0,
        offset: 0,
        offset_high: 0,
        h_event: 0,
    };
    unsafe {
        let _ = UnlockFileEx(file.as_raw_handle() as isize, 0, 1, 0, &mut ov);
    }
}

#[cfg(unix)]
fn try_os_lock_exclusive(file: &File) -> bool {
    use std::os::unix::io::AsRawFd;
    extern "C" {
        fn flock(fd: i32, operation: i32) -> i32;
    }
    const LOCK_EX: i32 = 2;
    const LOCK_NB: i32 = 4;
    unsafe { flock(file.as_raw_fd(), LOCK_EX | LOCK_NB) == 0 }
}

#[cfg(unix)]
fn os_unlock_file(file: &File) {
    use std::os::unix::io::AsRawFd;
    extern "C" {
        fn flock(fd: i32, operation: i32) -> i32;
    }
    const LOCK_UN: i32 = 8;
    unsafe {
        let _ = flock(file.as_raw_fd(), LOCK_UN);
    }
}

impl Drop for StateLockGuard {
    fn drop(&mut self) {
        if let Some(f) = self.file.take() {
            if self.acquired {
                os_unlock_file(&f);
            }
            drop(f);
        }
        let _ = &self.path;
    }
}

/// Acquires an OS-level exclusive lock (auto-released by kernel on crash — zero zombie locks).
pub fn try_state_lock() -> Option<StateLockGuard> {
    let lp = lock_path();
    if let Some(parent) = lp.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let deadline = Instant::now() + Duration::from_secs_f64(LOCK_TIMEOUT_SEC);
    while Instant::now() < deadline {
        match OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&lp)
        {
            Ok(mut f) => {
                if try_os_lock_exclusive(&f) {
                    let _ = f.set_len(0);
                    let _ = write!(f, "{}", std::process::id());
                    return Some(StateLockGuard {
                        file: Some(f),
                        path: lp,
                        acquired: true,
                    });
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(_) => {
                thread::sleep(Duration::from_millis(25));
            }
        }
    }
    let _ = LOCK_STALE_SEC;
    None
}

pub fn state_lock() -> StateLockGuard {
    try_state_lock().unwrap_or_else(|| StateLockGuard {
        file: None,
        path: lock_path(),
        acquired: false,
    })
}

pub struct AgyFetchLockGuard {
    path: PathBuf,
}

impl Drop for AgyFetchLockGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn try_create_agy_fetch_lock(lp: &Path) -> Option<AgyFetchLockGuard> {
    if let Some(parent) = lp.parent() {
        let _ = fs::create_dir_all(parent);
    }
    for _ in 0..2 {
        match OpenOptions::new().write(true).create_new(true).open(lp) {
            Ok(mut f) => {
                let _ = write!(f, "{}", std::process::id());
                return Some(AgyFetchLockGuard {
                    path: lp.to_path_buf(),
                });
            }
            Err(_) => {
                let stale = fs::metadata(lp)
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .map(|mt| mt.elapsed().unwrap_or_default().as_secs() > AGY_FETCH_LOCK_STALE_SEC)
                    .unwrap_or(false);
                if stale {
                    let _ = fs::remove_file(lp);
                    continue;
                }
                return None;
            }
        }
    }
    None
}

/// Non-blocking cross-process single-flight lock for `agy usage --json`.
pub fn try_agy_fetch_lock() -> Option<AgyFetchLockGuard> {
    try_create_agy_fetch_lock(&agy_fetch_lock_path())
}

/// Blocking cross-process lock for manual refreshes (`refresh_quota_now` / `probe_agy_quota`).
pub fn wait_agy_fetch_lock(max_wait_sec: f64) -> Option<AgyFetchLockGuard> {
    let lp = agy_fetch_lock_path();
    let deadline = Instant::now() + Duration::from_secs_f64(max_wait_sec.clamp(0.5, 30.0));
    loop {
        if let Some(g) = try_create_agy_fetch_lock(&lp) {
            return Some(g);
        }
        if Instant::now() >= deadline {
            return None;
        }
        thread::sleep(Duration::from_millis(80));
    }
}

pub fn default_state() -> Value {
    json!({
        "version": STATE_VERSION,
        "current": Value::Null,
        "accounts": {},
        "config": default_config(),
        "connected": false,
        "last_error": "",
        "last_poll": 0.0,
        "status_state": "offline",
        "consecutive_errors": 0,
        "spans": [],
        "conv_accounts": {},
        "conv_account_overrides": {}
    })
}

pub fn sanitize_config(raw: Option<&Value>, current: Option<&Value>) -> Value {
    let mut merged = current
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_else(|| default_config().as_object().unwrap().clone());
    if let Some(def) = default_config().as_object() {
        for (k, v) in def {
            merged.entry(k.clone()).or_insert_with(|| v.clone());
        }
    }
    if let Some(patch) = raw.and_then(|v| v.as_object()) {
        for (k, v) in patch {
            merged.insert(k.clone(), v.clone());
        }
    }

    let raw_poll = merged
        .get("poll_interval")
        .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
        .unwrap_or(DEFAULT_STOP_COOLDOWN_SEC);
    let poll = if raw_poll <= 0 {
        0
    } else {
        raw_poll.clamp(MIN_STOP_COOLDOWN_SEC, MAX_STOP_COOLDOWN_SEC)
    };
    merged.insert("poll_interval".into(), json!(poll));

    let theme = valid_choice(
        merged.get("theme_mode").and_then(|v| v.as_str()).unwrap_or("auto"),
        &["auto", "dark", "light"],
        "auto",
    );
    merged.insert("theme_mode".into(), json!(theme));

    let hud_res_theme = valid_choice(
        merged
            .get("hud_resolved_theme")
            .and_then(|v| v.as_str())
            .unwrap_or("auto"),
        &["auto", "dark", "light"],
        "auto",
    );
    merged.insert("hud_resolved_theme".into(), json!(hud_res_theme));

    let sort = valid_choice(
        merged.get("sort_mode").and_then(|v| v.as_str()).unwrap_or("smart"),
        &["smart", "quota", "reset"],
        "smart",
    );
    merged.insert("sort_mode".into(), json!(sort));

    let view = valid_choice(
        merged.get("view_mode").and_then(|v| v.as_str()).unwrap_or("all"),
        &["focus", "all"],
        "all",
    );
    merged.insert("view_mode".into(), json!(view));

    let priv_m = merged.get("privacy_mode").and_then(|v| v.as_bool()).unwrap_or(false);
    merged.insert("privacy_mode".into(), json!(priv_m));

    let tl_open = merged.get("timeline_open").and_then(|v| v.as_bool()).unwrap_or(false);
    merged.insert("timeline_open".into(), json!(tl_open));

    let tl_scope = merged
        .get("timeline_scope")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("all")
        .to_string();
    merged.insert("timeline_scope".into(), json!(tl_scope));

    let tl_metric = valid_choice(
        merged.get("timeline_metric").and_then(|v| v.as_str()).unwrap_or("tokens"),
        &["tokens", "quota"],
        "tokens",
    );
    merged.insert("timeline_metric".into(), json!(tl_metric));

    let raw_unit = merged
        .get("timeline_token_unit")
        .and_then(|v| v.as_str())
        .unwrap_or("total");
    let norm_unit = if raw_unit == "capacity" { "total" } else { raw_unit };
    let tl_unit = valid_choice(norm_unit, &["fresh", "total", "usd"], "total");
    merged.insert("timeline_token_unit".into(), json!(tl_unit));

    let tl_range = valid_choice(
        merged.get("timeline_range").and_then(|v| v.as_str()).unwrap_or("24h"),
        &["1h", "6h", "24h", "7d", "14d", "30d"],
        "24h",
    );
    merged.insert("timeline_range".into(), json!(tl_range));

    let mut tl_gran = valid_choice(
        merged
            .get("timeline_granularity")
            .and_then(|v| v.as_str())
            .unwrap_or("auto"),
        &["auto", "bucket", "day"],
        "auto",
    );
    if tl_range != "24h" && tl_range != "7d" {
        tl_gran = "auto".to_string();
    }
    merged.insert("timeline_granularity".into(), json!(tl_gran));

    let tl_sub = valid_choice(
        merged.get("timeline_subtab").and_then(|v| v.as_str()).unwrap_or("curves"),
        &["curves", "daily", "gaps"],
        "curves",
    );
    merged.insert("timeline_subtab".into(), json!(tl_sub));

    let tl_theo = merged
        .get("timeline_show_theo")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    merged.insert("timeline_show_theo".into(), json!(tl_theo));

    let tl_left = valid_choice(
        merged
            .get("timeline_left_mode")
            .and_then(|v| v.as_str())
            .unwrap_or("theo"),
        &["theo", "relay", "spend"],
        "theo",
    );
    merged.insert("timeline_left_mode".into(), json!(tl_left));

    let tl_right = valid_choice(
        merged
            .get("timeline_right_mode")
            .and_then(|v| v.as_str())
            .unwrap_or("theo"),
        &["theo", "wl", "rate"],
        "theo",
    );
    merged.insert("timeline_right_mode".into(), json!(tl_right));

    let tl_rstyle = valid_choice(
        merged
            .get("timeline_relay_style")
            .and_then(|v| v.as_str())
            .unwrap_or("stack"),
        &["stack", "lanes"],
        "stack",
    );
    merged.insert("timeline_relay_style".into(), json!(tl_rstyle));

    let tl_tstyle = valid_choice(
        merged
            .get("timeline_theo_style")
            .and_then(|v| v.as_str())
            .unwrap_or("seg"),
        &["seg", "cum"],
        "seg",
    );
    merged.insert("timeline_theo_style".into(), json!(tl_tstyle));

    let tl_gz = merged
        .get("timeline_gap_zoom")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    merged.insert("timeline_gap_zoom".into(), json!(tl_gz));

    let cal_h = valid_choice(
        merged
            .get("cal_horizon")
            .and_then(|v| v.as_str())
            .unwrap_or("7d"),
        &["7d", "14d"],
        "7d",
    );
    merged.insert("cal_horizon".into(), json!(cal_h));

    let cal_f = valid_choice(
        merged
            .get("cal_event_filter")
            .and_then(|v| v.as_str())
            .unwrap_or("all"),
        &["all", "unlock"],
        "all",
    );
    merged.insert("cal_event_filter".into(), json!(cal_f));

    let price_m = valid_choice(
        merged.get("pricing_mode").and_then(|v| v.as_str()).unwrap_or("auto"),
        &["auto", "promo", "standard"],
        "auto",
    );
    merged.insert("pricing_mode".into(), json!(price_m));

    let raw_ttl = merged
        .get("cache_ttl_sec")
        .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
        .unwrap_or(3600);
    let ttl_snap = if raw_ttl <= 300 {
        300
    } else if [300, 1800, 3600].contains(&raw_ttl) {
        raw_ttl
    } else {
        raw_ttl.clamp(300, 3600)
    };
    merged.insert("cache_ttl_sec".into(), json!(ttl_snap));

    let raw_floor = merged
        .get("usable_floor")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.01);
    let usable_floor = if raw_floor >= 0.04 { 0.05 } else { 0.01 };
    merged.insert("usable_floor".into(), json!(usable_floor));

    let pref_exp = merged
        .get("dispatch_prefer_expiring_weekly")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    merged.insert("dispatch_prefer_expiring_weekly".into(), json!(pref_exp));

    let hud_en = merged
        .get("hud_enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    merged.insert("hud_enabled".into(), json!(hud_en));

    let hud_min = merged
        .get("hud_minimized")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    merged.insert("hud_minimized".into(), json!(hud_min));

    let hud_rx = merged
        .get("hud_offset_right")
        .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
        .unwrap_or(248)
        .clamp(12, 2400);
    merged.insert("hud_offset_right".into(), json!(hud_rx));

    let hud_ty = merged
        .get("hud_offset_top")
        .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
        .unwrap_or(5)
        .clamp(0, 1200);
    merged.insert("hud_offset_top".into(), json!(hud_ty));

    let hud_scale = valid_choice(
        merged
            .get("hud_ctx_scale")
            .and_then(|v| v.as_str())
            .unwrap_or("500k"),
        &["500k", "1m"],
        "500k",
    );
    merged.insert("hud_ctx_scale".into(), json!(hud_scale));

    let hud_side_follow = merged
        .get("hud_side_follow")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    merged.insert("hud_side_follow".into(), json!(hud_side_follow));

    let hud_compact_idle = merged
        .get("hud_compact_idle")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    merged.insert("hud_compact_idle".into(), json!(hud_compact_idle));

    let hud_avoid_plugin = merged
        .get("hud_avoid_plugin_page")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    merged.insert("hud_avoid_plugin_page".into(), json!(hud_avoid_plugin));

    const PILL_ORDER: &[&str] = &["q5", "q1", "ctx", "tps", "io", "eta", "next"];
    let mut hud_items: Vec<String> = Vec::new();
    if let Some(arr) = merged.get("hud_pill_items").and_then(|v| v.as_array()) {
        for &key in PILL_ORDER {
            if arr.iter().any(|x| x.as_str() == Some(key)) {
                hud_items.push(key.to_string());
            }
        }
    }
    if hud_items.is_empty() {
        hud_items = vec!["q5", "q1", "ctx", "tps", "io"]
            .into_iter()
            .map(String::from)
            .collect();
    }
    merged.insert("hud_pill_items".into(), json!(hud_items));

    let auto_upd_cli = merged
        .get("auto_update_agy_cli")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    merged.insert("auto_update_agy_cli".into(), json!(auto_upd_cli));

    let auto_rst_chk = merged
        .get("auto_reset_check")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    merged.insert("auto_reset_check".into(), json!(auto_rst_chk));

    let notify_en = merged
        .get("notify_enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    merged.insert("notify_enabled".into(), json!(notify_en));
    let n_l5 = merged
        .get("notify_low_5h")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.15)
        .clamp(0.05, 0.50);
    merged.insert("notify_low_5h".into(), json!(n_l5));
    let n_l1 = merged
        .get("notify_low_1w")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.10)
        .clamp(0.05, 0.40);
    merged.insert("notify_low_1w".into(), json!(n_l1));
    let n_rec = merged
        .get("notify_on_recover")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    merged.insert("notify_on_recover".into(), json!(n_rec));
    let n_qs = merged
        .get("notify_quiet_start")
        .and_then(|v| v.as_i64())
        .unwrap_or(23)
        .clamp(0, 23);
    merged.insert("notify_quiet_start".into(), json!(n_qs));
    let n_qe = merged
        .get("notify_quiet_end")
        .and_then(|v| v.as_i64())
        .unwrap_or(8)
        .clamp(0, 23);
    merged.insert("notify_quiet_end".into(), json!(n_qe));

    let low_guard = merged
        .get("low_quota_guard")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    merged.insert("low_quota_guard".into(), json!(low_guard));

    let lang = valid_choice(
        merged.get("lang").and_then(|v| v.as_str()).unwrap_or("auto"),
        &["auto", "zh", "en"],
        "auto",
    );
    merged.insert("lang".into(), json!(lang));

    if !merged.get("account_groups").is_some_and(|v| v.is_object()) {
        merged.insert("account_groups".into(), json!({}));
    }
    if !merged.get("pinned_order").is_some_and(|v| v.is_array()) {
        merged.insert("pinned_order".into(), json!([]));
    }

    let raw_proxy = merged
        .get("proxy_url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let clean_proxy = if raw_proxy.is_empty() {
        String::new()
    } else {
        crate::proxy::normalize_proxy_url(raw_proxy).unwrap_or_default()
    };
    merged.insert("proxy_url".into(), json!(clean_proxy));

    Value::Object(merged)
}

pub fn load_state_arc() -> Arc<Value> {
    let sp = state_path();
    if let Ok(meta) = fs::metadata(&sp) {
        let sz = meta.len();
        if let Ok(mt) = meta.modified() {
            if let Ok(g) = state_mem_cache().lock() {
                if let Some((ref p, csz, cmt, ref arc_v)) = *g {
                    if *p == sp && csz == sz && cmt == mt {
                        return Arc::clone(arc_v);
                    }
                }
            }
            let loaded = load_state_from_disk(&sp);
            let arc = Arc::new(loaded);
            if let Ok(mut g) = state_mem_cache().lock() {
                *g = Some((sp, sz, mt, Arc::clone(&arc)));
            }
            return arc;
        }
    }
    Arc::new(default_state())
}

pub fn load_state() -> Value {
    (*load_state_arc()).clone()
}

pub fn normalize_account_in_place(obj: &mut Map<String, Value>) {
    let tier_id = obj
        .get("tier_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let cur_plan = obj
        .get("plan")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if tier_id.eq_ignore_ascii_case("g1-pro-tier") && cur_plan.eq_ignore_ascii_case("pro") {
        obj.insert("plan".into(), json!("Google AI Pro"));
    } else if tier_id.eq_ignore_ascii_case("g1-ultra-tier") && cur_plan.eq_ignore_ascii_case("ultra")
    {
        obj.insert("plan".into(), json!("Google AI Ultra"));
    }

    if let Some(av) = obj.get("avatar").and_then(|v| v.as_str()) {
        let t = av.trim();
        if t.is_empty() || t.len() > 12000 || !avatar_re().is_match(t) {
            obj.insert("avatar".into(), json!(""));
        }
    }

    let mut clean_fams = Map::new();
    if let Some(raw_fams) = obj.get("families").and_then(|v| v.as_object()) {
        let mut keys: Vec<&String> = raw_fams.keys().collect();
        keys.sort();
        for raw_k in keys {
            let Some(fam_obj) = raw_fams.get(raw_k).and_then(|v| v.as_object()) else {
                continue;
            };
            let raw_lbl = fam_obj
                .get("label")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(raw_k.as_str());
            // Keep synthetic "Gemini" fallback bucket or valid Gemini/Orchestrator labels
            if !raw_lbl.eq_ignore_ascii_case("gemini") && !is_gemini_label(raw_lbl) {
                continue;
            }
            let norm = normalize_label(raw_lbl);
            if norm.is_empty() {
                continue;
            }
            let mut next_fam = fam_obj.clone();
            next_fam.insert("label".into(), json!(norm));

            if let Some(prev_val) = clean_fams.get_mut(&norm) {
                if let Some(prev_obj) = prev_val.as_object_mut() {
                    let u_prev = prev_obj.get("updated").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    let u_next = next_fam.get("updated").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    if u_next > u_prev + 1.0 {
                        *prev_obj = next_fam;
                    } else if (u_next - u_prev).abs() <= 1.0 {
                        let f_prev = prev_obj
                            .get("fraction")
                            .and_then(|v| v.as_f64())
                            .unwrap_or(1.0);
                        let f_next = next_fam
                            .get("fraction")
                            .and_then(|v| v.as_f64())
                            .unwrap_or(1.0);
                        if f_next < f_prev {
                            prev_obj.insert("fraction".into(), json!(f_next));
                        }
                        let r_prev = prev_obj.get("reset").and_then(|v| v.as_f64()).unwrap_or(0.0);
                        let r_next = next_fam.get("reset").and_then(|v| v.as_f64()).unwrap_or(0.0);
                        if r_next > 0.0 && (r_prev <= 0.0 || r_next < r_prev) {
                            prev_obj.insert("reset".into(), json!(r_next));
                            if let Some(w) = next_fam.get("window").cloned() {
                                prev_obj.insert("window".into(), w);
                            }
                        }
                    }
                }
            } else {
                clean_fams.insert(norm, Value::Object(next_fam));
            }
        }
    }
    obj.insert("families".into(), Value::Object(clean_fams));

    if !obj.get("history").map(|v| v.is_array()).unwrap_or(false) {
        obj.insert("history".into(), json!([]));
    }
}
fn state_bak_path(sp: &Path) -> PathBuf {
    sp.with_extension("json.bak")
}

fn load_state_from_disk(sp: &Path) -> Value {
    let mut base = default_state();
    let Ok(raw_text) = fs::read_to_string(sp) else {
        // Attempt recovery from rolling backup if primary file is absent
        if let Ok(bak_text) = fs::read_to_string(state_bak_path(sp)) {
            if let Ok(Value::Object(mut data)) = serde_json::from_str::<Value>(&bak_text) {
                log_msg("state.json missing; recovered from state.json.bak");
                return normalize_loaded_state(&mut base, &mut data);
            }
        }
        return base;
    };
    let mut data = match serde_json::from_str::<Value>(&raw_text) {
        Ok(Value::Object(map)) => map,
        _ => {
            // Quarantine corrupt state file instead of silently wiping user accounts!
            let corrupt_p = sp.with_extension(format!("corrupt.{}.json", now_epoch() as i64));
            let _ = fs::rename(sp, &corrupt_p);
            log_msg(&format!(
                "state.json corrupted; quarantined to {} and checking backup",
                corrupt_p.display()
            ));
            if let Ok(bak_text) = fs::read_to_string(state_bak_path(sp)) {
                if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&bak_text) {
                    log_msg("recovered accounts/config from state.json.bak");
                    map
                } else {
                    return base;
                }
            } else {
                return base;
            }
        }
    };
    normalize_loaded_state(&mut base, &mut data)
}

fn normalize_loaded_state(base: &mut Value, data: &mut Map<String, Value>) -> Value {
    let src_version = data.get("version").and_then(|v| v.as_i64()).unwrap_or(1);

    // Ensure top-level keys from default_state exist
    if let Some(def_map) = base.as_object_mut() {
        for (k, v) in def_map.iter() {
            if !data.contains_key(k) {
                data.insert(k.clone(), v.clone());
            }
        }
    }

    if src_version < 6 {
        if let Some(cfg_obj) = data.get_mut("config").and_then(|v| v.as_object_mut()) {
            if cfg_obj.get("timeline_token_unit").and_then(|v| v.as_str()) == Some("fresh") {
                cfg_obj.insert("timeline_token_unit".into(), json!("total"));
            }
        }
    }
    if src_version < STATE_VERSION {
        if let Some(cfg_obj) = data.get_mut("config").and_then(|v| v.as_object_mut()) {
            if let Some(p) = cfg_obj
                .get("poll_interval")
                .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
            {
                if p > 0 && p < MIN_STOP_COOLDOWN_SEC {
                    cfg_obj.insert("poll_interval".into(), json!(DEFAULT_STOP_COOLDOWN_SEC));
                }
            }
        }
    }
    data.insert("version".into(), json!(STATE_VERSION));

    let clean_cfg = sanitize_config(data.get("config"), None);
    data.insert("config".into(), clean_cfg);

    if !data.get("accounts").map(|v| v.is_object()).unwrap_or(false) {
        data.insert("accounts".into(), json!({}));
    }
    if let Some(accts) = data.get_mut("accounts").and_then(|v| v.as_object_mut()) {
        for acct in accts.values_mut() {
            if let Some(obj) = acct.as_object_mut() {
                normalize_account_in_place(obj);
            }
        }
    }
    if !data.get("spans").map(|v| v.is_array()).unwrap_or(false) {
        data.insert("spans".into(), json!([]));
    }
    if !data.get("conv_accounts").map(|v| v.is_object()).unwrap_or(false) {
        data.insert("conv_accounts".into(), json!({}));
    }
    if !data
        .get("conv_account_overrides")
        .map(|v| v.is_object())
        .unwrap_or(false)
    {
        data.insert("conv_account_overrides".into(), json!({}));
    }

    Value::Object(std::mem::take(data))
}

#[cfg(windows)]
fn atomic_replace_file(src: &Path, dst: &Path) -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn MoveFileExW(
            lp_existing_file_name: *const u16,
            lp_new_file_name: *const u16,
            dw_flags: u32,
        ) -> i32;
    }
    const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x8;
    let to_w = |p: &Path| -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        p.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
    };
    let sw = to_w(src);
    let dw = to_w(dst);
    unsafe { MoveFileExW(sw.as_ptr(), dw.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) != 0 }
}

#[cfg(not(windows))]
fn atomic_replace_file(src: &Path, dst: &Path) -> bool {
    fs::rename(src, dst).is_ok()
}

pub fn prune_conv_accounts(state: &mut Value, now: f64) {
    let cutoff = (now as i64) - CONV_ACCOUNTS_TTL_SEC;
    let Some(map) = state
        .get_mut("conv_accounts")
        .and_then(|v| v.as_object_mut())
    else {
        return;
    };
    let mut keys_with_last: Vec<(String, i64)> = Vec::with_capacity(map.len());
    for (cid, arr_v) in map.iter_mut() {
        if let Some(arr) = arr_v.as_array_mut() {
            arr.retain(|entry| {
                entry
                    .as_array()
                    .and_then(|a| a.get(1))
                    .and_then(|v| v.as_i64())
                    .map(|end_ts| end_ts >= cutoff)
                    .unwrap_or(false)
            });
            if let Some(last_end) = arr
                .iter()
                .filter_map(|e| e.as_array().and_then(|a| a.get(1)).and_then(|v| v.as_i64()))
                .max()
            {
                keys_with_last.push((cid.clone(), last_end));
            }
        }
    }
    let keep_set: std::collections::HashSet<String> = if keys_with_last.len() > MAX_CONV_ACCOUNTS {
        keys_with_last.sort_by(|a, b| b.1.cmp(&a.1));
        keys_with_last
            .into_iter()
            .take(MAX_CONV_ACCOUNTS)
            .map(|(k, _)| k)
            .collect()
    } else {
        keys_with_last.into_iter().map(|(k, _)| k).collect()
    };
    map.retain(|k, v| keep_set.contains(k) && v.as_array().is_some_and(|a| !a.is_empty()));
}

fn atomic_write_json(path: &Path, val: &Value, pretty: bool) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = next_tmp_path(path, "tmp");
    let text = if pretty {
        serde_json::to_string_pretty(val).unwrap_or_else(|_| "{}".into())
    } else {
        serde_json::to_string(val).unwrap_or_else(|_| "{}".into())
    };
    if fs::write(&tmp, text.as_bytes()).is_ok() {
        for attempt in 0..10 {
            if atomic_replace_file(&tmp, path) {
                return;
            }
            thread::sleep(Duration::from_millis(12 * (attempt + 1)));
        }
        let _ = fs::remove_file(&tmp);
    }
}

pub fn save_state(state: &Value) {
    let sp = state_path();
    let mut owned = state.clone();
    prune_conv_accounts(&mut owned, now_epoch());
    // Maintain a rolling valid backup before overwriting state.json
    if sp.is_file() {
        if let Ok(existing) = fs::read(&sp) {
            if existing.len() > 2 && existing[0] == b'{' {
                let bak = state_bak_path(&sp);
                let bak_tmp = next_tmp_path(&bak, "baktmp");
                if fs::write(&bak_tmp, &existing).is_ok() {
                    if !atomic_replace_file(&bak_tmp, &bak) {
                        let _ = fs::remove_file(&bak_tmp);
                    }
                }
            }
        }
    }
    atomic_write_json(&sp, &owned, true);
    invalidate_state_cache();
}

fn atomic_write_bytes(path: &Path, data: &[u8]) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = next_tmp_path(path, "bintmp");
    if fs::write(&tmp, data).is_ok() {
        for attempt in 0..10 {
            if atomic_replace_file(&tmp, path) {
                return;
            }
            thread::sleep(Duration::from_millis(12 * (attempt + 1)));
        }
        let _ = fs::remove_file(&tmp);
    }
}

pub fn load_token_cache() -> Value {
    let bp = token_cache_bin_path();
    let jp = token_cache_path();
    let b_mt = fs::metadata(&bp).ok().and_then(|m| m.modified().ok());
    let j_mt = fs::metadata(&jp).ok().and_then(|m| m.modified().ok());
    let use_bin = match (b_mt, j_mt) {
        (Some(bm), Some(jm)) => bm + Duration::from_millis(500) >= jm,
        (Some(_), None) => true,
        _ => false,
    };
    if use_bin {
        if let Ok(bytes) = fs::read(&bp) {
            if let Some(v) = decode_value_bin(&bytes) {
                if v.get("v").and_then(|x| x.as_i64()) == Some(TOKEN_CACHE_VERSION)
                    && v.get("files").map(|x| x.is_object()).unwrap_or(false)
                {
                    return v;
                }
            }
        }
    }
    if let Ok(raw) = fs::read(&jp) {
        if let Ok(v) = serde_json::from_slice::<Value>(&raw) {
            if v.get("v").and_then(|x| x.as_i64()) == Some(TOKEN_CACHE_VERSION)
                && v.get("files").map(|x| x.is_object()).unwrap_or(false)
            {
                let bin = encode_value_bin(&v);
                atomic_write_bytes(&bp, &bin);
                return v;
            }
        }
    }
    json!({"v": TOKEN_CACHE_VERSION, "files": {}})
}

pub fn save_token_cache(cache: &Value) {
    let bin = encode_value_bin(cache);
    atomic_write_bytes(&token_cache_bin_path(), &bin);
}

pub fn save_notify_port(port: u16) {
    let val = json!({
        "port": port,
        "pid": std::process::id(),
        "token": process_notify_token(),
        "ts": now_epoch(),
    });
    atomic_write_json(&notify_port_path(), &val, false);
}

pub fn verify_notify_token(tok: &str) -> bool {
    let expected = process_notify_token();
    !tok.is_empty() && tok == expected
}

pub fn read_notify_endpoint() -> Option<(u16, String, u32)> {
    let np = notify_port_path();
    let raw = fs::read_to_string(np).ok()?;
    let v: Value = serde_json::from_str(&raw).ok()?;
    let port = v.get("port").and_then(|x| x.as_u64()).map(|p| p as u16)?;
    let token = v
        .get("token")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let pid = v.get("pid").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
    if port == 0 {
        return None;
    }
    Some((port, token, pid))
}

pub fn read_notify_port() -> Option<u16> {
    read_notify_endpoint().map(|(p, _, _)| p)
}

pub fn send_hook_wakeup(ev: &Map<String, Value>) -> bool {
    let Some((port, token, _pid)) = read_notify_endpoint() else {
        return false;
    };
    let Ok(sock) = UdpSocket::bind("127.0.0.1:0") else {
        return false;
    };
    let _ = sock.set_read_timeout(Some(Duration::from_millis(120)));
    let mut wrapped = ev.clone();
    if !token.is_empty() {
        wrapped.insert("_qm_tok".into(), json!(token));
    }
    let payload = serde_json::to_vec(&Value::Object(wrapped)).unwrap_or_else(|_| b"{}".to_vec());
    if sock.send_to(&payload, ("127.0.0.1", port)).is_err() {
        return false;
    }
    let mut buf = [0u8; 32];
    match sock.recv(&mut buf) {
        Ok(n) => &buf[..n] == b"ok",
        Err(_) => false,
    }
}

pub fn export_backup_json(include_history: bool, redact: bool) -> Value {
    let st = load_state();
    let mut out = json!({
        "format": "quota-matrix-backup",
        "version": STATE_VERSION,
        "exported_at_ms": (now_epoch() * 1000.0).round() as i64,
        "redacted": redact,
        "config": st.get("config").cloned().unwrap_or_else(|| json!({})),
    });
    let mut accts_out = Map::new();
    if let Some(accts) = st.get("accounts").and_then(|v| v.as_object()) {
        for (idx, (em, acct)) in accts.iter().enumerate() {
            let mut copy = acct.clone();
            if !include_history {
                if let Some(obj) = copy.as_object_mut() {
                    obj.insert("history".into(), json!([]));
                }
            }
            if redact {
                let anon = format!("account_{}@redacted.local", idx + 1);
                if let Some(obj) = copy.as_object_mut() {
                    obj.insert("email".into(), json!(anon));
                    obj.insert("name".into(), json!(format!("Account {}", idx + 1)));
                    obj.insert("alias".into(), json!(format!("账号 {}", idx + 1)));
                    obj.insert("avatar".into(), json!(""));
                }
                accts_out.insert(anon, copy);
            } else {
                accts_out.insert(em.clone(), copy);
            }
        }
    }
    out["accounts"] = Value::Object(accts_out);
    if !redact && include_history {
        out["spans"] = st.get("spans").cloned().unwrap_or_else(|| json!([]));
        out["conv_account_overrides"] = st
            .get("conv_account_overrides")
            .cloned()
            .unwrap_or_else(|| json!({}));
    }
    out
}

pub fn import_backup_json(payload: &Value) -> Value {
    if payload.get("format").and_then(|v| v.as_str()) != Some("quota-matrix-backup") {
        return json!({"ok": false, "error": "备份格式无效（缺少 quota-matrix-backup 标识）"});
    }
    if payload.get("redacted").and_then(|v| v.as_bool()).unwrap_or(false) {
        return json!({"ok": false, "error": "已脱敏备份仅用于查看/分享，不能直接覆盖真实账号"});
    }
    let Some(g) = try_state_lock() else {
        return json!({"ok": false, "error": "无法获取状态锁，请稍后重试"});
    };
    let mut st = load_state();
    if let Some(cfg_in) = payload.get("config") {
        let next_cfg = sanitize_config(Some(cfg_in), st.get("config"));
        st["config"] = next_cfg;
    }
    let mut merged_accts = 0usize;
    if let Some(in_accts) = payload.get("accounts").and_then(|v| v.as_object()) {
        if !st.get("accounts").is_some_and(|v| v.is_object()) {
            st["accounts"] = json!({});
        }
        let dst = st.get_mut("accounts").and_then(|v| v.as_object_mut()).unwrap();
        for (em, acct_v) in in_accts {
            if let Some(mut obj) = acct_v.as_object().cloned() {
                normalize_account_in_place(&mut obj);
                dst.entry(em.clone())
                    .and_modify(|cur| {
                        if let Some(cur_o) = cur.as_object_mut() {
                            if cur_o.get("alias").and_then(|v| v.as_str()).unwrap_or("").is_empty() {
                                if let Some(al) = obj.get("alias").cloned() {
                                    cur_o.insert("alias".into(), al);
                                }
                            }
                            if let Some(p) = obj.get("pinned").cloned() {
                                cur_o.entry("pinned").or_insert(p);
                            }
                        }
                    })
                    .or_insert_with(|| Value::Object(obj));
                merged_accts += 1;
            }
        }
    }
    save_state(&st);
    drop(g);
    json!({"ok": true, "merged_accounts": merged_accts, "message": format!("已合并导入 {merged_accts} 个账号与配置")})
}

pub fn update_config(patch: &Map<String, Value>) -> Value {
    let Some(_g) = try_state_lock() else {
        log_msg("update_config skipped: state lock timeout");
        return load_state()
            .get("config")
            .cloned()
            .unwrap_or_else(default_config);
    };
    let mut st = load_state();
    let next_cfg = sanitize_config(Some(&Value::Object(patch.clone())), st.get("config"));
    if let Some(obj) = st.as_object_mut() {
        obj.insert("config".into(), next_cfg.clone());
    }
    save_state(&st);
    next_cfg
}

pub fn remove_account(email: &str) -> bool {
    let target = email.trim();
    if target.is_empty() {
        return false;
    }
    let _g = state_lock();
    let mut st = load_state();
    if st.get("current").and_then(|v| v.as_str()) == Some(target) {
        return false;
    }
    let removed = st
        .get_mut("accounts")
        .and_then(|v| v.as_object_mut())
        .map(|accts| accts.remove(target).is_some())
        .unwrap_or(false);
    if !removed {
        return false;
    }

    if let Some(spans) = st.get_mut("spans").and_then(|v| v.as_array_mut()) {
        spans.retain(|sp| sp.get("email").and_then(|v| v.as_str()) != Some(target));
    }

    if let Some(conv_accts) = st.get_mut("conv_accounts").and_then(|v| v.as_object_mut()) {
        let mut empty_cids = Vec::new();
        for (cid, arr_v) in conv_accts.iter_mut() {
            if let Some(arr) = arr_v.as_array_mut() {
                arr.retain(|entry| {
                    entry
                        .as_array()
                        .and_then(|a| a.get(2))
                        .and_then(|v| v.as_str())
                        != Some(target)
                });
                if arr.is_empty() {
                    empty_cids.push(cid.clone());
                }
            }
        }
        for cid in empty_cids {
            conv_accts.remove(&cid);
        }
    }

    if let Some(ov) = st
        .get_mut("conv_account_overrides")
        .and_then(|v| v.as_object_mut())
    {
        let drop_keys: Vec<String> = ov
            .iter()
            .filter_map(|(k, v)| if v.as_str() == Some(target) { Some(k.clone()) } else { None })
            .collect();
        for k in drop_keys {
            ov.remove(&k);
        }
    }

    save_state(&st);
    true
}

pub fn set_conversation_account(cids: &[String], email: &str) -> Value {
    let target = email.trim();
    let _g = state_lock();
    let mut st = load_state();
    if target.is_empty() {
        return json!({"ok": false, "error": "email is required", "updated": 0});
    }
    if target != "__clear__"
        && !st
            .get("accounts")
            .and_then(|v| v.as_object())
            .map(|a| a.contains_key(target))
            .unwrap_or(false)
    {
        return json!({"ok": false, "error": format!("unknown account: {target}"), "updated": 0});
    }
    let mut updated = 0usize;
    if let Some(ov) = st
        .get_mut("conv_account_overrides")
        .and_then(|v| v.as_object_mut())
    {
        for raw_cid in cids {
            let cid = raw_cid.trim();
            if cid.is_empty() {
                continue;
            }
            if target == "__clear__" {
                if ov.remove(cid).is_some() {
                    updated += 1;
                }
            } else {
                ov.insert(cid.to_string(), json!(target));
                updated += 1;
            }
        }
    }
    save_state(&st);
    json!({"ok": true, "updated": updated, "email": target})
}

pub fn set_account_meta(email: &str, alias: Option<&str>, pinned: Option<bool>) -> Value {
    let _g = state_lock();
    let mut st = load_state();
    let clean = email.trim();
    if let Some(acct) = st
        .get_mut("accounts")
        .and_then(|v| v.as_object_mut())
        .and_then(|a| a.get_mut(clean))
        .and_then(|v| v.as_object_mut())
    {
        if let Some(a) = alias {
            let trimmed: String = a.trim().chars().take(40).collect();
            if trimmed.is_empty() {
                acct.remove("alias");
            } else {
                acct.insert("alias".into(), json!(trimmed));
            }
        }
        if let Some(p) = pinned {
            if p {
                acct.insert("pinned".into(), json!(true));
            } else {
                acct.remove("pinned");
            }
        }
        save_state(&st);
    }
    st
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    pub(crate) static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn test_update_config_clamps_and_sanitizes() {
        let _lock = ENV_LOCK.lock().unwrap();
        let tmp = env::temp_dir().join(format!("qm_rust_stor_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        env::set_var(DATA_DIR_ENV, &tmp);

        let patch: Map<String, Value> = serde_json::from_value(json!({
            "poll_interval": 2,
            "theme_mode": "invalid",
            "sort_mode": "quota",
            "view_mode": "focus",
            "privacy_mode": true,
            "timeline_granularity": "day",
            "timeline_subtab": "gaps",
            "timeline_show_theo": false,
            "pricing_mode": "standard",
            "cache_ttl_sec": 120
        }))
        .unwrap();
        let cfg = update_config(&patch);
        assert_eq!(cfg["poll_interval"], MIN_STOP_COOLDOWN_SEC);
        assert_eq!(cfg["theme_mode"], "auto");
        assert_eq!(cfg["sort_mode"], "quota");
        assert_eq!(cfg["view_mode"], "focus");
        assert_eq!(cfg["privacy_mode"], true);
        assert_eq!(cfg["timeline_granularity"], "day");
        assert_eq!(cfg["timeline_subtab"], "gaps");
        assert_eq!(cfg["timeline_show_theo"], false);
        assert_eq!(cfg["pricing_mode"], "standard");
        assert_eq!(cfg["cache_ttl_sec"], 300);

        let manual_patch: Map<String, Value> =
            serde_json::from_value(json!({"poll_interval": 0})).unwrap();
        let cfg_manual = update_config(&manual_patch);
        assert_eq!(cfg_manual["poll_interval"], 0);

        let mut v5 = default_state();
        v5["version"] = json!(5);
        v5["config"]["poll_interval"] = json!(30);
        v5["config"]["timeline_token_unit"] = json!("fresh");
        save_state(&v5);
        let migrated = load_state();
        assert_eq!(migrated["version"], STATE_VERSION);
        assert_eq!(migrated["config"]["poll_interval"], DEFAULT_STOP_COOLDOWN_SEC);
        assert_eq!(migrated["config"]["timeline_token_unit"], "total");

        let cap_patch: Map<String, Value> =
            serde_json::from_value(json!({"timeline_token_unit": "capacity"})).unwrap();
        let cfg_cap = update_config(&cap_patch);
        assert_eq!(cfg_cap["timeline_token_unit"], "total");

        env::remove_var(DATA_DIR_ENV);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_account_meta_and_remove() {
        let _lock = ENV_LOCK.lock().unwrap();
        let tmp = env::temp_dir().join(format!("qm_rust_meta_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        env::set_var(DATA_DIR_ENV, &tmp);

        {
            let _g = state_lock();
            let mut st = load_state();
            st["accounts"]["member@example.com"] = json!({"email": "member@example.com", "families": {}});
            st["conv_accounts"]["cid_1"] = json!([[1000, 1010, "member@example.com"]]);
            st["conv_account_overrides"]["cid_2"] = json!("member@example.com");
            save_state(&st);
        }

        let updated = set_account_meta("member@example.com", Some("Work Primary"), Some(true));
        assert_eq!(
            updated["accounts"]["member@example.com"]["alias"],
            "Work Primary"
        );
        assert_eq!(updated["accounts"]["member@example.com"]["pinned"], true);
        assert!(remove_account("member@example.com"));
        let after_rm = load_state();
        assert_eq!(after_rm["conv_accounts"], json!({}));
        assert_eq!(after_rm["conv_account_overrides"], json!({}));
        assert!(!remove_account("missing@example.com"));

        env::remove_var(DATA_DIR_ENV);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_plugin_data_env_fallback() {
        let _lock = ENV_LOCK.lock().unwrap();
        let tmp = env::temp_dir().join(format!("qm_rust_pdata_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let pdata = tmp.join("host_plugin_data");
        env::remove_var(DATA_DIR_ENV);
        env::set_var("PLUGIN_DATA", &pdata);
        let resolved = get_data_dir();
        assert_eq!(
            fs::canonicalize(&resolved).unwrap(),
            fs::canonicalize(&pdata).unwrap()
        );
        env::remove_var("PLUGIN_DATA");
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_load_state_cleans_polluted_xhigh_families_and_pro_plan() {
        let _lock = ENV_LOCK.lock().unwrap();
        let tmp = env::temp_dir().join(format!("qm_rust_norm_acct_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        env::set_var(DATA_DIR_ENV, &tmp);

        let mut st = default_state();
        st["accounts"]["u1@gmail.com"] = json!({
            "email": "u1@gmail.com",
            "plan": "Pro",
            "tier_id": "g1-pro-tier",
            "families": {
                "Gemini 4 Neon": {"label": "Gemini 4 Neon", "fraction": 0.9, "reset": 1800003600.0, "window": "5h", "updated": 1800000000.0},
                "Gemini 4 Neon (XHigh)": {"label": "Gemini 4 Neon (XHigh)", "fraction": 0.88, "reset": 1800003600.0, "window": "5h", "updated": 1800000000.0},
                "Gemini 4 Hydrogen": {"label": "Gemini 4 Hydrogen", "fraction": 0.9, "reset": 1800003600.0, "window": "5h", "updated": 1800000000.0},
                "Gemini 4 Hydrogen (XHigh)": {"label": "Gemini 4 Hydrogen (XHigh)", "fraction": 0.9, "reset": 1800003600.0, "window": "5h", "updated": 1800000000.0},
                "Orchestrator (Neon)": {"label": "Orchestrator (Neon)", "fraction": 0.9, "reset": 1800003600.0, "window": "5h", "updated": 1800000000.0},
                "Claude Sonnet 5.5": {"label": "Claude Sonnet 5.5", "fraction": 1.0, "reset": 1800003600.0, "window": "5h", "updated": 1800000000.0}
            }
        });
        save_state(&st);

        let loaded = load_state();
        let u1 = &loaded["accounts"]["u1@gmail.com"];
        assert_eq!(u1["plan"], "Google AI Pro");
        let fams = u1["families"].as_object().unwrap();
        assert_eq!(fams.len(), 3);
        assert!((fams["Gemini 4 Neon"]["fraction"].as_f64().unwrap() - 0.88).abs() < 1e-6);
        assert!(fams.contains_key("Gemini 4 Hydrogen"));
        assert!(fams.contains_key("Orchestrator (Neon)"));

        env::remove_var(DATA_DIR_ENV);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_agy_fetch_lock_single_flight() {
        let _lock = ENV_LOCK.lock().unwrap();
        let tmp = env::temp_dir().join(format!("qm_rust_agylock_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        env::set_var(DATA_DIR_ENV, &tmp);

        {
            let g1 = try_agy_fetch_lock();
            assert!(g1.is_some());
            assert!(try_agy_fetch_lock().is_none());
        }
        // Released on drop
        assert!(try_agy_fetch_lock().is_some());

        env::remove_var(DATA_DIR_ENV);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_corrupt_state_recovers_from_backup_and_prunes_conv_accounts() {
        let _lock = ENV_LOCK.lock().unwrap();
        let tmp = env::temp_dir().join(format!("qm_rust_bak_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        env::set_var(DATA_DIR_ENV, &tmp);

        let now = now_epoch();
        let mut st = default_state();
        st["accounts"]["safe@example.com"] = json!({"email": "safe@example.com", "alias": "主力", "families": {}});
        st["conv_accounts"]["old_cid"] = json!([[(now as i64) - CONV_ACCOUNTS_TTL_SEC - 100, (now as i64) - CONV_ACCOUNTS_TTL_SEC - 50, "safe@example.com"]]);
        st["conv_accounts"]["fresh_cid"] = json!([[(now as i64) - 60, (now as i64) - 10, "safe@example.com"]]);
        save_state(&st);
        // Save twice so .bak holds valid state.json
        save_state(&st);
        let after_prune = load_state();
        assert!(after_prune["conv_accounts"].get("old_cid").is_none());
        assert!(after_prune["conv_accounts"].get("fresh_cid").is_some());

        // Corrupt state.json and confirm backup recovery instead of wipe
        fs::write(state_path(), b"{corrupt json!!!").unwrap();
        invalidate_state_cache();
        let recovered = load_state();
        assert_eq!(recovered["accounts"]["safe@example.com"]["alias"], "主力");

        env::remove_var(DATA_DIR_ENV);
        let _ = fs::remove_dir_all(&tmp);
    }
}
