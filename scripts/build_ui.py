"""将 ui/styles.css + ui/vendor/ext-apps-sdk.js + ui/app.js 打包为单文件 ui/app.html。"""
import os
import sys

SCRIPT_DIR = os.path.dirname(os.path.abspath(__file__))
PLUGIN_ROOT = os.path.dirname(SCRIPT_DIR)
UI_DIR = os.path.join(PLUGIN_ROOT, "ui")

CSS_PATH = os.path.join(UI_DIR, "styles.css")
SDK_PATH = os.path.join(UI_DIR, "vendor", "ext-apps-sdk.js")
APP_JS_PATH = os.path.join(UI_DIR, "app.js")
OUT_HTML_PATH = os.path.join(UI_DIR, "app.html")


def _read_nonempty(path: str) -> str:
    if not os.path.exists(path):
        raise FileNotFoundError(f"Missing input asset: {path}")
    with open(path, "r", encoding="utf-8") as f:
        data = f.read()
    if not data.strip():
        raise ValueError(f"Empty input asset: {path}")
    return data


def build() -> int:
    css = _read_nonempty(CSS_PATH)
    sdk = _read_nonempty(SDK_PATH)
    app_js = _read_nonempty(APP_JS_PATH)

    html = (
        "<!doctype html>\n"
        '<html lang="zh-CN" data-theme="dark">\n'
        "<head>\n"
        '  <meta charset="utf-8" />\n'
        '  <meta name="viewport" content="width=device-width, initial-scale=1" />\n'
        "  <title>额度监控</title>\n"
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
    with open(OUT_HTML_PATH, "w", encoding="utf-8", newline="\n") as f:
        f.write(html)
    print(f"Built {OUT_HTML_PATH} ({len(html.encode('utf-8')):,} bytes)")
    return 0


if __name__ == "__main__":
    sys.exit(build())
