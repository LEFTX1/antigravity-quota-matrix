#![recursion_limit = "256"]
mod agy_client;
mod analytics;
mod build_ui;
mod cache_diag;
mod constants;
mod core;
mod hud_ctl;
mod hud_data;
#[cfg(windows)]
mod hud_win;
mod mcp_stdio;
mod proxy;
mod reset_audit;
mod statusline;
mod storage;
mod timeline;
mod token_log;
mod uia_probe;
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
    let mut is_hud = false;
    let mut is_statusline = false;
    let mut statusline_no_color = false;
    let mut hud_dump_dir: Option<String> = None;
    let mut is_build_ui = false;
    let mut is_check_ui = false;
    let mut bg_event: Option<String> = None;
    let mut delayed_refresh: Option<f64> = None;

    while i < args.len() {
        match args[i].as_str() {
            "--mcp" => is_mcp = true,
            "--hook" => is_hook = true,
            "--hud" => is_hud = true,
            "--statusline" => is_statusline = true,
            "--statusline-no-color" => {
                is_statusline = true;
                statusline_no_color = true;
            }
            "--hud-dump-png" => {
                if i + 1 < args.len() {
                    hud_dump_dir = Some(args[i + 1].clone());
                    i += 1;
                }
            }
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

    if is_statusline {
        statusline::run_statusline(statusline_no_color);
        return;
    }

    if is_build_ui || is_check_ui {
        if let Err(e) = run_build_ui(&plugin_root(), is_check_ui) {
            eprintln!("{e}");
            process::exit(1);
        }
        return;
    }

    if let Some(dir) = hud_dump_dir {
        #[cfg(windows)]
        {
            match hud_win::dump_hud_preview_pngs(std::path::Path::new(&dir)) {
                Ok(files) => {
                    for f in files {
                        println!("HUD_PNG: {f}");
                    }
                }
                Err(e) => {
                    eprintln!("{e}");
                    process::exit(1);
                }
            }
            return;
        }
        #[cfg(not(windows))]
        {
            let _ = dir;
            eprintln!("HUD PNG dump is only supported on Windows");
            process::exit(1);
        }
    }

    if is_hud {
        #[cfg(windows)]
        {
            if let Err(e) = hud_win::run_floating_hud() {
                eprintln!("{e}");
                process::exit(1);
            }
            return;
        }
        #[cfg(not(windows))]
        {
            eprintln!("Floating HUD is only supported on Windows");
            process::exit(1);
        }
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
