"""Unit tests for token_log pricing helpers and timeline spend/rate aggregation."""
from __future__ import annotations

import os
import sys
import tempfile
import unittest
from unittest.mock import patch

SCRIPTS_DIR = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "scripts"))
if SCRIPTS_DIR not in sys.path:
    sys.path.insert(0, SCRIPTS_DIR)

from quota_matrix.constants import DATA_DIR_ENV, TIMELINE_RANGES  # noqa: E402
from quota_matrix.storage import default_state  # noqa: E402
from quota_matrix.timeline import (  # noqa: E402
    _smooth_series,
    attribute_timestamp,
    build_account_spans,
    build_usage_timeline,
)
from quota_matrix.token_log import calc_step_usd_micros, canonical_model_id  # noqa: E402


class TestTimeline(unittest.TestCase):
    """Verify multi-account span attribution, quota spend deltas, and token timeline buckets."""

    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory(prefix="qm_tl_")
        self._old_env = os.environ.get(DATA_DIR_ENV)
        os.environ[DATA_DIR_ENV] = self._tmp.name

    def tearDown(self) -> None:
        if self._old_env is None:
            os.environ.pop(DATA_DIR_ENV, None)
        else:
            os.environ[DATA_DIR_ENV] = self._old_env
        self._tmp.cleanup()

    def test_canonical_model_and_usd_micros(self) -> None:
        self.assertEqual(canonical_model_id("gemini-2.5-pro-high"), "gemini-2.5-pro")
        self.assertEqual(canonical_model_id("unknown"), "orchestrator-neon")
        cost = calc_step_usd_micros("gemini-2.5-pro", inp=1_000_000, ca=0, out=0)
        self.assertGreater(cost, 0)

    def test_span_attribution_and_quota_timeline(self) -> None:
        now = 1_800_000_000.0
        st = default_state()
        st["current"] = "alpha@example.com"
        st["spans"] = [{"email": "alpha@example.com", "start": int(now - 7200), "end": int(now)}]
        st["accounts"]["alpha@example.com"] = {
            "email": "alpha@example.com",
            "first_seen": now - 10000,
            "history": [
                {"ts": int(now - 5400), "g": 1.0, "gr": int(now + 12000), "gw": "5h"},
                {"ts": int(now - 3600), "g": 0.65, "gr": int(now + 12000), "gw": "5h"},
                {"ts": int(now - 1800), "g": 0.40, "gr": int(now + 12000), "gw": "5h"},
            ],
        }
        spans = build_account_spans(st)
        self.assertEqual(attribute_timestamp(int(now - 3600), spans), "alpha@example.com")

        tl_q = build_usage_timeline(st, scope="all", metric="quota", range_key="6h", now=now)
        self.assertEqual(tl_q["metric"], "quota")
        self.assertAlmostEqual(float(tl_q["summary"]["total_spend"]), 60.0, places=1)

        with patch("quota_matrix.timeline.load_minute_bins", return_value=[(int(now - 3600) // 60 * 60, 2, 1000, 500, 200, 3500)]):
            tl_t = build_usage_timeline(st, scope="alpha@example.com", metric="tokens", token_unit="fresh", range_key="24h", now=now)
        self.assertEqual(tl_t["summary"]["total_spend"], 1200)
        self.assertEqual(tl_t["summary"]["attributed_pct"], 100.0)
        self.assertEqual(tl_t["bucket_sec"], TIMELINE_RANGES["24h"][1])
        self.assertEqual(len(tl_t["buckets"]), TIMELINE_RANGES["24h"][0] // TIMELINE_RANGES["24h"][1])
        self.assertAlmostEqual(float(tl_t["summary"]["quota_spent_5h_pct"]), 60.0, places=1)
        self.assertAlmostEqual(float(tl_t["summary"]["tokens_per_full_cycle"]), 2000.0, places=0)
        self.assertGreater(float(tl_t["summary"]["cache_hit_pct"]), 0.0)
        self.assertIn("alpha@example.com", tl_t["quota_waterlines"])
        wl_segs = tl_t["quota_waterlines"]["alpha@example.com"]
        self.assertEqual(len(wl_segs), 1)
        self.assertAlmostEqual(wl_segs[0][0][1], 100.0, places=1)
        self.assertAlmostEqual(wl_segs[0][-1][1], 40.0, places=1)

    def test_high_res_gaussian_smoothing_preserves_long_idle_zeros(self) -> None:
        self.assertEqual(TIMELINE_RANGES["1h"], (3600, 60))
        self.assertEqual(TIMELINE_RANGES["24h"], (86400, 600))
        series = [0.0, 0.0, 0.0, 100.0, 0.0, 120.0, 0.0, 0.0, 0.0]
        smoothed = _smooth_series(series)
        # Extended idle runs remain strictly 0, while a brief 1-bucket pause bridges smoothly
        self.assertEqual(smoothed[0], 0.0)
        self.assertEqual(smoothed[1], 0.0)
        self.assertGreater(smoothed[4], 0.0)
        self.assertEqual(smoothed[7], 0.0)
        self.assertEqual(smoothed[8], 0.0)


if __name__ == "__main__":
    unittest.main()
