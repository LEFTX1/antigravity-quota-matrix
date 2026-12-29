use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::time::SystemTime;
use serde_json::Value;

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

#[allow(dead_code)]
pub fn strip_side_title_prefix(raw: &str) -> String {
    let t = raw.trim();
    if let Some(rest) = t.strip_prefix("Edit side question title:") {
        return rest.trim().to_string();
    }
    t.to_string()
}

pub fn is_sidebar_group_name(name: &str) -> bool {
    matches!(
        name.trim(),
        "Sidebar" | "边栏" | "侧边栏" | "邊欄" | "側邊欄"
    )
}

pub fn is_chrome_skip_group_name(name: &str) -> bool {
    matches!(
        name.trim(),
        "面包屑导航"
            | "麵包屑導航"
            | "Breadcrumb"
            | "Breadcrumbs"
            | "对话轮次"
            | "對話輪次"
            | "Conversation turns"
            | "Conversation Turns"
            | "回答操作"
            | "Response actions"
    )
}

pub fn is_side_question_group_name(name: &str) -> bool {
    let t = name.trim();
    if t.is_empty() || is_sidebar_group_name(t) {
        return false;
    }
    let low = t.to_ascii_lowercase();
    low == "side question"
        || low == "side conversation"
        || low == "side chat"
        || low.starts_with("side question:")
        || low.starts_with("side question ")
        || matches!(
            t,
            "侧边问答"
                | "侧边对话"
                | "侧边问题"
                | "附带问题"
                | "旁白问题"
                | "支线问题"
                | "支线对话"
                | "分支对话"
                | "側邊問答"
                | "側邊對話"
                | "側邊問題"
                | "附帶問題"
        )
        || t.starts_with("侧边问答")
        || t.starts_with("侧边对话")
        || t.starts_with("附带问题")
}

pub fn is_log_marker_name(name: &str) -> bool {
    let t = name.trim();
    t == "Conversation Log"
        || t == "Side Question Conversation Log"
        || t.ends_with("Conversation Log")
        || t == "You said"
        || t == "Agent said"
        || t == "你说"
        || t == "智能体说"
        || t == "你說"
        || t == "智能體說"
        || t == "对话日志"
        || t.ends_with("对话日志")
        || t == "對話日誌"
        || t.ends_with("對話日誌")
        || t.starts_with("Load older messages")
        || t.starts_with("加载较早的消息")
        || t.starts_with("加载更早的消息")
        || t.starts_with("載入較早的訊息")
        || t.starts_with("載入更早的訊息")
}

pub fn is_message_input_name(name: &str, auto_id: &str) -> bool {
    if auto_id == "antigravity.agentSidePanelInputBox" {
        return true;
    }
    let t = name.trim();
    if t.is_empty() {
        return false;
    }
    let low = t.to_ascii_lowercase();
    low == "message input"
        || low.contains("message input")
        || low.contains("ask a follow-up")
        || matches!(
            t,
            "消息输入框" | "消息输入" | "输入消息" | "訊息輸入框" | "訊息輸入" | "輸入訊息"
        )
        || t.contains("消息输入")
        || t.contains("訊息輸入")
}

pub fn extract_side_edit_title(name: &str) -> Option<String> {
    let t = name.trim();
    for prefix in [
        "Edit side question title:",
        "Edit side conversation title:",
        "编辑侧边问答标题：",
        "编辑侧边问答标题:",
        "编辑侧边对话标题：",
        "编辑侧边对话标题:",
        "编辑附带问题标题：",
        "编辑附带问题标题:",
        "编辑侧边问题标题：",
        "编辑侧边问题标题:",
        "編輯側邊問答標題：",
        "編輯側邊問答標題:",
        "編輯側邊對話標題：",
        "編輯側邊對話標題:",
    ] {
        if let Some(rest) = t.strip_prefix(prefix) {
            let cleaned = rest.trim();
            if !cleaned.is_empty() {
                return Some(cleaned.to_string());
            }
        }
    }
    None
}

pub fn extract_owned_conv_title(name: &str) -> Option<String> {
    let t = name.trim();
    for prefix in [
        "所属对话：",
        "所属对话:",
        "所屬對話：",
        "所屬對話:",
        "Conversation:",
        "Conversation：",
    ] {
        if let Some(rest) = t.strip_prefix(prefix) {
            let cleaned = rest.trim();
            if !cleaned.is_empty() {
                return Some(cleaned.to_string());
            }
        }
    }
    None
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

#[allow(clippy::too_many_arguments)]
pub fn resolve_pane_layout(
    doc_box: AgPaneRect,
    scale: f32,
    sidebar_right: Option<i32>,
    explicit_side_grp: Option<AgPaneRect>,
    candidate_groups: &[AgPaneRect],
    inputs: &[(AgPaneRect, bool)],
    conv_titles: &[(AgPaneRect, String)],
    explicit_side_title: &str,
    has_url_side_cid: bool,
    out: &mut AgUiProbe,
) {
    let tab_lift = (38.0 * scale).round() as i32;
    let top_min = doc_box.top + (28.0 * scale).round() as i32;
    let work_left = sidebar_right
        .filter(|&sr| sr > doc_box.left && sr < doc_box.right - 260)
        .unwrap_or(doc_box.left);
    let work_w = (doc_box.right - work_left).max(0);

    let mut sorted_inputs: Vec<(AgPaneRect, bool)> = inputs.to_vec();
    sorted_inputs.sort_by_key(|(r, _)| r.center().0);

    // Priority 1: explicit named Side Question container.
    let mut side_grp = explicit_side_grp;

    // Priority 2: 100% language-independent split detection from two horizontally separated inputs.
    if side_grp.is_none() && sorted_inputs.len() >= 2 {
        let left_in = sorted_inputs[0].0;
        let right_in = sorted_inputs[sorted_inputs.len() - 1].0;
        if right_in.left >= left_in.right - (24.0 * scale).round() as i32
            && right_in.center().0 - left_in.center().0 >= (180.0 * scale).round() as i32
        {
            let best_grp = candidate_groups
                .iter()
                .copied()
                .filter(|g| {
                    g.left <= right_in.left + 16
                        && g.right >= right_in.right - 16
                        && g.left >= left_in.right - 40
                        && g.width() <= (work_w * 78) / 100
                })
                .min_by_key(|g| g.width());
            if let Some(bg) = best_grp {
                side_grp = Some(bg);
            } else {
                let min_split = work_left + 160;
                let max_split = (doc_box.right - 180).max(min_split);
                let split_x = ((left_in.right + right_in.left) / 2).clamp(min_split, max_split);
                side_grp = Some(AgPaneRect {
                    left: split_x,
                    top: top_min,
                    right: doc_box.right,
                    bottom: doc_box.bottom,
                });
            }
        }
    }

    // Priority 3: URL contains `side_question__<uuid>` and geometry does not show a single full-width pane.
    if side_grp.is_none() && has_url_side_cid && work_w >= 480 {
        let mid_x = work_left + work_w / 2;
        let single_full_width = sorted_inputs.len() == 1 && {
            let r = sorted_inputs[0].0;
            r.left < mid_x - 40 && r.right > mid_x + 40 && r.width() > (work_w * 55) / 100
        };
        if !single_full_width {
            let single_left_only =
                sorted_inputs.len() == 1 && sorted_inputs[0].0.right <= doc_box.right - 200;
            let single_right_only =
                sorted_inputs.len() == 1 && sorted_inputs[0].0.left >= work_left + 200;
            let best_right_grp = candidate_groups
                .iter()
                .copied()
                .filter(|g| {
                    g.right >= doc_box.right - 48
                        && g.left >= work_left + 160
                        && g.width() >= 200
                        && g.width() <= (work_w * 75) / 100
                        && (!single_left_only || g.left >= sorted_inputs[0].0.right - 40)
                        && (!single_right_only || g.left <= sorted_inputs[0].0.left + 16)
                })
                .min_by_key(|g| g.width());
            if let Some(bg) = best_right_grp {
                side_grp = Some(bg);
            } else if single_left_only {
                let min_split = work_left + 200;
                let max_split = (doc_box.right - 180).max(min_split);
                let split_x = (sorted_inputs[0].0.right + (16.0 * scale).round() as i32)
                    .clamp(min_split, max_split);
                side_grp = Some(AgPaneRect {
                    left: split_x,
                    top: top_min,
                    right: doc_box.right,
                    bottom: doc_box.bottom,
                });
            } else if single_right_only {
                let min_split = work_left + 180;
                let max_split = (doc_box.right - 200).max(min_split);
                let split_x = (sorted_inputs[0].0.left - (16.0 * scale).round() as i32)
                    .clamp(min_split, max_split);
                side_grp = Some(AgPaneRect {
                    left: split_x,
                    top: top_min,
                    right: doc_box.right,
                    bottom: doc_box.bottom,
                });
            } else {
                let split_x = work_left + (work_w * 55) / 100;
                side_grp = Some(AgPaneRect {
                    left: split_x,
                    top: top_min,
                    right: doc_box.right,
                    bottom: doc_box.bottom,
                });
            }
        }
    }

    if let Some(sg) = side_grp {
        let side_right = if doc_box.right - sg.right <= (48.0 * scale).round() as i32 {
            doc_box.right
        } else {
            sg.right.max(doc_box.right.min(sg.right + (4.0 * scale).round() as i32))
        };
        let side_box = AgPaneRect {
            left: sg.left,
            top: (sg.top - tab_lift).max(top_min),
            right: side_right,
            bottom: sg.bottom.max(doc_box.bottom - (4.0 * scale).round() as i32),
        };
        out.has_side_pane = true;
        out.side_pane = Some(side_box);

        let left_bound = work_left.min(side_box.left - 80);
        let main_box = AgPaneRect {
            left: left_bound.max(doc_box.left),
            top: top_min,
            right: side_box.left,
            bottom: doc_box.bottom,
        };
        out.main_pane = Some(main_box);

        for (ir, flagged_side) in sorted_inputs {
            let (cx, _) = ir.center();
            let in_side = flagged_side || cx >= side_box.left;
            if in_side {
                out.side_input = Some(pad_input_rect(ir, scale, side_box));
            } else {
                out.main_input = Some(pad_input_rect(ir, scale, main_box));
            }
        }

        if !explicit_side_title.is_empty() {
            out.side_title = explicit_side_title.to_string();
        } else if let Some((_, title)) = conv_titles
            .iter()
            .find(|(rc, _)| rc.center().0 >= side_box.left)
        {
            out.side_title = title.clone();
        }
    } else {
        out.has_side_pane = false;
        out.side_title = explicit_side_title.to_string();
        let main_box = AgPaneRect {
            left: work_left.max(doc_box.left),
            top: top_min,
            right: doc_box.right,
            bottom: doc_box.bottom,
        };
        out.main_pane = Some(main_box);
        if let Some((ir, _)) = sorted_inputs.into_iter().next() {
            out.main_input = Some(pad_input_rect(ir, scale, main_box));
        }
    }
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

/// Compute UIA worker wait timeout (ms). Returns `None` to park indefinitely while inactive.
pub fn compute_uia_wait_ms(active: bool, hwnd_raw: isize, ag_foreground: bool) -> Option<u64> {
    if !active || hwnd_raw == 0 {
        None
    } else if ag_foreground {
        Some(1000)
    } else {
        Some(5000)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppStorageAuxPane {
    pub is_open: bool,
    pub active_side_cid: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppStorageLayout {
    pub sidebar_width: f64,
    pub aux_pane_width: f64,
    pub zoom_level: f64,
    pub panes: HashMap<String, AppStorageAuxPane>,
}

fn parse_embedded_json(v: &Value) -> Option<Value> {
    match v {
        Value::Object(_) => Some(v.clone()),
        Value::String(s) => serde_json::from_str::<Value>(s).ok(),
        _ => None,
    }
}

fn parse_json_f64(v: Option<&Value>, default: f64) -> f64 {
    match v {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(default),
        Some(Value::String(s)) => s.trim().parse::<f64>().unwrap_or(default),
        _ => default,
    }
}

/// Pure local-disk parser for Antigravity's `%APPDATA%\Antigravity\app_storage.json`.
/// Zero UIA / zero AXTree / zero private RPCs.
pub fn parse_app_storage_layout(raw: &str) -> Option<AppStorageLayout> {
    let root: Value = serde_json::from_str(raw).ok()?;
    let obj = root.as_object()?;
    let sidebar_width = parse_json_f64(obj.get("sidebarWidth"), 256.0).clamp(0.0, 640.0);
    let aux_pane_width = parse_json_f64(obj.get("auxPaneWidth"), 45.0);
    let zoom_level = parse_json_f64(obj.get("zoomLevel"), 0.0).clamp(-3.0, 5.0);

    let mut panes: HashMap<String, AppStorageAuxPane> = HashMap::new();
    if let Some(v1) = obj.get("aux-pane-session").and_then(parse_embedded_json) {
        if let Some(cp) = v1.get("conversationPanes").and_then(|v| v.as_object()) {
            for (cid, entry) in cp {
                let open = entry
                    .get("isPaneOpen")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                panes.entry(cid.clone()).or_default().is_open = open;
            }
        }
    }
    if let Some(v2) = obj.get("aux-pane-v2-session").and_then(parse_embedded_json) {
        if let Some(cp) = v2.get("conversationPanes").and_then(|v| v.as_object()) {
            for (cid, entry) in cp {
                let active_id = entry
                    .get("activeTabId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let mut side_cid = String::new();
                if let Some(rest) = active_id.strip_prefix("side_question__") {
                    if is_uuid_token(rest) {
                        side_cid = rest.to_string();
                    }
                }
                if side_cid.is_empty() && !active_id.is_empty() {
                    if let Some(tabs) = entry.get("tabs").and_then(|v| v.as_array()) {
                        for tab in tabs {
                            if tab.get("id").and_then(|v| v.as_str()) == Some(active_id) {
                                if let Some(sc) = tab
                                    .get("content")
                                    .and_then(|c| c.get("sideQuestionView"))
                                    .and_then(|s| s.get("cascadeId"))
                                    .and_then(|v| v.as_str())
                                {
                                    if is_uuid_token(sc) {
                                        side_cid = sc.to_string();
                                    }
                                }
                                break;
                            }
                        }
                    }
                }
                if !side_cid.is_empty() {
                    panes.entry(cid.clone()).or_default().active_side_cid = side_cid;
                }
            }
        }
    }

    Some(AppStorageLayout {
        sidebar_width,
        aux_pane_width,
        zoom_level,
        panes,
    })
}

pub fn antigravity_app_storage_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA")
            .map(|p| PathBuf::from(p).join("Antigravity").join("app_storage.json"))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

pub fn build_probe_from_app_storage(
    layout: &AppStorageLayout,
    hwnd_raw: isize,
    client_box: AgPaneRect,
    dpi: f32,
    main_cid: &str,
    side_title: &str,
) -> AgUiProbe {
    let mut out = AgUiProbe {
        hwnd_raw,
        main_cid: main_cid.to_string(),
        ..Default::default()
    };
    if client_box.width() < 260 || client_box.height() < 180 {
        return out;
    }

    let dpi_scale = if dpi >= 96.0 { (dpi as f64) / 96.0 } else { 1.0 };
    let zoom_factor = 1.2_f64.powf(layout.zoom_level) * dpi_scale;
    let top_min = client_box.top + (38.0 * zoom_factor).round() as i32;
    let sidebar_w = (layout.sidebar_width * zoom_factor).round() as i32;
    let work_left = if sidebar_w > 0 && sidebar_w < client_box.width() - 260 {
        client_box.left + sidebar_w
    } else {
        client_box.left
    };
    let work_w = (client_box.right - work_left).max(0);

    let active_side = if main_cid.is_empty() {
        None
    } else {
        layout
            .panes
            .get(main_cid)
            .filter(|p| p.is_open && !p.active_side_cid.is_empty())
            .map(|p| p.active_side_cid.as_str())
    };

    if let Some(side_cid) = active_side {
        if work_w >= 420 {
            let raw_aux = layout.aux_pane_width;
            let aux_px_f = if raw_aux > 100.0 {
                raw_aux * zoom_factor
            } else if raw_aux >= 10.0 && raw_aux <= 90.0 {
                (work_w as f64) * (raw_aux / 100.0)
            } else {
                (work_w as f64) * 0.45
            };
            let min_pane = 180;
            let max_aux = (work_w - min_pane).max(min_pane);
            let aux_px = (aux_px_f.round() as i32).clamp(min_pane, max_aux);
            let split_x = (client_box.right - aux_px)
                .clamp(work_left + min_pane, client_box.right - min_pane);

            out.side_cid = side_cid.to_string();
            out.side_title = side_title.to_string();
            out.has_side_pane = true;
            out.main_pane = Some(AgPaneRect {
                left: work_left,
                top: top_min,
                right: split_x,
                bottom: client_box.bottom,
            });
            out.side_pane = Some(AgPaneRect {
                left: split_x,
                top: top_min,
                right: client_box.right,
                bottom: client_box.bottom,
            });
            return out;
        }
    }

    out.has_side_pane = false;
    out.main_pane = Some(AgPaneRect {
        left: work_left,
        top: top_min,
        right: client_box.right,
        bottom: client_box.bottom,
    });
    out
}

#[derive(Default)]
pub struct AppStorageCache {
    mtime: Option<SystemTime>,
    size: u64,
    layout: Option<AppStorageLayout>,
}

impl AppStorageCache {
    /// Returns `(layout_ref, changed)` using a single `fs::metadata` stat on steady-state ticks.
    pub fn load_if_changed(&mut self, path: &PathBuf) -> (Option<&AppStorageLayout>, bool) {
        let Ok(meta) = fs::metadata(path) else {
            return (self.layout.as_ref(), false);
        };
        let mtime = meta.modified().ok();
        let size = meta.len();
        if self.layout.is_some() && self.mtime == mtime && self.size == size {
            return (self.layout.as_ref(), false);
        }
        let Ok(raw) = fs::read_to_string(path) else {
            return (self.layout.as_ref(), false);
        };
        if let Some(parsed) = parse_app_storage_layout(&raw) {
            self.mtime = mtime;
            self.size = size;
            self.layout = Some(parsed);
            (self.layout.as_ref(), true)
        } else {
            // Keep last valid layout if file was caught mid-write.
            (self.layout.as_ref(), false)
        }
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
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationCacheRequest, IUIAutomationElement,
        IUIAutomationTreeWalker, IUIAutomationValuePattern, TreeScope_Descendants,
        TreeScope_Element, UIA_AutomationIdPropertyId, UIA_BoundingRectanglePropertyId,
        UIA_ButtonControlTypeId, UIA_ComboBoxControlTypeId, UIA_ControlTypePropertyId,
        UIA_DocumentControlTypeId, UIA_EditControlTypeId, UIA_GroupControlTypeId,
        UIA_IsOffscreenPropertyId, UIA_NamePropertyId, UIA_PaneControlTypeId,
        UIA_TextControlTypeId, UIA_ValuePatternId,
    };
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

    pub const WM_HUD_UIA_UPDATED: u32 = WM_APP + 17;
    const DOC_RESCAN_INTERVAL: Duration = Duration::from_secs(10);
    const TREE_WALK_FG_INTERVAL: Duration = Duration::from_millis(1500);
    const TREE_WALK_BG_INTERVAL: Duration = Duration::from_secs(4);
    const NUDGE_DEBOUNCE: Duration = Duration::from_millis(150);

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

    fn build_doc_cache_req(automation: &IUIAutomation) -> Option<IUIAutomationCacheRequest> {
        unsafe {
            let req = automation.CreateCacheRequest().ok()?;
            let _ = req.SetTreeScope(TreeScope_Element);
            let _ = req.AddProperty(UIA_NamePropertyId);
            let _ = req.AddProperty(UIA_BoundingRectanglePropertyId);
            let _ = req.AddProperty(UIA_IsOffscreenPropertyId);
            Some(req)
        }
    }

    fn build_walk_cache_req(automation: &IUIAutomation) -> Option<IUIAutomationCacheRequest> {
        unsafe {
            let req = automation.CreateCacheRequest().ok()?;
            let _ = req.SetTreeScope(TreeScope_Element);
            let _ = req.AddProperty(UIA_ControlTypePropertyId);
            let _ = req.AddProperty(UIA_NamePropertyId);
            let _ = req.AddProperty(UIA_AutomationIdPropertyId);
            let _ = req.AddProperty(UIA_BoundingRectanglePropertyId);
            Some(req)
        }
    }

    fn cached_elem_rect(el: &IUIAutomationElement) -> Option<AgPaneRect> {
        unsafe {
            el.CachedBoundingRectangle()
                .ok()
                .and_then(rect_from_uia)
                .or_else(|| elem_rect(el))
        }
    }

    fn cached_elem_name(el: &IUIAutomationElement) -> String {
        unsafe {
            el.CachedName()
                .map(|b| b.to_string())
                .unwrap_or_else(|_| elem_name(el))
        }
    }

    fn cached_elem_auto_id(el: &IUIAutomationElement) -> String {
        unsafe {
            el.CachedAutomationId()
                .map(|b| b.to_string())
                .unwrap_or_else(|_| elem_auto_id(el))
        }
    }

    fn cached_elem_ctrl_type(el: &IUIAutomationElement) -> i32 {
        unsafe {
            el.CachedControlType()
                .map(|c| c.0)
                .unwrap_or_else(|_| elem_ctrl_type(el))
        }
    }

    fn cached_elem_offscreen(el: &IUIAutomationElement) -> bool {
        unsafe {
            el.CachedIsOffscreen()
                .map(|b| b.as_bool())
                .unwrap_or_else(|_| el.CurrentIsOffscreen().map(|b| b.as_bool()).unwrap_or(false))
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
        doc_cache: Option<&IUIAutomationCacheRequest>,
    ) -> Option<(IUIAutomationElement, String, String, AgPaneRect)> {
        // First try batched UIA FindAllBuildCache(Document) scoped to window descendants
        let var_doc = windows::core::VARIANT::from(UIA_DocumentControlTypeId.0);
        if let Ok(cond) = unsafe { automation.CreatePropertyCondition(UIA_ControlTypePropertyId, &var_doc) } {
            let arr_res = unsafe {
                match doc_cache {
                    Some(req) => root.FindAllBuildCache(TreeScope_Descendants, &cond, req),
                    None => root.FindAll(TreeScope_Descendants, &cond),
                }
            };
            if let Ok(arr) = arr_res {
                let len = unsafe { arr.Length().unwrap_or(0) };
                let mut best_local: Option<(i32, IUIAutomationElement, String, String, AgPaneRect)> = None;
                let mut best_fallback: Option<(i32, IUIAutomationElement, String, String, AgPaneRect)> = None;

                for i in 0..len {
                    let Ok(el) = (unsafe { arr.GetElement(i) }) else {
                        continue;
                    };
                    let Some(rc) = (if doc_cache.is_some() {
                        cached_elem_rect(&el)
                    } else {
                        elem_rect(&el)
                    }) else {
                        continue;
                    };
                    if rc.width() < 260 || rc.height() < 180 {
                        continue;
                    }
                    let offscreen = if doc_cache.is_some() {
                        cached_elem_offscreen(&el)
                    } else {
                        unsafe { el.CurrentIsOffscreen().map(|b| b.as_bool()).unwrap_or(false) }
                    };
                    let name = if doc_cache.is_some() {
                        cached_elem_name(&el)
                    } else {
                        elem_name(&el)
                    };
                    let url = elem_value_str(&el);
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

    struct CachedDocState {
        hwnd_raw: isize,
        doc_el: IUIAutomationElement,
        main_cid: String,
        side_cid: String,
        doc_box: AgPaneRect,
        last_doc_scan: Instant,
        last_tree_walk: Instant,
    }

    fn probe_antigravity_ui_cached(
        automation: &IUIAutomation,
        hwnd: HWND,
        win_rect: RECT,
        dpi: f32,
        ag_foreground: bool,
        force_doc_scan: bool,
        force_tree_walk: bool,
        doc_cache: Option<&IUIAutomationCacheRequest>,
        walk_cache: Option<&IUIAutomationCacheRequest>,
        cached_doc: &mut Option<CachedDocState>,
        prev_probe: &AgUiProbe,
    ) -> AgUiProbe {
        let hwnd_raw = hwnd.0 as isize;
        let scale = if dpi >= 96.0 { dpi / 96.0 } else { 1.0 };
        let mut out = AgUiProbe {
            hwnd_raw,
            ..Default::default()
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

        let now = Instant::now();
        let mut resolved_doc: Option<(IUIAutomationElement, String, String, AgPaneRect, bool)> = None;
        let mut prev_tree_walk_at: Option<Instant> = None;
        let mut doc_scan_at = now;

        // Fast-path: revalidate cached Document element (2 COM calls instead of full Chromium FindAll)
        if !force_doc_scan {
            if let Some(ref cd) = cached_doc {
                if cd.hwnd_raw == hwnd_raw && cd.last_doc_scan.elapsed() < DOC_RESCAN_INTERVAL {
                    let url = elem_value_str(&cd.doc_el);
                    if is_ag_local_url(&url) {
                        if let Some(rc) = elem_rect(&cd.doc_el) {
                            if rc.width() >= 260 && rc.height() >= 180 {
                                let (mc, sc) = parse_ag_doc_url(&url);
                                let cid_changed = mc != cd.main_cid || sc != cd.side_cid;
                                resolved_doc = Some((cd.doc_el.clone(), mc, sc, rc, cid_changed));
                                prev_tree_walk_at = Some(cd.last_tree_walk);
                                doc_scan_at = cd.last_doc_scan;
                            }
                        }
                    }
                }
            }
        }

        let skip_empty_doc_scan = !force_doc_scan
            && resolved_doc.is_none()
            && prev_probe.hwnd_raw == hwnd_raw
            && prev_probe.main_cid.is_empty()
            && cached_doc
                .as_ref()
                .map(|cd| cd.hwnd_raw == hwnd_raw && cd.last_doc_scan.elapsed() < Duration::from_secs(12))
                .unwrap_or(false);
        if skip_empty_doc_scan {
            return prev_probe.clone();
        }

        let (scan_root, doc_main_cid, doc_side_cid, doc_box, cid_changed) = match resolved_doc {
            Some(v) => v,
            None => {
                let Ok(root) = (unsafe { automation.ElementFromHandle(hwnd) }) else {
                    *cached_doc = None;
                    return out;
                };
                match find_active_ag_document(automation, &walker, &root, doc_cache) {
                    Some((doc, mc, sc, rc)) => {
                        let changed = cached_doc
                            .as_ref()
                            .map(|cd| cd.hwnd_raw != hwnd_raw || cd.main_cid != mc || cd.side_cid != sc)
                            .unwrap_or(true);
                        (doc, mc, sc, rc, changed)
                    }
                    None => {
                        *cached_doc = None;
                        (root, String::new(), String::new(), win_box, true)
                    }
                }
            }
        };

        out.main_cid = doc_main_cid.clone();
        out.side_cid = doc_side_cid.clone();

        let tree_walk_ttl = if ag_foreground {
            TREE_WALK_FG_INTERVAL
        } else {
            TREE_WALK_BG_INTERVAL
        };
        let skip_tree_walk = !force_tree_walk
            && !cid_changed
            && prev_probe.hwnd_raw == hwnd_raw
            && prev_probe.main_pane.is_some()
            && prev_tree_walk_at
                .map(|t| t.elapsed() < tree_walk_ttl)
                .unwrap_or(false);

        if skip_tree_walk {
            out.side_title = prev_probe.side_title.clone();
            out.has_side_pane = prev_probe.has_side_pane;
            out.main_pane = prev_probe.main_pane;
            out.side_pane = prev_probe.side_pane;
            out.main_input = prev_probe.main_input;
            out.side_input = prev_probe.side_input;
            out.focused_zone = prev_probe.focused_zone;
            if let Some(ref mut cd) = cached_doc {
                cd.doc_box = doc_box;
            }
            if ag_foreground {
                if let Ok(focused) = unsafe { automation.GetFocusedElement() } {
                    if let Some(fr) = elem_rect(&focused) {
                        let (fx, fy) = fr.center();
                        out.focused_zone = classify_cursor_zone(&out, fx, fy);
                    }
                }
            }
            return out;
        }

        let mut sidebar_right: Option<i32> = None;
        let mut side_grp_rect: Option<AgPaneRect> = None;
        let mut candidate_groups: Vec<AgPaneRect> = Vec::new();
        let mut side_title = String::new();
        let mut inputs: Vec<(AgPaneRect, bool)> = Vec::new();
        let mut conv_titles: Vec<(AgPaneRect, String)> = Vec::new();

        let start_node = if let Some(req) = walk_cache {
            unsafe { scan_root.BuildUpdatedCache(req).unwrap_or_else(|_| scan_root.clone()) }
        } else {
            scan_root.clone()
        };

        // Selective tree walk using BuildCache so each child fetch + property read is 1 IPC call.
        let mut stack: Vec<(IUIAutomationElement, bool, usize)> = vec![(start_node, false, 0)];
        let mut visited = 0usize;
        while let Some((node, in_side, depth)) = stack.pop() {
            visited += 1;
            if visited > 1500 || depth > 36 {
                break;
            }
            let (ctype, name, auto_id) = if walk_cache.is_some() {
                (
                    cached_elem_ctrl_type(&node),
                    cached_elem_name(&node),
                    cached_elem_auto_id(&node),
                )
            } else {
                (elem_ctrl_type(&node), elem_name(&node), elem_auto_id(&node))
            };

            if is_log_marker_name(&name) {
                continue;
            }

            let read_rect = |el: &IUIAutomationElement| -> Option<AgPaneRect> {
                if walk_cache.is_some() {
                    cached_elem_rect(el)
                } else {
                    elem_rect(el)
                }
            };

            let is_container =
                ctype == UIA_GroupControlTypeId.0 || ctype == UIA_PaneControlTypeId.0;

            if is_container && is_sidebar_group_name(&name) {
                if let Some(rc) = read_rect(&node) {
                    if rc.left <= doc_box.left + (48.0 * scale).round() as i32
                        && rc.width() < doc_box.width() / 2
                    {
                        sidebar_right = Some(rc.right);
                    }
                }
                continue;
            }

            if is_container && is_chrome_skip_group_name(&name) {
                continue;
            }

            let mut next_in_side = in_side;
            if is_container {
                if let Some(rc) = read_rect(&node) {
                    if is_side_question_group_name(&name)
                        && rc.left > doc_box.left + (120.0 * scale).round() as i32
                        && rc.width() >= 180
                        && rc.height() >= 160
                    {
                        side_grp_rect = Some(rc);
                        next_in_side = true;
                    } else if depth >= 3
                        && rc.height() >= doc_box.height() / 2
                        && rc.width() >= 200
                        && rc.width() < doc_box.width() - 40
                    {
                        candidate_groups.push(rc);
                    }
                }
            }

            if ctype == UIA_ButtonControlTypeId.0 {
                if let Some(t) = extract_side_edit_title(&name) {
                    side_title = t;
                }
            }

            if ctype == UIA_TextControlTypeId.0 {
                if let Some(t) = extract_owned_conv_title(&name) {
                    if let Some(rc) = read_rect(&node) {
                        conv_titles.push((rc, t));
                    }
                }
            }

            let is_msg_input = (ctype == UIA_ComboBoxControlTypeId.0
                || ctype == UIA_EditControlTypeId.0)
                && is_message_input_name(&name, &auto_id);
            if is_msg_input {
                if let Some(rc) = read_rect(&node) {
                    inputs.push((rc, next_in_side));
                }
                continue;
            }

            // Collect children in reverse order so left-to-right DFS order is preserved
            let mut children: Vec<IUIAutomationElement> = Vec::new();
            let mut log_container = false;
            let first_res = unsafe {
                match walk_cache {
                    Some(req) => walker.GetFirstChildElementBuildCache(&node, req),
                    None => walker.GetFirstChildElement(&node),
                }
            };
            if let Ok(mut ch) = first_res {
                let mut child_idx = 0usize;
                loop {
                    child_idx += 1;
                    // Lookahead uses cached name from BuildCache (zero extra IPC call)
                    if child_idx <= 8 && walk_cache.is_some() {
                        let ch_name = cached_elem_name(&ch);
                        if is_log_marker_name(&ch_name) {
                            log_container = true;
                            break;
                        }
                    } else if child_idx <= 8 {
                        let ch_name = elem_name(&ch);
                        if is_log_marker_name(&ch_name) {
                            log_container = true;
                            break;
                        }
                    }
                    children.push(ch.clone());
                    if children.len() >= 64 {
                        break;
                    }
                    let next_res = unsafe {
                        match walk_cache {
                            Some(req) => walker.GetNextSiblingElementBuildCache(&ch, req),
                            None => walker.GetNextSiblingElement(&ch),
                        }
                    };
                    match next_res {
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

        resolve_pane_layout(
            doc_box,
            scale,
            sidebar_right,
            side_grp_rect,
            &candidate_groups,
            &inputs,
            &conv_titles,
            &side_title,
            !doc_side_cid.is_empty(),
            &mut out,
        );

        // Focused element check (non-intrusive COM lookup)
        if ag_foreground {
            if let Ok(focused) = unsafe { automation.GetFocusedElement() } {
                if let Some(fr) = elem_rect(&focused) {
                    let (fx, fy) = fr.center();
                    out.focused_zone = classify_cursor_zone(&out, fx, fy);
                }
            }
        }

        if !doc_main_cid.is_empty() || !doc_side_cid.is_empty() || doc_box != win_box {
            *cached_doc = Some(CachedDocState {
                hwnd_raw,
                doc_el: scan_root,
                main_cid: doc_main_cid,
                side_cid: doc_side_cid,
                doc_box,
                last_doc_scan: doc_scan_at,
                last_tree_walk: now,
            });
        } else {
            *cached_doc = None;
        }

        out
    }

    #[derive(Clone)]
    struct TargetSpec {
        hwnd_raw: isize,
        rect: RECT,
        dpi: f32,
        active: bool,
        ag_foreground: bool,
    }

    /// Zero-UIA mode is enabled by default to avoid triggering Chromium's global AXTree
    /// inside Antigravity's Electron renderer. Set `QUOTA_MATRIX_ENABLE_UIA=1` to opt back in.
    pub fn is_uia_probe_env_enabled() -> bool {
        std::env::var("QUOTA_MATRIX_ENABLE_UIA")
            .ok()
            .map(|v| {
                let s = v.trim().to_ascii_lowercase();
                matches!(s.as_str(), "1" | "true" | "yes" | "on")
            })
            .unwrap_or(false)
    }

    pub struct UiaMonitor {
        enabled: bool,
        shared: Option<Arc<UiaShared>>,
    }

    struct UiaShared {
        target: Mutex<TargetSpec>,
        latest: Mutex<AgUiProbe>,
        revision: AtomicU64,
        nudge: AtomicBool,
        nudge_doc: AtomicBool,
        stop: AtomicBool,
        cv: Condvar,
    }

    impl UiaMonitor {
        /// No-op monitor: spawns no thread, never initializes COM UIA, never touches Antigravity's AXTree.
        pub fn disabled() -> Self {
            Self {
                enabled: false,
                shared: None,
            }
        }

        pub fn start_or_disabled(hud_hwnd_raw: isize) -> Self {
            if is_uia_probe_env_enabled() {
                Self::start(hud_hwnd_raw)
            } else {
                Self::disabled()
            }
        }

        pub fn is_enabled(&self) -> bool {
            self.enabled
        }

        pub fn start(hud_hwnd_raw: isize) -> Self {
            let shared = Arc::new(UiaShared {
                target: Mutex::new(TargetSpec {
                    hwnd_raw: 0,
                    rect: RECT::default(),
                    dpi: 96.0,
                    active: false,
                    ag_foreground: false,
                }),
                latest: Mutex::new(AgUiProbe::default()),
                revision: AtomicU64::new(0),
                nudge: AtomicBool::new(false),
                nudge_doc: AtomicBool::new(false),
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
                    let doc_cache = automation.as_ref().and_then(build_doc_cache_req);
                    let walk_cache = automation.as_ref().and_then(build_walk_cache_req);
                    let mut cached_doc: Option<CachedDocState> = None;
                    let mut last_probe = AgUiProbe::default();
                    let mut last_hwnd_raw: isize = 0;
                    let mut last_probe_at: Option<Instant> = None;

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
                                active: false,
                                ag_foreground: false,
                            });

                        let wait_ms = compute_uia_wait_ms(
                            spec.active,
                            spec.hwnd_raw,
                            spec.ag_foreground,
                        );

                        if wait_ms.is_none() {
                            worker_shared.nudge.store(false, Ordering::Release);
                            worker_shared.nudge_doc.store(false, Ordering::Release);
                            cached_doc = None;
                            last_hwnd_raw = 0;
                            if let Ok(guard) = worker_shared.target.lock() {
                                drop(worker_shared.cv.wait_while(guard, |t| {
                                    !worker_shared.stop.load(Ordering::Relaxed)
                                        && (!t.active || t.hwnd_raw == 0)
                                }));
                            } else {
                                thread::sleep(Duration::from_millis(250));
                            }
                            continue;
                        }

                        let hwnd_changed = spec.hwnd_raw != last_hwnd_raw;
                        let need_doc = worker_shared.nudge_doc.swap(false, Ordering::AcqRel)
                            || hwnd_changed;
                        let had_nudge = worker_shared.nudge.swap(false, Ordering::AcqRel);

                        // Coalesce bursty nudges (e.g. during window resize drags) to 150ms
                        if !hwnd_changed && (had_nudge || need_doc) {
                            if let Some(prev_at) = last_probe_at {
                                let elapsed = prev_at.elapsed();
                                if elapsed < NUDGE_DEBOUNCE {
                                    thread::sleep(NUDGE_DEBOUNCE - elapsed);
                                    if worker_shared.stop.load(Ordering::Relaxed) {
                                        break;
                                    }
                                }
                            }
                        }

                        if let Some(ref uia) = automation {
                            let hwnd = HWND(spec.hwnd_raw as *mut std::ffi::c_void);
                            let probe = probe_antigravity_ui_cached(
                                uia,
                                hwnd,
                                spec.rect,
                                spec.dpi,
                                spec.ag_foreground,
                                need_doc,
                                had_nudge || need_doc,
                                doc_cache.as_ref(),
                                walk_cache.as_ref(),
                                &mut cached_doc,
                                &last_probe,
                            );
                            last_hwnd_raw = spec.hwnd_raw;
                            last_probe_at = Some(Instant::now());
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

                        let ms = wait_ms.unwrap_or(1000);
                        if let Ok(guard) = worker_shared.target.lock() {
                            let _ = worker_shared.cv.wait_timeout_while(
                                guard,
                                Duration::from_millis(ms),
                                |t| {
                                    !worker_shared.stop.load(Ordering::Relaxed)
                                        && !worker_shared.nudge.load(Ordering::Acquire)
                                        && !worker_shared.nudge_doc.load(Ordering::Acquire)
                                        && t.active
                                        && t.hwnd_raw == spec.hwnd_raw
                                },
                            );
                        } else {
                            thread::sleep(Duration::from_millis(ms));
                        }
                    }
                    drop(cached_doc);
                    drop(doc_cache);
                    drop(walk_cache);
                    drop(automation);
                    if co_ok {
                        CoUninitialize();
                    }
                })
                .ok();
            Self {
                enabled: true,
                shared: Some(shared),
            }
        }

        pub fn set_target_state(
            &self,
            hwnd: HWND,
            rect: RECT,
            dpi: f32,
            active: bool,
            ag_foreground: bool,
        ) {
            let Some(ref shared) = self.shared else {
                return;
            };
            let raw = hwnd.0 as isize;
            let mut should_nudge = false;
            let mut should_nudge_doc = false;
            let mut wake_only = false;
            if let Ok(mut g) = shared.target.lock() {
                let hwnd_chg = g.hwnd_raw != raw;
                let woke_active = !g.active && active;
                let woke_fg = !g.ag_foreground && ag_foreground;
                let geom_chg = g.rect.left != rect.left
                    || g.rect.top != rect.top
                    || g.rect.right != rect.right
                    || g.rect.bottom != rect.bottom
                    || (g.dpi - dpi).abs() > 0.5;
                if hwnd_chg || woke_active || woke_fg || geom_chg || g.active != active || g.ag_foreground != ag_foreground {
                    g.hwnd_raw = raw;
                    g.rect = rect;
                    g.dpi = dpi;
                    g.active = active;
                    g.ag_foreground = ag_foreground;
                    if active {
                        if hwnd_chg || woke_active {
                            should_nudge_doc = true;
                            should_nudge = true;
                        } else if geom_chg || woke_fg {
                            should_nudge = true;
                        }
                    } else {
                        wake_only = true;
                    }
                }
            }
            if should_nudge_doc {
                shared.nudge_doc.store(true, Ordering::Release);
            }
            if should_nudge {
                self.nudge();
            } else if wake_only {
                shared.cv.notify_all();
            }
        }

        pub fn clear_target(&self) {
            let Some(ref shared) = self.shared else {
                return;
            };
            let mut changed = false;
            if let Ok(mut g) = shared.target.lock() {
                if g.hwnd_raw != 0 || g.active {
                    g.hwnd_raw = 0;
                    g.active = false;
                    g.ag_foreground = false;
                    changed = true;
                }
            }
            if changed {
                shared.cv.notify_all();
            }
        }

        pub fn nudge_doc(&self) {
            let Some(ref shared) = self.shared else {
                return;
            };
            shared.nudge_doc.store(true, Ordering::Release);
            shared.nudge.store(true, Ordering::Release);
            shared.cv.notify_all();
        }

        pub fn nudge(&self) {
            let Some(ref shared) = self.shared else {
                return;
            };
            shared.nudge.store(true, Ordering::Release);
            shared.cv.notify_all();
        }

        pub fn revision(&self) -> u64 {
            self.shared
                .as_ref()
                .map(|s| s.revision.load(Ordering::Acquire))
                .unwrap_or(0)
        }

        pub fn latest(&self) -> AgUiProbe {
            self.shared
                .as_ref()
                .and_then(|s| s.latest.lock().ok().map(|g| g.clone()))
                .unwrap_or_default()
        }

        pub fn stop(&self) {
            let Some(ref shared) = self.shared else {
                return;
            };
            shared.stop.store(true, Ordering::Release);
            shared.cv.notify_all();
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

    #[test]
    fn test_compute_uia_wait_ms_modes() {
        assert_eq!(compute_uia_wait_ms(false, 123, true), None);
        assert_eq!(compute_uia_wait_ms(true, 0, true), None);
        assert_eq!(compute_uia_wait_ms(true, 123, true), Some(1000));
        assert_eq!(compute_uia_wait_ms(true, 123, false), Some(5000));
    }

    #[test]
    fn test_chinese_uia_labels_match_live_antigravity() {
        assert!(is_sidebar_group_name("边栏"));
        assert!(is_sidebar_group_name("侧边栏"));
        assert!(is_sidebar_group_name("Sidebar"));
        assert!(is_chrome_skip_group_name("对话轮次"));
        assert!(is_chrome_skip_group_name("面包屑导航"));
        assert!(is_message_input_name("消息输入框", ""));
        assert!(is_message_input_name("Message input", ""));
        assert!(is_message_input_name("", "antigravity.agentSidePanelInputBox"));
        assert!(is_log_marker_name("加载较早的消息，已显示 82 条，共 494 条"));
        assert!(is_log_marker_name("对话日志"));
        assert!(is_log_marker_name("侧边问答对话日志"));
        assert!(is_side_question_group_name("Side Question"));
        assert!(is_side_question_group_name("侧边对话"));
        assert!(!is_side_question_group_name("边栏"));
        assert_eq!(
            extract_owned_conv_title("所属对话：Rust Clip Codex CLI Switching Design"),
            Some("Rust Clip Codex CLI Switching Design".to_string())
        );
    }

    #[test]
    fn test_resolve_pane_layout_infers_split_from_two_inputs_without_named_side_group() {
        let doc = AgPaneRect {
            left: 77,
            top: 139,
            right: 1370,
            bottom: 930,
        };
        let left_in = AgPaneRect {
            left: 400,
            top: 819,
            right: 830,
            bottom: 864,
        };
        let right_in = AgPaneRect {
            left: 910,
            top: 819,
            right: 1330,
            bottom: 864,
        };
        let right_container = AgPaneRect {
            left: 870,
            top: 189,
            right: 1362,
            bottom: 922,
        };
        let mut out = AgUiProbe::default();
        resolve_pane_layout(
            doc,
            1.0,
            Some(358),
            None,
            &[right_container],
            &[(left_in, false), (right_in, false)],
            &[
                (
                    AgPaneRect {
                        left: 400,
                        top: 865,
                        right: 680,
                        bottom: 883,
                    },
                    "主对话标题".to_string(),
                ),
                (
                    AgPaneRect {
                        left: 910,
                        top: 865,
                        right: 1220,
                        bottom: 883,
                    },
                    "侧边分析标题".to_string(),
                ),
            ],
            "",
            false,
            &mut out,
        );

        assert!(out.has_side_pane);
        assert_eq!(out.side_pane.unwrap().left, 870);
        assert_eq!(out.main_pane.unwrap().left, 358);
        assert_eq!(out.main_pane.unwrap().right, 870);
        assert!(out.main_input.is_some());
        assert!(out.side_input.is_some());
        assert_eq!(out.side_title, "侧边分析标题");
        assert_eq!(classify_cursor_zone(&out, 1100, 500), PaneZone::Side);
        assert_eq!(classify_cursor_zone(&out, 1100, 840), PaneZone::Side);
        assert_eq!(classify_cursor_zone(&out, 600, 500), PaneZone::Main);
        assert_eq!(classify_cursor_zone(&out, 200, 500), PaneZone::None);
    }

    #[test]
    fn test_resolve_pane_layout_single_full_width_input_stays_main_only() {
        let doc = AgPaneRect {
            left: 77,
            top: 139,
            right: 1370,
            bottom: 930,
        };
        let full_in = AgPaneRect {
            left: 444,
            top: 819,
            right: 1276,
            bottom: 864,
        };
        let mut out = AgUiProbe::default();
        resolve_pane_layout(
            doc,
            1.0,
            Some(358),
            None,
            &[],
            &[(full_in, false)],
            &[],
            "",
            true,
            &mut out,
        );
        assert!(!out.has_side_pane);
        assert!(out.side_pane.is_none());
        assert_eq!(out.main_pane.unwrap().left, 358);
        assert_eq!(out.main_pane.unwrap().right, 1370);
        assert_eq!(classify_cursor_zone(&out, 1100, 500), PaneZone::Main);
    }

    #[test]
    fn test_app_storage_layout_and_exact_split_geometry() {
        let sample = r#"{
            "sidebarWidth": "256",
            "auxPaneWidth": "66.59267480577137",
            "zoomLevel": "0.5",
            "aux-pane-session": "{\"conversationPanes\":{\"main-open\":{\"isPaneOpen\":true,\"tabs\":[]},\"main-closed\":{\"isPaneOpen\":false,\"tabs\":[]},\"main-bgtask\":{\"isPaneOpen\":true,\"tabs\":[]}}}",
            "aux-pane-v2-session": "{\"version\":1,\"conversationPanes\":{\"main-open\":{\"tabs\":[{\"id\":\"side_question__58743671-8938-48b1-a867-6aa07cefd35b\",\"content\":{\"type\":\"sideQuestionView\",\"sideQuestionView\":{\"cascadeId\":\"58743671-8938-48b1-a867-6aa07cefd35b\",\"parentCascadeId\":\"main-open\"}}}],\"activeTabId\":\"side_question__58743671-8938-48b1-a867-6aa07cefd35b\"},\"main-closed\":{\"tabs\":[],\"activeTabId\":\"side_question__aaaaaaaa-1111-2222-3333-444444444444\"},\"main-bgtask\":{\"tabs\":[],\"activeTabId\":\"bgtask__main-bgtask/task-1\"}}}"
        }"#;
        let layout = parse_app_storage_layout(sample).unwrap();
        let client = AgPaneRect {
            left: 307,
            top: 143,
            right: 1575,
            bottom: 934,
        };
        let p_open = build_probe_from_app_storage(
            &layout,
            133230,
            client,
            96.0,
            "main-open",
            "Project Code Review And Fix Plan",
        );
        assert!(p_open.has_side_pane);
        assert_eq!(p_open.side_cid, "58743671-8938-48b1-a867-6aa07cefd35b");
        let mp = p_open.main_pane.unwrap();
        let sp = p_open.side_pane.unwrap();
        // 256 * 1.2^0.5 = 280.4 -> 307 + 280 = 587
        assert!((mp.left - 587).abs() <= 2, "mp.left={}", mp.left);
        // 1575 - (1575 - 587) * 0.6659267 = 917 (observed screenshot splitter: 307 + 611 = 918)
        assert!((sp.left - 918).abs() <= 2, "sp.left={}", sp.left);
        assert_eq!(classify_cursor_zone(&p_open, 307 + 120, 400), PaneZone::None);
        assert_eq!(classify_cursor_zone(&p_open, 307 + 450, 400), PaneZone::Main);
        assert_eq!(classify_cursor_zone(&p_open, 307 + 850, 400), PaneZone::Side);
        assert_eq!(classify_cursor_zone(&p_open, 307 + 450, 740), PaneZone::Main);
        assert_eq!(classify_cursor_zone(&p_open, 307 + 850, 740), PaneZone::Side);

        let p_closed =
            build_probe_from_app_storage(&layout, 133230, client, 96.0, "main-closed", "");
        assert!(!p_closed.has_side_pane);
        assert!(p_closed.side_cid.is_empty());

        let p_bgtask =
            build_probe_from_app_storage(&layout, 133230, client, 96.0, "main-bgtask", "");
        assert!(!p_bgtask.has_side_pane);

        let p_empty = build_probe_from_app_storage(&layout, 133230, client, 96.0, "", "");
        assert!(!p_empty.has_side_pane);
    }
}
