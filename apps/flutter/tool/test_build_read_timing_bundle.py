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
        private_read_id = TRACE.replace('"read_id":"r0"', '"read_id":"private passage here"')
        with self.assertRaisesRegex(SystemExit, "read_id"):
            bundle.validate_trace(private_read_id.encode(), "private-read-id")
        piece_trace = TRACE.splitlines()[0] + '\n' + '{"format":"ggtts-read-timing/1","ev":"piece_plan","read_id":"r0","piece_id":"private passage here","order":0,"chars":1,"planned_arrival":{"kind":"unsupported"}}\n' + TRACE.splitlines()[1] + '\n'
        with self.assertRaisesRegex(SystemExit, "piece_id"):
            bundle.validate_trace(piece_trace.encode(), "private-piece-id")
        boolean_time = TRACE.replace('"offset_ms":0', '"offset_ms":true')
        with self.assertRaisesRegex(SystemExit, "offset"):
            bundle.validate_trace(boolean_time.encode(), "invalid-scalar")
        snapshot["read_id"] = "private passage here"
        snapshot.pop("device_serial")
        with self.assertRaisesRegex(SystemExit, "read_id"):
            bundle.validate_snapshot(snapshot, "private-snapshot-id")
        host = {
            "phone": {"model": "SM-X710"},
            "speed_check": {"status": "private passage here"},
        }
        with self.assertRaisesRegex(SystemExit, "gate status"):
            bundle._validate_host_report(host)

    def test_optional_output_measurements_are_text_free_and_reconcile(self):
        row = {
            "output_session": "0", "clock_origin": "first_pcm_callback", "piece_id": None,
            "order": None, "callback_start_ms": None, "elapsed_ms": 100, "sample_rate": 24000,
            "piece_samples": None, "piece_accepted_start_frame": None,
            "epoch": 0, "accepted_frames": 2400, "written_frames": 1800, "fifo_pending_frames": 600,
            "cursor_frames": 1200, "cursor_source": "audio_track_head", "track_pending_frames": 600,
            "paused": False,
        }
        def trace_with(output):
            start, end = TRACE.splitlines()
            event = dict(output, format="ggtts-read-timing/1", ev="output_observation", read_id="r0")
            return ("\n".join((start, json.dumps(event), end)) + "\n").encode()
        self.assertEqual(bundle.validate_trace(trace_with(row), "output")["completion"], "completed")
        with self.assertRaisesRegex(SystemExit, "unsupported fields"):
            bundle.validate_trace(trace_with(dict(row, device_serial="private")), "output")
        with self.assertRaisesRegex(SystemExit, "inconsistent"):
            bundle.validate_trace(trace_with(dict(row, fifo_pending_frames=500)), "output")
        with self.assertRaisesRegex(SystemExit, "unverified"):
            bundle.validate_trace(trace_with(dict(row, cursor_frames=None)), "output")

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
                "phone": {"serial": "SECRET-SERIAL", "model": "SM-X710"},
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
                "selected_model": "hk-cantonese-1.7b",
                "codec_runtime_observed": "litert-gpu-fp16",
                "device_profile": "android-gpu",
                "load_non_file_settings": {"speaker_configured": False},
                "render_document": {"render": {}, "output": {}, "other_options_omitted": False},
                "playback_prebuffer_ms": 0,
                "shared_install_pins": {},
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
                    "attempt": profile["order"].index(fixture_id) + 1,
                    "size": profile["texts"][0]["size"],
                    "completed": True,
                    "rtf": 0.73,
                    "timing_trace_status": "captured",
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
                "phone": {"serial": "SECRET-SERIAL", "model": "SM-X710"},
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
            invalid_run = dict(manifest["runs"][0], gate_status="private passage here")
            with self.assertRaisesRegex(SystemExit, "gate status"):
                bundle._validate_run_values(invalid_run)
            invalid_run = dict(manifest["runs"][0], attempt="private passage here")
            with self.assertRaisesRegex(SystemExit, "attempt"):
                bundle._validate_run_values(invalid_run)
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
            self.assertEqual(manifest["runs"][0]["native_build_sha256"], host["native"]["libggtts_ffi.so"])
            self.assertEqual(manifest["runs"][0]["host_commit"], host["commit"])
            self.assertEqual(manifest["runs"][0]["native_revision"], host["commit"])
            self.assertEqual(manifest["runs"][0]["native_revision_relation"], "assumed_host_commit")
            self.assertEqual(manifest["runs"][0]["seed"], {
                "kind": "story_seed_salt",
                "value": "",
                "source": "core_default_empty_salt",
            })
            bundle_bytes = b"".join(path.read_bytes() for path in out.rglob("*") if path.is_file())
            self.assertNotIn(b"SECRET-SERIAL", bundle_bytes)
            self.assertNotIn(str(run_dir).encode(), bundle_bytes)
            args.out = str(root / "bundle-explicit-native")
            args.native_revision = "e" * 40
            self.assertEqual(bundle.build(args), 0)
            explicit = json.loads((Path(args.out) / "manifest.json").read_text(encoding="utf-8"))["runs"][0]
            self.assertEqual(explicit["native_revision"], "e" * 40)
            self.assertEqual(explicit["native_revision_source"], "explicit")
            self.assertEqual(explicit["native_revision_relation"], "differs_from_host_commit")


if __name__ == "__main__":
    unittest.main()
