"""Unit tests for Antigravity Language Server status parsing."""
from __future__ import annotations

import os
import sys
import unittest
from datetime import datetime, timezone

SCRIPTS_DIR = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "scripts"))
if SCRIPTS_DIR not in sys.path:
    sys.path.insert(0, SCRIPTS_DIR)

from quota_matrix.constants import is_gemini_label  # noqa: E402
from quota_matrix.ls_client import LoggedOutError, parse_status  # noqa: E402


def _iso(epoch: float) -> str:
    return datetime.fromtimestamp(epoch, tz=timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def _sample_payload(now: float, frac_5h: float, frac_wk: float) -> dict:
    h5_rst = _iso(now + 4 * 3600 + 30 * 60)
    wk_rst = _iso(now + 4 * 86400 + 18 * 3600)
    return {
        "userStatus": {
            "email": "alpha_tester@example.com",
            "name": "Alpha",
            "cascadeModelConfigData": {
                "clientModelConfigs": [
                    {"label": "Gemini 3.0 Pro (High)", "quotaInfo": {"remainingFraction": frac_5h, "resetTime": h5_rst}},
                    {"label": "Claude 4 Sonnet", "quotaInfo": {"remainingFraction": 0.99, "resetTime": wk_rst}},
                ]
            },
        },
        "_quotaSummary": {
            "response": {
                "groups": [
                    {
                        "displayName": "Gemini Models",
                        "buckets": [
                            {"bucketId": "gemini-5h", "window": "5h", "remainingFraction": frac_5h, "resetTime": h5_rst},
                            {"bucketId": "gemini-weekly", "window": "weekly", "remainingFraction": frac_wk, "resetTime": wk_rst},
                        ],
                    }
                ]
            }
        },
    }


class TestLsParser(unittest.TestCase):
    """Verify GetUserStatus + RetrieveUserQuotaSummary merging and model filtering."""

    def test_logged_out_raises(self) -> None:
        with self.assertRaises(LoggedOutError):
            parse_status({"userStatus": {}})

    def test_weekly_zero_zeroes_5h_and_filters_non_gemini(self) -> None:
        now = 1_800_000_000.0
        parsed = parse_status(_sample_payload(now, frac_5h=0.76, frac_wk=0.0), now=now)
        self.assertEqual(list(parsed["families"].keys()), ["Gemini 3.0 Pro"])
        fam = parsed["families"]["Gemini 3.0 Pro"]
        self.assertEqual(fam["fraction"], 0.0)
        self.assertEqual(fam["window"], "weekly")

    def test_weekly_threshold_5pct_zeroes_5h(self) -> None:
        now = 1_800_000_000.0
        parsed = parse_status(_sample_payload(now, frac_5h=0.82, frac_wk=0.05), now=now)
        fam = parsed["families"]["Gemini 3.0 Pro"]
        self.assertEqual(fam["fraction"], 0.0)
        self.assertEqual(fam["window"], "weekly")

    def test_healthy_weekly_preserves_5h_bucket(self) -> None:
        now = 1_800_000_000.0
        parsed = parse_status(_sample_payload(now, frac_5h=0.42, frac_wk=0.75), now=now)
        fam = parsed["families"]["Gemini 3.0 Pro"]
        self.assertAlmostEqual(fam["fraction"], 0.42, places=4)
        self.assertEqual(fam["window"], "5h")

    def test_is_gemini_label(self) -> None:
        self.assertTrue(is_gemini_label("Gemini 3.0 Flash"))
        self.assertTrue(is_gemini_label("orchestrator-fast"))
        self.assertFalse(is_gemini_label("Claude Opus"))


if __name__ == "__main__":
    unittest.main()
