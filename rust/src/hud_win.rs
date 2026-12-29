#![cfg(windows)]

use crate::constants::{
    ACTIVE_TRANSCRIPT_WINDOW_SEC, HUD_FALLBACK_STAGGER_SEC, WORKER_HEARTBEAT_SEC,
};
use crate::core::{
    needs_reset_crossing_poll, should_trigger_active_poll, tick, tick_active_poll, tick_reset_check,
};
use crate::hud_ctl::{
    is_window_cloaked, wake_hud, HUD_MUTEX_NAME, HUD_STOP_EVENT_NAME, HUD_WAKE_EVENT_NAME,
};
use crate::hud_data::{
    build_sample_hud_snapshot, collect_hud_snapshot_with_uia, fmt_duration_zh, fmt_pct_opt,
    fmt_tokens_compact, hud_pid_path, resolve_main_cid_from_window_title, HudSnapshot,
};
use crate::storage::{load_state_arc, now_epoch, read_notify_port, update_config};
use crate::token_log::has_recent_transcript_activity;
use crate::uia_probe::{
    antigravity_app_storage_path, build_probe_from_app_storage, classify_cursor_zone, AgPaneRect,
    AgUiProbe, AppStorageCache, PaneZone, UiaMonitor, WM_HUD_UIA_UPDATED,
};
use serde_json::json;
use std::cell::RefCell;
use std::collections::HashMap;
use std::f32::consts::PI;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use windows::core::{w, HSTRING, PCSTR, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, COLORREF, ERROR_ALREADY_EXISTS, GENERIC_WRITE, GetLastError, HANDLE, HWND, LPARAM,
    LRESULT, POINT, RECT, SIZE, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_PIXEL_FORMAT,
    D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1RenderTarget, ID2D1SolidColorBrush, ID2D1StrokeStyle,
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_CAP_STYLE_ROUND,
    D2D1_DASH_STYLE_SOLID, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_LINE_JOIN_ROUND, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
    D2D1_STROKE_STYLE_PROPERTIES, D2D1_SWEEP_DIRECTION_CLOCKWISE,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppPBGRA, IWICBitmap,
    IWICImagingFactory, WICBitmapCacheOnLoad, WICBitmapEncoderNoCache, WICBitmapLockRead, WICRect,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    CreateEventA, CreateMutexA, OpenProcess, QueryFullProcessImageNameW, ResetEvent,
    WaitForSingleObject, INFINITE, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EnumWindows, GetClientRect,
    GetCursorPos, GetForegroundWindow, GetLayeredWindowAttributes, GetWindow, GetWindowLongW,
    GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, HWND_TOPMOST, IDC_ARROW, IDC_HAND,
    IDC_SIZEALL, IsIconic, IsWindowVisible, KillTimer, LoadCursorW, MsgWaitForMultipleObjects,
    PeekMessageW, PostMessageW, PostQuitMessage, RegisterClassW, SetCursor, SetTimer,
    SetWindowPos, ShowWindow, TranslateMessage, UpdateLayeredWindow, EVENT_OBJECT_DESTROY,
    EVENT_OBJECT_HIDE, EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_SHOW,
    EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART,
    EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZESTART, GWL_EXSTYLE, GW_HWNDPREV,
    LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, MSG, OBJID_WINDOW, PM_REMOVE, QS_ALLINPUT,
    SWP_NOACTIVATE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, ULW_ALPHA, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS, WM_APP, WM_DESTROY, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_QUIT, WM_RBUTTONUP, WM_SETCURSOR, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

const DWMWA_EXTENDED_FRAME_BOUNDS: u32 = 9;
const OCCLUDER_MIN_ALPHA: u8 = 10;

#[link(name = "dwmapi")]
extern "system" {
    fn DwmGetWindowAttribute(
        hwnd: isize,
        dw_attribute: u32,
        pv_attribute: *mut std::ffi::c_void,
        cb_attribute: u32,
    ) -> i32;
}

const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
const WM_HUD_WIN_EVENT: u32 = WM_APP + 18;

// Lock-free coalescing state for SetWinEventHook callbacks (avoids RefCell re-entrancy)
static WIN_EVENT_HUD_HWND: AtomicIsize = AtomicIsize::new(0);
static WIN_EVENT_AG_HWND: AtomicIsize = AtomicIsize::new(0);
static WIN_EVENT_PENDING: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn hud_win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _id_event_thread: u32,
    _dwms_event_time: u32,
) {
    let hud_raw = WIN_EVENT_HUD_HWND.load(Ordering::Relaxed);
    if hud_raw == 0 {
        return;
    }
    let relevant = match event {
        EVENT_SYSTEM_FOREGROUND
        | EVENT_SYSTEM_MOVESIZESTART
        | EVENT_SYSTEM_MOVESIZEEND
        | EVENT_SYSTEM_MINIMIZESTART
        | EVENT_SYSTEM_MINIMIZEEND => true,
        EVENT_OBJECT_LOCATIONCHANGE | EVENT_OBJECT_NAMECHANGE => {
            if id_object != OBJID_WINDOW.0 || id_child != 0 {
                false
            } else {
                let ag_raw = WIN_EVENT_AG_HWND.load(Ordering::Relaxed);
                ag_raw == 0 || (hwnd.0 as isize) == ag_raw
            }
        }
        EVENT_OBJECT_SHOW | EVENT_OBJECT_HIDE | EVENT_OBJECT_DESTROY => {
            id_object == OBJID_WINDOW.0 && id_child == 0
        }
        _ => false,
    };
    if !relevant {
        return;
    }
    if !WIN_EVENT_PENDING.swap(true, Ordering::AcqRel) {
        let _ = PostMessageW(
            HWND(hud_raw as *mut std::ffi::c_void),
            WM_HUD_WIN_EVENT,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

const PAD: f32 = 8.0; // Outer drop-shadow margin (DIPs)
const PILL_H: f32 = 30.0;
const MINI_W: f32 = 44.0;
const MINI_H: f32 = 16.0;
const CARD_W: f32 = 496.0;
const CARD_H: f32 = 544.0;
const CARD_GAP: f32 = 6.0;

const PILL_ITEM_KEYS: [&str; 7] = ["q5", "q1", "ctx", "tps", "io", "eta", "next"];
const PILL_ITEM_LABELS: [&str; 7] = ["5h", "1w", "上下文", "速度", "Token", "ETA", "备用"];
const AG_ABSENT_EXIT_SEC: u64 = 45;
const DEFAULT_HUD_OFFSET_RIGHT: i32 = 248;
const DEFAULT_HUD_OFFSET_TOP: i32 = 5;

const TIMER_TRACK_ID: usize = 1;
const TIMER_DATA_ID: usize = 2;
const TIMER_HOVER_ID: usize = 3;
const HOVER_POLL_INTERVAL_MS: u32 = 100;
const STORAGE_CHECK_INTERVAL: Duration = Duration::from_millis(500);
const PID_CACHE_TTL: Duration = Duration::from_secs(45);
const PID_CACHE_EMPTY_TTL: Duration = Duration::from_secs(5);
const PID_CACHE_MAX_ENTRIES: usize = 256;
const ENUM_FALLBACK_INTERVAL: Duration = Duration::from_secs(15);

struct PidExeCache {
    entries: HashMap<u32, (String, Instant)>,
    ttl: Duration,
    empty_ttl: Duration,
    max_entries: usize,
}

impl PidExeCache {
    fn new(ttl: Duration, empty_ttl: Duration, max_entries: usize) -> Self {
        Self {
            entries: HashMap::with_capacity(64),
            ttl,
            empty_ttl,
            max_entries,
        }
    }

    fn get_or_fetch<F>(&mut self, pid: u32, now: Instant, fetch: F) -> String
    where
        F: FnOnce(u32) -> String,
    {
        if let Some((ref name, ts)) = self.entries.get(&pid) {
            let max_age = if name.is_empty() {
                self.empty_ttl
            } else {
                self.ttl
            };
            if now.saturating_duration_since(*ts) < max_age {
                return name.clone();
            }
        }
        let name = fetch(pid);
        if self.entries.len() >= self.max_entries {
            self.entries.retain(|_, (n, ts)| {
                let max_age = if n.is_empty() {
                    self.empty_ttl
                } else {
                    self.ttl
                };
                now.saturating_duration_since(*ts) < max_age
            });
            if self.entries.len() >= self.max_entries {
                self.entries.clear();
            }
        }
        self.entries.insert(pid, (name.clone(), now));
        name
    }
}

fn should_run_hover_timer(
    visible: bool,
    ag_fg: bool,
    minimized: bool,
    dragging: bool,
    side_follow: bool,
    has_side_pane: bool,
) -> bool {
    visible && ag_fg && !minimized && !dragging && side_follow && has_side_pane
}

fn window_client_box_screen(hwnd: HWND) -> Option<AgPaneRect> {
    let mut rc = RECT::default();
    let mut origin = POINT::default();
    unsafe {
        if GetClientRect(hwnd, &mut rc).is_err() || !ClientToScreen(hwnd, &mut origin).as_bool() {
            return None;
        }
    }
    let w = rc.right - rc.left;
    let h = rc.bottom - rc.top;
    if w < 200 || h < 160 {
        return None;
    }
    Some(AgPaneRect {
        left: origin.x,
        top: origin.y,
        right: origin.x + w,
        bottom: origin.y + h,
    })
}

fn desired_track_interval_ms(
    has_ag: bool,
    ag_fg: bool,
    dragging: bool,
    recent_rect_change: bool,
    expanded: bool,
    event_hook_active: bool,
) -> u32 {
    if dragging {
        33
    } else if expanded {
        120
    } else if recent_rect_change && !event_hook_active {
        33
    } else if event_hook_active {
        // SetWinEventHook handles foreground/move/resize/minimize/title changes with <1ms latency;
        // timer is only a low-frequency safety heartbeat for rare Z-order occlusion changes.
        if has_ag && ag_fg {
            1500
        } else {
            2500
        }
    } else if has_ag && ag_fg {
        120
    } else if has_ag {
        400
    } else {
        800
    }
}

fn desired_data_interval_ms(visible: bool, ag_fg: bool, is_running: bool, expanded: bool) -> u32 {
    if !visible && !expanded {
        10_000
    } else if is_running || expanded {
        2_500
    } else if ag_fg {
        5_000
    } else {
        10_000
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum HitId {
    None,
    DragGrip,
    PillToggle,
    MiniRestore,
    BtnRefresh,
    BtnHideHud,
    BtnCollapse,
    BtnCtxScale500k,
    BtnCtxScale1m,
    ConvScopeMain,
    ConvScopeSide,
    ConvSidePrev,
    ConvSideNext,
    BtnPillItem(usize),
    BtnSideFollow,
    Tab(usize),
}

#[derive(Clone, Copy)]
struct HitBox {
    id: HitId,
    rect: D2D_RECT_F,
}

#[allow(dead_code)]
#[derive(Clone, Copy)]
struct Palette {
    pill_bg: D2D1_COLOR_F,
    card_bg: D2D1_COLOR_F,
    sub_bg: D2D1_COLOR_F,
    elev_bg: D2D1_COLOR_F,
    border: D2D1_COLOR_F,
    border_hi: D2D1_COLOR_F,
    hairline: D2D1_COLOR_F,
    fg: D2D1_COLOR_F,
    fg_muted: D2D1_COLOR_F,
    fg_dim: D2D1_COLOR_F,
    ok: D2D1_COLOR_F,
    ok_bg: D2D1_COLOR_F,
    warn: D2D1_COLOR_F,
    warn_bg: D2D1_COLOR_F,
    danger: D2D1_COLOR_F,
    danger_bg: D2D1_COLOR_F,
    blue: D2D1_COLOR_F,
    blue_bg: D2D1_COLOR_F,
    purple: D2D1_COLOR_F,
    purple_bg: D2D1_COLOR_F,
    accent: D2D1_COLOR_F,
    shadow: D2D1_COLOR_F,
}

fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: (r as f32) / 255.0,
        g: (g as f32) / 255.0,
        b: (b as f32) / 255.0,
        a,
    }
}

fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            pill_bg: rgba(25, 27, 31, 0.96),
            card_bg: rgba(24, 25, 29, 0.98),
            sub_bg: rgba(34, 36, 42, 0.95),
            elev_bg: rgba(46, 49, 57, 0.95),
            border: rgba(66, 70, 82, 0.92),
            border_hi: rgba(98, 106, 124, 0.95),
            hairline: rgba(255, 255, 255, 0.08),
            fg: rgba(242, 244, 248, 1.0),
            fg_muted: rgba(168, 174, 188, 1.0),
            fg_dim: rgba(122, 128, 142, 1.0),
            ok: rgba(74, 222, 128, 1.0),
            ok_bg: rgba(74, 222, 128, 0.16),
            warn: rgba(245, 193, 78, 1.0),
            warn_bg: rgba(245, 193, 78, 0.17),
            danger: rgba(248, 113, 113, 1.0),
            danger_bg: rgba(248, 113, 113, 0.17),
            blue: rgba(96, 165, 250, 1.0),
            blue_bg: rgba(96, 165, 250, 0.18),
            purple: rgba(167, 139, 250, 1.0),
            purple_bg: rgba(167, 139, 250, 0.18),
            accent: rgba(217, 119, 87, 1.0),
            shadow: rgba(0, 0, 0, 0.36),
        }
    } else {
        Palette {
            pill_bg: rgba(252, 251, 247, 0.97),
            card_bg: rgba(252, 251, 247, 0.99),
            sub_bg: rgba(243, 240, 232, 0.98),
            elev_bg: rgba(232, 228, 218, 0.98),
            border: rgba(210, 205, 192, 0.95),
            border_hi: rgba(176, 170, 155, 0.98),
            hairline: rgba(24, 23, 21, 0.08),
            fg: rgba(24, 24, 27, 1.0),
            fg_muted: rgba(92, 92, 102, 1.0),
            fg_dim: rgba(134, 134, 144, 1.0),
            ok: rgba(22, 155, 82, 1.0),
            ok_bg: rgba(22, 155, 82, 0.13),
            warn: rgba(196, 130, 16, 1.0),
            warn_bg: rgba(196, 130, 16, 0.14),
            danger: rgba(216, 56, 48, 1.0),
            danger_bg: rgba(216, 56, 48, 0.13),
            blue: rgba(37, 99, 235, 1.0),
            blue_bg: rgba(37, 99, 235, 0.13),
            purple: rgba(124, 58, 237, 1.0),
            purple_bg: rgba(124, 58, 237, 0.13),
            accent: rgba(198, 97, 63, 1.0),
            shadow: rgba(24, 23, 21, 0.18),
        }
    }
}

#[allow(dead_code)]
struct Gfx {
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    wic: IWICImagingFactory,
    round_stroke: ID2D1StrokeStyle,
    f_xs: IDWriteTextFormat,
    f_sm: IDWriteTextFormat,
    f_sm_b: IDWriteTextFormat,
    f_md: IDWriteTextFormat,
    f_md_b: IDWriteTextFormat,
    f_lg_b: IDWriteTextFormat,
    f_xl_b: IDWriteTextFormat,
    f_mono_b: IDWriteTextFormat,
    f_mono_sm: IDWriteTextFormat,
}

impl Gfx {
    fn new() -> windows::core::Result<Self> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let stroke_props = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                miterLimit: 10.0,
                dashStyle: D2D1_DASH_STYLE_SOLID,
                dashOffset: 0.0,
            };
            let round_stroke = d2d.CreateStrokeStyle(&stroke_props, None)?;
            let mk_font = |fam: PCWSTR,
                           size: f32,
                           weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT|
             -> windows::core::Result<IDWriteTextFormat> {
                let fmt = dwrite.CreateTextFormat(
                    fam,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("zh-CN"),
                )?;
                let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                let trim = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                if let Ok(ellipsis) = dwrite.CreateEllipsisTrimmingSign(&fmt) {
                    let _ = fmt.SetTrimming(&trim, &ellipsis);
                }
                Ok(fmt)
            };
            let ui = w!("Microsoft YaHei UI");
            let mono = w!("Cascadia Mono");
            Ok(Self {
                f_xs: mk_font(ui, 10.5, DWRITE_FONT_WEIGHT_MEDIUM)?,
                f_sm: mk_font(ui, 11.5, DWRITE_FONT_WEIGHT_NORMAL)?,
                f_sm_b: mk_font(ui, 11.5, DWRITE_FONT_WEIGHT_BOLD)?,
                f_md: mk_font(ui, 12.5, DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
                f_md_b: mk_font(ui, 13.0, DWRITE_FONT_WEIGHT_BOLD)?,
                f_lg_b: mk_font(ui, 14.5, DWRITE_FONT_WEIGHT_BOLD)?,
                f_xl_b: mk_font(ui, 22.0, DWRITE_FONT_WEIGHT_BOLD)?,
                f_mono_b: mk_font(mono, 12.0, DWRITE_FONT_WEIGHT_BOLD)?,
                f_mono_sm: mk_font(mono, 10.8, DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
                d2d,
                dwrite,
                wic,
                round_stroke,
            })
        }
    }
}

fn rrect(l: f32, t: f32, r: f32, b: f32, rad: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: l,
            top: t,
            right: r,
            bottom: b,
        },
        radiusX: rad,
        radiusY: rad,
    }
}

fn rectf(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: l,
        top: t,
        right: r,
        bottom: b,
    }
}

fn pt(x: f32, y: f32) -> D2D_POINT_2F {
    D2D_POINT_2F { x, y }
}

fn draw_text(
    rt: &ID2D1RenderTarget,
    fmt: &IDWriteTextFormat,
    text: &str,
    rc: D2D_RECT_F,
    brush: &ID2D1SolidColorBrush,
    h_align: i32, // -1 left, 0 center, 1 right
    v_center: bool,
) {
    unsafe {
        let _ = fmt.SetTextAlignment(match h_align {
            0 => DWRITE_TEXT_ALIGNMENT_CENTER,
            1 => DWRITE_TEXT_ALIGNMENT_TRAILING,
            _ => DWRITE_TEXT_ALIGNMENT_LEADING,
        });
        let _ = fmt.SetParagraphAlignment(if v_center {
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER
        } else {
            DWRITE_PARAGRAPH_ALIGNMENT_NEAR
        });
        let wide: Vec<u16> = text.encode_utf16().collect();
        rt.DrawText(
            &wide,
            fmt,
            &rc,
            brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}

fn draw_ring(
    gfx: &Gfx,
    rt: &ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    radius: f32,
    stroke_w: f32,
    frac: f32,
    track_col: D2D1_COLOR_F,
    fill_col: D2D1_COLOR_F,
) {
    unsafe {
        let Ok(track_b) = rt.CreateSolidColorBrush(&track_col, None) else {
            return;
        };
        let Ok(fill_b) = rt.CreateSolidColorBrush(&fill_col, None) else {
            return;
        };
        let ellipse = windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
            point: pt(cx, cy),
            radiusX: radius,
            radiusY: radius,
        };
        rt.DrawEllipse(&ellipse, &track_b, stroke_w, None);
        let f = frac.clamp(0.0, 1.0);
        if f >= 0.995 {
            rt.DrawEllipse(&ellipse, &fill_b, stroke_w, None);
            return;
        }
        if f <= 0.005 {
            return;
        }
        let start_angle = -PI * 0.5;
        let end_angle = start_angle + f * 2.0 * PI;
        let p0 = pt(
            cx + radius * start_angle.cos(),
            cy + radius * start_angle.sin(),
        );
        let p1 = pt(cx + radius * end_angle.cos(), cy + radius * end_angle.sin());
        if let Ok(geo) = gfx.d2d.CreatePathGeometry() {
            if let Ok(sink) = geo.Open() {
                sink.BeginFigure(p0, D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: p1,
                    size: D2D_SIZE_F {
                        width: radius,
                        height: radius,
                    },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: if f > 0.5 {
                        D2D1_ARC_SIZE_LARGE
                    } else {
                        D2D1_ARC_SIZE_SMALL
                    },
                });
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                let _ = sink.Close();
                rt.DrawGeometry(&geo, &fill_b, stroke_w, &gfx.round_stroke);
            }
        }
    }
}

fn draw_badge(
    rt: &ID2D1RenderTarget,
    fmt: &IDWriteTextFormat,
    text: &str,
    rc: D2D_RECT_F,
    bg: D2D1_COLOR_F,
    fg: D2D1_COLOR_F,
    border: Option<D2D1_COLOR_F>,
    rad: f32,
) {
    unsafe {
        if let Ok(b) = rt.CreateSolidColorBrush(&bg, None) {
            rt.FillRoundedRectangle(&rrect(rc.left, rc.top, rc.right, rc.bottom, rad), &b);
        }
        if let Some(bc) = border {
            if let Ok(bb) = rt.CreateSolidColorBrush(&bc, None) {
                rt.DrawRoundedRectangle(
                    &rrect(rc.left + 0.5, rc.top + 0.5, rc.right - 0.5, rc.bottom - 0.5, rad),
                    &bb,
                    1.0,
                    None,
                );
            }
        }
        if let Ok(fb) = rt.CreateSolidColorBrush(&fg, None) {
            draw_text(rt, fmt, text, rc, &fb, 0, true);
        }
    }
}

fn draw_progress_bar(
    rt: &ID2D1RenderTarget,
    rc: D2D_RECT_F,
    frac: f32,
    track: D2D1_COLOR_F,
    fill: D2D1_COLOR_F,
    redline_5pct: Option<D2D1_COLOR_F>,
) {
    unsafe {
        let h = rc.bottom - rc.top;
        let rad = h * 0.5;
        if let Ok(tb) = rt.CreateSolidColorBrush(&track, None) {
            rt.FillRoundedRectangle(&rrect(rc.left, rc.top, rc.right, rc.bottom, rad), &tb);
        }
        let f = frac.clamp(0.0, 1.0);
        let w = (rc.right - rc.left) * f;
        if w > 1.5 {
            if let Ok(fb) = rt.CreateSolidColorBrush(&fill, None) {
                rt.FillRoundedRectangle(
                    &rrect(rc.left, rc.top, (rc.left + w).min(rc.right), rc.bottom, rad),
                    &fb,
                );
            }
        }
        if let Some(rc_col) = redline_5pct {
            let rx = rc.left + (rc.right - rc.left) * 0.05;
            if let Ok(rb) = rt.CreateSolidColorBrush(&rc_col, None) {
                rt.DrawLine(pt(rx, rc.top - 1.0), pt(rx, rc.bottom + 1.0), &rb, 1.5, None);
            }
        }
    }
}

fn quota_color(frac: Option<f64>, week_locked: bool, is_1w: bool, pal: &Palette) -> D2D1_COLOR_F {
    if week_locked {
        return pal.danger;
    }
    let Some(f) = frac else {
        return pal.fg_dim;
    };
    if is_1w {
        if f <= 0.05 {
            pal.danger
        } else if f < 0.5 {
            pal.warn
        } else {
            pal.ok
        }
    } else if f < 0.2 {
        pal.danger
    } else if f < 0.5 {
        pal.warn
    } else {
        pal.ok
    }
}

fn ctx_color(pct: f64, pal: &Palette) -> D2D1_COLOR_F {
    if pct >= 82.0 {
        pal.danger
    } else if pct >= 60.0 {
        pal.warn
    } else {
        pal.blue
    }
}

fn mono_b_advance(s: &str) -> f32 {
    s.chars()
        .map(|c| if c.is_ascii() { 6.9 } else { 12.2 })
        .sum::<f32>()
}

fn mono_sm_advance(s: &str) -> f32 {
    s.chars()
        .map(|c| {
            if c == '↑' || c == '↓' {
                7.6
            } else if c.is_ascii() {
                6.1
            } else {
                10.8
            }
        })
        .sum::<f32>()
}

struct ConvPillParts {
    ctx_pct: f64,
    ctx_txt: String,
    tps: f64,
    tps_txt: String,
    io_txt: String,
    ctx_w: f32,
    tps_w: f32,
    io_w: f32,
}

fn measure_conv_parts(c: &crate::hud_data::HudConv, show_ctx_label: bool) -> ConvPillParts {
    let ctx_txt = if c.ctx_pct >= 99.95 {
        "100%".to_string()
    } else {
        format!("{:.1}%", c.ctx_pct)
    };
    let tps_txt = if c.latest_tps > 0.0 {
        if c.latest_tps >= 1000.0 {
            format!("{:.0}", c.latest_tps)
        } else {
            format!("{:.1}", c.latest_tps)
        }
    } else {
        "—".to_string()
    };
    let io_txt = if c.sum_total > 0 {
        format!(
            "↑{} ↓{}",
            fmt_tokens_compact(c.sum_input + c.sum_cache_read),
            fmt_tokens_compact(c.sum_output)
        )
    } else {
        "0 tok".to_string()
    };
    let ctx_w = 21.5 + mono_b_advance(&ctx_txt) + if show_ctx_label { 19.0 } else { 4.0 };
    let tps_w = (2.0 + mono_b_advance(&tps_txt) + 2.5 + 27.5).max(46.0);
    let io_w = (2.0 + mono_sm_advance(&io_txt) + 4.0).max(46.0);
    ConvPillParts {
        ctx_pct: c.ctx_pct,
        ctx_txt,
        tps: c.latest_tps,
        tps_txt,
        io_txt,
        ctx_w,
        tps_w,
        io_w,
    }
}

struct PillMetrics {
    show_q5: bool,
    show_q1: bool,
    show_ctx: bool,
    show_tps: bool,
    show_io: bool,
    show_eta: bool,
    show_next: bool,
    show_scope_tag: bool,
    is_side_active: bool,
    scope_tag_txt: String,
    scope_tag_w: f32,
    q5_txt: String,
    q1_txt: String,
    eta_txt: String,
    next_txt: String,
    q5_w: f32,
    q1_w: f32,
    eta_w: f32,
    next_w: f32,
    conv: ConvPillParts,
    total_w: f32,
}

fn active_side_conv(snap: &HudSnapshot, side_idx: usize) -> Option<(&crate::hud_data::HudConv, usize)> {
    if snap.sides.is_empty() {
        return None;
    }
    let idx = side_idx.min(snap.sides.len() - 1);
    Some((&snap.sides[idx], idx))
}

fn active_target_conv(snap: &HudSnapshot, conv_scope: usize) -> (&crate::hud_data::HudConv, usize) {
    if conv_scope == 0 || snap.sides.is_empty() {
        (&snap.conv, 0)
    } else {
        let idx = (conv_scope - 1).min(snap.sides.len() - 1);
        (&snap.sides[idx], idx + 1)
    }
}

fn compute_pill_metrics(snap: &HudSnapshot, conv_scope: usize) -> PillMetrics {
    let (target_conv, eff_scope) = active_target_conv(snap, conv_scope);
    let show_q5 = snap.has_pill_item("q5");
    let show_q1 = snap.has_pill_item("q1");
    let idle_conv = target_conv.ctx_used <= 0 && target_conv.ctx_pct <= 0.05 && target_conv.latest_tps <= 0.0;
    let show_ctx = snap.has_pill_item("ctx") && !(snap.compact_idle && idle_conv);
    let show_tps = snap.has_pill_item("tps") && !(snap.compact_idle && target_conv.latest_tps <= 0.0);
    let show_io = snap.has_pill_item("io") && !(snap.compact_idle && target_conv.sum_total <= 0);
    let eta_txt = if !snap.quota.week_locked && snap.quota.eta_deplete_ms.unwrap_or(0) > snap.now_ms {
        let mins = ((snap.quota.eta_deplete_ms.unwrap_or(0) - snap.now_ms) / 60_000).max(1);
        if mins >= 60 {
            format!("{}h{}m", mins / 60, mins % 60)
        } else {
            format!("{mins}m")
        }
    } else {
        String::new()
    };
    let show_eta = snap.has_pill_item("eta") && !eta_txt.is_empty();
    let next_raw = snap.quota.recommended_name.trim();
    let next_txt = if !next_raw.is_empty() && next_raw != snap.quota.account_name {
        let short: String = next_raw.chars().take(10).collect();
        format!("→{short}")
    } else {
        String::new()
    };
    let show_next = snap.has_pill_item("next") && !next_txt.is_empty();
    let eta_w = if show_eta { 26.0 + mono_sm_advance(&eta_txt) } else { 0.0 };
    let next_w = if show_next { 8.0 + mono_sm_advance(&next_txt) } else { 0.0 };
    let is_side_active = eff_scope > 0;
    let show_scope_tag =
        is_side_active || (snap.side_follow && !snap.sides.is_empty() && (show_ctx || show_tps || show_io));
    let scope_tag_txt = if is_side_active {
        "侧".to_string()
    } else {
        "主".to_string()
    };
    let scope_tag_w = 22.0f32;

    let is_unsynced =
        !snap.quota.connected && snap.quota.frac_5h.is_none() && snap.quota.frac_1w.is_none();
    let q5_txt = if is_unsynced {
        if snap.quota.agy_has_update {
            "需更新".to_string()
        } else {
            "未同步".to_string()
        }
    } else if snap.quota.week_locked {
        "周限".to_string()
    } else {
        fmt_pct_opt(snap.quota.frac_5h)
    };
    let q1_txt = fmt_pct_opt(snap.quota.frac_1w);
    let hide_5h_suffix = snap.quota.week_locked || is_unsynced;
    let q5_w = 21.5 + mono_b_advance(&q5_txt) + if hide_5h_suffix { 4.0 } else { 16.5 };
    let q1_w = 21.5 + mono_b_advance(&q1_txt) + 17.5;

    let conv = measure_conv_parts(target_conv, true);

    let mut x = 18.0f32; // drag grip
    let mut has_prev = false;

    if show_q5 {
        x += q5_w;
        has_prev = true;
    }
    if show_q1 {
        if show_q5 {
            x += 7.0;
        }
        x += q1_w;
        has_prev = true;
    }
    if show_eta {
        if has_prev {
            x += 9.0;
        }
        x += eta_w;
        has_prev = true;
    }
    if show_next {
        if has_prev {
            x += 9.0;
        }
        x += next_w;
        has_prev = true;
    }
    if show_scope_tag {
        if has_prev {
            x += 12.0;
        }
        x += scope_tag_w + 5.0;
        has_prev = false;
    }
    if show_ctx {
        if has_prev {
            x += 12.0;
        }
        x += conv.ctx_w;
        has_prev = true;
    }
    if show_tps {
        if has_prev {
            x += 11.0;
        }
        x += conv.tps_w;
        has_prev = true;
    }
    if show_io {
        if has_prev {
            x += 11.0;
        }
        x += conv.io_w;
    }
    x += 21.0; // chevron + right pad

    PillMetrics {
        show_q5,
        show_q1,
        show_ctx,
        show_tps,
        show_io,
        show_eta,
        show_next,
        show_scope_tag,
        is_side_active,
        scope_tag_txt,
        scope_tag_w,
        q5_txt,
        q1_txt,
        eta_txt,
        next_txt,
        q5_w,
        q1_w,
        eta_w,
        next_w,
        conv,
        total_w: x.ceil(),
    }
}

fn canvas_size_dips(snap: &HudSnapshot, expanded: bool, minimized: bool, conv_scope: usize) -> (f32, f32) {
    if minimized {
        return (MINI_W + PAD * 2.0, MINI_H + PAD);
    }
    let pill_w = compute_pill_metrics(snap, conv_scope).total_w;
    if expanded {
        (CARD_W.max(pill_w) + PAD * 2.0, PAD + PILL_H + CARD_GAP + CARD_H + PAD)
    } else {
        (pill_w + PAD * 2.0, PILL_H + PAD * 2.0)
    }
}

fn render_hud_bitmap(
    gfx: &Gfx,
    snap: &HudSnapshot,
    expanded: bool,
    minimized: bool,
    active_tab: usize,
    conv_scope: usize,
    hover: HitId,
    refreshing: bool,
    dpi: f32,
) -> windows::core::Result<(IWICBitmap, u32, u32, Vec<HitBox>)> {
    let pm = compute_pill_metrics(snap, conv_scope);
    let (w_dip, h_dip) = canvas_size_dips(snap, expanded, minimized, conv_scope);
    let scale = dpi / 96.0;
    let w_px = (w_dip * scale).round().max(1.0) as u32;
    let h_px = (h_dip * scale).round().max(1.0) as u32;
    let pal = palette(snap.theme_dark);
    let mut hits: Vec<HitBox> = Vec::with_capacity(20);

    unsafe {
        let bmp = gfx.wic.CreateBitmap(
            w_px,
            h_px,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapCacheOnLoad,
        )?;
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: dpi,
            dpiY: dpi,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let rt: ID2D1RenderTarget = gfx.d2d.CreateWicBitmapRenderTarget(&bmp, &props)?;
        rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        }));

        let b_fg = rt.CreateSolidColorBrush(&pal.fg, None)?;
        let b_muted = rt.CreateSolidColorBrush(&pal.fg_muted, None)?;
        let b_dim = rt.CreateSolidColorBrush(&pal.fg_dim, None)?;
        let b_border = rt.CreateSolidColorBrush(&pal.border, None)?;
        let b_border_hi = rt.CreateSolidColorBrush(&pal.border_hi, None)?;
        let b_hair = rt.CreateSolidColorBrush(&pal.hairline, None)?;
        let b_shadow = rt.CreateSolidColorBrush(&pal.shadow, None)?;

        // ── 0. Minimized Top-Edge Mini Triangle Tab ──────────────────────────
        if minimized {
            let l = PAD;
            let r = l + MINI_W;
            let b = MINI_H;
            let is_hov = hover == HitId::MiniRestore;
            hits.push(HitBox {
                id: HitId::MiniRestore,
                rect: rectf(l, 0.0, r, b),
            });

            // Soft shadow + top-docked half-pill (flat top edge, rounded bottom corners)
            rt.FillRoundedRectangle(&rrect(l, -5.0, r, b + 2.5, 7.5), &b_shadow);
            let tab_bg_col = if is_hov { pal.elev_bg } else { pal.pill_bg };
            let b_tab = rt.CreateSolidColorBrush(&tab_bg_col, None)?;
            rt.FillRoundedRectangle(&rrect(l, -7.0, r, b, 7.0), &b_tab);
            rt.DrawRoundedRectangle(
                &rrect(l + 0.5, -7.0, r - 0.5, b - 0.5, 7.0),
                if is_hov { &b_border_hi } else { &b_border },
                1.0,
                None,
            );

            // Tiny live health dot on left (quota + context urgency)
            let dot_col = if snap.quota.week_locked || snap.conv.ctx_pct >= 82.0 {
                pal.danger
            } else if snap.conv.ctx_pct >= 60.0
                || snap.quota.frac_5h.unwrap_or(1.0) < 0.5
                || snap.quota.frac_1w.unwrap_or(1.0) < 0.5
            {
                pal.warn
            } else {
                pal.ok
            };
            if let Ok(db) = rt.CreateSolidColorBrush(&dot_col, None) {
                rt.FillEllipse(
                    &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                        point: pt(l + 13.0, b * 0.5),
                        radiusX: 2.5,
                        radiusY: 2.5,
                    },
                    &db,
                );
            }

            // Crisp vector downward triangle (▾)
            let tri_cx = l + 28.0;
            let tri_cy = b * 0.5 + 0.3;
            if let Ok(geo) = gfx.d2d.CreatePathGeometry() {
                if let Ok(sink) = geo.Open() {
                    sink.BeginFigure(pt(tri_cx - 4.4, tri_cy - 2.3), D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLine(pt(tri_cx + 4.4, tri_cy - 2.3));
                    sink.AddLine(pt(tri_cx, tri_cy + 2.9));
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    let _ = sink.Close();
                    let tri_col = if is_hov { pal.blue } else { pal.fg_muted };
                    if let Ok(tb) = rt.CreateSolidColorBrush(&tri_col, None) {
                        rt.FillGeometry(&geo, &tb, None);
                    }
                }
            }

            rt.EndDraw(None, None)?;
            return Ok((bmp, w_px, h_px, hits));
        }

        // ── 1. Top-Right Floating Pill Bar (Dynamic width, right-aligned) ────
        let pill_r = w_dip - PAD;
        let pill_l = pill_r - pm.total_w;
        let pill_t = PAD;
        let pill_b = pill_t + PILL_H;

        // Soft drop shadow
        rt.FillRoundedRectangle(&rrect(pill_l, pill_t + 2.0, pill_r, pill_b + 3.0, 10.0), &b_shadow);
        let pill_bg = rt.CreateSolidColorBrush(&pal.pill_bg, None)?;
        rt.FillRoundedRectangle(&rrect(pill_l, pill_t, pill_r, pill_b, 9.0), &pill_bg);
        let side_pill_stroke = rt.CreateSolidColorBrush(&rgba(167, 139, 250, 0.58), None)?;
        let low_quota_warn = snap.quota.week_locked
            || snap.quota.frac_5h.is_some_and(|f| f < 0.15)
            || snap.conv.ctx_pct >= 80.0;
        let warn_pill_stroke = rt.CreateSolidColorBrush(
            if snap.quota.week_locked || snap.quota.frac_5h.is_some_and(|f| f < 0.05) {
                &pal.danger
            } else {
                &pal.warn
            },
            None,
        )?;
        let pill_stroke = if pm.is_side_active {
            &side_pill_stroke
        } else if low_quota_warn && !expanded {
            &warn_pill_stroke
        } else if hover == HitId::PillToggle || expanded {
            &b_border_hi
        } else {
            &b_border
        };
        rt.DrawRoundedRectangle(
            &rrect(pill_l + 0.5, pill_t + 0.5, pill_r - 0.5, pill_b - 0.5, 9.0),
            pill_stroke,
            if pm.is_side_active || low_quota_warn { 1.25 } else { 1.0 },
            None,
        );

        // Drag grip (6 tiny dots on left of pill) + Single Toggle HitBox
        let grip_rc = rectf(pill_l, pill_t, pill_l + 18.0, pill_b);
        hits.push(HitBox {
            id: HitId::DragGrip,
            rect: grip_rc,
        });
        hits.push(HitBox {
            id: HitId::PillToggle,
            rect: rectf(pill_l + 18.0, pill_t, pill_r, pill_b),
        });
        let grip_brush = if hover == HitId::DragGrip { &b_muted } else { &b_dim };
        for row in 0..3 {
            for col in 0..2 {
                let gx = pill_l + 7.5 + (col as f32) * 4.0;
                let gy = pill_t + 10.0 + (row as f32) * 5.0;
                rt.FillEllipse(
                    &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                        point: pt(gx, gy),
                        radiusX: 1.05,
                        radiusY: 1.05,
                    },
                    grip_brush,
                );
            }
        }

        let cy = pill_t + PILL_H * 0.5;
        let track_ring = rgba(140, 148, 165, if snap.theme_dark { 0.25 } else { 0.20 });
        let mut x = pill_l + 18.0;
        let mut has_prev = false;

        // Module 1: 5h Quota Ring
        let is_unsynced =
            !snap.quota.connected && snap.quota.frac_5h.is_none() && snap.quota.frac_1w.is_none();
        if pm.show_q5 {
            let q5_col = if is_unsynced {
                pal.warn
            } else {
                quota_color(snap.quota.frac_5h, snap.quota.week_locked, false, &pal)
            };
            draw_ring(
                gfx,
                &rt,
                x + 10.5,
                cy,
                7.2,
                2.3,
                if snap.quota.week_locked || is_unsynced {
                    0.0
                } else {
                    snap.quota.frac_5h.unwrap_or(0.0) as f32
                },
                track_ring,
                q5_col,
            );
            let b_q5 = rt.CreateSolidColorBrush(&q5_col, None)?;
            let tx = x + 21.5;
            let vw = mono_b_advance(&pm.q5_txt);
            draw_text(
                &rt,
                &gfx.f_mono_b,
                &pm.q5_txt,
                rectf(tx, pill_t, tx + vw + 8.0, pill_b),
                &b_q5,
                -1,
                true,
            );
            if !snap.quota.week_locked && !is_unsynced {
                draw_text(
                    &rt,
                    &gfx.f_xs,
                    "5h",
                    rectf(tx + vw + 2.5, pill_t, x + pm.q5_w + 4.0, pill_b),
                    &b_dim,
                    -1,
                    true,
                );
            }
            x += pm.q5_w;
            has_prev = true;
        }

        // Module 2: 1w Weekly Quota Ring
        if pm.show_q1 {
            if pm.show_q5 {
                x += 7.0;
            }
            let q1_col = quota_color(snap.quota.frac_1w, snap.quota.week_locked, true, &pal);
            draw_ring(
                gfx,
                &rt,
                x + 10.5,
                cy,
                7.2,
                2.3,
                snap.quota.frac_1w.unwrap_or(0.0) as f32,
                track_ring,
                q1_col,
            );
            let b_q1 = rt.CreateSolidColorBrush(&q1_col, None)?;
            let tx = x + 21.5;
            let vw = mono_b_advance(&pm.q1_txt);
            draw_text(
                &rt,
                &gfx.f_mono_b,
                &pm.q1_txt,
                rectf(tx, pill_t, tx + vw + 8.0, pill_b),
                &b_q1,
                -1,
                true,
            );
            draw_text(
                &rt,
                &gfx.f_xs,
                "1w",
                rectf(tx + vw + 2.5, pill_t, x + pm.q1_w + 4.0, pill_b),
                &b_dim,
                -1,
                true,
            );
            x += pm.q1_w;
            has_prev = true;
        }

        // Helper to draw a conversation's metrics slice (shared by Main & Side segments)
        let draw_conv_segment = |x: &mut f32,
                                 has_prev: &mut bool,
                                 parts: &ConvPillParts,
                                 show_ctx: bool,
                                 show_ctx_lbl: bool,
                                 show_tps: bool,
                                 show_io: bool,
                                 sep_w: f32|
         -> windows::core::Result<()> {
            if show_ctx {
                if *has_prev {
                    rt.DrawLine(
                        pt(*x + sep_w * 0.5, pill_t + 6.5),
                        pt(*x + sep_w * 0.5, pill_b - 6.5),
                        &b_hair,
                        1.0,
                        None,
                    );
                    *x += sep_w;
                }
                let c_col = ctx_color(parts.ctx_pct, &pal);
                draw_ring(
                    gfx,
                    &rt,
                    *x + 10.5,
                    cy,
                    7.2,
                    2.3,
                    (parts.ctx_pct / 100.0) as f32,
                    track_ring,
                    c_col,
                );
                let b_ctx = rt.CreateSolidColorBrush(&c_col, None)?;
                let tx = *x + 21.5;
                let vw = mono_b_advance(&parts.ctx_txt);
                draw_text(
                    &rt,
                    &gfx.f_mono_b,
                    &parts.ctx_txt,
                    rectf(tx, pill_t, tx + vw + 8.0, pill_b),
                    &b_ctx,
                    -1,
                    true,
                );
                if show_ctx_lbl {
                    draw_text(
                        &rt,
                        &gfx.f_xs,
                        "ctx",
                        rectf(tx + vw + 2.5, pill_t, *x + parts.ctx_w + 4.0, pill_b),
                        &b_dim,
                        -1,
                        true,
                    );
                }
                *x += parts.ctx_w;
                *has_prev = true;
            }

            if show_tps {
                if *has_prev {
                    rt.DrawLine(
                        pt(*x + sep_w * 0.5, pill_t + 6.5),
                        pt(*x + sep_w * 0.5, pill_b - 6.5),
                        &b_hair,
                        1.0,
                        None,
                    );
                    *x += sep_w;
                }
                let tps_col = if parts.tps >= 80.0 {
                    pal.ok
                } else if parts.tps >= 30.0 {
                    pal.fg
                } else if parts.tps > 0.0 {
                    pal.warn
                } else {
                    pal.fg_dim
                };
                let b_tps = rt.CreateSolidColorBrush(&tps_col, None)?;
                let tx = *x + 2.0;
                let vw = mono_b_advance(&parts.tps_txt);
                draw_text(
                    &rt,
                    &gfx.f_mono_b,
                    &parts.tps_txt,
                    rectf(tx, pill_t, tx + vw + 8.0, pill_b),
                    &b_tps,
                    -1,
                    true,
                );
                draw_text(
                    &rt,
                    &gfx.f_xs,
                    "tok/s",
                    rectf(tx + vw + 2.5, pill_t, *x + parts.tps_w + 4.0, pill_b),
                    &b_dim,
                    -1,
                    true,
                );
                *x += parts.tps_w;
                *has_prev = true;
            }

            if show_io {
                if *has_prev {
                    rt.DrawLine(
                        pt(*x + sep_w * 0.5, pill_t + 6.5),
                        pt(*x + sep_w * 0.5, pill_b - 6.5),
                        &b_hair,
                        1.0,
                        None,
                    );
                    *x += sep_w;
                }
                draw_text(
                    &rt,
                    &gfx.f_mono_sm,
                    &parts.io_txt,
                    rectf(*x + 2.0, pill_t, *x + parts.io_w + 4.0, pill_b),
                    &b_fg,
                    -1,
                    true,
                );
                *x += parts.io_w;
                *has_prev = true;
            }
            Ok(())
        };

        // Optional Module: ETA & Recommended Backup
        if pm.show_eta {
            if has_prev {
                rt.DrawLine(pt(x + 4.5, pill_t + 7.0), pt(x + 4.5, pill_b - 7.0), &b_hair, 1.0, None);
                x += 9.0;
            }
            let b_warn = rt.CreateSolidColorBrush(&pal.warn, None)?;
            draw_text(&rt, &gfx.f_xs, "ETA", rectf(x, pill_t, x + 23.0, pill_b), &b_dim, -1, true);
            draw_text(&rt, &gfx.f_mono_sm, &pm.eta_txt, rectf(x + 22.0, pill_t, x + pm.eta_w + 4.0, pill_b), &b_warn, -1, true);
            x += pm.eta_w;
            has_prev = true;
        }
        if pm.show_next {
            if has_prev {
                rt.DrawLine(pt(x + 4.5, pill_t + 7.0), pt(x + 4.5, pill_b - 7.0), &b_hair, 1.0, None);
                x += 9.0;
            }
            let b_ok = rt.CreateSolidColorBrush(&pal.ok, None)?;
            draw_text(&rt, &gfx.f_mono_sm, &pm.next_txt, rectf(x + 2.0, pill_t, x + pm.next_w + 4.0, pill_b), &b_ok, -1, true);
            x += pm.next_w;
            has_prev = true;
        }

        // Active Scope Indicator Badge ([主] vs [侧]) when Main/Side switching applies
        if pm.show_scope_tag {
            if has_prev {
                rt.DrawLine(
                    pt(x + 6.0, pill_t + 6.0),
                    pt(x + 6.0, pill_b - 6.0),
                    &b_hair,
                    1.15,
                    None,
                );
                x += 12.0;
            }
            let badge_rc = rectf(x, pill_t + 5.5, x + pm.scope_tag_w, pill_b - 5.5);
            if pm.is_side_active {
                draw_badge(
                    &rt,
                    &gfx.f_xs,
                    &pm.scope_tag_txt,
                    badge_rc,
                    pal.purple,
                    rgba(255, 255, 255, 1.0),
                    Some(rgba(167, 139, 250, 0.7)),
                    5.0,
                );
            } else {
                draw_badge(
                    &rt,
                    &gfx.f_xs,
                    &pm.scope_tag_txt,
                    badge_rc,
                    pal.blue_bg,
                    pal.blue,
                    Some(rgba(96, 165, 250, 0.4)),
                    5.0,
                );
            }
            x += pm.scope_tag_w + 5.0;
            has_prev = false;
        }

        // Active Conversation Segment (automatically follows Main or hovered/focused /btw Side)
        if pm.show_ctx || pm.show_tps || pm.show_io {
            draw_conv_segment(
                &mut x,
                &mut has_prev,
                &pm.conv,
                pm.show_ctx,
                true,
                pm.show_tps,
                pm.show_io,
                11.5,
            )?;
        }
        let _ = (x, has_prev);

        // Expand/collapse chevron
        draw_text(
            &rt,
            &gfx.f_sm_b,
            if expanded { "▴" } else { "▾" },
            rectf(pill_r - 22.0, pill_t, pill_r - 4.0, pill_b),
            &b_muted,
            0,
            true,
        );

        // ── 2. Expanded 4-Tab Popover Card (Right-aligned with pill) ─────────
        if expanded {
            let cr = w_dip - PAD;
            let cl = cr - CARD_W;
            let ct = pill_b + CARD_GAP;
            let cb = ct + CARD_H;

            // Shadow + Card Body
            rt.FillRoundedRectangle(&rrect(cl, ct + 3.0, cr, cb + 5.0, 14.0), &b_shadow);
            let b_card = rt.CreateSolidColorBrush(&pal.card_bg, None)?;
            rt.FillRoundedRectangle(&rrect(cl, ct, cr, cb, 13.0), &b_card);
            rt.DrawRoundedRectangle(
                &rrect(cl + 0.5, ct + 0.5, cr - 0.5, cb - 0.5, 13.0),
                &b_border,
                1.0,
                None,
            );

            // Card Header
            draw_text(
                &rt,
                &gfx.f_lg_b,
                "模型配额与对话监控",
                rectf(cl + 16.0, ct + 12.0, cl + 210.0, ct + 32.0),
                &b_fg,
                -1,
                true,
            );
            let sub_hd = if snap.sides.is_empty() {
                format!("更新于 {} · 自动追踪当前主对话", snap.updated_hms)
            } else if conv_scope > 0 {
                format!("更新于 {} · 正展示 /btw 侧边对话", snap.updated_hms)
            } else {
                format!(
                    "更新于 {} · 悬停主/侧输入框自动切换",
                    snap.updated_hms
                )
            };
            draw_text(
                &rt,
                &gfx.f_xs,
                &sub_hd,
                rectf(cl + 16.0, ct + 32.0, cl + 275.0, ct + 47.0),
                &b_dim,
                -1,
                true,
            );

            // Header Buttons: 刷新 | 隐藏浮条 | ✕
            let btn_x_rc = rectf(cr - 38.0, ct + 14.0, cr - 14.0, ct + 38.0);
            let btn_hide_rc = rectf(cr - 108.0, ct + 14.0, cr - 44.0, ct + 38.0);
            let btn_ref_rc = rectf(cr - 160.0, ct + 14.0, cr - 114.0, ct + 38.0);
            hits.push(HitBox {
                id: HitId::BtnRefresh,
                rect: btn_ref_rc,
            });
            hits.push(HitBox {
                id: HitId::BtnHideHud,
                rect: btn_hide_rc,
            });
            hits.push(HitBox {
                id: HitId::BtnCollapse,
                rect: btn_x_rc,
            });

            draw_badge(
                &rt,
                &gfx.f_sm_b,
                if refreshing { "…" } else { "刷新" },
                btn_ref_rc,
                if hover == HitId::BtnRefresh { pal.elev_bg } else { pal.sub_bg },
                pal.fg,
                Some(pal.border),
                7.0,
            );
            draw_badge(
                &rt,
                &gfx.f_xs,
                "隐藏浮条",
                btn_hide_rc,
                if hover == HitId::BtnHideHud { pal.danger_bg } else { pal.sub_bg },
                if hover == HitId::BtnHideHud { pal.danger } else { pal.fg_muted },
                Some(pal.border),
                7.0,
            );
            draw_badge(
                &rt,
                &gfx.f_sm_b,
                "×",
                btn_x_rc,
                if hover == HitId::BtnCollapse { pal.elev_bg } else { pal.sub_bg },
                pal.fg_muted,
                Some(pal.border),
                7.0,
            );

            // Segmented 4-Tab Bar: 配额 | 上下文 | 速度 | 累计
            let tb_l = cl + 14.0;
            let tb_r = cr - 14.0;
            let tb_t = ct + 56.0;
            let tb_b = tb_t + 30.0;
            let b_sub = rt.CreateSolidColorBrush(&pal.sub_bg, None)?;
            rt.FillRoundedRectangle(&rrect(tb_l, tb_t, tb_r, tb_b, 8.0), &b_sub);
            rt.DrawRoundedRectangle(
                &rrect(tb_l + 0.5, tb_t + 0.5, tb_r - 0.5, tb_b - 0.5, 8.0),
                &b_hair,
                1.0,
                None,
            );
            let tabs = ["配额", "上下文", "速度", "累计"];
            let tab_w = (tb_r - tb_l - 6.0) / 4.0;
            for (idx, lbl) in tabs.iter().enumerate() {
                let tl = tb_l + 3.0 + (idx as f32) * tab_w;
                let tr = tl + tab_w;
                let rc = rectf(tl, tb_t + 3.0, tr, tb_b - 3.0);
                hits.push(HitBox {
                    id: HitId::Tab(idx),
                    rect: rc,
                });
                let is_act = idx == active_tab;
                let is_hov = hover == HitId::Tab(idx);
                if is_act {
                    draw_badge(
                        &rt,
                        &gfx.f_sm_b,
                        lbl,
                        rc,
                        pal.elev_bg,
                        pal.fg,
                        Some(pal.border),
                        6.0,
                    );
                } else {
                    draw_badge(
                        &rt,
                        &gfx.f_sm,
                        lbl,
                        rc,
                        if is_hov {
                            rgba(255, 255, 255, if snap.theme_dark { 0.04 } else { 0.35 })
                        } else {
                            rgba(0, 0, 0, 0.0)
                        },
                        if is_hov { pal.fg } else { pal.fg_muted },
                        None,
                        6.0,
                    );
                }
            }

            // Tab Body Area (leave 46 DIPs at bottom for outer-pill toggle strip)
            let body_l = cl + 14.0;
            let body_r = cr - 14.0;
            let body_t = tb_b + 12.0;
            let body_b = cb - 46.0;

            match active_tab {
                0 => render_tab_quota(
                    gfx,
                    &rt,
                    snap,
                    &pal,
                    rectf(body_l, body_t, body_r, body_b),
                    conv_scope,
                    hover,
                    &mut hits,
                ),
                1 => render_tab_context(
                    gfx,
                    &rt,
                    snap,
                    &pal,
                    rectf(body_l, body_t, body_r, body_b),
                    conv_scope,
                    hover,
                    &mut hits,
                ),
                2 => render_tab_speed(
                    gfx,
                    &rt,
                    snap,
                    &pal,
                    rectf(body_l, body_t, body_r, body_b),
                    conv_scope,
                    hover,
                    &mut hits,
                ),
                _ => render_tab_total(
                    gfx,
                    &rt,
                    snap,
                    &pal,
                    rectf(body_l, body_t, body_r, body_b),
                    conv_scope,
                    hover,
                    &mut hits,
                ),
            }

            // ── 3. Bottom Outer-Pill Customization Strip (Visible on all tabs) ─
            let ft_line_y = cb - 40.0;
            rt.DrawLine(
                pt(body_l, ft_line_y),
                pt(body_r, ft_line_y),
                &b_hair,
                1.0,
                None,
            );
            let ft_t = cb - 33.0;
            let ft_b = cb - 10.0;
            draw_text(
                &rt,
                &gfx.f_xs,
                "外显条",
                rectf(body_l + 2.0, ft_t, body_l + 40.0, ft_b),
                &b_dim,
                -1,
                true,
            );
            let chip_ws: [f32; 7] = [36.0, 36.0, 54.0, 44.0, 54.0, 40.0, 44.0];
            let mut cx = body_l + 38.0;
            for (idx, (&key, &lbl)) in PILL_ITEM_KEYS.iter().zip(PILL_ITEM_LABELS.iter()).enumerate() {
                let cw = chip_ws[idx];
                let rc = rectf(cx, ft_t + 1.0, cx + cw, ft_b - 1.0);
                let hit_id = HitId::BtnPillItem(idx);
                hits.push(HitBox { id: hit_id, rect: rc });
                let is_on = snap.has_pill_item(key);
                let is_hov = hover == hit_id;
                let txt = if is_on {
                    format!("✓ {lbl}")
                } else {
                    lbl.to_string()
                };
                draw_badge(
                    &rt,
                    &gfx.f_xs,
                    &txt,
                    rc,
                    if is_on {
                        pal.blue_bg
                    } else if is_hov {
                        pal.elev_bg
                    } else {
                        pal.sub_bg
                    },
                    if is_on {
                        pal.blue
                    } else if is_hov {
                        pal.fg
                    } else {
                        pal.fg_dim
                    },
                    Some(if is_on { pal.border_hi } else { pal.border }),
                    6.0,
                );
                cx += cw + 3.5;
            }
            rt.DrawLine(
                pt(cx + 1.5, ft_t + 4.0),
                pt(cx + 1.5, ft_b - 4.0),
                &b_hair,
                1.0,
                None,
            );
            cx += 6.0;
            let follow_rc = rectf(cx, ft_t + 1.0, body_r, ft_b - 1.0);
            let f_on = snap.side_follow;
            let f_hov = hover == HitId::BtnSideFollow;
            hits.push(HitBox {
                id: HitId::BtnSideFollow,
                rect: follow_rc,
            });
            draw_badge(
                &rt,
                &gfx.f_xs,
                if f_on { "✓ 侧边跟随" } else { "侧边跟随" },
                follow_rc,
                if f_on {
                    pal.purple_bg
                } else if f_hov {
                    pal.elev_bg
                } else {
                    pal.sub_bg
                },
                if f_on {
                    pal.purple
                } else if f_hov {
                    pal.fg
                } else {
                    pal.fg_dim
                },
                Some(if f_on {
                    rgba(167, 139, 250, 0.45)
                } else {
                    pal.border
                }),
                6.0,
            );
        }

        rt.EndDraw(None, None)?;
        Ok((bmp, w_px, h_px, hits))
    }
}

fn fill_subcard(rt: &ID2D1RenderTarget, pal: &Palette, rc: D2D_RECT_F, rad: f32) {
    unsafe {
        if let Ok(bg) = rt.CreateSolidColorBrush(&pal.sub_bg, None) {
            rt.FillRoundedRectangle(&rrect(rc.left, rc.top, rc.right, rc.bottom, rad), &bg);
        }
        if let Ok(bd) = rt.CreateSolidColorBrush(&pal.border, None) {
            rt.DrawRoundedRectangle(
                &rrect(rc.left + 0.5, rc.top + 0.5, rc.right - 0.5, rc.bottom - 0.5, rad),
                &bd,
                1.0,
                None,
            );
        }
    }
}

fn render_tab_quota(
    gfx: &Gfx,
    rt: &ID2D1RenderTarget,
    snap: &HudSnapshot,
    pal: &Palette,
    area: D2D_RECT_F,
    conv_scope: usize,
    hover: HitId,
    hits: &mut Vec<HitBox>,
) {
    unsafe {
        let Ok(b_fg) = rt.CreateSolidColorBrush(&pal.fg, None) else { return };
        let Ok(b_muted) = rt.CreateSolidColorBrush(&pal.fg_muted, None) else { return };
        let Ok(b_dim) = rt.CreateSolidColorBrush(&pal.fg_dim, None) else { return };
        let Ok(b_hair) = rt.CreateSolidColorBrush(&pal.hairline, None) else { return };

        // Top section header
        draw_text(
            rt,
            &gfx.f_xs,
            "当前会话账号与配额",
            rectf(area.left + 2.0, area.top, area.left + 160.0, area.top + 16.0),
            &b_dim,
            -1,
            true,
        );
        let fleet_txt = format!("{}/{} 账号可用", snap.quota.ready_accounts, snap.quota.total_accounts);
        draw_badge(
            rt,
            &gfx.f_xs,
            &fleet_txt,
            rectf(area.right - 92.0, area.top - 1.0, area.right, area.top + 18.0),
            if snap.quota.ready_accounts > 0 { pal.ok_bg } else { pal.danger_bg },
            if snap.quota.ready_accounts > 0 { pal.ok } else { pal.danger },
            None,
            6.0,
        );

        // Active Account Main Card
        let c1 = rectf(area.left, area.top + 23.0, area.right, area.top + 184.0);
        fill_subcard(rt, pal, c1, 10.0);

        // Row 1: Account name + Online badge
        draw_text(
            rt,
            &gfx.f_xs,
            "账号",
            rectf(c1.left + 12.0, c1.top + 10.0, c1.left + 52.0, c1.top + 26.0),
            &b_dim,
            -1,
            true,
        );
        draw_text(
            rt,
            &gfx.f_md_b,
            &snap.quota.account_name,
            rectf(c1.left + 56.0, c1.top + 8.0, c1.right - 56.0, c1.top + 28.0),
            &b_fg,
            1,
            true,
        );
        let is_unsynced_card =
            !snap.quota.connected && snap.quota.frac_5h.is_none() && snap.quota.frac_1w.is_none();
        let (badge_txt, badge_bg, badge_fg) = if is_unsynced_card {
            (
                if snap.quota.agy_has_update { "待更新" } else { "未同步" },
                pal.warn_bg,
                pal.warn,
            )
        } else if snap.quota.week_locked {
            ("周限", pal.danger_bg, pal.danger)
        } else {
            ("在线", pal.ok_bg, pal.ok)
        };
        draw_badge(
            rt,
            &gfx.f_xs,
            badge_txt,
            rectf(c1.right - 56.0, c1.top + 9.0, c1.right - 12.0, c1.top + 27.0),
            badge_bg,
            badge_fg,
            None,
            5.0,
        );
        rt.DrawLine(
            pt(c1.left + 12.0, c1.top + 35.0),
            pt(c1.right - 12.0, c1.top + 35.0),
            &b_hair,
            1.0,
            None,
        );

        // Row 2: Model + Main/Side Context Pills
        let (target_conv, eff_scope) = active_target_conv(snap, conv_scope);
        let has_side = !snap.sides.is_empty();
        let model_r = if has_side { c1.right - 196.0 } else { c1.right - 110.0 };
        draw_text(
            rt,
            &gfx.f_md_b,
            &target_conv.model_label,
            rectf(c1.left + 12.0, c1.top + 42.0, model_r, c1.top + 62.0),
            &b_fg,
            -1,
            true,
        );
        if let Some((side_c, _)) = active_side_conv(snap, if conv_scope > 0 { conv_scope - 1 } else { 0 }) {
            let side_rc = rectf(c1.right - 192.0, c1.top + 43.0, c1.right - 110.0, c1.top + 62.0);
            hits.push(HitBox {
                id: HitId::ConvScopeSide,
                rect: side_rc,
            });
            let side_pill = format!("侧 {:.1}%", side_c.ctx_pct);
            let side_active = eff_scope > 0;
            draw_badge(
                rt,
                &gfx.f_xs,
                &side_pill,
                side_rc,
                if side_active {
                    pal.purple
                } else if hover == HitId::ConvScopeSide {
                    pal.elev_bg
                } else {
                    pal.purple_bg
                },
                if side_active { rgba(255, 255, 255, 1.0) } else { pal.purple },
                Some(rgba(167, 139, 250, if side_active { 0.9 } else { 0.42 })),
                9.0,
            );
        }
        let ctx_pill = if has_side {
            format!("主 {:.1}% 上文", snap.conv.ctx_pct)
        } else {
            format!("{:.1}% 上下文", snap.conv.ctx_pct)
        };
        let cc = ctx_color(snap.conv.ctx_pct, pal);
        let main_rc = rectf(c1.right - 104.0, c1.top + 43.0, c1.right - 12.0, c1.top + 62.0);
        hits.push(HitBox {
            id: HitId::ConvScopeMain,
            rect: main_rc,
        });
        let main_active = has_side && eff_scope == 0;
        draw_badge(
            rt,
            &gfx.f_xs,
            &ctx_pill,
            main_rc,
            if hover == HitId::ConvScopeMain { pal.elev_bg } else { pal.blue_bg },
            cc,
            if main_active { Some(rgba(96, 165, 250, 0.7)) } else { None },
            9.0,
        );

        // Row 3: 5h Quota Bar
        let q5_col = quota_color(snap.quota.frac_5h, snap.quota.week_locked, false, pal);
        let q5_right = if snap.quota.week_locked {
            "周限制归零".to_string()
        } else if snap.quota.done_5h {
            format!("{} 剩余 · 已满血", fmt_pct_opt(snap.quota.frac_5h))
        } else if snap.quota.reset_5h_ms > snap.now_ms {
            format!(
                "{} 剩余 · {}",
                fmt_pct_opt(snap.quota.frac_5h),
                fmt_duration_zh(snap.quota.reset_5h_ms - snap.now_ms)
            )
        } else {
            format!("{} 剩余", fmt_pct_opt(snap.quota.frac_5h))
        };
        draw_text(
            rt,
            &gfx.f_sm,
            "5 小时配额",
            rectf(c1.left + 12.0, c1.top + 70.0, c1.left + 96.0, c1.top + 88.0),
            &b_muted,
            -1,
            true,
        );
        if let Ok(b_q5) = rt.CreateSolidColorBrush(&q5_col, None) {
            draw_text(
                rt,
                &gfx.f_sm_b,
                &q5_right,
                rectf(c1.left + 100.0, c1.top + 70.0, c1.right - 12.0, c1.top + 88.0),
                &b_q5,
                1,
                true,
            );
        }
        draw_progress_bar(
            rt,
            rectf(c1.left + 12.0, c1.top + 92.0, c1.right - 12.0, c1.top + 99.0),
            if snap.quota.week_locked { 0.0 } else { snap.quota.frac_5h.unwrap_or(0.0) as f32 },
            pal.elev_bg,
            q5_col,
            None,
        );

        // Row 4: 7-day Weekly Quota Bar (with 5% redline!)
        let q1_col = quota_color(snap.quota.frac_1w, snap.quota.week_locked, true, pal);
        let q1_right = if snap.quota.reset_1w_ms > snap.now_ms {
            format!(
                "{} 剩余 · {}",
                fmt_pct_opt(snap.quota.frac_1w),
                fmt_duration_zh(snap.quota.reset_1w_ms - snap.now_ms)
            )
        } else {
            format!("{} 剩余", fmt_pct_opt(snap.quota.frac_1w))
        };
        draw_text(
            rt,
            &gfx.f_sm,
            "7 天周配额",
            rectf(c1.left + 12.0, c1.top + 111.0, c1.left + 96.0, c1.top + 129.0),
            &b_muted,
            -1,
            true,
        );
        if let Ok(b_q1) = rt.CreateSolidColorBrush(&q1_col, None) {
            draw_text(
                rt,
                &gfx.f_sm_b,
                &q1_right,
                rectf(c1.left + 100.0, c1.top + 111.0, c1.right - 12.0, c1.top + 129.0),
                &b_q1,
                1,
                true,
            );
        }
        draw_progress_bar(
            rt,
            rectf(c1.left + 12.0, c1.top + 133.0, c1.right - 12.0, c1.top + 140.0),
            snap.quota.frac_1w.unwrap_or(0.0) as f32,
            pal.elev_bg,
            q1_col,
            Some(pal.danger),
        );

        // Burn / Recommend micro-footer inside card 1
        let foot_txt = if let Some(rate) = snap.quota.burn_rate_per_hour {
            format!("当前平滑燃速 {:.0}%/h · 备选推荐 {}", rate * 100.0, snap.quota.recommended_name)
        } else if !snap.quota.recommended_name.is_empty() {
            format!("切号备选首选：{}（立即可用）", snap.quota.recommended_name)
        } else {
            "5% 红线以下将触发周限制".to_string()
        };
        draw_text(
            rt,
            &gfx.f_xs,
            &foot_txt,
            rectf(c1.left + 12.0, c1.top + 143.0, c1.right - 12.0, c1.bottom - 2.0),
            &b_dim,
            -1,
            true,
        );

        // Lower section: Shared Pool & Backup Accounts
        let s2_top = c1.bottom + 12.0;
        draw_text(
            rt,
            &gfx.f_xs,
            "多账号备选池（在线优先 · 实时余量）",
            rectf(area.left + 2.0, s2_top, area.right, s2_top + 16.0),
            &b_dim,
            -1,
            true,
        );
        let c2 = rectf(area.left, s2_top + 20.0, area.right, area.bottom);
        fill_subcard(rt, pal, c2, 10.0);

        // Show up to 4 accounts neatly
        let row_h = 24.0;
        for (i, acct) in snap.quota.other_accounts.iter().take(4).enumerate() {
            let ry = c2.top + 8.0 + (i as f32) * row_h;
            let dot_col = if acct.usable { pal.ok } else { pal.danger };
            if let Ok(db) = rt.CreateSolidColorBrush(&dot_col, None) {
                rt.FillEllipse(
                    &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                        point: pt(c2.left + 16.0, ry + row_h * 0.5),
                        radiusX: 3.3,
                        radiusY: 3.3,
                    },
                    &db,
                );
            }
            let nm = if acct.is_current {
                format!("{} (在线)", acct.name)
            } else {
                acct.name.clone()
            };
            draw_text(
                rt,
                &gfx.f_sm_b,
                &nm,
                rectf(c2.left + 26.0, ry, c2.left + 178.0, ry + row_h),
                &b_fg,
                -1,
                true,
            );
            let q5s = format!("5h {}", fmt_pct_opt(acct.frac_5h));
            let q1s = format!("1w {}", fmt_pct_opt(acct.frac_1w));
            let c5 = quota_color(acct.frac_5h, acct.week_locked, false, pal);
            let c1c = quota_color(acct.frac_1w, acct.week_locked, true, pal);
            if let Ok(b5) = rt.CreateSolidColorBrush(&c5, None) {
                draw_text(
                    rt,
                    &gfx.f_mono_sm,
                    &q5s,
                    rectf(c2.left + 180.0, ry, c2.left + 245.0, ry + row_h),
                    &b5,
                    1,
                    true,
                );
            }
            if let Ok(b1) = rt.CreateSolidColorBrush(&c1c, None) {
                draw_text(
                    rt,
                    &gfx.f_mono_sm,
                    &q1s,
                    rectf(c2.left + 250.0, ry, c2.left + 312.0, ry + row_h),
                    &b1,
                    1,
                    true,
                );
            }
            let tail = if acct.usable {
                "可用".to_string()
            } else if acct.reset_1w_ms > snap.now_ms {
                fmt_duration_zh(acct.reset_1w_ms - snap.now_ms)
            } else {
                "冷却".to_string()
            };
            if let Ok(bt) = rt.CreateSolidColorBrush(if acct.usable { &pal.ok } else { &pal.danger }, None) {
                draw_text(
                    rt,
                    &gfx.f_xs,
                    &tail,
                    rectf(c2.right - 84.0, ry, c2.right - 12.0, ry + row_h),
                    &bt,
                    1,
                    true,
                );
            }
        }

        // Hairline separator + Pool model tags at bottom of Card 2
        let tag_y = c2.bottom - 26.0;
        rt.DrawLine(
            pt(c2.left + 12.0, tag_y - 9.0),
            pt(c2.right - 12.0, tag_y - 9.0),
            &b_hair,
            1.0,
            None,
        );
        let mut tx = c2.left + 10.0;
        for tag in &snap.quota.pool_tags {
            let tw = (tag.chars().count() as f32) * 5.8 + 14.0;
            if tx + tw > c2.right - 8.0 {
                break;
            }
            draw_badge(
                rt,
                &gfx.f_xs,
                tag,
                rectf(tx, tag_y, tx + tw, tag_y + 18.0),
                pal.elev_bg,
                pal.fg_muted,
                None,
                5.0,
            );
            tx += tw + 5.0;
        }
    }
}

fn render_conv_scope_bar(
    gfx: &Gfx,
    rt: &ID2D1RenderTarget,
    snap: &HudSnapshot,
    pal: &Palette,
    area: D2D_RECT_F,
    conv_scope: usize,
    for_speed: bool,
    hover: HitId,
    hits: &mut Vec<HitBox>,
) -> D2D_RECT_F {
    unsafe {
        let bar_b = area.top + 26.0;
        let is_main = conv_scope == 0 || snap.sides.is_empty();
        let main_metric = if for_speed {
            if snap.conv.latest_tps > 0.0 {
                format!("主对话 · {:.1}/s", snap.conv.latest_tps)
            } else {
                "主对话 · — tok/s".to_string()
            }
        } else {
            format!("主对话 · {:.1}%", snap.conv.ctx_pct)
        };
        let main_rc = rectf(area.left, area.top, area.left + 144.0, bar_b);
        hits.push(HitBox {
            id: HitId::ConvScopeMain,
            rect: main_rc,
        });
        draw_badge(
            rt,
            &gfx.f_xs,
            &main_metric,
            main_rc,
            if is_main {
                pal.blue_bg
            } else if hover == HitId::ConvScopeMain {
                pal.elev_bg
            } else {
                pal.sub_bg
            },
            if is_main { pal.blue } else { pal.fg_muted },
            Some(if is_main { pal.border_hi } else { pal.border }),
            7.0,
        );

        let cur_side_idx = if conv_scope > 0 { conv_scope - 1 } else { 0 };
        if let Some((side_c, idx)) = active_side_conv(snap, cur_side_idx) {
            let multi = snap.sides.len() > 1;
            let side_right = if multi { area.right - 74.0 } else { area.right };
            let side_rc = rectf(area.left + 150.0, area.top, side_right, bar_b);
            hits.push(HitBox {
                id: HitId::ConvScopeSide,
                rect: side_rc,
            });
            let short_t: String = if side_c.title.chars().count() > 12 {
                format!("{}…", side_c.title.chars().take(11).collect::<String>())
            } else {
                side_c.title.clone()
            };
            let side_metric = if for_speed {
                if side_c.latest_tps > 0.0 {
                    format!("侧·{short_t} · {:.1}/s", side_c.latest_tps)
                } else {
                    format!("侧·{short_t} · —")
                }
            } else {
                format!("侧·{short_t} · {:.1}%", side_c.ctx_pct)
            };
            let is_side_act = !is_main;
            draw_badge(
                rt,
                &gfx.f_xs,
                &side_metric,
                side_rc,
                if is_side_act {
                    pal.purple_bg
                } else if hover == HitId::ConvScopeSide {
                    pal.elev_bg
                } else {
                    pal.sub_bg
                },
                if is_side_act { pal.purple } else { pal.fg_muted },
                Some(if is_side_act { pal.purple } else { pal.border }),
                7.0,
            );

            if multi {
                let prev_rc = rectf(area.right - 68.0, area.top + 1.0, area.right - 47.0, bar_b - 1.0);
                let next_rc = rectf(area.right - 21.0, area.top + 1.0, area.right, bar_b - 1.0);
                hits.push(HitBox {
                    id: HitId::ConvSidePrev,
                    rect: prev_rc,
                });
                hits.push(HitBox {
                    id: HitId::ConvSideNext,
                    rect: next_rc,
                });
                draw_badge(
                    rt,
                    &gfx.f_xs,
                    "‹",
                    prev_rc,
                    if hover == HitId::ConvSidePrev { pal.elev_bg } else { pal.sub_bg },
                    pal.fg_muted,
                    Some(pal.border),
                    5.0,
                );
                if let Ok(bd) = rt.CreateSolidColorBrush(&pal.fg_dim, None) {
                    let num_s = format!("{}/{}", idx + 1, snap.sides.len());
                    draw_text(
                        rt,
                        &gfx.f_xs,
                        &num_s,
                        rectf(area.right - 47.0, area.top, area.right - 21.0, bar_b),
                        &bd,
                        0,
                        true,
                    );
                }
                draw_badge(
                    rt,
                    &gfx.f_xs,
                    "›",
                    next_rc,
                    if hover == HitId::ConvSideNext { pal.elev_bg } else { pal.sub_bg },
                    pal.fg_muted,
                    Some(pal.border),
                    5.0,
                );
            }
        } else if let Ok(bd) = rt.CreateSolidColorBrush(&pal.fg_dim, None) {
            draw_text(
                rt,
                &gfx.f_xs,
                "当前无 /btw 侧边对话",
                rectf(area.left + 154.0, area.top, area.right, bar_b),
                &bd,
                -1,
                true,
            );
        }

        rectf(area.left, bar_b + 8.0, area.right, area.bottom)
    }
}

fn render_tab_context(
    gfx: &Gfx,
    rt: &ID2D1RenderTarget,
    snap: &HudSnapshot,
    pal: &Palette,
    outer_area: D2D_RECT_F,
    conv_scope: usize,
    hover: HitId,
    hits: &mut Vec<HitBox>,
) {
    unsafe {
        let area = render_conv_scope_bar(gfx, rt, snap, pal, outer_area, conv_scope, false, hover, hits);
        let (target, _) = active_target_conv(snap, conv_scope);

        let Ok(b_fg) = rt.CreateSolidColorBrush(&pal.fg, None) else { return };
        let Ok(b_muted) = rt.CreateSolidColorBrush(&pal.fg_muted, None) else { return };
        let Ok(b_dim) = rt.CreateSolidColorBrush(&pal.fg_dim, None) else { return };
        let is_500k = snap.ctx_scale != "1m";

        // Conversation title header
        let src_tag = if target.is_side {
            "侧边 /btw"
        } else if target.matched_window {
            "主对话"
        } else {
            "最近主对话"
        };
        let badge_w = if target.is_side { 66.0 } else { 58.0 };
        draw_badge(
            rt,
            &gfx.f_xs,
            src_tag,
            rectf(area.left, area.top, area.left + badge_w, area.top + 18.0),
            if target.is_side { pal.purple_bg } else { pal.blue_bg },
            if target.is_side { pal.purple } else { pal.blue },
            None,
            5.0,
        );
        draw_text(
            rt,
            &gfx.f_sm_b,
            &target.title,
            rectf(area.left + badge_w + 6.0, area.top, area.right, area.top + 18.0),
            &b_fg,
            -1,
            true,
        );

        // Hero Context Ring Card
        let c1 = rectf(area.left, area.top + 25.0, area.right, area.top + 142.0);
        fill_subcard(rt, pal, c1, 10.0);

        let cc = ctx_color(target.ctx_pct, pal);
        let track = rgba(140, 148, 165, if snap.theme_dark { 0.25 } else { 0.20 });
        draw_ring(
            gfx,
            rt,
            c1.left + 54.0,
            c1.top + 56.0,
            34.0,
            6.5,
            (target.ctx_pct / 100.0) as f32,
            track,
            cc,
        );
        if let Ok(bc) = rt.CreateSolidColorBrush(&cc, None) {
            let pct_s = if target.ctx_pct >= 99.95 {
                "100%".to_string()
            } else {
                format!("{:.1}%", target.ctx_pct)
            };
            draw_text(
                rt,
                &gfx.f_md_b,
                &pct_s,
                rectf(c1.left + 16.0, c1.top + 38.0, c1.left + 92.0, c1.top + 62.0),
                &bc,
                0,
                true,
            );
        }
        draw_text(
            rt,
            &gfx.f_xs,
            if is_500k { "压缩线" } else { "模型上限" },
            rectf(c1.left + 16.0, c1.top + 60.0, c1.left + 92.0, c1.top + 76.0),
            &b_dim,
            0,
            true,
        );

        // Right side breakdown inside Hero Card
        let rx = c1.left + 108.0;
        let limit_s = if target.ctx_limit == 1_000_000 {
            "1M".to_string()
        } else if target.ctx_limit == 500_000 {
            "500K".to_string()
        } else {
            fmt_tokens_compact(target.ctx_limit)
        };
        let used_s = format!("{} / {}", fmt_tokens_compact(target.ctx_used), limit_s);
        draw_text(
            rt,
            &gfx.f_lg_b,
            &used_s,
            rectf(rx, c1.top + 11.0, c1.right - 104.0, c1.top + 33.0),
            &b_fg,
            -1,
            true,
        );

        // Segmented scale toggle: [ 500K | 1M ]
        let seg_r = c1.right - 10.0;
        let seg_l = seg_r - 90.0;
        let seg_t = c1.top + 10.0;
        let seg_b = c1.top + 32.0;
        if let Ok(sb) = rt.CreateSolidColorBrush(&pal.card_bg, None) {
            rt.FillRoundedRectangle(&rrect(seg_l, seg_t, seg_r, seg_b, 7.0), &sb);
        }
        if let Ok(bd) = rt.CreateSolidColorBrush(&pal.border, None) {
            rt.DrawRoundedRectangle(
                &rrect(seg_l + 0.5, seg_t + 0.5, seg_r - 0.5, seg_b - 0.5, 7.0),
                &bd,
                1.0,
                None,
            );
        }
        let btn_500_rc = rectf(seg_l + 2.0, seg_t + 2.0, seg_l + 47.0, seg_b - 2.0);
        let btn_1m_rc = rectf(seg_l + 47.0, seg_t + 2.0, seg_r - 2.0, seg_b - 2.0);
        hits.push(HitBox {
            id: HitId::BtnCtxScale500k,
            rect: btn_500_rc,
        });
        hits.push(HitBox {
            id: HitId::BtnCtxScale1m,
            rect: btn_1m_rc,
        });
        draw_badge(
            rt,
            &gfx.f_xs,
            "500K",
            btn_500_rc,
            if is_500k {
                pal.blue_bg
            } else if hover == HitId::BtnCtxScale500k {
                pal.elev_bg
            } else {
                rgba(0, 0, 0, 0.0)
            },
            if is_500k {
                pal.blue
            } else if hover == HitId::BtnCtxScale500k {
                pal.fg
            } else {
                pal.fg_muted
            },
            if is_500k { Some(pal.border_hi) } else { None },
            5.0,
        );
        draw_badge(
            rt,
            &gfx.f_xs,
            "1M",
            btn_1m_rc,
            if !is_500k {
                pal.blue_bg
            } else if hover == HitId::BtnCtxScale1m {
                pal.elev_bg
            } else {
                rgba(0, 0, 0, 0.0)
            },
            if !is_500k {
                pal.blue
            } else if hover == HitId::BtnCtxScale1m {
                pal.fg
            } else {
                pal.fg_muted
            },
            if !is_500k { Some(pal.border_hi) } else { None },
            5.0,
        );

        draw_text(rt, &gfx.f_xs, &target.model_label, rectf(rx, c1.top + 35.0, c1.right - 12.0, c1.top + 51.0), &b_muted, -1, true);

        // Split bar: Cache Read (blue) + Fresh Input (green)
        let bar_rc = rectf(rx, c1.top + 56.0, c1.right - 12.0, c1.top + 64.0);
        let bar_w = bar_rc.right - bar_rc.left;
        let tot = (target.latest_input + target.latest_cache_read).max(1) as f32;
        let ca_w = bar_w * (target.latest_cache_read as f32 / tot);
        if let Ok(tb) = rt.CreateSolidColorBrush(&pal.elev_bg, None) {
            rt.FillRoundedRectangle(&rrect(bar_rc.left, bar_rc.top, bar_rc.right, bar_rc.bottom, 4.0), &tb);
        }
        if ca_w > 1.5 {
            if let Ok(bb) = rt.CreateSolidColorBrush(&pal.blue, None) {
                rt.FillRoundedRectangle(&rrect(bar_rc.left, bar_rc.top, bar_rc.left + ca_w, bar_rc.bottom, 4.0), &bb);
            }
        }
        if bar_w - ca_w > 1.5 {
            if let Ok(gb) = rt.CreateSolidColorBrush(&pal.ok, None) {
                rt.FillRoundedRectangle(&rrect(bar_rc.left + ca_w, bar_rc.top, bar_rc.right, bar_rc.bottom, 4.0), &gb);
            }
        }
        let split_txt = if target.is_post_compact {
            format!(
                "刚刚已完成压缩 · 摘要 {} · 预估基线 {}（下轮实测校准）",
                fmt_tokens_compact(target.latest_output),
                fmt_tokens_compact(target.ctx_used)
            )
        } else {
            format!(
                "缓存 {} · 新增 {} · 输出 {}",
                fmt_tokens_compact(target.latest_cache_read),
                fmt_tokens_compact(target.latest_input),
                fmt_tokens_compact(target.latest_output)
            )
        };
        draw_text(rt, &gfx.f_xs, &split_txt, rectf(rx, c1.top + 72.0, c1.right - 12.0, c1.top + 90.0), &b_muted, -1, true);
        let rem_tok = (target.ctx_limit - target.ctx_used).max(0);
        if is_500k && target.ctx_used >= target.ctx_limit {
            if let Ok(b_red) = rt.CreateSolidColorBrush(&pal.danger, None) {
                draw_text(
                    rt,
                    &gfx.f_xs,
                    "已达 500K 自动压缩阈值（即将触发 compact）",
                    rectf(rx, c1.top + 91.0, c1.right - 12.0, c1.top + 108.0),
                    &b_red,
                    -1,
                    true,
                );
            }
        } else {
            let rem_s = if is_500k {
                format!("距 500K 自动压缩还剩：{}", fmt_tokens_compact(rem_tok))
            } else {
                format!("剩余模型窗口：{}（500K 自动压缩）", fmt_tokens_compact(rem_tok))
            };
            draw_text(rt, &gfx.f_xs, &rem_s, rectf(rx, c1.top + 91.0, c1.right - 12.0, c1.top + 108.0), &b_dim, -1, true);
        }

        // 2x2 KPI grid
        let k_top = c1.bottom + 10.0;
        let kw = (area.right - area.left - 8.0) * 0.5;
        let kh = 51.0;
        let kpis = [
            ("对话轮次 / 步数", format!("{} 轮 · {} 步", target.turn_count, target.step_count), pal.fg),
            ("缓存命中率", format!("{:.1}%", target.cache_hit_pct), pal.ok),
            ("本轮新输入", fmt_tokens_compact(target.latest_input), pal.blue),
            ("上下文压缩次数", format!("{} 次", target.compaction_count), if target.compaction_count > 0 { pal.warn } else { pal.fg_muted }),
        ];
        for (idx, (k, v, col)) in kpis.iter().enumerate() {
            let cx = area.left + ((idx % 2) as f32) * (kw + 8.0);
            let cy = k_top + ((idx / 2) as f32) * (kh + 8.0);
            let kr = rectf(cx, cy, cx + kw, cy + kh);
            fill_subcard(rt, pal, kr, 8.0);
            draw_text(rt, &gfx.f_xs, k, rectf(kr.left + 10.0, kr.top + 7.0, kr.right - 8.0, kr.top + 22.0), &b_dim, -1, true);
            if let Ok(vb) = rt.CreateSolidColorBrush(col, None) {
                draw_text(rt, &gfx.f_md_b, v, rectf(kr.left + 10.0, kr.top + 24.0, kr.right - 8.0, kr.bottom - 5.0), &vb, -1, true);
            }
        }

        // Context Growth Sparkline Card
        let sp_top = k_top + kh * 2.0 + 18.0;
        let sp_rc = rectf(area.left, sp_top, area.right, area.bottom);
        fill_subcard(rt, pal, sp_rc, 10.0);
        let scope_lbl = if target.is_side { "侧边" } else { "主对话" };
        let sp_title = if is_500k {
            format!("{scope_lbl}上下文增长曲线（500K 压缩线 · 近 24 步）")
        } else {
            format!("{scope_lbl}上下文增长曲线（1M 模型上限 · 近 24 步）")
        };
        draw_text(
            rt,
            &gfx.f_xs,
            &sp_title,
            rectf(sp_rc.left + 12.0, sp_rc.top + 7.0, sp_rc.right - 12.0, sp_rc.top + 22.0),
            &b_dim,
            -1,
            true,
        );
        let series = &target.recent_ctx_series;
        if series.len() >= 2 {
            let gl = sp_rc.left + 12.0;
            let gr = sp_rc.right - 12.0;
            let gt = sp_rc.top + 26.0;
            let gb = sp_rc.bottom - 10.0;
            let base_ceil = if !is_500k && target.ctx_limit >= 1_000_000 {
                55.0f64
            } else {
                20.0f64
            };
            let max_v = series.iter().copied().fold(base_ceil, f64::max).min(100.0);
            if !is_500k && target.ctx_limit >= 1_000_000 && max_v >= 50.0 {
                let compact_pct = (500_000.0 / (target.ctx_limit as f64)) * 100.0;
                let ref_y = gb - ((compact_pct / max_v).clamp(0.0, 1.0) as f32) * (gb - gt);
                let ref_col = D2D1_COLOR_F { a: 0.45, ..pal.warn };
                if let Ok(rb) = rt.CreateSolidColorBrush(&ref_col, None) {
                    rt.DrawLine(pt(gl, ref_y), pt(gr, ref_y), &rb, 1.0, None);
                    draw_text(
                        rt,
                        &gfx.f_xs,
                        "500K 压缩线",
                        rectf(gr - 72.0, (ref_y - 14.0).max(sp_rc.top + 20.0), gr, ref_y + 2.0),
                        &rb,
                        1,
                        true,
                    );
                }
            }
            let n = series.len();
            if let Ok(geo) = gfx.d2d.CreatePathGeometry() {
                if let Ok(sink) = geo.Open() {
                    let mut pts: Vec<D2D_POINT_2F> = Vec::with_capacity(n);
                    for (i, v) in series.iter().enumerate() {
                        let px = gl + (i as f32 / (n - 1) as f32) * (gr - gl);
                        let py = gb - ((*v / max_v).clamp(0.0, 1.0) as f32) * (gb - gt);
                        pts.push(pt(px, py));
                    }
                    sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_HOLLOW);
                    for p in &pts[1..] {
                        sink.AddLine(*p);
                    }
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    let _ = sink.Close();
                    if let Ok(lb) = rt.CreateSolidColorBrush(&cc, None) {
                        rt.DrawGeometry(&geo, &lb, 2.2, &gfx.round_stroke);
                    }
                    if let Ok(ageo) = gfx.d2d.CreatePathGeometry() {
                        if let Ok(asink) = ageo.Open() {
                            asink.BeginFigure(pt(gl, gb), D2D1_FIGURE_BEGIN_FILLED);
                            for p in &pts {
                                asink.AddLine(*p);
                            }
                            asink.AddLine(pt(gr, gb));
                            asink.EndFigure(D2D1_FIGURE_END_CLOSED);
                            let _ = asink.Close();
                            let wash = D2D1_COLOR_F { a: 0.14, ..cc };
                            if let Ok(wb) = rt.CreateSolidColorBrush(&wash, None) {
                                rt.FillGeometry(&ageo, &wb, None);
                            }
                        }
                    }
                }
            }
        } else {
            draw_text(rt, &gfx.f_xs, "单步对话（多步交互后绘制增长曲线）", rectf(sp_rc.left + 12.0, sp_rc.top + 32.0, sp_rc.right - 12.0, sp_rc.bottom - 10.0), &b_dim, 0, true);
        }
    }
}

fn render_tab_speed(
    gfx: &Gfx,
    rt: &ID2D1RenderTarget,
    snap: &HudSnapshot,
    pal: &Palette,
    outer_area: D2D_RECT_F,
    conv_scope: usize,
    hover: HitId,
    hits: &mut Vec<HitBox>,
) {
    unsafe {
        let area = render_conv_scope_bar(gfx, rt, snap, pal, outer_area, conv_scope, true, hover, hits);
        let (target, _) = active_target_conv(snap, conv_scope);
        let cur_side_idx = if conv_scope > 0 { conv_scope - 1 } else { 0 };
        let side_opt = active_side_conv(snap, cur_side_idx).map(|(c, _)| c);

        let Ok(b_fg) = rt.CreateSolidColorBrush(&pal.fg, None) else { return };
        let Ok(b_dim) = rt.CreateSolidColorBrush(&pal.fg_dim, None) else { return };

        if let Some(side_c) = side_opt {
            // Side-by-side Main vs /btw Side speed comparison cards
            let cw = (area.right - area.left - 8.0) * 0.5;
            let main_rc = rectf(area.left, area.top, area.left + cw, area.top + 108.0);
            let side_rc = rectf(area.left + cw + 8.0, area.top, area.right, area.top + 108.0);
            hits.push(HitBox {
                id: HitId::ConvScopeMain,
                rect: main_rc,
            });
            hits.push(HitBox {
                id: HitId::ConvScopeSide,
                rect: side_rc,
            });

            let draw_speed_card = |rc: D2D_RECT_F,
                                   c: &crate::hud_data::HudConv,
                                   hd: &str,
                                   val_col: D2D1_COLOR_F,
                                   selected: bool| {
                fill_subcard(rt, pal, rc, 10.0);
                if selected {
                    if let Ok(hb) = rt.CreateSolidColorBrush(&val_col, None) {
                        rt.DrawRoundedRectangle(
                            &rrect(rc.left + 0.7, rc.top + 0.7, rc.right - 0.7, rc.bottom - 0.7, 10.0),
                            &hb,
                            1.2,
                            None,
                        );
                    }
                }
                draw_text(rt, &gfx.f_xs, hd, rectf(rc.left + 12.0, rc.top + 9.0, rc.right - 10.0, rc.top + 25.0), &b_dim, -1, true);
                let ts = if c.latest_tps > 0.0 {
                    format!("{:.1} tok/s", c.latest_tps)
                } else {
                    "— tok/s".to_string()
                };
                if let Ok(vb) = rt.CreateSolidColorBrush(&val_col, None) {
                    draw_text(rt, &gfx.f_lg_b, &ts, rectf(rc.left + 12.0, rc.top + 28.0, rc.right - 10.0, rc.top + 56.0), &vb, -1, true);
                }
                let s1 = if c.avg_tps > 0.0 {
                    format!("均 {:.1} · 峰 {:.1} tok/s", c.avg_tps, c.peak_tps)
                } else {
                    format!("{} 轮 · {} 步", c.turn_count, c.step_count)
                };
                let s2 = if c.latest_tps > 0.0 {
                    format!("最近输出 {} ({:.1}s)", fmt_tokens_compact(c.latest_output), c.latest_duration_s)
                } else {
                    format!("最近输出 {}（<1s 无间隔）", fmt_tokens_compact(c.latest_output))
                };
                draw_text(rt, &gfx.f_xs, &s1, rectf(rc.left + 12.0, rc.top + 61.0, rc.right - 10.0, rc.top + 78.0), &b_dim, -1, true);
                draw_text(rt, &gfx.f_xs, &s2, rectf(rc.left + 12.0, rc.top + 80.0, rc.right - 10.0, rc.bottom - 6.0), &b_dim, -1, true);
            };

            draw_speed_card(main_rc, &snap.conv, "主对话输出速度", pal.ok, !target.is_side);
            let s_hd = format!("侧 · {}", side_c.title);
            draw_speed_card(side_rc, side_c, &s_hd, pal.purple, target.is_side);
        } else {
            let c1 = rectf(area.left, area.top, area.right, area.top + 108.0);
            fill_subcard(rt, pal, c1, 10.0);
            draw_text(rt, &gfx.f_xs, "主对话最近一步输出速度", rectf(c1.left + 14.0, c1.top + 10.0, c1.right - 14.0, c1.top + 26.0), &b_dim, -1, true);
            let tps_s = if target.latest_tps > 0.0 {
                format!("{:.1} tok/s", target.latest_tps)
            } else {
                "— tok/s".to_string()
            };
            if let Ok(ok_b) = rt.CreateSolidColorBrush(&pal.ok, None) {
                draw_text(rt, &gfx.f_xl_b, &tps_s, rectf(c1.left + 14.0, c1.top + 28.0, c1.right - 14.0, c1.top + 64.0), &ok_b, -1, true);
            }
            let sub_s = format!(
                "平均 {:.1} tok/s  ·  峰值 {:.1} tok/s  ·  最近输出 {} ({:.1}s)",
                target.avg_tps,
                target.peak_tps,
                fmt_tokens_compact(target.latest_output),
                target.latest_duration_s
            );
            draw_text(rt, &gfx.f_xs, &sub_s, rectf(c1.left + 14.0, c1.top + 72.0, c1.right - 14.0, c1.bottom - 8.0), &b_dim, -1, true);
        }

        // Bar Chart Card for selected target (Main OR Side)
        let c2 = rectf(area.left, area.top + 118.0, area.right, area.bottom - 62.0);
        fill_subcard(rt, pal, c2, 10.0);
        let chart_hd = if target.is_side {
            format!("侧边 /btw ({}) 近期输出速率（tok/s）", target.title)
        } else {
            "主对话近期输出速率柱状图（tok/s）".to_string()
        };
        draw_text(rt, &gfx.f_xs, &chart_hd, rectf(c2.left + 14.0, c2.top + 10.0, c2.right - 14.0, c2.top + 26.0), &b_dim, -1, true);

        let bars = &target.recent_tps_series;
        let accent_bar = if target.is_side { pal.purple } else { pal.blue };
        if !bars.is_empty() {
            let gl = c2.left + 14.0;
            let gr = c2.right - 14.0;
            let gt = c2.top + 34.0;
            let gb = c2.bottom - 14.0;
            let max_t = bars.iter().map(|(t, _)| *t).fold(50.0f64, f64::max);
            let n = bars.len() as f32;
            let slot_w = (gr - gl) / n.max(1.0);
            let bw = (slot_w - 5.0).clamp(6.0, 22.0);
            let peak_idx = bars
                .iter()
                .enumerate()
                .max_by(|a, b| a.1 .0.partial_cmp(&b.1 .0).unwrap_or(std::cmp::Ordering::Equal))
                .map(|(i, _)| i)
                .unwrap_or(0);
            for (i, (tps, _out)) in bars.iter().enumerate() {
                let bh = ((*tps / max_t).clamp(0.06, 1.0) as f32) * (gb - gt);
                let bx = gl + (i as f32) * slot_w + (slot_w - bw) * 0.5;
                let col = if i == peak_idx {
                    pal.ok
                } else if i + 1 == bars.len() {
                    accent_bar
                } else {
                    D2D1_COLOR_F { a: 0.55, ..accent_bar }
                };
                if let Ok(bb) = rt.CreateSolidColorBrush(&col, None) {
                    rt.FillRoundedRectangle(&rrect(bx, gb - bh, bx + bw, gb, 3.0), &bb);
                }
            }
        } else {
            draw_text(
                rt,
                &gfx.f_sm,
                if target.is_side { "该侧边对话为单步秒回（多步工具调用后统计 tok/s）" } else { "等待新的模型回复步骤…" },
                rectf(c2.left + 12.0, c2.top + 30.0, c2.right - 12.0, c2.bottom),
                &b_dim,
                0,
                true,
            );
        }

        // Bottom info strip
        let c3 = rectf(area.left, c2.bottom + 10.0, area.right, area.bottom);
        fill_subcard(rt, pal, c3, 8.0);
        let mod_hd = if target.is_side { "侧边对话模型" } else { "主对话模型" };
        draw_text(rt, &gfx.f_xs, mod_hd, rectf(c3.left + 12.0, c3.top + 7.0, c3.left + 120.0, c3.top + 22.0), &b_dim, -1, true);
        let step_meta = format!("{} 轮 · {} 步", target.turn_count, target.step_count);
        draw_text(rt, &gfx.f_xs, &step_meta, rectf(c3.right - 130.0, c3.top + 7.0, c3.right - 12.0, c3.top + 22.0), &b_dim, 1, true);
        draw_text(rt, &gfx.f_sm_b, &target.model_label, rectf(c3.left + 12.0, c3.top + 24.0, c3.right - 12.0, c3.bottom - 5.0), &b_fg, -1, true);
    }
}

fn render_tab_total(
    gfx: &Gfx,
    rt: &ID2D1RenderTarget,
    snap: &HudSnapshot,
    pal: &Palette,
    area: D2D_RECT_F,
    conv_scope: usize,
    hover: HitId,
    hits: &mut Vec<HitBox>,
) {
    unsafe {
        let Ok(b_fg) = rt.CreateSolidColorBrush(&pal.fg, None) else { return };
        let Ok(b_muted) = rt.CreateSolidColorBrush(&pal.fg_muted, None) else { return };
        let Ok(b_dim) = rt.CreateSolidColorBrush(&pal.fg_dim, None) else { return };
        let Ok(b_hair) = rt.CreateSolidColorBrush(&pal.hairline, None) else { return };

        let cur_side_idx = if conv_scope > 0 { conv_scope - 1 } else { 0 };
        let side_opt = active_side_conv(snap, cur_side_idx);

        if let Some((side_c, s_idx)) = side_opt {
            // 3-Card Separated Layout: Main Conversation | Side (/btw) Conversation | Today Fleet Total
            let mut draw_conv_ledger = |rc: D2D_RECT_F,
                                        c: &crate::hud_data::HudConv,
                                        title: &str,
                                        is_side: bool| {
                fill_subcard(rt, pal, rc, 10.0);
                if is_side {
                    if let Ok(pb) = rt.CreateSolidColorBrush(&rgba(167, 139, 250, 0.36), None) {
                        rt.DrawRoundedRectangle(
                            &rrect(rc.left + 0.5, rc.top + 0.5, rc.right - 0.5, rc.bottom - 0.5, 10.0),
                            &pb,
                            1.0,
                            None,
                        );
                    }
                }
                let usd_r = if is_side && snap.sides.len() > 1 {
                    rc.right - 80.0
                } else {
                    rc.right - 12.0
                };
                if is_side {
                    if let Ok(bp) = rt.CreateSolidColorBrush(&pal.purple, None) {
                        draw_text(rt, &gfx.f_xs, title, rectf(rc.left + 12.0, rc.top + 8.0, usd_r - 70.0, rc.top + 24.0), &bp, -1, true);
                    }
                } else {
                    draw_text(rt, &gfx.f_xs, title, rectf(rc.left + 12.0, rc.top + 8.0, usd_r - 70.0, rc.top + 24.0), &b_dim, -1, true);
                }
                let usd_s = format!("≈ ${:.2}", c.est_usd);
                draw_badge(rt, &gfx.f_xs, &usd_s, rectf(usd_r - 64.0, rc.top + 7.0, usd_r, rc.top + 25.0), pal.ok_bg, pal.ok, None, 5.0);

                if is_side && snap.sides.len() > 1 {
                    let prc = rectf(rc.right - 74.0, rc.top + 7.0, rc.right - 56.0, rc.top + 25.0);
                    let nrc = rectf(rc.right - 30.0, rc.top + 7.0, rc.right - 12.0, rc.top + 25.0);
                    hits.push(HitBox { id: HitId::ConvSidePrev, rect: prc });
                    hits.push(HitBox { id: HitId::ConvSideNext, rect: nrc });
                    draw_badge(rt, &gfx.f_xs, "‹", prc, if hover == HitId::ConvSidePrev { pal.elev_bg } else { pal.sub_bg }, pal.fg_muted, Some(pal.border), 4.0);
                    let ns = format!("{}/{}", s_idx + 1, snap.sides.len());
                    draw_text(rt, &gfx.f_xs, &ns, rectf(rc.right - 56.0, rc.top + 7.0, rc.right - 30.0, rc.top + 25.0), &b_dim, 0, true);
                    draw_badge(rt, &gfx.f_xs, "›", nrc, if hover == HitId::ConvSideNext { pal.elev_bg } else { pal.sub_bg }, pal.fg_muted, Some(pal.border), 4.0);
                }

                let tot_s = fmt_tokens_compact(c.sum_total);
                draw_text(rt, &gfx.f_lg_b, &tot_s, rectf(rc.left + 12.0, rc.top + 27.0, rc.left + 145.0, rc.top + 52.0), &b_fg, -1, true);
                let meta_s = if c.latest_tps > 0.0 {
                    format!("{:.1}% 上文 · {:.1} tok/s", c.ctx_pct, c.latest_tps)
                } else {
                    format!("{:.1}% 上文 · {} 步", c.ctx_pct, c.step_count)
                };
                draw_badge(
                    rt,
                    &gfx.f_xs,
                    &meta_s,
                    rectf(rc.right - 165.0, rc.top + 30.0, rc.right - 12.0, rc.top + 49.0),
                    if is_side { pal.purple_bg } else { pal.blue_bg },
                    if is_side { pal.purple } else { pal.blue },
                    None,
                    6.0,
                );
                rt.DrawLine(pt(rc.left + 12.0, rc.top + 56.0), pt(rc.right - 12.0, rc.top + 56.0), &b_hair, 1.0, None);

                let rows = [
                    ("新增输入 (Fresh Input)", fmt_tokens_compact(c.sum_input), pal.ok),
                    (
                        "缓存读取 (Cache Read)",
                        format!("{} ({:.1}%)", fmt_tokens_compact(c.sum_cache_read), c.cache_hit_pct),
                        pal.blue,
                    ),
                    ("模型输出 (Output)", fmt_tokens_compact(c.sum_output), pal.warn),
                ];
                for (i, (lbl, val, col)) in rows.iter().enumerate() {
                    let ry = rc.top + 61.0 + (i as f32) * 23.0;
                    draw_text(rt, &gfx.f_xs, lbl, rectf(rc.left + 12.0, ry, rc.left + 195.0, ry + 20.0), &b_muted, -1, true);
                    if let Ok(vb) = rt.CreateSolidColorBrush(col, None) {
                        draw_text(rt, &gfx.f_mono_sm, val, rectf(rc.left + 195.0, ry, rc.right - 12.0, ry + 20.0), &vb, 1, true);
                    }
                }
            };

            let c1 = rectf(area.left, area.top, area.right, area.top + 134.0);
            draw_conv_ledger(c1, &snap.conv, "主对话累计 Token", false);

            let c2 = rectf(area.left, c1.bottom + 8.0, area.right, c1.bottom + 144.0);
            let side_hd = format!("侧边对话 /btw · {}", side_c.title);
            draw_conv_ledger(c2, side_c, &side_hd, true);

            let c3 = rectf(area.left, c2.bottom + 8.0, area.right, area.bottom);
            fill_subcard(rt, pal, c3, 10.0);
            let t_hd = format!("今日全对话汇总（{} 场活跃 · 含主/侧）", snap.today.conv_count);
            draw_text(rt, &gfx.f_xs, &t_hd, rectf(c3.left + 12.0, c3.top + 8.0, c3.right - 140.0, c3.top + 24.0), &b_dim, -1, true);
            let save_s = format!("缓存省 ≈ ${:.2}", snap.today.saved_usd);
            draw_badge(rt, &gfx.f_xs, &save_s, rectf(c3.right - 126.0, c3.top + 7.0, c3.right - 12.0, c3.top + 25.0), pal.ok_bg, pal.ok, None, 5.0);

            let t_tot = fmt_tokens_compact(snap.today.sum_total);
            if let Ok(bb) = rt.CreateSolidColorBrush(&pal.blue, None) {
                draw_text(rt, &gfx.f_lg_b, &t_tot, rectf(c3.left + 12.0, c3.top + 27.0, c3.left + 180.0, c3.top + 52.0), &bb, -1, true);
            }
            let eq_s = format!("等效 ≈ ${:.2}", snap.today.est_usd);
            draw_text(rt, &gfx.f_xs, &eq_s, rectf(c3.right - 130.0, c3.top + 31.0, c3.right - 12.0, c3.top + 48.0), &b_muted, 1, true);
            rt.DrawLine(pt(c3.left + 12.0, c3.top + 56.0), pt(c3.right - 12.0, c3.top + 56.0), &b_hair, 1.0, None);

            let kw = (c3.right - c3.left - 24.0) / 3.0;
            let minis = [
                ("今日新增输入", fmt_tokens_compact(snap.today.sum_input), pal.ok),
                ("缓存读取", format!("{} ({:.0}%)", fmt_tokens_compact(snap.today.sum_cache_read), snap.today.cache_hit_pct), pal.blue),
                ("今日总输出", fmt_tokens_compact(snap.today.sum_output), pal.warn),
            ];
            for (i, (k, v, col)) in minis.iter().enumerate() {
                let mx = c3.left + 12.0 + (i as f32) * kw;
                draw_text(rt, &gfx.f_xs, k, rectf(mx, c3.top + 63.0, mx + kw - 4.0, c3.top + 79.0), &b_dim, -1, true);
                if let Ok(vb) = rt.CreateSolidColorBrush(col, None) {
                    draw_text(rt, &gfx.f_mono_sm, v, rectf(mx, c3.top + 81.0, mx + kw - 4.0, c3.bottom - 6.0), &vb, -1, true);
                }
            }
            return;
        }

        // Standard 2-Card Layout when no /btw side conversations exist
        let c1 = rectf(area.left, area.top, area.right, area.top + 188.0);
        fill_subcard(rt, pal, c1, 10.0);
        draw_text(rt, &gfx.f_xs, "当前主对话累计 Token（对话级）", rectf(c1.left + 12.0, c1.top + 10.0, c1.right - 80.0, c1.top + 26.0), &b_dim, -1, true);
        let usd_s = format!("≈ ${:.2}", snap.conv.est_usd);
        draw_badge(rt, &gfx.f_xs, &usd_s, rectf(c1.right - 74.0, c1.top + 9.0, c1.right - 12.0, c1.top + 27.0), pal.ok_bg, pal.ok, None, 5.0);

        let tot_s = fmt_tokens_compact(snap.conv.sum_total);
        draw_text(rt, &gfx.f_xl_b, &tot_s, rectf(c1.left + 12.0, c1.top + 32.0, c1.right - 12.0, c1.top + 66.0), &b_fg, -1, true);
        rt.DrawLine(pt(c1.left + 12.0, c1.top + 74.0), pt(c1.right - 12.0, c1.top + 74.0), &b_hair, 1.0, None);

        let rows = [
            ("新增输入 (Fresh Input)", fmt_tokens_compact(snap.conv.sum_input), pal.ok),
            (
                "缓存读取 (Cache Read)",
                format!("{} ({:.1}% 命中)", fmt_tokens_compact(snap.conv.sum_cache_read), snap.conv.cache_hit_pct),
                pal.blue,
            ),
            ("模型输出 (Output)", fmt_tokens_compact(snap.conv.sum_output), pal.warn),
        ];
        for (i, (lbl, val, col)) in rows.iter().enumerate() {
            let ry = c1.top + 84.0 + (i as f32) * 32.0;
            draw_text(rt, &gfx.f_sm, lbl, rectf(c1.left + 12.0, ry, c1.left + 195.0, ry + 24.0), &b_muted, -1, true);
            if let Ok(vb) = rt.CreateSolidColorBrush(col, None) {
                draw_text(rt, &gfx.f_mono_b, val, rectf(c1.left + 195.0, ry, c1.right - 12.0, ry + 24.0), &vb, 1, true);
            }
        }

        let c2 = rectf(area.left, c1.bottom + 12.0, area.right, area.bottom);
        fill_subcard(rt, pal, c2, 10.0);
        let t_hd = format!("今日全对话汇总（{} 场活跃对话）", snap.today.conv_count);
        draw_text(rt, &gfx.f_xs, &t_hd, rectf(c2.left + 12.0, c2.top + 10.0, c2.right - 12.0, c2.top + 26.0), &b_dim, -1, true);
        let t_tot = fmt_tokens_compact(snap.today.sum_total);
        if let Ok(bb) = rt.CreateSolidColorBrush(&pal.blue, None) {
            draw_text(rt, &gfx.f_xl_b, &t_tot, rectf(c2.left + 12.0, c2.top + 32.0, c2.left + 180.0, c2.top + 66.0), &bb, -1, true);
        }
        let save_s = format!("缓存节省 ≈ ${:.2}", snap.today.saved_usd);
        draw_badge(rt, &gfx.f_xs, &save_s, rectf(c2.right - 128.0, c2.top + 38.0, c2.right - 12.0, c2.top + 58.0), pal.ok_bg, pal.ok, None, 6.0);
        rt.DrawLine(pt(c2.left + 12.0, c2.top + 74.0), pt(c2.right - 12.0, c2.top + 74.0), &b_hair, 1.0, None);

        let t_rows = [
            ("今日新增输入", fmt_tokens_compact(snap.today.sum_input), pal.ok),
            ("今日缓存读取", format!("{} ({:.1}%)", fmt_tokens_compact(snap.today.sum_cache_read), snap.today.cache_hit_pct), pal.blue),
            ("今日输出 / 等效费用", format!("{} · ≈ ${:.2}", fmt_tokens_compact(snap.today.sum_output), snap.today.est_usd), pal.warn),
        ];
        for (i, (lbl, val, col)) in t_rows.iter().enumerate() {
            let ry = c2.top + 84.0 + (i as f32) * 32.0;
            draw_text(rt, &gfx.f_sm, lbl, rectf(c2.left + 12.0, ry, c2.left + 165.0, ry + 24.0), &b_muted, -1, true);
            if let Ok(vb) = rt.CreateSolidColorBrush(col, None) {
                draw_text(rt, &gfx.f_mono_sm, val, rectf(c2.left + 165.0, ry, c2.right - 12.0, ry + 24.0), &vb, 1, true);
            }
        }
    }
}

fn save_wic_png(wic: &IWICImagingFactory, bmp: &IWICBitmap, w_px: u32, h_px: u32, path: &Path) -> windows::core::Result<()> {
    unsafe {
        let stream = wic.CreateStream()?;
        let hpath = HSTRING::from(path.as_os_str());
        stream.InitializeFromFilename(&hpath, GENERIC_WRITE.0)?;
        let enc = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        let mut bag = None;
        enc.CreateNewFrame(&mut frame, &mut bag)?;
        let frame = frame.unwrap();
        frame.Initialize(None)?;
        frame.SetSize(w_px, h_px)?;
        let mut fmt = GUID_WICPixelFormat32bppPBGRA;
        frame.SetPixelFormat(&mut fmt)?;
        frame.WriteSource(bmp, std::ptr::null())?;
        frame.Commit()?;
        enc.Commit()?;
        Ok(())
    }
}

pub fn dump_hud_preview_pngs(out_dir: &Path) -> Result<Vec<String>, String> {
    let _ = fs::create_dir_all(out_dir);
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let res = (|| -> windows::core::Result<Vec<String>> {
        let gfx = Gfx::new()?;
        let snap_dark = build_sample_hud_snapshot(true);
        let mut snap_dark_1m = snap_dark.clone();
        snap_dark_1m.apply_ctx_scale("1m");
        let mut snap_compact = snap_dark.clone();
        snap_compact.pill_items = vec!["q5".into(), "ctx".into(), "tps".into()];
        let snap_light = build_sample_hud_snapshot(false);
        let dpi = 192.0f32; // Crisp 2x HiDPI verification
        let jobs = [
            ("hud_pill_dark.png", &snap_dark, false, false, 0usize, 0usize),
            ("hud_pill_side_dark.png", &snap_dark, false, false, 0usize, 1usize),
            ("hud_pill_light.png", &snap_light, false, false, 0usize, 0usize),
            ("hud_pill_side_light.png", &snap_light, false, false, 0usize, 1usize),
            ("hud_pill_compact_dark.png", &snap_compact, false, false, 0usize, 0usize),
            ("hud_mini_dark.png", &snap_dark, false, true, 0usize, 0usize),
            ("hud_mini_light.png", &snap_light, false, true, 0usize, 0usize),
            ("hud_tab0_quota_dark.png", &snap_dark, true, false, 0usize, 0usize),
            ("hud_tab1_context_dark.png", &snap_dark, true, false, 1usize, 0usize),
            ("hud_tab1_context_side_dark.png", &snap_dark, true, false, 1usize, 1usize),
            ("hud_tab1_context_1m_dark.png", &snap_dark_1m, true, false, 1usize, 0usize),
            ("hud_tab2_speed_dark.png", &snap_dark, true, false, 2usize, 0usize),
            ("hud_tab3_total_dark.png", &snap_dark, true, false, 3usize, 0usize),
            ("hud_tab0_quota_light.png", &snap_light, true, false, 0usize, 0usize),
        ];
        let mut saved = Vec::new();
        for (fname, snap, exp, mini, tab, scope) in jobs {
            let (bmp, wp, hp, _) = render_hud_bitmap(&gfx, snap, exp, mini, tab, scope, HitId::None, false, dpi)?;
            let full = out_dir.join(fname);
            save_wic_png(&gfx.wic, &bmp, wp, hp, &full)?;
            saved.push(full.display().to_string());
        }
        Ok(saved)
    })();
    unsafe { CoUninitialize() };
    res.map_err(|e| format!("HUD PNG dump failed: {e}"))
}

// ── Native Win32 Window Tracking & Layered Presentation ──────────────────────

#[allow(dead_code)]
struct TargetWin {
    hwnd: HWND,
    pid: u32,
    rect: RECT,
    title: String,
}

fn proc_basename(pid: u32) -> String {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(h);
        if !ok || len == 0 {
            return String::new();
        }
        let s = String::from_utf16_lossy(&buf[..len as usize]);
        s.rsplit('\\').next().unwrap_or("").to_ascii_lowercase()
    }
}

fn proc_basename_cached(pid: u32, cache: &mut PidExeCache) -> String {
    cache.get_or_fetch(pid, Instant::now(), proc_basename)
}

fn try_reuse_ag_window(hwnd: HWND, hud_hwnd: HWND, cache: &mut PidExeCache) -> Option<TargetWin> {
    if hwnd.0.is_null() || hwnd == hud_hwnd {
        return None;
    }
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() || is_window_cloaked(hwnd) {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || proc_basename_cached(pid, cache) != "antigravity.exe" {
            return None;
        }
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_err() {
            return None;
        }
        if (r.right - r.left) < 460 || (r.bottom - r.top) < 280 {
            return None;
        }
        let mut tbuf = [0u16; 256];
        let tlen = GetWindowTextW(hwnd, &mut tbuf);
        let title = if tlen > 0 {
            String::from_utf16_lossy(&tbuf[..tlen as usize])
        } else {
            String::new()
        };
        Some(TargetWin {
            hwnd,
            pid,
            rect: r,
            title,
        })
    }
}

fn find_antigravity_window(hud_hwnd: HWND, cache: &mut PidExeCache) -> Option<TargetWin> {
    struct Ctx<'a> {
        hud: HWND,
        fg: HWND,
        cache: &'a mut PidExeCache,
        best: Option<TargetWin>,
    }
    unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> windows::Win32::Foundation::BOOL {
        let ctx = &mut *(lparam.0 as *mut Ctx<'_>);
        if hwnd == ctx.hud
            || !IsWindowVisible(hwnd).as_bool()
            || IsIconic(hwnd).as_bool()
            || is_window_cloaked(hwnd)
        {
            return true.into();
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return true.into();
        }
        let exe = proc_basename_cached(pid, ctx.cache);
        if exe != "antigravity.exe" {
            return true.into();
        }
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_err() {
            return true.into();
        }
        let w = r.right - r.left;
        let h = r.bottom - r.top;
        if w < 460 || h < 280 {
            return true.into();
        }
        let mut tbuf = [0u16; 256];
        let tlen = GetWindowTextW(hwnd, &mut tbuf);
        let title = if tlen > 0 {
            String::from_utf16_lossy(&tbuf[..tlen as usize])
        } else {
            String::new()
        };
        let cand = TargetWin { hwnd, pid, rect: r, title };
        if hwnd == ctx.fg {
            ctx.best = Some(cand);
            return false.into();
        }
        if ctx.best.is_none() {
            ctx.best = Some(cand);
        }
        true.into()
    }

    unsafe {
        let mut ctx = Ctx {
            hud: hud_hwnd,
            fg: GetForegroundWindow(),
            cache,
            best: None,
        };
        let _ = EnumWindows(Some(cb), LPARAM(&mut ctx as *mut Ctx<'_> as isize));
        ctx.best
    }
}

fn rects_overlap(a: &RECT, b: &RECT) -> bool {
    a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top
}

fn window_occluder_rect(hwnd: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    let hr = unsafe {
        DwmGetWindowAttribute(
            hwnd.0 as isize,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut r as *mut RECT).cast::<std::ffi::c_void>(),
            std::mem::size_of::<RECT>() as u32,
        )
    };
    if hr == 0 && r.right > r.left && r.bottom > r.top {
        return Some(r);
    }
    unsafe { GetWindowRect(hwnd, &mut r).ok().map(|_| r) }
}

fn should_ignore_occluder(
    cloaked: bool,
    ex_style: u32,
    lwa_alpha: Option<u8>,
    exe: &str,
) -> bool {
    if cloaked {
        return true;
    }
    if (ex_style & WS_EX_TRANSPARENT.0) != 0 {
        return true;
    }
    if (ex_style & WS_EX_LAYERED.0) != 0 {
        if let Some(alpha) = lwa_alpha {
            if alpha <= OCCLUDER_MIN_ALPHA {
                return true;
            }
        }
    }
    exe == "antigravity.exe" || exe == "explorer.exe"
}

fn is_rect_occluded_above(
    ag_hwnd: HWND,
    hud_hwnd: HWND,
    pill_rc: &RECT,
    cache: &mut PidExeCache,
) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg == ag_hwnd || fg == hud_hwnd {
            return false;
        }
        let mut cur = ag_hwnd;
        for _ in 0..48 {
            let Ok(prev) = GetWindow(cur, GW_HWNDPREV) else {
                break;
            };
            if prev.0.is_null() {
                break;
            }
            cur = prev;
            if cur == hud_hwnd || !IsWindowVisible(cur).as_bool() || IsIconic(cur).as_bool() {
                continue;
            }
            let cloaked = is_window_cloaked(cur);
            let ex_style = GetWindowLongW(cur, GWL_EXSTYLE) as u32;
            let lwa_alpha = if (ex_style & WS_EX_LAYERED.0) != 0 {
                let mut alpha = 255u8;
                let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
                if GetLayeredWindowAttributes(cur, None, Some(&mut alpha), Some(&mut flags)).is_ok()
                    && (flags.0 & LWA_ALPHA.0) != 0
                {
                    Some(alpha)
                } else {
                    None
                }
            } else {
                None
            };
            if should_ignore_occluder(cloaked, ex_style, lwa_alpha, "") {
                continue;
            }
            let Some(r) = window_occluder_rect(cur) else {
                continue;
            };
            if (r.right - r.left) >= 120 && (r.bottom - r.top) >= 80 && rects_overlap(&r, pill_rc) {
                let mut pid = 0u32;
                GetWindowThreadProcessId(cur, Some(&mut pid));
                let exe = proc_basename_cached(pid, cache);
                if should_ignore_occluder(cloaked, ex_style, lwa_alpha, &exe) {
                    continue;
                }
                return true;
            }
        }
    }
    false
}

fn present_layered(hwnd: HWND, bmp: &IWICBitmap, w_px: u32, h_px: u32, x: i32, y: i32) {
    unsafe {
        let lock_rc = WICRect {
            X: 0,
            Y: 0,
            Width: w_px as i32,
            Height: h_px as i32,
        };
        let Ok(lock) = bmp.Lock(&lock_rc, WICBitmapLockRead.0 as u32) else {
            return;
        };
        let mut buf_size = 0u32;
        let mut src_ptr: *mut u8 = std::ptr::null_mut();
        if lock.GetDataPointer(&mut buf_size, &mut src_ptr).is_err() || src_ptr.is_null() {
            return;
        }
        let stride = lock.GetStride().unwrap_or(w_px * 4) as usize;

        let mem_dc = CreateCompatibleDC(None);
        if mem_dc.is_invalid() {
            return;
        }
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w_px as i32,
                biHeight: -(h_px as i32), // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut dst_bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let Ok(dib) = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut dst_bits, None, 0) else {
            let _ = DeleteDC(mem_dc);
            return;
        };
        if !dst_bits.is_null() {
            let row_bytes = (w_px as usize) * 4;
            let dst = dst_bits as *mut u8;
            for row in 0..(h_px as usize) {
                std::ptr::copy_nonoverlapping(
                    src_ptr.add(row * stride),
                    dst.add(row * row_bytes),
                    row_bytes,
                );
            }
        }
        let old = SelectObject(mem_dc, dib);
        let pt_dst = POINT { x, y };
        let pt_src = POINT { x: 0, y: 0 };
        let sz = SIZE {
            cx: w_px as i32,
            cy: h_px as i32,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let _ = UpdateLayeredWindow(
            hwnd,
            None,
            Some(&pt_dst),
            Some(&sz),
            mem_dc,
            Some(&pt_src),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
        SelectObject(mem_dc, old);
        let _ = DeleteObject(dib);
        let _ = DeleteDC(mem_dc);
    }
}

struct HudApp {
    hwnd: HWND,
    gfx: Gfx,
    stop_ev: HANDLE,
    wake_ev: HANDLE,
    uia: UiaMonitor,
    ui_probe: AgUiProbe,
    last_uia_rev: u64,
    storage_cache: AppStorageCache,
    storage_path: Option<std::path::PathBuf>,
    storage_main_cid: String,
    storage_title_key: String,
    last_storage_check: Instant,
    hover_timer_active: bool,
    last_hover_zone: PaneZone,
    last_focus_zone: PaneZone,
    manual_scope: Option<usize>,
    snap: HudSnapshot,
    expanded: bool,
    minimized: bool,
    active_tab: usize,
    conv_scope: usize,
    hover: HitId,
    hits: Vec<HitBox>,
    dpi: f32,
    visible: bool,
    last_x: i32,
    last_y: i32,
    last_w: u32,
    last_h: u32,
    last_ag_hwnd: HWND,
    last_ag_title: String,
    last_ag_rect: RECT,
    last_fg_hwnd: HWND,
    last_enum_at: Instant,
    last_rect_change_at: Option<Instant>,
    ag_absent_since: Option<Instant>,
    track_interval_ms: u32,
    data_interval_ms: u32,
    global_win_hook: HWINEVENTHOOK,
    ag_pid_hook: HWINEVENTHOOK,
    hooked_ag_pid: u32,
    pid_cache: PidExeCache,
    has_ag: bool,
    offset_right: i32,
    offset_top: i32,
    dragging: bool,
    drag_moved: bool,
    drag_start_cursor: POINT,
    drag_start_off_r: i32,
    drag_start_off_t: i32,
    tracking_leave: bool,
    refreshing: Arc<AtomicBool>,
    last_data_poll: Instant,
    last_auto_poll_check: Instant,
    dirty: bool,
}

thread_local! {
    static HUD_APP: RefCell<Option<HudApp>> = const { RefCell::new(None) };
}

impl HudApp {
    fn hit_test(&self, px_x: i32, px_y: i32) -> HitId {
        let scale = self.dpi / 96.0;
        let x = (px_x as f32) / scale;
        let y = (px_y as f32) / scale;
        for hb in &self.hits {
            if x >= hb.rect.left && x <= hb.rect.right && y >= hb.rect.top && y <= hb.rect.bottom {
                return hb.id;
            }
        }
        HitId::None
    }

    fn compute_pos(&self) -> (i32, i32, u32, u32) {
        let (w_dip, h_dip) = canvas_size_dips(&self.snap, self.expanded, self.minimized, self.conv_scope);
        let scale = self.dpi / 96.0;
        let w_px = (w_dip * scale).round().max(1.0) as u32;
        let h_px = (h_dip * scale).round().max(1.0) as u32;
        let off_r_px = (self.offset_right as f32 * scale).round() as i32;
        let title_low = self.last_ag_title.to_ascii_lowercase();
        let on_plugin_page = self.snap.avoid_plugin_page
            && (self.last_ag_title.contains("额度监控") || title_low.contains("quota monitor"));
        // Avoid overlapping plugin topbar buttons when viewing Quota Monitor
        let eff_off_t = if on_plugin_page && self.offset_top > 12 && self.offset_top <= 120 {
            DEFAULT_HUD_OFFSET_TOP
        } else {
            self.offset_top
        };
        let off_t_px = (eff_off_t as f32 * scale).round() as i32;
        let pad_px = (PAD * scale).round() as i32;
        // Pin right edge to ag.right - off_r_px, and clamp left edge so narrow windows never clip the pill
        let raw_x = self.last_ag_rect.right - off_r_px - (w_px as i32) + pad_px;
        let min_x = self.last_ag_rect.left + 4 - pad_px;
        let max_x = (self.last_ag_rect.right - (w_px as i32) + pad_px).max(min_x);
        let x = raw_x.clamp(min_x, max_x);
        let y = if self.minimized {
            self.last_ag_rect.top + 1
        } else {
            let max_y = (self.last_ag_rect.bottom - (PILL_H * scale).round() as i32 - 8).max(self.last_ag_rect.top);
            (self.last_ag_rect.top + off_t_px - pad_px).clamp(self.last_ag_rect.top - pad_px, max_y)
        };
        (x, y, w_px, h_px)
    }

    fn clamp_conv_scope(&mut self) {
        if self.snap.sides.is_empty() {
            self.conv_scope = 0;
        } else if self.conv_scope > self.snap.sides.len() {
            self.conv_scope = 1;
        }
    }

    fn repaint_and_place(&mut self) {
        if !self.has_ag {
            return;
        }
        self.clamp_conv_scope();
        let is_ref = self.refreshing.load(Ordering::Relaxed);
        let Ok((bmp, w_px, h_px, hits)) = render_hud_bitmap(
            &self.gfx,
            &self.snap,
            self.expanded,
            self.minimized,
            self.active_tab,
            self.conv_scope,
            self.hover,
            is_ref,
            self.dpi,
        ) else {
            return;
        };
        self.hits = hits;
        let (x, y, _, _) = self.compute_pos();
        present_layered(self.hwnd, &bmp, w_px, h_px, x, y);
        self.last_x = x;
        self.last_y = y;
        self.last_w = w_px;
        self.last_h = h_px;
        self.dirty = false;
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                x,
                y,
                w_px as i32,
                h_px as i32,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
        self.visible = true;
    }

    fn refresh_snapshot(&mut self) {
        let title_opt = (!self.last_ag_title.is_empty()).then_some(self.last_ag_title.as_str());
        let mc = (!self.ui_probe.main_cid.is_empty()).then_some(self.ui_probe.main_cid.as_str());
        let sc = (!self.ui_probe.side_cid.is_empty()).then_some(self.ui_probe.side_cid.as_str());
        let st = (!self.ui_probe.side_title.is_empty()).then_some(self.ui_probe.side_title.as_str());
        self.snap = collect_hud_snapshot_with_uia(title_opt, mc, sc, st);
    }

    fn apply_uia_update(&mut self) {
        let rev = self.uia.revision();
        if rev == self.last_uia_rev {
            return;
        }
        self.last_uia_rev = rev;
        let probe = self.uia.latest();
        let side_cid_changed = probe.side_cid != self.ui_probe.side_cid && !probe.side_cid.is_empty();
        let conv_ids_changed = probe.main_cid != self.ui_probe.main_cid
            || probe.side_cid != self.ui_probe.side_cid
            || probe.side_title != self.ui_probe.side_title
            || probe.has_side_pane != self.ui_probe.has_side_pane;
        self.ui_probe = probe;
        if side_cid_changed {
            self.manual_scope = None;
            if self.conv_scope > 1 {
                self.conv_scope = 1;
            }
        }
        if conv_ids_changed {
            self.refresh_snapshot();
            self.dirty = true;
        }
    }

    fn refresh_storage_probe(
        &mut self,
        ag_hwnd: HWND,
        force_title: bool,
        force_layout: bool,
    ) -> bool {
        if self.uia.is_enabled() {
            return false;
        }
        let Some(path) = self.storage_path.clone() else {
            return false;
        };
        let title_mismatch = self.last_ag_title != self.storage_title_key;
        if !force_title
            && !force_layout
            && !title_mismatch
            && self.last_storage_check.elapsed() < STORAGE_CHECK_INTERVAL
        {
            return false;
        }
        self.last_storage_check = Instant::now();
        if force_title || title_mismatch {
            self.storage_title_key = self.last_ag_title.clone();
            self.storage_main_cid = if self.last_ag_title.is_empty() {
                String::new()
            } else {
                resolve_main_cid_from_window_title(&self.last_ag_title).unwrap_or_default()
            };
        }
        let (layout_opt, _file_changed) = self.storage_cache.load_if_changed(&path);
        let Some(layout) = layout_opt else {
            return false;
        };
        let Some(client_box) = window_client_box_screen(ag_hwnd) else {
            return false;
        };
        let probe = build_probe_from_app_storage(
            layout,
            ag_hwnd.0 as isize,
            client_box,
            self.dpi,
            &self.storage_main_cid,
            "",
        );
        let side_cid_changed =
            probe.side_cid != self.ui_probe.side_cid && !probe.side_cid.is_empty();
        let side_closed = self.ui_probe.has_side_pane && !probe.has_side_pane;
        let conv_ids_changed = probe.main_cid != self.ui_probe.main_cid
            || probe.side_cid != self.ui_probe.side_cid
            || probe.has_side_pane != self.ui_probe.has_side_pane;
        self.ui_probe = probe;
        if side_cid_changed {
            self.manual_scope = None;
            if self.conv_scope > 1 {
                self.conv_scope = 1;
            }
        } else if side_closed {
            self.manual_scope = None;
            self.last_hover_zone = PaneZone::None;
            self.conv_scope = 0;
        }
        conv_ids_changed
    }

    fn update_hover_timer(&mut self, ag_fg: bool) {
        let desired = should_run_hover_timer(
            self.visible,
            ag_fg,
            self.minimized,
            self.dragging,
            self.snap.side_follow,
            self.ui_probe.has_side_pane,
        );
        if desired != self.hover_timer_active {
            self.hover_timer_active = desired;
            unsafe {
                if desired {
                    let _ = SetTimer(self.hwnd, TIMER_HOVER_ID, HOVER_POLL_INTERVAL_MS, None);
                } else {
                    let _ = KillTimer(self.hwnd, TIMER_HOVER_ID);
                }
            }
        }
    }

    fn sync_hover_scope(&mut self, ag_hwnd: HWND) -> bool {
        if !self.snap.side_follow {
            self.manual_scope = None;
            if !self.expanded && self.conv_scope != 0 {
                self.conv_scope = 0;
                return true;
            }
            return false;
        }
        if self.dragging {
            return false;
        }
        // If no side pane is open right now, don't stay stuck on historical closed side chats.
        if !self.ui_probe.has_side_pane {
            if self.manual_scope.is_none() && self.conv_scope != 0 {
                self.conv_scope = 0;
                self.last_hover_zone = PaneZone::None;
                return true;
            }
            return false;
        }
        let mut cur = POINT::default();
        if unsafe { GetCursorPos(&mut cur).is_err() } {
            return false;
        }
        // Keep current target frozen while pointer is hovering the HUD pill or expanded card
        if self.visible
            && cur.x >= self.last_x
            && cur.x < self.last_x + (self.last_w as i32)
            && cur.y >= self.last_y
            && cur.y < self.last_y + (self.last_h as i32)
        {
            return false;
        }
        let z = classify_cursor_zone(&self.ui_probe, cur.x, cur.y);
        let prev_scope = self.conv_scope;
        if z != PaneZone::None {
            if z != self.last_hover_zone {
                self.manual_scope = None;
                self.last_hover_zone = z;
            }
            if self.manual_scope.is_none() {
                self.conv_scope = if z == PaneZone::Side && !self.snap.sides.is_empty() {
                    1
                } else {
                    0
                };
            }
        } else if self.uia.is_enabled() {
            let ag_fg = unsafe { GetForegroundWindow() == ag_hwnd };
            let fz = self.ui_probe.focused_zone;
            if ag_fg && fz != self.last_focus_zone {
                self.last_focus_zone = fz;
                if self.manual_scope.is_none() && fz != PaneZone::None {
                    self.conv_scope = if fz == PaneZone::Side && !self.snap.sides.is_empty() {
                        1
                    } else {
                        0
                    };
                }
            }
        }
        self.conv_scope != prev_scope
    }

    fn ensure_ag_pid_hook(&mut self, pid: u32) {
        if pid == self.hooked_ag_pid {
            return;
        }
        unsafe {
            if !self.ag_pid_hook.0.is_null() {
                let _ = UnhookWinEvent(self.ag_pid_hook);
                self.ag_pid_hook = HWINEVENTHOOK::default();
            }
            self.hooked_ag_pid = 0;
            if pid != 0 {
                let h = SetWinEventHook(
                    EVENT_OBJECT_DESTROY,
                    EVENT_OBJECT_NAMECHANGE,
                    None,
                    Some(hud_win_event_proc),
                    pid,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                );
                if !h.0.is_null() {
                    self.ag_pid_hook = h;
                    self.hooked_ag_pid = pid;
                }
            }
        }
    }

    fn unhook_win_events(&mut self) {
        WIN_EVENT_HUD_HWND.store(0, Ordering::Release);
        WIN_EVENT_AG_HWND.store(0, Ordering::Release);
        WIN_EVENT_PENDING.store(false, Ordering::Release);
        unsafe {
            if !self.ag_pid_hook.0.is_null() {
                let _ = UnhookWinEvent(self.ag_pid_hook);
                self.ag_pid_hook = HWINEVENTHOOK::default();
            }
            self.hooked_ag_pid = 0;
            if !self.global_win_hook.0.is_null() {
                let _ = UnhookWinEvent(self.global_win_hook);
                self.global_win_hook = HWINEVENTHOOK::default();
            }
        }
    }

    fn event_hooks_ready(&self) -> bool {
        !self.global_win_hook.0.is_null() && (!self.has_ag || !self.ag_pid_hook.0.is_null())
    }

    fn update_track_timer(&mut self, ag_fg: bool) {
        let recent_rect = self
            .last_rect_change_at
            .map(|t| t.elapsed() < Duration::from_millis(500))
            .unwrap_or(false);
        let desired = desired_track_interval_ms(
            self.has_ag,
            ag_fg,
            self.dragging,
            recent_rect,
            self.expanded,
            self.event_hooks_ready(),
        );
        if desired != self.track_interval_ms {
            self.track_interval_ms = desired;
            unsafe {
                let _ = SetTimer(self.hwnd, TIMER_TRACK_ID, desired, None);
            }
        }
    }

    fn update_data_timer(&mut self, ag_fg: bool) {
        let is_running =
            self.snap.conv.is_running || self.snap.sides.iter().any(|s| s.is_running);
        let desired = desired_data_interval_ms(self.visible, ag_fg, is_running, self.expanded);
        if desired != self.data_interval_ms {
            self.data_interval_ms = desired;
            unsafe {
                let _ = SetTimer(self.hwnd, TIMER_DATA_ID, desired, None);
            }
        }
    }

    fn handle_wake_signal(&mut self) {
        self.refresh_snapshot();
        self.minimized = self.snap.minimized;
        if self.minimized {
            self.expanded = false;
        }
        self.dirty = true;
        self.track_tick();
    }

    fn resolve_ag_target(&mut self) -> Option<TargetWin> {
        let fg = unsafe { GetForegroundWindow() };
        let fg_changed = fg != self.last_fg_hwnd;
        if fg_changed {
            self.last_fg_hwnd = fg;
        }

        // Fast-path: check if fg switched directly to another Antigravity window
        if fg_changed && !fg.0.is_null() && fg != self.hwnd && fg != self.last_ag_hwnd {
            if let Some(fg_win) = try_reuse_ag_window(fg, self.hwnd, &mut self.pid_cache) {
                self.last_enum_at = Instant::now();
                return Some(fg_win);
            }
        }

        // Reuse cached Antigravity HWND in O(1) without EnumWindows when valid & foreground
        // (or within ENUM_FALLBACK_INTERVAL when background)
        if !self.last_ag_hwnd.0.is_null()
            && (self.last_ag_hwnd == fg || self.last_enum_at.elapsed() < ENUM_FALLBACK_INTERVAL)
        {
            if let Some(cached) =
                try_reuse_ag_window(self.last_ag_hwnd, self.hwnd, &mut self.pid_cache)
            {
                return Some(cached);
            }
        }

        self.last_enum_at = Instant::now();
        find_antigravity_window(self.hwnd, &mut self.pid_cache)
    }

    fn track_tick(&mut self) {
        unsafe {
            if WaitForSingleObject(self.stop_ev, 0).0 == 0 {
                self.uia.stop();
                let _ = DestroyWindow(self.hwnd);
                return;
            }
            if WaitForSingleObject(self.wake_ev, 0).0 == 0 {
                let _ = ResetEvent(self.wake_ev);
                self.refresh_snapshot();
                self.minimized = self.snap.minimized;
                if self.minimized {
                    self.expanded = false;
                }
                self.dirty = true;
            }
        }

        let Some(target) = self.resolve_ag_target() else {
            self.last_ag_hwnd = HWND::default();
            WIN_EVENT_AG_HWND.store(0, Ordering::Release);
            self.ensure_ag_pid_hook(0);
            self.uia.clear_target();
            if self.visible {
                unsafe { let _ = ShowWindow(self.hwnd, SW_HIDE); }
                self.visible = false;
            }
            self.expanded = false;
            self.has_ag = false;
            let absent_since = *self.ag_absent_since.get_or_insert_with(Instant::now);
            if absent_since.elapsed() >= Duration::from_secs(AG_ABSENT_EXIT_SEC) {
                self.uia.stop();
                unsafe { let _ = DestroyWindow(self.hwnd); }
                return;
            }
            self.update_track_timer(false);
            self.update_data_timer(false);
            self.update_hover_timer(false);
            return;
        };
        self.ag_absent_since = None;
        self.last_ag_hwnd = target.hwnd;
        WIN_EVENT_AG_HWND.store(target.hwnd.0 as isize, Ordering::Release);
        self.ensure_ag_pid_hook(target.pid);
        let ag_fg = unsafe {
            let fg = GetForegroundWindow();
            fg == target.hwnd || fg == self.hwnd
        };

        let new_dpi = unsafe {
            let d = GetDpiForWindow(target.hwnd);
            if d >= 96 { d as f32 } else { 96.0 }
        };
        if (new_dpi - self.dpi).abs() > 0.5 {
            self.dpi = new_dpi;
            self.dirty = true;
        }

        let rect_changed = target.rect.left != self.last_ag_rect.left
            || target.rect.top != self.last_ag_rect.top
            || target.rect.right != self.last_ag_rect.right
            || target.rect.bottom != self.last_ag_rect.bottom;
        if rect_changed {
            self.last_rect_change_at = Some(Instant::now());
        }
        let title_changed = target.title != self.last_ag_title;

        self.has_ag = true;
        self.last_ag_rect = target.rect;
        if title_changed {
            self.last_ag_title = target.title.clone();
            self.ui_probe = AgUiProbe::default();
            self.manual_scope = None;
            self.last_hover_zone = PaneZone::None;
            self.conv_scope = 0;
            if self.uia.is_enabled() {
                self.uia.nudge_doc();
            } else {
                let _ = self.refresh_storage_probe(target.hwnd, true, true);
            }
            self.refresh_snapshot();
            self.dirty = true;
        }

        let (x, y, w_px, h_px) = self.compute_pos();
        // Auto-collapse expanded popover when user clicks outside into another region or switches apps
        if self.expanded && !self.dragging {
            let fg = unsafe { GetForegroundWindow() };
            if fg != self.hwnd && fg != target.hwnd {
                self.expanded = false;
                self.dirty = true;
            } else {
                let mut cur = POINT::default();
                let pressed = unsafe {
                    windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(0x01) < 0
                };
                if pressed && unsafe { GetCursorPos(&mut cur).is_ok() } {
                    let inside = cur.x >= self.last_x
                        && cur.x < self.last_x + (self.last_w as i32)
                        && cur.y >= self.last_y
                        && cur.y < self.last_y + (self.last_h as i32);
                    if !inside {
                        self.expanded = false;
                        self.dirty = true;
                    }
                }
            }
        }
        let occ_h = if self.expanded {
            h_px as i32
        } else {
            (PILL_H * (self.dpi / 96.0)) as i32 + 16
        };
        let pill_screen = RECT {
            left: x,
            top: y,
            right: x + w_px as i32,
            bottom: y + occ_h,
        };
        let occluded = !self.dragging
            && is_rect_occluded_above(target.hwnd, self.hwnd, &pill_screen, &mut self.pid_cache);
        let uia_active = !occluded && !self.minimized;
        if self.uia.is_enabled() {
            self.uia
                .set_target_state(target.hwnd, target.rect, self.dpi, uia_active, ag_fg);
            self.apply_uia_update();
        } else if uia_active && self.refresh_storage_probe(target.hwnd, false, rect_changed) {
            self.refresh_snapshot();
            self.dirty = true;
        }
        if uia_active && self.sync_hover_scope(target.hwnd) {
            self.dirty = true;
        }

        if occluded {
            if self.visible {
                unsafe { let _ = ShowWindow(self.hwnd, SW_HIDE); }
                self.visible = false;
            }
            self.update_track_timer(false);
            self.update_data_timer(false);
            self.update_hover_timer(false);
            return;
        }

        if !self.visible || self.dirty || w_px != self.last_w || h_px != self.last_h {
            self.repaint_and_place();
        } else if rect_changed || x != self.last_x || y != self.last_y {
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    x,
                    y,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOSIZE | SWP_SHOWWINDOW,
                );
            }
            self.last_x = x;
            self.last_y = y;
        }
        self.update_track_timer(ag_fg);
        self.update_data_timer(ag_fg);
        self.update_hover_timer(ag_fg);
    }

    fn data_tick(&mut self) {
        let min_gap_ms = (self.data_interval_ms as u64 / 2).max(1200);
        if self.last_data_poll.elapsed() < Duration::from_millis(min_gap_ms) {
            return;
        }
        self.last_data_poll = Instant::now();
        let ag_fg = !self.last_ag_hwnd.0.is_null() && unsafe {
            let fg = GetForegroundWindow();
            fg == self.last_ag_hwnd || fg == self.hwnd
        };
        if !self.visible && !self.expanded {
            self.maybe_auto_refresh();
            self.update_data_timer(ag_fg);
            return;
        }
        let prev_snap = self.snap.clone();
        let prev_off_r = self.offset_right;
        let prev_off_t = self.offset_top;
        let prev_min = self.minimized;
        let prev_exp = self.expanded;

        if self.uia.is_enabled() {
            self.apply_uia_update();
        } else if !self.last_ag_hwnd.0.is_null() && !self.minimized {
            let _ = self.refresh_storage_probe(self.last_ag_hwnd, false, false);
        }
        self.refresh_snapshot();
        if !self.last_ag_hwnd.0.is_null() && !self.minimized && self.sync_hover_scope(self.last_ag_hwnd) {
            self.dirty = true;
        }
        if !self.dragging {
            self.offset_right = self.snap.offset_right;
            self.offset_top = self.snap.offset_top;
            self.minimized = self.snap.minimized;
            if self.minimized {
                self.expanded = false;
            }
        }
        let changed = self.dirty
            || self.offset_right != prev_off_r
            || self.offset_top != prev_off_t
            || self.minimized != prev_min
            || self.expanded != prev_exp
            || !self.snap.has_same_display_as(&prev_snap, self.expanded);
        if changed {
            self.dirty = true;
            if self.visible {
                self.repaint_and_place();
            }
        }
        self.maybe_auto_refresh();
        self.update_data_timer(ag_fg);
        self.update_hover_timer(ag_fg);
    }

    fn maybe_auto_refresh(&mut self) {
        if self.last_auto_poll_check.elapsed() < Duration::from_secs(WORKER_HEARTBEAT_SEC) {
            return;
        }
        self.last_auto_poll_check = Instant::now();
        if self.refreshing.load(Ordering::Relaxed) {
            return;
        }
        let now = now_epoch();
        let st = load_state_arc();
        let stagger = if read_notify_port().is_some() {
            HUD_FALLBACK_STAGGER_SEC
        } else {
            0.0
        };
        let any_running = self.snap.conv.is_running || self.snap.sides.iter().any(|s| s.is_running);
        let do_active = should_trigger_active_poll(&st, now, stagger)
            && (any_running || has_recent_transcript_activity(ACTIVE_TRANSCRIPT_WINDOW_SEC, now));
        let do_reset = !do_active && self.has_ag && needs_reset_crossing_poll(&st, now, stagger);
        if !do_active && !do_reset {
            return;
        }
        if self.refreshing.swap(true, Ordering::SeqCst) {
            return;
        }
        let flag = self.refreshing.clone();
        thread::spawn(move || {
            if do_active {
                let _ = tick_active_poll(None);
            } else {
                let _ = tick_reset_check();
            }
            flag.store(false, Ordering::SeqCst);
            wake_hud();
        });
        self.dirty = true;
        if self.visible {
            self.repaint_and_place();
        }
    }

    fn trigger_refresh(&mut self) {
        if self.refreshing.swap(true, Ordering::SeqCst) {
            return;
        }
        let flag = self.refreshing.clone();
        thread::spawn(move || {
            let _ = tick(true, None);
            flag.store(false, Ordering::SeqCst);
            wake_hud();
        });
        self.dirty = true;
        self.repaint_and_place();
    }
}

unsafe extern "system" fn hud_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TIMER => {
            HUD_APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    if wparam.0 == TIMER_TRACK_ID {
                        app.track_tick();
                    } else if wparam.0 == TIMER_DATA_ID {
                        app.data_tick();
                    } else if wparam.0 == TIMER_HOVER_ID {
                        let ag_hwnd = app.last_ag_hwnd;
                        if !ag_hwnd.0.is_null() && app.visible && !app.minimized && !app.dragging {
                            let mut need_repaint = false;
                            if !app.uia.is_enabled()
                                && app.last_storage_check.elapsed() >= STORAGE_CHECK_INTERVAL
                                && app.refresh_storage_probe(ag_hwnd, false, false)
                            {
                                app.refresh_snapshot();
                                need_repaint = true;
                            }
                            if app.sync_hover_scope(ag_hwnd) {
                                need_repaint = true;
                            }
                            if need_repaint {
                                app.repaint_and_place();
                            }
                            let ag_fg = unsafe {
                                let fg = GetForegroundWindow();
                                fg == ag_hwnd || fg == app.hwnd
                            };
                            app.update_hover_timer(ag_fg);
                        } else {
                            app.update_hover_timer(false);
                        }
                    }
                }
            });
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            HUD_APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    if !app.tracking_leave {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut tme);
                        app.tracking_leave = true;
                    }
                    if app.dragging {
                        let mut cur = POINT::default();
                        let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut cur);
                        let dx = cur.x - app.drag_start_cursor.x;
                        let dy = cur.y - app.drag_start_cursor.y;
                        if dx.abs() > 4 || dy.abs() > 4 {
                            app.drag_moved = true;
                        }
                        if app.drag_moved {
                            let scale = app.dpi / 96.0;
                            let pill_w = if app.minimized {
                                MINI_W
                            } else {
                                compute_pill_metrics(&app.snap, app.conv_scope).total_w
                            };
                            let max_r = (((app.last_ag_rect.right - app.last_ag_rect.left) as f32 / scale) - pill_w - 12.0).max(20.0) as i32;
                            let new_r = (app.drag_start_off_r - (dx as f32 / scale).round() as i32).clamp(12, max_r);
                            app.offset_right = new_r;
                            if !app.minimized {
                                let max_t = (((app.last_ag_rect.bottom - app.last_ag_rect.top) as f32 / scale) - 48.0).clamp(120.0, 1200.0) as i32;
                                let raw_t = (app.drag_start_off_t + (dy as f32 / scale).round() as i32).clamp(0, max_t);
                                // Magnetic snap to titlebar baseline when dragged near top edge
                                app.offset_top = if raw_t <= 12 { DEFAULT_HUD_OFFSET_TOP } else { raw_t };
                            }
                            let (nx, ny, _, _) = app.compute_pos();
                            let _ = SetWindowPos(
                                app.hwnd,
                                HWND_TOPMOST,
                                nx,
                                ny,
                                0,
                                0,
                                SWP_NOACTIVATE | SWP_NOSIZE,
                            );
                            app.last_x = nx;
                            app.last_y = ny;
                        }
                        return;
                    }
                    let hit = app.hit_test(x, y);
                    if hit != app.hover {
                        app.hover = hit;
                        app.repaint_and_place();
                    }
                }
            });
            LRESULT(0)
        }
        WM_MOUSELEAVE_MSG => {
            HUD_APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.tracking_leave = false;
                    if app.hover != HitId::None {
                        app.hover = HitId::None;
                        app.repaint_and_place();
                    }
                }
            });
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let mut handled = false;
            HUD_APP.with(|cell| {
                if let Some(app) = cell.borrow().as_ref() {
                    let cid = match app.hover {
                        HitId::DragGrip => IDC_SIZEALL,
                        HitId::None => IDC_ARROW,
                        _ => IDC_HAND,
                    };
                    if let Ok(c) = LoadCursorW(None, cid) {
                        SetCursor(c);
                        handled = true;
                    }
                }
            });
            if handled {
                LRESULT(1)
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            HUD_APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    let hit = app.hit_test(x, y);
                    match hit {
                        HitId::DragGrip | HitId::PillToggle | HitId::MiniRestore => {
                            let mut cur = POINT::default();
                            let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut cur);
                            app.dragging = true;
                            app.drag_moved = false;
                            app.drag_start_cursor = cur;
                            app.drag_start_off_r = app.offset_right;
                            app.drag_start_off_t = app.offset_top;
                            app.update_track_timer(true);
                            SetCapture(hwnd);
                        }
                        HitId::Tab(idx) => {
                            if app.active_tab != idx {
                                app.active_tab = idx;
                                app.repaint_and_place();
                            }
                        }
                        HitId::ConvScopeMain => {
                            app.conv_scope = 0;
                            app.manual_scope = Some(0);
                            app.last_hover_zone = PaneZone::None;
                            if app.active_tab == 0 {
                                app.active_tab = 1;
                            }
                            app.repaint_and_place();
                        }
                        HitId::ConvScopeSide => {
                            if !app.snap.sides.is_empty() {
                                if app.conv_scope == 0 {
                                    app.conv_scope = 1;
                                }
                                app.manual_scope = Some(app.conv_scope);
                                app.last_hover_zone = PaneZone::None;
                                if app.active_tab == 0 {
                                    app.active_tab = 1;
                                }
                                app.repaint_and_place();
                            }
                        }
                        HitId::ConvSidePrev => {
                            if !app.snap.sides.is_empty() {
                                let n = app.snap.sides.len();
                                let cur = if app.conv_scope > 0 { (app.conv_scope - 1).min(n - 1) } else { 0 };
                                let next = if cur == 0 { n - 1 } else { cur - 1 };
                                app.conv_scope = next + 1;
                                app.manual_scope = Some(app.conv_scope);
                                app.repaint_and_place();
                            }
                        }
                        HitId::ConvSideNext => {
                            if !app.snap.sides.is_empty() {
                                let n = app.snap.sides.len();
                                let cur = if app.conv_scope > 0 { (app.conv_scope - 1).min(n - 1) } else { 0 };
                                let next = (cur + 1) % n;
                                app.conv_scope = next + 1;
                                app.manual_scope = Some(app.conv_scope);
                                app.repaint_and_place();
                            }
                        }
                        HitId::BtnRefresh => {
                            app.trigger_refresh();
                        }
                        HitId::BtnCollapse => {
                            app.expanded = false;
                            app.manual_scope = None;
                            app.last_hover_zone = PaneZone::None;
                            app.hover = HitId::None;
                            app.repaint_and_place();
                        }
                        HitId::BtnHideHud => {
                            app.minimized = true;
                            app.expanded = false;
                            app.manual_scope = None;
                            app.hover = HitId::None;
                            app.snap.minimized = true;
                            app.repaint_and_place();
                            if let Some(m) = json!({"hud_minimized": true}).as_object() {
                                let _ = update_config(m);
                            }
                        }
                        HitId::BtnCtxScale500k => {
                            if app.snap.ctx_scale != "500k" {
                                app.snap.apply_ctx_scale("500k");
                                app.repaint_and_place();
                                if let Some(m) = json!({"hud_ctx_scale": "500k"}).as_object() {
                                    let _ = update_config(m);
                                }
                            }
                        }
                        HitId::BtnCtxScale1m => {
                            if app.snap.ctx_scale != "1m" {
                                app.snap.apply_ctx_scale("1m");
                                app.repaint_and_place();
                                if let Some(m) = json!({"hud_ctx_scale": "1m"}).as_object() {
                                    let _ = update_config(m);
                                }
                            }
                        }
                        HitId::BtnPillItem(idx) => {
                            if let Some(&key) = PILL_ITEM_KEYS.get(idx) {
                                if app.snap.toggle_pill_item(key) {
                                    app.repaint_and_place();
                                    if let Some(m) = json!({"hud_pill_items": app.snap.pill_items}).as_object() {
                                        let _ = update_config(m);
                                    }
                                }
                            }
                        }
                        HitId::BtnSideFollow => {
                            app.snap.side_follow = !app.snap.side_follow;
                            app.manual_scope = None;
                            app.last_hover_zone = PaneZone::None;
                            if !app.snap.side_follow {
                                app.conv_scope = 0;
                            }
                            app.repaint_and_place();
                            app.update_hover_timer(true);
                            if let Some(m) = json!({"hud_side_follow": app.snap.side_follow}).as_object() {
                                let _ = update_config(m);
                            }
                        }
                        HitId::None => {}
                    }
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            HUD_APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    if app.dragging {
                        app.dragging = false;
                        let _ = ReleaseCapture();
                        if app.drag_moved {
                            if app.minimized {
                                if let Some(m) = json!({"hud_offset_right": app.offset_right}).as_object() {
                                    let _ = update_config(m);
                                }
                            } else if let Some(m) = json!({
                                "hud_offset_right": app.offset_right,
                                "hud_offset_top": app.offset_top
                            })
                            .as_object()
                            {
                                let _ = update_config(m);
                            }
                        } else if app.minimized {
                            app.minimized = false;
                            app.expanded = false;
                            app.hover = HitId::None;
                            app.snap.minimized = false;
                            app.repaint_and_place();
                            if let Some(m) = json!({"hud_minimized": false}).as_object() {
                                let _ = update_config(m);
                            }
                        } else {
                            app.expanded = !app.expanded;
                            if !app.expanded {
                                app.manual_scope = None;
                                app.last_hover_zone = PaneZone::None;
                            } else if app.conv_scope > 0 && app.active_tab == 0 {
                                app.active_tab = 1;
                            }
                            app.repaint_and_place();
                        }
                        app.update_track_timer(true);
                        app.update_data_timer(true);
                        app.update_hover_timer(true);
                    }
                }
            });
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            // Right-click on mini triangle exits HUD; on expanded card collapses; on pill resets anchor position
            HUD_APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    if app.minimized {
                        if let Some(m) = json!({"hud_enabled": false, "hud_minimized": false}).as_object() {
                            let _ = update_config(m);
                        }
                        app.uia.stop();
                        let _ = DestroyWindow(hwnd);
                    } else if app.expanded {
                        app.expanded = false;
                        app.repaint_and_place();
                    } else {
                        app.offset_right = DEFAULT_HUD_OFFSET_RIGHT;
                        app.offset_top = DEFAULT_HUD_OFFSET_TOP;
                        app.repaint_and_place();
                        if let Some(m) = json!({
                            "hud_offset_right": DEFAULT_HUD_OFFSET_RIGHT,
                            "hud_offset_top": DEFAULT_HUD_OFFSET_TOP
                        })
                        .as_object()
                        {
                            let _ = update_config(m);
                        }
                    }
                }
            });
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = KillTimer(hwnd, TIMER_TRACK_ID);
            let _ = KillTimer(hwnd, TIMER_DATA_ID);
            let _ = KillTimer(hwnd, TIMER_HOVER_ID);
            HUD_APP.with(|cell| {
                if let Ok(mut g) = cell.try_borrow_mut() {
                    if let Some(app) = g.as_mut() {
                        app.unhook_win_events();
                        app.uia.stop();
                    }
                }
            });
            PostQuitMessage(0);
            LRESULT(0)
        }
        m if m == WM_HUD_WIN_EVENT => {
            WIN_EVENT_PENDING.store(false, Ordering::Release);
            HUD_APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.track_tick();
                }
            });
            LRESULT(0)
        }
        m if m == WM_HUD_UIA_UPDATED => {
            HUD_APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.apply_uia_update();
                    if !app.last_ag_hwnd.0.is_null() && app.visible {
                        let ag_hwnd = app.last_ag_hwnd;
                        if app.sync_hover_scope(ag_hwnd) {
                            app.dirty = true;
                        }
                    }
                    if app.dirty && app.visible {
                        app.repaint_and_place();
                    }
                }
            });
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

pub fn run_floating_hud() -> Result<(), String> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let mutex = CreateMutexA(None, true, PCSTR(HUD_MUTEX_NAME.as_ptr()))
            .map_err(|e| format!("CreateMutex failed: {e}"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(mutex);
            return Ok(());
        }
        let stop_ev = CreateEventA(None, true, false, PCSTR(HUD_STOP_EVENT_NAME.as_ptr()))
            .map_err(|e| format!("CreateEvent stop failed: {e}"))?;
        let wake_ev = CreateEventA(None, true, false, PCSTR(HUD_WAKE_EVENT_NAME.as_ptr()))
            .map_err(|e| format!("CreateEvent wake failed: {e}"))?;

        let _ = fs::write(
            hud_pid_path(),
            json!({"pid": std::process::id()}).to_string(),
        );
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);

        let gfx = Gfx::new().map_err(|e| format!("Direct2D/DirectWrite init failed: {e}"))?;
        let hinst = GetModuleHandleW(None).map_err(|e| format!("GetModuleHandle failed: {e}"))?;
        let cls_name = w!("QuotaMatrixFloatingHudWndV1");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(hud_wndproc),
            hInstance: hinst.into(),
            lpszClassName: cls_name,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            cls_name,
            w!("Quota Matrix HUD"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            hinst,
            None,
        )
        .map_err(|e| format!("CreateWindowExW failed: {e}"))?;

        let snap = collect_hud_snapshot_with_uia(None, None, None, None);
        let off_r = snap.offset_right;
        let off_t = snap.offset_top;
        let init_min = snap.minimized;
        // Zero-UIA by default: avoids forcing Chromium/Electron AXTree active inside Antigravity.
        let uia = UiaMonitor::start_or_disabled(hwnd.0 as isize);

        WIN_EVENT_HUD_HWND.store(hwnd.0 as isize, Ordering::Release);
        WIN_EVENT_AG_HWND.store(0, Ordering::Release);
        WIN_EVENT_PENDING.store(false, Ordering::Release);
        let global_win_hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_MINIMIZEEND,
            None,
            Some(hud_win_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );

        HUD_APP.with(|cell| {
            *cell.borrow_mut() = Some(HudApp {
                hwnd,
                gfx,
                stop_ev,
                wake_ev,
                uia,
                ui_probe: AgUiProbe::default(),
                last_uia_rev: 0,
                storage_cache: AppStorageCache::default(),
                storage_path: antigravity_app_storage_path(),
                storage_main_cid: String::new(),
                storage_title_key: String::new(),
                last_storage_check: Instant::now() - STORAGE_CHECK_INTERVAL,
                hover_timer_active: false,
                last_hover_zone: PaneZone::None,
                last_focus_zone: PaneZone::None,
                manual_scope: None,
                snap,
                expanded: false,
                minimized: init_min,
                active_tab: 0,
                conv_scope: 0,
                hover: HitId::None,
                hits: Vec::new(),
                dpi: 96.0,
                visible: false,
                last_x: 0,
                last_y: 0,
                last_w: 0,
                last_h: 0,
                last_ag_hwnd: HWND::default(),
                last_ag_title: String::new(),
                last_ag_rect: RECT::default(),
                last_fg_hwnd: HWND::default(),
                last_enum_at: Instant::now() - ENUM_FALLBACK_INTERVAL,
                last_rect_change_at: None,
                ag_absent_since: None,
                track_interval_ms: 0,
                data_interval_ms: 0,
                global_win_hook,
                ag_pid_hook: HWINEVENTHOOK::default(),
                hooked_ag_pid: 0,
                pid_cache: PidExeCache::new(PID_CACHE_TTL, PID_CACHE_EMPTY_TTL, PID_CACHE_MAX_ENTRIES),
                has_ag: false,
                offset_right: off_r,
                offset_top: off_t,
                dragging: false,
                drag_moved: false,
                drag_start_cursor: POINT::default(),
                drag_start_off_r: off_r,
                drag_start_off_t: off_t,
                tracking_leave: false,
                refreshing: Arc::new(AtomicBool::new(false)),
                last_data_poll: Instant::now(),
                last_auto_poll_check: Instant::now(),
                dirty: true,
            });
        });

        // Initial immediate dock attempt + event-driven adaptive timers
        HUD_APP.with(|cell| {
            if let Some(app) = cell.borrow_mut().as_mut() {
                app.track_tick();
            }
        });

        let wait_handles = [stop_ev, wake_ev];
        'msg_loop: loop {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    break 'msg_loop;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let wait_rc =
                MsgWaitForMultipleObjects(Some(&wait_handles), false, INFINITE, QS_ALLINPUT);
            if wait_rc == WAIT_OBJECT_0 {
                let _ = DestroyWindow(hwnd);
            } else if wait_rc.0 == WAIT_OBJECT_0.0 + 1 {
                let _ = ResetEvent(wake_ev);
                HUD_APP.with(|cell| {
                    if let Some(app) = cell.borrow_mut().as_mut() {
                        app.handle_wake_signal();
                    }
                });
            }
        }

        HUD_APP.with(|cell| {
            if let Some(app) = cell.borrow_mut().as_mut() {
                app.unhook_win_events();
            }
            *cell.borrow_mut() = None;
        });
        let _ = fs::remove_file(hud_pid_path());
        CoUninitialize();
        let _ = CloseHandle(wake_ev);
        let _ = CloseHandle(stop_ev);
        let _ = CloseHandle(mutex);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pid_exe_cache_ttl_and_bound() {
        let mut cache = PidExeCache::new(Duration::from_secs(45), Duration::from_secs(5), 2);
        let t0 = Instant::now();
        let mut calls = 0usize;

        let e1 = cache.get_or_fetch(100, t0, |_| {
            calls += 1;
            "antigravity.exe".to_string()
        });
        assert_eq!(e1, "antigravity.exe");
        assert_eq!(calls, 1);

        // Cache hit within TTL
        let e1b = cache.get_or_fetch(100, t0 + Duration::from_secs(10), |_| {
            calls += 1;
            "other.exe".to_string()
        });
        assert_eq!(e1b, "antigravity.exe");
        assert_eq!(calls, 1);

        // Empty result expires sooner (5s)
        let em = cache.get_or_fetch(200, t0, |_| {
            calls += 1;
            String::new()
        });
        assert_eq!(em, "");
        assert_eq!(calls, 2);
        let em2 = cache.get_or_fetch(200, t0 + Duration::from_secs(6), |_| {
            calls += 1;
            "late.exe".to_string()
        });
        assert_eq!(em2, "late.exe");
        assert_eq!(calls, 3);

        // Exceeding max_entries stays bounded
        let _ = cache.get_or_fetch(300, t0 + Duration::from_secs(10), |_| "a.exe".into());
        assert!(cache.entries.len() <= 2);

        // Recycled PID after TTL refreshes
        let e1c = cache.get_or_fetch(100, t0 + Duration::from_secs(46), |_| {
            calls += 1;
            "recycled.exe".to_string()
        });
        assert_eq!(e1c, "recycled.exe");
    }

    #[test]
    fn test_desired_track_interval_ms() {
        // Fallback polling mode (without WinEventHook)
        assert_eq!(desired_track_interval_ms(true, true, true, false, false, false), 33);
        assert_eq!(desired_track_interval_ms(true, true, false, true, false, false), 33);
        assert_eq!(desired_track_interval_ms(true, true, false, false, true, false), 120);
        assert_eq!(desired_track_interval_ms(true, true, false, false, false, false), 120);
        assert_eq!(desired_track_interval_ms(true, false, false, false, false, false), 400);
        assert_eq!(desired_track_interval_ms(false, false, false, false, false, false), 800);

        // Event-driven mode (with SetWinEventHook active)
        assert_eq!(desired_track_interval_ms(true, true, true, false, false, true), 33);
        assert_eq!(desired_track_interval_ms(true, true, false, false, true, true), 120);
        assert_eq!(desired_track_interval_ms(true, true, false, true, false, true), 1500);
        assert_eq!(desired_track_interval_ms(true, true, false, false, false, true), 1500);
        assert_eq!(desired_track_interval_ms(true, false, false, false, false, true), 2500);
        assert_eq!(desired_track_interval_ms(false, false, false, false, false, true), 2500);
    }

    #[test]
    fn test_desired_data_interval_ms() {
        assert_eq!(desired_data_interval_ms(false, false, false, false), 10_000);
        assert_eq!(desired_data_interval_ms(true, true, true, false), 2_500);
        assert_eq!(desired_data_interval_ms(true, true, false, true), 2_500);
        assert_eq!(desired_data_interval_ms(true, true, false, false), 5_000);
        assert_eq!(desired_data_interval_ms(true, false, false, false), 10_000);
    }

    #[test]
    fn test_should_ignore_occluder() {
        let normal = 0u32;
        let click_through = WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0;
        let layered = WS_EX_LAYERED.0;
        // Cloaked shell/UWP windows (e.g. TextInputHost, SystemSettings)
        assert!(should_ignore_occluder(true, normal, None, "textinputhost.exe"));
        // Transparent click-through overlays (e.g. Cua.AgentCursorOverlay)
        assert!(should_ignore_occluder(false, click_through, None, "cua-driver.exe"));
        // Fully or nearly invisible layered windows (e.g. NVIDIA GeForce Overlay alpha=0)
        assert!(should_ignore_occluder(false, layered, Some(0), "nvidia overlay.exe"));
        assert!(should_ignore_occluder(false, layered, Some(10), "helper.exe"));
        // Visible layered overlay stays a valid occluder
        assert!(!should_ignore_occluder(false, layered, Some(255), "overlay.exe"));
        assert!(!should_ignore_occluder(false, layered, None, "overlay.exe"));
        // Own app and explorer shell are ignored
        assert!(should_ignore_occluder(false, normal, None, "antigravity.exe"));
        assert!(should_ignore_occluder(false, normal, None, "explorer.exe"));
        // Normal opaque foreground/covering windows still occlude properly
        assert!(!should_ignore_occluder(false, normal, None, "msedge.exe"));
        assert!(!should_ignore_occluder(false, normal, None, "weixin.exe"));
    }

    #[test]
    fn test_should_run_hover_timer() {
        assert!(should_run_hover_timer(true, true, false, false, true, true));
        assert!(!should_run_hover_timer(false, true, false, false, true, true));
        assert!(!should_run_hover_timer(true, false, false, false, true, true));
        assert!(!should_run_hover_timer(true, true, true, false, true, true));
        assert!(!should_run_hover_timer(true, true, false, true, true, true));
        assert!(!should_run_hover_timer(true, true, false, false, false, true));
        assert!(!should_run_hover_timer(true, true, false, false, true, false));
    }
}
