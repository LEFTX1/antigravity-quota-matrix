"""Unit tests for isolated storage operations, config sanitization, and slim hooks."""
from __future__ import annotations

import io
import json
import os
import sys
import tempfile
import time
import unittest
from contextlib import redirect_stdout
from unittest.mock import patch

SCRIPTS_DIR = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "scripts"))
if SCRIPTS_DIR not in sys.path:
    sys.path.insert(0, SCRIPTS_DIR)

import quota_core as qc  # noqa: E402
from quota_matrix.constants import DATA_DIR_ENV  # noqa: E402


class TestStorageAndHooks(unittest.TestCase):
    """Test persistent state mutations and non-blocking hook execution in an isolated temp dir."""

    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory(prefix="qm_unit_")
        self._old_env = os.environ.get(DATA_DIR_ENV)
        os.environ[DATA_DIR_ENV] = self._tmp.name

    def tearDown(self) -> None:
        if self._old_env is None:
            os.environ.pop(DATA_DIR_ENV, None)
        else:
            os.environ[DATA_DIR_ENV] = self._old_env
        self._tmp.cleanup()

    def test_update_config_clamps_and_sanitizes(self) -> None:
        cfg = qc.update_config(
            poll_interval=2,
            theme_mode="invalid",
            sort_mode="quota",
            view_mode="focus",
            privacy_mode=True,
            timeline_granularity="day",
            timeline_subtab="gaps",
            timeline_show_theo=False,
            pricing_mode="standard",
            cache_ttl_sec=120,
        )
        self.assertEqual(cfg["poll_interval"], 5)
        self.assertEqual(cfg["theme_mode"], "auto")
        self.assertEqual(cfg["sort_mode"], "quota")
        self.assertEqual(cfg["view_mode"], "focus")
        self.assertTrue(cfg["privacy_mode"])
        self.assertEqual(cfg["timeline_granularity"], "day")
        self.assertEqual(cfg["timeline_subtab"], "gaps")
        self.assertFalse(cfg["timeline_show_theo"])
        self.assertEqual(cfg["pricing_mode"], "standard")
        self.assertEqual(cfg["cache_ttl_sec"], 300)

    def test_account_meta_and_remove(self) -> None:
        with qc.state_lock():
            st = qc.load_state()
            st["accounts"]["member@example.com"] = {"email": "member@example.com", "families": {}}
            st["conv_accounts"]["cid_1"] = [[1000, 1010, "member@example.com"]]
            st["conv_account_overrides"]["cid_2"] = "member@example.com"
            qc.save_state(st)

        updated = qc.set_account_meta("member@example.com", alias="Work Primary", pinned=True)
        self.assertEqual(updated["accounts"]["member@example.com"]["alias"], "Work Primary")
        self.assertTrue(updated["accounts"]["member@example.com"]["pinned"])
        self.assertTrue(qc.remove_account("member@example.com"))
        after_rm = qc.load_state()
        self.assertEqual(after_rm["conv_accounts"], {})
        self.assertEqual(after_rm["conv_account_overrides"], {})
        self.assertFalse(qc.remove_account("missing@example.com"))

    def test_hooks_preinvocation_debounce_and_stop_decision(self) -> None:
        with qc.state_lock():
            st = qc.load_state()
            st["last_poll"] = time.time() - 30
            qc.save_state(st)

        # Follow-up PreInvocation (>1) must not trigger tick
        with patch.object(qc, "tick") as mock_tick, patch.object(
            sys, "stdin", io.StringIO(json.dumps({"hookEventName": "PreInvocation", "invocationNum": 2}))
        ):
            buf = io.StringIO()
            with redirect_stdout(buf):
                qc.run_hook()
            mock_tick.assert_not_called()
            self.assertEqual(json.loads(buf.getvalue()), {})

        # First PreInvocation (#1) calls force_refresh=False only
        with patch.object(qc, "tick") as mock_tick, patch.object(
            sys, "stdin", io.StringIO(json.dumps({"hookEventName": "PreInvocation", "invocationNum": 1}))
        ):
            buf = io.StringIO()
            with redirect_stdout(buf):
                qc.run_hook()
            mock_tick.assert_called_once_with(force_refresh=False)
            self.assertEqual(json.loads(buf.getvalue()), {})

        # Stop emits allow decision and triggers force_refresh=True when stale
        with patch.object(qc, "tick") as mock_tick, patch.object(
            sys, "stdin", io.StringIO(json.dumps({"hookEventName": "Stop"}))
        ):
            buf = io.StringIO()
            with redirect_stdout(buf):
                qc.run_hook()
            mock_tick.assert_called_once_with(force_refresh=True)
            self.assertEqual(json.loads(buf.getvalue()), {"decision": "allow"})


if __name__ == "__main__":
    unittest.main()
