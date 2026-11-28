"""Windows Toast 弹窗 + 提示音（非阻塞）。"""
import base64
import json
import subprocess
import sys

APP_ID = "electron.app.Antigravity"


def _xml_escape(text: str) -> str:
    return (
        str(text or "")
        .replace("&", "&amp;")
        .replace("<", "&lt;")
        .replace(">", "&gt;")
        .replace('"', "&quot;")
        .replace("'", "&apos;")
    )


def send_toast_async(title: str, message: str, sound: bool = True, level: str = "info") -> bool:
    if sys.platform != "win32":
        return False
    t_safe = _xml_escape(title[:80])
    m_safe = _xml_escape(message[:240])
    sound_stmt = ""
    if sound:
        which = "Exclamation" if level == "warn" else "Asterisk"
        sound_stmt = f"[System.Media.SystemSounds]::{which}.Play();"
    ps_script = f"""
$ErrorActionPreference = 'SilentlyContinue'
Add-Type -AssemblyName System.Windows.Forms
{sound_stmt}
[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null
[Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] | Out-Null
$xml = New-Object Windows.Data.Xml.Dom.XmlDocument
$xml.LoadXml('<toast><visual><binding template="ToastText02"><text id="1">{t_safe}</text><text id="2">{m_safe}</text></binding></visual><audio silent="true"/></toast>')
$toast = [Windows.UI.Notifications.ToastNotification]::new($xml)
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('{APP_ID}').Show($toast)
Start-Sleep -Milliseconds 350
"""
    encoded = base64.b64encode(ps_script.encode("utf-16le")).decode("ascii")
    try:
        flags = getattr(subprocess, "CREATE_NO_WINDOW", 0) | getattr(subprocess, "DETACHED_PROCESS", 0)
        subprocess.Popen(
            ["powershell", "-NoProfile", "-WindowStyle", "Hidden", "-EncodedCommand", encoded],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            creationflags=flags,
            close_fds=True,
        )
        return True
    except Exception:
        return False


if __name__ == "__main__":
    title = sys.argv[1] if len(sys.argv) > 1 else "额度监控 · 测试提醒"
    msg = sys.argv[2] if len(sys.argv) > 2 else "弹窗与提示音通道工作正常"
    print(json.dumps({"ok": send_toast_async(title, msg)}))
