use regex::Regex;
use serde_json::{json, Value};
use std::sync::OnceLock;

pub const DATA_DIR_ENV: &str = "QUOTA_MATRIX_DATA_DIR";
pub const TRANSCRIPT_ROOTS_ENV: &str = "QUOTA_MATRIX_TRANSCRIPT_ROOTS";

pub const POLL_FAIL_THRESHOLD: usize = 4;
pub const RECOMMEND_FLOOR: f64 = 0.20;
pub const WEEKLY_LIMIT_FRACTION: f64 = 0.05;
pub const EXHAUSTED_THRESHOLD: f64 = 0.01;
pub const RESIDUAL_THRESHOLD: f64 = 0.05;

pub const BURN_SHORT_HORIZON_SEC: f64 = 300.0;
pub const BURN_HORIZON_SEC: f64 = 1800.0;
pub const BURN_MIN_SPAN_SEC: f64 = 180.0;
pub const BURN_MAX_RATE: f64 = 4.0;
pub const BURN_IDLE_DECAY_GRACE_SEC: f64 = 120.0;

pub const SPAN_MERGE_GAP_SEC: i64 = 360;
pub const SPAN_HEARTBEAT_SEC: i64 = 25;
pub const ACTIVE_HEARTBEAT_SEC: f64 = 1800.0;
pub const MAX_SPANS: usize = 4000;
pub const MAX_CONV_ACCOUNTS: usize = 5000;
pub const CONV_ACCOUNTS_TTL_SEC: i64 = 90 * 86_400;

pub const STATE_VERSION: i64 = 7;
pub const TOKEN_CACHE_VERSION: i64 = 2;
pub const DEFAULT_STOP_COOLDOWN_SEC: i64 = 180;
pub const MIN_STOP_COOLDOWN_SEC: i64 = 60;
pub const MAX_STOP_COOLDOWN_SEC: i64 = 1800;
pub const PANEL_OPEN_COOLDOWN_SEC: f64 = 60.0;
pub const LOW_QUOTA_THRESHOLD: f64 = 0.25;
pub const LOW_WEEKLY_THRESHOLD: f64 = 0.15;
pub const LOW_QUOTA_STOP_COOLDOWN_SEC: f64 = 60.0;
pub const LOGIN_SENTINEL_CACHE_SEC: f64 = 8.0;
pub const ACTIVE_TRANSCRIPT_WINDOW_SEC: f64 = 90.0;
pub const ACTIVE_CONV_STALE_SEC: f64 = 600.0;
pub const RESET_CROSSING_GRACE_SEC: f64 = 15.0;
pub const RESET_CROSSING_WINDOW_SEC: f64 = 600.0;
pub const RESET_CROSSING_RETRY_COOLDOWN_SEC: f64 = 120.0;
pub const WORKER_HEARTBEAT_SEC: u64 = 15;
pub const HUD_FALLBACK_STAGGER_SEC: f64 = 5.0;

pub const PROMO_PRICING_CUTOFF_DATE: &str = "2026-12-01";

pub fn level_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)\s*\((?:xhigh|extra[\s_-]*high|high|medium|low|xlow|minimal|max|fast|thinking)\)\s*$",
        )
        .unwrap()
    })
}

pub fn avatar_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^data:image/(?:png|jpeg|jpg|webp|gif);base64,[A-Za-z0-9+/=]+$").unwrap()
    })
}

pub fn gemini_label_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^(?:gemini|orchestrator)\b").unwrap())
}

pub fn is_gemini_label(label: &str) -> bool {
    gemini_label_re().is_match(label.trim())
}

pub fn normalize_label(label: &str) -> String {
    level_re().replace(label.trim(), "").trim().to_string()
}

pub fn timeline_range_spec(range_key: &str) -> (&'static str, i64, i64) {
    match range_key {
        "1h" => ("1h", 3600, 60),
        "6h" => ("6h", 21600, 300),
        "7d" => ("7d", 604800, 3600),
        "14d" => ("14d", 1_209_600, 21600),
        "30d" => ("30d", 2_592_000, 43200),
        _ => ("24h", 86400, 600),
    }
}

pub const DEFAULT_PRICING_PER_M: (f64, f64, f64) = (1.50, 0.20, 8.00);

pub fn model_pricing_per_m(canon_id: &str, pricing_mode: &str) -> (f64, f64, f64) {
    if pricing_mode == "standard" {
        match canon_id {
            "gemini-4-carbon" | "gemini-carbon" | "orchestrator-carbon" => {
                return (4.00, 0.20, 20.00)
            }
            "gemini-4-argon" | "gemini-argon" | "orchestrator-argon" => return (0.80, 0.08, 4.00),
            "orchestrator-neon" => return (4.00, 0.20, 20.00),
            _ => {}
        }
    }
    match canon_id {
        "claude-opus-5-5" | "claude-opus-4-5" | "claude-4-opus" => (15.00, 1.50, 75.00),
        "claude-opus-4-6" => (5.00, 0.50, 25.00),
        "claude-sonnet-5-5" | "claude-sonnet-4-6" | "claude-sonnet-4-5" | "claude-4-sonnet" => {
            (3.00, 0.30, 15.00)
        }
        "gemini-4-hydrogen" | "gemini-hydrogen" | "orchestrator-hydrogen" | "gemini-2.5-pro" => {
            (1.25, 0.31, 10.00)
        }
        "gemini-4-helium" | "gemini-helium" | "orchestrator-helium" | "gemini-3.8-pro" => {
            (3.00, 0.30, 15.00)
        }
        "gemini-4-neon" | "gemini-neon" | "gemini-3.5-pro" | "gemini-3-pro" => (2.00, 0.20, 12.00),
        "orchestrator-neon" => (2.00, 0.20, 10.00),
        "gemini-4-carbon" | "gemini-carbon" | "orchestrator-carbon" => (2.00, 0.20, 12.00),
        "gemini-3-flash" | "gemini-4-flash" => (0.50, 0.05, 3.00),
        "gemini-4-argon"
        | "gemini-argon"
        | "orchestrator-argon"
        | "gemini-3.8-flash"
        | "gemini-flash-worker-agy"
        | "gemini-2.5-flash" => (0.30, 0.075, 2.50),
        _ => DEFAULT_PRICING_PER_M,
    }
}

pub fn default_config() -> Value {
    json!({
        "poll_interval": DEFAULT_STOP_COOLDOWN_SEC,
        "theme_mode": "auto",
        "hud_resolved_theme": "auto",
        "sort_mode": "smart",
        "view_mode": "all",
        "privacy_mode": false,
        "timeline_open": false,
        "timeline_scope": "all",
        "timeline_metric": "tokens",
        "timeline_token_unit": "total",
        "timeline_range": "24h",
        "timeline_granularity": "auto",
        "timeline_subtab": "curves",
        "timeline_show_theo": true,
        "timeline_left_mode": "theo",
        "timeline_right_mode": "theo",
        "timeline_relay_style": "stack",
        "timeline_theo_style": "seg",
        "timeline_gap_zoom": true,
        "cal_horizon": "7d",
        "cal_event_filter": "all",
        "pricing_mode": "auto",
        "cache_ttl_sec": 3600,
        "usable_floor": 0.01,
        "dispatch_prefer_expiring_weekly": true,
        "hud_enabled": false,
        "hud_minimized": false,
        "hud_offset_right": 248,
        "hud_offset_top": 5,
        "hud_ctx_scale": "500k",
        "hud_side_follow": true,
        "hud_compact_idle": true,
        "hud_avoid_plugin_page": true,
        "hud_pill_items": ["q5", "q1", "ctx", "tps", "io"],
        "auto_update_agy_cli": true,
        "auto_reset_check": true,
        "notify_enabled": false,
        "notify_low_5h": 0.15,
        "notify_low_1w": 0.10,
        "notify_on_recover": true,
        "notify_quiet_start": 23,
        "notify_quiet_end": 8,
        "low_quota_guard": false,
        "lang": "auto",
        "account_groups": {},
        "pinned_order": [],
        "proxy_url": ""
    })
}

pub fn valid_choice(val: &str, allowed: &[&str], default: &str) -> String {
    if allowed.contains(&val) {
        val.to_string()
    } else {
        default.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_gemini_and_normalize_label() {
        assert!(is_gemini_label("Gemini 3.0 Flash"));
        assert!(is_gemini_label("Gemini Helium"));
        assert!(is_gemini_label("Gemini 4 Helium"));
        assert!(is_gemini_label("orchestrator-fast"));
        assert!(is_gemini_label("orchestrator-helium"));
        assert!(is_gemini_label("Orchestrator (Neon)"));
        assert!(is_gemini_label("Orchestrator (Helium)"));
        assert!(!is_gemini_label("Claude Opus"));
        assert!(!is_gemini_label("Custom Gemini Wrapper"));
        assert_eq!(normalize_label("Gemini 3.0 Pro (High)"), "Gemini 3.0 Pro");
        assert_eq!(normalize_label("Gemini 4 Neon (XHigh)"), "Gemini 4 Neon");
        assert_eq!(normalize_label("Gemini Helium (XHigh)"), "Gemini Helium");
        assert_eq!(normalize_label("Gemini 4 Helium (High)"), "Gemini 4 Helium");
        assert_eq!(normalize_label("Gemini 4 Hydrogen (Extra High)"), "Gemini 4 Hydrogen");
        assert_eq!(normalize_label("Gemini 4 Neon (Minimal)"), "Gemini 4 Neon");
        assert_eq!(normalize_label("Orchestrator (Neon)"), "Orchestrator (Neon)");
        assert_eq!(normalize_label("Orchestrator (Helium)"), "Orchestrator (Helium)");
        assert_eq!(normalize_label("Orchestrator (Helium) (XHigh)"), "Orchestrator (Helium)");
        assert_eq!(normalize_label("Orchestrator (Argon)"), "Orchestrator (Argon)");
        assert_eq!(normalize_label("Gemini 4 Hydrogen"), "Gemini 4 Hydrogen");
    }

    #[test]
    fn test_helium_and_short_model_pricing() {
        assert_eq!(model_pricing_per_m("gemini-4-helium", "auto"), (3.00, 0.30, 15.00));
        assert_eq!(model_pricing_per_m("gemini-helium", "standard"), (3.00, 0.30, 15.00));
        assert_eq!(model_pricing_per_m("orchestrator-helium", "auto"), (3.00, 0.30, 15.00));
        assert_eq!(model_pricing_per_m("gemini-carbon", "standard"), (4.00, 0.20, 20.00));
        assert_eq!(model_pricing_per_m("gemini-argon", "standard"), (0.80, 0.08, 4.00));
        assert_eq!(model_pricing_per_m("gemini-hydrogen", "auto"), (1.25, 0.31, 10.00));
    }
}
