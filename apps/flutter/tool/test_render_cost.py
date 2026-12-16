import json
import tempfile
import unittest
from pathlib import Path

import render_cost as study

CANDIDATE = "b" * 40


def complete_trace():
    common = {"format": "ggtts-read-timing/1", "read_id": "r0"}
    return [json.dumps(common | event) for event in (
        dict(ev="read_start", origin="read_start", offset_ms=0),
        dict(ev="piece_delivery", piece_id="0", order=0, frames=1, offset_ms=5,
             stop="eos", sample_rate=24000, delivered_samples=2400,
             ranges=[dict(kind="retained", start=0, end=2400)]),
        dict(ev="read_end", status="completed", delivered_samples=2400, generation_ms=15),
    )]


def rows(document):
    clock = 100
    for job in document["jobs"]:
        arm = job["build"]
        metadata = {
            "source_commit": document["builds"][arm],
            "app_sha256": ("a" if arm == "A" else "b") * 64,
            "native_sha256": ("c" if arm == "A" else "d") * 64,
            "model_sha256": "e" * 64, "settings_sha256": "f" * 64,
            "os": "Android 16", "abi": "arm64-v8a", "build_mode": "debug",
            "display": "folded", "power": "battery", "cooling_timeout": False,
            "battery_start_c": 30, "battery_end_c": 31,
            "processor_start_c": 31, "processor_end_c": 32,
        }
        reads = []
        for label in job["labels"]:
            clock += 100
            reads.append({
                "label": label, "job": job["id"], "mode": job["mode"],
                "renderer": study.RENDERER, "voice": "hk_voice_343",
                "ordinary": True, "ended": "completed", "has_timing_error": False,
                "resident": job["state"] == "resident",
                "trace_requested": job["mode"] != "off",
                "trace": complete_trace() if job["mode"] != "off" else [],
                "chart_paints": int(job["mode"] == "visible"),
                "audio_ms": 100, "render_wait_ms": 20 if arm == "A" else 40,
                "first_handoff_ms": 10, "gap_count": 0, "gap_ms": 0, "worst_gap_ms": 0,
                "started_epoch_ms": clock, "ended_epoch_ms": clock + 1,
            })
        yield {"job": job["id"], "metadata": metadata, "reads": reads, "flow_passed": True}


class RenderCostTest(unittest.TestCase):
    def test_pilot_and_full_gate(self):
        pilot = study.plan(1060, True, CANDIDATE)
        results = study.compare(pilot, list(rows(pilot)))
        self.assertTrue(results["pilot_go"])
        self.assertEqual(len(pilot["jobs"]), 18)
        self.assertEqual(results["blocks"][0]["contrasts"]["render_rtf"]["verdict"], "inconclusive")
        with tempfile.TemporaryDirectory() as temp:
            out = Path(temp) / "full.json"
            study.save(out, study.plan(1060, False, CANDIDATE))
            self.assertEqual(len(study.read_json(out)["jobs"]), 72)

    def test_full_order_and_first_reverse_pair(self):
        document = study.plan(1060, False, CANDIDATE)
        first = document["jobs"][2:6]
        self.assertEqual([j["build"] for j in first], list("ABBA"))
        self.assertEqual(first[0]["labels"], first[-1]["labels"][::-1])
        self.assertEqual(len(first[0]["labels"]), 24)
        self.assertEqual(study.runtime_input(document, first[0]["id"])["ladder"][0]["label"],
                         first[0]["labels"][0])
        with self.assertRaisesRegex(ValueError, "cold jobs"):
            study.runtime_input(document, next(j["id"] for j in document["jobs"] if j["state"] == "cold"))

    def test_partial_unmatched_and_actual_measurement(self):
        pilot = study.plan(1060, True, CANDIDATE)
        receipts = list(rows(pilot))
        receipts[0]["reads"][0]["trace"] = ["bad flag"]
        receipts[1]["metadata"]["app_sha256"] = "b" * 64
        receipts.pop()
        result = study.compare(pilot, receipts)
        self.assertFalse(result["pilot_go"])
        reasons = [reason for block in result["blocks"] for reason in block["errors"]]
        self.assertTrue(any("trace mismatch" in reason for reason in reasons))
        self.assertTrue(any("APK or native hash" in reason for reason in reasons))
        self.assertTrue(any("incomplete" in reason for reason in reasons))

    def test_complete_resident_group_exposes_aggregate_and_paired_values(self):
        document = study.plan(1060, False, CANDIDATE)
        document["jobs"] = [job for job in document["jobs"]
                            if job["state"] == "resident" and job["device"] == "fold5"]
        result = study.compare(document, list(rows(document)))
        block = result["blocks"][0]
        self.assertEqual(block["status"], "matched")
        self.assertEqual(block["contrasts"]["render_rtf"]["verdict"], "B-higher")
        self.assertEqual(block["aggregate"]["comparison-1"]["aggregate_render_rtf"], .4)
        self.assertIsNone(block["aggregate"]["comparison-1"]["aggregate_native_rtf"])
        self.assertEqual(result["blocks"][1]["aggregate"]["comparison-1"]["aggregate_native_rtf"], .15)
        self.assertEqual(len(result["mode_differences"]), 4)

    def test_control_floor_and_pair_direction(self):
        self.assertEqual(study.classify([10], [12], 7), "B-higher")
        self.assertEqual(study.classify([10], [12], 10), "within-control-or-disagrees")
        self.assertEqual(study.classify([10], [-12], 0), "within-control-or-disagrees")
        self.assertEqual(study.classify([10], [12], None), "inconclusive")

    def test_collector_preserves_valid_trace_and_reports_malformed_trace(self):
        document = study.plan(1060, True, CANDIDATE)
        job = next(j for j in document["jobs"] if j["mode"] == "hidden")
        trace = [
            json.dumps({"format":"ggtts-read-timing/1","ev":"read_start","read_id":"r0","origin":"read_start","offset_ms":0}),
            json.dumps({"format":"ggtts-read-timing/1","ev":"read_end","read_id":"r0","status":"completed","delivered_samples":0}),
        ]
        report = {"flows": [{"name":"size-ladder","passed":True,"reads":[
            {"label":job["labels"][0],"ended":"completed","cost":{"trace":trace}}
        ]}]}
        valid = study.collect(document, job["id"], report, {"private_note":"do not export"})
        self.assertEqual(valid["reads"][0]["trace"], trace)
        self.assertEqual(valid["metadata"], {})
        trace[0] = '{"origin":"/private/trace-sentinel",' + trace[0][1:]
        duplicate = study.collect(document, job["id"], report, {})
        self.assertNotIn("/private/trace-sentinel", json.dumps(duplicate))
        self.assertTrue(duplicate["reads"][0]["has_timing_error"])
        trace[0] = '{"user_text":"private"}'
        invalid = study.collect(document, job["id"], report, {})
        self.assertNotIn("trace", invalid["reads"][0])
        self.assertTrue(invalid["reads"][0]["has_timing_error"])

    def test_rejects_truncated_trace_and_private_receipt_values(self):
        document = study.plan(1060, True, CANDIDATE)
        receipts = list(rows(document))
        traced = next(r for r in receipts if r["reads"][0]["trace"])
        traced["reads"][0]["trace"] = traced["reads"][0]["trace"][-1:]
        self.assertFalse(study.compare(document, receipts)["pilot_go"])
        job = document["jobs"][0]
        private = "/private/sentinel"
        report = {"flows": [{"name": "size-ladder", "passed": True, "reads": [
            {"label": job["labels"][0], "ended": private, "started_epoch_ms": private,
             "cost": {"mode": private, "job": private, "voice": private, "gap_ms": private}}
        ]}]}
        sidecar = {"display": private, "source_commit": private,
                   "occupancy": [{"label": private, "graph": private, "clock": private,
                                  "row_epoch": private, "deadline_ms": private}]}
        receipt = study.collect(document, job["id"], report, sidecar)
        self.assertNotIn(private, json.dumps(receipt))
        self.assertEqual(receipt["reads"][0]["ended"], "failed")

    def test_occupancy_groups_and_never_adds_concurrent_graphs(self):
        receipt = {
            "job": "B", "reads": [{"label": "p1"}, {"label": "p2"}],
            "metadata": {"cost_control_p90_ms": 2, "occupancy": [], "occupancy_evidence_sha256": "f" * 64},
        }
        for label in ("p1", "p2"):
            for graph in ("talker", "predictor"):
                receipt["metadata"]["occupancy"].append(dict(
                    graph=graph, clock="verified_render_origin", live_rows=1, capacity_rows=4,
                    start_ms=0, end_ms=10, deadline_ms=5, label=label, row_epoch=0,
                ))
        receipt["metadata"]["occupancy"].append(receipt["metadata"]["occupancy"][0])
        result = study.occupancy_report([receipt, dict(receipt, job="B2")])
        self.assertEqual(result["excluded"], 2)
        self.assertEqual([g["elapsed_ms"] for g in result["groups"]], [40, 40])
        self.assertEqual(result["decision"], "one-live-row experiment supported")
        self.assertEqual(study.occupancy_report([])["decision"], "inconclusive")


if __name__ == "__main__":
    unittest.main()
