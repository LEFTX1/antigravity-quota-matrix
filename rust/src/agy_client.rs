use crate::analytics::build_third_party_pool;
use crate::constants::{
    is_gemini_label, normalize_label, LOGIN_SENTINEL_CACHE_SEC, WEEKLY_LIMIT_FRACTION,
};
use crate::proxy::{
    apply_proxy_env_to_cmd, probe_local_proxy_ports, resolve_live_proxy_for_cli, ProxyRoute,
};
use crate::storage::{load_state, now_epoch, try_agy_fetch_lock, wait_agy_fetch_lock};
use chrono::DateTime;
use regex::Regex;
use serde_json::{json, Value};
use std::env;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const AGY_PROBE_ENV: &str = "QUOTA_MATRIX_AGY_PROBE";
pub const AGY_BIN_ENV: &str = "QUOTA_MATRIX_AGY_BIN";
pub const EMAIL_LOOKUP_TIMEOUT_ERR: &str = "已登录但账号邮箱拉取超时，稍后重试";

#[derive(Debug, Clone)]
pub enum AgyError {
    NotInstalled(String),
    LoggedOut(String),
    Suspended(String),
    Busy(String),
    Cli(String),
}

impl std::fmt::Display for AgyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AgyError::NotInstalled(m)
            | AgyError::LoggedOut(m)
            | AgyError::Suspended(m)
            | AgyError::Busy(m)
            | AgyError::Cli(m) => write!(f, "{m}"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct LoginInfo {
    pub email: String,
    pub auth_method: String,
}

#[derive(Debug, Clone)]
struct CmdOutput {
    exit_code: Option<i32>,
    timed_out: bool,
    stdout: String,
    stderr: String,
}

pub fn is_inside_agy_probe() -> bool {
    env::var(AGY_PROBE_ENV)
        .ok()
        .map(|v| {
            let t = v.trim();
            !t.is_empty() && t != "0" && !t.eq_ignore_ascii_case("false")
        })
        .unwrap_or(false)
}

fn fetch_mutex() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn login_sentinel_mutex() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

/// Reads only file metadata (mtime) of Antigravity Desktop's unified-session marker so
/// active polling, login-cache invalidation, and email-less fallback immediately detect desktop
/// sign-in/account switches without reading any secrets.
pub fn unified_session_mtime_epoch() -> f64 {
    let home = env::var_os("USERPROFILE")
        .or_else(|| env::var_os("HOME"))
        .map(PathBuf::from);
    let Some(h) = home else {
        return 0.0;
    };
    let marker = h.join(".gemini").join("antigravity-unified-session");
    fs::metadata(marker)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

#[derive(Debug, Clone)]
struct CachedLogin {
    at: Instant,
    session_mtime: f64,
    info: LoginInfo,
}

fn login_sentinel_cache() -> &'static Mutex<Option<CachedLogin>> {
    static CACHE: OnceLock<Mutex<Option<CachedLogin>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn remember_login_cache_with_mtime(info: &LoginInfo, session_mtime: f64) {
    if info.email.trim().is_empty() {
        clear_login_cache();
        return;
    }
    if let Ok(mut g) = login_sentinel_cache().lock() {
        *g = Some(CachedLogin {
            at: Instant::now(),
            session_mtime,
            info: info.clone(),
        });
    }
}

fn get_fresh_cached_login(cur_session_mtime: f64) -> Option<LoginInfo> {
    let g = login_sentinel_cache().lock().ok()?;
    let entry = g.as_ref()?;
    if entry.info.email.trim().is_empty() {
        return None;
    }
    if entry.at.elapsed().as_secs_f64() >= LOGIN_SENTINEL_CACHE_SEC {
        return None;
    }
    if (entry.session_mtime - cur_session_mtime).abs() > 0.5 {
        return None;
    }
    Some(entry.info.clone())
}

pub fn clear_login_cache() {
    if let Ok(mut g) = login_sentinel_cache().lock() {
        *g = None;
    }
}

fn agy_version_cache() -> &'static Mutex<Option<(PathBuf, u64, SystemTime, String)>> {
    static CACHE: OnceLock<Mutex<Option<(PathBuf, u64, SystemTime, String)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

const AGY_BIN_CACHE_TTL_SEC: u64 = 30;

fn agy_bin_cache() -> &'static Mutex<Option<(Instant, Option<PathBuf>)>> {
    static CACHE: OnceLock<Mutex<Option<(Instant, Option<PathBuf>)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

pub fn invalidate_agy_version_cache() {
    if let Ok(mut g) = agy_version_cache().lock() {
        *g = None;
    }
    if let Ok(mut g) = agy_bin_cache().lock() {
        *g = None;
    }
}

pub fn default_agy_install_path() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(local) = env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local).join("agy").join("bin").join("agy.exe");
        }
        home_dir()
            .join("AppData")
            .join("Local")
            .join("agy")
            .join("bin")
            .join("agy.exe")
    }
    #[cfg(not(windows))]
    {
        home_dir().join(".local").join("bin").join("agy")
    }
}

pub fn parse_agy_version_output(raw: &str) -> Option<String> {
    static VER_RE: OnceLock<Regex> = OnceLock::new();
    let re = VER_RE.get_or_init(|| Regex::new(r"\b(\d+\.\d+\.\d+(?:-[A-Za-z0-9.\-]+)?)\b").unwrap());
    re.captures(raw)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
}

pub fn detect_local_agy_version() -> (Option<PathBuf>, String) {
    let Some(bin) = find_agy_binary() else {
        return (None, String::new());
    };
    if let Ok(meta) = fs::metadata(&bin) {
        let sz = meta.len();
        if let Ok(mt) = meta.modified() {
            if let Ok(g) = agy_version_cache().lock() {
                if let Some((ref p, csz, cmt, ref ver)) = *g {
                    if *p == bin && csz == sz && cmt == mt && !ver.is_empty() {
                        return (Some(bin), ver.clone());
                    }
                }
            }
            if let Ok(out) = run_agy_cmd_with_proxy(&bin, &["--version"], Duration::from_secs(4), None) {
                let combined = format!("{}\n{}", out.stdout, out.stderr);
                if let Some(ver) = parse_agy_version_output(&combined) {
                    if let Ok(mut g) = agy_version_cache().lock() {
                        *g = Some((bin.clone(), sz, mt, ver.clone()));
                    }
                    return (Some(bin), ver);
                }
            }
        }
    }
    (Some(bin), String::new())
}

pub fn fetch_agy_changelog_text(timeout_sec: f64) -> Option<String> {
    let bin = find_agy_binary()?;
    let timeout = Duration::from_secs_f64(timeout_sec.clamp(2.5, 10.0));
    let out = run_agy_cmd_resilient(&bin, &["changelog"], timeout).ok()?;
    if out.timed_out || out.stdout.trim().is_empty() {
        return None;
    }
    Some(out.stdout)
}

pub fn run_native_agy_update(timeout_sec: f64) -> Result<(String, String), String> {
    let Some(bin) = find_agy_binary() else {
        return Err("未找到本机 agy CLI 可执行文件".into());
    };
    let timeout = Duration::from_secs_f64(timeout_sec.clamp(30.0, 240.0));
    let route = resolve_live_proxy_for_cli().unwrap_or_else(ProxyRoute::direct);
    let out = run_agy_cmd_with_proxy(&bin, &["update"], timeout, Some(&route))
        .map_err(|e| e.to_string())?;
    let combined = format!("{}\n{}", out.stdout, out.stderr);
    if !out.timed_out && out.exit_code == Some(0) {
        invalidate_agy_version_cache();
        return Ok((combined.trim().to_string(), route.label()));
    }
    if out.timed_out || is_network_error_text(&combined) {
        let alt = if route.url.is_some() {
            ProxyRoute::direct()
        } else {
            probe_local_proxy_ports(false)
                .into_iter()
                .next()
                .unwrap_or_else(ProxyRoute::direct)
        };
        if alt.url != route.url {
            if let Ok(out2) = run_agy_cmd_with_proxy(&bin, &["update"], timeout, Some(&alt)) {
                let c2 = format!("{}\n{}", out2.stdout, out2.stderr);
                if !out2.timed_out && out2.exit_code == Some(0) {
                    invalidate_agy_version_cache();
                    return Ok((c2.trim().to_string(), alt.label()));
                }
            }
        }
    }
    Err(if out.timed_out {
        format!("`agy update` 执行超时（通道：{}）", route.label())
    } else {
        format!(
            "`agy update` 退出码 {:?}（通道：{}）：{}",
            out.exit_code,
            route.label(),
            combined.trim().chars().take(240).collect::<String>()
        )
    })
}

pub fn run_agy_install_setup(bin: &Path) -> bool {
    run_agy_cmd_with_proxy(bin, &["install"], Duration::from_secs(15), None)
        .map(|o| !o.timed_out && o.exit_code == Some(0))
        .unwrap_or(false)
}

pub fn check_agy_login_status(timeout_sec: f64, bypass_cache: bool) -> Result<LoginInfo, AgyError> {
    if is_inside_agy_probe() {
        return Err(AgyError::Busy("nested agy probe skipped".into()));
    }
    if !bypass_cache {
        let cur_mt = unified_session_mtime_epoch();
        if let Some(info) = get_fresh_cached_login(cur_mt) {
            return Ok(info);
        }
    }
    let Some(bin) = find_agy_binary() else {
        return Err(AgyError::NotInstalled(
            "未检测到官方 agy CLI：请运行 `irm https://antigravity.google/cli/install.ps1 | iex` (Windows) 或 `curl -fsSL https://antigravity.google/cli/install.sh | bash` (macOS/Linux)".into(),
        ));
    };
    let _guard = match login_sentinel_mutex().try_lock() {
        Ok(g) => g,
        Err(_) => return Err(AgyError::Busy("已有 agy login 状态检测进行中".into())),
    };
    if !bypass_cache {
        let cur_mt = unified_session_mtime_epoch();
        if let Some(info) = get_fresh_cached_login(cur_mt) {
            return Ok(info);
        }
    }
    let mt_before = unified_session_mtime_epoch();
    let timeout = Duration::from_secs_f64(timeout_sec.clamp(3.0, 10.0));
    let out = run_agy_cmd(&bin, &["login", "--status"], timeout)?;
    if out.timed_out {
        return Err(AgyError::Cli("`agy login --status` 执行超时".into()));
    }
    let mt_after = unified_session_mtime_epoch();
    match parse_login_status(&out.stdout, &out.stderr, out.exit_code == Some(0)) {
        Ok(info) => {
            if (mt_after - mt_before).abs() <= 0.5 {
                remember_login_cache_with_mtime(&info, mt_after);
            } else {
                clear_login_cache();
            }
            Ok(info)
        }
        Err(e) => {
            clear_login_cache();
            Err(e)
        }
    }
}

fn home_dir() -> PathBuf {
    env::var_os("USERPROFILE")
        .or_else(|| env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn find_agy_binary() -> Option<PathBuf> {
    if let Ok(override_bin) = env::var(AGY_BIN_ENV) {
        let trimmed = override_bin.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_file() {
                return Some(p);
            }
        }
    }

    if let Ok(g) = agy_bin_cache().lock() {
        if let Some((at, ref cached)) = *g {
            if at.elapsed() < Duration::from_secs(AGY_BIN_CACHE_TTL_SEC) {
                return cached.clone();
            }
        }
    }

    let bin_name = if cfg!(windows) { "agy.exe" } else { "agy" };

    let mut found: Option<PathBuf> = None;
    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            let cand = dir.join(bin_name);
            if cand.is_file() {
                found = Some(cand);
                break;
            }
            #[cfg(windows)]
            {
                let cmd_cand = dir.join("agy.cmd");
                if cmd_cand.is_file() {
                    found = Some(cmd_cand);
                    break;
                }
            }
        }
    }

    if found.is_none() {
        let mut fallbacks = Vec::new();
        #[cfg(windows)]
        {
            if let Some(local) = env::var_os("LOCALAPPDATA") {
                fallbacks.push(PathBuf::from(local).join("agy").join("bin").join("agy.exe"));
            }
            let home = home_dir();
            fallbacks.push(home.join(".local").join("bin").join("agy.exe"));
            fallbacks.push(home.join(".agy").join("bin").join("agy.exe"));
        }
        #[cfg(not(windows))]
        {
            let home = home_dir();
            fallbacks.push(home.join(".local").join("bin").join("agy"));
            fallbacks.push(home.join(".agy").join("bin").join("agy"));
            fallbacks.push(PathBuf::from("/usr/local/bin/agy"));
            fallbacks.push(PathBuf::from("/opt/homebrew/bin/agy"));
        }
        found = fallbacks.into_iter().find(|p| p.is_file());
    }

    if let Ok(mut g) = agy_bin_cache().lock() {
        *g = Some((Instant::now(), found.clone()));
    }
    found
}

/// Detects duplicate `agy` binaries across `PATH` and standard install folders that can cause
/// an upgraded CLI to be shadowed by an older binary.
pub fn detect_agy_path_conflicts() -> Vec<String> {
    let bin_name = if cfg!(windows) { "agy.exe" } else { "agy" };
    let mut found: Vec<PathBuf> = Vec::new();
    let mut push_unique = |p: PathBuf| {
        if !p.is_file() {
            return;
        }
        let canon = fs::canonicalize(&p).unwrap_or(p);
        if !found.iter().any(|existing| {
            existing
                .to_string_lossy()
                .eq_ignore_ascii_case(&canon.to_string_lossy())
        }) {
            found.push(canon);
        }
    };
    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            push_unique(dir.join(bin_name));
            #[cfg(windows)]
            push_unique(dir.join("agy.cmd"));
        }
    }
    #[cfg(windows)]
    {
        if let Some(local) = env::var_os("LOCALAPPDATA") {
            push_unique(PathBuf::from(local).join("agy").join("bin").join("agy.exe"));
        }
        let home = home_dir();
        push_unique(home.join(".local").join("bin").join("agy.exe"));
        push_unique(home.join(".agy").join("bin").join("agy.exe"));
    }
    #[cfg(not(windows))]
    {
        let home = home_dir();
        push_unique(home.join(".local").join("bin").join("agy"));
        push_unique(home.join(".agy").join("bin").join("agy"));
        push_unique(PathBuf::from("/usr/local/bin/agy"));
        push_unique(PathBuf::from("/opt/homebrew/bin/agy"));
    }
    if found.len() <= 1 {
        Vec::new()
    } else {
        found.into_iter().map(|p| p.display().to_string()).collect()
    }
}

#[cfg(windows)]
mod win_job {
    use std::mem::size_of;
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;
    use std::ptr;

    pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: u32 = 9;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;

    #[repr(C)]
    #[derive(Default)]
    struct JobObjectBasicLimitInformation {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct IoCounters {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[repr(C)]
    #[derive(Default)]
    pub struct JobObjectExtendedLimitInformation {
        basic_limit_information: JobObjectBasicLimitInformation,
        io_info: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(lp_job_attributes: *const u8, lp_name: *const u16) -> isize;
        fn SetInformationJobObject(
            h_job: isize,
            job_object_information_class: u32,
            lp_job_object_information: *const JobObjectExtendedLimitInformation,
            cb_job_object_information_length: u32,
        ) -> i32;
        fn AssignProcessToJobObject(h_job: isize, h_process: isize) -> i32;
        fn CloseHandle(h_object: isize) -> i32;
    }

    pub struct JobGuard {
        handle: isize,
    }

    impl JobGuard {
        pub fn create() -> Option<Self> {
            unsafe {
                let handle = CreateJobObjectW(ptr::null(), ptr::null());
                if handle == 0 {
                    return None;
                }
                let mut info = JobObjectExtendedLimitInformation::default();
                info.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let ok = SetInformationJobObject(
                    handle,
                    JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                    &info,
                    size_of::<JobObjectExtendedLimitInformation>() as u32,
                );
                if ok == 0 {
                    CloseHandle(handle);
                    return None;
                }
                Some(Self { handle })
            }
        }

        pub fn assign(&self, child: &Child) {
            unsafe {
                let _ = AssignProcessToJobObject(self.handle, child.as_raw_handle() as isize);
            }
        }
    }

    impl Drop for JobGuard {
        fn drop(&mut self) {
            if self.handle != 0 {
                unsafe {
                    CloseHandle(self.handle);
                }
            }
        }
    }
}

fn is_network_error_text(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    low.contains("eof")
        || low.contains("timeout")
        || low.contains("timed out")
        || low.contains("connection reset")
        || low.contains("connection refused")
        || low.contains("proxyconnect")
        || low.contains("no such host")
        || low.contains("dial tcp")
        || low.contains("bad gateway")
        || low.contains("service unavailable")
        || low.contains("tls handshake")
        || low.contains("wsarecv")
        || low.contains("wsasend")
        || low.contains("network is unreachable")
}

fn run_agy_cmd_with_proxy(
    bin: &Path,
    args: &[&str],
    timeout: Duration,
    proxy_route: Option<&ProxyRoute>,
) -> Result<CmdOutput, AgyError> {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .env(AGY_PROBE_ENV, "1")
        .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    apply_proxy_env_to_cmd(&mut cmd, proxy_route);

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(win_job::CREATE_NO_WINDOW);
    }

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        extern "C" {
            fn setpgid(pid: i32, pgid: i32) -> i32;
        }
        unsafe {
            cmd.pre_exec(|| {
                let _ = setpgid(0, 0);
                Ok(())
            });
        }
    }

    #[cfg(windows)]
    let _job = win_job::JobGuard::create();

    let mut child = cmd
        .spawn()
        .map_err(|e| AgyError::Cli(format!("启动 agy CLI 失败 ({}): {e}", bin.display())))?;

    #[cfg(windows)]
    if let Some(ref job) = _job {
        job.assign(&child);
    }

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();

    let out_handle = thread::spawn(move || {
        let mut buf = String::new();
        if let Some(mut r) = stdout_pipe {
            let _ = r.read_to_string(&mut buf);
        }
        buf
    });
    let err_handle = thread::spawn(move || {
        let mut buf = String::new();
        if let Some(mut r) = stderr_pipe {
            let _ = r.read_to_string(&mut buf);
        }
        buf
    });

    let start = Instant::now();
    let mut timed_out = false;
    let exit_code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code(),
            Ok(None) => {
                if start.elapsed() >= timeout {
                    timed_out = true;
                    #[cfg(unix)]
                    {
                        extern "C" {
                            fn kill(pid: i32, sig: i32) -> i32;
                        }
                        unsafe {
                            let _ = kill(-(child.id() as i32), 9);
                        }
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                thread::sleep(Duration::from_millis(25));
            }
            Err(_) => break None,
        }
    };

    // Drop JobGuard on exit/timeout so Windows atomically reaps any orphaned MCP subprocesses.
    #[cfg(windows)]
    drop(_job);

    let stdout = out_handle.join().unwrap_or_default();
    let stderr = err_handle.join().unwrap_or_default();

    Ok(CmdOutput {
        exit_code,
        timed_out,
        stdout,
        stderr,
    })
}

fn run_agy_cmd_resilient(
    bin: &Path,
    args: &[&str],
    timeout: Duration,
) -> Result<CmdOutput, AgyError> {
    let primary = resolve_live_proxy_for_cli();
    let out = run_agy_cmd_with_proxy(bin, args, timeout, primary.as_ref())?;
    let combined = format!("{}\n{}", out.stdout, out.stderr);
    let looks_net_err = out.timed_out
        || (out.exit_code != Some(0) && is_network_error_text(&combined));
    if !looks_net_err {
        return Ok(out);
    }
    let fallback = match primary {
        Some(ref p) if p.url.is_some() => Some(ProxyRoute::direct()),
        _ => probe_local_proxy_ports(false).into_iter().next(),
    };
    if let Some(ref fb) = fallback {
        if let Ok(out2) = run_agy_cmd_with_proxy(bin, args, timeout, Some(fb)) {
            if !out2.timed_out && out2.exit_code == Some(0) {
                return Ok(out2);
            }
        }
    }
    Ok(out)
}

fn run_agy_cmd(bin: &PathBuf, args: &[&str], timeout: Duration) -> Result<CmdOutput, AgyError> {
    run_agy_cmd_resilient(bin, args, timeout)
}

fn email_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}").unwrap())
}

fn http_403_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[^0-9a-z.])403(?:$|[^0-9a-z.]|\.(?:$|[^0-9]))").unwrap()
    })
}

pub fn is_suspension_text(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    low.contains("violation of terms of service")
        || low.contains("service has been disabled")
        || low.contains("account has been suspended")
        || low.contains("account is suspended")
        || low.contains("validation_required")
        || (http_403_re().is_match(&low)
            && (low.contains("forbidden")
                || low.contains("permission_denied")
                || low.contains("disabled")))
}

fn is_logged_out_text(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    // Avoid overly broad "sign in" substring matching (which can hit proxy auth pages).
    low.contains("not signed in")
        || low.contains("not logged in")
        || low.contains("logged out")
        || low.contains("authentication required")
        || low.contains("unauthenticated")
        || low.contains("no active session")
        || low.contains("please run `agy login`")
        || low.contains("please sign in")
        || low.contains("sign in required")
        || low.contains("sign in with google")
        || low.contains("run `agy login`")
}

fn extract_paren_auth_method(text: &str) -> String {
    if let (Some(l), Some(r)) = (text.find('('), text.find(')')) {
        if r > l + 1 {
            return text[l + 1..r].trim().to_string();
        }
    }
    String::new()
}

pub fn parse_login_status(stdout: &str, stderr: &str, exit_ok: bool) -> Result<LoginInfo, AgyError> {
    let combined = format!("{stdout}\n{stderr}");
    let trimmed = combined.trim();

    if is_suspension_text(trimmed) {
        return Err(AgyError::Suspended(format!(
            "账号受限或已被停用（已自动暂停刷新）：{trimmed}"
        )));
    }

    let low = trimmed.to_ascii_lowercase();
    if low.contains("unknown command")
        || low.contains("flag provided but not defined")
        || low.contains("unknown flag")
    {
        return Err(AgyError::Cli(
            "当前 agy CLI 版本不支持 `agy login --status`，请运行 `agy update` 升级至 v1.5.28+".into(),
        ));
    }

    if !exit_ok || is_logged_out_text(trimmed) {
        return Err(AgyError::LoggedOut(
            "当前未登录 Antigravity 账号（请在 Antigravity 登录或运行 `agy login`）".into(),
        ));
    }

    // agy v1.6.5+: silent sign-in keeps valid OAuth credentials even if follow-up email lookup
    // timed out (or WIF/ADC sessions without an email). Exit code 0 with no logged-out/suspended
    // error indicates a signed-in session without an email rather than a LoggedOut/hard CLI error.
    let Some(m) = email_re().find(trimmed) else {
        return Ok(LoginInfo {
            email: String::new(),
            auth_method: extract_paren_auth_method(trimmed),
        });
    };
    let email = m.as_str().trim().to_string();

    let auth_method = trimmed
        .get(m.end()..)
        .map(extract_paren_auth_method)
        .unwrap_or_default();

    Ok(LoginInfo { email, auth_method })
}

pub fn extract_json_payload(stdout: &str) -> Result<Value, AgyError> {
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return Err(AgyError::Cli("`agy usage --json` 返回空输出".into()));
    }
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        if v.is_object() {
            return Ok(v);
        }
    }
    for line in trimmed.lines().rev() {
        let lt = line.trim();
        if lt.starts_with('{') && lt.ends_with('}') {
            if let Ok(v) = serde_json::from_str::<Value>(lt) {
                if v.is_object() {
                    return Ok(v);
                }
            }
        }
    }
    if let (Some(s), Some(e)) = (trimmed.find('{'), trimmed.rfind('}')) {
        if e > s {
            if let Ok(v) = serde_json::from_str::<Value>(&trimmed[s..=e]) {
                if v.is_object() {
                    return Ok(v);
                }
            }
        }
    }
    Err(AgyError::Cli(format!(
        "`agy usage --json` 输出非合法 JSON：{}",
        trimmed.chars().take(240).collect::<String>()
    )))
}

pub fn iso_to_epoch(raw: Option<&str>) -> f64 {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return 0.0;
    };
    let ep = DateTime::parse_from_rfc3339(s)
        .map(|dt| dt.timestamp() as f64 + (dt.timestamp_subsec_nanos() as f64) / 1e9)
        .unwrap_or(0.0);
    // Guard against agy CLI #2140: 100% full buckets may emit Unix epoch 0 (1970-01-01).
    if ep <= 86_400.0 {
        0.0
    } else {
        ep
    }
}

fn extract_usage_groups<'a>(payload: &'a Value) -> Vec<&'a Value> {
    let data = payload
        .get("command")
        .and_then(|c| c.get("data"))
        .or_else(|| payload.get("data"))
        .unwrap_or(payload);
    data.get("groups")
        .or_else(|| data.get("windows"))
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().collect())
        .unwrap_or_default()
}

fn group_name_lower(g: &Value) -> String {
    g.get("name")
        .or_else(|| g.get("displayName"))
        .or_else(|| g.get("groupId"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn find_gemini_group<'a>(groups: &[&'a Value]) -> Option<&'a Value> {
    if groups.is_empty() {
        return None;
    }
    for g in groups {
        let name = group_name_lower(g);
        if name.contains("gemini") || name.contains("orchestrator") {
            return Some(*g);
        }
    }
    groups.first().copied()
}

fn find_third_party_group<'a>(groups: &[&'a Value]) -> Option<&'a Value> {
    for g in groups {
        let name = group_name_lower(g);
        if name.contains("claude") || name.contains("gpt") || name.contains("3p") {
            return Some(*g);
        }
    }
    None
}

#[derive(Debug, Clone, Copy)]
struct ParsedBucket {
    window: &'static str,
    fraction: f64,
    raw_fraction: Option<f64>,
    reset: f64,
    disabled: bool,
}

fn parse_bucket_window(b: &Value, now: f64) -> ParsedBucket {
    let win_raw = b
        .get("window")
        .or_else(|| b.get("window_type"))
        .or_else(|| b.get("id"))
        .or_else(|| b.get("bucketId"))
        .or_else(|| b.get("name"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let disabled = b
        .get("disabled")
        .or_else(|| b.get("isDisabled"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let raw_fraction = b
        .get("remaining_fraction")
        .or_else(|| b.get("remainingFraction"))
        .and_then(|v| v.as_f64())
        .map(|f| f.clamp(0.0, 1.0));
    let frac = raw_fraction.unwrap_or(0.0);
    let reset = iso_to_epoch(
        b.get("reset_time")
            .or_else(|| b.get("resetTime"))
            .and_then(|v| v.as_str()),
    );
    let window = if win_raw.contains("week") || win_raw == "1w" || win_raw.contains("7d") {
        "weekly"
    } else if win_raw.contains("5h")
        || win_raw.contains("5-hour")
        || win_raw.contains("five hour")
        || win_raw.contains("hour")
    {
        "5h"
    } else if reset > now && reset - now > 24.0 * 3600.0 {
        "weekly"
    } else {
        "5h"
    };
    ParsedBucket {
        window,
        fraction: frac,
        raw_fraction,
        reset,
        disabled,
    }
}

fn extract_group_buckets(group: &Value, now: f64) -> (Option<ParsedBucket>, Option<ParsedBucket>) {
    let mut b5h: Option<ParsedBucket> = None;
    let mut bwk: Option<ParsedBucket> = None;
    if let Some(buckets) = group.get("buckets").and_then(|v| v.as_array()) {
        for b in buckets {
            let parsed = parse_bucket_window(b, now);
            if parsed.window == "weekly" {
                if bwk.is_none() || (bwk.unwrap().disabled && !parsed.disabled) {
                    bwk = Some(parsed);
                }
            } else if b5h.is_none() || (b5h.unwrap().disabled && !parsed.disabled) {
                b5h = Some(parsed);
            }
        }
    }
    (b5h, bwk)
}

fn extract_model_labels_from_group(group: &Value) -> Vec<String> {
    let mut labels = Vec::new();
    let desc = group
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if let Some((_, list_part)) = desc.split_once(':') {
        for raw in list_part.split([',', '、']) {
            let clean = raw.trim().trim_end_matches('.');
            if clean.is_empty() || !is_gemini_label(clean) {
                continue;
            }
            let norm = normalize_label(clean);
            if !norm.is_empty() && !labels.contains(&norm) {
                labels.push(norm);
            }
        }
    }
    labels
}

fn extract_embedded_account(payload: &Value) -> (String, String, String, String) {
    let data = payload
        .get("command")
        .and_then(|c| c.get("data"))
        .or_else(|| payload.get("data"))
        .unwrap_or(payload);
    let acct = data.get("account");
    let email = acct
        .and_then(|a| a.get("email"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let name = acct
        .and_then(|a| a.get("name"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let plan = acct
        .and_then(|a| a.get("tier").or_else(|| a.get("plan")))
        .or_else(|| data.get("tier"))
        .or_else(|| payload.get("tier"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let tier_id = acct
        .and_then(|a| a.get("tier_id"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    (email, name, plan, tier_id)
}

/// Returns `Some(current_email)` ONLY when it is safe to attribute an email-less
/// `agy usage --json` response to `st["current"]`:
/// - desktop unified-session mtime did not change during the fetch
/// - `st["status_state"]` is neither `"logged_out"` nor `"suspended"`
/// - `st["current"]` is non-empty
/// - desktop unified-session mtime has NOT changed since the last verified account observation
pub fn safe_fallback_email_for_state(
    st: &Value,
    session_mt_before: f64,
    session_mt_after: f64,
) -> Option<String> {
    if (session_mt_after - session_mt_before).abs() > 0.5 {
        return None;
    }
    let status = st
        .get("status_state")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if status == "logged_out" || status == "suspended" {
        return None;
    }
    let cur = st
        .get("current")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?;

    let saved_mt_opt = st.get("session_mtime").and_then(|v| v.as_f64());
    match saved_mt_opt {
        Some(saved_mt) if saved_mt > 0.0 => {
            if session_mt_after <= 0.0 || (session_mt_after - saved_mt).abs() > 0.5 {
                return None;
            }
        }
        Some(_) => {
            // Explicitly recorded as absent (0.0) on last verified poll: safe only if still absent.
            if session_mt_after > 0.0 {
                return None;
            }
        }
        None => {
            // Legacy state before `session_mtime` tracking: compare against verified timestamp
            // (`last_verified_poll` or `accounts[cur].last_seen`, NEVER `last_poll` which advances on error).
            let last_verified = st
                .get("last_verified_poll")
                .and_then(|v| v.as_f64())
                .filter(|&x| x > 0.0)
                .or_else(|| {
                    st.get("accounts")
                        .and_then(|a| a.get(cur))
                        .and_then(|u| u.get("last_seen"))
                        .and_then(|v| v.as_f64())
                        .filter(|&x| x > 0.0)
                })
                .unwrap_or(0.0);
            if session_mt_after > 0.0 {
                if last_verified <= 0.0 || session_mt_after > last_verified + 0.5 {
                    return None;
                }
            } else if last_verified <= 0.0 {
                return None;
            }
        }
    }
    Some(cur.to_string())
}

pub fn parse_agy_usage(
    payload: &Value,
    login: Option<&LoginInfo>,
    now: f64,
) -> Result<Value, AgyError> {
    parse_agy_usage_with_fallback(payload, login, None, now)
}

pub fn parse_agy_usage_with_fallback(
    payload: &Value,
    login: Option<&LoginInfo>,
    fallback_email: Option<&str>,
    now: f64,
) -> Result<Value, AgyError> {
    if let Some(status) = payload.get("status").and_then(|v| v.as_str()) {
        if !status.eq_ignore_ascii_case("SUCCESS") {
            let detail = payload
                .get("error")
                .and_then(|v| v.as_str())
                .or_else(|| payload.get("message").and_then(|v| v.as_str()))
                .or_else(|| payload.get("response").and_then(|v| v.as_str()))
                .unwrap_or(status)
                .trim();
            if is_suspension_text(detail) {
                return Err(AgyError::Suspended(format!(
                    "账号受限或已停用（已自动暂停刷新）：{detail}"
                )));
            }
            if is_logged_out_text(detail) {
                return Err(AgyError::LoggedOut(format!("当前未登录 Antigravity：{detail}")));
            }
            return Err(AgyError::Cli(format!("agy usage 返回异常状态 ({status})：{detail}")));
        }
    }

    let resp_text = payload
        .get("response")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if resp_text.to_ascii_lowercase().contains("gemini api key") {
        return Err(AgyError::Cli(
            "当前 agy 使用 Gemini API Key 登录，`agy usage` 仅支持 Google 账号登录".into(),
        ));
    }

    let groups = extract_usage_groups(payload);
    let gemini_group = find_gemini_group(&groups)
        .ok_or_else(|| AgyError::Cli("`agy usage --json` 未返回任何配额分组".into()))?;
    let (b5h, bwk) = extract_group_buckets(gemini_group, now);
    let en_5h = b5h.filter(|b| !b.disabled);
    let en_wk = bwk.filter(|b| !b.disabled);
    if en_5h.is_none() && en_wk.is_none() {
        return Err(AgyError::Cli("`agy usage --json` 未返回可用的 Gemini 5h/周限配额桶".into()));
    }

    let (emb_email, emb_name, emb_plan, emb_tier) = extract_embedded_account(payload);
    let login_email = login.map(|li| li.email.trim()).unwrap_or("");
    let (email, email_fallback) = if !emb_email.is_empty() {
        (emb_email, false)
    } else if !login_email.is_empty() {
        (login_email.to_string(), false)
    } else if let Some(fb) = fallback_email.map(str::trim).filter(|s| !s.is_empty()) {
        (fb.to_string(), true)
    } else {
        return Err(AgyError::Cli(EMAIL_LOOKUP_TIMEOUT_ERR.into()));
    };

    let week_locked = en_wk
        .map(|b| b.fraction <= WEEKLY_LIMIT_FRACTION && (b.reset <= 0.0 || b.reset > now))
        .unwrap_or(false);

    let (eff_frac, eff_reset, eff_window) = if week_locked {
        let wr = en_wk.map(|x| x.reset).unwrap_or(0.0);
        (0.0, wr, "weekly")
    } else if let Some(b5) = en_5h {
        (b5.fraction, b5.reset, "5h")
    } else if let Some(bw) = en_wk {
        (bw.fraction, bw.reset, "weekly")
    } else {
        (0.0, 0.0, "5h")
    };

    let mut labels = extract_model_labels_from_group(gemini_group);
    if labels.is_empty() {
        labels.push("Gemini".to_string());
    }

    let mut families = serde_json::Map::new();
    for lbl in labels {
        families.insert(
            lbl.clone(),
            json!({
                "label": lbl,
                "fraction": eff_frac,
                "reset": eff_reset,
                "window": eff_window,
                "updated": now,
            }),
        );
    }

    let weekly_info = match (en_wk, bwk) {
        (Some(bw), _) => Some(json!({
            "fraction": bw.fraction,
            "reset": bw.reset,
            "updated": now,
        })),
        (None, Some(bw)) if bw.disabled => Some(Value::Null),
        _ => None,
    };

    let third_party = find_third_party_group(&groups).map(|g| {
        let (tp_5h, tp_wk) = extract_group_buckets(g, now);
        let disabled_5h = tp_5h.map(|b| b.disabled).unwrap_or(false);
        let disabled_1w = tp_wk.map(|b| b.disabled).unwrap_or(false);
        let tp_en_5h = tp_5h.filter(|b| !b.disabled).map(|b| (b.fraction, b.reset));
        let tp_en_1w = tp_wk.filter(|b| !b.disabled).map(|b| (b.fraction, b.reset));
        let raw_f5 = tp_5h.and_then(|b| b.raw_fraction);
        build_third_party_pool(tp_en_5h, raw_f5, disabled_5h, tp_en_1w, disabled_1w, now, now)
    });

    let mut out = json!({
        "email": email,
        "name": emb_name,
        "plan": emb_plan,
        "tier_id": emb_tier,
        "source": "agy_cli",
        "families": Value::Object(families),
    });
    if email_fallback {
        out["email_fallback"] = json!(true);
    }
    if let Some(li) = login {
        if !li.auth_method.is_empty() {
            out["auth_method"] = json!(li.auth_method);
        }
    }
    if let Some(wi) = weekly_info {
        out["weekly_info"] = wi;
    }
    if let Some(tp) = third_party {
        out["third_party"] = tp;
    }
    Ok(out)
}

fn parse_usage_cmd_output(
    stdout: &str,
    stderr: &str,
    exit_code: Option<i32>,
) -> Result<Value, AgyError> {
    let combined = format!("{stdout}\n{stderr}");
    if exit_code != Some(0) && stdout.trim().is_empty() {
        if is_suspension_text(&combined) {
            return Err(AgyError::Suspended(format!(
                "账号受限或已停用（已自动暂停刷新）：{}",
                combined.trim().chars().take(240).collect::<String>()
            )));
        }
        if is_logged_out_text(&combined) {
            return Err(AgyError::LoggedOut(
                "当前未登录 Antigravity 账号（请先登录或运行 `agy login`）".into(),
            ));
        }
        return Err(AgyError::Cli(format!(
            "`agy usage --json` 退出码 {:?}：{}",
            exit_code,
            stderr.trim().chars().take(240).collect::<String>()
        )));
    }
    match extract_json_payload(stdout) {
        Ok(payload) => {
            if exit_code != Some(0) && is_suspension_text(stderr) {
                return Err(AgyError::Suspended(format!(
                    "账号受限或已停用（已自动暂停刷新）：{}",
                    stderr.trim().chars().take(240).collect::<String>()
                )));
            }
            Ok(payload)
        }
        Err(e) => {
            if is_suspension_text(&combined) {
                return Err(AgyError::Suspended(format!(
                    "账号受限或已停用（已自动暂停刷新）：{}",
                    combined.trim().chars().take(240).collect::<String>()
                )));
            }
            if is_logged_out_text(&combined) {
                return Err(AgyError::LoggedOut(
                    "当前未登录 Antigravity 账号（请先登录或运行 `agy login`）".into(),
                ));
            }
            if exit_code != Some(0) {
                return Err(AgyError::Cli(format!(
                    "`agy usage --json` 退出码 {:?}：{}",
                    exit_code,
                    combined.trim().chars().take(240).collect::<String>()
                )));
            }
            Err(e)
        }
    }
}

fn run_usage_json_only(bin: &PathBuf, timeout_sec: f64) -> Result<Value, AgyError> {
    let usage_timeout = Duration::from_secs_f64(timeout_sec.clamp(12.0, 30.0));
    let out = run_agy_cmd(bin, &["usage", "--json"], usage_timeout)?;
    if out.timed_out {
        return Err(AgyError::Cli("`agy usage --json` 执行超时".into()));
    }
    parse_usage_cmd_output(&out.stdout, &out.stderr, out.exit_code)
}

fn run_login_status_only(bin: &PathBuf, timeout_sec: f64) -> Result<LoginInfo, AgyError> {
    let login_timeout = Duration::from_secs_f64(timeout_sec.clamp(4.0, 10.0));
    let mt_before = unified_session_mtime_epoch();
    let out = run_agy_cmd(bin, &["login", "--status"], login_timeout)?;
    if out.timed_out {
        return Err(AgyError::Cli("`agy login --status` 执行超时".into()));
    }
    let mt_after = unified_session_mtime_epoch();
    let res = parse_login_status(&out.stdout, &out.stderr, out.exit_code == Some(0));
    match &res {
        Ok(li) if (mt_after - mt_before).abs() <= 0.5 => {
            remember_login_cache_with_mtime(li, mt_after);
        }
        _ => clear_login_cache(),
    }
    res
}

fn fetch_raw_pair(
    bin: &PathBuf,
    timeout_sec: f64,
) -> (Result<LoginInfo, AgyError>, Result<Value, AgyError>) {
    thread::scope(|s| {
        let login_task = s.spawn(|| run_login_status_only(bin, timeout_sec));
        let usage_task = s.spawn(|| run_usage_json_only(bin, timeout_sec));

        let login_res = login_task
            .join()
            .unwrap_or_else(|_| Err(AgyError::Cli("agy login 状态线程异常".into())));
        let usage_res = usage_task
            .join()
            .unwrap_or_else(|_| Err(AgyError::Cli("agy usage 线程异常".into())));
        (login_res, usage_res)
    })
}

fn resolve_usage_with_login_result(
    usage_json: &Value,
    login_res: Result<LoginInfo, AgyError>,
    state: &Value,
    session_mt_before: f64,
    session_mt_after: f64,
    now: f64,
) -> Result<Value, AgyError> {
    let (emb, _, _, _) = extract_embedded_account(usage_json);
    let mut rec = match login_res {
        Err(AgyError::Suspended(m)) => return Err(AgyError::Suspended(m)),
        Err(AgyError::NotInstalled(m)) => return Err(AgyError::NotInstalled(m)),
        Err(AgyError::LoggedOut(m)) => {
            if !emb.is_empty() {
                parse_agy_usage(usage_json, None, now)?
            } else {
                return Err(AgyError::LoggedOut(m));
            }
        }
        Ok(li) => {
            if !emb.is_empty() || !li.email.trim().is_empty() {
                parse_agy_usage(usage_json, Some(&li), now)?
            } else {
                let fb = safe_fallback_email_for_state(state, session_mt_before, session_mt_after);
                parse_agy_usage_with_fallback(usage_json, Some(&li), fb.as_deref(), now)?
            }
        }
        Err(AgyError::Cli(_)) | Err(AgyError::Busy(_)) => {
            if !emb.is_empty() {
                parse_agy_usage(usage_json, None, now)?
            } else {
                let fb = safe_fallback_email_for_state(state, session_mt_before, session_mt_after);
                parse_agy_usage_with_fallback(usage_json, None, fb.as_deref(), now)?
            }
        }
    };
    if let Some(obj) = rec.as_object_mut() {
        obj.insert("_session_mtime".into(), json!(session_mt_after));
    }
    Ok(rec)
}

pub fn fetch_agy_status_with_known_login(
    timeout_sec: f64,
    nonblocking_skip: bool,
    known_login: Option<LoginInfo>,
) -> Result<Value, AgyError> {
    if is_inside_agy_probe() {
        return Err(AgyError::Busy("nested agy probe skipped".into()));
    }
    let Some(bin) = find_agy_binary() else {
        return Err(AgyError::NotInstalled(
            "未检测到官方 agy CLI：请运行 `irm https://antigravity.google/cli/install.ps1 | iex` (Windows) 或 `curl -fsSL https://antigravity.google/cli/install.sh | bash` (macOS/Linux)".into(),
        ));
    };

    let _guard = if nonblocking_skip {
        match fetch_mutex().try_lock() {
            Ok(g) => g,
            Err(_) => return Err(AgyError::Busy("已有 agy usage 同步正在进行中".into())),
        }
    } else {
        fetch_mutex().lock().unwrap_or_else(|e| e.into_inner())
    };
    let _proc_guard = if nonblocking_skip {
        match try_agy_fetch_lock() {
            Some(g) => g,
            None => return Err(AgyError::Busy("已有其他进程正在执行 agy usage 同步".into())),
        }
    } else {
        match wait_agy_fetch_lock(timeout_sec.clamp(6.0, 20.0)) {
            Some(g) => g,
            None => return Err(AgyError::Busy("等待跨进程 agy usage 同步锁超时".into())),
        }
    };

    let now = now_epoch();
    let session_mt_before = unified_session_mtime_epoch();
    // Exploit agy v1.6.5 headless `usage --json` + fresh login sentinel cache:
    // skip spawning a redundant `agy login --status` when the cache is fresh and
    // unified-session mtime hasn't changed.
    let (resolved_known, from_cache) = match known_login {
        Some(li) => (Some(li), false),
        None => match get_fresh_cached_login(session_mt_before) {
            Some(cached) => (Some(cached), true),
            None => (None, false),
        },
    };

    if let Some(li) = resolved_known {
        let usage_json = run_usage_json_only(&bin, timeout_sec)?;
        let session_mt_after = unified_session_mtime_epoch();
        let login_res = if from_cache && (session_mt_after - session_mt_before).abs() > 0.5 {
            clear_login_cache();
            if extract_embedded_account(&usage_json).0.is_empty() {
                run_login_status_only(&bin, timeout_sec)
            } else {
                Ok(li)
            }
        } else {
            Ok(li)
        };
        let st = load_state();
        return resolve_usage_with_login_result(
            &usage_json,
            login_res,
            &st,
            session_mt_before,
            session_mt_after,
            now,
        );
    }

    let (login_res, usage_res) = fetch_raw_pair(&bin, timeout_sec);
    let session_mt_after = unified_session_mtime_epoch();

    if let Err(AgyError::Suspended(m)) = &login_res {
        return Err(AgyError::Suspended(m.clone()));
    }
    let usage_json = usage_res?;
    let st = load_state();
    resolve_usage_with_login_result(
        &usage_json,
        login_res,
        &st,
        session_mt_before,
        session_mt_after,
        now,
    )
}

pub fn probe_agy_quota(timeout_sec: f64) -> Value {
    if is_inside_agy_probe() {
        return json!({"connected": false, "source": "agy_cli", "error": "nested agy probe skipped"});
    }
    let Some(bin) = find_agy_binary() else {
        return json!({
            "connected": false,
            "source": "agy_cli",
            "error": "未检测到官方 agy CLI（请先安装 agy >= v1.5.28）"
        });
    };
    let _guard = fetch_mutex().lock().unwrap_or_else(|e| e.into_inner());
    let _proc_guard = wait_agy_fetch_lock(timeout_sec.clamp(6.0, 20.0));
    let now = now_epoch();
    let session_mt_before = unified_session_mtime_epoch();
    let (login_res, usage_res) = if let Some(cached) = get_fresh_cached_login(session_mt_before) {
        let u_res = run_usage_json_only(&bin, timeout_sec);
        let mt_mid = unified_session_mtime_epoch();
        if (mt_mid - session_mt_before).abs() > 0.5 {
            clear_login_cache();
            (run_login_status_only(&bin, timeout_sec), u_res)
        } else {
            (Ok(cached), u_res)
        }
    } else {
        fetch_raw_pair(&bin, timeout_sec)
    };
    let session_mt_after = unified_session_mtime_epoch();

    let usage_json = match usage_res {
        Ok(v) => v,
        Err(e) => {
            return json!({
                "connected": false,
                "source": "agy_cli",
                "error": e.to_string(),
            });
        }
    };

    let st = load_state();
    let rec = match resolve_usage_with_login_result(
        &usage_json,
        login_res,
        &st,
        session_mt_before,
        session_mt_after,
        now,
    ) {
        Ok(r) => r,
        Err(e) => {
            return json!({
                "connected": false,
                "source": "agy_cli",
                "error": e.to_string(),
            });
        }
    };

    build_probe_result(&usage_json, rec, now)
}

fn build_probe_result(usage_json: &Value, rec: Value, now: f64) -> Value {
    let groups = extract_usage_groups(usage_json);
    let (gem_5h, gem_wk) = find_gemini_group(&groups)
        .map(|g| extract_group_buckets(g, now))
        .unwrap_or((None, None));
    let gem_5h_en = gem_5h.filter(|b| !b.disabled);
    let gem_wk_en = gem_wk.filter(|b| !b.disabled);
    let (tp_5h, tp_wk) = find_third_party_group(&groups)
        .map(|g| extract_group_buckets(g, now))
        .unwrap_or((None, None));
    let tp_wk_en = tp_wk.filter(|b| !b.disabled);
    let claude_disabled_5h = rec
        .get("third_party")
        .and_then(|tp| tp.get("disabled_5h"))
        .and_then(|v| v.as_bool())
        .unwrap_or_else(|| tp_5h.map(|b| b.disabled).unwrap_or(false));

    json!({
        "connected": true,
        "source": "agy_cli",
        "email": rec["email"],
        "realtime_5h": gem_5h_en.map(|x| x.fraction),
        "realtime_wk": gem_wk_en.map(|x| x.fraction),
        "realtime_reset_ms": gem_5h_en.map(|x| (x.reset * 1000.0).round() as i64).filter(|&ms| ms > 0),
        "weekly_reset_ms": gem_wk_en.map(|x| (x.reset * 1000.0).round() as i64).filter(|&ms| ms > 0),
        "claude_5h": rec.get("third_party").and_then(|tp| tp.get("fraction_5h")).cloned().unwrap_or(Value::Null),
        "claude_disabled_5h": claude_disabled_5h,
        "claude_wk": tp_wk_en.map(|x| x.fraction),
        "probed_at_ms": (now * 1000.0).round() as i64,
        "_record": rec,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_agy_usage_json() -> Value {
        json!({
            "conversation_id": "",
            "status": "SUCCESS",
            "response": "Gemini Models\tWeekly Limit Remaining\t60%\t2026-12-16T18:21:38Z\nGemini Models\tFive Hour Limit Remaining\t58%\t2026-12-10T15:30:50Z\n",
            "command": {
                "name": "usage",
                "data": {
                    "groups": [
                        {
                            "name": "Gemini Models",
                            "description": "Models within this group: Gemini 4 Neon, Gemini 4 Carbon, Gemini 4 Hydrogen, Orchestrator (Neon), Orchestrator (Carbon), Orchestrator (Argon)",
                            "buckets": [
                                {
                                    "id": "gemini-weekly",
                                    "name": "Weekly Limit Remaining",
                                    "window": "weekly",
                                    "remaining_fraction": 0.5954816937446594,
                                    "reset_time": "2026-12-16T18:21:38Z"
                                },
                                {
                                    "id": "gemini-5h",
                                    "name": "Five Hour Limit Remaining",
                                    "window": "5h",
                                    "remaining_fraction": 0.5790387392044067,
                                    "reset_time": "2026-12-10T15:30:50Z"
                                }
                            ]
                        },
                        {
                            "name": "Claude and GPT models",
                            "description": "Models within this group: Claude Opus 5.5, Claude Sonnet 5.5",
                            "buckets": [
                                {"id": "3p-weekly", "window": "weekly", "remaining_fraction": 1},
                                {"id": "3p-5h", "window": "5h", "remaining_fraction": 1}
                            ]
                        }
                    ]
                }
            }
        })
    }

    #[test]
    fn test_parse_real_agy_usage_and_login_status() {
        let login = parse_login_status(
            "Signed in as alpha_tester@example.com (Google OAuth).\n",
            "",
            true,
        )
        .unwrap();
        assert_eq!(login.email, "alpha_tester@example.com");
        assert_eq!(login.auth_method, "Google OAuth");

        let now = iso_to_epoch(Some("2026-12-10T11:13:00Z"));
        let rec = parse_agy_usage(&sample_agy_usage_json(), Some(&login), now).unwrap();
        assert_eq!(rec["email"], "alpha_tester@example.com");
        assert_eq!(rec["source"], "agy_cli");
        let fams = rec["families"].as_object().unwrap();
        assert_eq!(fams.len(), 6);
        assert!(fams.contains_key("Gemini 4 Neon"));
        assert!(fams.contains_key("Orchestrator (Argon)"));
        assert!(
            (fams["Gemini 4 Hydrogen"]["fraction"].as_f64().unwrap() - 0.5790387392044067).abs()
                < 1e-9
        );
        assert_eq!(fams["Gemini 4 Hydrogen"]["window"], "5h");
        assert!(
            (rec["weekly_info"]["fraction"].as_f64().unwrap() - 0.5954816937446594).abs() < 1e-9
        );
    }

    #[test]
    fn test_weekly_lock_and_epoch_zero_guard() {
        assert_eq!(iso_to_epoch(Some("1970-01-01T00:00:00Z")), 0.0);
        assert_eq!(iso_to_epoch(Some("1970-01-01T01:00:00+01:00")), 0.0);

        let now = iso_to_epoch(Some("2026-12-10T12:00:00Z"));
        let payload = json!({
            "status": "SUCCESS",
            "command": {
                "name": "usage",
                "data": {
                    "account": {"email": "embedded@example.com", "tier": "Google AI Pro"},
                    "groups": [{
                        "name": "Gemini Models",
                        "buckets": [
                            {"id": "gemini-weekly", "window": "weekly", "remaining_fraction": 0.02, "reset_time": "2026-12-15T12:00:00Z"},
                            {"id": "gemini-5h", "window": "5h", "remaining_fraction": 0.85, "reset_time": "2026-12-10T16:00:00Z"}
                        ]
                    }]
                }
            }
        });
        let rec = parse_agy_usage(&payload, None, now).unwrap();
        assert_eq!(rec["email"], "embedded@example.com");
        assert_eq!(rec["plan"], "Google AI Pro");
        let g = &rec["families"]["Gemini"];
        assert_eq!(g["fraction"], 0.0);
        assert_eq!(g["window"], "weekly");
        assert_eq!(rec["weekly_info"]["fraction"], 0.02);
    }

    #[test]
    fn test_login_status_error_classification() {
        assert!(matches!(
            parse_login_status("Not signed in.", "", false),
            Err(AgyError::LoggedOut(_))
        ));
        assert!(matches!(
            parse_login_status(
                "",
                "This service has been disabled in this account for violation of Terms of Service",
                false
            ),
            Err(AgyError::Suspended(_))
        ));
        assert!(matches!(
            parse_login_status("", "Error: unknown command \"login\" for \"agy\"", false),
            Err(AgyError::Cli(_))
        ));
    }

    #[test]
    fn test_extract_json_with_noise_lines() {
        let noisy = "Warning: something\n{\"status\":\"SUCCESS\",\"command\":{\"name\":\"usage\",\"data\":{\"groups\":[]}}}\n";
        let v = extract_json_payload(noisy).unwrap();
        assert_eq!(v["status"], "SUCCESS");
    }

    #[test]
    fn test_is_suspension_text_avoids_digit_false_positives() {
        assert!(!is_suspension_text(
            r#"{"status":"SUCCESS","response":"Claude and GPT models\tFive Hour Limit Remaining\tdisabled\t","remaining_fraction":0.3640312}"#
        ));
        assert!(!is_suspension_text("remaining_fraction: 0.403, disabled: true"));
        assert!(!is_suspension_text("user403@gmail.com disabled"));
        assert!(!is_suspension_text("ts=1798403123 disabled"));
        assert!(is_suspension_text("HTTP/1.1 403 Forbidden"));
        assert!(is_suspension_text(r#"{"code":403,"message":"permission_denied"}"#));
        assert!(is_suspension_text("error 403: account disabled"));
        assert!(is_suspension_text("status 403. disabled"));
        assert!(is_suspension_text("This service has been disabled in this account"));
    }

    #[test]
    fn test_parse_usage_cmd_output_allows_disabled_bucket_on_success() {
        let sample = r#"{"conversation_id":"","status":"SUCCESS","response":"Gemini Models\tWeekly Limit Remaining\t37%\t2026-12-31T21:12:43Z\nGemini Models\tFive Hour Limit Remaining\t36%\t2026-12-28T19:51:32Z\nClaude and GPT models\tWeekly Limit Remaining\t0%\t2026-12-29T23:30:52Z\nClaude and GPT models\tFive Hour Limit Remaining\tdisabled\t","command":{"name":"usage","data":{"groups":[{"name":"Gemini Models","buckets":[{"id":"gemini-weekly","window":"weekly","remaining_fraction":0.3740312,"reset_time":"2026-12-31T21:12:43Z"},{"id":"gemini-5h","window":"5h","remaining_fraction":0.3612345,"reset_time":"2026-12-28T19:51:32Z"}]},{"name":"Claude and GPT models","buckets":[{"id":"3p-weekly","window":"weekly","remaining_fraction":0,"reset_time":"2026-12-29T23:30:52Z"},{"id":"3p-5h","window":"5h","disabled":true,"remaining_fraction":1}]}]}}}"#;
        let payload = parse_usage_cmd_output(sample, "", Some(0)).unwrap();
        assert_eq!(payload["status"], "SUCCESS");
        assert!(matches!(
            parse_usage_cmd_output("", "HTTP 403 Forbidden: account disabled", Some(1)),
            Err(AgyError::Suspended(_))
        ));
        assert!(matches!(
            parse_usage_cmd_output(
                r#"{"status":"ERROR","error":"HTTP 403 Forbidden"}"#,
                "",
                Some(1)
            ),
            Ok(_)
        ));
        let err_payload = parse_usage_cmd_output(
            r#"{"status":"ERROR","error":"HTTP 403 Forbidden"}"#,
            "",
            Some(1),
        )
        .unwrap();
        assert!(matches!(
            parse_agy_usage(&err_payload, None, 1_798_475_243.0),
            Err(AgyError::Suspended(_))
        ));
        assert!(matches!(
            parse_usage_cmd_output("This service has been disabled for violation of Terms of Service", "", Some(0)),
            Err(AgyError::Suspended(_))
        ));
    }

    #[cfg(windows)]
    #[test]
    fn test_win_job_object_creation() {
        assert_eq!(
            std::mem::size_of::<win_job::JobObjectExtendedLimitInformation>(),
            if cfg!(target_pointer_width = "64") { 144 } else { 112 }
        );
        assert!(win_job::JobGuard::create().is_some());
    }

    #[test]
    fn test_v165_live_disabled_3p_bucket_and_helium_labels() {
        let now = iso_to_epoch(Some("2026-12-29T08:48:37Z"));
        let reset_3p_wk = iso_to_epoch(Some("2026-12-29T23:30:52Z"));
        let payload = json!({
            "status": "SUCCESS",
            "command": {
                "name": "usage",
                "data": {
                    "groups": [
                        {
                            "name": "Gemini Models",
                            "description": "Models within this group: Gemini Neon, Gemini Carbon, Gemini Helium, Gemini Hydrogen, Orchestrator (Neon), Orchestrator (Carbon), Orchestrator (Helium)",
                            "buckets": [
                                {"id": "gemini-weekly", "window": "weekly", "remaining_fraction": 0.7340482, "reset_time": "2027-01-04T21:12:43Z"},
                                {"id": "gemini-5h", "window": "5h", "remaining_fraction": 0.8825214, "reset_time": "2026-12-29T13:37:46Z"}
                            ]
                        },
                        {
                            "name": "Claude and GPT models",
                            "description": "Models within this group: Claude Opus 5.5, Claude Sonnet 5.5",
                            "buckets": [
                                {"id": "3p-weekly", "window": "weekly", "remaining_fraction": 0, "reset_time": "2026-12-29T23:30:52Z"},
                                {"id": "3p-5h", "window": "5h", "disabled": true, "remaining_fraction": 1}
                            ]
                        }
                    ]
                }
            }
        });
        let login = LoginInfo {
            email: "tester@gmail.com".into(),
            auth_method: "Google OAuth".into(),
        };
        let rec = parse_agy_usage(&payload, Some(&login), now).unwrap();

        let fams = rec["families"].as_object().unwrap();
        assert!(fams.contains_key("Gemini Helium"));
        assert!(fams.contains_key("Orchestrator (Helium)"));
        assert_eq!(fams.len(), 7);
        assert!((fams["Gemini Helium"]["fraction"].as_f64().unwrap() - 0.8825214).abs() < 1e-6);

        let tp = &rec["third_party"];
        assert!(tp["fraction_5h"].is_null());
        assert_eq!(tp["raw_fraction_5h"], 1.0);
        assert_eq!(tp["disabled_5h"], true);
        assert_eq!(tp["reset_5h"], 0.0);
        assert_eq!(tp["fraction_1w"], 0.0);
        assert_eq!(tp["disabled_1w"], false);
        assert_eq!(tp["reset_1w"], reset_3p_wk);
        assert_eq!(tp["week_locked"], true);
        assert_eq!(tp["effective_fraction"], 0.0);
        assert_eq!(tp["effective_window"], "weekly");
        assert_eq!(tp["effective_reset"], reset_3p_wk);
        assert_eq!(tp["updated"], now);

        let probe = build_probe_result(&payload, rec, now);
        assert!(probe["claude_5h"].is_null());
        assert_eq!(probe["claude_disabled_5h"], true);
        assert_eq!(probe["claude_wk"], 0.0);
    }

    #[test]
    fn test_gemini_disabled_buckets_never_use_dummy_fraction() {
        let now = iso_to_epoch(Some("2026-12-29T10:00:00Z"));
        let login = LoginInfo {
            email: "g@example.com".into(),
            auth_method: "Google OAuth".into(),
        };

        // 1. Gemini 5h disabled (dummy 1.0), Gemini weekly enabled at 0.35 -> use weekly 0.35
        let p1 = json!({
            "status": "SUCCESS",
            "command": {"data": {"groups": [{
                "name": "Gemini Models",
                "buckets": [
                    {"id": "gemini-weekly", "window": "weekly", "remaining_fraction": 0.35, "reset_time": "2027-01-03T10:00:00Z"},
                    {"id": "gemini-5h", "window": "5h", "disabled": true, "remaining_fraction": 1.0}
                ]
            }]}}
        });
        let r1 = parse_agy_usage(&p1, Some(&login), now).unwrap();
        assert_eq!(r1["families"]["Gemini"]["fraction"], 0.35);
        assert_eq!(r1["families"]["Gemini"]["window"], "weekly");
        assert_eq!(r1["weekly_info"]["fraction"], 0.35);

        // 2. Gemini 5h disabled (dummy 1.0), Gemini weekly at 0.0 -> week_locked (0.0, weekly)
        let p2 = json!({
            "status": "SUCCESS",
            "command": {"data": {"groups": [{
                "name": "Gemini Models",
                "buckets": [
                    {"id": "gemini-weekly", "window": "weekly", "remaining_fraction": 0.0, "reset_time": "2027-01-03T10:00:00Z"},
                    {"id": "gemini-5h", "window": "5h", "disabled": true, "remaining_fraction": 1.0}
                ]
            }]}}
        });
        let r2 = parse_agy_usage(&p2, Some(&login), now).unwrap();
        assert_eq!(r2["families"]["Gemini"]["fraction"], 0.0);
        assert_eq!(r2["families"]["Gemini"]["window"], "weekly");

        // 3. Gemini weekly disabled (dummy 0.0) while 5h is 0.62 -> must NOT week_lock!
        let p3 = json!({
            "status": "SUCCESS",
            "command": {"data": {"groups": [{
                "name": "Gemini Models",
                "buckets": [
                    {"id": "gemini-weekly", "window": "weekly", "disabled": true, "remaining_fraction": 0.0},
                    {"id": "gemini-5h", "window": "5h", "remaining_fraction": 0.62, "reset_time": "2026-12-29T14:00:00Z"}
                ]
            }]}}
        });
        let r3 = parse_agy_usage(&p3, Some(&login), now).unwrap();
        assert_eq!(r3["families"]["Gemini"]["fraction"], 0.62);
        assert_eq!(r3["families"]["Gemini"]["window"], "5h");
        assert!(r3["weekly_info"].is_null());

        // 4. Both Gemini buckets disabled -> Err(Cli)
        let p4 = json!({
            "status": "SUCCESS",
            "command": {"data": {"groups": [{
                "name": "Gemini Models",
                "buckets": [
                    {"id": "gemini-weekly", "window": "weekly", "disabled": true, "remaining_fraction": 1.0},
                    {"id": "gemini-5h", "window": "5h", "disabled": true, "remaining_fraction": 1.0}
                ]
            }]}}
        });
        assert!(matches!(
            parse_agy_usage(&p4, Some(&login), now),
            Err(AgyError::Cli(_))
        ));
    }

    #[test]
    fn test_parse_login_status_v165_emailless_sessions() {
        let l1 = parse_login_status("Signed in (Google OAuth).\n", "", true).unwrap();
        assert_eq!(l1.email, "");
        assert_eq!(l1.auth_method, "Google OAuth");

        let l2 = parse_login_status("Signed in (Application Default Credentials).\n", "", true).unwrap();
        assert_eq!(l2.email, "");
        assert_eq!(l2.auth_method, "Application Default Credentials");

        let l3 = parse_login_status("Signed in.\n", "", true).unwrap();
        assert_eq!(l3.email, "");
        assert_eq!(l3.auth_method, "");

        let l4 = parse_login_status("", "", true).unwrap();
        assert_eq!(l4.email, "");

        // Logged out with exit_ok == true still detected as LoggedOut
        assert!(matches!(
            parse_login_status("Not signed in.", "", true),
            Err(AgyError::LoggedOut(_))
        ));
    }

    #[test]
    fn test_safe_fallback_email_and_resolve_usage_with_login_result() {
        let now = iso_to_epoch(Some("2026-12-29T10:00:00Z"));
        let usage = sample_agy_usage_json();

        let steady_st = json!({
            "current": "alice@example.com",
            "status_state": "connected",
            "session_mtime": 1_798_500_000.0,
            "last_verified_poll": now - 60.0,
            "accounts": {"alice@example.com": {"last_seen": now - 60.0}}
        });

        // 1. Unchanged session mtime -> safe fallback succeeds for both empty-email login & login timeout
        assert_eq!(
            safe_fallback_email_for_state(&steady_st, 1_798_500_000.0, 1_798_500_000.0).as_deref(),
            Some("alice@example.com")
        );
        let r_empty = resolve_usage_with_login_result(
            &usage,
            Ok(LoginInfo {
                email: String::new(),
                auth_method: "Google OAuth".into(),
            }),
            &steady_st,
            1_798_500_000.0,
            1_798_500_000.0,
            now,
        )
        .unwrap();
        assert_eq!(r_empty["email"], "alice@example.com");
        assert_eq!(r_empty["email_fallback"], true);
        assert_eq!(r_empty["auth_method"], "Google OAuth");

        let r_timeout = resolve_usage_with_login_result(
            &usage,
            Err(AgyError::Cli("`agy login --status` 执行超时".into())),
            &steady_st,
            1_798_500_000.0,
            1_798_500_000.0,
            now,
        )
        .unwrap();
        assert_eq!(r_timeout["email"], "alice@example.com");
        assert_eq!(r_timeout["email_fallback"], true);

        // 2. Changed session mtime (account switched!) -> MUST refuse fallback and return Cli error (NOT LoggedOut)
        assert!(safe_fallback_email_for_state(&steady_st, 1_798_500_120.0, 1_798_500_120.0).is_none());
        let err_switched = resolve_usage_with_login_result(
            &usage,
            Ok(LoginInfo {
                email: String::new(),
                auth_method: "Google OAuth".into(),
            }),
            &steady_st,
            1_798_500_120.0,
            1_798_500_120.0,
            now,
        );
        match err_switched {
            Err(AgyError::Cli(msg)) => assert_eq!(msg, EMAIL_LOOKUP_TIMEOUT_ERR),
            other => panic!("expected Cli email timeout error, got {:?}", other),
        }

        // 3. Mid-flight mtime change -> MUST refuse fallback
        assert!(safe_fallback_email_for_state(&steady_st, 1_798_500_000.0, 1_798_500_050.0).is_none());

        // 4. Empty current / logged_out / suspended -> MUST refuse fallback
        let empty_cur = json!({"current": Value::Null, "status_state": "offline"});
        assert!(safe_fallback_email_for_state(&empty_cur, 1_798_500_000.0, 1_798_500_000.0).is_none());

        let logged_out_st = json!({
            "current": "alice@example.com",
            "status_state": "logged_out",
            "session_mtime": 1_798_500_000.0,
        });
        assert!(safe_fallback_email_for_state(&logged_out_st, 1_798_500_000.0, 1_798_500_000.0).is_none());

        // 5. Explicit LoggedOut from login --status with no embedded email remains LoggedOut
        let err_lo = resolve_usage_with_login_result(
            &usage,
            Err(AgyError::LoggedOut("not signed in".into())),
            &steady_st,
            1_798_500_000.0,
            1_798_500_000.0,
            now,
        );
        assert!(matches!(err_lo, Err(AgyError::LoggedOut(_))));

        // 6. Legacy state without `session_mtime` uses `last_seen`, NOT `last_poll`
        let legacy_st = json!({
            "current": "alice@example.com",
            "status_state": "connected",
            "last_poll": now - 5.0,
            "accounts": {"alice@example.com": {"last_seen": now - 100.0}}
        });
        // Session file modified BEFORE last_seen -> safe
        assert_eq!(
            safe_fallback_email_for_state(&legacy_st, now - 200.0, now - 200.0).as_deref(),
            Some("alice@example.com")
        );
        // Session file modified AFTER last_seen (even though before bumped last_poll!) -> unsafe!
        assert!(safe_fallback_email_for_state(&legacy_st, now - 50.0, now - 50.0).is_none());
    }

    #[test]
    fn test_login_sentinel_cache_respects_session_mtime_and_skips_empty_email() {
        let _guard = login_sentinel_mutex().lock().unwrap_or_else(|e| e.into_inner());
        clear_login_cache();

        let li = LoginInfo {
            email: "cached@example.com".into(),
            auth_method: "Google OAuth".into(),
        };
        remember_login_cache_with_mtime(&li, 1_798_500_000.0);

        // Fresh + matching mtime -> hit
        let hit = get_fresh_cached_login(1_798_500_000.0).unwrap();
        assert_eq!(hit.email, "cached@example.com");

        // Changed mtime -> miss
        assert!(get_fresh_cached_login(1_798_500_010.0).is_none());

        // Remembering empty email clears cache instead of poisoning it
        remember_login_cache_with_mtime(
            &LoginInfo {
                email: String::new(),
                auth_method: "Google OAuth".into(),
            },
            1_798_500_000.0,
        );
        assert!(get_fresh_cached_login(1_798_500_000.0).is_none());
        clear_login_cache();
    }
}
