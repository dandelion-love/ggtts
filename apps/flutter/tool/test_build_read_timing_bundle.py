from __future__ import annotations

import argparse
import hashlib
import importlib.util
import json
import tempfile
import unittest
from pathlib import Path

MODULE = Path(__file__).with_name("build_read_timing_bundle.py")
SPEC = importlib.util.spec_from_file_location("read_timing_bundle", MODULE)
bundle = importlib.util.module_from_spec(SPEC)
assert SPEC.loader is not None
SPEC.loader.exec_module(bundle)

TRACE = """{"format":"ggtts-read-timing/1","ev":"read_start","read_id":"r0","origin":"read_start","offset_ms":0}
{"format":"ggtts-read-timing/1","ev":"read_end","read_id":"r0","status":"completed","delivered_samples":0,"generation_ms":120}
"""


class BundleBuildTest(unittest.TestCase):

    def test_privacy_allowlists_reject_unknown_trace_snapshot_and_run_fields(self):
        with self.assertRaisesRegex(SystemExit, "unsupported fields"):
            bundle.validate_trace((TRACE.splitlines()[0][:-1] + ',"user_text":"private"}\n' + TRACE.splitlines()[1] + "\n").encode(), "privacy")
        snapshot = {
            "format": "ggtts-read-timeline/1", "read_id": "r0", "clock_origin": "read_start",
            "completion": "completed", "presentation": "unknown", "generation_ms": 120,
            "retained_audio_ms": 0, "retained_rtf": None, "legacy_rtf": 0.73,
            "estimated_retained_sample_ms": None, "pieces": [],
            "app_clock_origin": "read_tap",
            "app_clock_ms": {"tap": 0, "model_ready": 34, "first_software_callback": 7464},
            "device_serial": "private",
        }
        with self.assertRaisesRegex(SystemExit, "unsupported fields"):
            bundle.validate_snapshot(snapshot, "privacy")
        with self.assertRaisesRegex(SystemExit, "unsupported fields"):
            bundle._validate_run_values({"device_serial": "private"})

    def test_optional_aggregate_generation_time_is_validated(self):
        self.assertEqual(bundle.validate_trace(TRACE.encode(), "generation" )["completion"], "completed")
        invalid = TRACE.replace('"generation_ms":120', '"generation_ms":-1')
        with self.assertRaises(SystemExit):
            bundle.validate_trace(invalid.encode(), "bad-generation")
        misplaced = TRACE.replace('"ev":"read_start"', '"ev":"read_start","generation_ms":120')
        with self.assertRaises(SystemExit):
            bundle.validate_trace(misplaced.encode(), "misplaced-generation")

    def test_failed_attempt_without_live_report_is_indexed_unavailable(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            run_dir = root / "failed-run"
            run_dir.mkdir()
            profile = json.loads(bundle.PROFILE.read_text(encoding="utf-8"))
            profile_path = bundle.PROFILE
            host = {
                "phone": {"serial": "SECRET-SERIAL", "model": "fixture-phone"},
                "commit": None,
                "native": {},
                "timeouts": {"whole_run_limit_seconds": 60},
                "flows": [{"name": "live-benchmark", "passed": False, "error": "timed out"}],
                "passed": False,
            }
            (run_dir / "report.json").write_text(json.dumps(host), encoding="utf-8")
            out = root / "bundle"
            args = argparse.Namespace(
                profile=str(profile_path),
                out=str(out),
                run=[("fold5", "timeout-1", str(run_dir))],
            )
            self.assertEqual(bundle.build(args), 0)
            manifest = json.loads((out / "manifest.json").read_text(encoding="utf-8"))
            self.assertEqual(manifest["runs"][0]["run_completion"], "incomplete")
            self.assertFalse(manifest["runs"][0]["metadata_complete"])
            self.assertTrue(manifest["runs"][0]["report_unavailable"])
            self.assertEqual(len(manifest["reads"]), len(profile["texts"]))
            self.assertTrue(all(row["completion"] == "missing" for row in manifest["reads"]))
            self.assertTrue(all(row["replay_status"] == "unavailable" for row in manifest["reads"]))
            self.assertTrue(all(row["trace_status"] == "not_recorded" for row in manifest["reads"]))
            self.assertTrue(all("trace_file" not in row for row in manifest["reads"]))

    def test_measured_run_outputs_hash_pinned_bundle_without_private_data(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            run_dir = root / "run"
            run_dir.mkdir()
            profile = json.loads(bundle.PROFILE.read_text(encoding="utf-8"))
            profile_path = bundle.PROFILE
            fixture_id = profile["texts"][0]["id"]
            options = {
                "selected_model": "model-fixture",
                "codec_runtime_observed": "decoder-fixture",
                "render_document": {"render": {}},
            }
            live = {
                "format": "ggtts-live-benchmark/1",
                "profile_id": profile["id"],
                "texts_sha256": profile["texts_sha256"],
            "app_revision": "a" * 40,
                "options": options,
                "thermal": {"start": {"battery_c": 25.0}, "end": {"battery_c": 26.0}},
                "reads": [{
                    "id": fixture_id,
                    "size": profile["texts"][0]["size"],
                    "completed": True,
                    "rtf": 0.73,
                    "timing_trace_jsonl": TRACE,
                    "timing_snapshot": {
                        "format": "ggtts-read-timeline/1", "read_id": "r0", "clock_origin": "read_start",
                        "completion": "completed", "presentation": "unknown", "generation_ms": 120,
                        "retained_audio_ms": 0, "retained_rtf": None, "legacy_rtf": 0.73,
                        "estimated_retained_sample_ms": None, "pieces": [],
                        "app_clock_origin": "read_tap",
                        "app_clock_ms": {"tap": 0, "model_ready": 34, "first_software_callback": 7464},
                    },
                }],
            }
            host = {
                "phone": {"serial": "SECRET-SERIAL", "model": "fixture-phone"},
                "commit": "b" * 40,
                "native": {"libggtts_ffi.so": "b" * 64},
                "timeouts": {"whole_run_limit_seconds": 60, "cool_down_per_flow_limit_seconds": None},
                "speed_check": {"status": "fail"},
                "passed": False,
            }
            (run_dir / "live-benchmark.json").write_text(json.dumps(live), encoding="utf-8")
            (run_dir / "report.json").write_text(json.dumps(host), encoding="utf-8")
            out = root / "bundle"
            args = argparse.Namespace(
                profile=str(profile_path),
                out=str(out),
                run=[("fold5", "gate1", str(run_dir))],
            )
            self.assertEqual(bundle.build(args), 0)
            manifest_bytes = (out / "manifest.json").read_bytes()
            manifest = json.loads(manifest_bytes)
            self.assertEqual(manifest["format"], "ggtts-read-timing-bundle/1")
            self.assertEqual(len(manifest["reads"]), len(profile["texts"]))
            read = next(row for row in manifest["reads"] if row["fixture_id"] == fixture_id)
            self.assertEqual(read["trace_file"], f"traces/fold5/gate1/{fixture_id}.jsonl")
            self.assertIn('"generation_ms":120', (out / read["trace_file"]).read_text(encoding="utf-8"))
            for relative, expected in manifest["payloads"].items():
                self.assertEqual(hashlib.sha256((out / relative).read_bytes()).hexdigest(), expected)
            published = manifest_bytes
            self.assertNotIn(profile["texts"][0]["text"].encode("utf-8"), published)
            self.assertNotIn(b"SECRET-SERIAL", published)
            catalog = json.loads((out / "catalog.json").read_text(encoding="utf-8"))
            self.assertEqual(catalog["fixtures"][fixture_id]["text"], profile["texts"][0]["text"])
            self.assertEqual(manifest["runs"][0]["run_completion"], "incomplete")
            self.assertEqual(manifest["runs"][0]["native_artifact_sha256"], host["native"])
            self.assertEqual(manifest["runs"][0]["seed"], {
                "kind": "story_seed_salt",
                "value": "",
                "source": "core_default_empty_salt",
            })
            bundle_bytes = b"".join(path.read_bytes() for path in out.rglob("*") if path.is_file())
            self.assertNotIn(b"SECRET-SERIAL", bundle_bytes)
            self.assertNotIn(str(run_dir).encode(), bundle_bytes)


if __name__ == "__main__":
    unittest.main()
