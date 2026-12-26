use std::fs;
use std::path::{Path, PathBuf};

fn url_quote_unreserved(s: &str) -> String {
    // Matches Python urllib.parse.quote(s, safe=""): keeps ASCII alnum and - . _ ~ unencoded.
    let mut out = String::with_capacity(s.len() * 2);
    for &b in s.as_bytes() {
        let is_safe = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~');
        if is_safe {
            out.push(b as char);
        } else {
            out.push('%');
            out.push_str(&format!("{:02X}", b));
        }
    }
    out
}

fn collapse_svg_whitespace(raw: &str) -> String {
    let normalized = raw.replace("\r\n", "\n");
    let trimmed = normalized.trim();
    let mut out = String::with_capacity(trimmed.len());
    let chars: Vec<char> = trimmed.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '>' {
            out.push('>');
            let mut j = i + 1;
            let mut saw_ws = false;
            while j < chars.len() && chars[j].is_whitespace() {
                saw_ws = true;
                j += 1;
            }
            if saw_ws && j < chars.len() && chars[j] == '<' {
                i = j;
            } else {
                i += 1;
            }
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn read_lf(path: &Path) -> Result<String, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
    Ok(raw.replace("\r\n", "\n"))
}

pub fn render_app_html(plugin_root: &Path) -> Result<String, String> {
    let ui_dir = plugin_root.join("ui");
    let logo_path = {
        let p = plugin_root.join("assets").join("logo.svg");
        if p.is_file() { p } else { plugin_root.join("docs").join("assets").join("logo.svg") }
    };
    let logo_svg = read_lf(&logo_path)?;
    let styles = read_lf(&ui_dir.join("styles.css"))?;
    let sdk = read_lf(&ui_dir.join("vendor").join("ext-apps-sdk.js"))?;
    let app = read_lf(&ui_dir.join("app.js"))?;

    let compact_svg = collapse_svg_whitespace(&logo_svg);
    let icon_uri = format!("data:image/svg+xml,{}", url_quote_unreserved(&compact_svg));

    Ok(format!(
        "{}{}{}{}{}{}{}{}{}",
        "<!doctype html>\n",
        "<html lang=\"zh-CN\" data-theme=\"dark\">\n",
        "<head>\n",
        "  <meta charset=\"utf-8\" />\n",
        "  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\" />\n",
        "  <title>额度监控</title>\n",
        format!("  <link rel=\"icon\" type=\"image/svg+xml\" href=\"{icon_uri}\" />\n  <style>\n"),
        styles,
        format!("\n  </style>\n</head>\n<body>\n  <div id=\"app\"></div>\n  <div id=\"modal-root\"></div>\n  <div id=\"ag-toast\" class=\"ag-toast\" role=\"status\" aria-live=\"polite\"></div>\n  <script>\n{sdk}\n  </script>\n  <script>\n{app}\n  </script>\n</body>\n</html>\n")
    ))
}

pub fn run_build_ui(plugin_root: &Path, check_only: bool) -> Result<(), String> {
    let rendered = render_app_html(plugin_root)?;
    let out_path: PathBuf = plugin_root.join("ui").join("app.html");
    if check_only {
        let existing = read_lf(&out_path).unwrap_or_default();
        if existing != rendered {
            let pos = existing
                .bytes()
                .zip(rendered.bytes())
                .position(|(a, b)| a != b)
                .unwrap_or_else(|| existing.len().min(rendered.len()));
            let snippet_ex = &existing[pos.saturating_sub(30)..(pos + 30).min(existing.len())];
            let snippet_rn = &rendered[pos.saturating_sub(30)..(pos + 30).min(rendered.len())];
            return Err(format!(
                "STALE: {} differs at byte {} (existing len={}, rendered len={})\n  existing: {:?}\n  rendered: {:?}",
                out_path.display(), pos, existing.len(), rendered.len(), snippet_ex, snippet_rn
            ));
        }
        println!("UP-TO-DATE: {}", out_path.display());
        return Ok(());
    }
    fs::write(&out_path, rendered.as_bytes())
        .map_err(|e| format!("Failed writing {}: {e}", out_path.display()))?;
    println!("BUILT: {} ({} bytes)", out_path.display(), rendered.len());
    Ok(())
}
