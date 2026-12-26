use crate::constants::{
    is_gemini_label, normalize_label, LOGIN_SENTINEL_CACHE_SEC, WEEKLY_LIMIT_FRACTION,
};
use crate::proxy::{
    apply_proxy_env_to_cmd, probe_local_proxy_ports, resolve_live_proxy_for_cli, ProxyRoute,
};
use crate::storage::{now_epoch, try_agy_fetch_lock, wait_agy_fetch_lock};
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
use std::time::{Duration, Instant, SystemTime};

pub const AGY_PROBE_ENV: &str = "QUOTA_MATRIX_AGY_PROBE";
pub const AGY_BIN_ENV: &str = "QUOTA_MATRIX_AGY_BIN";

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

fn login_sentinel_cache() -> &'static Mutex<Option<(Instant, LoginInfo)>> {
    static CACHE: OnceLock<Mutex<Option<(Instant, LoginInfo)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn remember_login_cache(info: &LoginInfo) {
    if let Ok(mut g) = login_sentinel_cache().lock() {
        *g = Some((Instant::now(), info.clone()));
    }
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
        if let Ok(g) = login_sentinel_cache().lock() {
            if let Some((at, ref info)) = *g {
                if at.elapsed().as_secs_f64() < LOGIN_SENTINEL_CACHE_SEC {
                    return Ok(info.clone());
                }
            }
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
        if let Ok(g) = login_sentinel_cache().lock() {
            if let Some((at, ref info)) = *g {
                if at.elapsed().as_secs_f64() < LOGIN_SENTINEL_CACHE_SEC {
                    return Ok(info.clone());
                }
            }
        }
    }
    let timeout = Duration::from_secs_f64(timeout_sec.clamp(3.0, 10.0));
    let out = run_agy_cmd(&bin, &["login", "--status"], timeout)?;
    if out.timed_out {
        return Err(AgyError::Cli("`agy login --status` 执行超时".into()));
    }
    match parse_login_status(&out.stdout, &out.stderr, out.exit_code == Some(0)) {
        Ok(info) => {
            remember_login_cache(&info);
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

pub fn is_suspension_text(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    low.contains("violation of terms of service")
        || low.contains("service has been disabled")
        || low.contains("account has been suspended")
        || low.contains("account is suspended")
        || low.contains("validation_required")
        || (low.contains("403")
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

    let Some(m) = email_re().find(trimmed) else {
        return Err(AgyError::Cli(format!(
            "无法从 `agy login --status` 解析当前账号邮箱：{trimmed}"
        )));
    };
    let email = m.as_str().trim().to_string();

    let auth_method = if let Some(after) = trimmed.get(m.end()..) {
        if let (Some(l), Some(r)) = (after.find('('), after.find(')')) {
            if r > l + 1 {
                after[l + 1..r].trim().to_string()
            } else {
                String::new()
            }
        } else {
            String::new()
        }
    } else {
        String::new()
    };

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

fn parse_bucket_window(b: &Value, now: f64) -> (&'static str, f64, f64) {
    let win_raw = b
        .get("window")
        .or_else(|| b.get("window_type"))
        .or_else(|| b.get("id"))
        .or_else(|| b.get("bucketId"))
        .or_else(|| b.get("name"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let frac = b
        .get("remaining_fraction")
        .or_else(|| b.get("remainingFraction"))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0)
        .clamp(0.0, 1.0);
    let reset = iso_to_epoch(
        b.get("reset_time")
            .or_else(|| b.get("resetTime"))
            .and_then(|v| v.as_str()),
    );
    let win = if win_raw.contains("week") || win_raw == "1w" || win_raw.contains("7d") {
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
    (win, frac, reset)
}

fn extract_group_buckets(group: &Value, now: f64) -> (Option<(f64, f64)>, Option<(f64, f64)>) {
    let mut b5h: Option<(f64, f64)> = None;
    let mut bwk: Option<(f64, f64)> = None;
    if let Some(buckets) = group.get("buckets").and_then(|v| v.as_array()) {
        for b in buckets {
            let (win, frac, reset) = parse_bucket_window(b, now);
            if win == "weekly" && bwk.is_none() {
                bwk = Some((frac, reset));
            } else if win == "5h" && b5h.is_none() {
                b5h = Some((frac, reset));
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

pub fn parse_agy_usage(
    payload: &Value,
    login: Option<&LoginInfo>,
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

    let (emb_email, emb_name, emb_plan, emb_tier) = extract_embedded_account(payload);
    let email = if !emb_email.is_empty() {
        emb_email
    } else if let Some(li) = login {
        li.email.clone()
    } else {
        return Err(AgyError::LoggedOut(
            "未能识别当前登录邮箱，请确认已登录 Antigravity 且 agy >= v1.5.28".into(),
        ));
    };

    let groups = extract_usage_groups(payload);
    let gemini_group = find_gemini_group(&groups)
        .ok_or_else(|| AgyError::Cli("`agy usage --json` 未返回任何配额分组".into()))?;
    let (b5h, bwk) = extract_group_buckets(gemini_group, now);
    if b5h.is_none() && bwk.is_none() {
        return Err(AgyError::Cli("`agy usage --json` 未返回 Gemini 5h/周限配额桶".into()));
    }

    let week_locked = bwk
        .map(|(wf, wr)| wf <= WEEKLY_LIMIT_FRACTION && (wr <= 0.0 || wr > now))
        .unwrap_or(false);

    let (eff_frac, eff_reset, eff_window) = if week_locked {
        let wr = bwk.map(|x| x.1).unwrap_or(0.0);
        (0.0, wr, "weekly")
    } else if let Some((f5, r5)) = b5h {
        (f5, r5, "5h")
    } else if let Some((fw, rw)) = bwk {
        (fw, rw, "weekly")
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

    let weekly_info = bwk.map(|(wf, wr)| {
        json!({
            "fraction": wf,
            "reset": wr,
            "updated": now,
        })
    });

    let third_party = find_third_party_group(&groups).map(|g| {
        let (tp_5h, tp_wk) = extract_group_buckets(g, now);
        json!({
            "fraction_5h": tp_5h.map(|x| x.0),
            "reset_5h": tp_5h.map(|x| x.1).unwrap_or(0.0),
            "fraction_1w": tp_wk.map(|x| x.0),
            "reset_1w": tp_wk.map(|x| x.1).unwrap_or(0.0),
            "updated": now,
        })
    });

    let mut out = json!({
        "email": email,
        "name": emb_name,
        "plan": emb_plan,
        "tier_id": emb_tier,
        "source": "agy_cli",
        "families": Value::Object(families),
    });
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

fn run_usage_json_only(bin: &PathBuf, timeout_sec: f64) -> Result<Value, AgyError> {
    let usage_timeout = Duration::from_secs_f64(timeout_sec.clamp(12.0, 30.0));
    let out = run_agy_cmd(bin, &["usage", "--json"], usage_timeout)?;
    if out.timed_out {
        return Err(AgyError::Cli("`agy usage --json` 执行超时".into()));
    }
    let combined = format!("{}\n{}", out.stdout, out.stderr);
    if is_suspension_text(&combined) {
        return Err(AgyError::Suspended(format!(
            "账号受限或已停用（已自动暂停刷新）：{}",
            combined.trim().chars().take(240).collect::<String>()
        )));
    }
    if out.exit_code != Some(0) && out.stdout.trim().is_empty() {
        if is_logged_out_text(&combined) {
            return Err(AgyError::LoggedOut(
                "当前未登录 Antigravity 账号（请先登录或运行 `agy login`）".into(),
            ));
        }
        return Err(AgyError::Cli(format!(
            "`agy usage --json` 退出码 {:?}：{}",
            out.exit_code,
            out.stderr.trim().chars().take(240).collect::<String>()
        )));
    }
    extract_json_payload(&out.stdout)
}

fn fetch_raw_pair(
    bin: &PathBuf,
    timeout_sec: f64,
) -> (Result<LoginInfo, AgyError>, Result<Value, AgyError>) {
    let login_timeout = Duration::from_secs_f64(timeout_sec.clamp(4.0, 10.0));

    thread::scope(|s| {
        let login_task = s.spawn(|| {
            let out = run_agy_cmd(bin, &["login", "--status"], login_timeout)?;
            if out.timed_out {
                return Err(AgyError::Cli("`agy login --status` 执行超时".into()));
            }
            let res = parse_login_status(&out.stdout, &out.stderr, out.exit_code == Some(0));
            if let Ok(ref li) = res {
                remember_login_cache(li);
            } else {
                clear_login_cache();
            }
            res
        });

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
    if let Some(li) = known_login {
        let usage_json = run_usage_json_only(&bin, timeout_sec)?;
        return parse_agy_usage(&usage_json, Some(&li), now);
    }

    let (login_res, usage_res) = fetch_raw_pair(&bin, timeout_sec);

    if let Err(AgyError::Suspended(m)) = &login_res {
        return Err(AgyError::Suspended(m.clone()));
    }
    let usage_json = usage_res?;
    let login_ok = match login_res {
        Ok(li) => Some(li),
        Err(AgyError::LoggedOut(m)) => {
            let (emb, _, _, _) = extract_embedded_account(&usage_json);
            if emb.is_empty() {
                return Err(AgyError::LoggedOut(m));
            }
            None
        }
        Err(e) => {
            let (emb, _, _, _) = extract_embedded_account(&usage_json);
            if emb.is_empty() {
                return Err(e);
            }
            None
        }
    };

    parse_agy_usage(&usage_json, login_ok.as_ref(), now)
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
    let (login_res, usage_res) = fetch_raw_pair(&bin, timeout_sec);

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

    let login_ok = login_res.as_ref().ok();
    let rec = match parse_agy_usage(&usage_json, login_ok, now) {
        Ok(r) => r,
        Err(e) => {
            return json!({
                "connected": false,
                "source": "agy_cli",
                "error": e.to_string(),
            });
        }
    };

    let groups = extract_usage_groups(&usage_json);
    let (gem_5h, gem_wk) = find_gemini_group(&groups)
        .map(|g| extract_group_buckets(g, now))
        .unwrap_or((None, None));
    let (tp_5h, tp_wk) = find_third_party_group(&groups)
        .map(|g| extract_group_buckets(g, now))
        .unwrap_or((None, None));

    json!({
        "connected": true,
        "source": "agy_cli",
        "email": rec["email"],
        "realtime_5h": gem_5h.map(|x| x.0),
        "realtime_wk": gem_wk.map(|x| x.0),
        "realtime_reset_ms": gem_5h.map(|x| (x.1 * 1000.0).round() as i64).filter(|&ms| ms > 0),
        "weekly_reset_ms": gem_wk.map(|x| (x.1 * 1000.0).round() as i64).filter(|&ms| ms > 0),
        "claude_5h": tp_5h.map(|x| x.0),
        "claude_wk": tp_wk.map(|x| x.0),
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

    #[cfg(windows)]
    #[test]
    fn test_win_job_object_creation() {
        assert_eq!(
            std::mem::size_of::<win_job::JobObjectExtendedLimitInformation>(),
            if cfg!(target_pointer_width = "64") { 144 } else { 112 }
        );
        assert!(win_job::JobGuard::create().is_some());
    }
}
