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
    UNATTRIBUTED_KEY,
    _smooth_series,
    attribute_conv_info,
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

    def test_later_hook_cid_never_steals_earlier_active_span_tokens(self) -> None:
        now = 1_800_000_000.0
        st = default_state()
        st["current"] = "purple@example.com"
        t_green_start = int(now - 7200)
        t_green_end = int(now - 5400)
        t_purple_start = int(now - 1800)
        t_purple_end = int(now - 600)
        st["spans"] = [
            {"email": "green@example.com", "start": t_green_start, "end": t_green_end},
            {"email": "purple@example.com", "start": t_purple_start, "end": t_purple_end},
        ]
        st["accounts"]["green@example.com"] = {"email": "green@example.com", "first_seen": now - 9000}
        st["accounts"]["purple@example.com"] = {"email": "purple@example.com", "first_seen": now - 8000}
        st["conv_accounts"] = {
            "cid-long": [[t_purple_start, t_purple_end, "purple@example.com"]],
        }
        spans = build_account_spans(st)

        acct_green, src_green = attribute_conv_info("cid-long", t_green_start + 600, st, spans)
        self.assertEqual(acct_green, "green@example.com")
        self.assertEqual(src_green, "timestamp_span")

        acct_purple, src_purple = attribute_conv_info("cid-long", t_purple_start + 300, st, spans)
        self.assertEqual(acct_purple, "purple@example.com")
        self.assertEqual(src_purple, "hook_cid")

        acct_old, src_old = attribute_conv_info("cid-long", int(now - 5 * 86400), st, spans)
        self.assertEqual(acct_old, UNATTRIBUTED_KEY)
        self.assertEqual(src_old, "unattributed")

    def test_bucket_anomalies_diag_notes_and_sorted_causes_list(self) -> None:
        import json
        from datetime import datetime, timezone
        from quota_matrix.constants import TRANSCRIPT_ROOTS_ENV

        now = 1_800_000_000.0
        base_ts = int(now - 900) // 600 * 600 + 60
        def iso(t: float) -> str:
            return datetime.fromtimestamp(t, tz=timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")

        with tempfile.TemporaryDirectory(prefix="qm_roots_") as root_dir:
            for cid, prompt, dt_miss, cause_mode in (
                ("conv-alpha-1111", "第一对话测试问题", 180, "cold"),
                ("conv-beta-2222", "第二对话测试问题", 200, "cold"),
            ):
                log_dir = os.path.join(root_dir, "brain", cid, ".system_generated", "logs")
                os.makedirs(log_dir, exist_ok=True)
                lines = [
                    {"step_index": 0, "type": "USER_INPUT", "created_at": iso(base_ts), "content": f"<USER_REQUEST> {prompt} </USER_REQUEST>"},
                    {"step_index": 1, "type": "PLANNER_RESPONSE", "created_at": iso(base_ts + 2), "model": "gemini-4-hydrogen-xhigh", "input_tokens": 120_000, "cache_read_tokens": 0, "output_tokens": 300},
                    {"step_index": 2, "type": "PLANNER_RESPONSE", "created_at": iso(base_ts + 10), "model": "gemini-4-hydrogen-xhigh", "input_tokens": 2_000, "cache_read_tokens": 120_000, "output_tokens": 300},
                    {"step_index": 3, "type": "USER_INPUT", "created_at": iso(base_ts + dt_miss), "content": f"<USER_REQUEST> {prompt} 续问 </USER_REQUEST>"},
                    {"step_index": 4, "type": "PLANNER_RESPONSE", "created_at": iso(base_ts + dt_miss + 1), "model": "gemini-4-hydrogen-xhigh", "input_tokens": 126_000, "cache_read_tokens": 0, "output_tokens": 400},
                ]
                with open(os.path.join(log_dir, "transcript.jsonl"), "w", encoding="utf-8") as f:
                    for obj in lines:
                        f.write(json.dumps(obj, ensure_ascii=False) + "\n")

            st = default_state()
            st["current"] = "alpha@example.com"
            st["accounts"]["alpha@example.com"] = {"email": "alpha@example.com", "first_seen": now - 7200}
            st["spans"] = [{"email": "alpha@example.com", "start": int(now - 3600), "end": int(now)}]

            old_roots = os.environ.get(TRANSCRIPT_ROOTS_ENV)
            os.environ[TRANSCRIPT_ROOTS_ENV] = root_dir
            try:
                tl = build_usage_timeline(st, scope="alpha@example.com", metric="tokens", token_unit="fresh", range_key="1h", now=now)
            finally:
                if old_roots is None:
                    os.environ.pop(TRANSCRIPT_ROOTS_ENV, None)
                else:
                    os.environ[TRANSCRIPT_ROOTS_ENV] = old_roots

        anom_buckets = [b for b in tl["buckets"] if b.get("anomalies")]
        self.assertGreaterEqual(len(anom_buckets), 1)
        target_b = anom_buckets[0]
        self.assertEqual(len(target_b["anomalies"]), 2)
        self.assertTrue(any("同窗 2 个对话" in nt for nt in target_b.get("diag_notes") or []))
        self.assertEqual(target_b["causes"][0]["cause"], "cold_reload")
        self.assertTrue(any("续问" in ev["prompt"] for ev in target_b["anomalies"]))
        self.assertEqual(tl["summary"]["causes_list"][0]["cause"], "cold_reload")

    def test_account_switch_detected_on_cross_account_cold_reload(self) -> None:
        import json
        from datetime import datetime, timezone
        from quota_matrix.constants import TRANSCRIPT_ROOTS_ENV

        now = 1_800_000_000.0
        base_ts = int(now - 900) // 600 * 600 + 60
        def iso(t: float) -> str:
            return datetime.fromtimestamp(t, tz=timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")

        with tempfile.TemporaryDirectory(prefix="qm_sw_") as root_dir:
            log_dir = os.path.join(root_dir, "brain", "conv-switch-1", ".system_generated", "logs")
            os.makedirs(log_dir, exist_ok=True)
            lines = [
                {"step_index": 0, "type": "USER_INPUT", "created_at": iso(base_ts), "content": "<USER_REQUEST> 初始化 </USER_REQUEST>"},
                {"step_index": 1, "type": "PLANNER_RESPONSE", "created_at": iso(base_ts + 2), "model": "gemini-4-hydrogen-xhigh", "input_tokens": 120_000, "cache_read_tokens": 0, "output_tokens": 200},
                {"step_index": 2, "type": "PLANNER_RESPONSE", "created_at": iso(base_ts + 10), "model": "gemini-4-hydrogen-xhigh", "input_tokens": 2_000, "cache_read_tokens": 120_000, "output_tokens": 200},
                {"step_index": 3, "type": "USER_INPUT", "created_at": iso(base_ts + 150), "content": "<USER_REQUEST> 换号后继续 </USER_REQUEST>"},
                {"step_index": 4, "type": "PLANNER_RESPONSE", "created_at": iso(base_ts + 152), "model": "gemini-4-hydrogen-xhigh", "input_tokens": 126_000, "cache_read_tokens": 0, "output_tokens": 200},
            ]
            with open(os.path.join(log_dir, "transcript.jsonl"), "w", encoding="utf-8") as f:
                for obj in lines:
                    f.write(json.dumps(obj, ensure_ascii=False) + "\n")

            st = default_state()
            st["current"] = "beta@example.com"
            st["accounts"]["alpha@example.com"] = {"email": "alpha@example.com", "first_seen": now - 7200}
            st["accounts"]["beta@example.com"] = {"email": "beta@example.com", "first_seen": now - 7000}
            st["spans"] = [
                {"email": "alpha@example.com", "start": int(base_ts - 600), "end": int(base_ts + 90)},
                {"email": "beta@example.com", "start": int(base_ts + 110), "end": int(now)},
            ]

            old_roots = os.environ.get(TRANSCRIPT_ROOTS_ENV)
            os.environ[TRANSCRIPT_ROOTS_ENV] = root_dir
            try:
                tl = build_usage_timeline(st, scope="all", metric="tokens", token_unit="fresh", range_key="1h", now=now)
            finally:
                if old_roots is None:
                    os.environ.pop(TRANSCRIPT_ROOTS_ENV, None)
                else:
                    os.environ[TRANSCRIPT_ROOTS_ENV] = old_roots

        anom_buckets = [b for b in tl["buckets"] if b.get("anomalies")]
        self.assertEqual(len(anom_buckets), 1)
        ev = anom_buckets[0]["anomalies"][0]
        self.assertEqual(ev["switch_from"], "alpha@example.com")
        self.assertEqual(ev["switch_to"], "beta@example.com")
        self.assertTrue(any("切换账号" in nt for nt in anom_buckets[0].get("diag_notes") or []))


if __name__ == "__main__":
    unittest.main()
