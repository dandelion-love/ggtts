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

TRACE = """{"format":"ggtts-read-timing/1","ev":"read_start","read_id":"r0","origin":"render_start","offset_ms":0}
{"format":"ggtts-read-timing/1","ev":"read_end","read_id":"r0","status":"completed","delivered_samples":0}
"""


class BundleBuildTest(unittest.TestCase):

    def test_failed_attempt_without_live_report_is_indexed_unavailable(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            run_dir = root / "failed-run"
            run_dir.mkdir()
            profile = {
                "format": "ggtts-benchmark-profile/1",
                "id": "profile-fixture",
                "texts_sha256": "a" * 64,
                "texts": [{"id": "hk-100-b", "size": 98, "text": "PUBLIC FIXTURE TEXT"}],
            }
            profile_path = root / "profile.json"
            profile_path.write_text(json.dumps(profile), encoding="utf-8")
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
            self.assertEqual(manifest["reads"][0]["completion"], "missing")
            self.assertEqual(manifest["reads"][0]["replay_status"], "unavailable")
            self.assertNotIn("trace_file", manifest["reads"][0])

    def test_measured_run_outputs_hash_pinned_text_free_bundle(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            run_dir = root / "run"
            run_dir.mkdir()
            profile = {
                "format": "ggtts-benchmark-profile/1",
                "id": "profile-fixture",
                "texts_sha256": "a" * 64,
                "texts": [{"id": "hk-100-b", "size": 98, "text": "PUBLIC FIXTURE TEXT"}],
            }
            profile_path = root / "profile.json"
            profile_path.write_text(json.dumps(profile), encoding="utf-8")
            options = {
                "selected_model": "model-fixture",
                "codec_runtime_observed": "decoder-fixture",
                "render_document": {"render": {}},
            }
            live = {
                "format": "ggtts-live-benchmark/1",
                "profile_id": profile["id"],
                "texts_sha256": profile["texts_sha256"],
                "app_revision": "app-revision",
                "options": options,
                "thermal": {"start": {"battery_c": 25.0}, "end": {"battery_c": 26.0}},
                "reads": [{
                    "id": "hk-100-b",
                    "size": 98,
                    "completed": True,
                    "rtf": 0.73,
                    "timing_trace_jsonl": TRACE,
                    "timing_snapshot": {},
                }],
            }
            host = {
                "phone": {"serial": "SECRET-SERIAL", "model": "fixture-phone"},
                "commit": "source-revision",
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
            self.assertEqual(len(manifest["reads"]), 1)
            self.assertEqual(manifest["reads"][0]["trace_file"], "traces/fold5/gate1/hk-100-b.jsonl")
            for relative, expected in manifest["payloads"].items():
                self.assertEqual(hashlib.sha256((out / relative).read_bytes()).hexdigest(), expected)
            published = manifest_bytes + (out / "catalog.json").read_bytes()
            self.assertNotIn(b"PUBLIC FIXTURE TEXT", published)
            self.assertNotIn(b"SECRET-SERIAL", published)
            catalog = json.loads((out / "catalog.json").read_text(encoding="utf-8"))
            self.assertNotIn("text", catalog["fixtures"]["hk-100-b"])
            self.assertEqual(manifest["runs"][0]["run_completion"], "completed")
            self.assertEqual(manifest["runs"][0]["native_artifact_sha256"], host["native"])


if __name__ == "__main__":
    unittest.main()
