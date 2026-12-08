use crate::ls_client::discover_endpoints;
use crate::proxy::build_external_agent;
use crate::storage::{get_data_dir, now_epoch, plugin_root};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::env;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;
use url::Url;
use zip::ZipArchive;

pub const DEFAULT_REPO_SLUG: &str = "LEFTX1/antigravity-quota-matrix";
pub const MCP_SERVER_NAME: &str = "quota-matrix_tracker";
pub const UPDATE_CACHE_FILENAME: &str = "update_check.json";
const CHECK_TTL_SEC: i64 = 6 * 3600;
const MAX_CHANGELOG_CHARS: usize = 6000;

const MANAGED_FILES: &[&str] = &[
    "plugin.json",
    "mcp_config.json",
    "hooks.json",
    "README.md",
    "LICENSE",
];
const MANAGED_DIRS: &[&str] = &["bin", "docs", "rust", "scripts", "skills", "rules", "ui"];
const STALE_PRUNE_EXTS: &[&str] = &[
    ".py", ".ps1", ".sh", ".bat", ".exe", ".js", ".css", ".html", ".json", ".md", ".svg",
];

fn update_cache_path() -> PathBuf {
    get_data_dir().join(UPDATE_CACHE_FILENAME)
}

pub fn read_local_manifest(root: &Path) -> Value {
    let mp = root.join("plugin.json");
    fs::read_to_string(mp)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or_else(|| json!({}))
}

pub fn repo_slug_from_manifest(manifest: &Value) -> String {
    let repo_val = manifest
        .get("repository")
        .and_then(|r| {
            r.as_str()
                .map(String::from)
                .or_else(|| r.get("url").and_then(|u| u.as_str()).map(String::from))
        })
        .unwrap_or_default();
    if let Ok(u) = Url::parse(repo_val.trim()) {
        if u.host_str().map(|h| h.eq_ignore_ascii_case("github.com")).unwrap_or(false) {
            let mut segs: Vec<&str> = u.path().trim_matches('/').split('/').collect();
            if segs.len() >= 2 {
                let owner = segs[0];
                let repo = segs[1].strip_suffix(".git").unwrap_or(segs[1]);
                let _ = &mut segs;
                if !owner.is_empty() && !repo.is_empty() {
                    return format!("{owner}/{repo}");
                }
            }
        }
    }
    DEFAULT_REPO_SLUG.to_string()
}

pub fn parse_semver(ver: &str) -> (u64, u64, u64, i32) {
    let clean = ver.trim().trim_start_matches(['v', 'V']);
    let (core, pre) = if let Some((c, p)) = clean.split_once('-') {
        (c, Some(p))
    } else {
        (clean, None)
    };
    let nums: Vec<u64> = core
        .split('.')
        .map(|part| {
            let digits: String = part.chars().take_while(|c| c.is_ascii_digit()).collect();
            digits.parse::<u64>().unwrap_or(0)
        })
        .collect();
    (
        nums.first().copied().unwrap_or(0),
        nums.get(1).copied().unwrap_or(0),
        nums.get(2).copied().unwrap_or(0),
        if pre.is_some() { 0 } else { 1 },
    )
}

pub fn is_newer_version(latest: &str, current: &str) -> bool {
    parse_semver(latest) > parse_semver(current)
}

pub fn extract_changelog_section(changelog_md: &str, version: &str) -> String {
    if changelog_md.trim().is_empty() || version.trim().is_empty() {
        return String::new();
    }
    let clean = version.trim().trim_start_matches(['v', 'V']);
    let lines: Vec<&str> = changelog_md.lines().collect();
    let mut start: Option<usize> = None;
    for (idx, line) in lines.iter().enumerate() {
        let t = line.trim();
        if t.starts_with("## ") && (t.contains(&format!("[{clean}]")) || t.contains(clean)) {
            start = Some(idx + 1);
            break;
        }
    }
    let Some(s_idx) = start else {
        return String::new();
    };
    let mut end = lines.len();
    for (idx, line) in lines.iter().enumerate().skip(s_idx) {
        if line.trim().starts_with("## ") {
            end = idx;
            break;
        }
    }
    let mut section = lines[s_idx..end].join("\n").trim().to_string();
    if section.chars().count() > MAX_CHANGELOG_CHARS {
        let mut cut = String::new();
        for l in section.lines() {
            if cut.chars().count() + l.chars().count() + 1 > MAX_CHANGELOG_CHARS {
                break;
            }
            if !cut.is_empty() {
                cut.push('\n');
            }
            cut.push_str(l);
        }
        section = cut;
    }
    section
}

fn default_fetch_text(url: &str, timeout_sec: f64) -> Result<String, String> {
    let agent = build_external_agent(Duration::from_secs_f64(timeout_sec.max(2.0)));
    let resp = agent
        .get(url)
        .set("User-Agent", "antigravity-quota-matrix/3.2.0")
        .call()
        .map_err(|e| format!("GET {url}: {e}"))?;
    resp.into_string().map_err(|e| format!("read {url}: {e}"))
}

fn default_download_file(url: &str, dest: &Path, timeout_sec: f64) -> Result<(), String> {
    let agent = build_external_agent(Duration::from_secs_f64(timeout_sec.max(10.0)));
    let resp = agent
        .get(url)
        .set("User-Agent", "antigravity-quota-matrix/3.2.0")
        .call()
        .map_err(|e| format!("GET {url}: {e}"))?;
    let mut reader = resp.into_reader();
    let mut out = fs::File::create(dest).map_err(|e| format!("create zip: {e}"))?;
    io::copy(&mut reader, &mut out).map_err(|e| format!("write zip: {e}"))?;
    Ok(())
}

fn install_commands(repo_slug: &str) -> Value {
    let repo_url = format!("https://github.com/{repo_slug}");
    let raw_base = format!("https://raw.githubusercontent.com/{repo_slug}/main");
    json!({
        "windows": format!("irm {raw_base}/scripts/install.ps1 | iex"),
        "unix": format!("curl -fsSL {raw_base}/scripts/install.sh | bash"),
        "agy": format!("agy plugin install {repo_url}"),
    })
}

pub fn trigger_mcp_server_refresh(server_name: &str) -> bool {
    let eps = discover_endpoints();
    if eps.is_empty() {
        return false;
    }
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(3))
        .build();
    for ep in eps {
        let url = format!(
            "http://{}:{}/exa.language_server_pb.LanguageServerService/RefreshMcpServers",
            ep.host, ep.port
        );
        let body_str = json!({"serverName": server_name}).to_string();
        if let Ok(r) = agent
            .post(&url)
            .set("Content-Type", "application/json")
            .set("x-codeium-csrf-token", &ep.csrf_token)
            .send_string(&body_str)
        {
            if r.status() == 200 {
                return true;
            }
        }
    }
    false
}

pub fn check_plugin_update_with<F>(
    force: bool,
    plugin_root_override: Option<&Path>,
    boot_version_override: Option<&str>,
    mut fetch_fn: F,
) -> Value
where
    F: FnMut(&str, f64) -> Result<String, String>,
{
    let root = plugin_root_override
        .map(PathBuf::from)
        .unwrap_or_else(plugin_root);
    let manifest = read_local_manifest(&root);
    let disk_ver = manifest
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("3.2.0")
        .trim()
        .to_string();
    let boot_ver = boot_version_override
        .unwrap_or(env!("CARGO_PKG_VERSION"))
        .trim()
        .to_string();
    let repo_slug = repo_slug_from_manifest(&manifest);
    let repo_url = format!("https://github.com/{repo_slug}");
    let cmds = install_commands(&repo_slug);
    let now_ms = (now_epoch() * 1000.0).round() as i64;
    let cur_pid = std::process::id() as u64;
    let cache_p = update_cache_path();

    // Check if disk manifest was upgraded by another process or zip extractor
    if is_newer_version(&disk_ver, &boot_ver) {
        return json!({
            "ok": true,
            "current_version": boot_ver,
            "latest_version": disk_ver,
            "has_update": false,
            "restart_required": true,
            "pending_restart_version": disk_ver,
            "from_cache": false,
            "checked_at_ms": now_ms,
            "repo_url": repo_url,
            "release_url": format!("{repo_url}/releases"),
            "release_notes": "",
            "changelog_v": 2,
            "install_mode": if root.join(".git").is_dir() { "git" } else { "zip" },
            "commands": cmds,
            "error": "",
        });
    }

    if !force {
        if let Ok(raw) = fs::read_to_string(&cache_p) {
            if let Ok(mut cached) = serde_json::from_str::<Value>(&raw) {
                let checked_ms = cached.get("checked_at_ms").and_then(|v| v.as_i64()).unwrap_or(0);
                let age_sec = (now_ms - checked_ms) / 1000;
                if age_sec < CHECK_TTL_SEC {
                    let applied_pid = cached.get("applied_by_pid").and_then(|v| v.as_u64());
                    let restart_req = if cached.get("restart_required").and_then(|v| v.as_bool()).unwrap_or(false) {
                        applied_pid == Some(cur_pid)
                    } else {
                        false
                    };
                    if let Some(obj) = cached.as_object_mut() {
                        obj.insert("restart_required".into(), json!(restart_req));
                        if !restart_req {
                            obj.insert("has_update".into(), json!(is_newer_version(
                                obj.get("latest_version").and_then(|v| v.as_str()).unwrap_or(&disk_ver),
                                &disk_ver,
                            )));
                        }
                        obj.insert("from_cache".into(), json!(true));
                    }
                    return cached;
                }
            }
        }
    }

    let raw_base = format!("https://raw.githubusercontent.com/{repo_slug}/main");
    let manifest_url = format!("{raw_base}/plugin.json");
    let remote_text = match fetch_fn(&manifest_url, 6.0) {
        Ok(s) => s,
        Err(e) => {
            return json!({
                "ok": false,
                "current_version": disk_ver,
                "latest_version": disk_ver,
                "has_update": false,
                "restart_required": false,
                "from_cache": false,
                "checked_at_ms": now_ms,
                "repo_url": repo_url,
                "release_url": format!("{repo_url}/releases"),
                "commands": cmds,
                "error": e,
            });
        }
    };
    let Ok(remote_manifest) = serde_json::from_str::<Value>(&remote_text) else {
        return json!({
            "ok": false,
            "current_version": disk_ver,
            "latest_version": disk_ver,
            "has_update": false,
            "restart_required": false,
            "error": "远端 plugin.json 解析失败",
            "commands": cmds,
        });
    };
    let latest_ver = remote_manifest
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or(&disk_ver)
        .trim()
        .to_string();
    let has_update = is_newer_version(&latest_ver, &disk_ver);
    let notes = ["docs/CHANGELOG.md", "CHANGELOG.md"]
        .into_iter()
        .find_map(|rel| {
            fetch_fn(&format!("{raw_base}/{rel}"), 5.0)
                .ok()
                .map(|md| extract_changelog_section(&md, &latest_ver))
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_default();

    let out = json!({
        "ok": true,
        "current_version": disk_ver,
        "latest_version": latest_ver,
        "has_update": has_update,
        "restart_required": false,
        "from_cache": false,
        "checked_at_ms": now_ms,
        "repo_url": repo_url,
        "release_url": format!("{repo_url}/releases"),
        "release_notes": notes,
        "changelog_v": 2,
        "install_mode": if root.join(".git").is_dir() { "git" } else { "zip" },
        "commands": cmds,
        "error": "",
    });
    if let Some(par) = cache_p.parent() {
        let _ = fs::create_dir_all(par);
    }
    if let Ok(s) = serde_json::to_string(&out) {
        let _ = fs::write(&cache_p, s);
    }
    out
}

pub fn check_plugin_update(force: bool) -> Value {
    check_plugin_update_with(force, None, None, default_fetch_text)
}

pub fn safe_extract_zip(zip_path: &Path, dest_dir: &Path) -> Result<PathBuf, String> {
    let f = fs::File::open(zip_path).map_err(|e| format!("open zip: {e}"))?;
    let mut archive = ZipArchive::new(f).map_err(|e| format!("invalid zip: {e}"))?;
    fs::create_dir_all(dest_dir).map_err(|e| format!("mkdir extract: {e}"))?;
    let mut roots = HashSet::new();

    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|e| format!("zip item: {e}"))?;
        let rel = PathBuf::from(file.name());
        for comp in rel.components() {
            match comp {
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(format!("Unsafe zip path: {}", file.name()));
                }
                _ => {}
            }
        }
        if let Some(Component::Normal(first)) = rel.components().next() {
            roots.insert(first.to_string_lossy().to_string());
        }
        let target = dest_dir.join(&rel);
        if file.is_dir() {
            fs::create_dir_all(&target).map_err(|e| format!("mkdir zip dir: {e}"))?;
        } else {
            if let Some(par) = target.parent() {
                fs::create_dir_all(par).map_err(|e| format!("mkdir zip file parent: {e}"))?;
            }
            let mut out = fs::File::create(&target).map_err(|e| format!("create extracted file: {e}"))?;
            io::copy(&mut file, &mut out).map_err(|e| format!("extract file: {e}"))?;
        }
    }
    if roots.len() == 1 {
        let candidate = dest_dir.join(roots.into_iter().next().unwrap());
        if candidate.is_dir() {
            return Ok(candidate);
        }
    }
    Ok(dest_dir.to_path_buf())
}

fn atomic_copy_file(src: &Path, dst: &Path) -> Result<(), String> {
    if let Some(par) = dst.parent() {
        fs::create_dir_all(par).map_err(|e| format!("mkdir {}: {e}", par.display()))?;
    }
    let tmp = dst.with_extension(format!("upd.{}", std::process::id()));
    fs::copy(src, &tmp).map_err(|e| format!("copy to {}: {e}", tmp.display()))?;
    if fs::rename(&tmp, dst).is_ok() {
        return Ok(());
    }
    // Windows permits renaming an active executable to *.old
    if dst.exists() {
        let old = dst.with_extension("old");
        let _ = fs::remove_file(&old);
        let _ = fs::rename(dst, &old);
    }
    fs::rename(&tmp, dst).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("rename to {}: {e}", dst.display())
    })
}

fn sync_dir_tree(src_dir: &Path, dst_dir: &Path) -> Result<(), String> {
    if !src_dir.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(dst_dir).map_err(|e| format!("mkdir {}: {e}", dst_dir.display()))?;
    let mut src_names = HashSet::new();
    for entry in fs::read_dir(src_dir).map_err(|e| e.to_string())?.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy().to_string();
        if matches!(name_str.as_str(), "data" | ".git" | "target" | "__pycache__") {
            continue;
        }
        src_names.insert(name_str);
        let s_p = entry.path();
        let d_p = dst_dir.join(&name);
        if s_p.is_dir() {
            sync_dir_tree(&s_p, &d_p)?;
        } else if s_p.is_file() {
            atomic_copy_file(&s_p, &d_p)?;
        }
    }
    if let Ok(rd) = fs::read_dir(dst_dir) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if src_names.contains(&name) {
                continue;
            }
            let p = entry.path();
            if p.is_file() {
                if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                    let dot_ext = format!(".{}", ext.to_ascii_lowercase());
                    if STALE_PRUNE_EXTS.contains(&dot_ext.as_str()) {
                        let _ = fs::remove_file(&p);
                    }
                }
            }
        }
    }
    Ok(())
}

pub fn apply_plugin_update_with<D, R>(
    plugin_root_override: Option<&Path>,
    auto_refresh: bool,
    mut download_fn: D,
    mut refresh_fn: R,
) -> Value
where
    D: FnMut(&str, &Path, f64) -> Result<(), String>,
    R: FnMut(&str) -> bool,
{
    let root = plugin_root_override
        .map(PathBuf::from)
        .unwrap_or_else(plugin_root);
    let manifest = read_local_manifest(&root);
    let prev_ver = manifest
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("3.2.0")
        .to_string();
    let repo_slug = repo_slug_from_manifest(&manifest);
    let repo_url = format!("https://github.com/{repo_slug}");
    let cmds = install_commands(&repo_slug);

    let stage_dir = env::temp_dir().join(format!("qm_upd_stage_{}", std::process::id()));
    let _ = fs::remove_dir_all(&stage_dir);
    if fs::create_dir_all(&stage_dir).is_err() {
        return json!({"ok": false, "error": "创建临时更新目录失败", "commands": cmds});
    }
    let zip_path = stage_dir.join("repo.zip");
    let zip_url = format!("{repo_url}/archive/refs/heads/main.zip");
    if let Err(e) = download_fn(&zip_url, &zip_path, 25.0) {
        let _ = fs::remove_dir_all(&stage_dir);
        return json!({"ok": false, "error": format!("下载更新包失败: {e}"), "commands": cmds});
    }

    let extract_dir = stage_dir.join("extracted");
    let src_root = match safe_extract_zip(&zip_path, &extract_dir) {
        Ok(r) => r,
        Err(e) => {
            let _ = fs::remove_dir_all(&stage_dir);
            return json!({"ok": false, "error": e, "commands": cmds});
        }
    };

    for fname in MANAGED_FILES {
        let sp = src_root.join(fname);
        if sp.is_file() {
            if let Err(e) = atomic_copy_file(&sp, &root.join(fname)) {
                let _ = fs::remove_dir_all(&stage_dir);
                return json!({"ok": false, "error": e, "commands": cmds});
            }
        }
    }
    for dname in MANAGED_DIRS {
        let sd = src_root.join(dname);
        if sd.is_dir() {
            if let Err(e) = sync_dir_tree(&sd, &root.join(dname)) {
                let _ = fs::remove_dir_all(&stage_dir);
                return json!({"ok": false, "error": e, "commands": cmds});
            }
        }
    }

    let new_manifest = read_local_manifest(&root);
    let new_ver = new_manifest
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or(&prev_ver)
        .to_string();
    let notes = ["docs/CHANGELOG.md", "CHANGELOG.md"]
        .into_iter()
        .find_map(|rel| {
            fs::read_to_string(root.join(rel))
                .ok()
                .map(|md| extract_changelog_section(&md, &new_ver))
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_default();
    let _ = fs::remove_dir_all(&stage_dir);

    let now_ms = (now_epoch() * 1000.0).round() as i64;
    let cur_pid = std::process::id() as u64;
    let auto_reloaded = if auto_refresh {
        refresh_fn(MCP_SERVER_NAME)
    } else {
        false
    };

    let cache_payload = json!({
        "ok": true,
        "current_version": new_ver,
        "latest_version": new_ver,
        "has_update": false,
        "restart_required": true,
        "pending_restart_version": new_ver,
        "applied_by_pid": cur_pid,
        "checked_at_ms": now_ms,
        "repo_url": repo_url,
        "release_url": format!("{repo_url}/releases"),
        "release_notes": notes,
        "changelog_v": 2,
        "install_mode": if root.join(".git").is_dir() { "git" } else { "zip" },
        "commands": cmds,
        "error": "",
    });
    let cp = update_cache_path();
    if let Some(par) = cp.parent() {
        let _ = fs::create_dir_all(par);
    }
    let _ = fs::write(cp, serde_json::to_string(&cache_payload).unwrap_or_default());

    let msg = if auto_reloaded {
        format!("已更新至 v{new_ver}（本地账号数据已保留），已自动触发后台 MCP 服务重载；请关闭并重开本面板使用新版。")
    } else {
        format!("已更新至 v{new_ver}（本地账号数据已保留），请在 Customizations 中重载插件或重启客户端生效。")
    };

    json!({
        "ok": true,
        "previous_version": prev_ver,
        "updated_version": new_ver,
        "current_version": new_ver,
        "latest_version": new_ver,
        "has_update": false,
        "restart_required": true,
        "pending_restart_version": new_ver,
        "auto_reloaded": auto_reloaded,
        "repo_url": repo_url,
        "release_url": format!("{repo_url}/releases"),
        "release_notes": notes,
        "commands": cmds,
        "message": msg,
        "error": "",
    })
}

pub fn apply_plugin_update() -> Value {
    apply_plugin_update_with(None, true, default_download_file, trigger_mcp_server_refresh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::DATA_DIR_ENV;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    #[test]
    fn test_semver_comparison_and_changelog_section() {
        assert!(is_newer_version("2.2.1", "2.2.0"));
        assert!(is_newer_version("v2.3.0", "2.2.9"));
        assert!(is_newer_version("2.2.0", "2.2.0-rc1"));
        assert!(!is_newer_version("2.2.0", "2.2.0"));
        assert!(!is_newer_version("2.1.9", "2.2.0"));

        let long_cl = format!(
            "## [3.1.1] - 2026-12-01\n\n### Changed\n- **第一项**：{}\n- **第二项**：完整保留末尾句子。",
            "详细说明".repeat(90)
        );
        let notes = extract_changelog_section(&long_cl, "3.1.1");
        assert!(notes.contains("### Changed"));
        assert!(notes.ends_with("完整保留末尾句子。"));
    }

    #[test]
    fn test_check_apply_zip_and_block_traversal() {
        let _lock = crate::storage::tests::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let tmp = env::temp_dir().join(format!("qm_rust_upd_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let data_dir = tmp.join("data");
        let plugin_dir = tmp.join("live_plugin");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(plugin_dir.join("ui")).unwrap();
        fs::create_dir_all(plugin_dir.join("data")).unwrap();
        fs::write(plugin_dir.join("plugin.json"), r#"{"name":"quota-matrix","version":"2.2.0"}"#).unwrap();
        fs::write(plugin_dir.join("data").join("state.json"), r#"{"keep":"secret"}"#).unwrap();
        env::set_var(DATA_DIR_ENV, &data_dir);

        let mut fetch_calls = 0usize;
        let res1 = check_plugin_update_with(
            false,
            Some(&plugin_dir),
            Some("2.2.0"),
            |url, _| {
                fetch_calls += 1;
                if url.contains("plugin.json") {
                    Ok(r#"{"name":"quota-matrix","version":"2.3.0"}"#.into())
                } else {
                    Ok("## [2.3.0] - 2026-12-02\n\n- Added awesome update widget.\n".into())
                }
            },
        );
        assert_eq!(res1["has_update"], true);
        assert!(res1["release_notes"].as_str().unwrap().contains("Added awesome"));

        let res2 = check_plugin_update_with(false, Some(&plugin_dir), Some("2.2.0"), |_, _| Err("cached".into()));
        assert_eq!(res2["from_cache"], true);
        assert_eq!(fetch_calls, 2);

        let apply_res = apply_plugin_update_with(
            Some(&plugin_dir),
            true,
            |_, dest_zip, _| {
                let f = fs::File::create(dest_zip).map_err(|e| e.to_string())?;
                let mut zw = zip::ZipWriter::new(f);
                let opts = SimpleFileOptions::default();
                zw.start_file("antigravity-quota-matrix-main/plugin.json", opts).unwrap();
                zw.write_all(br#"{"name":"quota-matrix","version":"2.3.0"}"#).unwrap();
                zw.start_file("antigravity-quota-matrix-main/CHANGELOG.md", opts).unwrap();
                zw.write_all(b"## [2.3.0]\n- Upgraded safely\n").unwrap();
                zw.start_file("antigravity-quota-matrix-main/ui/app.html", opts).unwrap();
                zw.write_all(b"<html>v2.3.0</html>").unwrap();
                zw.finish().unwrap();
                Ok(())
            },
            |name| name == MCP_SERVER_NAME,
        );
        assert_eq!(apply_res["ok"], true);
        assert_eq!(apply_res["auto_reloaded"], true);
        assert_eq!(apply_res["updated_version"], "2.3.0");
        assert_eq!(
            fs::read_to_string(plugin_dir.join("data").join("state.json")).unwrap(),
            r#"{"keep":"secret"}"#
        );

        let stale = check_plugin_update_with(false, Some(&plugin_dir), Some("2.2.0"), |_, _| Err("unused".into()));
        assert_eq!(stale["restart_required"], true);
        assert_eq!(stale["pending_restart_version"], "2.3.0");

        let bad_zip = tmp.join("bad.zip");
        {
            let f = fs::File::create(&bad_zip).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            zw.start_file("../../evil.txt", SimpleFileOptions::default()).unwrap();
            zw.write_all(b"nope").unwrap();
            zw.finish().unwrap();
        }
        assert!(safe_extract_zip(&bad_zip, &tmp.join("ext")).is_err());

        env::remove_var(DATA_DIR_ENV);
        let _ = fs::remove_dir_all(&tmp);
    }
}
