use crate::agy_client::{
    clear_login_cache, default_agy_install_path, detect_local_agy_version, fetch_agy_changelog_text,
    find_agy_binary, invalidate_agy_version_cache, run_agy_install_setup, run_native_agy_update,
};
use crate::proxy::{
    current_route_summary, download_file_smart, download_file_smart_with_progress, fetch_text_smart,
    DownloadProgress,
};
use crate::storage::{get_data_dir, log_msg, now_epoch, plugin_root, wait_agy_fetch_lock};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::env;
use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, SystemTime};
use url::Url;
use zip::ZipArchive;

pub const DEFAULT_REPO_SLUG: &str = "LEFTX1/antigravity-quota-matrix";
pub const MCP_SERVER_NAME: &str = "quota-matrix_tracker";
pub const UPDATE_CACHE_FILENAME: &str = "update_check.json";
pub const AGY_UPDATE_CACHE_FILENAME: &str = "agy_update_check.json";
pub const AGY_DOWNLOAD_BASE_URL: &str =
    "https://antigravity-cli-auto-updater-974169037036.us-central1.run.app";
const CHECK_TTL_SEC: i64 = 6 * 3600;
const AGY_CHECK_TTL_SEC: i64 = 2 * 3600;
const MAX_CHANGELOG_CHARS: usize = 6000;
const USER_AGENT: &str = concat!("antigravity-quota-matrix/", env!("CARGO_PKG_VERSION"));

const MANAGED_FILES: &[&str] = &[
    "plugin.json",
    "mcp_config.json",
    "hooks.json",
    "README.md",
    "LICENSE",
];
const MANAGED_DIRS: &[&str] = &["assets", "bin", "docs", "rust", "scripts", "skills", "rules", "ui"];
const STALE_PRUNE_EXTS: &[&str] = &[
    ".py", ".ps1", ".sh", ".bat", ".exe", ".js", ".css", ".html", ".json", ".md", ".svg",
];

fn update_cache_path() -> PathBuf {
    get_data_dir().join(UPDATE_CACHE_FILENAME)
}

fn agy_update_cache_path() -> PathBuf {
    get_data_dir().join(AGY_UPDATE_CACHE_FILENAME)
}

fn agy_update_mutex() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

#[derive(Debug, Clone)]
struct AgyUpdateJobState {
    status: String, // "idle" | "running" | "done" | "error"
    phase: String,  // "idle" | "checking" | "downloading" | "verifying" | "installing" | "syncing" | "done" | "error"
    started_at_ms: i64,
    updated_at_ms: i64,
    downloaded_bytes: u64,
    total_bytes: u64,
    speed_bps: u64,
    route: String,
    target_version: String,
    was_installed: bool,
    message: String,
    error: String,
    result: Option<Value>,
}

impl Default for AgyUpdateJobState {
    fn default() -> Self {
        Self {
            status: "idle".into(),
            phase: "idle".into(),
            started_at_ms: 0,
            updated_at_ms: 0,
            downloaded_bytes: 0,
            total_bytes: 0,
            speed_bps: 0,
            route: String::new(),
            target_version: String::new(),
            was_installed: false,
            message: String::new(),
            error: String::new(),
            result: None,
        }
    }
}

impl AgyUpdateJobState {
    fn to_progress_json(&self) -> Value {
        let pct = if self.total_bytes > 0 {
            ((self.downloaded_bytes as f64 / self.total_bytes as f64) * 100.0).clamp(0.0, 100.0)
        } else if self.status == "done" {
            100.0
        } else {
            0.0
        };
        json!({
            "status": self.status,
            "phase": self.phase,
            "started_at_ms": self.started_at_ms,
            "updated_at_ms": self.updated_at_ms,
            "downloaded_bytes": self.downloaded_bytes,
            "total_bytes": self.total_bytes,
            "speed_bps": self.speed_bps,
            "pct": (pct * 10.0).round() / 10.0,
            "route": self.route,
            "target_version": self.target_version,
            "was_installed": self.was_installed,
            "message": self.message,
            "error": self.error,
        })
    }
}

fn agy_update_job() -> &'static Mutex<AgyUpdateJobState> {
    static JOB: OnceLock<Mutex<AgyUpdateJobState>> = OnceLock::new();
    JOB.get_or_init(|| Mutex::new(AgyUpdateJobState::default()))
}

fn set_agy_job_phase(phase: &str, message: &str) {
    let now_ms = (now_epoch() * 1000.0).round() as i64;
    if let Ok(mut g) = agy_update_job().lock() {
        g.phase = phase.to_string();
        if !message.is_empty() {
            g.message = message.to_string();
        }
        g.updated_at_ms = now_ms;
    }
}

fn update_agy_job_manifest(was_installed: bool, latest_ver: &str, route: &str) {
    let now_ms = (now_epoch() * 1000.0).round() as i64;
    if let Ok(mut g) = agy_update_job().lock() {
        g.was_installed = was_installed;
        if !latest_ver.is_empty() {
            g.target_version = latest_ver.to_string();
        }
        if !route.is_empty() {
            g.route = route.to_string();
        }
        g.updated_at_ms = now_ms;
    }
}

fn update_agy_job_download_progress(p: &DownloadProgress) {
    let now_ms = (now_epoch() * 1000.0).round() as i64;
    if let Ok(mut g) = agy_update_job().lock() {
        g.phase = "downloading".into();
        g.downloaded_bytes = p.downloaded_bytes;
        if p.total_bytes > 0 {
            g.total_bytes = p.total_bytes;
        }
        g.speed_bps = p.speed_bps;
        if !p.route.is_empty() {
            g.route = p.route.clone();
        }
        g.updated_at_ms = now_ms;
    }
}

/// Fast, zero-network read of the current `agy` CLI download/install progress.
pub fn read_agy_cli_update_progress() -> Value {
    if let Ok(g) = agy_update_job().lock() {
        g.to_progress_json()
    } else {
        AgyUpdateJobState::default().to_progress_json()
    }
}

/// Returns the current background `agy` CLI update job status (and final result once completed).
pub fn read_agy_cli_update_job_status() -> Value {
    let g = agy_update_job()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let progress = g.to_progress_json();
    match g.status.as_str() {
        "running" => json!({
            "ok": true,
            "async": true,
            "in_progress": true,
            "progress": progress,
            "commands": agy_install_commands(),
        }),
        "done" | "error" => {
            let mut out = g.result.clone().unwrap_or_else(|| {
                json!({
                    "ok": g.status == "done",
                    "message": g.message,
                    "error": g.error,
                    "commands": agy_install_commands(),
                })
            });
            if let Some(obj) = out.as_object_mut() {
                obj.insert("async".into(), json!(true));
                obj.insert("in_progress".into(), json!(false));
                obj.insert("progress".into(), progress);
            }
            out
        }
        _ => json!({
            "ok": true,
            "async": true,
            "in_progress": false,
            "status": "idle",
            "progress": progress,
            "commands": agy_install_commands(),
        }),
    }
}

fn agy_resume_cache_dir() -> PathBuf {
    env::temp_dir().join("qm_agy_upd_cache")
}

fn prepare_agy_resume_part_file(expected_sha: &str) -> Result<PathBuf, String> {
    let dir = agy_resume_cache_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("创建断点续传缓存目录失败: {e}"))?;
    let key = &expected_sha[..expected_sha.len().min(16)];
    let target_name = format!("agy_{key}.part");
    if let Ok(rd) = fs::read_dir(&dir) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name != target_name && name.ends_with(".part") {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    Ok(dir.join(target_name))
}

pub fn read_local_manifest(root: &Path) -> Value {
    let mp = root.join("plugin.json");
    fs::read_to_string(mp)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or_else(|| json!({}))
}

pub fn repo_slug_from_manifest(manifest: &Value) -> String {
    let repo_val = manifest
        .get("repository")
        .and_then(|r| {
            r.as_str()
                .map(String::from)
                .or_else(|| r.get("url").and_then(|u| u.as_str()).map(String::from))
        })
        .unwrap_or_default();
    if let Ok(u) = Url::parse(repo_val.trim()) {
        if u.host_str().map(|h| h.eq_ignore_ascii_case("github.com")).unwrap_or(false) {
            let mut segs: Vec<&str> = u.path().trim_matches('/').split('/').collect();
            if segs.len() >= 2 {
                let owner = segs[0];
                let repo = segs[1].strip_suffix(".git").unwrap_or(segs[1]);
                let _ = &mut segs;
                if !owner.is_empty() && !repo.is_empty() {
                    return format!("{owner}/{repo}");
                }
            }
        }
    }
    DEFAULT_REPO_SLUG.to_string()
}

pub fn parse_semver(ver: &str) -> (u64, u64, u64, i32) {
    let clean = ver.trim().trim_start_matches(['v', 'V']);
    let (core, pre) = if let Some((c, p)) = clean.split_once('-') {
        (c, Some(p))
    } else {
        (clean, None)
    };
    let nums: Vec<u64> = core
        .split('.')
        .map(|part| {
            let digits: String = part.chars().take_while(|c| c.is_ascii_digit()).collect();
            digits.parse::<u64>().unwrap_or(0)
        })
        .collect();
    (
        nums.first().copied().unwrap_or(0),
        nums.get(1).copied().unwrap_or(0),
        nums.get(2).copied().unwrap_or(0),
        if pre.is_some() { 0 } else { 1 },
    )
}

pub fn is_newer_version(latest: &str, current: &str) -> bool {
    parse_semver(latest) > parse_semver(current)
}

pub fn extract_changelog_section(changelog_md: &str, version: &str) -> String {
    if changelog_md.trim().is_empty() || version.trim().is_empty() {
        return String::new();
    }
    let clean = version.trim().trim_start_matches(['v', 'V']);
    let lines: Vec<&str> = changelog_md.lines().collect();
    let mut start: Option<usize> = None;
    for (idx, line) in lines.iter().enumerate() {
        let t = line.trim();
        if t.starts_with("## ") && (t.contains(&format!("[{clean}]")) || t.contains(clean)) {
            start = Some(idx + 1);
            break;
        }
    }
    let Some(s_idx) = start else {
        return String::new();
    };
    let mut end = lines.len();
    for (idx, line) in lines.iter().enumerate().skip(s_idx) {
        if line.trim().starts_with("## ") {
            end = idx;
            break;
        }
    }
    let mut section = lines[s_idx..end].join("\n").trim().to_string();
    if section.chars().count() > MAX_CHANGELOG_CHARS {
        let mut cut = String::new();
        for l in section.lines() {
            if cut.chars().count() + l.chars().count() + 1 > MAX_CHANGELOG_CHARS {
                break;
            }
            if !cut.is_empty() {
                cut.push('\n');
            }
            cut.push_str(l);
        }
        section = cut;
    }
    section
}

fn default_fetch_text(url: &str, timeout_sec: f64) -> Result<String, String> {
    let (body, _route) =
        fetch_text_smart(url, Duration::from_secs_f64(timeout_sec.max(2.0)), USER_AGENT)?;
    Ok(body)
}

fn default_download_file(url: &str, dest: &Path, timeout_sec: f64) -> Result<(), String> {
    let _route =
        download_file_smart(url, dest, Duration::from_secs_f64(timeout_sec.max(10.0)), USER_AGENT)?;
    Ok(())
}

// ── Pure-Rust FIPS 180-4 SHA-512 (zero external crate dependencies) ──────────
const SHA512_K: [u64; 80] = [
    0x428a2f98d728ae22, 0x7137449123ef65cd, 0xb5c0fbcfec4d3b2f, 0xe9b5dba58189dbbc,
    0x3956c25bf348b538, 0x59f111f1b605d019, 0x923f82a4af194f9b, 0xab1c5ed5da6d8118,
    0xd807aa98a3030242, 0x12835b0145706fbe, 0x243185be4ee4b28c, 0x550c7dc3d5ffb4e2,
    0x72be5d74f27b896f, 0x80deb1fe3b1696b1, 0x9bdc06a725c71235, 0xc19bf174cf692694,
    0xe49b69c19ef14ad2, 0xefbe4786384f25e3, 0x0fc19dc68b8cd5b5, 0x240ca1cc77ac9c65,
    0x2de92c6f592b0275, 0x4a7484aa6ea6e483, 0x5cb0a9dcbd41fbd4, 0x76f988da831153b5,
    0x983e5152ee66dfab, 0xa831c66d2db43210, 0xb00327c898fb213f, 0xbf597fc7beef0ee4,
    0xc6e00bf33da88fc2, 0xd5a79147930aa725, 0x06ca6351e003826f, 0x142929670a0e6e70,
    0x27b70a8546d22ffc, 0x2e1b21385c26c926, 0x4d2c6dfc5ac42aed, 0x53380d139d95b3df,
    0x650a73548baf63de, 0x766a0abb3c77b2a8, 0x81c2c92e47edaee6, 0x92722c851482353b,
    0xa2bfe8a14cf10364, 0xa81a664bbc423001, 0xc24b8b70d0f89791, 0xc76c51a30654be30,
    0xd192e819d6ef5218, 0xd69906245565a910, 0xf40e35855771202a, 0x106aa07032bbd1b8,
    0x19a4c116b8d2d0c8, 0x1e376c085141ab53, 0x2748774cdf8eeb99, 0x34b0bcb5e19b48a8,
    0x391c0cb3c5c95a63, 0x4ed8aa4ae3418acb, 0x5b9cca4f7763e373, 0x682e6ff3d6b2b8a3,
    0x748f82ee5defb2fc, 0x78a5636f43172f60, 0x84c87814a1f0ab72, 0x8cc702081a6439ec,
    0x90befffa23631e28, 0xa4506cebde82bde9, 0xbef9a3f7b2c67915, 0xc67178f2e372532b,
    0xca273eceea26619c, 0xd186b8c721c0c207, 0xeada7dd6cde0eb1e, 0xf57d4f7fee6ed178,
    0x06f067aa72176fba, 0x0a637dc5a2c898a6, 0x113f9804bef90dae, 0x1b710b35131c471b,
    0x28db77f523047d84, 0x32caab7b40c72493, 0x3c9ebe0a15c9bebc, 0x431d67c49c100d4c,
    0x4cc5d4becb3e42b6, 0x597f299cfc657e2a, 0x5fcb6fab3ad6faec, 0x6c44198c4a475817,
];

struct Sha512 {
    h: [u64; 8],
    buf: [u8; 128],
    buf_len: usize,
    total_bits: u128,
}

impl Sha512 {
    fn new() -> Self {
        Self {
            h: [
                0x6a09e667f3bcc908,
                0xbb67ae8584caa73b,
                0x3c6ef372fe94f82b,
                0xa54ff53a5f1d36f1,
                0x510e527fade682d1,
                0x9b05688c2b3e6c1f,
                0x1f83d9abfb41bd6b,
                0x5be0cd19137e2179,
            ],
            buf: [0u8; 128],
            buf_len: 0,
            total_bits: 0,
        }
    }

    fn compress(&mut self, block: &[u8; 128]) {
        let mut w = [0u64; 80];
        for i in 0..16 {
            let o = i * 8;
            w[i] = u64::from_be_bytes([
                block[o],
                block[o + 1],
                block[o + 2],
                block[o + 3],
                block[o + 4],
                block[o + 5],
                block[o + 6],
                block[o + 7],
            ]);
        }
        for i in 16..80 {
            let s0 = w[i - 15].rotate_right(1) ^ w[i - 15].rotate_right(8) ^ (w[i - 15] >> 7);
            let s1 = w[i - 2].rotate_right(19) ^ w[i - 2].rotate_right(61) ^ (w[i - 2] >> 6);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.h;
        for i in 0..80 {
            let s1 = e.rotate_right(14) ^ e.rotate_right(18) ^ e.rotate_right(41);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA512_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(28) ^ a.rotate_right(34) ^ a.rotate_right(39);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        self.h[0] = self.h[0].wrapping_add(a);
        self.h[1] = self.h[1].wrapping_add(b);
        self.h[2] = self.h[2].wrapping_add(c);
        self.h[3] = self.h[3].wrapping_add(d);
        self.h[4] = self.h[4].wrapping_add(e);
        self.h[5] = self.h[5].wrapping_add(f);
        self.h[6] = self.h[6].wrapping_add(g);
        self.h[7] = self.h[7].wrapping_add(h);
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_bits = self.total_bits.wrapping_add((data.len() as u128) * 8);
        if self.buf_len > 0 {
            let take = (128 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 128 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 128 {
            let mut block = [0u8; 128];
            block.copy_from_slice(&data[..128]);
            self.compress(&block);
            data = &data[128..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finalize_hex(mut self) -> String {
        let total = self.total_bits;
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 112 {
            for b in &mut self.buf[self.buf_len..128] {
                *b = 0;
            }
            let block = self.buf;
            self.compress(&block);
            self.buf_len = 0;
        }
        for b in &mut self.buf[self.buf_len..112] {
            *b = 0;
        }
        self.buf[112..128].copy_from_slice(&total.to_be_bytes());
        let block = self.buf;
        self.compress(&block);

        let mut out = String::with_capacity(128);
        for word in self.h {
            use std::fmt::Write;
            let _ = write!(&mut out, "{word:016x}");
        }
        out
    }
}

#[allow(dead_code)]
pub fn sha512_hex_bytes(data: &[u8]) -> String {
    let mut h = Sha512::new();
    h.update(data);
    h.finalize_hex()
}

pub fn sha512_hex_file(path: &Path) -> Result<String, String> {
    let mut f = fs::File::open(path).map_err(|e| format!("打开待校验文件失败: {e}"))?;
    let mut h = Sha512::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(|e| format!("读取待校验文件失败: {e}"))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize_hex())
}

pub fn agy_cli_platform() -> &'static str {
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        "windows_amd64"
    }
    #[cfg(all(target_os = "windows", target_arch = "aarch64"))]
    {
        "windows_arm64"
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        "darwin_arm64"
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        "darwin_amd64"
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        if Path::new("/lib/libc.musl-x86_64.so.1").exists() {
            "linux_amd64_musl"
        } else {
            "linux_amd64"
        }
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        if Path::new("/lib/libc.musl-aarch64.so.1").exists() {
            "linux_arm64_musl"
        } else {
            "linux_arm64"
        }
    }
    #[cfg(not(any(
        all(target_os = "windows", any(target_arch = "x86_64", target_arch = "aarch64")),
        all(target_os = "macos", any(target_arch = "x86_64", target_arch = "aarch64")),
        all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")),
    )))]
    {
        "linux_amd64"
    }
}

pub fn is_allowed_agy_download_url(raw_url: &str) -> bool {
    let Ok(u) = Url::parse(raw_url.trim()) else {
        return false;
    };
    if !u.scheme().eq_ignore_ascii_case("https") {
        return false;
    }
    let Some(host) = u.host_str() else {
        return false;
    };
    let h = host.to_ascii_lowercase();
    h == "storage.googleapis.com"
        || h == "antigravity.google"
        || h.ends_with(".antigravity.google")
        || h == "antigravity-cli-auto-updater-974169037036.us-central1.run.app"
}

pub fn extract_agy_changelog_notes(raw: &str, latest_ver: &str, current_ver: &str) -> String {
    if raw.trim().is_empty() {
        return String::new();
    }
    let mut sections: Vec<(String, Vec<String>)> = Vec::new();
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let header_ver = t.strip_suffix(':').map(str::trim).unwrap_or("");
        let is_ver_hdr = !header_ver.is_empty()
            && header_ver.contains('.')
            && header_ver
                .chars()
                .all(|c| c.is_ascii_digit() || c == '.' || c == '-' || c.is_ascii_alphabetic())
            && header_ver.chars().next().is_some_and(|c| c.is_ascii_digit());
        if is_ver_hdr {
            sections.push((header_ver.to_string(), Vec::new()));
        } else if let Some((_, items)) = sections.last_mut() {
            let clean = t
                .trim_start_matches('·')
                .trim_start_matches('-')
                .trim_start_matches('*')
                .trim();
            if !clean.is_empty() {
                items.push(clean.to_string());
            }
        }
    }
    if sections.is_empty() {
        return String::new();
    }
    let mut picked: Vec<&(String, Vec<String>)> = Vec::new();
    if !current_ver.is_empty() && is_newer_version(latest_ver, current_ver) {
        for sec in &sections {
            if is_newer_version(&sec.0, current_ver) {
                picked.push(sec);
                if picked.len() >= 3 {
                    break;
                }
            }
        }
    }
    if picked.is_empty() {
        if let Some(first) = sections.first() {
            picked.push(first);
        }
    }
    let mut out = String::new();
    for (ver, items) in picked {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&format!("### v{ver}\n"));
        for item in items.iter().take(10) {
            let line = format!("- {item}\n");
            if out.chars().count() + line.chars().count() > MAX_CHANGELOG_CHARS {
                break;
            }
            out.push_str(&line);
        }
    }
    out.trim().to_string()
}

fn agy_install_commands() -> Value {
    json!({
        "update": "agy update",
        "windows": "irm https://antigravity.google/cli/install.ps1 | iex",
        "unix": "curl -fsSL https://antigravity.google/cli/install.sh | bash",
    })
}

fn agy_update_json_cache() -> &'static Mutex<Option<(PathBuf, u64, SystemTime, Value)>> {
    static C: OnceLock<Mutex<Option<(PathBuf, u64, SystemTime, Value)>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(None))
}

fn invalidate_agy_update_json_cache() {
    if let Ok(mut g) = agy_update_json_cache().lock() {
        *g = None;
    }
}

fn load_agy_update_cache_cached() -> Option<Value> {
    let cp = agy_update_cache_path();
    let meta = fs::metadata(&cp).ok()?;
    let sz = meta.len();
    let mt = meta.modified().ok()?;
    if let Ok(g) = agy_update_json_cache().lock() {
        if let Some((ref p, csz, cmt, ref v)) = *g {
            if *p == cp && csz == sz && cmt == mt {
                return Some(v.clone());
            }
        }
    }
    let raw = fs::read_to_string(&cp).ok()?;
    let v = serde_json::from_str::<Value>(&raw).ok()?;
    if let Ok(mut g) = agy_update_json_cache().lock() {
        *g = Some((cp, sz, mt, v.clone()));
    }
    Some(v)
}

/// Fast, zero-network summary of cached `agy` CLI update state for embedding in snapshots & HUD.
pub fn read_cached_agy_cli_summary() -> Value {
    let (bin_opt, local_ver) = detect_local_agy_version();
    let installed = bin_opt.is_some();
    let bin_path = bin_opt
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let mut latest_ver = local_ver.clone();
    let mut checked_at_ms = 0i64;
    let mut proxy_route = current_route_summary();
    let mut ok = installed;
    let mut err_msg = String::new();

    if let Some(cached) = load_agy_update_cache_cached() {
        if let Some(lv) = cached.get("latest_version").and_then(|v| v.as_str()) {
            if !lv.trim().is_empty() {
                latest_ver = lv.trim().to_string();
            }
        }
        checked_at_ms = cached
            .get("checked_at_ms")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        if let Some(pr) = cached.get("proxy_route").and_then(|v| v.as_str()) {
            if !pr.trim().is_empty() {
                proxy_route = pr.trim().to_string();
            }
        }
        ok = cached.get("ok").and_then(|v| v.as_bool()).unwrap_or(ok);
        err_msg = cached
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
    }
    let has_update = !installed
        || (!latest_ver.is_empty()
            && !local_ver.is_empty()
            && is_newer_version(&latest_ver, &local_ver));
    let mut out = json!({
        "ok": ok,
        "installed": installed,
        "bin_path": bin_path,
        "platform": agy_cli_platform(),
        "current_version": local_ver,
        "latest_version": latest_ver,
        "has_update": has_update,
        "proxy_route": proxy_route,
        "checked_at_ms": checked_at_ms,
        "commands": agy_install_commands(),
        "error": err_msg,
    });
    let prog = read_agy_cli_update_progress();
    if prog.get("status").and_then(|v| v.as_str()) == Some("running") {
        if let Some(obj) = out.as_object_mut() {
            obj.insert("update_progress".into(), prog);
        }
    }
    out
}

pub fn check_agy_cli_update_with<F, C>(
    force: bool,
    local_override: Option<(Option<PathBuf>, String)>,
    mut fetch_manifest_fn: F,
    mut fetch_changelog_fn: C,
) -> Value
where
    F: FnMut(&str, f64) -> Result<(String, String), String>,
    C: FnMut() -> Option<String>,
{
    let (bin_opt, current_ver) = local_override.unwrap_or_else(detect_local_agy_version);
    let installed = bin_opt.is_some();
    let bin_path = bin_opt
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let platform = agy_cli_platform();
    let manifest_url = format!("{AGY_DOWNLOAD_BASE_URL}/manifests/{platform}.json");
    let now_ms = (now_epoch() * 1000.0).round() as i64;
    let cache_p = agy_update_cache_path();
    let cmds = agy_install_commands();

    if !force {
        if let Ok(raw) = fs::read_to_string(&cache_p) {
            if let Ok(mut cached) = serde_json::from_str::<Value>(&raw) {
                let checked_ms = cached
                    .get("checked_at_ms")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0);
                let age_sec = (now_ms - checked_ms) / 1000;
                let cached_ver = cached
                    .get("current_version")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let cached_ok = cached.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
                if cached_ok && age_sec >= 0 && age_sec < AGY_CHECK_TTL_SEC && cached_ver == current_ver
                {
                    if let Some(obj) = cached.as_object_mut() {
                        let lv = obj
                            .get("latest_version")
                            .and_then(|v| v.as_str())
                            .unwrap_or(&current_ver)
                            .to_string();
                        obj.insert("installed".into(), json!(installed));
                        obj.insert("bin_path".into(), json!(bin_path));
                        obj.insert(
                            "has_update".into(),
                            json!(!installed || (!lv.is_empty() && !current_ver.is_empty() && is_newer_version(&lv, &current_ver))),
                        );
                        obj.insert("from_cache".into(), json!(true));
                    }
                    return cached;
                }
            }
        }
    }

    let (body, route_label) = match fetch_manifest_fn(&manifest_url, 10.0) {
        Ok(pair) => pair,
        Err(e) => {
            return json!({
                "ok": false,
                "installed": installed,
                "bin_path": bin_path,
                "platform": platform,
                "current_version": current_ver,
                "latest_version": current_ver,
                "has_update": !installed,
                "download_url": "",
                "sha512": "",
                "release_notes": "",
                "proxy_route": current_route_summary(),
                "checked_at_ms": now_ms,
                "from_cache": false,
                "commands": cmds,
                "error": format!("拉取官方 agy CLI 版本清单失败：{e}"),
            });
        }
    };

    let Ok(manifest) = serde_json::from_str::<Value>(&body) else {
        return json!({
            "ok": false,
            "installed": installed,
            "bin_path": bin_path,
            "platform": platform,
            "current_version": current_ver,
            "latest_version": current_ver,
            "has_update": !installed,
            "proxy_route": route_label,
            "checked_at_ms": now_ms,
            "from_cache": false,
            "commands": cmds,
            "error": "官方 agy CLI 清单 JSON 解析失败",
        });
    };

    let latest_ver = manifest
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let download_url = manifest
        .get("url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let sha512 = manifest
        .get("sha512")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    if latest_ver.is_empty() {
        return json!({
            "ok": false,
            "installed": installed,
            "bin_path": bin_path,
            "platform": platform,
            "current_version": current_ver,
            "latest_version": current_ver,
            "has_update": !installed,
            "proxy_route": route_label,
            "checked_at_ms": now_ms,
            "from_cache": false,
            "commands": cmds,
            "error": "官方 agy CLI 清单缺少 version 字段",
        });
    }

    let has_update = !installed
        || current_ver.is_empty()
        || is_newer_version(&latest_ver, &current_ver);
    let notes = if installed {
        fetch_changelog_fn()
            .map(|raw| extract_agy_changelog_notes(&raw, &latest_ver, &current_ver))
            .unwrap_or_default()
    } else {
        String::new()
    };

    let path_conflicts = crate::agy_client::detect_agy_path_conflicts();
    let out = json!({
        "ok": true,
        "installed": installed,
        "bin_path": bin_path,
        "path_conflicts": path_conflicts,
        "platform": platform,
        "current_version": current_ver,
        "latest_version": latest_ver,
        "has_update": has_update,
        "download_url": download_url,
        "sha512": sha512,
        "release_notes": notes,
        "proxy_route": route_label,
        "checked_at_ms": now_ms,
        "from_cache": false,
        "commands": cmds,
        "error": "",
    });
    if let Some(par) = cache_p.parent() {
        let _ = fs::create_dir_all(par);
    }
    if let Ok(s) = serde_json::to_string(&out) {
        let _ = fs::write(&cache_p, s);
        invalidate_agy_update_json_cache();
    }
    out
}

pub fn check_agy_cli_update(force: bool) -> Value {
    check_agy_cli_update_with(
        force,
        None,
        |url, t| fetch_text_smart(url, Duration::from_secs_f64(t.max(3.0)), USER_AGENT),
        || fetch_agy_changelog_text(4.5),
    )
}

#[cfg(unix)]
fn mark_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(meta) = fs::metadata(path) {
        let mut perm = meta.permissions();
        perm.set_mode(0o755);
        let _ = fs::set_permissions(path, perm);
    }
}

#[cfg(not(unix))]
fn mark_executable(_path: &Path) {}

fn apply_agy_cli_update_inner<M, D, N, V>(
    target_bin_override: Option<PathBuf>,
    use_resume_cache: bool,
    track_progress: bool,
    mut check_manifest_fn: M,
    mut download_fn: D,
    mut native_fallback_fn: N,
    mut verify_ver_fn: V,
) -> Value
where
    M: FnMut() -> Value,
    D: FnMut(&str, &Path, f64) -> Result<String, String>,
    N: FnMut() -> Result<(String, String), String>,
    V: FnMut(&Path) -> String,
{
    let _upd_guard = match agy_update_mutex().try_lock() {
        Ok(g) => g,
        Err(_) => {
            return json!({
                "ok": false,
                "in_progress": true,
                "progress": read_agy_cli_update_progress(),
                "error": "已有 agy CLI 更新任务正在进行中，请稍候",
                "commands": agy_install_commands(),
            });
        }
    };

    if track_progress {
        set_agy_job_phase("checking", "正在拉取官方 agy CLI 版本清单…");
    }

    let info = check_manifest_fn();
    let prev_ver = info
        .get("current_version")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let was_installed = info
        .get("installed")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let target_bin = target_bin_override.unwrap_or_else(|| {
        find_agy_binary().unwrap_or_else(default_agy_install_path)
    });
    let latest_ver = info
        .get("latest_version")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let dl_url = info
        .get("download_url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let expected_sha = info
        .get("sha512")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    let mut direct_err = String::new();
    let mut used_route = info
        .get("proxy_route")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let mut method = "manifest_sha512";

    if track_progress {
        update_agy_job_manifest(was_installed, &latest_ver, &used_route);
    }

    let direct_ok = if info.get("ok").and_then(|v| v.as_bool()).unwrap_or(false)
        && !dl_url.is_empty()
        && expected_sha.len() == 128
        && expected_sha.chars().all(|c| c.is_ascii_hexdigit())
    {
        if !is_allowed_agy_download_url(&dl_url) {
            direct_err = format!("拒绝非官方下载地址：{dl_url}");
            false
        } else {
            let stage_setup: Result<(PathBuf, Option<PathBuf>), String> = if use_resume_cache {
                prepare_agy_resume_part_file(&expected_sha).map(|p| (p, None))
            } else {
                let stage_dir = env::temp_dir().join(format!("qm_agy_upd_{}", std::process::id()));
                let _ = fs::remove_dir_all(&stage_dir);
                fs::create_dir_all(&stage_dir)
                    .map_err(|e| format!("创建临时下载目录失败: {e}"))
                    .map(|()| {
                        let sf = stage_dir.join(if cfg!(windows) { "agy.exe" } else { "agy" });
                        (sf, Some(stage_dir))
                    })
            };

            match stage_setup {
                Err(e) => {
                    direct_err = e;
                    false
                }
                Ok((stage_file, cleanup_dir)) => {
                    let mut ok_installed = false;
                    // If a resumed `.part` file fails SHA-512 (e.g. truncated/corrupt local cache),
                    // discard it and perform one clean re-download from byte 0 before aborting.
                    let max_passes = if use_resume_cache { 2 } else { 1 };
                    for pass in 0..max_passes {
                        let had_existing = use_resume_cache
                            && fs::metadata(&stage_file).map(|m| m.len()).unwrap_or(0) > 0;
                        if track_progress {
                            set_agy_job_phase(
                                "downloading",
                                if had_existing {
                                    "正在断点续传官方 agy CLI…"
                                } else {
                                    "正在下载官方 agy CLI…"
                                },
                            );
                        }
                        match download_fn(&dl_url, &stage_file, 30.0) {
                            Ok(route) => {
                                used_route = route;
                                if track_progress {
                                    set_agy_job_phase("verifying", "正在校验 SHA-512 完整性…");
                                }
                                match sha512_hex_file(&stage_file) {
                                    Ok(actual_sha)
                                        if actual_sha.eq_ignore_ascii_case(&expected_sha) =>
                                    {
                                        if track_progress {
                                            set_agy_job_phase(
                                                "installing",
                                                "SHA-512 校验通过，正在安装并配置 agy CLI…",
                                            );
                                        }
                                        mark_executable(&stage_file);
                                        let _proc_lock = wait_agy_fetch_lock(20.0);
                                        match atomic_copy_file(&stage_file, &target_bin) {
                                            Ok(()) => {
                                                mark_executable(&target_bin);
                                                let _ = fs::remove_file(&stage_file);
                                                if let Some(ref d) = cleanup_dir {
                                                    let _ = fs::remove_dir_all(d);
                                                }
                                                ok_installed = true;
                                                break;
                                            }
                                            Err(e) => {
                                                if let Some(ref d) = cleanup_dir {
                                                    let _ = fs::remove_dir_all(d);
                                                }
                                                direct_err = format!(
                                                    "写入 agy 二进制失败（可能正被占用）: {e}"
                                                );
                                                break;
                                            }
                                        }
                                    }
                                    Ok(_) => {
                                        let _ = fs::remove_file(&stage_file);
                                        if had_existing && pass + 1 < max_passes {
                                            if track_progress {
                                                if let Ok(mut g) = agy_update_job().lock() {
                                                    g.downloaded_bytes = 0;
                                                    g.speed_bps = 0;
                                                }
                                            }
                                            continue;
                                        }
                                        if let Some(ref d) = cleanup_dir {
                                            let _ = fs::remove_dir_all(d);
                                        }
                                        direct_err =
                                            "SHA-512 完整性校验失败，已中止更新以保护安全".into();
                                        break;
                                    }
                                    Err(e) => {
                                        if let Some(ref d) = cleanup_dir {
                                            let _ = fs::remove_dir_all(d);
                                        }
                                        direct_err = e;
                                        break;
                                    }
                                }
                            }
                            Err(e) => {
                                // Keep `.part` file when `use_resume_cache` is true so retry resumes.
                                if let Some(ref d) = cleanup_dir {
                                    let _ = fs::remove_dir_all(d);
                                }
                                direct_err = e;
                                break;
                            }
                        }
                    }
                    ok_installed
                }
            }
        }
    } else {
        direct_err = info
            .get("error")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("官方清单不完整，尝试原生更新")
            .to_string();
        false
    };

    if !direct_ok {
        if was_installed {
            if track_progress {
                set_agy_job_phase("installing", "正在回退 `agy update` 原生更新…");
            }
            match native_fallback_fn() {
                Ok((_out, route)) => {
                    method = "native_agy_update";
                    used_route = route;
                }
                Err(ne) => {
                    return json!({
                        "ok": false,
                        "previous_version": prev_ver,
                        "latest_version": latest_ver,
                        "proxy_route": used_route,
                        "error": format!("直连清单更新失败（{direct_err}），回退 `agy update` 亦失败（{ne}）"),
                        "commands": agy_install_commands(),
                    });
                }
            }
        } else {
            return json!({
                "ok": false,
                "previous_version": prev_ver,
                "latest_version": latest_ver,
                "proxy_route": used_route,
                "error": format!("安装 agy CLI 失败：{direct_err}"),
                "commands": agy_install_commands(),
            });
        }
    }

    if !was_installed {
        if track_progress {
            set_agy_job_phase("installing", "正在执行 `agy install` 环境初始化…");
        }
        let _ = run_agy_install_setup(&target_bin);
    }

    invalidate_agy_version_cache();
    clear_login_cache();
    let new_ver = verify_ver_fn(&target_bin);
    let eff_ver = if !new_ver.is_empty() {
        new_ver
    } else if !latest_ver.is_empty() {
        latest_ver.clone()
    } else {
        prev_ver.clone()
    };

    let now_ms = (now_epoch() * 1000.0).round() as i64;
    let cache_payload = json!({
        "ok": true,
        "installed": true,
        "bin_path": target_bin.display().to_string(),
        "platform": agy_cli_platform(),
        "current_version": eff_ver,
        "latest_version": eff_ver,
        "has_update": false,
        "download_url": dl_url,
        "sha512": expected_sha,
        "release_notes": info.get("release_notes").cloned().unwrap_or(json!("")),
        "proxy_route": used_route,
        "checked_at_ms": now_ms,
        "from_cache": false,
        "commands": agy_install_commands(),
        "error": "",
    });
    let cp = agy_update_cache_path();
    if let Some(par) = cp.parent() {
        let _ = fs::create_dir_all(par);
    }
    if let Ok(s) = serde_json::to_string(&cache_payload) {
        let _ = fs::write(cp, s);
        invalidate_agy_update_json_cache();
    }

    log_msg(&format!(
        "agy CLI updated ({method}, route={used_route}): {prev_ver} -> {eff_ver}"
    ));

    let msg = if !was_installed {
        format!("已安装官方 agy CLI v{eff_ver}（通道：{used_route}，SHA-512 校验通过）")
    } else if prev_ver == eff_ver {
        format!("官方 agy CLI 已是最新 v{eff_ver}（通道：{used_route}）")
    } else {
        format!("官方 agy CLI 已升级 v{prev_ver} → v{eff_ver}（通道：{used_route}，SHA-512 校验通过）")
    };

    json!({
        "ok": true,
        "method": method,
        "installed": true,
        "bin_path": target_bin.display().to_string(),
        "previous_version": prev_ver,
        "updated_version": eff_ver,
        "current_version": eff_ver,
        "latest_version": eff_ver,
        "has_update": false,
        "proxy_route": used_route,
        "release_notes": info.get("release_notes").cloned().unwrap_or(json!("")),
        "commands": agy_install_commands(),
        "message": msg,
        "error": "",
    })
}

#[allow(dead_code)]
pub fn apply_agy_cli_update_with<M, D, N, V>(
    target_bin_override: Option<PathBuf>,
    check_manifest_fn: M,
    download_fn: D,
    native_fallback_fn: N,
    verify_ver_fn: V,
) -> Value
where
    M: FnMut() -> Value,
    D: FnMut(&str, &Path, f64) -> Result<String, String>,
    N: FnMut() -> Result<(String, String), String>,
    V: FnMut(&Path) -> String,
{
    apply_agy_cli_update_inner(
        target_bin_override,
        false,
        false,
        check_manifest_fn,
        download_fn,
        native_fallback_fn,
        verify_ver_fn,
    )
}

fn apply_agy_cli_update_live(track_progress: bool) -> Value {
    apply_agy_cli_update_inner(
        None,
        true,
        track_progress,
        || check_agy_cli_update(true),
        |url, dest, idle_sec| {
            download_file_smart_with_progress(
                url,
                dest,
                Duration::from_secs_f64(idle_sec.max(30.0)),
                USER_AGENT,
                true,
                |p| {
                    if track_progress {
                        update_agy_job_download_progress(&p);
                    }
                },
            )
        },
        || run_native_agy_update(180.0),
        |_| detect_local_agy_version().1,
    )
}

pub fn apply_agy_cli_update() -> Value {
    apply_agy_cli_update_live(false)
}

/// Launches the `agy` CLI download/install/update job on a background worker thread and returns
/// immediately (<5ms) so MCP tool calls never hit the 60s client timeout on ~335 MB binaries.
/// Concurrent calls return the existing running job's live progress instead of failing.
pub fn start_agy_cli_update_background_with<R, P>(run_fn: R, post_sync_fn: P) -> Value
where
    R: FnOnce() -> Value + Send + 'static,
    P: FnOnce(&mut Value) + Send + 'static,
{
    let now_ms = (now_epoch() * 1000.0).round() as i64;
    let initial_progress = {
        let mut g = agy_update_job()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if g.status == "running" {
            return json!({
                "ok": true,
                "async": true,
                "started": false,
                "in_progress": true,
                "progress": g.to_progress_json(),
                "commands": agy_install_commands(),
            });
        }
        *g = AgyUpdateJobState {
            status: "running".into(),
            phase: "checking".into(),
            started_at_ms: now_ms,
            updated_at_ms: now_ms,
            message: "正在拉取官方 agy CLI 版本清单…".into(),
            ..AgyUpdateJobState::default()
        };
        g.to_progress_json()
    };

    thread::spawn(move || {
        struct PanicGuard {
            completed: bool,
        }
        impl Drop for PanicGuard {
            fn drop(&mut self) {
                if !self.completed {
                    let ts = (now_epoch() * 1000.0).round() as i64;
                    if let Ok(mut g) = agy_update_job().lock() {
                        if g.status == "running" {
                            g.status = "error".into();
                            g.phase = "error".into();
                            g.error = "agy CLI 后台更新线程意外中断，请重试".into();
                            g.updated_at_ms = ts;
                            g.result = Some(json!({
                                "ok": false,
                                "error": g.error.clone(),
                                "commands": agy_install_commands(),
                            }));
                        }
                    }
                }
            }
        }
        let mut guard = PanicGuard { completed: false };

        let mut res = run_fn();
        let ok = res.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
        if ok {
            set_agy_job_phase("syncing", "安装完成，正在同步账号登录态与实时额度…");
            post_sync_fn(&mut res);
        }
        // `post_sync_fn` captures the snapshot while the job is still in `running/syncing`;
        // strip that transient progress so applying `result.snapshot` never re-arms the poller.
        if let Some(agy_cli) = res
            .get_mut("snapshot")
            .and_then(|s| s.get_mut("agy_cli"))
            .and_then(|a| a.as_object_mut())
        {
            agy_cli.remove("update_progress");
        }
        let finish_ms = (now_epoch() * 1000.0).round() as i64;
        if let Ok(mut g) = agy_update_job().lock() {
            g.updated_at_ms = finish_ms;
            if ok {
                g.status = "done".into();
                g.phase = "done".into();
                if g.total_bytes > 0 {
                    g.downloaded_bytes = g.total_bytes;
                }
                g.message = res
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("官方 agy CLI 更新完成")
                    .to_string();
                g.error.clear();
            } else {
                g.status = "error".into();
                g.phase = "error".into();
                g.error = res
                    .get("error")
                    .and_then(|v| v.as_str())
                    .unwrap_or("agy CLI 更新失败")
                    .to_string();
            }
            g.result = Some(res);
        }
        guard.completed = true;
    });

    json!({
        "ok": true,
        "async": true,
        "started": true,
        "in_progress": true,
        "progress": initial_progress,
        "commands": agy_install_commands(),
    })
}

pub fn start_agy_cli_update_background<P>(post_sync_fn: P) -> Value
where
    P: FnOnce(&mut Value) + Send + 'static,
{
    start_agy_cli_update_background_with(|| apply_agy_cli_update_live(true), post_sync_fn)
}

fn install_commands(repo_slug: &str) -> Value {
    let repo_url = format!("https://github.com/{repo_slug}");
    let raw_base = format!("https://raw.githubusercontent.com/{repo_slug}/main");
    json!({
        "windows": format!("irm {raw_base}/scripts/install.ps1 | iex"),
        "unix": format!("curl -fsSL {raw_base}/scripts/install.sh | bash"),
        "agy": format!("agy plugin install {repo_url}"),
    })
}

fn notify_manual_reload_required(_server_name: &str) -> bool {
    false
}

pub fn check_plugin_update_with<F>(
    force: bool,
    plugin_root_override: Option<&Path>,
    boot_version_override: Option<&str>,
    mut fetch_fn: F,
) -> Value
where
    F: FnMut(&str, f64) -> Result<String, String>,
{
    let root = plugin_root_override
        .map(PathBuf::from)
        .unwrap_or_else(plugin_root);
    let manifest = read_local_manifest(&root);
    let disk_ver = manifest
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("3.2.0")
        .trim()
        .to_string();
    let boot_ver = boot_version_override
        .unwrap_or(env!("CARGO_PKG_VERSION"))
        .trim()
        .to_string();
    let repo_slug = repo_slug_from_manifest(&manifest);
    let repo_url = format!("https://github.com/{repo_slug}");
    let cmds = install_commands(&repo_slug);
    let now_ms = (now_epoch() * 1000.0).round() as i64;
    let cur_pid = std::process::id() as u64;
    let cache_p = update_cache_path();

    // Check if disk manifest was upgraded by another process or zip extractor
    if is_newer_version(&disk_ver, &boot_ver) {
        return json!({
            "ok": true,
            "current_version": boot_ver,
            "latest_version": disk_ver,
            "has_update": false,
            "restart_required": true,
            "pending_restart_version": disk_ver,
            "from_cache": false,
            "checked_at_ms": now_ms,
            "repo_url": repo_url,
            "release_url": format!("{repo_url}/releases"),
            "release_notes": "",
            "changelog_v": 2,
            "install_mode": if root.join(".git").is_dir() { "git" } else { "zip" },
            "commands": cmds,
            "error": "",
        });
    }

    if !force {
        if let Ok(raw) = fs::read_to_string(&cache_p) {
            if let Ok(mut cached) = serde_json::from_str::<Value>(&raw) {
                let checked_ms = cached.get("checked_at_ms").and_then(|v| v.as_i64()).unwrap_or(0);
                let age_sec = (now_ms - checked_ms) / 1000;
                if age_sec < CHECK_TTL_SEC {
                    let applied_pid = cached.get("applied_by_pid").and_then(|v| v.as_u64());
                    let restart_req = if cached.get("restart_required").and_then(|v| v.as_bool()).unwrap_or(false) {
                        applied_pid == Some(cur_pid)
                    } else {
                        false
                    };
                    if let Some(obj) = cached.as_object_mut() {
                        obj.insert("restart_required".into(), json!(restart_req));
                        if !restart_req {
                            obj.insert("has_update".into(), json!(is_newer_version(
                                obj.get("latest_version").and_then(|v| v.as_str()).unwrap_or(&disk_ver),
                                &disk_ver,
                            )));
                        }
                        obj.insert("from_cache".into(), json!(true));
                    }
                    return cached;
                }
            }
        }
    }

    let raw_base = format!("https://raw.githubusercontent.com/{repo_slug}/main");
    let manifest_url = format!("{raw_base}/plugin.json");
    let remote_text = match fetch_fn(&manifest_url, 6.0) {
        Ok(s) => s,
        Err(e) => {
            return json!({
                "ok": false,
                "current_version": disk_ver,
                "latest_version": disk_ver,
                "has_update": false,
                "restart_required": false,
                "from_cache": false,
                "checked_at_ms": now_ms,
                "repo_url": repo_url,
                "release_url": format!("{repo_url}/releases"),
                "commands": cmds,
                "error": e,
            });
        }
    };
    let Ok(remote_manifest) = serde_json::from_str::<Value>(&remote_text) else {
        return json!({
            "ok": false,
            "current_version": disk_ver,
            "latest_version": disk_ver,
            "has_update": false,
            "restart_required": false,
            "error": "远端 plugin.json 解析失败",
            "commands": cmds,
        });
    };
    let latest_ver = remote_manifest
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or(&disk_ver)
        .trim()
        .to_string();
    let has_update = is_newer_version(&latest_ver, &disk_ver);
    let notes = ["docs/CHANGELOG.md", "CHANGELOG.md"]
        .into_iter()
        .find_map(|rel| {
            fetch_fn(&format!("{raw_base}/{rel}"), 5.0)
                .ok()
                .map(|md| extract_changelog_section(&md, &latest_ver))
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_default();

    let out = json!({
        "ok": true,
        "current_version": disk_ver,
        "latest_version": latest_ver,
        "has_update": has_update,
        "restart_required": false,
        "from_cache": false,
        "checked_at_ms": now_ms,
        "repo_url": repo_url,
        "release_url": format!("{repo_url}/releases"),
        "release_notes": notes,
        "changelog_v": 2,
        "install_mode": if root.join(".git").is_dir() { "git" } else { "zip" },
        "proxy_route": current_route_summary(),
        "commands": cmds,
        "error": "",
    });
    if let Some(par) = cache_p.parent() {
        let _ = fs::create_dir_all(par);
    }
    if let Ok(s) = serde_json::to_string(&out) {
        let _ = fs::write(&cache_p, s);
        invalidate_agy_update_json_cache();
    }
    out
}

pub fn check_plugin_update(force: bool) -> Value {
    check_plugin_update_with(force, None, None, default_fetch_text)
}

pub fn safe_extract_zip(zip_path: &Path, dest_dir: &Path) -> Result<PathBuf, String> {
    let f = fs::File::open(zip_path).map_err(|e| format!("open zip: {e}"))?;
    let mut archive = ZipArchive::new(f).map_err(|e| format!("invalid zip: {e}"))?;
    fs::create_dir_all(dest_dir).map_err(|e| format!("mkdir extract: {e}"))?;
    let mut roots = HashSet::new();

    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|e| format!("zip item: {e}"))?;
        let rel = PathBuf::from(file.name());
        for comp in rel.components() {
            match comp {
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(format!("Unsafe zip path: {}", file.name()));
                }
                _ => {}
            }
        }
        if let Some(Component::Normal(first)) = rel.components().next() {
            roots.insert(first.to_string_lossy().to_string());
        }
        let target = dest_dir.join(&rel);
        if file.is_dir() {
            fs::create_dir_all(&target).map_err(|e| format!("mkdir zip dir: {e}"))?;
        } else {
            if let Some(par) = target.parent() {
                fs::create_dir_all(par).map_err(|e| format!("mkdir zip file parent: {e}"))?;
            }
            let mut out = fs::File::create(&target).map_err(|e| format!("create extracted file: {e}"))?;
            io::copy(&mut file, &mut out).map_err(|e| format!("extract file: {e}"))?;
        }
    }
    if roots.len() == 1 {
        let candidate = dest_dir.join(roots.into_iter().next().unwrap());
        if candidate.is_dir() {
            return Ok(candidate);
        }
    }
    Ok(dest_dir.to_path_buf())
}

fn atomic_copy_file(src: &Path, dst: &Path) -> Result<(), String> {
    if let Some(par) = dst.parent() {
        fs::create_dir_all(par).map_err(|e| format!("mkdir {}: {e}", par.display()))?;
    }
    let tmp = dst.with_extension(format!("upd.{}", std::process::id()));
    fs::copy(src, &tmp).map_err(|e| format!("copy to {}: {e}", tmp.display()))?;
    if fs::rename(&tmp, dst).is_ok() {
        return Ok(());
    }
    // Windows permits renaming an active executable to *.old
    if dst.exists() {
        let old = dst.with_extension("old");
        let _ = fs::remove_file(&old);
        let _ = fs::rename(dst, &old);
    }
    fs::rename(&tmp, dst).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("rename to {}: {e}", dst.display())
    })
}

fn backup_and_copy_file(
    src: &Path,
    dst: &Path,
    backup_root: &Path,
    plugin_root_dir: &Path,
    touched: &mut Vec<(PathBuf, Option<PathBuf>)>,
) -> Result<(), String> {
    let bak_opt = if dst.is_file() {
        let rel = dst.strip_prefix(plugin_root_dir).unwrap_or(dst);
        let bak_path = backup_root.join(rel);
        if let Some(par) = bak_path.parent() {
            fs::create_dir_all(par).map_err(|e| format!("mkdir backup: {e}"))?;
        }
        fs::copy(dst, &bak_path).map_err(|e| format!("backup {}: {e}", dst.display()))?;
        Some(bak_path)
    } else {
        None
    };
    if let Err(e) = atomic_copy_file(src, dst) {
        if let Some(bp) = bak_opt {
            let _ = atomic_copy_file(&bp, dst);
        }
        return Err(e);
    }
    touched.push((dst.to_path_buf(), bak_opt));
    Ok(())
}

fn rollback_touched(touched: &[(PathBuf, Option<PathBuf>)]) {
    for (dst, bak_opt) in touched.iter().rev() {
        match bak_opt {
            Some(bp) => {
                let _ = atomic_copy_file(bp, dst);
            }
            None => {
                let _ = fs::remove_file(dst);
            }
        }
    }
}

fn sync_dir_tree_tx(
    src_dir: &Path,
    dst_dir: &Path,
    backup_root: &Path,
    plugin_root_dir: &Path,
    touched: &mut Vec<(PathBuf, Option<PathBuf>)>,
) -> Result<(), String> {
    if !src_dir.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(dst_dir).map_err(|e| format!("mkdir {}: {e}", dst_dir.display()))?;
    let mut src_names = HashSet::new();
    for entry in fs::read_dir(src_dir).map_err(|e| e.to_string())?.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy().to_string();
        if matches!(name_str.as_str(), "data" | ".git" | "target" | "__pycache__") {
            continue;
        }
        src_names.insert(name_str);
        let s_p = entry.path();
        let d_p = dst_dir.join(&name);
        if s_p.is_dir() {
            sync_dir_tree_tx(&s_p, &d_p, backup_root, plugin_root_dir, touched)?;
        } else if s_p.is_file() {
            backup_and_copy_file(&s_p, &d_p, backup_root, plugin_root_dir, touched)?;
        }
    }
    if let Ok(rd) = fs::read_dir(dst_dir) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if src_names.contains(&name) {
                continue;
            }
            let p = entry.path();
            if p.is_file() {
                if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                    let dot_ext = format!(".{}", ext.to_ascii_lowercase());
                    if STALE_PRUNE_EXTS.contains(&dot_ext.as_str()) {
                        let _ = fs::remove_file(&p);
                    }
                }
            }
        }
    }
    Ok(())
}

fn verify_optional_sha512_sidecar(zip_path: &Path, expected_hex: Option<&str>) -> Result<&'static str, String> {
    let Some(exp) = expected_hex.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok("unverified_zip");
    };
    let actual = sha512_hex_file(zip_path)?;
    if !actual.eq_ignore_ascii_case(exp) {
        return Err(format!("更新包 SHA-512 校验不匹配（期望 {exp}，实际 {actual}）"));
    }
    Ok("verified_sha512")
}

pub fn apply_plugin_update_with<D, R>(
    plugin_root_override: Option<&Path>,
    auto_refresh: bool,
    mut download_fn: D,
    mut refresh_fn: R,
) -> Value
where
    D: FnMut(&str, &Path, f64) -> Result<(), String>,
    R: FnMut(&str) -> bool,
{
    let root = plugin_root_override
        .map(PathBuf::from)
        .unwrap_or_else(plugin_root);
    let manifest = read_local_manifest(&root);
    let prev_ver = manifest
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("3.4.0")
        .to_string();
    let repo_slug = repo_slug_from_manifest(&manifest);
    let repo_url = format!("https://github.com/{repo_slug}");
    let cmds = install_commands(&repo_slug);

    let stage_dir = env::temp_dir().join(format!("qm_upd_stage_{}", std::process::id()));
    let backup_dir = stage_dir.join("rollback_bak");
    let _ = fs::remove_dir_all(&stage_dir);
    if fs::create_dir_all(&backup_dir).is_err() {
        return json!({"ok": false, "error": "创建临时更新目录失败", "commands": cmds});
    }
    let zip_path = stage_dir.join("repo.zip");
    let zip_url = format!("{repo_url}/archive/refs/heads/main.zip");
    if let Err(e) = download_fn(&zip_url, &zip_path, 25.0) {
        let _ = fs::remove_dir_all(&stage_dir);
        return json!({"ok": false, "error": format!("下载更新包失败: {e}"), "commands": cmds});
    }
    let integrity = match verify_optional_sha512_sidecar(&zip_path, None) {
        Ok(tag) => tag,
        Err(e) => {
            let _ = fs::remove_dir_all(&stage_dir);
            return json!({"ok": false, "error": e, "commands": cmds});
        }
    };

    let extract_dir = stage_dir.join("extracted");
    let src_root = match safe_extract_zip(&zip_path, &extract_dir) {
        Ok(r) => r,
        Err(e) => {
            let _ = fs::remove_dir_all(&stage_dir);
            return json!({"ok": false, "error": e, "commands": cmds});
        }
    };

    // Stop running Floating HUD before replacing binary on live installs, then restart after swap
    let _hud_autostart_guard = if plugin_root_override.is_none() {
        Some(crate::hud_ctl::suppress_hud_autostart())
    } else {
        None
    };
    let restart_hud = plugin_root_override.is_none() && crate::hud_ctl::is_hud_running();
    if restart_hud {
        let _ = crate::hud_ctl::stop_hud(false);
    }

    let mut touched: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    for fname in MANAGED_FILES {
        let sp = src_root.join(fname);
        if sp.is_file() {
            if let Err(e) = backup_and_copy_file(&sp, &root.join(fname), &backup_dir, &root, &mut touched) {
                rollback_touched(&touched);
                if restart_hud {
                    let _ = crate::hud_ctl::start_hud(false);
                }
                let _ = fs::remove_dir_all(&stage_dir);
                return json!({"ok": false, "error": format!("更新失败并已自动回滚：{e}"), "rolled_back": true, "commands": cmds});
            }
        }
    }
    for dname in MANAGED_DIRS {
        let sd = src_root.join(dname);
        if sd.is_dir() {
            if let Err(e) = sync_dir_tree_tx(&sd, &root.join(dname), &backup_dir, &root, &mut touched) {
                rollback_touched(&touched);
                if restart_hud {
                    let _ = crate::hud_ctl::start_hud(false);
                }
                let _ = fs::remove_dir_all(&stage_dir);
                return json!({"ok": false, "error": format!("更新失败并已自动回滚：{e}"), "rolled_back": true, "commands": cmds});
            }
        }
    }
    if restart_hud {
        let _ = crate::hud_ctl::start_hud(false);
    }

    let new_manifest = read_local_manifest(&root);
    let new_ver = new_manifest
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or(&prev_ver)
        .to_string();
    let notes = ["docs/CHANGELOG.md", "CHANGELOG.md"]
        .into_iter()
        .find_map(|rel| {
            fs::read_to_string(root.join(rel))
                .ok()
                .map(|md| extract_changelog_section(&md, &new_ver))
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_default();
    let _ = fs::remove_dir_all(&stage_dir);

    let now_ms = (now_epoch() * 1000.0).round() as i64;
    let cur_pid = std::process::id() as u64;
    let auto_reloaded = if auto_refresh {
        refresh_fn(MCP_SERVER_NAME)
    } else {
        false
    };

    let cache_payload = json!({
        "ok": true,
        "current_version": new_ver,
        "latest_version": new_ver,
        "has_update": false,
        "restart_required": true,
        "pending_restart_version": new_ver,
        "applied_by_pid": cur_pid,
        "checked_at_ms": now_ms,
        "repo_url": repo_url,
        "release_url": format!("{repo_url}/releases"),
        "release_notes": notes,
        "changelog_v": 2,
        "install_mode": if root.join(".git").is_dir() { "git" } else { "zip" },
        "proxy_route": current_route_summary(),
        "commands": cmds,
        "error": "",
    });
    let cp = update_cache_path();
    if let Some(par) = cp.parent() {
        let _ = fs::create_dir_all(par);
    }
    let _ = fs::write(cp, serde_json::to_string(&cache_payload).unwrap_or_default());

    let msg = if auto_reloaded {
        format!("已更新至 v{new_ver}（本地账号数据已保留），已自动触发后台 MCP 服务重载；请关闭并重开本面板使用新版。")
    } else {
        format!("已更新至 v{new_ver}（本地账号数据已保留），请在 Customizations 中重载插件或重启客户端生效。")
    };

    json!({
        "ok": true,
        "previous_version": prev_ver,
        "updated_version": new_ver,
        "current_version": new_ver,
        "latest_version": new_ver,
        "has_update": false,
        "restart_required": true,
        "pending_restart_version": new_ver,
        "auto_reloaded": auto_reloaded,
        "repo_url": repo_url,
        "release_url": format!("{repo_url}/releases"),
        "release_notes": notes,
        "integrity": integrity,
        "hud_restarted": restart_hud,
        "commands": cmds,
        "message": msg,
        "error": "",
    })
}

pub fn apply_plugin_update() -> Value {
    apply_plugin_update_with(None, true, default_download_file, notify_manual_reload_required)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::DATA_DIR_ENV;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    #[test]
    fn test_semver_comparison_and_changelog_section() {
        assert!(is_newer_version("2.2.1", "2.2.0"));
        assert!(is_newer_version("v2.3.0", "2.2.9"));
        assert!(is_newer_version("2.2.0", "2.2.0-rc1"));
        assert!(!is_newer_version("2.2.0", "2.2.0"));
        assert!(!is_newer_version("2.1.9", "2.2.0"));

        let long_cl = format!(
            "## [3.1.1] - 2026-12-01\n\n### Changed\n- **第一项**：{}\n- **第二项**：完整保留末尾句子。",
            "详细说明".repeat(90)
        );
        let notes = extract_changelog_section(&long_cl, "3.1.1");
        assert!(notes.contains("### Changed"));
        assert!(notes.ends_with("完整保留末尾句子。"));
    }

    #[test]
    fn test_check_apply_zip_and_block_traversal() {
        let _lock = crate::storage::tests::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let tmp = env::temp_dir().join(format!("qm_rust_upd_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let data_dir = tmp.join("data");
        let plugin_dir = tmp.join("live_plugin");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(plugin_dir.join("ui")).unwrap();
        fs::create_dir_all(plugin_dir.join("data")).unwrap();
        fs::write(plugin_dir.join("plugin.json"), r#"{"name":"quota-matrix","version":"2.2.0"}"#).unwrap();
        fs::write(plugin_dir.join("data").join("state.json"), r#"{"keep":"secret"}"#).unwrap();
        env::set_var(DATA_DIR_ENV, &data_dir);

        let mut fetch_calls = 0usize;
        let res1 = check_plugin_update_with(
            false,
            Some(&plugin_dir),
            Some("2.2.0"),
            |url, _| {
                fetch_calls += 1;
                if url.contains("plugin.json") {
                    Ok(r#"{"name":"quota-matrix","version":"2.3.0"}"#.into())
                } else {
                    Ok("## [2.3.0] - 2026-12-02\n\n- Added awesome update widget.\n".into())
                }
            },
        );
        assert_eq!(res1["has_update"], true);
        assert!(res1["release_notes"].as_str().unwrap().contains("Added awesome"));

        let res2 = check_plugin_update_with(false, Some(&plugin_dir), Some("2.2.0"), |_, _| Err("cached".into()));
        assert_eq!(res2["from_cache"], true);
        assert_eq!(fetch_calls, 2);

        let apply_res = apply_plugin_update_with(
            Some(&plugin_dir),
            true,
            |_, dest_zip, _| {
                let f = fs::File::create(dest_zip).map_err(|e| e.to_string())?;
                let mut zw = zip::ZipWriter::new(f);
                let opts = SimpleFileOptions::default();
                zw.start_file("antigravity-quota-matrix-main/plugin.json", opts).unwrap();
                zw.write_all(br#"{"name":"quota-matrix","version":"2.3.0"}"#).unwrap();
                zw.start_file("antigravity-quota-matrix-main/CHANGELOG.md", opts).unwrap();
                zw.write_all(b"## [2.3.0]\n- Upgraded safely\n").unwrap();
                zw.start_file("antigravity-quota-matrix-main/ui/app.html", opts).unwrap();
                zw.write_all(b"<html>v2.3.0</html>").unwrap();
                zw.finish().unwrap();
                Ok(())
            },
            |name| name == MCP_SERVER_NAME,
        );
        assert_eq!(apply_res["ok"], true);
        assert_eq!(apply_res["auto_reloaded"], true);
        assert_eq!(apply_res["updated_version"], "2.3.0");
        assert_eq!(
            fs::read_to_string(plugin_dir.join("data").join("state.json")).unwrap(),
            r#"{"keep":"secret"}"#
        );

        let stale = check_plugin_update_with(false, Some(&plugin_dir), Some("2.2.0"), |_, _| Err("unused".into()));
        assert_eq!(stale["restart_required"], true);
        assert_eq!(stale["pending_restart_version"], "2.3.0");

        let bad_zip = tmp.join("bad.zip");
        {
            let f = fs::File::create(&bad_zip).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            zw.start_file("../../evil.txt", SimpleFileOptions::default()).unwrap();
            zw.write_all(b"nope").unwrap();
            zw.finish().unwrap();
        }
        assert!(safe_extract_zip(&bad_zip, &tmp.join("ext")).is_err());

        env::remove_var(DATA_DIR_ENV);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_sha512_nist_vectors_and_agy_updater_flow() {
        // NIST FIPS 180-4 SHA-512 test vectors
        assert_eq!(
            sha512_hex_bytes(b""),
            "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e"
        );
        assert_eq!(
            sha512_hex_bytes(b"abc"),
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
        );
        assert_eq!(
            sha512_hex_bytes(b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu"),
            "8e959b75dae313da8cf4f72814fc143f8f7779c6eb9f7fa17299aeadb6889018501d289e4900f7e4331b99dec4b5433ac7d329eeb6dd26545e96e55b874be909"
        );

        assert!(is_allowed_agy_download_url(
            "https://storage.googleapis.com/antigravity-public/antigravity-cli/1.5.30/windows-x64/cli_windows_x64.exe"
        ));
        assert!(!is_allowed_agy_download_url("http://storage.googleapis.com/foo"));
        assert!(!is_allowed_agy_download_url("https://evil.example.com/agy.exe"));

        let cl_notes = extract_agy_changelog_notes(
            "1.5.30:\n· Fixed auth sync.\n· Improved proxy.\n1.5.29:\n· Added filter.\n1.5.28:\n· Old.\n",
            "1.5.30",
            "1.5.28",
        );
        assert!(cl_notes.contains("### v1.5.30"));
        assert!(cl_notes.contains("### v1.5.29"));
        assert!(!cl_notes.contains("### v1.5.28"));

        let _lock = crate::storage::tests::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let tmp = env::temp_dir().join(format!("qm_rust_agy_upd_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        env::set_var(DATA_DIR_ENV, &tmp);

        let fake_bin = tmp.join("agy_test.exe");
        fs::write(&fake_bin, b"old-binary-1.5.28").unwrap();
        let new_payload = b"new-binary-1.5.30-verified";
        let good_sha = sha512_hex_bytes(new_payload);

        // 1. Check manifest
        let chk = check_agy_cli_update_with(
            true,
            Some((Some(fake_bin.clone()), "1.5.28".into())),
            |_, _| {
                Ok((
                    json!({
                        "version": "1.5.30",
                        "url": "https://storage.googleapis.com/antigravity-public/agy.exe",
                        "sha512": good_sha,
                    })
                    .to_string(),
                    "系统代理 (127.0.0.1:7897)".into(),
                ))
            },
            || Some("1.5.30:\n· Unified session support.\n".into()),
        );
        assert_eq!(chk["ok"], true);
        assert_eq!(chk["has_update"], true);
        assert_eq!(chk["latest_version"], "1.5.30");
        assert_eq!(chk["proxy_route"], "系统代理 (127.0.0.1:7897)");

        // 2. Reject bad SHA-512 & fail fallback cleanly
        let bad_res = apply_agy_cli_update_with(
            Some(fake_bin.clone()),
            || chk.clone(),
            |_, dest, _| {
                fs::write(dest, b"corrupted-payload").map_err(|e| e.to_string())?;
                Ok("直连".into())
            },
            || Err("native disabled in test".into()),
            |_| "1.5.28".into(),
        );
        assert_eq!(bad_res["ok"], false);
        assert!(bad_res["error"].as_str().unwrap().contains("SHA-512"));
        assert_eq!(fs::read(&fake_bin).unwrap(), b"old-binary-1.5.28");

        // 3. Valid SHA-512 swaps binary atomically
        let ok_res = apply_agy_cli_update_with(
            Some(fake_bin.clone()),
            || chk.clone(),
            |_, dest, _| {
                fs::write(dest, new_payload).map_err(|e| e.to_string())?;
                Ok("系统代理 (127.0.0.1:7897)".into())
            },
            || Err("should not fallback".into()),
            |_| "1.5.30".into(),
        );
        assert_eq!(ok_res["ok"], true);
        assert_eq!(ok_res["method"], "manifest_sha512");
        assert_eq!(ok_res["updated_version"], "1.5.30");
        assert_eq!(fs::read(&fake_bin).unwrap(), new_payload);

        env::remove_var(DATA_DIR_ENV);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_background_agy_cli_update_job_lifecycle_and_dedup() {
        let _lock = crate::storage::tests::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Ok(mut g) = agy_update_job().lock() {
            *g = AgyUpdateJobState::default();
        }

        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let started = start_agy_cli_update_background_with(
            move || {
                update_agy_job_download_progress(&DownloadProgress {
                    downloaded_bytes: 50_000_000,
                    total_bytes: 335_000_000,
                    speed_bps: 1_500_000,
                    route: "系统代理 (127.0.0.1:7897)".into(),
                });
                let _ = rx.recv_timeout(Duration::from_secs(3));
                json!({
                    "ok": true,
                    "installed": true,
                    "updated_version": "1.6.4",
                    "message": "已安装官方 agy CLI v1.6.4",
                })
            },
            |res| {
                // Mirror `mcp_stdio.rs`: capture `agy_cli` summary while job is in `syncing` phase.
                let syncing_summary = read_cached_agy_cli_summary();
                assert_eq!(syncing_summary["update_progress"]["status"], "running");
                assert_eq!(syncing_summary["update_progress"]["phase"], "syncing");
                if let Some(obj) = res.as_object_mut() {
                    obj.insert("synced".into(), json!(true));
                    obj.insert("snapshot".into(), json!({ "agy_cli": syncing_summary }));
                }
            },
        );
        assert_eq!(started["ok"], true);
        assert_eq!(started["started"], true);
        assert_eq!(started["in_progress"], true);

        // Concurrent trigger must return existing in-progress job instead of an error
        let dup = start_agy_cli_update_background_with(|| json!({"ok": false}), |_| {});
        assert_eq!(dup["ok"], true);
        assert_eq!(dup["started"], false);
        assert_eq!(dup["in_progress"], true);

        // Wait briefly for progress update to register, then release worker
        thread::sleep(Duration::from_millis(60));
        let mid = read_agy_cli_update_job_status();
        assert_eq!(mid["in_progress"], true);
        let _ = tx.send(());

        let mut final_st = Value::Null;
        for _ in 0..40 {
            let st = read_agy_cli_update_job_status();
            if st["in_progress"] == false {
                final_st = st;
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
        assert_eq!(final_st["ok"], true);
        assert_eq!(final_st["updated_version"], "1.6.4");
        assert_eq!(final_st["synced"], true);
        assert_eq!(final_st["progress"]["status"], "done");
        assert!(
            final_st["snapshot"]["agy_cli"].get("update_progress").is_none(),
            "Completed job snapshot must not embed stale running/syncing update_progress"
        );
        assert!(
            read_cached_agy_cli_summary().get("update_progress").is_none(),
            "Cached agy summary must omit update_progress once job is no longer running"
        );

        if let Ok(mut g) = agy_update_job().lock() {
            *g = AgyUpdateJobState::default();
        }
    }
}
