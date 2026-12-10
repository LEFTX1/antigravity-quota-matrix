use crate::hud_data::hud_pid_path;
use crate::storage::{load_state, update_config};
use serde_json::{json, Value};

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
