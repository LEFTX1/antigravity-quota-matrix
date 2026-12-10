use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AgPaneRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[allow(dead_code)]
impl AgPaneRect {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        self.right > self.left
            && self.bottom > self.top
            && x >= self.left
            && x < self.right
            && y >= self.top
            && y < self.bottom
    }

    pub fn contains_point_inclusive(&self, x: i32, y: i32) -> bool {
        self.right > self.left
            && self.bottom > self.top
            && x >= self.left
            && x <= self.right
            && y >= self.top
            && y <= self.bottom
    }

    pub fn center(&self) -> (i32, i32) {
        ((self.left + self.right) / 2, (self.top + self.bottom) / 2)
    }

    pub fn height(&self) -> i32 {
        (self.bottom - self.top).max(0)
    }

    pub fn width(&self) -> i32 {
        (self.right - self.left).max(0)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PaneZone {
    #[default]
    None,
    Main,
    Side,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgUiProbe {
    pub hwnd_raw: isize,
    pub main_cid: String,
    pub side_cid: String,
    pub side_title: String,
    pub has_side_pane: bool,
    pub main_pane: Option<AgPaneRect>,
    pub side_pane: Option<AgPaneRect>,
    pub main_input: Option<AgPaneRect>,
    pub side_input: Option<AgPaneRect>,
    pub focused_zone: PaneZone,
}

fn is_uuid_token(s: &str) -> bool {
    s.len() >= 8
        && s.len() <= 64
        && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

/// Parse Antigravity WebView URL into `(main_cid, side_cid)`.
/// Examples:
///   "https://127.0.0.1:51670/c/a570fee7-1dab-44dd-abcb-10f1ee5132f2?project=..."
///   ".../c/a570fee7-...?project=...&tab=side_question__e5a3a26b-69de-4737-89af-36d7cc8466fd"
pub fn parse_ag_doc_url(url: &str) -> (String, String) {
    let mut main_cid = String::new();
    let mut side_cid = String::new();

    if let Some(pos) = url.find("/c/") {
        let rest = &url[pos + 3..];
        let tok: String = rest
            .chars()
            .take_while(|c| *c != '?' && *c != '&' && *c != '/' && *c != '#')
            .collect();
        if is_uuid_token(&tok) {
            main_cid = tok;
        }
    }

    if let Some(pos) = url.find("side_question__") {
        let rest = &url[pos + "side_question__".len()..];
        let tok: String = rest
            .chars()
            .take_while(|c| *c != '&' && *c != '?' && *c != '/' && *c != '#' && !c.is_whitespace())
            .collect();
        if is_uuid_token(&tok) {
            side_cid = tok;
        }
    }

    (main_cid, side_cid)
}

pub fn strip_side_title_prefix(raw: &str) -> String {
    let t = raw.trim();
    if let Some(rest) = t.strip_prefix("Edit side question title:") {
        return rest.trim().to_string();
    }
    t.to_string()
}

/// Decide whether cursor `(x, y)` currently sits over Main pane/input vs Side pane/input.
/// Input boxes take priority when present, followed by full pane containers.
pub fn classify_cursor_zone(probe: &AgUiProbe, x: i32, y: i32) -> PaneZone {
    if probe.has_side_pane {
        if let Some(sr) = probe.side_input {
            if sr.contains_point_inclusive(x, y) {
                return PaneZone::Side;
            }
        }
        if let Some(mr) = probe.main_input {
            if mr.contains_point_inclusive(x, y) {
                return PaneZone::Main;
            }
        }
        if let Some(sp) = probe.side_pane {
            if sp.contains_point_inclusive(x, y) {
                return PaneZone::Side;
            }
        }
        if let Some(mp) = probe.main_pane {
            if mp.contains_point_inclusive(x, y) {
                return PaneZone::Main;
            }
        }
        PaneZone::None
    } else {
        if let Some(mr) = probe.main_input {
            if mr.contains_point_inclusive(x, y) {
                return PaneZone::Main;
            }
        }
        if let Some(mp) = probe.main_pane {
            if mp.contains_point_inclusive(x, y) {
                return PaneZone::Main;
            }
        }
        PaneZone::None
    }
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use std::sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Condvar, Mutex,
    };
    use std::thread;
    use std::time::Duration;
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationTreeWalker,
        IUIAutomationValuePattern, UIA_ButtonControlTypeId, UIA_ComboBoxControlTypeId,
        UIA_ControlTypePropertyId, UIA_DocumentControlTypeId, UIA_GroupControlTypeId,
        UIA_ValuePatternId,
    };
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

    pub const WM_HUD_UIA_UPDATED: u32 = WM_APP + 17;

    fn rect_from_uia(r: RECT) -> Option<AgPaneRect> {
        if r.right > r.left && r.bottom > r.top {
            Some(AgPaneRect {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
            })
        } else {
            None
        }
    }

    fn elem_rect(el: &IUIAutomationElement) -> Option<AgPaneRect> {
        unsafe { el.CurrentBoundingRectangle().ok().and_then(rect_from_uia) }
    }

    fn elem_name(el: &IUIAutomationElement) -> String {
        unsafe {
            el.CurrentName()
                .map(|b| b.to_string())
                .unwrap_or_default()
        }
    }

    fn elem_auto_id(el: &IUIAutomationElement) -> String {
        unsafe {
            el.CurrentAutomationId()
                .map(|b| b.to_string())
                .unwrap_or_default()
        }
    }

    fn elem_ctrl_type(el: &IUIAutomationElement) -> i32 {
        unsafe { el.CurrentControlType().map(|c| c.0).unwrap_or(0) }
    }

    fn elem_value_str(el: &IUIAutomationElement) -> String {
        unsafe {
            let Ok(pat) = el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            else {
                return String::new();
            };
            pat.CurrentValue()
                .map(|b| b.to_string())
                .unwrap_or_default()
        }
    }

    fn is_ag_local_url(url: &str) -> bool {
        (url.starts_with("https://127.0.0.1:") || url.starts_with("http://127.0.0.1:"))
            && !url.contains("obs=")
    }

    fn find_active_ag_document(
        automation: &IUIAutomation,
        walker: &IUIAutomationTreeWalker,
        root: &IUIAutomationElement,
    ) -> Option<(IUIAutomationElement, String, String, AgPaneRect)> {
        // First try fast UIA FindAll(Document) scoped to window descendants
        let var_doc = windows::core::VARIANT::from(UIA_DocumentControlTypeId.0);
        if let Ok(cond) = unsafe { automation.CreatePropertyCondition(UIA_ControlTypePropertyId, &var_doc) } {
            if let Ok(arr) = unsafe {
                root.FindAll(windows::Win32::UI::Accessibility::TreeScope_Descendants, &cond)
            } {
                let len = unsafe { arr.Length().unwrap_or(0) };
                let mut best_local: Option<(i32, IUIAutomationElement, String, String, AgPaneRect)> = None;
                let mut best_fallback: Option<(i32, IUIAutomationElement, String, String, AgPaneRect)> = None;

                for i in 0..len {
                    let Ok(el) = (unsafe { arr.GetElement(i) }) else {
                        continue;
                    };
                    let Some(rc) = elem_rect(&el) else {
                        continue;
                    };
                    if rc.width() < 260 || rc.height() < 180 {
                        continue;
                    }
                    let offscreen = unsafe { el.CurrentIsOffscreen().map(|b| b.as_bool()).unwrap_or(false) };
                    let url = elem_value_str(&el);
                    let name = elem_name(&el);
                    let area = rc.width().saturating_mul(rc.height());

                    if is_ag_local_url(&url) && url.contains("/c/") {
                        let score = if offscreen { 100 } else { 10_000 } + area / 1000;
                        if best_local.as_ref().map(|b| score > b.0).unwrap_or(true) {
                            let (mc, sc) = parse_ag_doc_url(&url);
                            best_local = Some((score, el, mc, sc, rc));
                        }
                    } else if is_ag_local_url(&url)
                        || url.starts_with("vscode-webview://")
                        || name.contains("Antigravity")
                    {
                        let score = if offscreen { 50 } else { 5_000 } + area / 1000;
                        if best_fallback.as_ref().map(|b| score > b.0).unwrap_or(true) {
                            let (mc, sc) = parse_ag_doc_url(&url);
                            best_fallback = Some((score, el, mc, sc, rc));
                        }
                    }
                }
                if let Some((_, el, mc, sc, rc)) = best_local {
                    return Some((el, mc, sc, rc));
                }
                if let Some((_, el, mc, sc, rc)) = best_fallback {
                    return Some((el, mc, sc, rc));
                }
            }
        }

        // Shallow BFS fallback without descending into unrelated Documents
        let mut q: VecDeque<(IUIAutomationElement, usize)> = VecDeque::new();
        q.push_back((root.clone(), 0));
        let mut steps = 0usize;
        while let Some((node, depth)) = q.pop_front() {
            steps += 1;
            if steps > 120 || depth > 7 {
                break;
            }
            if elem_ctrl_type(&node) == UIA_DocumentControlTypeId.0 {
                if let Some(rc) = elem_rect(&node) {
                    if rc.width() >= 260 && rc.height() >= 180 {
                        let url = elem_value_str(&node);
                        if is_ag_local_url(&url) {
                            let (mc, sc) = parse_ag_doc_url(&url);
                            return Some((node, mc, sc, rc));
                        }
                    }
                }
                continue;
            }
            if let Ok(mut ch) = unsafe { walker.GetFirstChildElement(&node) } {
                loop {
                    q.push_back((ch.clone(), depth + 1));
                    match unsafe { walker.GetNextSiblingElement(&ch) } {
                        Ok(nxt) => ch = nxt,
                        Err(_) => break,
                    }
                }
            }
        }
        None
    }

    fn is_log_marker_name(name: &str) -> bool {
        name == "Conversation Log"
            || name == "Side Question Conversation Log"
            || name == "You said"
            || name == "Agent said"
            || name.starts_with("Load older messages")
    }

    fn pad_input_rect(r: AgPaneRect, scale: f32, bounds: AgPaneRect) -> AgPaneRect {
        let pad_x = (14.0 * scale).round() as i32;
        let pad_r = (52.0 * scale).round() as i32;
        let pad_t = (10.0 * scale).round() as i32;
        let pad_b = (48.0 * scale).round() as i32;
        AgPaneRect {
            left: (r.left - pad_x).max(bounds.left),
            top: (r.top - pad_t).max(bounds.top),
            right: (r.right + pad_r).min(bounds.right),
            bottom: (r.bottom + pad_b).min(bounds.bottom),
        }
    }

    pub fn probe_antigravity_ui(
        automation: &IUIAutomation,
        hwnd: HWND,
        win_rect: RECT,
        dpi: f32,
    ) -> AgUiProbe {
        let scale = if dpi >= 96.0 { dpi / 96.0 } else { 1.0 };
        let mut out = AgUiProbe {
            hwnd_raw: hwnd.0 as isize,
            ..Default::default()
        };
        let Ok(root) = (unsafe { automation.ElementFromHandle(hwnd) }) else {
            return out;
        };
        let Ok(walker) = (unsafe { automation.ControlViewWalker() }) else {
            return out;
        };

        let win_box = rect_from_uia(win_rect).unwrap_or(AgPaneRect {
            left: win_rect.left,
            top: win_rect.top,
            right: win_rect.left + 1200,
            bottom: win_rect.top + 800,
        });

        let (scan_root, doc_main_cid, doc_side_cid, doc_box) =
            match find_active_ag_document(automation, &walker, &root) {
                Some((doc, mc, sc, rc)) => (doc, mc, sc, rc),
                None => (root.clone(), String::new(), String::new(), win_box),
            };
        out.main_cid = doc_main_cid;
        out.side_cid = doc_side_cid;

        let mut sidebar_right: Option<i32> = None;
        let mut side_grp_rect: Option<AgPaneRect> = None;
        let mut side_title = String::new();
        let mut inputs: Vec<(AgPaneRect, bool)> = Vec::new();

        // Selective tree walk that skips Sidebar internals & huge scrollable Conversation Logs.
        // bool in queue marks `in_side_subtree`.
        let mut stack: Vec<(IUIAutomationElement, bool, usize)> = vec![(scan_root, false, 0)];
        let mut visited = 0usize;
        while let Some((node, in_side, depth)) = stack.pop() {
            visited += 1;
            if visited > 600 || depth > 32 {
                break;
            }
            let ctype = elem_ctrl_type(&node);
            let name = elem_name(&node);
            let auto_id = elem_auto_id(&node);

            if is_log_marker_name(&name) {
                continue;
            }

            if ctype == UIA_GroupControlTypeId.0 && name == "Sidebar" {
                if let Some(rc) = elem_rect(&node) {
                    sidebar_right = Some(rc.right);
                }
                continue;
            }

            let next_in_side = if ctype == UIA_GroupControlTypeId.0 && name == "Side Question" {
                if let Some(rc) = elem_rect(&node) {
                    side_grp_rect = Some(rc);
                }
                true
            } else {
                in_side
            };

            if ctype == UIA_ButtonControlTypeId.0 && name.starts_with("Edit side question title:")
            {
                let t = strip_side_title_prefix(&name);
                if !t.is_empty() {
                    side_title = t;
                }
            }

            let is_msg_input = (ctype == UIA_ComboBoxControlTypeId.0 && name == "Message input")
                || auto_id == "antigravity.agentSidePanelInputBox";
            if is_msg_input {
                if let Some(rc) = elem_rect(&node) {
                    inputs.push((rc, next_in_side));
                }
                continue;
            }

            // Collect children in reverse order so left-to-right DFS order is preserved
            let mut children: Vec<IUIAutomationElement> = Vec::new();
            let mut log_container = false;
            if let Ok(mut ch) = unsafe { walker.GetFirstChildElement(&node) } {
                let mut child_idx = 0usize;
                loop {
                    child_idx += 1;
                    if child_idx <= 8 {
                        let ch_name = elem_name(&ch);
                        if is_log_marker_name(&ch_name) {
                            log_container = true;
                            break;
                        }
                    }
                    children.push(ch.clone());
                    if children.len() >= 48 {
                        break;
                    }
                    match unsafe { walker.GetNextSiblingElement(&ch) } {
                        Ok(nxt) => ch = nxt,
                        Err(_) => break,
                    }
                }
            }
            if !log_container {
                for ch in children.into_iter().rev() {
                    stack.push((ch, next_in_side, depth + 1));
                }
            }
        }

        // Fallback if Document URL had no side_cid or if Side Question exists
        out.side_title = side_title;
        if let Some(sg) = side_grp_rect {
            let tab_lift = (38.0 * scale).round() as i32;
            let top_min = doc_box.top + (28.0 * scale).round() as i32;
            let side_box = AgPaneRect {
                left: sg.left,
                top: (sg.top - tab_lift).max(top_min),
                right: sg.right.max(doc_box.right.min(sg.right + (4.0 * scale).round() as i32)),
                bottom: sg.bottom.max(doc_box.bottom - (4.0 * scale).round() as i32),
            };
            out.has_side_pane = true;
            out.side_pane = Some(side_box);

            let left_bound = sidebar_right
                .unwrap_or(doc_box.left)
                .min(side_box.left - 80);
            let main_box = AgPaneRect {
                left: left_bound.max(doc_box.left),
                top: top_min,
                right: side_box.left,
                bottom: doc_box.bottom,
            };
            out.main_pane = Some(main_box);

            for (ir, flagged_side) in inputs {
                let (cx, _) = ir.center();
                let in_side = flagged_side || cx >= side_box.left;
                if in_side {
                    out.side_input = Some(pad_input_rect(ir, scale, side_box));
                } else {
                    out.main_input = Some(pad_input_rect(ir, scale, main_box));
                }
            }
        } else {
            out.has_side_pane = false;
            let top_min = doc_box.top + (28.0 * scale).round() as i32;
            let left_bound = sidebar_right.unwrap_or(doc_box.left);
            let main_box = AgPaneRect {
                left: left_bound.max(doc_box.left),
                top: top_min,
                right: doc_box.right,
                bottom: doc_box.bottom,
            };
            out.main_pane = Some(main_box);
            if let Some((ir, _)) = inputs.into_iter().next() {
                out.main_input = Some(pad_input_rect(ir, scale, main_box));
            }
        }

        // Focused element check (non-intrusive COM lookup)
        if let Ok(focused) = unsafe { automation.GetFocusedElement() } {
            if let Some(fr) = elem_rect(&focused) {
                let (fx, fy) = fr.center();
                out.focused_zone = classify_cursor_zone(&out, fx, fy);
            }
        }

        out
    }

    #[derive(Clone)]
    struct TargetSpec {
        hwnd_raw: isize,
        rect: RECT,
        dpi: f32,
    }

    pub struct UiaMonitor {
        shared: Arc<UiaShared>,
    }

    struct UiaShared {
        target: Mutex<TargetSpec>,
        latest: Mutex<AgUiProbe>,
        revision: AtomicU64,
        nudge: AtomicBool,
        stop: AtomicBool,
        cv: Condvar,
    }

    impl UiaMonitor {
        pub fn start(hud_hwnd_raw: isize) -> Self {
            let shared = Arc::new(UiaShared {
                target: Mutex::new(TargetSpec {
                    hwnd_raw: 0,
                    rect: RECT::default(),
                    dpi: 96.0,
                }),
                latest: Mutex::new(AgUiProbe::default()),
                revision: AtomicU64::new(0),
                nudge: AtomicBool::new(false),
                stop: AtomicBool::new(false),
                cv: Condvar::new(),
            });
            let worker_shared = Arc::clone(&shared);
            thread::Builder::new()
                .name("qm-hud-uia".to_string())
                .spawn(move || unsafe {
                    let co_hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                    let co_ok = co_hr.is_ok();
                    let automation: Option<IUIAutomation> =
                        CoCreateInstance(&CUIAutomation, None, CLSCTX_ALL).ok();
                    let mut last_probe = AgUiProbe::default();
                    loop {
                        if worker_shared.stop.load(Ordering::Relaxed) {
                            break;
                        }
                        let spec = worker_shared
                            .target
                            .lock()
                            .map(|g| g.clone())
                            .unwrap_or(TargetSpec {
                                hwnd_raw: 0,
                                rect: RECT::default(),
                                dpi: 96.0,
                            });

                        if spec.hwnd_raw != 0 {
                            if let Some(ref uia) = automation {
                                let hwnd = HWND(spec.hwnd_raw as *mut std::ffi::c_void);
                                let probe = probe_antigravity_ui(uia, hwnd, spec.rect, spec.dpi);
                                if probe != last_probe {
                                    last_probe = probe.clone();
                                    if let Ok(mut g) = worker_shared.latest.lock() {
                                        *g = probe;
                                    }
                                    worker_shared.revision.fetch_add(1, Ordering::Release);
                                    if hud_hwnd_raw != 0 {
                                        let h = HWND(hud_hwnd_raw as *mut std::ffi::c_void);
                                        let _ = PostMessageW(h, WM_HUD_UIA_UPDATED, None, None);
                                    }
                                }
                            }
                        }

                        if let Ok(guard) = worker_shared.target.lock() {
                            let _ = worker_shared.cv.wait_timeout_while(
                                guard,
                                Duration::from_millis(220),
                                |_| {
                                    !worker_shared.stop.load(Ordering::Relaxed)
                                        && !worker_shared.nudge.swap(false, Ordering::AcqRel)
                                },
                            );
                        } else {
                            thread::sleep(Duration::from_millis(220));
                        }
                    }
                    drop(automation);
                    if co_ok {
                        CoUninitialize();
                    }
                })
                .ok();
            Self { shared }
        }

        pub fn set_target(&self, hwnd: HWND, rect: RECT, dpi: f32) {
            let raw = hwnd.0 as isize;
            let mut changed = false;
            if let Ok(mut g) = self.shared.target.lock() {
                if g.hwnd_raw != raw
                    || g.rect.left != rect.left
                    || g.rect.top != rect.top
                    || g.rect.right != rect.right
                    || g.rect.bottom != rect.bottom
                    || (g.dpi - dpi).abs() > 0.5
                {
                    g.hwnd_raw = raw;
                    g.rect = rect;
                    g.dpi = dpi;
                    changed = true;
                }
            }
            if changed {
                self.nudge();
            }
        }

        pub fn clear_target(&self) {
            if let Ok(mut g) = self.shared.target.lock() {
                g.hwnd_raw = 0;
            }
        }

        pub fn nudge(&self) {
            self.shared.nudge.store(true, Ordering::Release);
            self.shared.cv.notify_all();
        }

        pub fn revision(&self) -> u64 {
            self.shared.revision.load(Ordering::Acquire)
        }

        pub fn latest(&self) -> AgUiProbe {
            self.shared
                .latest
                .lock()
                .map(|g| g.clone())
                .unwrap_or_default()
        }

        pub fn stop(&self) {
            self.shared.stop.store(true, Ordering::Release);
            self.shared.cv.notify_all();
        }
    }
}

#[cfg(windows)]
pub use win_impl::{UiaMonitor, WM_HUD_UIA_UPDATED};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_ag_doc_url_main_and_side() {
        let u1 = "https://127.0.0.1:51670/c/a570fee7-1dab-44dd-abcb-10f1ee5132f2?project=a81f8cf9-c017-4cc4-b1e3-528df5fd6a00&tab=side_question__e5a3a26b-69de-4737-89af-36d7cc8466fd";
        assert_eq!(
            parse_ag_doc_url(u1),
            (
                "a570fee7-1dab-44dd-abcb-10f1ee5132f2".to_string(),
                "e5a3a26b-69de-4737-89af-36d7cc8466fd".to_string()
            )
        );

        let u2 = "https://127.0.0.1:51670/c/af6bf617-7cde-41a2-8586-f2186107d8bc?project=123";
        assert_eq!(
            parse_ag_doc_url(u2),
            (
                "af6bf617-7cde-41a2-8586-f2186107d8bc".to_string(),
                String::new()
            )
        );
    }

    #[test]
    fn test_classify_cursor_zone_split_panes_and_inputs() {
        let probe = AgUiProbe {
            has_side_pane: true,
            main_pane: Some(AgPaneRect {
                left: 220,
                top: 48,
                right: 960,
                bottom: 1040,
            }),
            side_pane: Some(AgPaneRect {
                left: 960,
                top: 48,
                right: 1910,
                bottom: 1040,
            }),
            main_input: Some(AgPaneRect {
                left: 240,
                top: 900,
                right: 940,
                bottom: 1030,
            }),
            side_input: Some(AgPaneRect {
                left: 980,
                top: 900,
                right: 1890,
                bottom: 1030,
            }),
            ..Default::default()
        };

        // Hover over Side input box -> Side
        assert_eq!(classify_cursor_zone(&probe, 1300, 960), PaneZone::Side);
        // Hover over Main input box -> Main
        assert_eq!(classify_cursor_zone(&probe, 520, 960), PaneZone::Main);
        // Hover over Side chat thread -> Side
        assert_eq!(classify_cursor_zone(&probe, 1200, 400), PaneZone::Side);
        // Hover over Main chat thread -> Main
        assert_eq!(classify_cursor_zone(&probe, 400, 400), PaneZone::Main);
        // Hover over Sidebar / Top chrome -> None (sticky handled by caller)
        assert_eq!(classify_cursor_zone(&probe, 100, 300), PaneZone::None);
        assert_eq!(classify_cursor_zone(&probe, 1400, 20), PaneZone::None);
    }

    #[test]
    fn test_strip_side_title_prefix() {
        assert_eq!(
            strip_side_title_prefix("Edit side question title: Number 1"),
            "Number 1"
        );
        assert_eq!(strip_side_title_prefix("Casual Greeting"), "Casual Greeting");
    }
}
