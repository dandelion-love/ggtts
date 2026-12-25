import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from fit_voxcpm_cost import RECURRING, ROOT, measure, read_json, summarize


class VoxCpmCalibration(unittest.TestCase):
    def test_fold3_capture_reproduces_held_out_predictions(self):
        saved = read_json(ROOT / "docs/android/data/voxcpm-fold3-calibration.json")
        replay = summarize(saved["runs"], saved["missing_labels"])
        self.assertEqual(replay["fit"], saved["fit"])
        self.assertEqual(replay["held_out"], saved["held_out"])
        self.assertGreater(replay["fit"]["hits"], 0)
        self.assertTrue(all(fold["cold_reads"] for fold in replay["held_out"].values()))

    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.path = Path(temp.name)

    def write(self, name, contents):
        path = self.path / name
        path.write_text(contents, encoding="utf-8")
        return path

    def measure(self, suffix):
        models = [dict(role="model", sha256="a" * 64)]
        sampling = dict(flow_steps=10, flow_guidance=2.0)
        units = dict(kind="latents", frames_per_step=4, frame_s=0.25)
        timing = dict(
            format="ggtts-timing/3", engine="voxcpm", backend="cpu", scheduler="sequential",
            units=units, frames_generated=8, models=models, sampling=sampling,
            render_ms=3500, audio_seconds=2, render_rtf=1.75, load_ms=900,
            stages=dict(decode_ns=10_000_000), stream=dict(first_audio_ms=540, writes=3),
            components=[dict(name=name, ns=20_000_000, calls=2) for name in (*RECURRING, "text_read")]
            + [dict(name="reference_encode", ns=80_000_000, calls=1),
               dict(name="reference_cache_hit", ns=0, calls=0),
               dict(name="reference_cache_miss", ns=10_000, calls=1),
               dict(name="reference_prime", ns=40_000_000, calls=1)],
        )
        fixture = dict(id=f"hk-015-{suffix}", target=15, text="你好。")
        path = self.write("timing.json", json.dumps(timing))
        trace = [
            dict(ev="trace", format="ggtts-trace/3", engine="voxcpm", backend="cpu",
                 models=models, sampling=sampling, units=units),
            dict(ev="chunk_begin", text="你"),
            dict(ev="timing", stage="decode_in_generate", ms=9),
            dict(ev="chunk_end", chunk=0, draw=0, frames=4),
            dict(ev="chunk_begin", text="好。"),
            dict(ev="timing", stage="decode_in_generate", ms=0),
            dict(ev="chunk_end", chunk=1, draw=0, frames=4),
            dict(ev="end"),
        ]
        self.write("trace.jsonl", "\n".join(map(json.dumps, trace)))
        if not (self.path / "render.log").exists():
            self.write_log()
        return measure(path, self.path, fixture)

    def test_reference_cost_stays_out_of_held_out_recurring_fit(self):
        rows = [self.measure(suffix) for suffix in "abc"]
        report = summarize(rows, [])
        self.assertEqual(report["fit"]["recurring_ms_per_patch"], 30)
        self.assertEqual(report["fit"]["patches_per_spoken_char"], 1)
        for error in report["held_out"].values():
            self.assertEqual(error["median_absolute_relative_error"], 0)
        self.assertEqual(rows[0]["narrator"]["reference_encode"]["ms_per_call"], 80)
        self.assertEqual(rows[0]["narrator"]["reference_cache_hit"]["ms"], 0)
        self.assertEqual(rows[0]["narrator"]["reference_cache_miss"]["calls"], 1)
        self.assertEqual(rows[0]["decode_in_generate_ms"], 9)

    def test_rejects_mixed_flow_count_semantics(self):
        rows = [self.measure(suffix) for suffix in "abc"]
        for row in rows:
            row["recurring"]["flow_solve"]["calls"] = row["patches"] * 20
        self.assertEqual(summarize(rows, [])["fit"]["flow_evals_per_patch"], 20)
        rows[1]["recurring"]["flow_solve"]["calls"] = rows[1]["patches"] * 18
        with self.assertRaisesRegex(ValueError, "mixed flow_solve calls per patch"):
            summarize(rows, [])
        for row in rows:
            row["recurring"]["flow_solve"]["calls"] = row["patches"] * 18
        self.assertEqual(summarize(rows, [])["fit"]["flow_evals_per_patch"], 18)
    def write_log(self, complete=True):
        pieces = [
            dict(index=1, at_s=1.0, audio_s=1.0),
            dict(index=2, at_s=1.3, audio_s=0.5),
            dict(index=3, at_s=3.3079, audio_s=0.5),
        ]
        start = dict(backend="cpu", chunk_chars=[1, 2], settings=dict(
            sampling=dict(flow_steps=10, flow_guidance=2.0), scheduler="sequential", stream_unit="frame_all"
        ))
        fields = [("start", start)] + [("piece", row) for row in pieces]
        if complete:
            fields.append(("end", dict(outcome="done", pieces=3)))
        lines = [json.dumps(dict(format="ggtts-log/1", component="render", event=event, fields=row))
                 for event, row in fields]
        self.write("render.log", "\n".join(lines))

    def test_cold_model_is_held_out_and_never_charged_on_a_hit(self):
        rows = [self.measure(suffix) for suffix in "abc"]
        rows[0]["narrator"]["reference_prime"]["ms"] += 500
        rows[2]["narrator"] = {name: dict(ms=0, calls=0) for name in rows[2]["narrator"]}
        rows[2]["narrator"]["reference_cache_hit"] = dict(ms=2, calls=1)
        report = summarize(rows, [])
        self.assertEqual(report["fit"]["cold_reads"], 2)
        self.assertEqual(report["fit"]["lookup_ms_per_hit"], 2)
        self.assertEqual(report["held_out"]["a"]["median_cold_error_ms"], 500)
        self.assertIsNone(report["held_out"]["c"]["median_cold_error_ms"])
        rows[0]["sampling"]["flow_steps"] = 4
        with self.assertRaisesRegex(ValueError, "mixed"):
            summarize(rows, [])

    def test_rejects_missing_handoff_and_wrong_text(self):
        self.measure("a")
        path = self.path / "timing.json"
        timing = json.loads(path.read_text())
        for item in timing["components"]:
            if item["name"].startswith("reference_"):
                item.update(calls=0, ns=0)
        self.write("timing.json", json.dumps(timing))
        with self.assertRaisesRegex(ValueError, "automatic narrator"):
            measure(path, self.path, {"text": "你好。"})
        with self.assertRaisesRegex(ValueError, "size fixture"):
            measure(path, self.path, {"text": "唔該。"})

    def test_engine_gap_rounding_and_completion(self):
        result = self.measure("a")
        self.assertEqual(result["first_pcm_ms"], 540)
        self.assertEqual(result["engine_piece_gaps"]["count"], 1)
        self.assertEqual(result["engine_piece_gaps"]["worst_s"], 0.81)
        self.assertEqual(result["engine_piece_gaps"]["count_over_0_8s"], 1)
        self.assertEqual(result["engine_pieces"][-1]["at_s"], 3.3079)
        self.write_log(complete=False)
        with self.assertRaisesRegex(ValueError, "incomplete"):
            self.measure("a")


if __name__ == "__main__":
    unittest.main()
