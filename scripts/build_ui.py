"""Deterministic single-file bundler turning ui/styles.css + SDK + ui/app.js into ui/app.html."""
from __future__ import annotations

import argparse
import os
import re
import sys
import urllib.parse

SCRIPT_DIR = os.path.dirname(os.path.abspath(__file__))
PLUGIN_ROOT = os.path.dirname(SCRIPT_DIR)
UI_DIR = os.path.join(PLUGIN_ROOT, "ui")

LOGO_PATH = os.path.join(PLUGIN_ROOT, "assets", "logo.svg")
CSS_PATH = os.path.join(UI_DIR, "styles.css")
SDK_PATH = os.path.join(UI_DIR, "vendor", "ext-apps-sdk.js")
APP_JS_PATH = os.path.join(UI_DIR, "app.js")
OUT_HTML_PATH = os.path.join(UI_DIR, "app.html")


def _favicon_link() -> str:
    if not os.path.exists(LOGO_PATH):
        return ""
    raw = _read_nonempty(LOGO_PATH)
    compact = re.sub(r"\s+", " ", re.sub(r">\s+<", "><", raw).strip())
    return f'  <link rel="icon" type="image/svg+xml" href="data:image/svg+xml,{urllib.parse.quote(compact, safe="")}" />\n'


def _read_nonempty(path: str) -> str:
    if not os.path.exists(path):
        raise FileNotFoundError(f"Missing input asset: {path}")
    with open(path, "r", encoding="utf-8") as f:
        data = f.read()
    if not data.strip():
        raise ValueError(f"Empty input asset: {path}")
    return data


def render_html() -> str:
    """Render the self-contained HTML bundle from CSS, vendor SDK, and app.js."""
    css = _read_nonempty(CSS_PATH)
    sdk = _read_nonempty(SDK_PATH)
    app_js = _read_nonempty(APP_JS_PATH)
    favicon = _favicon_link()
    return (
        "<!doctype html>\n"
        '<html lang="zh-CN" data-theme="dark">\n'
        "<head>\n"
        '  <meta charset="utf-8" />\n'
        '  <meta name="viewport" content="width=device-width, initial-scale=1" />\n'
        "  <title>额度监控</title>\n"
        f"{favicon}"
        "  <style>\n"
        f"{css}\n"
        "  </style>\n"
        "</head>\n"
        "<body>\n"
        '  <div id="app"></div>\n'
        '  <div id="modal-root"></div>\n'
        "  <script>\n"
        f"{sdk}\n"
        "  </script>\n"
        "  <script>\n"
        f"{app_js}\n"
        "  </script>\n"
        "</body>\n"
        "</html>\n"
    )


def main(argv: list[str] | None = None) -> int:
    """Build ui/app.html or verify its freshness when --check is supplied."""
    parser = argparse.ArgumentParser(description="Build or check ui/app.html bundle.")
    parser.add_argument("--check", action="store_true", help="Verify ui/app.html is up to date without writing.")
    args = parser.parse_args(argv)

    html = render_html()
    if args.check:
        if not os.path.exists(OUT_HTML_PATH):
            print(f"OUTDATED: {OUT_HTML_PATH} does not exist", file=sys.stderr)
            return 1
        with open(OUT_HTML_PATH, "r", encoding="utf-8") as f:
            existing = f.read()
        if existing != html:
            print("OUTDATED: ui/app.html differs from source assets (run: python scripts/build_ui.py)", file=sys.stderr)
            return 1
        print(f"UP-TO-DATE: {OUT_HTML_PATH} ({len(html.encode('utf-8')):,} bytes)")
        return 0

    with open(OUT_HTML_PATH, "w", encoding="utf-8", newline="\n") as f:
        f.write(html)
    print(f"Built {OUT_HTML_PATH} ({len(html.encode('utf-8')):,} bytes)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
