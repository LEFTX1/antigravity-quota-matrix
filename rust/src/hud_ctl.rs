use crate::hud_data::hud_pid_path;
use crate::storage::{load_state, load_state_arc, update_config};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

static HUD_SUPPRESS_AUTOSTART: AtomicBool = AtomicBool::new(false);
const HUD_RESPAWN_COOLDOWN: Duration = Duration::from_secs(8);

pub struct HudAutostartGuard;

impl Drop for HudAutostartGuard {
    fn drop(&mut self) {
        HUD_SUPPRESS_AUTOSTART.store(false, Ordering::Release);
    }
}

pub fn suppress_hud_autostart() -> HudAutostartGuard {
    HUD_SUPPRESS_AUTOSTART.store(true, Ordering::Release);
    HudAutostartGuard
}

#[cfg(windows)]
const DWMWA_CLOAKED: u32 = 14;

#[cfg(windows)]
#[link(name = "dwmapi")]
extern "system" {
    fn DwmGetWindowAttribute(
        hwnd: isize,
        dw_attribute: u32,
        pv_attribute: *mut std::ffi::c_void,
        cb_attribute: u32,
    ) -> i32;
}

#[cfg(windows)]
pub fn is_window_cloaked(hwnd: windows::Win32::Foundation::HWND) -> bool {
    let mut cloaked: u32 = 0;
    let hr = unsafe {
        DwmGetWindowAttribute(
            hwnd.0 as isize,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast::<std::ffi::c_void>(),
            std::mem::size_of::<u32>() as u32,
        )
    };
    hr == 0 && cloaked != 0
}

#[cfg(windows)]
pub fn has_visible_antigravity_window() -> bool {
    use windows::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM, RECT};
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    };

    fn is_antigravity_pid(pid: u32) -> bool {
        unsafe {
            let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return false;
            };
            let mut buf = [0u16; 512];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                h,
                PROCESS_NAME_WIN32,
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok();
            let _ = CloseHandle(h);
            if !ok || len == 0 {
                return false;
            }
            let s = String::from_utf16_lossy(&buf[..len as usize]);
            s.rsplit('\\')
                .next()
                .unwrap_or("")
                .eq_ignore_ascii_case("antigravity.exe")
        }
    }

    unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let found = &mut *(lparam.0 as *mut bool);
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() || is_window_cloaked(hwnd) {
            return true.into();
        }
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_err()
            || (r.right - r.left) < 460
            || (r.bottom - r.top) < 280
        {
            return true.into();
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid != 0 && is_antigravity_pid(pid) {
            *found = true;
            return false.into();
        }
        true.into()
    }

    let mut found = false;
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut found as *mut bool as isize));
    }
    found
}

#[cfg(not(windows))]
pub fn has_visible_antigravity_window() -> bool {
    false
}

fn should_auto_respawn_hud(
    enabled: bool,
    running: bool,
    suppressed: bool,
    cooldown_ready: bool,
    ag_visible: bool,
) -> bool {
    enabled && !running && !suppressed && cooldown_ready && ag_visible
}

#[cfg(windows)]
pub const HUD_MUTEX_NAME: &str = "Local\\QuotaMatrixFloatingHudV1\0";
#[cfg(windows)]
pub const HUD_STOP_EVENT_NAME: &str = "Local\\QuotaMatrixFloatingHudStopV1\0";
#[cfg(windows)]
pub const HUD_WAKE_EVENT_NAME: &str = "Local\\QuotaMatrixFloatingHudWakeV1\0";

#[cfg(windows)]
pub fn is_hud_running() -> bool {
    use windows::core::w;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_ACCESS_RIGHTS};

    unsafe {
        if let Ok(h) = OpenMutexW(
            SYNCHRONIZATION_ACCESS_RIGHTS(0x0010_0000), // SYNCHRONIZE
            false,
            w!("Local\\QuotaMatrixFloatingHudV1"),
        ) {
            let _ = CloseHandle(h);
            return true;
        }
    }
    false
}

#[cfg(not(windows))]
pub fn is_hud_running() -> bool {
    false
}

#[cfg(windows)]
pub fn wake_hud() {
    let _ = signal_named_event(HUD_WAKE_EVENT_NAME);
}

#[cfg(not(windows))]
pub fn wake_hud() {}

#[cfg(windows)]
fn signal_named_event(name: &str) -> bool {
    use windows::core::PCSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenEventA, SetEvent, EVENT_MODIFY_STATE};

    unsafe {
        if let Ok(h) = OpenEventA(EVENT_MODIFY_STATE, false, PCSTR(name.as_ptr())) {
            let ok = SetEvent(h).is_ok();
            let _ = CloseHandle(h);
            return ok;
        }
    }
    false
}

#[cfg(windows)]
fn kill_stale_hud_pid() {
    use std::fs;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};

    let p = hud_pid_path();
    let Ok(raw) = fs::read_to_string(&p) else {
        return;
    };
    let Ok(v) = serde_json::from_str::<Value>(&raw) else {
        let _ = fs::remove_file(&p);
        return;
    };
    let pid = v.get("pid").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
    if pid > 0 && pid != std::process::id() {
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                let _ = TerminateProcess(h, 0);
                let _ = CloseHandle(h);
            }
        }
    }
    let _ = fs::remove_file(&p);
}

#[cfg(windows)]
pub fn start_hud(persist: bool) -> Value {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::Duration;

    if persist {
        if let Some(m) = json!({"hud_enabled": true, "hud_minimized": false}).as_object() {
            let _ = update_config(m);
        }
    }
    if is_hud_running() {
        let _ = signal_named_event(HUD_WAKE_EVENT_NAME);
        return json!({
            "ok": true,
            "running": true,
            "hud_enabled": true,
            "minimized": false,
            "supported": true,
            "message": "已展开并恢复右上角悬浮条"
        });
    }

    let Ok(exe) = std::env::current_exe() else {
        return json!({
            "ok": false,
            "running": false,
            "supported": true,
            "error": "无法定位 quota-matrix.exe 路径"
        });
    };

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    match Command::new(exe)
        .arg("--hud")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
        .spawn()
    {
        Ok(child) => {
            let pid = child.id();
            for _ in 0..20 {
                if is_hud_running() {
                    break;
                }
                thread::sleep(Duration::from_millis(25));
            }
            let running = is_hud_running();
            json!({
                "ok": true,
                "running": running,
                "hud_enabled": true,
                "minimized": false,
                "supported": true,
                "pid": pid,
                "message": "已开启 Antigravity 右上角贴靠悬浮条"
            })
        }
        Err(e) => json!({
            "ok": false,
            "running": false,
            "hud_enabled": false,
            "supported": true,
            "error": format!("启动悬浮条失败: {e}")
        }),
    }
}

#[cfg(not(windows))]
pub fn start_hud(_persist: bool) -> Value {
    json!({
        "ok": false,
        "running": false,
        "hud_enabled": false,
        "supported": false,
        "error": "原生贴靠悬浮条目前仅支持 Windows 平台"
    })
}

#[cfg(windows)]
pub fn stop_hud(persist: bool) -> Value {
    use std::thread;
    use std::time::Duration;

    if persist {
        if let Some(m) = json!({"hud_enabled": false, "hud_minimized": false}).as_object() {
            let _ = update_config(m);
        }
    }
    if is_hud_running() {
        let _ = signal_named_event(HUD_STOP_EVENT_NAME);
        for _ in 0..20 {
            if !is_hud_running() {
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
        if is_hud_running() {
            kill_stale_hud_pid();
            thread::sleep(Duration::from_millis(40));
        }
    } else {
        let _ = std::fs::remove_file(hud_pid_path());
    }
    let running = is_hud_running();
    json!({
        "ok": !running,
        "running": running,
        "hud_enabled": false,
        "minimized": false,
        "supported": true,
        "message": "已关闭并取消右上角悬浮条"
    })
}

#[cfg(not(windows))]
pub fn stop_hud(persist: bool) -> Value {
    if persist {
        if let Some(m) = json!({"hud_enabled": false, "hud_minimized": false}).as_object() {
            let _ = update_config(m);
        }
    }
    json!({
        "ok": true,
        "running": false,
        "hud_enabled": false,
        "supported": false,
        "message": "已关闭悬浮条配置"
    })
}

pub fn toggle_hud(enabled: Option<bool>) -> Value {
    let target = enabled.unwrap_or_else(|| !is_hud_running());
    if target {
        start_hud(true)
    } else {
        stop_hud(true)
    }
}

pub fn hud_status() -> Value {
    let st = load_state();
    let cfg = st.get("config");
    let running = is_hud_running();
    let hud_enabled = cfg
        .and_then(|c| c.get("hud_enabled"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let minimized = running
        && cfg
            .and_then(|c| c.get("hud_minimized"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
    let offset_right = cfg
        .and_then(|c| c.get("hud_offset_right"))
        .and_then(|v| v.as_i64())
        .unwrap_or(248);
    let offset_top = cfg
        .and_then(|c| c.get("hud_offset_top"))
        .and_then(|v| v.as_i64())
        .unwrap_or(5);
    json!({
        "running": running,
        "hud_enabled": hud_enabled,
        "minimized": minimized,
        "supported": cfg!(windows),
        "offset_right": offset_right,
        "offset_top": offset_top
    })
}

pub fn maybe_autostart_hud() {
    #[cfg(windows)]
    {
        let st = load_state();
        let enabled = st
            .get("config")
            .and_then(|c| c.get("hud_enabled"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if enabled && !is_hud_running() {
            let _ = start_hud(false);
        }
    }
}

pub fn maybe_respawn_hud(last_attempt: &mut Option<Instant>, ignore_cooldown: bool) {
    #[cfg(windows)]
    {
        if HUD_SUPPRESS_AUTOSTART.load(Ordering::Acquire) {
            return;
        }
        let st = load_state_arc();
        let enabled = st
            .get("config")
            .and_then(|c| c.get("hud_enabled"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if !enabled {
            return;
        }
        let running = is_hud_running();
        if running {
            return;
        }
        let cooldown_ready = ignore_cooldown
            || last_attempt
                .map(|t| t.elapsed() >= HUD_RESPAWN_COOLDOWN)
                .unwrap_or(true);
        if !cooldown_ready {
            return;
        }
        let ag_visible = has_visible_antigravity_window();
        if should_auto_respawn_hud(enabled, running, false, cooldown_ready, ag_visible) {
            *last_attempt = Some(Instant::now());
            let _ = start_hud(false);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (last_attempt, ignore_cooldown);
    }
}

#[cfg(test)]
mod tests {
    use super::should_auto_respawn_hud;

    #[test]
    fn test_should_auto_respawn_hud() {
        assert!(should_auto_respawn_hud(true, false, false, true, true));
        assert!(!should_auto_respawn_hud(false, false, false, true, true));
        assert!(!should_auto_respawn_hud(true, true, false, true, true));
        assert!(!should_auto_respawn_hud(true, false, true, true, true));
        assert!(!should_auto_respawn_hud(true, false, false, false, true));
        assert!(!should_auto_respawn_hud(true, false, false, true, false));
    }
}
