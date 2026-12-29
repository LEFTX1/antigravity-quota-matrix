use crate::agy_client::iso_to_epoch;
use crate::analytics::{dispatch_score_detailed, display_name_for, effective_pool};
use crate::constants::{
    is_gemini_label, normalize_label, RECOMMEND_FLOOR, WEEKLY_LIMIT_FRACTION,
};
use crate::core::apply_record;
use crate::storage::{load_state, load_state_arc, lock_path, now_epoch, save_state};
use serde_json::{json, Map, Value};
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, IsTerminal, Read, Write};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

const STDIN_MAX_BYTES: u64 = 256 * 1024;
const STDIN_READ_TIMEOUT_MS: u64 = 800;
const PASSIVE_SYNC_THROTTLE_SEC: f64 = 30.0;
const PASSIVE_SYNC_DELTA_THRESHOLD: f64 = 0.01;
const DEFAULT_TERMINAL_WIDTH: usize = 100;

const ANSI_RESET: &str = "\x1b[0m";
const ANSI_DIM: &str = "\x1b[2m";
const ANSI_BOLD: &str = "\x1b[1m";
const ANSI_RED: &str = "\x1b[31m";
const ANSI_GREEN: &str = "\x1b[32m";
const ANSI_YELLOW: &str = "\x1b[33m";
const ANSI_CYAN: &str = "\x1b[36m";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BucketGroup {
    Gemini,
    ThirdParty,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BucketWindow {
    FiveHour,
    Weekly,
}

#[derive(Debug, Clone)]
struct ParsedBucket {
    id: String,
    group: BucketGroup,
    window: BucketWindow,
    remaining_fraction: Option<f64>,
    reset_epoch: f64,
    reset_in_sec: Option<f64>,
    disabled: bool,
}

impl ParsedBucket {
    fn future_reset_in_sec(&self, now: f64) -> Option<f64> {
        if let Some(s) = self.reset_in_sec {
            if s > 0.0 {
                return Some(s);
            }
        }
        if self.reset_epoch > now {
            return Some(self.reset_epoch - now);
        }
        None
    }

    fn is_week_locked(&self, now: f64) -> bool {
        if self.window != BucketWindow::Weekly || self.disabled {
            return false;
        }
        let Some(frac) = self.remaining_fraction else {
            return false;
        };
        if frac > WEEKLY_LIMIT_FRACTION {
            return false;
        }
        // Locked if reset is unknown/0 or still in the future
        let reset_past = self.reset_in_sec.is_none()
            && self.reset_epoch > 0.0
            && self.reset_epoch <= now;
        !reset_past
    }
}

#[derive(Debug, Clone, Default)]
struct ModelInfo {
    id: String,
    display_name: String,
    effort: String,
    quota_bucket: Option<String>,
}

#[derive(Debug, Clone)]
struct StatuslineInput {
    email: String,
    plan_tier: String,
    conversation_id: String,
    model: ModelInfo,
    buckets: BTreeMap<String, ParsedBucket>,
    ctx_used_pct: Option<f64>,
    cost_total_usd: Option<f64>,
    terminal_width: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WidthTier {
    Compact,
    Standard,
    Rich,
}

impl WidthTier {
    fn from_width(width: usize) -> Self {
        if width < 80 {
            WidthTier::Compact
        } else if width <= 120 {
            WidthTier::Standard
        } else {
            WidthTier::Rich
        }
    }
}

// ---------------------------------------------------------------------------
// Fast non-blocking OS lock interoperable with `storage::state_lock()`
// ---------------------------------------------------------------------------

struct FastStateLockGuard {
    file: Option<File>,
}

#[cfg(windows)]
fn try_os_lock_nb(file: &File) -> bool {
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
fn os_unlock_nb(file: &File) {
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
fn try_os_lock_nb(file: &File) -> bool {
    use std::os::unix::io::AsRawFd;
    extern "C" {
        fn flock(fd: i32, operation: i32) -> i32;
    }
    const LOCK_EX: i32 = 2;
    const LOCK_NB: i32 = 4;
    unsafe { flock(file.as_raw_fd(), LOCK_EX | LOCK_NB) == 0 }
}

#[cfg(unix)]
fn os_unlock_nb(file: &File) {
    use std::os::unix::io::AsRawFd;
    extern "C" {
        fn flock(fd: i32, operation: i32) -> i32;
    }
    const LOCK_UN: i32 = 8;
    unsafe {
        let _ = flock(file.as_raw_fd(), LOCK_UN);
    }
}

impl Drop for FastStateLockGuard {
    fn drop(&mut self) {
        if let Some(f) = self.file.take() {
            os_unlock_nb(&f);
            drop(f);
        }
    }
}

/// Acquires the shared `state.lock` with a tight <=10ms budget so `--statusline` never stalls.
fn try_state_lock_fast() -> Option<FastStateLockGuard> {
    let lp = lock_path();
    if let Some(parent) = lp.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let deadline = Instant::now() + Duration::from_millis(10);
    loop {
        if let Ok(mut f) = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&lp)
        {
            if try_os_lock_nb(&f) {
                let _ = f.set_len(0);
                let _ = write!(f, "{}", std::process::id());
                return Some(FastStateLockGuard { file: Some(f) });
            }
        }
        if Instant::now() >= deadline {
            return None;
        }
        thread::sleep(Duration::from_millis(2));
    }
}

// ---------------------------------------------------------------------------
// Input parsing & quota bucket selection
// ---------------------------------------------------------------------------

fn classify_bucket_group(bucket_id: &str) -> BucketGroup {
    let low = bucket_id.trim().to_ascii_lowercase();
    if low.starts_with("3p")
        || low.contains("claude")
        || low.contains("gpt")
        || low.contains("third")
    {
        BucketGroup::ThirdParty
    } else if low.starts_with("gemini") || low.contains("orchestrator") {
        BucketGroup::Gemini
    } else {
        BucketGroup::Other
    }
}

fn classify_bucket_window(bucket_id: &str, future_reset_sec: Option<f64>) -> BucketWindow {
    let low = bucket_id.trim().to_ascii_lowercase();
    if low.contains("week") || low.ends_with("-1w") || low.ends_with("_1w") || low.contains("7d") {
        BucketWindow::Weekly
    } else if low.contains("5h") || low.contains("hour") {
        BucketWindow::FiveHour
    } else if future_reset_sec.is_some_and(|s| s > 24.0 * 3600.0) {
        BucketWindow::Weekly
    } else {
        BucketWindow::FiveHour
    }
}

fn infer_model_group(model: &ModelInfo) -> Option<BucketGroup> {
    let combined = format!("{} {}", model.id, model.display_name)
        .trim()
        .to_ascii_lowercase();
    if combined.is_empty() {
        return None;
    }
    if combined.contains("claude")
        || combined.contains("sonnet")
        || combined.contains("opus")
        || combined.contains("haiku")
        || combined.contains("gpt")
        || combined.contains("openai")
        || combined.contains("anthropic")
        || combined.contains("codex")
        || combined.starts_with("o1")
        || combined.starts_with("o3")
        || combined.starts_with("o4")
    {
        return Some(BucketGroup::ThirdParty);
    }
    if combined.contains("gemini")
        || combined.contains("orchestrator")
        || combined.contains("neon")
        || combined.contains("carbon")
        || combined.contains("hydrogen")
        || combined.contains("helium")
        || combined.contains("argon")
        || combined.contains("flash")
    {
        return Some(BucketGroup::Gemini);
    }
    None
}

fn parse_context_used_pct(cw: &Value) -> Option<f64> {
    let obj = cw.as_object()?;
    if let Some(used) = obj.get("used_percentage").and_then(|v| v.as_f64()) {
        if used.is_finite() {
            // Standard agy/Claude Code sends 0..100, but handle 0..1 fractional payloads defensively
            let rem = obj.get("remaining_percentage").and_then(|v| v.as_f64());
            let is_unit_scale = used > 0.0
                && used <= 1.0
                && rem.is_some_and(|r| r >= 0.0 && r <= 1.0 && ((used + r) - 1.0).abs() < 0.05);
            let pct = if is_unit_scale { used * 100.0 } else { used };
            return Some(pct.clamp(0.0, 100.0));
        }
    }
    if let Some(rem) = obj.get("remaining_percentage").and_then(|v| v.as_f64()) {
        if rem.is_finite() {
            let pct = if rem > 0.0 && rem <= 1.0 {
                (1.0 - rem) * 100.0
            } else {
                100.0 - rem
            };
            return Some(pct.clamp(0.0, 100.0));
        }
    }
    let size = obj
        .get("context_window_size")
        .and_then(|v| v.as_f64())
        .filter(|&s| s > 0.0)?;
    let usage_tokens = obj.get("current_usage").and_then(|u| {
        if let Some(n) = u.as_f64() {
            Some(n)
        } else if let Some(uo) = u.as_object() {
            let mut sum = 0.0;
            let mut any = false;
            for k in [
                "input_tokens",
                "cache_read_input_tokens",
                "cache_creation_input_tokens",
                "cache_read_tokens",
                "output_tokens",
            ] {
                if let Some(n) = uo.get(k).and_then(|v| v.as_f64()) {
                    sum += n.max(0.0);
                    any = true;
                }
            }
            if any { Some(sum) } else { None }
        } else {
            None
        }
    })?;
    Some((usage_tokens / size * 100.0).clamp(0.0, 100.0))
}

fn parse_statusline_payload(payload: &Value, now: f64) -> Option<StatuslineInput> {
    let obj = payload.as_object()?;

    let email = obj
        .get("email")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let plan_tier = obj
        .get("plan_tier")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let conversation_id = obj
        .get("conversation_id")
        .or_else(|| obj.get("conversationId"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("")
        .to_string();

    let model = if let Some(mo) = obj.get("model").and_then(|v| v.as_object()) {
        ModelInfo {
            id: mo
                .get("id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("")
                .to_string(),
            display_name: mo
                .get("display_name")
                .or_else(|| mo.get("displayName"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("")
                .to_string(),
            effort: mo
                .get("effort")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("")
                .to_string(),
            quota_bucket: mo
                .get("quota_bucket")
                .or_else(|| mo.get("quotaBucket"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from),
        }
    } else if let Some(ms) = obj.get("model").and_then(|v| v.as_str()) {
        ModelInfo {
            id: ms.trim().to_string(),
            ..ModelInfo::default()
        }
    } else {
        ModelInfo::default()
    };

    let mut buckets = BTreeMap::new();
    if let Some(qmap) = obj.get("quota").and_then(|v| v.as_object()) {
        for (raw_id, bval) in qmap {
            let Some(bobj) = bval.as_object() else {
                continue;
            };
            let id = raw_id.trim().to_string();
            if id.is_empty() {
                continue;
            }
            let disabled = bobj
                .get("disabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let remaining_fraction = bobj
                .get("remaining_fraction")
                .or_else(|| bobj.get("remainingFraction"))
                .and_then(|v| v.as_f64())
                .filter(|f| f.is_finite())
                .map(|f| f.clamp(0.0, 1.0));
            let reset_in_sec = bobj
                .get("reset_in_seconds")
                .or_else(|| bobj.get("resetInSeconds"))
                .and_then(|v| v.as_f64())
                .filter(|&s| s.is_finite() && s > 0.0);
            let mut reset_epoch = iso_to_epoch(
                bobj.get("reset_time")
                    .or_else(|| bobj.get("resetTime"))
                    .and_then(|v| v.as_str()),
            );
            if reset_epoch <= 0.0 {
                if let Some(sec) = reset_in_sec {
                    reset_epoch = now + sec;
                }
            }
            let fut = reset_in_sec.or_else(|| {
                if reset_epoch > now {
                    Some(reset_epoch - now)
                } else {
                    None
                }
            });
            let group = classify_bucket_group(&id);
            let window = classify_bucket_window(&id, fut);
            buckets.insert(
                id.clone(),
                ParsedBucket {
                    id,
                    group,
                    window,
                    remaining_fraction,
                    reset_epoch,
                    reset_in_sec,
                    disabled,
                },
            );
        }
    }

    let ctx_used_pct = obj.get("context_window").and_then(parse_context_used_pct);

    let cost_total_usd = obj
        .get("cost")
        .and_then(|c| c.get("total_usd"))
        .and_then(|v| v.as_f64())
        .filter(|&u| u.is_finite() && u >= 0.0);

    let terminal_width = obj
        .get("terminal_width")
        .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f.max(0.0) as u64)))
        .map(|w| w as usize)
        .filter(|&w| w > 0)
        .or_else(|| {
            env::var("COLUMNS")
                .ok()
                .and_then(|s| s.trim().parse::<usize>().ok())
                .filter(|&w| w > 0)
        })
        .unwrap_or(DEFAULT_TERMINAL_WIDTH);

    Some(StatuslineInput {
        email,
        plan_tier,
        conversation_id,
        model,
        buckets,
        ctx_used_pct,
        cost_total_usd,
        terminal_width,
    })
}

fn compare_tightest(a: &ParsedBucket, b: &ParsedBucket, now: f64) -> Ordering {
    let fa = a.remaining_fraction.unwrap_or(1.0);
    let fb = b.remaining_fraction.unwrap_or(1.0);
    if (fa - fb).abs() > 1e-9 {
        return fa.partial_cmp(&fb).unwrap_or(Ordering::Equal);
    }
    let ra = a.future_reset_in_sec(now).unwrap_or(f64::INFINITY);
    let rb = b.future_reset_in_sec(now).unwrap_or(f64::INFINITY);
    if (ra - rb).abs() > 1e-6 {
        return ra.partial_cmp(&rb).unwrap_or(Ordering::Equal);
    }
    // Prefer 5h over weekly on exact ties, then lexicographical id
    let wa = if a.window == BucketWindow::FiveHour { 0 } else { 1 };
    let wb = if b.window == BucketWindow::FiveHour { 0 } else { 1 };
    wa.cmp(&wb).then_with(|| a.id.cmp(&b.id))
}

fn select_governing_bucket<'a>(
    input: &'a StatuslineInput,
    now: f64,
) -> Option<&'a ParsedBucket> {
    // 1. Direct lookup via agy v1.6.5+ `model.quota_bucket`
    if let Some(ref qb) = input.model.quota_bucket {
        if let Some(b) = input.buckets.get(qb) {
            if !b.disabled && b.remaining_fraction.is_some() {
                return Some(b);
            }
        }
    }

    // 2. Fallback for agy < v1.6.5 or omitted/disabled quota_bucket
    let target_group = input
        .model
        .quota_bucket
        .as_deref()
        .map(classify_bucket_group)
        .filter(|&g| g != BucketGroup::Other)
        .or_else(|| infer_model_group(&input.model));

    let pick_from = |group_filter: Option<BucketGroup>| -> Option<&'a ParsedBucket> {
        let mut cands: Vec<&'a ParsedBucket> = input
            .buckets
            .values()
            .filter(|b| {
                !b.disabled
                    && b.remaining_fraction.is_some()
                    && group_filter.map(|g| b.group == g).unwrap_or(true)
            })
            .collect();
        cands.sort_by(|a, b| compare_tightest(a, b, now));
        cands.into_iter().next()
    };

    if let Some(group) = target_group {
        pick_from(Some(group))
    } else {
        pick_from(Some(BucketGroup::Gemini)).or_else(|| pick_from(None))
    }
}

fn select_secondary_bucket<'a>(
    input: &'a StatuslineInput,
    gov: &ParsedBucket,
    now: f64,
) -> Option<&'a ParsedBucket> {
    // If governing is already week-locked, do not display a misleading high 5h secondary
    if gov.is_week_locked(now) {
        return None;
    }
    let want_window = match gov.window {
        BucketWindow::FiveHour => BucketWindow::Weekly,
        BucketWindow::Weekly => BucketWindow::FiveHour,
    };
    let mut cands: Vec<&'a ParsedBucket> = input
        .buckets
        .values()
        .filter(|b| {
            b.id != gov.id
                && b.group == gov.group
                && b.window == want_window
                && !b.disabled
                && b.remaining_fraction.is_some()
        })
        .collect();
    cands.sort_by(|a, b| compare_tightest(a, b, now));
    cands.into_iter().next()
}

// ---------------------------------------------------------------------------
// Formatting helpers (ANSI-aware, CJK-width-aware)
// ---------------------------------------------------------------------------

fn style(text: &str, code: &str, use_color: bool) -> String {
    if !use_color || code.is_empty() || text.is_empty() {
        text.to_string()
    } else {
        format!("{code}{text}{ANSI_RESET}")
    }
}

fn quota_color(frac: f64, locked: bool) -> &'static str {
    if locked || frac < RECOMMEND_FLOOR {
        ANSI_RED
    } else if frac < 0.50 {
        ANSI_YELLOW
    } else {
        ANSI_GREEN
    }
}

fn format_pct(frac: f64) -> String {
    let f = frac.clamp(0.0, 1.0);
    if f <= 0.0005 {
        "0%".to_string()
    } else if f < 0.01 {
        "<1%".to_string()
    } else {
        format!("{}%", (f * 100.0).round() as i64)
    }
}

fn format_countdown(secs: f64) -> String {
    if !secs.is_finite() || secs <= 0.0 {
        return String::new();
    }
    if secs < 60.0 {
        return "<1m".to_string();
    }
    let total_min = (secs / 60.0).round() as u64;
    if total_min >= 24 * 60 {
        let total_hours = (secs / 3600.0).round() as u64;
        let days = total_hours / 24;
        let rem_h = total_hours % 24;
        if rem_h > 0 {
            format!("{days}d{rem_h}h")
        } else {
            format!("{days}d")
        }
    } else if total_min >= 60 {
        let h = total_min / 60;
        let m = total_min % 60;
        if m > 0 {
            format!("{h}h{m}m")
        } else {
            format!("{h}h")
        }
    } else {
        format!("{total_min}m")
    }
}

fn format_effort(raw: &str) -> String {
    let low = raw.trim().to_ascii_lowercase();
    match low.as_str() {
        "" => String::new(),
        "xhigh" | "extra_high" | "extra-high" | "extra high" => "XHigh".to_string(),
        "high" => "High".to_string(),
        "medium" | "med" => "Med".to_string(),
        "low" => "Low".to_string(),
        "xlow" | "minimal" | "min" => "Min".to_string(),
        "max" => "Max".to_string(),
        "fast" => "Fast".to_string(),
        "thinking" => "Think".to_string(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        }
    }
}

fn extract_effort_from_text(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if let (Some(l), Some(r)) = (trimmed.rfind('('), trimmed.rfind(')')) {
        if r > l + 1 && r == trimmed.len() - 1 {
            let inside = trimmed[l + 1..r].trim();
            let low = inside.to_ascii_lowercase();
            if matches!(
                low.as_str(),
                "xhigh"
                    | "extra high"
                    | "extra-high"
                    | "extra_high"
                    | "high"
                    | "medium"
                    | "med"
                    | "low"
                    | "xlow"
                    | "minimal"
                    | "max"
                    | "fast"
                    | "thinking"
            ) {
                return Some(format_effort(inside));
            }
        }
    }
    let low = trimmed.to_ascii_lowercase();
    for (suf, lbl) in [
        ("-xhigh", "XHigh"),
        ("-extra-high", "XHigh"),
        ("-extra_high", "XHigh"),
        ("-high", "High"),
        ("-medium", "Med"),
        ("-low", "Low"),
        ("-minimal", "Min"),
    ] {
        if low.ends_with(suf) {
            return Some(lbl.to_string());
        }
    }
    None
}

fn shorten_model_name(model: &ModelInfo, include_effort: bool) -> String {
    let raw_src = if !model.display_name.is_empty() {
        model.display_name.as_str()
    } else {
        model.id.as_str()
    };
    let trimmed = raw_src.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let effort_str = if !model.effort.is_empty() {
        format_effort(&model.effort)
    } else {
        extract_effort_from_text(trimmed)
            .or_else(|| extract_effort_from_text(&model.id))
            .unwrap_or_default()
    };

    // Strip any trailing effort parenthetical or dash suffix before shortening
    let cleaned = normalize_label(trimmed);
    let low = cleaned.to_ascii_lowercase();

    let base = if low.starts_with("orchestrator") {
        if low.contains("helium") {
            "Orch·Helium".to_string()
        } else if low.contains("neon") {
            "Orch·Neon".to_string()
        } else if low.contains("carbon") {
            "Orch·Carbon".to_string()
        } else if low.contains("hydrogen") {
            "Orch·Hydrogen".to_string()
        } else if low.contains("argon") {
            "Orch·Argon".to_string()
        } else {
            "Orch".to_string()
        }
    } else if low == "helium" || (low.starts_with("gemini") && low.contains("helium")) {
        "Helium".to_string()
    } else if low == "neon" || (low.starts_with("gemini") && low.contains("neon")) {
        "Neon".to_string()
    } else if low == "carbon" || (low.starts_with("gemini") && low.contains("carbon")) {
        "Carbon".to_string()
    } else if low == "hydrogen" || (low.starts_with("gemini") && low.contains("hydrogen")) {
        "Hydrogen".to_string()
    } else if low == "argon" || (low.starts_with("gemini") && low.contains("argon")) {
        "Argon".to_string()
    } else if low.starts_with("gemini") {
        // e.g. "Gemini 3 Flash" -> "Flash 3", "Gemini 2.5 Pro" -> "2.5 Pro"
        let rest = cleaned
            .get(6..)
            .map(str::trim)
            .unwrap_or(&cleaned)
            .trim_start_matches(['-', '_', ' ']);
        let rlow = rest.to_ascii_lowercase();
        if rlow.is_empty() {
            "Gemini".to_string()
        } else if rlow.contains("flash") {
            let ver = rest
                .split(|c: char| c.is_whitespace() || c == '-')
                .find(|tok| tok.chars().next().is_some_and(|c| c.is_ascii_digit()));
            if let Some(v) = ver {
                format!("Flash {v}")
            } else {
                "Flash".to_string()
            }
        } else {
            // Replace dashes with spaces for id-only fallback like "gemini-2.5-pro"
            rest.split('-')
                .filter(|s| {
                    !s.is_empty()
                        && !matches!(
                            s.to_ascii_lowercase().as_str(),
                            "xhigh" | "high" | "medium" | "low" | "minimal" | "extra"
                        )
                })
                .map(|tok| {
                    if tok.eq_ignore_ascii_case("pro") {
                        "Pro".to_string()
                    } else {
                        tok.to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join(" ")
        }
    } else if low.starts_with("claude") {
        // e.g. "Claude Opus 4.6" or "claude-opus-4-6" -> "Opus 4.6"
        let rest = cleaned
            .get(6..)
            .map(str::trim)
            .unwrap_or(&cleaned)
            .trim_start_matches(['-', '_', ' ']);
        if rest.contains('-') && !rest.contains(' ') {
            // Parse slug like "opus-4-6" or "sonnet-5-5"
            let parts: Vec<&str> = rest
                .split('-')
                .filter(|s| {
                    !s.is_empty()
                        && !matches!(
                            s.to_ascii_lowercase().as_str(),
                            "xhigh" | "high" | "medium" | "low" | "minimal" | "thinking"
                        )
                })
                .collect();
            if parts.len() >= 3
                && parts[1].chars().all(|c| c.is_ascii_digit())
                && parts[2].chars().all(|c| c.is_ascii_digit())
            {
                let mut ch = parts[0].chars();
                let fam = match ch.next() {
                    Some(c) => format!("{}{}", c.to_uppercase(), ch.as_str()),
                    None => String::new(),
                };
                format!("{fam} {}.{}", parts[1], parts[2])
            } else if !parts.is_empty() {
                parts.join(" ")
            } else {
                "Claude".to_string()
            }
        } else if !rest.is_empty() {
            rest.to_string()
        } else {
            "Claude".to_string()
        }
    } else {
        truncate_display(&cleaned, 20)
    };

    if include_effort && !effort_str.is_empty() {
        format!("{base} ({effort_str})")
    } else {
        base
    }
}

fn shorten_plan_badge(plan: &str) -> String {
    let low = plan.trim().to_ascii_lowercase();
    if low.is_empty() {
        return String::new();
    }
    if low.contains("ultra") {
        "Ultra".to_string()
    } else if low.contains("pro") {
        "Pro".to_string()
    } else if low.contains("team") || low.contains("enterprise") || low.contains("business") {
        "Team".to_string()
    } else if low.contains("free") {
        "Free".to_string()
    } else {
        truncate_display(plan.trim(), 10)
    }
}

fn char_display_width(c: char) -> usize {
    let cp = c as u32;
    if (0x1100..=0x115F).contains(&cp)
        || (0x2E80..=0x303E).contains(&cp)
        || (0x3041..=0x33FF).contains(&cp)
        || (0x3400..=0x4DBF).contains(&cp)
        || (0x4E00..=0x9FFF).contains(&cp)
        || (0xA000..=0xA4CF).contains(&cp)
        || (0xAC00..=0xD7A3).contains(&cp)
        || (0xF900..=0xFAFF).contains(&cp)
        || (0xFE10..=0xFE19).contains(&cp)
        || (0xFE30..=0xFE6F).contains(&cp)
        || (0xFF00..=0xFF60).contains(&cp)
        || (0xFFE0..=0xFFE6).contains(&cp)
        || (0x20000..=0x2FFFD).contains(&cp)
        || (0x30000..=0x3FFFD).contains(&cp)
    {
        2
    } else {
        1
    }
}

pub fn visible_width(s: &str) -> usize {
    let mut width = 0usize;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for nc in chars.by_ref() {
                    if ('@'..='~').contains(&nc) {
                        break;
                    }
                }
            }
            continue;
        }
        if c.is_control() {
            continue;
        }
        width += char_display_width(c);
    }
    width
}

fn truncate_display(s: &str, max_cols: usize) -> String {
    if visible_width(s) <= max_cols {
        return s.to_string();
    }
    if max_cols <= 1 {
        return "…".to_string();
    }
    let mut out = String::new();
    let mut used = 0usize;
    for c in s.chars() {
        let w = char_display_width(c);
        if used + w + 1 > max_cols {
            break;
        }
        out.push(c);
        used += w;
    }
    out.push('…');
    out
}

// ---------------------------------------------------------------------------
// Fleet backup hint from local state.json (read-only)
// ---------------------------------------------------------------------------

fn third_party_effective_state(tp: &Value, now: f64) -> Option<(bool, f64)> {
    let obj = tp.as_object()?;
    let disabled_5h = obj
        .get("disabled_5h")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let disabled_1w = obj
        .get("disabled_1w")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let f1w = if disabled_1w {
        None
    } else {
        obj.get("fraction_1w").and_then(|v| v.as_f64())
    };
    let r1w = obj
        .get("reset_1w")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);

    let week_locked = obj
        .get("week_locked")
        .and_then(|v| v.as_bool())
        .unwrap_or_else(|| {
            f1w.is_some_and(|w| w <= WEEKLY_LIMIT_FRACTION && (r1w <= 0.0 || r1w > now))
        });
    if week_locked {
        return Some((true, 0.0));
    }

    if let Some(ef) = obj.get("effective_fraction").and_then(|v| v.as_f64()) {
        return Some((false, ef.clamp(0.0, 1.0)));
    }
    let f5h = if disabled_5h {
        None
    } else {
        obj.get("fraction_5h").and_then(|v| v.as_f64())
    };
    match (f5h, f1w) {
        (Some(a), Some(b)) => Some((false, a.min(b).clamp(0.0, 1.0))),
        (Some(a), None) => Some((false, a.clamp(0.0, 1.0))),
        (None, Some(b)) => Some((false, b.clamp(0.0, 1.0))),
        (None, None) => None,
    }
}

fn find_fleet_backup_display_name(
    state: &Value,
    current_email: &str,
    group: BucketGroup,
    now: f64,
) -> Option<String> {
    let accts = state.get("accounts").and_then(|v| v.as_object())?;
    let cur = if !current_email.trim().is_empty() {
        current_email.trim()
    } else {
        state
            .get("current")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("")
    };
    let prefer_expiring_weekly = state
        .get("config")
        .and_then(|c| c.get("dispatch_prefer_expiring_weekly"))
        .and_then(|v| v.as_bool())
        .unwrap_or(true);

    if group == BucketGroup::ThirdParty {
        let mut any_has_tp = false;
        let mut best_tp: Option<(f64, String)> = None;
        for (email, acct) in accts {
            if !cur.is_empty() && email.eq_ignore_ascii_case(cur) {
                continue;
            }
            if acct
                .get("suspended")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                continue;
            }
            if let Some(tp) = acct.get("third_party").filter(|v| v.is_object()) {
                any_has_tp = true;
                if let Some((wk_locked, ef)) = third_party_effective_state(tp, now) {
                    if !wk_locked && ef >= RECOMMEND_FLOOR {
                        let dname = display_name_for(acct, email);
                        if best_tp
                            .as_ref()
                            .map(|(best_f, _)| ef > *best_f)
                            .unwrap_or(true)
                        {
                            best_tp = Some((ef, dname));
                        }
                    }
                }
            }
        }
        if best_tp.is_some() {
            return best_tp.map(|(_, name)| name);
        }
        if any_has_tp {
            return None;
        }
    }

    let mut best: Option<(f64, String)> = None;
    for (email, acct) in accts {
        if !cur.is_empty() && email.eq_ignore_ascii_case(cur) {
            continue;
        }
        if acct
            .get("suspended")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            continue;
        }
        let Some(ep) = effective_pool(acct, now) else {
            continue;
        };
        if ep
            .get("is_weekly_out")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            continue;
        }
        let frac = ep.get("fraction").and_then(|v| v.as_f64()).unwrap_or(0.0);
        if frac < RECOMMEND_FLOOR {
            continue;
        }
        let (score, _) =
            dispatch_score_detailed(acct, Some(&ep), false, now, prefer_expiring_weekly);
        let dname = display_name_for(acct, email);
        if best
            .as_ref()
            .map(|(bs, _)| score > *bs)
            .unwrap_or(true)
        {
            best = Some((score, dname));
        }
    }
    best.map(|(_, name)| name)
}

fn current_account_label(state: &Value, email: &str) -> String {
    let clean = email.trim();
    if clean.is_empty() {
        return String::new();
    }
    if let Some(acct) = state
        .get("accounts")
        .and_then(|a| a.get(clean))
    {
        return display_name_for(acct, clean);
    }
    clean.split('@').next().unwrap_or(clean).to_string()
}

// ---------------------------------------------------------------------------
// 1-line ANSI status bar rendering
// ---------------------------------------------------------------------------

fn render_quota_segment(
    bucket: &ParsedBucket,
    now: f64,
    include_countdown: bool,
    use_color: bool,
) -> String {
    let frac = bucket.remaining_fraction.unwrap_or(0.0);
    let locked = bucket.is_week_locked(now);
    let win_tag = match bucket.window {
        BucketWindow::FiveHour => "5h",
        BucketWindow::Weekly => "1w",
    };
    let pct_str = format_pct(frac);
    let core = if locked {
        format!("{win_tag} {pct_str} 锁")
    } else {
        format!("{win_tag} {pct_str}")
    };
    let colored_core = style(&core, quota_color(frac, locked), use_color);
    if include_countdown {
        if let Some(secs) = bucket.future_reset_in_sec(now) {
            let cd = format_countdown(secs);
            if !cd.is_empty() {
                let sep = style(" · ", ANSI_DIM, use_color);
                let cd_styled = style(&cd, ANSI_DIM, use_color);
                return format!("{colored_core}{sep}{cd_styled}");
            }
        }
    }
    colored_core
}

fn render_secondary_segment(bucket: &ParsedBucket, now: f64, use_color: bool) -> String {
    let frac = bucket.remaining_fraction.unwrap_or(0.0);
    let locked = bucket.is_week_locked(now);
    let win_tag = match bucket.window {
        BucketWindow::FiveHour => "5h",
        BucketWindow::Weekly => "1w",
    };
    let pct_str = format_pct(frac);
    let text = if locked {
        format!("{win_tag} {pct_str} 锁")
    } else {
        format!("{win_tag} {pct_str}")
    };
    if locked || frac < RECOMMEND_FLOOR {
        style(&text, ANSI_RED, use_color)
    } else if frac < 0.50 {
        style(&text, ANSI_YELLOW, use_color)
    } else {
        style(&text, ANSI_DIM, use_color)
    }
}

fn render_ctx_segment(used_pct: f64, use_color: bool) -> String {
    let text = format!("ctx {}%", used_pct.round() as i64);
    let color = if used_pct >= 80.0 {
        ANSI_RED
    } else if used_pct >= 60.0 {
        ANSI_YELLOW
    } else {
        ANSI_DIM
    };
    style(&text, color, use_color)
}

fn render_cost_segment(usd: f64, use_color: bool) -> String {
    let text = format!("${usd:.2}");
    style(&text, ANSI_DIM, use_color)
}

fn render_backup_segment(backup_name: &str, use_color: bool) -> String {
    let clean = truncate_display(backup_name.trim(), 18);
    let text = format!("→ 可切 {clean}");
    style(&text, ANSI_CYAN, use_color)
}

fn join_segments(parts: &[&str], use_color: bool) -> String {
    let sep = if use_color {
        format!(" {ANSI_DIM}│{ANSI_RESET} ")
    } else {
        " │ ".to_string()
    };
    parts
        .iter()
        .copied()
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(&sep)
}

/// Renders a crisp, width-adaptive single-line status bar from a parsed `agy` stdin payload.
pub fn render_statusline_with_state(
    payload: &Value,
    state: &Value,
    now: f64,
    use_color: bool,
) -> String {
    let Some(input) = parse_statusline_payload(payload, now) else {
        return render_fallback_from_state(state, now, use_color);
    };

    let width = input.terminal_width;
    let tier = WidthTier::from_width(width);
    let gov = select_governing_bucket(&input, now);
    let sec = gov.and_then(|g| select_secondary_bucket(&input, g, now));

    // If payload has neither model nor quota nor ctx nor cost, fall back to cached local state
    if input.model.id.is_empty()
        && input.model.display_name.is_empty()
        && gov.is_none()
        && input.ctx_used_pct.is_none()
        && input.cost_total_usd.is_none()
    {
        return render_fallback_from_state(state, now, use_color);
    }

    let include_effort = tier != WidthTier::Compact || width >= 64;
    let model_plain = shorten_model_name(&input.model, include_effort);
    let model_seg = if !model_plain.is_empty() {
        style(&model_plain, ANSI_BOLD, use_color)
    } else {
        String::new()
    };

    let include_countdown = width >= 56;
    let quota_seg = if let Some(g) = gov {
        render_quota_segment(g, now, include_countdown, use_color)
    } else {
        style("quota —", ANSI_DIM, use_color)
    };

    let sec_seg = if tier != WidthTier::Compact {
        sec.map(|s| render_secondary_segment(s, now, use_color))
            .unwrap_or_default()
    } else {
        String::new()
    };

    let ctx_seg = if tier != WidthTier::Compact || width >= 66 {
        input
            .ctx_used_pct
            .map(|p| render_ctx_segment(p, use_color))
            .unwrap_or_default()
    } else {
        String::new()
    };

    let cost_seg = if tier != WidthTier::Compact {
        input
            .cost_total_usd
            .filter(|&u| u >= 0.005)
            .map(|u| render_cost_segment(u, use_color))
            .unwrap_or_default()
    } else {
        String::new()
    };

    let acct_seg = if tier == WidthTier::Rich {
        let plan_badge = shorten_plan_badge(&input.plan_tier);
        let acct_name = current_account_label(state, &input.email);
        let label = match (plan_badge.is_empty(), acct_name.is_empty()) {
            (false, false) => format!("[{plan_badge}] {}", truncate_display(&acct_name, 16)),
            (false, true) => format!("[{plan_badge}]"),
            (true, false) => truncate_display(&acct_name, 18),
            (true, true) => String::new(),
        };
        style(&label, ANSI_DIM, use_color)
    } else {
        String::new()
    };

    let backup_seg = if let Some(g) = gov {
        let frac = g.remaining_fraction.unwrap_or(0.0);
        if g.is_week_locked(now) || frac < RECOMMEND_FLOOR {
            find_fleet_backup_display_name(state, &input.email, g.group, now)
                .map(|name| render_backup_segment(&name, use_color))
                .unwrap_or_default()
        } else {
            String::new()
        }
    } else {
        String::new()
    };

    // Assemble segments with graceful width trimming so output never wraps onto 2 lines
    let mut use_acct = !acct_seg.is_empty();
    let mut use_cost = !cost_seg.is_empty();
    let mut use_sec = !sec_seg.is_empty();
    let mut use_ctx = !ctx_seg.is_empty();
    let mut use_backup = !backup_seg.is_empty();
    let mut cur_quota = quota_seg;
    let mut cur_model = model_seg;

    let build = |u_acct: bool,
                 m: &str,
                 q: &str,
                 u_sec: bool,
                 u_ctx: bool,
                 u_cost: bool,
                 u_bak: bool|
     -> String {
        let mut parts: Vec<&str> = Vec::with_capacity(7);
        if u_acct {
            parts.push(&acct_seg);
        }
        if !m.is_empty() {
            parts.push(m);
        }
        if !q.is_empty() {
            parts.push(q);
        }
        if u_sec {
            parts.push(&sec_seg);
        }
        if u_ctx {
            parts.push(&ctx_seg);
        }
        if u_cost {
            parts.push(&cost_seg);
        }
        let mut line = join_segments(&parts, use_color);
        if u_bak {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(&backup_seg);
        }
        line
    };

    let mut line = build(
        use_acct, &cur_model, &cur_quota, use_sec, use_ctx, use_cost, use_backup,
    );

    if visible_width(&line) > width && use_acct {
        use_acct = false;
        line = build(
            use_acct, &cur_model, &cur_quota, use_sec, use_ctx, use_cost, use_backup,
        );
    }
    if visible_width(&line) > width && use_cost {
        use_cost = false;
        line = build(
            use_acct, &cur_model, &cur_quota, use_sec, use_ctx, use_cost, use_backup,
        );
    }
    if visible_width(&line) > width && use_sec {
        use_sec = false;
        line = build(
            use_acct, &cur_model, &cur_quota, use_sec, use_ctx, use_cost, use_backup,
        );
    }
    if visible_width(&line) > width && use_ctx {
        use_ctx = false;
        line = build(
            use_acct, &cur_model, &cur_quota, use_sec, use_ctx, use_cost, use_backup,
        );
    }
    if visible_width(&line) > width && include_countdown {
        if let Some(g) = gov {
            cur_quota = render_quota_segment(g, now, false, use_color);
            line = build(
                use_acct, &cur_model, &cur_quota, use_sec, use_ctx, use_cost, use_backup,
            );
        }
    }
    if visible_width(&line) > width && include_effort {
        let short_m = shorten_model_name(&input.model, false);
        cur_model = style(&short_m, ANSI_BOLD, use_color);
        line = build(
            use_acct, &cur_model, &cur_quota, use_sec, use_ctx, use_cost, use_backup,
        );
    }
    if visible_width(&line) > width && use_backup {
        use_backup = false;
        line = build(
            use_acct, &cur_model, &cur_quota, use_sec, use_ctx, use_cost, use_backup,
        );
    }
    if visible_width(&line) > width && !cur_model.is_empty() && !cur_quota.is_empty() {
        line = build(false, "", &cur_quota, false, false, false, false);
    }

    line.replace(['\r', '\n'], " ")
}

fn render_fallback_from_state(state: &Value, now: f64, use_color: bool) -> String {
    let cur = state
        .get("current")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    if !cur.is_empty() {
        if let Some(acct) = state.get("accounts").and_then(|a| a.get(cur)) {
            if let Some(ep) = effective_pool(acct, now) {
                let wk_out = ep
                    .get("is_weekly_out")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let frac = ep.get("fraction").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let win = ep.get("window").and_then(|v| v.as_str()).unwrap_or("5h");
                let win_tag = if wk_out || win == "weekly" { "1w" } else { "5h" };
                let pct = format_pct(frac);
                let qtxt = if wk_out {
                    format!("{win_tag} {pct} 锁")
                } else {
                    format!("{win_tag} {pct}")
                };
                let head = style("QM", ANSI_DIM, use_color);
                let qstyled = style(&qtxt, quota_color(frac, wk_out), use_color);
                let mut line = join_segments(&[&head, &qstyled], use_color);
                if wk_out || frac < RECOMMEND_FLOOR {
                    if let Some(bak) =
                        find_fleet_backup_display_name(state, cur, BucketGroup::Gemini, now)
                    {
                        line.push(' ');
                        line.push_str(&render_backup_segment(&bak, use_color));
                    }
                }
                return line;
            }
        }
    }
    style("QM · —", ANSI_DIM, use_color)
}

// ---------------------------------------------------------------------------
// Zero-subprocess passive quota sync into state.json
// ---------------------------------------------------------------------------

fn normalize_plan_name(plan_tier: &str, existing_plan: &str) -> Option<String> {
    let clean = plan_tier.trim();
    if clean.is_empty() {
        return None;
    }
    let low = clean.to_ascii_lowercase();
    if low == "g1-pro-tier" || low == "pro" {
        return Some("Google AI Pro".to_string());
    }
    if low == "g1-ultra-tier" || low == "ultra" {
        return Some("Google AI Ultra".to_string());
    }
    if !existing_plan.is_empty()
        && existing_plan.to_ascii_lowercase().contains(&low)
        && existing_plan.len() > clean.len()
    {
        return None;
    }
    Some(clean.to_string())
}

fn find_group_window_bucket<'a>(
    buckets: &'a BTreeMap<String, ParsedBucket>,
    group: BucketGroup,
    window: BucketWindow,
) -> Option<&'a ParsedBucket> {
    // Prefer enabled bucket if duplicates exist, else return disabled one so we record `disabled_*`
    let mut found_disabled: Option<&'a ParsedBucket> = None;
    for b in buckets.values() {
        if b.group == group && b.window == window {
            if !b.disabled {
                return Some(b);
            }
            if found_disabled.is_none() {
                found_disabled = Some(b);
            }
        }
    }
    found_disabled
}

fn build_third_party_record(
    buckets: &BTreeMap<String, ParsedBucket>,
    now: f64,
) -> Option<Value> {
    let b5 = find_group_window_bucket(buckets, BucketGroup::ThirdParty, BucketWindow::FiveHour);
    let bw = find_group_window_bucket(buckets, BucketGroup::ThirdParty, BucketWindow::Weekly);
    if b5.is_none() && bw.is_none() {
        return None;
    }

    let disabled_5h = b5.map(|b| b.disabled).unwrap_or(false);
    let raw_fraction_5h = b5.and_then(|b| b.remaining_fraction);
    let reset_5h = b5
        .filter(|b| !b.disabled)
        .map(|b| b.reset_epoch)
        .unwrap_or(0.0);

    let disabled_1w = bw.map(|b| b.disabled).unwrap_or(false);
    let fraction_1w_opt = bw.filter(|b| !b.disabled).and_then(|b| b.remaining_fraction);
    let reset_1w = bw
        .filter(|b| !b.disabled)
        .map(|b| b.reset_epoch)
        .unwrap_or(0.0);

    let week_locked = fraction_1w_opt
        .is_some_and(|wf| wf <= WEEKLY_LIMIT_FRACTION && (reset_1w <= 0.0 || reset_1w > now));

    let fraction_5h_val = if disabled_5h {
        Value::Null
    } else if week_locked {
        json!(0.0)
    } else {
        raw_fraction_5h.map(|f| json!(f)).unwrap_or(Value::Null)
    };
    let fraction_1w_val = fraction_1w_opt.map(|f| json!(f)).unwrap_or(Value::Null);

    let en_5h = if disabled_5h {
        None
    } else {
        raw_fraction_5h.map(|f| (f, reset_5h))
    };
    let en_1w = fraction_1w_opt.map(|f| (f, reset_1w));

    let (eff_frac, eff_win, eff_reset) = if week_locked {
        (json!(0.0), json!("weekly"), reset_1w)
    } else {
        match (en_5h, en_1w) {
            (Some((f5, r5)), Some((fw, rw))) => {
                if f5 < fw - 1e-9 {
                    (json!(f5), json!("5h"), r5)
                } else if fw < f5 - 1e-9 {
                    (json!(fw), json!("weekly"), rw)
                } else {
                    let r5_fut = if r5 > now { r5 } else { f64::INFINITY };
                    let rw_fut = if rw > now { rw } else { f64::INFINITY };
                    if rw_fut < r5_fut {
                        (json!(fw), json!("weekly"), rw)
                    } else {
                        (json!(f5), json!("5h"), r5)
                    }
                }
            }
            (Some((f5, r5)), None) => (json!(f5), json!("5h"), r5),
            (None, Some((fw, rw))) => (json!(fw), json!("weekly"), rw),
            (None, None) => (Value::Null, Value::Null, 0.0),
        }
    };

    Some(json!({
        "fraction_5h": fraction_5h_val,
        "raw_fraction_5h": raw_fraction_5h.map(|f| json!(f)).unwrap_or(Value::Null),
        "disabled_5h": disabled_5h,
        "reset_5h": reset_5h,
        "fraction_1w": fraction_1w_val,
        "disabled_1w": disabled_1w,
        "reset_1w": reset_1w,
        "week_locked": week_locked,
        "effective_fraction": eff_frac,
        "effective_window": eff_win,
        "effective_reset": eff_reset,
        "updated": now,
    }))
}

struct PassiveQuotaSnapshot {
    gem_eff: Option<(f64, f64, &'static str)>,
    gem_weekly: Option<(f64, f64)>,
    third_party: Option<Value>,
}

fn extract_passive_snapshot(input: &StatuslineInput, now: f64) -> Option<PassiveQuotaSnapshot> {
    let g5 = find_group_window_bucket(&input.buckets, BucketGroup::Gemini, BucketWindow::FiveHour)
        .filter(|b| !b.disabled)
        .and_then(|b| b.remaining_fraction.map(|f| (f, b.reset_epoch)));
    let gw = find_group_window_bucket(&input.buckets, BucketGroup::Gemini, BucketWindow::Weekly)
        .filter(|b| !b.disabled)
        .and_then(|b| b.remaining_fraction.map(|f| (f, b.reset_epoch)));

    let gem_week_locked = gw
        .is_some_and(|(wf, wr)| wf <= WEEKLY_LIMIT_FRACTION && (wr <= 0.0 || wr > now));
    let gem_eff = if gem_week_locked {
        let wr = gw.map(|x| x.1).unwrap_or(0.0);
        Some((0.0, wr, "weekly"))
    } else if let Some((f5, r5)) = g5 {
        Some((f5, r5, "5h"))
    } else {
        gw.map(|(fw, rw)| (fw, rw, "weekly"))
    };

    let third_party = build_third_party_record(&input.buckets, now);
    if gem_eff.is_none() && gw.is_none() && third_party.is_none() {
        return None;
    }

    Some(PassiveQuotaSnapshot {
        gem_eff,
        gem_weekly: gw,
        third_party,
    })
}

fn fraction_changed_significantly(old_opt: Option<f64>, new_opt: Option<f64>) -> bool {
    match (old_opt, new_opt) {
        (Some(o), Some(n)) => (o - n).abs() >= PASSIVE_SYNC_DELTA_THRESHOLD - 1e-9,
        (None, Some(_)) => true,
        _ => false,
    }
}

fn should_passive_sync(
    state: &Value,
    input: &StatuslineInput,
    snap: &PassiveQuotaSnapshot,
    now: f64,
) -> bool {
    let cur = state
        .get("current")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    if cur != input.email {
        return true;
    }
    let connected = state
        .get("connected")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let status_state = state
        .get("status_state")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if !connected || status_state != "connected" {
        return true;
    }
    let Some(acct) = state.get("accounts").and_then(|a| a.get(&input.email)) else {
        return true;
    };

    // Check significant remaining_fraction deltas (>= 0.01) or week-lock transitions
    if let Some((new_f, _, new_win)) = snap.gem_eff {
        let old_f = acct
            .get("families")
            .and_then(|v| v.as_object())
            .and_then(|m| {
                m.values()
                    .filter_map(|v| v.get("fraction").and_then(|x| x.as_f64()))
                    .reduce(f64::min)
            });
        let old_win = acct
            .get("families")
            .and_then(|v| v.as_object())
            .and_then(|m| m.values().next())
            .and_then(|v| v.get("window").and_then(|x| x.as_str()));
        if fraction_changed_significantly(old_f, Some(new_f)) || old_win != Some(new_win) {
            return true;
        }
    }

    if let Some((new_wf, _)) = snap.gem_weekly {
        let old_wf = acct
            .get("weekly_info")
            .and_then(|w| w.get("fraction"))
            .and_then(|v| v.as_f64());
        if fraction_changed_significantly(old_wf, Some(new_wf)) {
            return true;
        }
    }

    if let Some(ref new_tp) = snap.third_party {
        let old_tp = acct.get("third_party");
        let old_wl = old_tp
            .and_then(|t| t.get("week_locked"))
            .and_then(|v| v.as_bool());
        let new_wl = new_tp.get("week_locked").and_then(|v| v.as_bool());
        if old_wl != new_wl {
            return true;
        }
        let old_d5 = old_tp
            .and_then(|t| t.get("disabled_5h"))
            .and_then(|v| v.as_bool());
        let new_d5 = new_tp.get("disabled_5h").and_then(|v| v.as_bool());
        let old_d1 = old_tp
            .and_then(|t| t.get("disabled_1w"))
            .and_then(|v| v.as_bool());
        let new_d1 = new_tp.get("disabled_1w").and_then(|v| v.as_bool());
        if old_d5 != new_d5 || old_d1 != new_d1 {
            return true;
        }
        let old_ef = old_tp
            .and_then(|t| t.get("effective_fraction"))
            .and_then(|v| v.as_f64());
        let new_ef = new_tp.get("effective_fraction").and_then(|v| v.as_f64());
        if fraction_changed_significantly(old_ef, new_ef) {
            return true;
        }
        let old_f5 = old_tp
            .and_then(|t| t.get("fraction_5h"))
            .and_then(|v| v.as_f64());
        let new_f5 = new_tp.get("fraction_5h").and_then(|v| v.as_f64());
        if fraction_changed_significantly(old_f5, new_f5) {
            return true;
        }
        let old_f1 = old_tp
            .and_then(|t| t.get("fraction_1w"))
            .and_then(|v| v.as_f64());
        let new_f1 = new_tp.get("fraction_1w").and_then(|v| v.as_f64());
        if fraction_changed_significantly(old_f1, new_f1) {
            return true;
        }
    }

    // Throttle periodic writes to at most once every >= 30s
    let last_poll = state
        .get("last_poll")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let last_seen = acct
        .get("last_seen")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let last_sync = last_poll.max(last_seen);
    now - last_sync >= PASSIVE_SYNC_THROTTLE_SEC
}

fn build_passive_record(
    existing_state: &Value,
    input: &StatuslineInput,
    snap: &PassiveQuotaSnapshot,
    now: f64,
) -> Value {
    let existing_acct = existing_state
        .get("accounts")
        .and_then(|a| a.get(&input.email));
    let existing_plan = existing_acct
        .and_then(|a| a.get("plan"))
        .and_then(|v| v.as_str())
        .unwrap_or("");

    let mut rec = Map::new();
    rec.insert("email".into(), json!(input.email));
    rec.insert("source".into(), json!("agy_statusline"));

    if let Some(plan) = normalize_plan_name(&input.plan_tier, existing_plan) {
        rec.insert("plan".into(), json!(plan));
    }

    if let Some((eff_frac, eff_reset, eff_win)) = snap.gem_eff {
        let mut fams = Map::new();
        let existing_keys: Vec<String> = existing_acct
            .and_then(|a| a.get("families"))
            .and_then(|v| v.as_object())
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();

        if !existing_keys.is_empty() {
            for k in existing_keys {
                fams.insert(
                    k.clone(),
                    json!({
                        "label": k,
                        "fraction": eff_frac,
                        "reset": eff_reset,
                        "window": eff_win,
                        "updated": now,
                    }),
                );
            }
        } else {
            let lbl = if !input.model.display_name.is_empty()
                && is_gemini_label(&input.model.display_name)
            {
                let norm = normalize_label(&input.model.display_name);
                if norm.is_empty() {
                    "Gemini".to_string()
                } else {
                    norm
                }
            } else {
                "Gemini".to_string()
            };
            fams.insert(
                lbl.clone(),
                json!({
                    "label": lbl,
                    "fraction": eff_frac,
                    "reset": eff_reset,
                    "window": eff_win,
                    "updated": now,
                }),
            );
        }
        rec.insert("families".into(), Value::Object(fams));
    }

    if let Some((wf, wr)) = snap.gem_weekly {
        rec.insert(
            "weekly_info".into(),
            json!({
                "fraction": wf,
                "reset": wr,
                "updated": now,
            }),
        );
    }

    if let Some(ref tp) = snap.third_party {
        rec.insert("third_party".into(), tp.clone());
    }

    Value::Object(rec)
}

/// Passively syncs `agy` statusline quota payload into `state.json` without spawning any
/// subprocess and without ever blocking on the state lock (>10ms budget).
/// Returns `true` if `state.json` was updated.
pub fn maybe_passive_sync(payload: &Value, now: f64) -> bool {
    let Some(input) = parse_statusline_payload(payload, now) else {
        return false;
    };
    if input.email.is_empty() || input.buckets.is_empty() {
        return false;
    }
    let Some(snap) = extract_passive_snapshot(&input, now) else {
        return false;
    };

    // Fast read-only pre-check before touching the lock file
    let cached_state = load_state_arc();
    if !should_passive_sync(&cached_state, &input, &snap, now) {
        return false;
    }

    let Some(_guard) = try_state_lock_fast() else {
        return false;
    };

    let mut st = load_state();
    if !should_passive_sync(&st, &input, &snap, now) {
        return false;
    }

    let rec = build_passive_record(&st, &input, &snap, now);
    let cid = if input.conversation_id.is_empty() {
        None
    } else {
        Some(input.conversation_id.as_str())
    };
    apply_record(&mut st, &rec, now, cid);
    save_state(&st);
    crate::hud_ctl::wake_hud();
    true
}

// ---------------------------------------------------------------------------
// Public CLI entrypoint & stdin reader
// ---------------------------------------------------------------------------

fn read_stdin_nonblocking() -> String {
    if io::stdin().is_terminal() {
        return String::new();
    }
    let (tx, rx) = mpsc::channel::<String>();
    thread::spawn(move || {
        let mut buf = String::new();
        let _ = io::stdin().take(STDIN_MAX_BYTES).read_to_string(&mut buf);
        let _ = tx.send(buf);
    });
    rx.recv_timeout(Duration::from_millis(STDIN_READ_TIMEOUT_MS))
        .unwrap_or_default()
}

pub fn should_use_color(no_color_flag: bool) -> bool {
    if no_color_flag {
        return false;
    }
    !env::var("NO_COLOR")
        .map(|v| !v.is_empty())
        .unwrap_or(false)
}

fn sanitize_stdin_json(raw: &str) -> &str {
    // PowerShell / .NET pipes can prepend UTF-8 BOM (\u{feff}) or whitespace before BOM
    raw.trim().trim_start_matches('\u{feff}').trim()
}

#[cfg(test)]
pub fn process_statusline_raw(raw: &str, now: f64, use_color: bool, do_sync: bool) -> String {
    let state_arc = load_state_arc();
    let trimmed = sanitize_stdin_json(raw);
    if trimmed.is_empty() {
        return render_fallback_from_state(&state_arc, now, use_color);
    }
    let Ok(payload) = serde_json::from_str::<Value>(trimmed) else {
        return render_fallback_from_state(&state_arc, now, use_color);
    };
    let line = render_statusline_with_state(&payload, &state_arc, now, use_color);
    if do_sync {
        let _ = maybe_passive_sync(&payload, now);
    }
    line
}

pub fn run_statusline(no_color_flag: bool) {
    let raw = read_stdin_nonblocking();
    let now = now_epoch();
    let use_color = should_use_color(no_color_flag);
    let state_arc = load_state_arc();
    let trimmed = sanitize_stdin_json(&raw);

    let parsed = if trimmed.is_empty() {
        None
    } else {
        serde_json::from_str::<Value>(trimmed).ok()
    };

    let line = match parsed.as_ref() {
        Some(payload) => render_statusline_with_state(payload, &state_arc, now, use_color),
        None => render_fallback_from_state(&state_arc, now, use_color),
    };

    // Write and flush stdout immediately before passive sync
    let stdout = io::stdout();
    let mut out = stdout.lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();

    if let Some(ref payload) = parsed {
        let _ = maybe_passive_sync(payload, now);
    }
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::DATA_DIR_ENV;
    use crate::storage::{default_state, load_state, save_state, state_lock, try_state_lock};

    fn strip_ansi(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut chars = s.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\x1b' && chars.peek() == Some(&'[') {
                chars.next();
                for nc in chars.by_ref() {
                    if ('@'..='~').contains(&nc) {
                        break;
                    }
                }
                continue;
            }
            out.push(c);
        }
        out
    }

    #[test]
    fn test_v165_quota_bucket_gemini_5h_and_secondary() {
        let now = 1_800_000_000.0;
        let payload = json!({
            "email": "alice@example.com",
            "plan_tier": "Google AI Pro",
            "terminal_width": 105,
            "model": {
                "id": "gemini-4-neon",
                "display_name": "Gemini 4 Neon",
                "effort": "xhigh",
                "quota_bucket": "gemini-5h"
            },
            "context_window": {
                "used_percentage": 14,
                "remaining_percentage": 86,
                "context_window_size": 1000000
            },
            "quota": {
                "gemini-5h": {
                    "remaining_fraction": 0.82,
                    "reset_in_seconds": 11520
                },
                "gemini-weekly": {
                    "remaining_fraction": 0.77,
                    "reset_in_seconds": 259200
                }
            },
            "cost": {
                "total_usd": 0.42
            }
        });

        let state = default_state();
        let rendered_ansi = render_statusline_with_state(&payload, &state, now, true);
        assert!(rendered_ansi.contains(ANSI_GREEN));
        let plain = strip_ansi(&rendered_ansi);
        assert!(plain.contains("Neon (XHigh)"), "got: {plain}");
        assert!(plain.contains("5h 82% · 3h12m"), "got: {plain}");
        assert!(plain.contains("1w 77%"), "got: {plain}");
        assert!(plain.contains("ctx 14%"), "got: {plain}");
        assert!(plain.contains("$0.42"), "got: {plain}");
        assert!(!plain.contains("可切"), "should not suggest backup at 82%: {plain}");
        assert!(!rendered_ansi.contains('\n'));
    }

    #[test]
    fn test_v165_quota_bucket_gemini_weekly_tighter_and_locked_with_backup() {
        let now = 1_800_000_000.0;
        let payload = json!({
            "email": "low@example.com",
            "terminal_width": 110,
            "model": {
                "id": "gemini-4-helium",
                "display_name": "Gemini 4 Helium",
                "quota_bucket": "gemini-weekly"
            },
            "quota": {
                "gemini-5h": {
                    "remaining_fraction": 0.88,
                    "reset_in_seconds": 9000
                },
                "gemini-weekly": {
                    "remaining_fraction": 0.04,
                    "reset_in_seconds": 172800
                }
            }
        });

        let mut state = default_state();
        state["current"] = json!("low@example.com");
        state["accounts"]["low@example.com"] = json!({
            "email": "low@example.com",
            "families": {"Gemini": {"label": "Gemini", "fraction": 0.0, "reset": now + 172800.0, "window": "weekly", "updated": now}},
            "weekly_info": {"fraction": 0.04, "reset": now + 172800.0, "updated": now}
        });
        state["accounts"]["ready@example.com"] = json!({
            "email": "ready@example.com",
            "alias": "备用主力",
            "families": {"Gemini": {"label": "Gemini", "fraction": 0.92, "reset": now + 18000.0, "window": "5h", "updated": now}},
            "weekly_info": {"fraction": 0.80, "reset": now + 432000.0, "updated": now}
        });

        let rendered = render_statusline_with_state(&payload, &state, now, true);
        assert!(rendered.contains(ANSI_RED));
        let plain = strip_ansi(&rendered);
        assert!(plain.contains("Helium"), "got: {plain}");
        assert!(plain.contains("1w 4% 锁"), "got: {plain}");
        assert!(plain.contains("→ 可切 备用主力"), "got: {plain}");
        // Locked weekly must NOT mislead with 5h 88%
        assert!(!plain.contains("5h 88%"), "got: {plain}");
    }

    #[test]
    fn test_v165_quota_bucket_3p_with_disabled_5h() {
        let now = 1_800_000_000.0;
        let payload = json!({
            "email": "dev@example.com",
            "terminal_width": 100,
            "model": {
                "id": "claude-opus-4-6",
                "display_name": "Claude Opus 4.6",
                "effort": "high",
                "quota_bucket": "3p-weekly"
            },
            "quota": {
                "gemini-5h": {
                    "remaining_fraction": 0.70,
                    "reset_in_seconds": 7200
                },
                "3p-weekly": {
                    "remaining_fraction": 0.0,
                    "reset_in_seconds": 86400
                },
                "3p-5h": {
                    "disabled": true,
                    "remaining_fraction": 1.0
                }
            }
        });

        let mut state = default_state();
        state["accounts"]["alt_tp@example.com"] = json!({
            "email": "alt_tp@example.com",
            "alias": "Claude备胎",
            "families": {"Gemini": {"label": "Gemini", "fraction": 0.50, "reset": now + 7200.0, "window": "5h", "updated": now}},
            "third_party": {
                "fraction_5h": 0.75,
                "disabled_5h": false,
                "fraction_1w": 0.80,
                "disabled_1w": false,
                "week_locked": false,
                "effective_fraction": 0.75
            }
        });

        let plain = render_statusline_with_state(&payload, &state, now, false);
        assert!(!plain.contains("\x1b["));
        assert!(plain.contains("Opus 4.6 (High)"), "got: {plain}");
        assert!(plain.contains("1w 0% 锁"), "got: {plain}");
        assert!(!plain.contains("100%"), "must never display disabled 3p-5h 100%: {plain}");
        assert!(plain.contains("→ 可切 Claude备胎"), "got: {plain}");
    }

    #[test]
    fn test_fallback_when_quota_bucket_omitted_and_tie_break() {
        let now = 1_800_000_000.0;
        // Claude model without quota_bucket: skips disabled 3p-5h and selects 3p-weekly
        let claude_payload = json!({
            "terminal_width": 100,
            "model": {
                "id": "claude-sonnet-4-6",
                "display_name": "Claude Sonnet 4.6"
            },
            "quota": {
                "gemini-5h": { "remaining_fraction": 0.90, "reset_in_seconds": 3600 },
                "3p-5h": { "disabled": true, "remaining_fraction": 1.0 },
                "3p-weekly": { "remaining_fraction": 0.35, "reset_in_seconds": 172800 }
            }
        });
        let st = default_state();
        let claude_out = render_statusline_with_state(&claude_payload, &st, now, true);
        assert!(claude_out.contains(ANSI_YELLOW));
        let claude_plain = strip_ansi(&claude_out);
        assert!(claude_plain.contains("Sonnet 4.6"), "got: {claude_plain}");
        assert!(claude_plain.contains("1w 35% · 2d"), "got: {claude_plain}");
        assert!(!claude_plain.contains("100%"));

        // Tie-break by soonest future reset (weekly resets in 1h vs 5h resets in 4h at same 50%)
        let tie_payload = json!({
            "terminal_width": 100,
            "model": {
                "id": "orchestrator-helium",
                "display_name": "Orchestrator (Helium)"
            },
            "quota": {
                "gemini-5h": { "remaining_fraction": 0.50, "reset_in_seconds": 14400 },
                "gemini-weekly": { "remaining_fraction": 0.50, "reset_in_seconds": 3600 }
            }
        });
        let tie_plain = render_statusline_with_state(&tie_payload, &st, now, false);
        assert!(tie_plain.contains("Orch·Helium"), "got: {tie_plain}");
        assert!(tie_plain.contains("1w 50% · 1h"), "tie must break by soonest reset: {tie_plain}");
        assert!(tie_plain.contains("5h 50%"), "secondary 5h shown: {tie_plain}");
    }

    #[test]
    fn test_width_adaptive_formatting_and_no_color() {
        let now = 1_800_000_000.0;
        let base_payload = |w: usize| {
            json!({
                "email": "alice@example.com",
                "plan_tier": "Google AI Ultra",
                "terminal_width": w,
                "model": {
                    "id": "gemini-4-neon",
                    "display_name": "Gemini 4 Neon",
                    "effort": "xhigh",
                    "quota_bucket": "gemini-5h"
                },
                "context_window": { "used_percentage": 84 },
                "quota": {
                    "gemini-5h": { "remaining_fraction": 0.65, "reset_in_seconds": 5400 },
                    "gemini-weekly": { "remaining_fraction": 0.72, "reset_in_seconds": 345600 }
                },
                "cost": { "total_usd": 1.25 }
            })
        };

        let st = default_state();

        // Compact (< 80 cols)
        let compact = render_statusline_with_state(&base_payload(50), &st, now, false);
        assert!(!compact.contains("\x1b["));
        assert!(visible_width(&compact) <= 50, "compact overflowed: {compact}");
        assert!(compact.contains("5h 65%"), "got: {compact}");
        assert!(!compact.contains("$1.25"), "compact should omit cost: {compact}");
        assert!(!compact.contains("[Ultra]"), "compact should omit plan: {compact}");

        // Standard (80..=120 cols)
        let std_line = render_statusline_with_state(&base_payload(100), &st, now, false);
        assert!(visible_width(&std_line) <= 100);
        assert!(std_line.contains("Neon (XHigh)"), "got: {std_line}");
        assert!(std_line.contains("1w 72%"), "got: {std_line}");
        assert!(std_line.contains("ctx 84%"), "got: {std_line}");
        assert!(std_line.contains("$1.25"), "got: {std_line}");
        assert!(!std_line.contains("[Ultra]"), "standard omits rich account badge: {std_line}");

        // Rich (> 120 cols)
        let rich_ansi = render_statusline_with_state(&base_payload(140), &st, now, true);
        assert!(visible_width(&rich_ansi) <= 140);
        assert!(rich_ansi.contains(ANSI_RED), "ctx 84% should be red");
        let rich_plain = strip_ansi(&rich_ansi);
        assert!(rich_plain.contains("[Ultra] alice"), "got: {rich_plain}");
        assert!(rich_plain.contains("Neon (XHigh)"), "got: {rich_plain}");
        assert!(rich_plain.contains("$1.25"), "got: {rich_plain}");

        // NO_COLOR env check
        {
            let _lock = crate::storage::tests::ENV_LOCK.lock().unwrap();
            let prev = env::var_os("NO_COLOR");
            env::set_var("NO_COLOR", "1");
            assert!(!should_use_color(false));
            env::remove_var("NO_COLOR");
            assert!(should_use_color(false));
            assert!(!should_use_color(true));
            if let Some(p) = prev {
                env::set_var("NO_COLOR", p);
            }
        }
    }

    #[test]
    fn test_malformed_and_empty_stdin_graceful_fallback() {
        let _lock = crate::storage::tests::ENV_LOCK.lock().unwrap();
        let tmp = env::temp_dir().join(format!("qm_statusline_malformed_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        env::set_var(DATA_DIR_ENV, &tmp);

        let now = now_epoch();
        let out_empty = process_statusline_raw("", now, false, true);
        assert_eq!(out_empty, "QM · —");
        assert!(!crate::storage::state_path().exists());

        let out_bad = process_statusline_raw("{not valid json!!!", now, false, true);
        assert_eq!(out_bad, "QM · —");
        assert!(!crate::storage::state_path().exists());

        let out_null = process_statusline_raw("null", now, false, true);
        assert_eq!(out_null, "QM · —");

        // When cached state exists, malformed stdin still shows cached local quota cleanly
        {
            let _g = state_lock();
            let mut st = default_state();
            st["current"] = json!("cached@example.com");
            st["accounts"]["cached@example.com"] = json!({
                "email": "cached@example.com",
                "families": {"Gemini": {"label": "Gemini", "fraction": 0.61, "reset": now + 7200.0, "window": "5h", "updated": now}},
            });
            save_state(&st);
        }
        let out_cached = process_statusline_raw("<<<broken", now, false, true);
        assert!(out_cached.contains("5h 61%"), "got: {out_cached}");

        env::remove_var(DATA_DIR_ENV);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_utf8_bom_prefixed_stdin_parses_and_syncs() {
        let _lock = crate::storage::tests::ENV_LOCK.lock().unwrap();
        let tmp = env::temp_dir().join(format!("qm_statusline_bom_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        env::set_var(DATA_DIR_ENV, &tmp);

        let now = now_epoch();
        let bom_raw = "\u{feff}{\"email\":\"bom@example.com\",\"terminal_width\":100,\"model\":{\"id\":\"gemini-4-helium\",\"display_name\":\"Gemini 4 Helium\",\"quota_bucket\":\"gemini-5h\"},\"quota\":{\"gemini-5h\":{\"remaining_fraction\":0.74,\"reset_in_seconds\":7200}}}";
        let out = process_statusline_raw(bom_raw, now, false, true);
        assert!(out.contains("Helium"), "BOM stdin should parse model: {out}");
        assert!(out.contains("5h 74% · 2h"), "BOM stdin should parse quota: {out}");

        let st = load_state();
        assert_eq!(st["current"], "bom@example.com");
        assert!(
            (st["accounts"]["bom@example.com"]["families"]["Gemini 4 Helium"]["fraction"]
                .as_f64()
                .unwrap()
                - 0.74)
                .abs()
                < 1e-6
        );

        env::remove_var(DATA_DIR_ENV);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_passive_sync_schema_throttling_and_nonblocking_lock() {
        let _lock = crate::storage::tests::ENV_LOCK.lock().unwrap();
        let tmp = env::temp_dir().join(format!("qm_statusline_sync_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        env::set_var(DATA_DIR_ENV, &tmp);

        let base_now = now_epoch();
        let make_payload = |email: &str, g5: f64, gw: f64, cid: &str| {
            json!({
                "email": email,
                "plan_tier": "Google AI Pro",
                "conversation_id": cid,
                "model": {
                    "id": "gemini-4-helium",
                    "display_name": "Gemini 4 Helium",
                    "quota_bucket": "gemini-5h"
                },
                "quota": {
                    "gemini-5h": {
                        "remaining_fraction": g5,
                        "reset_in_seconds": 10800
                    },
                    "gemini-weekly": {
                        "remaining_fraction": gw,
                        "reset_in_seconds": 259200
                    },
                    "3p-weekly": {
                        "remaining_fraction": 0.0,
                        "reset_in_seconds": 86400
                    },
                    "3p-5h": {
                        "disabled": true,
                        "remaining_fraction": 1.0
                    }
                }
            })
        };

        // 1. Initial sync writes full state.json including exact third_party schema & conv_accounts
        assert!(maybe_passive_sync(
            &make_payload("sync_a@example.com", 0.80, 0.75, "conv-abc"),
            base_now
        ));
        let st1 = load_state();
        assert_eq!(st1["current"], "sync_a@example.com");
        assert_eq!(st1["connected"], true);
        assert_eq!(st1["status_state"], "connected");
        let acct_a = &st1["accounts"]["sync_a@example.com"];
        assert_eq!(acct_a["plan"], "Google AI Pro");
        assert!((acct_a["families"]["Gemini 4 Helium"]["fraction"].as_f64().unwrap() - 0.80).abs() < 1e-6);
        assert!((acct_a["weekly_info"]["fraction"].as_f64().unwrap() - 0.75).abs() < 1e-6);
        assert_eq!(st1["conv_accounts"]["conv-abc"][0][2], "sync_a@example.com");

        let tp = &acct_a["third_party"];
        assert!(tp["fraction_5h"].is_null());
        assert_eq!(tp["raw_fraction_5h"], 1.0);
        assert_eq!(tp["disabled_5h"], true);
        assert_eq!(tp["reset_5h"], 0.0);
        assert_eq!(tp["fraction_1w"], 0.0);
        assert_eq!(tp["disabled_1w"], false);
        assert!(tp["reset_1w"].as_f64().unwrap() > base_now);
        assert_eq!(tp["week_locked"], true);
        assert_eq!(tp["effective_fraction"], 0.0);
        assert_eq!(tp["effective_window"], "weekly");
        assert!(tp["effective_reset"].as_f64().unwrap() > base_now);
        assert!((tp["updated"].as_f64().unwrap() - base_now).abs() < 1e-6);

        // 2. Tiny change (< 0.01) within 30s -> throttled (no write)
        assert!(!maybe_passive_sync(
            &make_payload("sync_a@example.com", 0.796, 0.75, "conv-abc"),
            base_now + 10.0
        ));

        // 3. Significant change (>= 0.01) within 30s -> writes immediately
        assert!(maybe_passive_sync(
            &make_payload("sync_a@example.com", 0.78, 0.75, "conv-abc"),
            base_now + 12.0
        ));
        let st2 = load_state();
        assert!(
            (st2["accounts"]["sync_a@example.com"]["families"]["Gemini 4 Helium"]["fraction"]
                .as_f64()
                .unwrap()
                - 0.78)
                .abs()
                < 1e-6
        );

        // 4. Same quota 5s later -> throttled
        assert!(!maybe_passive_sync(
            &make_payload("sync_a@example.com", 0.78, 0.75, "conv-abc"),
            base_now + 17.0
        ));

        // 5. Same quota >= 30s later -> periodic write allowed
        assert!(maybe_passive_sync(
            &make_payload("sync_a@example.com", 0.78, 0.75, "conv-abc"),
            base_now + 45.0
        ));

        // 6. Email changed within 30s -> immediate write
        assert!(maybe_passive_sync(
            &make_payload("sync_b@example.com", 0.95, 0.90, "conv-def"),
            base_now + 47.0
        ));
        let st3 = load_state();
        assert_eq!(st3["current"], "sync_b@example.com");
        assert_eq!(st3["conv_accounts"]["conv-def"][0][2], "sync_b@example.com");

        // 7. Contested state.lock -> skips immediately without blocking (>50ms budget)
        {
            let _held = try_state_lock().expect("acquire state.lock for contention test");
            let t0 = Instant::now();
            let wrote = maybe_passive_sync(
                &make_payload("sync_c@example.com", 0.50, 0.50, "conv-ghi"),
                base_now + 48.0,
            );
            let elapsed_ms = t0.elapsed().as_millis();
            assert!(!wrote, "should skip when state.lock is held");
            assert!(
                elapsed_ms < 50,
                "passive sync must stay <50ms under lock contention, took {elapsed_ms}ms"
            );
        }

        env::remove_var(DATA_DIR_ENV);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_passive_sync_preserves_existing_families_and_usable_3p_schema() {
        let _lock = crate::storage::tests::ENV_LOCK.lock().unwrap();
        let tmp = env::temp_dir().join(format!("qm_statusline_preserve_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        env::set_var(DATA_DIR_ENV, &tmp);

        let now = now_epoch();
        // Seed existing multi-family account from `agy usage --json`
        {
            let _g = state_lock();
            let mut st = default_state();
            st["current"] = json!("multi@example.com");
            st["connected"] = json!(true);
            st["status_state"] = json!("connected");
            st["last_poll"] = json!(now - 60.0);
            st["accounts"]["multi@example.com"] = json!({
                "email": "multi@example.com",
                "last_seen": now - 60.0,
                "families": {
                    "Gemini 4 Neon": {"label": "Gemini 4 Neon", "fraction": 0.90, "reset": now + 14400.0, "window": "5h", "updated": now - 60.0},
                    "Gemini 4 Hydrogen": {"label": "Gemini 4 Hydrogen", "fraction": 0.90, "reset": now + 14400.0, "window": "5h", "updated": now - 60.0}
                }
            });
            save_state(&st);
        }

        // Passive sync with usable 3P (1w tighter than 5h, non-locked) + RFC3339 reset_time
        let payload = json!({
            "email": "multi@example.com",
            "model": {
                "id": "gemini-4-neon",
                "display_name": "Gemini 4 Neon (XHigh)",
                "effort": "xhigh",
                "quota_bucket": "gemini-5h"
            },
            "quota": {
                "gemini-5h": {
                    "remaining_fraction": 0.72,
                    "reset_time": "2027-01-01T12:00:00Z"
                },
                "gemini-weekly": {
                    "remaining_fraction": 0.85,
                    "reset_time": "2027-01-05T12:00:00Z"
                },
                "3p-5h": {
                    "remaining_fraction": 0.60,
                    "reset_in_seconds": 10800
                },
                "3p-weekly": {
                    "remaining_fraction": 0.25,
                    "reset_in_seconds": 259200
                }
            }
        });

        assert!(maybe_passive_sync(&payload, now));
        let st = load_state();
        let acct = &st["accounts"]["multi@example.com"];
        let fams = acct["families"].as_object().unwrap();
        // Existing family keys must be preserved and updated together
        assert_eq!(fams.len(), 2);
        assert!((fams["Gemini 4 Neon"]["fraction"].as_f64().unwrap() - 0.72).abs() < 1e-6);
        assert!((fams["Gemini 4 Hydrogen"]["fraction"].as_f64().unwrap() - 0.72).abs() < 1e-6);
        assert!(fams["Gemini 4 Neon"]["reset"].as_f64().unwrap() > 1_790_000_000.0);

        let tp = &acct["third_party"];
        assert_eq!(tp["week_locked"], false);
        assert_eq!(tp["disabled_5h"], false);
        assert_eq!(tp["disabled_1w"], false);
        assert!((tp["fraction_5h"].as_f64().unwrap() - 0.60).abs() < 1e-6);
        assert!((tp["raw_fraction_5h"].as_f64().unwrap() - 0.60).abs() < 1e-6);
        assert!((tp["fraction_1w"].as_f64().unwrap() - 0.25).abs() < 1e-6);
        assert!((tp["effective_fraction"].as_f64().unwrap() - 0.25).abs() < 1e-6);
        assert_eq!(tp["effective_window"], "weekly");

        // Model shortening avoids duplicating effort and preserves custom model names
        let line = render_statusline_with_state(&payload, &st, now, false);
        assert!(line.contains("Neon (XHigh)"), "got: {line}");
        assert!(!line.contains("(XHigh) (XHigh)"), "must not duplicate effort: {line}");

        let custom_payload = json!({
            "terminal_width": 90,
            "model": {
                "id": "custom-neon-proxy",
                "display_name": "Custom Neon Proxy"
            },
            "quota": {
                "gemini-5h": { "remaining_fraction": 0.45, "reset_in_seconds": 3600 }
            }
        });
        let custom_line = render_statusline_with_state(&custom_payload, &st, now, false);
        assert!(custom_line.contains("Custom Neon Proxy"), "got: {custom_line}");

        env::remove_var(DATA_DIR_ENV);
        let _ = fs::remove_dir_all(&tmp);
    }
}
