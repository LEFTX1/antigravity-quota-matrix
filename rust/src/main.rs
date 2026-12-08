mod analytics;
mod build_ui;
mod cache_diag;
mod constants;
mod core;
mod ls_client;
mod mcp_stdio;
mod proxy;
mod reset_audit;
mod storage;
mod timeline;
mod token_log;
mod updater;

use crate::build_ui::run_build_ui;
use crate::core::{process_hook_event, run_hook, run_oneshot_cli, tick};
use crate::mcp_stdio::run_mcp_server;
use crate::storage::plugin_root;
use serde_json::{json, Value};
use std::env;
use std::process;
use std::thread;
use std::time::Duration;

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut i = 0usize;
    let mut is_mcp = false;
    let mut is_hook = false;
    let mut is_build_ui = false;
    let mut is_check_ui = false;
    let mut bg_event: Option<String> = None;
    let mut delayed_refresh: Option<f64> = None;

    while i < args.len() {
        match args[i].as_str() {
            "--mcp" => is_mcp = true,
            "--hook" => is_hook = true,
            "--build-ui" => is_build_ui = true,
            "--check-ui" => is_check_ui = true,
            "--bg-event" => {
                if i + 1 < args.len() {
                    bg_event = Some(args[i + 1].clone());
                    i += 1;
                }
            }
            "--delayed-refresh" => {
                if i + 1 < args.len() {
                    delayed_refresh = args[i + 1].parse::<f64>().ok();
                    i += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }

    if is_build_ui || is_check_ui {
        if let Err(e) = run_build_ui(&plugin_root(), is_check_ui) {
            eprintln!("{e}");
            process::exit(1);
        }
        return;
    }

    if is_mcp {
        run_mcp_server();
        return;
    }

    if is_hook {
        run_hook();
        return;
    }

    if let Some(raw_ev) = bg_event {
        let ev: Value = serde_json::from_str(&raw_ev).unwrap_or_else(|_| json!({}));
        let _ = process_hook_event(&ev);
        return;
    }

    if let Some(delay) = delayed_refresh {
        if delay > 0.0 {
            thread::sleep(Duration::from_secs_f64(delay.min(60.0)));
        }
        let _ = tick(true, None);
        return;
    }

    run_oneshot_cli();
}
