"""Unit tests for quota analytics, burn-rate smoothing, and snapshot assembly."""
from __future__ import annotations

import os
import sys
import unittest

SCRIPTS_DIR = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "scripts"))
if SCRIPTS_DIR not in sys.path:
    sys.path.insert(0, SCRIPTS_DIR)

from quota_matrix.analytics import (  # noqa: E402
    account_status,
    compute_burn,
    effective_pool,
    get_snapshot,
    summary_text,
)
from quota_matrix.storage import default_state  # noqa: E402


class TestAnalytics(unittest.TestCase):
    """Verify effective pool resolution, weekly lock propagation, burn smoothing, and snapshots."""

    def test_weekly_lock_zeroes_stale_5h_and_suppresses_burn(self) -> None:
        now = 1_800_000_000.0
        reset_5h = now + 4 * 3600
        reset_wk = now + 4 * 86400
        acct = {
            "email": "locked@example.com",
            "families": {"Gemini": {"label": "Gemini", "fraction": 0.76, "reset": reset_5h, "window": "5h", "updated": now - 60}},
            "weekly_info": {"fraction": 0.0, "reset": reset_wk, "updated": now - 60},
            "history": [
                {"ts": int(now - 900), "g": 0.99, "gr": int(reset_5h), "gw": "5h"},
                {"ts": int(now - 600), "g": 0.88, "gr": int(reset_5h), "gw": "5h"},
                {"ts": int(now - 300), "g": 0.76, "gr": int(reset_5h), "gw": "5h"},
            ],
        }
        ep = effective_pool(acct, now)
        self.assertIsNotNone(ep)
        assert ep is not None
        self.assertEqual(ep["fraction"], 0.0)
        self.assertEqual(ep["raw_fraction"], 0.0)
        self.assertEqual(ep["window"], "weekly")
        self.assertTrue(ep["is_weekly_out"])
        self.assertIsNone(compute_burn(acct, ep, now))
        self.assertEqual(account_status(ep), "week_locked")

    def test_burn_smoothing_requires_span_and_caps_spike(self) -> None:
        now = 1_800_000_000.0
        reset_5h = now + 4 * 3600
        acct_short = {
            "families": {"Gemini": {"label": "Gemini", "fraction": 0.60, "reset": reset_5h, "window": "5h", "updated": now}},
            "history": [
                {"ts": int(now - 120), "g": 0.90, "gr": int(reset_5h), "gw": "5h"},
                {"ts": int(now - 60), "g": 0.75, "gr": int(reset_5h), "gw": "5h"},
                {"ts": int(now), "g": 0.60, "gr": int(reset_5h), "gw": "5h"},
            ],
        }
        ep_short = effective_pool(acct_short, now)
        burn_short = compute_burn(acct_short, ep_short, now)
        self.assertIsNotNone(burn_short)
        assert burn_short is not None
        self.assertEqual(burn_short["rate_per_hour"], 0.0)
        self.assertIsNone(burn_short["eta_deplete_ms"])

        acct_valid = {
            "families": {"Gemini": {"label": "Gemini", "fraction": 0.50, "reset": reset_5h, "window": "5h", "updated": now}},
            "history": [
                {"ts": int(now - 900), "g": 0.80, "gr": int(reset_5h), "gw": "5h"},
                {"ts": int(now - 450), "g": 0.65, "gr": int(reset_5h), "gw": "5h"},
                {"ts": int(now), "g": 0.50, "gr": int(reset_5h), "gw": "5h"},
            ],
        }
        ep_valid = effective_pool(acct_valid, now)
        burn_valid = compute_burn(acct_valid, ep_valid, now)
        self.assertIsNotNone(burn_valid)
        assert burn_valid is not None
        self.assertGreater(burn_valid["rate_per_hour"], 0.5)
        self.assertLessEqual(burn_valid["rate_per_hour"], 0.95)
        self.assertIsNotNone(burn_valid["eta_deplete_ms"])

    def test_snapshot_prefers_5h_cooldown_for_next_reset(self) -> None:
        now = 1_800_000_000.0
        st = default_state()
        st["current"] = "locked@example.com"
        st["connected"] = True
        st["accounts"]["locked@example.com"] = {
            "email": "locked@example.com",
            "first_seen": now - 2000,
            "last_seen": now - 10,
            "families": {"Gemini": {"label": "Gemini", "fraction": 0.76, "reset": now + 3600, "window": "5h", "updated": now - 10}},
            "weekly_info": {"fraction": 0.0, "reset": now + 4 * 86400, "updated": now - 10},
        }
        st["accounts"]["cooling@example.com"] = {
            "email": "cooling@example.com",
            "first_seen": now - 1000,
            "last_seen": now - 60,
            "families": {"Gemini": {"label": "Gemini", "fraction": 0.0, "reset": now + 5400, "window": "5h", "updated": now - 60}},
            "weekly_info": {"fraction": 0.72, "reset": now + 6 * 86400, "updated": now - 60},
        }
        snap = get_snapshot(st, now=now)
        self.assertEqual(snap["fleet"]["week_locked_accounts"], 1)
        self.assertEqual(snap["fleet"]["next_reset"]["email"], "cooling@example.com")
        self.assertFalse(snap["fleet"]["next_reset"]["is_weekly"])
        self.assertIn("locked@example.com：5h 0%", summary_text(snap))

    def test_sub_one_percent_5h_is_exhausted_and_low_is_ready(self) -> None:
        now = 1_800_000_000.0
        st = default_state()
        st["current"] = "sub1@example.com"
        st["connected"] = True
        st["accounts"]["sub1@example.com"] = {
            "email": "sub1@example.com",
            "first_seen": now - 2000,
            "last_seen": now - 10,
            "families": {"Gemini": {"label": "Gemini", "fraction": 0.0066, "reset": now + 3600, "window": "5h", "updated": now - 10}},
            "weekly_info": {"fraction": 0.75, "reset": now + 5 * 86400, "updated": now - 10},
        }
        st["accounts"]["exact1@example.com"] = {
            "email": "exact1@example.com",
            "first_seen": now - 1500,
            "last_seen": now - 20,
            "families": {"Gemini": {"label": "Gemini", "fraction": 0.01, "reset": now + 5400, "window": "5h", "updated": now - 20}},
            "weekly_info": {"fraction": 0.80, "reset": now + 5 * 86400, "updated": now - 20},
        }
        st["accounts"]["low15@example.com"] = {
            "email": "low15@example.com",
            "first_seen": now - 1000,
            "last_seen": now - 30,
            "families": {"Gemini": {"label": "Gemini", "fraction": 0.15, "reset": now + 7200, "window": "5h", "updated": now - 30}},
            "weekly_info": {"fraction": 0.85, "reset": now + 5 * 86400, "updated": now - 30},
        }
        snap = get_snapshot(st, now=now)
        by_email = {a["email"]: a for a in snap["accounts"]}
        self.assertEqual(by_email["sub1@example.com"]["status"], "exhausted")
        self.assertEqual(by_email["exact1@example.com"]["status"], "exhausted")
        self.assertEqual(by_email["low15@example.com"]["status"], "low")
        self.assertIsNone(by_email["sub1@example.com"]["pools"]["gemini"]["burn"])
        self.assertEqual(snap["fleet"]["ready_accounts"], 1)
        self.assertEqual(snap["fleet"]["recommended"]["email"], "low15@example.com")


if __name__ == "__main__":
    unittest.main()
