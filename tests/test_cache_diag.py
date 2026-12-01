"""Comprehensive unit tests for step-level cache diagnostics, daily breakdown, and prompt forensics."""
from __future__ import annotations

import json
import os
import sys
import tempfile
import unittest
from datetime import datetime

SCRIPTS_DIR = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "scripts"))
if SCRIPTS_DIR not in sys.path:
    sys.path.insert(0, SCRIPTS_DIR)

import quota_core as qc  # noqa: E402
from quota_matrix.cache_diag import analyze_transcript_file, extract_user_request_text  # noqa: E402
from quota_matrix.constants import DATA_DIR_ENV, TRANSCRIPT_ROOTS_ENV  # noqa: E402


def _iso(ts: float) -> str:
    return datetime.fromtimestamp(ts).astimezone().isoformat()


def _write_transcript(root: str, cid: str, events: list[dict[str, object]]) -> str:
    log_dir = os.path.join(root, "brain", cid, ".system_generated", "logs")
    os.makedirs(log_dir, exist_ok=True)
    path = os.path.join(log_dir, "transcript.jsonl")
    with open(path, "w", encoding="utf-8") as f:
        for ev in events:
            f.write(json.dumps(ev, ensure_ascii=False) + "\n")
    return path


class TestCacheDiagnostics(unittest.TestCase):
    """Test theoretical curve baseline, root causes, daily aggregation, and attribution."""

    def setUp(self) -> None:
        self._data_tmp = tempfile.TemporaryDirectory(prefix="qm_cd_data_")
        self._root_tmp = tempfile.TemporaryDirectory(prefix="qm_cd_root_")
        self._old_data = os.environ.get(DATA_DIR_ENV)
        self._old_roots = os.environ.get(TRANSCRIPT_ROOTS_ENV)
        os.environ[DATA_DIR_ENV] = self._data_tmp.name
        os.environ[TRANSCRIPT_ROOTS_ENV] = self._root_tmp.name

    def tearDown(self) -> None:
        if self._old_data is None:
            os.environ.pop(DATA_DIR_ENV, None)
        else:
            os.environ[DATA_DIR_ENV] = self._old_data
        if self._old_roots is None:
            os.environ.pop(TRANSCRIPT_ROOTS_ENV, None)
        else:
            os.environ[TRANSCRIPT_ROOTS_ENV] = self._old_roots
        self._data_tmp.cleanup()
        self._root_tmp.cleanup()

    def test_healthy_large_prompt_growth_yields_zero_waste(self) -> None:
        base_ts = 1796112000.0  # 2026-12-01 mid-day
        fp = _write_transcript(
            self._root_tmp.name,
            "conv_healthy",
            [
                {
                    "type": "USER_INPUT",
                    "created_at": _iso(base_ts),
                    "content": "<USER_REQUEST>Analyze repository module</USER_REQUEST>",
                },
                {
                    "type": "PLANNER_RESPONSE",
                    "created_at": _iso(base_ts + 5),
                    "model": "gemini-4-neon-high",
                    "input_tokens": 40000,
                    "cache_read_tokens": 0,
                    "output_tokens": 1200,
                },
                {
                    "type": "USER_INPUT",
                    "created_at": _iso(base_ts + 25),
                    "content": "<USER_REQUEST>Now inspect large 20k pasted schema diff</USER_REQUEST>",
                },
                {
                    "type": "PLANNER_RESPONSE",
                    "created_at": _iso(base_ts + 30),
                    "model": "gemini-4-neon-high",
                    "input_tokens": 21200,
                    "cache_read_tokens": 38800,
                    "output_tokens": 1400,
                },
            ],
        )
        res = analyze_transcript_file(fp, base_ts + 30, collect_steps=True)
        sm = res["summary"]
        self.assertEqual(sm["waste_in"], 0)
        self.assertEqual(sm["waste_usd_m"], 0)
        self.assertEqual(sm["theo_usd_m"], sm["act_usd_m"])
        self.assertEqual(sm["theo_in"] + sm["theo_ca"], sm["in"] + sm["ca"])

    def test_orchestrator_model_switch_flags_waste_spike_and_invariant(self) -> None:
        base_ts = 1796112000.0
        fp = _write_transcript(
            self._root_tmp.name,
            "conv_orch_switch",
            [
                {
                    "type": "USER_INPUT",
                    "created_at": _iso(base_ts),
                    "content": "<USER_REQUEST>Initial codebase check</USER_REQUEST>",
                },
                {
                    "type": "PLANNER_RESPONSE",
                    "created_at": _iso(base_ts + 4),
                    "model": "gemini-4-neon",
                    "input_tokens": 78000,
                    "cache_read_tokens": 0,
                    "output_tokens": 800,
                },
                {
                    "type": "PLANNER_RESPONSE",
                    "created_at": _iso(base_ts + 12),
                    "model": "gemini-4-neon",
                    "input_tokens": 1500,
                    "cache_read_tokens": 78500,
                    "output_tokens": 900,
                },
                {
                    "type": "PLANNER_RESPONSE",
                    "created_at": _iso(base_ts + 20),
                    "model": "gemini-4-neon",
                    "input_tokens": 1200,
                    "cache_read_tokens": 79800,
                    "output_tokens": 850,
                },
                {
                    "type": "USER_INPUT",
                    "created_at": _iso(base_ts + 30),
                    "content": "<USER_REQUEST>Run cross-model orchestration step</USER_REQUEST>",
                },
                {
                    "type": "PLANNER_RESPONSE",
                    "created_at": _iso(base_ts + 35),
                    "model": "claude-sonnet-5-5",
                    "input_tokens": 82500,
                    "cache_read_tokens": 0,
                    "output_tokens": 1000,
                },
            ],
        )
        res = analyze_transcript_file(fp, base_ts + 35, pricing_mode="promo", now=base_ts + 35, collect_steps=True)
        sm = res["summary"]
        self.assertGreater(sm["waste_in"], 75000)
        self.assertGreater(sm["waste_usd_m"], 0)
        self.assertEqual(sm["primary_cause"], "model_switch")
        self.assertEqual(sm["act_usd_m"], sm["theo_usd_m"] + sm["waste_usd_m"])
        self.assertEqual(sm["in"], sm["theo_in"] + sm["waste_in"])
        self.assertTrue(res["steps"][-1]["is_spike"])
        self.assertGreaterEqual(res["steps"][-1]["mult"], 1.8)

    def test_compaction_and_ttl_300_vs_3600_modes(self) -> None:
        base_ts = 1796112000.0
        fp = _write_transcript(
            self._root_tmp.name,
            "conv_ttl_compact",
            [
                {
                    "type": "PLANNER_RESPONSE",
                    "created_at": _iso(base_ts),
                    "model": "gemini-4-neon",
                    "input_tokens": 100000,
                    "cache_read_tokens": 0,
                    "output_tokens": 500,
                },
                # 600s idle pause then cache evicted on same context size
                {
                    "type": "PLANNER_RESPONSE",
                    "created_at": _iso(base_ts + 600),
                    "model": "gemini-4-neon",
                    "input_tokens": 101000,
                    "cache_read_tokens": 0,
                    "output_tokens": 500,
                },
                # Compaction checkpoint drops context down cleanly
                {"type": "CHECKPOINT", "created_at": _iso(base_ts + 610), "content": "# Resuming from a compaction"},
                {
                    "type": "PLANNER_RESPONSE",
                    "created_at": _iso(base_ts + 615),
                    "model": "gemini-4-neon",
                    "input_tokens": 24000,
                    "cache_read_tokens": 0,
                    "output_tokens": 400,
                },
            ],
        )
        res_strict = analyze_transcript_file(fp, base_ts + 615, max_ttl_sec=300)
        self.assertEqual(res_strict["summary"]["waste_in"], 0)

        res_warn = analyze_transcript_file(fp, base_ts + 615, max_ttl_sec=3600, collect_steps=True)
        self.assertGreater(res_warn["summary"]["waste_in"], 90000)
        self.assertEqual(res_warn["summary"]["primary_cause"], "idle_ttl_300s")
        self.assertEqual(res_warn["steps"][-1]["waste_in"], 0)
        self.assertTrue(res_warn["steps"][-1]["is_reset"])

    def test_boundary_cut_and_cold_reload_causes(self) -> None:
        base_ts = 1796112000.0
        fp_b = _write_transcript(
            self._root_tmp.name,
            "conv_boundary",
            [
                {
                    "type": "PLANNER_RESPONSE",
                    "created_at": _iso(base_ts),
                    "model": "gemini-4-neon",
                    "input_tokens": 90000,
                    "cache_read_tokens": 0,
                    "output_tokens": 300,
                },
                {
                    "type": "PLANNER_RESPONSE",
                    "created_at": _iso(base_ts + 12),
                    "model": "gemini-4-neon",
                    "input_tokens": 16000,
                    "cache_read_tokens": 74000,
                    "output_tokens": 300,
                },
            ],
        )
        res_b = analyze_transcript_file(fp_b, base_ts + 12)
        self.assertEqual(res_b["summary"]["primary_cause"], "boundary_cut")

        fp_c = _write_transcript(
            self._root_tmp.name,
            "conv_cold",
            [
                {
                    "type": "PLANNER_RESPONSE",
                    "created_at": _iso(base_ts),
                    "model": "gemini-4-neon",
                    "input_tokens": 2000,
                    "cache_read_tokens": 78000,
                    "output_tokens": 300,
                },
                {
                    "type": "PLANNER_RESPONSE",
                    "created_at": _iso(base_ts + 15),
                    "model": "gemini-4-neon",
                    "input_tokens": 78000,
                    "cache_read_tokens": 2000,
                    "output_tokens": 300,
                },
            ],
        )
        res_c = analyze_transcript_file(fp_c, base_ts + 15)
        self.assertEqual(res_c["summary"]["primary_cause"], "cold_reload")

    def test_pricing_cutoff_promo_vs_standard(self) -> None:
        ts_dec1 = datetime(2026, 12, 1, 14, 0, 0).timestamp()
        ts_dec2 = datetime(2026, 12, 2, 10, 0, 0).timestamp()
        fp = _write_transcript(
            self._root_tmp.name,
            "conv_carbon",
            [
                {
                    "type": "PLANNER_RESPONSE",
                    "created_at": _iso(ts_dec1),
                    "model": "gemini-4-carbon",
                    "input_tokens": 500000,
                    "cache_read_tokens": 500000,
                    "output_tokens": 10000,
                }
            ],
        )
        res_promo = analyze_transcript_file(fp, ts_dec1, pricing_mode="auto", now=ts_dec1)
        res_std = analyze_transcript_file(fp, ts_dec1, pricing_mode="auto", now=ts_dec2)
        self.assertGreater(res_std["summary"]["act_usd_m"], res_promo["summary"]["act_usd_m"] * 1.5)

    def test_midday_attribution_override_and_prompt_extraction(self) -> None:
        now = datetime(2026, 12, 1, 16, 0, 0).timestamp()
        _write_transcript(
            self._root_tmp.name,
            "conv_bound",
            [
                {
                    "type": "USER_INPUT",
                    "created_at": _iso(now - 600),
                    "content": (
                        "<CONTEXT_SUMMARY>old context</CONTEXT_SUMMARY>"
                        "<USER_REQUEST>Fix cache drift</USER_REQUEST>"
                    ),
                },
                {
                    "type": "PLANNER_RESPONSE",
                    "created_at": _iso(now - 590),
                    "model": "gemini-4-neon",
                    "input_tokens": 60000,
                    "cache_read_tokens": 0,
                    "output_tokens": 500,
                },
                {
                    "type": "PLANNER_RESPONSE",
                    "created_at": _iso(now - 580),
                    "model": "claude-sonnet-5-5",
                    "input_tokens": 61000,
                    "cache_read_tokens": 0,
                    "output_tokens": 600,
                },
            ],
        )
        _write_transcript(
            self._root_tmp.name,
            "conv_legacy_unattr",
            [
                {
                    "type": "USER_INPUT",
                    "created_at": _iso(now - 7200),
                    "content": "<USER_REQUEST>Old pre-hook conversation</USER_REQUEST>",
                },
                {
                    "type": "PLANNER_RESPONSE",
                    "created_at": _iso(now - 7190),
                    "model": "gemini-4-neon",
                    "input_tokens": 30000,
                    "cache_read_tokens": 0,
                    "output_tokens": 300,
                },
            ],
        )

        with qc.state_lock():
            st = qc.load_state()
            st["current"] = "alpha@example.com"
            st["accounts"] = {
                "alpha@example.com": {
                    "email": "alpha@example.com",
                    "first_seen": now - 1000,
                    "families": {},
                    "alias": "Alpha",
                },
                "beta@example.com": {
                    "email": "beta@example.com",
                    "first_seen": now - 900,
                    "families": {},
                    "alias": "Beta",
                },
            }
            # Bind conv_bound specifically to alpha even though timestamp fell under a beta span
            qc.record_conv_account_span(st, "conv_bound", "alpha@example.com", now - 585)
            st["spans"] = [{"email": "beta@example.com", "start": int(now - 700), "end": int(now - 500)}]
            qc.save_state(st)

        mat = qc.build_account_daily_matrix(qc.load_state(), days=7, now=now)
        by_key = {row["key"]: row for row in mat["accounts"]}
        self.assertGreater(by_key["alpha@example.com"]["totals"]["fresh"], 120000)
        self.assertEqual([u["cid"] for u in mat["unattributed_cids"]], ["conv_legacy_unattr"])

        # Claim legacy unattributed conversation onto beta@example.com
        res = qc.set_conversation_account(["conv_legacy_unattr"], "beta@example.com")
        self.assertEqual(res["updated"], 1)
        mat2 = qc.build_account_daily_matrix(qc.load_state(), days=7, now=now)
        by_key2 = {row["key"]: row for row in mat2["accounts"]}
        self.assertEqual(mat2["unattributed_cids"], [])
        self.assertGreater(by_key2["beta@example.com"]["totals"]["fresh"], 30000)

        # Dual curves & day granularity
        tl_day = qc.build_usage_timeline(
            qc.load_state(),
            scope="all",
            metric="tokens",
            token_unit="fresh",
            range_key="14d",
            granularity="day",
            now=now,
        )
        self.assertEqual(tl_day["granularity"], "day")
        self.assertEqual(len(tl_day["buckets"]), 14)
        self.assertGreater(tl_day["summary"]["waste_total"], 50000)
        self.assertGreater(tl_day["summary"]["total_spend"], tl_day["summary"]["theo_total"])

        # Gap leaderboard + exact prompt extraction
        gaps = qc.build_gap_leaderboard(qc.load_state(), scope="all", range_key="7d", now=now)
        self.assertEqual(gaps["conversations"][0]["cid"], "conv_bound")
        detail = qc.build_conversation_gap_detail("conv_bound", st=qc.load_state(), now=now)
        self.assertTrue(detail["found"])
        self.assertEqual(detail["account_key"], "alpha@example.com")
        self.assertEqual(detail["prompts"][0]["text"], "Fix cache drift")
        self.assertEqual(extract_user_request_text("<USER_REQUEST>  Hello\n  world </USER_REQUEST>"), "Hello world")


if __name__ == "__main__":
    unittest.main()
