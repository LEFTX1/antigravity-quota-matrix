"""Unit tests for quota_matrix.updater (semver check, cache, safe zip extraction, PLUGIN_DATA)."""
from __future__ import annotations

import json
import os
import sys
import tempfile
import unittest
import zipfile

SCRIPTS_DIR = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "scripts"))
if SCRIPTS_DIR not in sys.path:
    sys.path.insert(0, SCRIPTS_DIR)

from quota_matrix import storage, updater  # noqa: E402
from quota_matrix.constants import DATA_DIR_ENV  # noqa: E402


class TestUpdater(unittest.TestCase):
    """Test GitHub version checking, update caching, zip extraction, and PLUGIN_DATA fallback."""

    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory(prefix="qm_upd_")
        self._old_env = os.environ.get(DATA_DIR_ENV)
        self._old_pdata = os.environ.get("PLUGIN_DATA")
        self.data_dir = os.path.join(self._tmp.name, "data")
        os.makedirs(self.data_dir, exist_ok=True)
        os.environ[DATA_DIR_ENV] = self.data_dir

    def tearDown(self) -> None:
        if self._old_env is None:
            os.environ.pop(DATA_DIR_ENV, None)
        else:
            os.environ[DATA_DIR_ENV] = self._old_env
        if self._old_pdata is None:
            os.environ.pop("PLUGIN_DATA", None)
        else:
            os.environ["PLUGIN_DATA"] = self._old_pdata
        self._tmp.cleanup()

    def test_semver_comparison(self) -> None:
        self.assertTrue(updater.is_newer_version("2.2.1", "2.2.0"))
        self.assertTrue(updater.is_newer_version("v2.3.0", "2.2.9"))
        self.assertTrue(updater.is_newer_version("2.2.0", "2.2.0-rc1"))
        self.assertFalse(updater.is_newer_version("2.2.0", "2.2.0"))
        self.assertFalse(updater.is_newer_version("2.1.9", "2.2.0"))

    def test_check_update_caches_and_extracts_notes(self) -> None:
        plugin_dir = os.path.join(self._tmp.name, "plugin")
        os.makedirs(plugin_dir, exist_ok=True)
        with open(os.path.join(plugin_dir, "plugin.json"), "w", encoding="utf-8") as f:
            json.dump({"name": "quota-matrix", "version": "2.2.0", "repository": "https://github.com/LEFTX1/antigravity-quota-matrix"}, f)

        calls = []

        def fake_fetch(url: str, _timeout: float) -> str:
            calls.append(url)
            if "plugin.json" in url:
                return json.dumps({"name": "quota-matrix", "version": "2.3.0"})
            if "CHANGELOG.md" in url:
                return "# Changelog\n\n## [2.3.0] - 2026-12-02\n\n- Added awesome update widget.\n"
            raise FileNotFoundError(url)

        res1 = updater.check_plugin_update(force=False, plugin_root=plugin_dir, fetch_text=fake_fetch)
        self.assertTrue(res1["ok"])
        self.assertTrue(res1["has_update"])
        self.assertEqual(res1["latest_version"], "2.3.0")
        self.assertIn("Added awesome update widget", res1["release_notes"])
        self.assertEqual(len(calls), 2)

        # Second non-forced call uses 6h cache
        res2 = updater.check_plugin_update(force=False, plugin_root=plugin_dir, fetch_text=fake_fetch)
        self.assertTrue(res2["from_cache"])
        self.assertEqual(len(calls), 2)

    def test_apply_zip_update_preserves_data_and_blocks_traversal(self) -> None:
        plugin_dir = os.path.join(self._tmp.name, "live_plugin")
        for sub in ("scripts", "ui", "data"):
            os.makedirs(os.path.join(plugin_dir, sub), exist_ok=True)
        with open(os.path.join(plugin_dir, "plugin.json"), "w", encoding="utf-8") as f:
            json.dump({"name": "quota-matrix", "version": "2.2.0"}, f)
        with open(os.path.join(plugin_dir, "data", "state.json"), "w", encoding="utf-8") as f:
            f.write('{"keep":"secret"}')

        def fake_download(_url: str, dest_zip: str, _timeout: float) -> None:
            with zipfile.ZipFile(dest_zip, "w") as zf:
                zf.writestr("antigravity-quota-matrix-main/plugin.json", '{"name":"quota-matrix","version":"2.3.0"}')
                zf.writestr("antigravity-quota-matrix-main/CHANGELOG.md", "## [2.3.0]\n- Upgraded safely\n")
                zf.writestr("antigravity-quota-matrix-main/scripts/quota_core.py", "# v2.3.0\n")
                zf.writestr("antigravity-quota-matrix-main/ui/app.html", "<html>v2.3.0</html>")

        res = updater.apply_plugin_update(
            plugin_root=plugin_dir,
            download_file=fake_download,
            refresh_fn=lambda name, _d: name == updater.MCP_SERVER_NAME,
        )
        self.assertTrue(res["ok"])
        self.assertTrue(res["auto_reloaded"])
        self.assertEqual(res["updated_version"], "2.3.0")
        self.assertTrue(res["restart_required"])
        with open(os.path.join(plugin_dir, "data", "state.json"), "r", encoding="utf-8") as f:
            self.assertEqual(f.read(), '{"keep":"secret"}')

        # Subsequent check remembers pending_restart_version and suppresses NEW badge until restart
        after = updater.check_plugin_update(force=False, plugin_root=plugin_dir)
        self.assertFalse(after["has_update"])
        self.assertTrue(after["restart_required"])

        # Simulated restarted MCP server process (different PID) clears restart_required
        cache_path = os.path.join(self.data_dir, updater.UPDATE_CACHE_FILENAME)
        with open(cache_path, "r", encoding="utf-8") as f:
            cached = json.load(f)
        cached["applied_by_pid"] = os.getpid() + 99999
        with open(cache_path, "w", encoding="utf-8") as f:
            json.dump(cached, f)

        restarted = updater.check_plugin_update(force=False, plugin_root=plugin_dir)
        self.assertFalse(restarted["restart_required"])

        # External on-disk update while server boot version is older flags restart_required
        stale = updater.check_plugin_update(force=False, plugin_root=plugin_dir, boot_version="2.2.0")
        self.assertTrue(stale["restart_required"])
        self.assertEqual(stale["current_version"], "2.2.0")
        self.assertEqual(stale["pending_restart_version"], "2.3.0")

        # Zip-slip path traversal must fail safely
        bad_zip = os.path.join(self._tmp.name, "bad.zip")
        with zipfile.ZipFile(bad_zip, "w") as zf:
            zf.writestr("../../evil.txt", "nope")
        with self.assertRaises(ValueError):
            updater._safe_extract_zip(bad_zip, os.path.join(self._tmp.name, "ext"))

    def test_plugin_data_env_fallback(self) -> None:
        os.environ.pop(DATA_DIR_ENV, None)
        pdata = os.path.join(self._tmp.name, "host_plugin_data")
        os.environ["PLUGIN_DATA"] = pdata
        resolved = storage.get_data_dir()
        self.assertEqual(os.path.abspath(resolved), os.path.abspath(pdata))

    def test_extract_changelog_preserves_full_section_and_force_refreshes(self) -> None:
        long_changelog = "\n".join(
            [
                "## [3.1.1] - 2026-12-01",
                "",
                "### Changed",
                "- **第一项更新**：" + ("详细说明" * 90),
                "- **第二项完整更新**：完整保留末尾句子。",
            ]
        )
        notes = updater.extract_changelog_section(long_changelog, "3.1.1")
        self.assertIn("### Changed", notes)
        self.assertTrue(notes.endswith("完整保留末尾句子。"))

        plugin_dir = os.path.join(self._tmp.name, "plugin_force")
        os.makedirs(plugin_dir, exist_ok=True)
        with open(os.path.join(plugin_dir, "plugin.json"), "w", encoding="utf-8") as f:
            json.dump({"name": "quota-matrix", "version": "3.1.1"}, f)

        def fake_fetch(url: str, _timeout: float) -> str:
            if "plugin.json" in url:
                return json.dumps({"name": "quota-matrix", "version": "3.1.1"})
            if "CHANGELOG.md" in url:
                return long_changelog
            raise FileNotFoundError(url)

        res = updater.check_plugin_update(force=True, plugin_root=plugin_dir, fetch_text=fake_fetch)
        self.assertEqual(res.get("changelog_v"), 2)
        self.assertIn("第二项完整更新", res["release_notes"])


if __name__ == "__main__":
    unittest.main()
