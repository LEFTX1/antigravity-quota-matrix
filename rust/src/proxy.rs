use crate::storage::load_state_arc;
use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::io;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::path::Path;
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use url::Url;

const GOOD_ROUTE_TTL_SEC: u64 = 300;
const LOCAL_SCAN_TTL_SEC: u64 = 30;
const LOOPBACK_PROBE_TIMEOUT_MS: u64 = 180;

pub fn redact_proxy_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Ok(mut parsed) = Url::parse(trimmed) {
        if !parsed.username().is_empty() || parsed.password().is_some() {
            let _ = parsed.set_username("***");
            let _ = parsed.set_password(None);
        }
        let s = parsed.to_string();
        return s.trim_end_matches('/').to_string();
    }
    if let Some(at_idx) = trimmed.rfind('@') {
        let host_part = &trimmed[at_idx + 1..];
        if let Some((scheme, _)) = trimmed.split_once("://") {
            return format!("{scheme}://***@{host_part}");
        }
        return format!("***@{host_part}");
    }
    trimmed.to_string()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyRoute {
    pub url: Option<String>,
    pub source: String,
}

impl ProxyRoute {
    pub fn direct() -> Self {
        Self {
            url: None,
            source: "直连".to_string(),
        }
    }

    pub fn proxy(url: String, source: impl Into<String>) -> Self {
        Self {
            url: Some(url),
            source: source.into(),
        }
    }

    pub fn label(&self) -> String {
        match &self.url {
            None => self.source.clone(),
            Some(u) => {
                let redacted = redact_proxy_url(u);
                let short = redacted
                    .trim_start_matches("http://")
                    .trim_start_matches("https://");
                format!("{} ({short})", self.source)
            }
        }
    }
}

fn route_host_key(url: &str) -> String {
    Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
        .unwrap_or_default()
}

fn last_good_route_cache() -> &'static Mutex<HashMap<String, (Instant, String, ProxyRoute)>> {
    static C: OnceLock<Mutex<HashMap<String, (Instant, String, ProxyRoute)>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

fn local_scan_cache() -> &'static Mutex<Option<(Instant, Vec<ProxyRoute>)>> {
    static C: OnceLock<Mutex<Option<(Instant, Vec<ProxyRoute>)>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(None))
}

const ROUTE_SUMMARY_TTL_SEC: u64 = 30;

fn route_summary_cache() -> &'static Mutex<Option<(Instant, String)>> {
    static C: OnceLock<Mutex<Option<(Instant, String)>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(None))
}

pub fn invalidate_proxy_cache() {
    if let Ok(mut g) = last_good_route_cache().lock() {
        g.clear();
    }
    if let Ok(mut g) = local_scan_cache().lock() {
        *g = None;
    }
    if let Ok(mut g) = route_summary_cache().lock() {
        *g = None;
    }
}

fn remember_good_route(custom_key: &str, target_url: &str, route: &ProxyRoute) {
    let host = route_host_key(target_url);
    if let Ok(mut g) = last_good_route_cache().lock() {
        let now = Instant::now();
        g.insert(host, (now, custom_key.to_string(), route.clone()));
        g.insert(String::new(), (now, custom_key.to_string(), route.clone()));
    }
}

fn recall_good_route(custom_key: &str, target_url: &str) -> Option<ProxyRoute> {
    let g = last_good_route_cache().lock().ok()?;
    let host = route_host_key(target_url);
    let entry = g.get(&host).or_else(|| g.get(""))?;
    let (at, key, route) = entry;
    if at.elapsed() < Duration::from_secs(GOOD_ROUTE_TTL_SEC) && key == custom_key {
        Some(route.clone())
    } else {
        None
    }
}

pub fn normalize_proxy_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 256 {
        return None;
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let candidate = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    let parsed = Url::parse(&candidate).ok()?;
    let scheme = parsed.scheme().to_ascii_lowercase();
    if !matches!(
        scheme.as_str(),
        "http" | "https" | "socks5" | "socks5h" | "socks4" | "socks4a"
    ) {
        return None;
    }
    let host = parsed.host_str()?;
    if host.is_empty() {
        return None;
    }
    let _ = parsed.port_or_known_default()?;
    Some(candidate.trim_end_matches('/').to_string())
}

pub fn parse_win_proxy_server(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if !trimmed.contains('=') {
        return normalize_proxy_url(trimmed);
    }
    let mut http_proxy: Option<String> = None;
    let mut socks_proxy: Option<String> = None;
    for part in trimmed.split(';') {
        let Some((scheme, addr)) = part.split_once('=') else {
            continue;
        };
        let scheme = scheme.trim().to_ascii_lowercase();
        let addr = addr.trim();
        if addr.is_empty() {
            continue;
        }
        if scheme == "https" {
            if let Some(u) = normalize_proxy_url(addr) {
                return Some(u);
            }
        } else if scheme == "http" {
            http_proxy = normalize_proxy_url(addr);
        } else if scheme.starts_with("socks") && socks_proxy.is_none() {
            let s = if addr.contains("://") {
                addr.to_string()
            } else {
                format!("socks5://{addr}")
            };
            socks_proxy = normalize_proxy_url(&s);
        }
    }
    http_proxy.or(socks_proxy)
}

#[cfg(windows)]
fn read_os_system_proxy() -> Option<String> {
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

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe {
        let subkey = to_wide(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings");
        let mut hkey: isize = 0;
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return None;
        }
        let mut enabled: u32 = 0;
        let mut enabled_len: u32 = std::mem::size_of::<u32>() as u32;
        let mut val_type: u32 = 0;
        let enable_name = to_wide("ProxyEnable");
        let rc_en = RegQueryValueExW(
            hkey,
            enable_name.as_ptr(),
            std::ptr::null_mut(),
            &mut val_type,
            (&mut enabled as *mut u32).cast::<u8>(),
            &mut enabled_len,
        );
        if rc_en != 0 || enabled == 0 {
            RegCloseKey(hkey);
            return None;
        }
        let server_name = to_wide("ProxyServer");
        let mut buf = vec![0u16; 512];
        let mut byte_len: u32 = (buf.len() * 2) as u32;
        let rc_srv = RegQueryValueExW(
            hkey,
            server_name.as_ptr(),
            std::ptr::null_mut(),
            &mut val_type,
            buf.as_mut_ptr().cast::<u8>(),
            &mut byte_len,
        );
        RegCloseKey(hkey);
        if rc_srv != 0 || byte_len < 2 {
            return None;
        }
        let u16_len = (byte_len as usize / 2).min(buf.len());
        let s = String::from_utf16_lossy(&buf[..u16_len]);
        parse_win_proxy_server(s.trim_end_matches('\0'))
    }
}

#[cfg(target_os = "macos")]
fn read_os_system_proxy() -> Option<String> {
    let out = Command::new("scutil").arg("--proxy").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let txt = String::from_utf8_lossy(&out.stdout);
    parse_macos_scutil_proxy(&txt)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn read_os_system_proxy() -> Option<String> {
    None
}

#[allow(dead_code)]
pub fn parse_macos_scutil_proxy(txt: &str) -> Option<String> {
    let mut vals = std::collections::HashMap::<String, String>::new();
    for line in txt.lines() {
        if let Some((k, v)) = line.split_once(':') {
            vals.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    let get = |k: &str| vals.get(k).map(String::as_str).unwrap_or("");
    if get("HTTPSEnable") == "1" && !get("HTTPSProxy").is_empty() && !get("HTTPSPort").is_empty() {
        return normalize_proxy_url(&format!("http://{}:{}", get("HTTPSProxy"), get("HTTPSPort")));
    }
    if get("HTTPEnable") == "1" && !get("HTTPProxy").is_empty() && !get("HTTPPort").is_empty() {
        return normalize_proxy_url(&format!("http://{}:{}", get("HTTPProxy"), get("HTTPPort")));
    }
    if get("SOCKSEnable") == "1" && !get("SOCKSProxy").is_empty() && !get("SOCKSPort").is_empty() {
        return normalize_proxy_url(&format!(
            "socks5://{}:{}",
            get("SOCKSProxy"),
            get("SOCKSPort")
        ));
    }
    None
}

#[cfg(windows)]
pub fn read_os_pac_url() -> Option<String> {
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
    let to_wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    unsafe {
        let subkey = to_wide(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings");
        let mut hkey: isize = 0;
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return None;
        }
        let val_name = to_wide("AutoConfigURL");
        let mut buf = vec![0u16; 512];
        let mut byte_len: u32 = (buf.len() * 2) as u32;
        let mut val_type: u32 = 0;
        let rc = RegQueryValueExW(
            hkey,
            val_name.as_ptr(),
            std::ptr::null_mut(),
            &mut val_type,
            buf.as_mut_ptr().cast::<u8>(),
            &mut byte_len,
        );
        RegCloseKey(hkey);
        if rc != 0 || byte_len < 2 {
            return None;
        }
        let u16_len = (byte_len as usize / 2).min(buf.len());
        let s = String::from_utf16_lossy(&buf[..u16_len]);
        let trimmed = s.trim_end_matches('\0').trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    }
}

#[cfg(not(windows))]
pub fn read_os_pac_url() -> Option<String> {
    None
}

pub fn configured_custom_proxy() -> Option<String> {
    let st = load_state_arc();
    st.get("config")
        .and_then(|c| c.get("proxy_url"))
        .and_then(|v| v.as_str())
        .and_then(normalize_proxy_url)
}

fn read_env_proxy() -> Option<String> {
    for key in [
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
        "ALL_PROXY",
        "all_proxy",
    ] {
        if let Ok(val) = env::var(key) {
            if let Some(u) = normalize_proxy_url(&val) {
                return Some(u);
            }
        }
    }
    None
}

pub fn is_loopback_proxy_reachable(proxy_url: &str, timeout_ms: u64) -> bool {
    let Ok(parsed) = Url::parse(proxy_url) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let is_local = host.eq_ignore_ascii_case("localhost")
        || host == "127.0.0.1"
        || host == "::1"
        || host == "[::1]";
    if !is_local {
        return true;
    }
    let Some(port) = parsed.port_or_known_default() else {
        return false;
    };
    let timeout = Duration::from_millis(timeout_ms.clamp(40, 1000));
    let clean_host = host.trim_start_matches('[').trim_end_matches(']');
    let Ok(addrs) = (clean_host, port).to_socket_addrs() else {
        return false;
    };
    for addr in addrs {
        if TcpStream::connect_timeout(&addr, timeout).is_ok() {
            return true;
        }
    }
    false
}

/// Parallel TCP loopback probe for popular local proxy tools (Clash/Mihomo/v2rayN/Nekoray/Surge).
/// Runs all probes concurrently with a tight 180ms timeout so closed Windows loopback ports never stall.
/// Mixed HTTP+SOCKS5 ports emit only HTTP first to avoid redundant failover delays.
pub fn probe_local_proxy_ports(force: bool) -> Vec<ProxyRoute> {
    if !force {
        if let Ok(g) = local_scan_cache().lock() {
            if let Some((at, ref cached)) = *g {
                if at.elapsed() < Duration::from_secs(LOCAL_SCAN_TTL_SEC) {
                    return cached.clone();
                }
            }
        }
    }

    // (port, label, try_http, try_socks5)
    const CANDIDATES: &[(u16, &str, bool, bool)] = &[
        (7897, "Clash Verge", true, false),
        (7890, "Clash", true, false),
        (10809, "v2rayN", true, false),
        (10808, "v2rayN", false, true),
        (2080, "sing-box/Nekoray", true, false),
        (2081, "sing-box/Nekoray", true, false),
        (1087, "Shadowsocks", true, false),
        (7891, "Clash SOCKS", false, true),
        (1080, "SOCKS5", false, true),
        (6152, "Surge", true, false),
        (20171, "v2rayA", true, false),
        (8118, "Privoxy", true, false),
    ];

    let timeout = Duration::from_millis(LOOPBACK_PROBE_TIMEOUT_MS);
    let mut open_flags = vec![false; CANDIDATES.len()];

    thread::scope(|s| {
        let handles: Vec<_> = CANDIDATES
            .iter()
            .map(|&(port, _, _, _)| {
                s.spawn(move || {
                    let v4 = SocketAddr::from(([127, 0, 0, 1], port));
                    if TcpStream::connect_timeout(&v4, timeout).is_ok() {
                        return true;
                    }
                    let v6 = SocketAddr::from(([0, 0, 0, 0, 0, 0, 0, 1], port));
                    TcpStream::connect_timeout(&v6, timeout).is_ok()
                })
            })
            .collect();
        for (i, h) in handles.into_iter().enumerate() {
            open_flags[i] = h.join().unwrap_or(false);
        }
    });

    let mut found = Vec::new();
    for (idx, &(port, name, try_http, try_socks5)) in CANDIDATES.iter().enumerate() {
        if !open_flags[idx] {
            continue;
        }
        if try_http {
            found.push(ProxyRoute::proxy(
                format!("http://127.0.0.1:{port}"),
                format!("自动探测 {name}"),
            ));
        }
        if try_socks5 {
            found.push(ProxyRoute::proxy(
                format!("socks5://127.0.0.1:{port}"),
                format!("自动探测 {name}"),
            ));
        }
    }

    if let Ok(mut g) = local_scan_cache().lock() {
        *g = Some((Instant::now(), found.clone()));
    }
    found
}

pub fn build_proxy_candidates_from(
    custom_proxy: Option<String>,
    env_proxy: Option<String>,
    os_proxy: Option<String>,
    remembered: Option<ProxyRoute>,
    scanned_local: Vec<ProxyRoute>,
    verify_loopback: bool,
) -> Vec<ProxyRoute> {
    let mut out: Vec<ProxyRoute> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    let mut push_unique = |route: ProxyRoute, check_alive: bool| {
        let key = route
            .url
            .as_deref()
            .unwrap_or("__direct__")
            .to_ascii_lowercase();
        if seen.contains(&key) {
            return;
        }
        if check_alive {
            if let Some(ref u) = route.url {
                if !is_loopback_proxy_reachable(u, LOOPBACK_PROBE_TIMEOUT_MS) {
                    return;
                }
            }
        }
        seen.insert(key);
        out.push(route);
    };

    if let Some(ref cp) = custom_proxy {
        if let Some(u) = normalize_proxy_url(cp) {
            push_unique(ProxyRoute::proxy(u, "自定义代理"), false);
        }
    }

    if let Some(rem) = remembered {
        push_unique(rem, verify_loopback);
    }

    if let Some(os) = os_proxy {
        if let Some(u) = normalize_proxy_url(&os) {
            push_unique(ProxyRoute::proxy(u, "系统代理"), verify_loopback);
        }
    }

    if let Some(ev) = env_proxy {
        if let Some(u) = normalize_proxy_url(&ev) {
            push_unique(ProxyRoute::proxy(u, "环境代理"), verify_loopback);
        }
    }

    for r in scanned_local {
        push_unique(r, false);
    }

    push_unique(ProxyRoute::direct(), false);
    out
}

pub fn resolve_proxy_candidates_for_url(include_local_scan: bool, target_url: &str) -> Vec<ProxyRoute> {
    let custom = configured_custom_proxy();
    let custom_key = custom.as_deref().unwrap_or("");
    let remembered = recall_good_route(custom_key, target_url);
    let env_p = read_env_proxy();
    let os_p = read_os_system_proxy();
    let scanned = if include_local_scan {
        probe_local_proxy_ports(false)
    } else {
        Vec::new()
    };
    build_proxy_candidates_from(custom, env_p, os_p, remembered, scanned, true)
}

pub fn resolve_proxy_candidates(include_local_scan: bool) -> Vec<ProxyRoute> {
    resolve_proxy_candidates_for_url(include_local_scan, "")
}

/// Returns the best verified live proxy route (non-Direct) to pass into `agy` CLI subprocesses.
pub fn resolve_live_proxy_for_cli() -> Option<ProxyRoute> {
    let fast = resolve_proxy_candidates(false);
    if let Some(r) = fast.into_iter().find(|r| r.url.is_some()) {
        return Some(r);
    }
    probe_local_proxy_ports(false)
        .into_iter()
        .find(|r| r.url.is_some())
}

pub fn apply_proxy_env_to_cmd(cmd: &mut Command, route: Option<&ProxyRoute>) {
    match route {
        Some(r) => match r.url {
            Some(ref u) => {
                cmd.env("HTTPS_PROXY", u)
                    .env("https_proxy", u)
                    .env("HTTP_PROXY", u)
                    .env("http_proxy", u)
                    .env("ALL_PROXY", u)
                    .env("all_proxy", u)
                    .env("NO_PROXY", "localhost,127.0.0.1,::1")
                    .env("no_proxy", "localhost,127.0.0.1,::1");
            }
            None => {
                cmd.env_remove("HTTPS_PROXY")
                    .env_remove("https_proxy")
                    .env_remove("HTTP_PROXY")
                    .env_remove("http_proxy")
                    .env_remove("ALL_PROXY")
                    .env_remove("all_proxy");
            }
        },
        None => {}
    }
}

pub fn build_agent_for_route(route: &ProxyRoute, timeout: Duration) -> Result<ureq::Agent, String> {
    let mut builder = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs_f64((timeout.as_secs_f64() * 0.6).clamp(3.0, 12.0)))
        .timeout(timeout);
    if let Some(ref proxy_str) = route.url {
        let proxy = ureq::Proxy::new(proxy_str)
            .map_err(|e| format!("代理配置无效 ({proxy_str}): {e}"))?;
        builder = builder.proxy(proxy);
    }
    Ok(builder.build())
}

fn should_failover_ureq_error(err: &ureq::Error) -> bool {
    match err {
        ureq::Error::Transport(_) => true,
        ureq::Error::Status(code, _) => matches!(*code, 407 | 502 | 503 | 504),
    }
}

/// Fetches a URL text with automatic GFW / proxy failover:
/// tries configured/system/env proxy -> direct -> auto-probed local Clash/v2ray ports.
/// Returns `(body_text, working_route_label)`.
pub fn fetch_text_smart_etag(
    url: &str,
    timeout: Duration,
    user_agent: &str,
    etag: Option<&str>,
) -> Result<(Option<String>, Option<String>, String), String> {
    let custom = configured_custom_proxy();
    let custom_key = custom.as_deref().unwrap_or("").to_string();
    let mut candidates = resolve_proxy_candidates_for_url(false, url);
    let mut tried: HashSet<String> = HashSet::new();
    let mut errors: Vec<String> = Vec::new();
    let mut scanned = false;

    loop {
        let mut made_progress = false;
        for route in &candidates {
            let key = route
                .url
                .as_deref()
                .unwrap_or("__direct__")
                .to_ascii_lowercase();
            if !tried.insert(key) {
                continue;
            }
            made_progress = true;
            let agent = match build_agent_for_route(route, timeout) {
                Ok(a) => a,
                Err(e) => {
                    errors.push(format!("[{}] {e}", route.label()));
                    continue;
                }
            };
            let mut req = agent.get(url).set("User-Agent", user_agent);
            if let Some(et) = etag.map(str::trim).filter(|s| !s.is_empty()) {
                req = req.set("If-None-Match", et);
            }
            match req.call() {
                Ok(resp) => {
                    if resp.status() == 304 {
                        remember_good_route(&custom_key, url, route);
                        return Ok((None, etag.map(String::from), route.label()));
                    }
                    let new_etag = resp.header("etag").map(String::from);
                    match resp.into_string() {
                        Ok(body) => {
                            remember_good_route(&custom_key, url, route);
                            return Ok((Some(body), new_etag, route.label()));
                        }
                        Err(e) => errors.push(format!("[{}] read: {e}", route.label())),
                    }
                }
                Err(ureq::Error::Status(304, _)) => {
                    remember_good_route(&custom_key, url, route);
                    return Ok((None, etag.map(String::from), route.label()));
                }
                Err(e) => {
                    let failover = should_failover_ureq_error(&e);
                    errors.push(format!("[{}] {e}", route.label()));
                    if !failover {
                        return Err(format!("GET {url} ({}): {e}", route.label()));
                    }
                }
            }
        }
        if scanned || !made_progress {
            break;
        }
        scanned = true;
        let extra = probe_local_proxy_ports(false);
        if extra.is_empty() {
            break;
        }
        candidates.extend(extra);
    }

    Err(format!(
        "所有网络通道均无法访问 {url}（已尝试 {} 路：{}）",
        errors.len(),
        errors.into_iter().take(3).collect::<Vec<_>>().join(" | ")
    ))
}

pub fn fetch_text_smart(
    url: &str,
    timeout: Duration,
    user_agent: &str,
) -> Result<(String, String), String> {
    let custom = configured_custom_proxy();
    let custom_key = custom.as_deref().unwrap_or("").to_string();
    let mut candidates = resolve_proxy_candidates_for_url(false, url);
    let mut tried: HashSet<String> = HashSet::new();
    let mut errors: Vec<String> = Vec::new();
    let mut scanned = false;

    loop {
        let mut made_progress = false;
        for route in &candidates {
            let key = route
                .url
                .as_deref()
                .unwrap_or("__direct__")
                .to_ascii_lowercase();
            if !tried.insert(key) {
                continue;
            }
            made_progress = true;
            let agent = match build_agent_for_route(route, timeout) {
                Ok(a) => a,
                Err(e) => {
                    errors.push(format!("[{}] {e}", route.label()));
                    continue;
                }
            };
            match agent.get(url).set("User-Agent", user_agent).call() {
                Ok(resp) => match resp.into_string() {
                    Ok(body) => {
                        remember_good_route(&custom_key, url, route);
                        return Ok((body, route.label()));
                    }
                    Err(e) => {
                        errors.push(format!("[{}] read: {e}", route.label()));
                    }
                },
                Err(e) => {
                    let failover = should_failover_ureq_error(&e);
                    errors.push(format!("[{}] {e}", route.label()));
                    if !failover {
                        return Err(format!("GET {url} ({}): {e}", route.label()));
                    }
                }
            }
        }
        if scanned || !made_progress {
            break;
        }
        scanned = true;
        let extra = probe_local_proxy_ports(false);
        if extra.is_empty() {
            break;
        }
        candidates.extend(extra);
    }

    Err(format!(
        "所有网络通道均无法访问 {url}（已尝试 {} 路：{}）",
        errors.len(),
        errors
            .into_iter()
            .take(3)
            .collect::<Vec<_>>()
            .join(" | ")
    ))
}

/// Downloads a URL to a local file with automatic GFW / proxy failover.
/// Returns `working_route_label` on success.
pub fn download_file_smart(
    url: &str,
    dest: &Path,
    timeout: Duration,
    user_agent: &str,
) -> Result<String, String> {
    let custom = configured_custom_proxy();
    let custom_key = custom.as_deref().unwrap_or("").to_string();
    let mut candidates = resolve_proxy_candidates_for_url(false, url);
    let mut tried: HashSet<String> = HashSet::new();
    let mut errors: Vec<String> = Vec::new();
    let mut scanned = false;

    loop {
        let mut made_progress = false;
        for route in &candidates {
            let key = route
                .url
                .as_deref()
                .unwrap_or("__direct__")
                .to_ascii_lowercase();
            if !tried.insert(key) {
                continue;
            }
            made_progress = true;
            let agent = match build_agent_for_route(route, timeout) {
                Ok(a) => a,
                Err(e) => {
                    errors.push(format!("[{}] {e}", route.label()));
                    continue;
                }
            };
            match agent.get(url).set("User-Agent", user_agent).call() {
                Ok(resp) => {
                    let mut reader = resp.into_reader();
                    let mut out = fs::File::create(dest)
                        .map_err(|e| format!("创建下载临时文件失败: {e}"))?;
                    match io::copy(&mut reader, &mut out) {
                        Ok(_) => {
                            remember_good_route(&custom_key, url, route);
                            return Ok(route.label());
                        }
                        Err(e) => {
                            let _ = fs::remove_file(dest);
                            errors.push(format!("[{}] stream: {e}", route.label()));
                        }
                    }
                }
                Err(e) => {
                    let failover = should_failover_ureq_error(&e);
                    errors.push(format!("[{}] {e}", route.label()));
                    if !failover {
                        return Err(format!("下载失败 ({}): {e}", route.label()));
                    }
                }
            }
        }
        if scanned || !made_progress {
            break;
        }
        scanned = true;
        let extra = probe_local_proxy_ports(false);
        if extra.is_empty() {
            break;
        }
        candidates.extend(extra);
    }

    Err(format!(
        "所有网络通道均无法下载 {url}（已尝试 {} 路：{}）",
        errors.len(),
        errors
            .into_iter()
            .take(3)
            .collect::<Vec<_>>()
            .join(" | ")
    ))
}

/// Tests connectivity and round-trip latency for the configured or supplied proxy URL.
pub fn probe_proxy_connectivity(proxy_override: Option<&str>) -> serde_json::Value {
    let target = "https://raw.githubusercontent.com/LEFTX1/antigravity-quota-matrix/main/plugin.json";
    let ua = concat!("antigravity-quota-matrix/", env!("CARGO_PKG_VERSION"));
    let t0 = Instant::now();
    let pac_url = read_os_pac_url();
    let route = match proxy_override.map(str::trim) {
        Some(raw) if !raw.is_empty() => match normalize_proxy_url(raw) {
            Some(u) => ProxyRoute::proxy(u, "测试代理"),
            None => {
                return serde_json::json!({
                    "ok": false,
                    "error": "代理格式无效（示例：127.0.0.1:7897 或 socks5://127.0.0.1:10808）",
                    "pac_url": pac_url
                });
            }
        },
        _ => {
            let candidates = resolve_proxy_candidates_for_url(true, target);
            match candidates.into_iter().next() {
                Some(r) => r,
                None => ProxyRoute::direct(),
            }
        }
    };
    let agent = match build_agent_for_route(&route, Duration::from_secs(6)) {
        Ok(a) => a,
        Err(e) => {
            return serde_json::json!({
                "ok": false,
                "route": route.label(),
                "error": e,
                "pac_url": pac_url
            });
        }
    };
    match agent.get(target).set("User-Agent", ua).call() {
        Ok(resp) => {
            let status = resp.status();
            serde_json::json!({
                "ok": (200..400).contains(&status),
                "status": status,
                "route": route.label(),
                "latency_ms": t0.elapsed().as_millis() as u64,
                "pac_url": pac_url,
                "error": ""
            })
        }
        Err(e) => serde_json::json!({
            "ok": false,
            "route": route.label(),
            "latency_ms": t0.elapsed().as_millis() as u64,
            "pac_url": pac_url,
            "error": e.to_string()
        }),
    }
}

/// Returns a concise summary of the currently preferred network route (without issuing HTTP traffic).
pub fn current_route_summary() -> String {
    if let Ok(g) = route_summary_cache().lock() {
        if let Some((at, ref summary)) = *g {
            if at.elapsed() < Duration::from_secs(ROUTE_SUMMARY_TTL_SEC) {
                return summary.clone();
            }
        }
    }
    let summary = if let Some(u) = configured_custom_proxy() {
        ProxyRoute::proxy(u, "自定义代理").label()
    } else if let Some(r) = recall_good_route("", "") {
        r.label()
    } else if let Some(r) = resolve_proxy_candidates(false).into_iter().next() {
        r.label()
    } else if read_os_pac_url().is_some() {
        "系统 PAC（建议填写本地端口）".to_string()
    } else {
        "直连".to_string()
    };
    if let Ok(mut g) = route_summary_cache().lock() {
        *g = Some((Instant::now(), summary.clone()));
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_redact_proxy_url() {
        let r = ProxyRoute::proxy("http://alice:secret123@127.0.0.1:7897".into(), "自定义代理");
        assert!(!r.label().contains("secret123"));
        assert!(!r.label().contains("alice"));
        assert!(r.label().contains("127.0.0.1:7897"));
        assert_eq!(
            redact_proxy_url("socks5://bob:pw@127.0.0.1:10808"),
            "socks5://***@127.0.0.1:10808"
        );
    }

    #[test]
    fn test_normalize_and_win_proxy_parsing() {
        assert_eq!(
            normalize_proxy_url("127.0.0.1:7897").as_deref(),
            Some("http://127.0.0.1:7897")
        );
        assert_eq!(
            normalize_proxy_url("socks5://127.0.0.1:10808/").as_deref(),
            Some("socks5://127.0.0.1:10808")
        );
        assert!(normalize_proxy_url("ftp://127.0.0.1:21").is_none());
        assert!(normalize_proxy_url("http://bad host:7890").is_none());

        assert_eq!(
            parse_win_proxy_server("http=127.0.0.1:7890;https=127.0.0.1:7897").as_deref(),
            Some("http://127.0.0.1:7897")
        );
        assert_eq!(
            parse_win_proxy_server("socks=127.0.0.1:10808").as_deref(),
            Some("socks5://127.0.0.1:10808")
        );
        assert_eq!(
            parse_win_proxy_server("127.0.0.1:7897").as_deref(),
            Some("http://127.0.0.1:7897")
        );
    }

    #[test]
    fn test_macos_scutil_and_candidate_ordering() {
        let sample = "HTTPEnable : 1\nHTTPProxy : 127.0.0.1\nHTTPPort : 7890\nHTTPSEnable : 1\nHTTPSProxy : 127.0.0.1\nHTTPSPort : 7897\n";
        assert_eq!(
            parse_macos_scutil_proxy(sample).as_deref(),
            Some("http://127.0.0.1:7897")
        );

        let cands = build_proxy_candidates_from(
            Some("127.0.0.1:9999".into()),
            Some("http://127.0.0.1:7890".into()),
            Some("http://127.0.0.1:7897".into()),
            None,
            vec![ProxyRoute::proxy(
                "http://127.0.0.1:7897".into(),
                "自动探测 Clash Verge",
            )],
            false,
        );
        let urls: Vec<Option<&str>> = cands.iter().map(|r| r.url.as_deref()).collect();
        assert_eq!(
            urls,
            vec![
                Some("http://127.0.0.1:9999"),
                Some("http://127.0.0.1:7897"),
                Some("http://127.0.0.1:7890"),
                None,
            ]
        );
    }
}
