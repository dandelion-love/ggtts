import contextlib
import importlib.util
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("rc_gate", Path(__file__).with_name("rc_gate.py"))
gate = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gate)


# The tests compare against this frozen copy of the v1.0.7 Fold5 baseline, never the committed
# apps/flutter/tool/device_baselines.json, so re-recording the committed baseline does not touch them.
FIXTURE_BASELINES = Path(__file__).with_name("tests") / "fixtures" / "device_baselines_v1.0.7.json"


GATED_SPEED_CHECK = gate.device_speed_check


def df_last_size(report):
    """The size of the last rung of a report's ladder (the read a test drops)."""
    return report["ladder"][-1]["size"]


def fixture_speed(root):
    """device_flows.check_speed from `root`, comparing with the fixture baseline."""
    check = GATED_SPEED_CHECK(root)
    baselines = check.__globals__["load_baselines"](FIXTURE_BASELINES)
    return lambda report, sizes=True: check(report, baselines=baselines, sizes=sizes)


PYTHON_OK = {"interpreter": "python3", "packages": {}, "problems": []}
DEVICE_OK = {"status": "pass"}


class GateTest(unittest.TestCase):
    def test_result_never_promotes_missing_or_failed_gpu(self):
        cpu = dict.fromkeys(("fmt", "clippy", "build", "test"), "pass")
        proof = {"cpu": {"status": "pass"}, "cuda": {"status": "pass"}}
        kitten = {"status": "pass", "tq1": {"status": "pass"}}
        self.assertEqual(gate.evaluate(cpu, {"voxcpm": {"status": "pass"}, "qwen": {"status": "pass"}, "kitten": kitten}, proof, DEVICE_OK), "pass")
        self.assertEqual(gate.evaluate(cpu, {"voxcpm": {"status": "pass"}, "qwen": {"status": "pass"},
                                             "kitten": {"status": "incomplete", "tq1": {"status": "pass"}}}, proof, DEVICE_OK), "incomplete")
        self.assertEqual(gate.evaluate(cpu, {"voxcpm": {"status": "pass"}, "qwen": {"status": "fail"}, "kitten": kitten}, {}, DEVICE_OK), "fail")
        self.assertEqual(gate.evaluate(cpu, {"qwen": {"status": "pass"}}, proof, DEVICE_OK), "incomplete")
        self.assertEqual(gate.evaluate(cpu, {"voxcpm": {"status": "pass"}, "qwen": {"status": "pass"}, "kitten": kitten}, {}, DEVICE_OK), "incomplete")
        self.assertEqual(gate.evaluate(cpu, {"voxcpm": {"status": "pass"}, "qwen": {"status": "pass"}, "kitten": kitten},
                                       {"cpu": {"status": "pass"}, "cuda": {"status": "fail"}}, DEVICE_OK), "fail")
        # The Kitten probe passing without its TQ1_0 checks is not a pass: unrun or unreported is incomplete.
        self.assertEqual(gate.evaluate(cpu, {"voxcpm": {"status": "pass"}, "qwen": {"status": "pass"}, "kitten": {"status": "pass"}}, proof, DEVICE_OK), "incomplete")
        self.assertEqual(gate.evaluate(cpu, {"voxcpm": {"status": "pass"}, "qwen": {"status": "pass"},
                                             "kitten": {"status": "pass", "tq1": {"status": "incomplete"}}}, proof, DEVICE_OK), "incomplete")
        self.assertEqual(gate.evaluate(cpu, {"voxcpm": {"status": "pass"}, "qwen": {"status": "pass"},
                                             "kitten": {"status": "pass", "tq1": {"status": "fail"}}}, proof, DEVICE_OK), "fail")
        # VoxCPM's probe is required like the others: missing is incomplete, failed is a failure.
        both = {"qwen": {"status": "pass"}, "kitten": kitten}
        self.assertEqual(gate.evaluate(cpu, both, proof, DEVICE_OK), "incomplete")
        self.assertEqual(gate.evaluate(cpu, dict(both, voxcpm={"status": "fail"}), proof, DEVICE_OK), "fail")
        cpu["fmt"] = "fail"
        self.assertEqual(gate.evaluate(cpu, {"voxcpm": {"status": "pass"}, "qwen": {"status": "pass"}, "kitten": kitten}, proof, DEVICE_OK), "fail")

    def test_the_device_stage_must_pass_or_be_waived(self):
        cpu = dict.fromkeys(("fmt", "clippy", "build", "test"), "pass")
        proof = {"cpu": {"status": "pass"}, "cuda": {"status": "pass"}}
        gpu = {"voxcpm": {"status": "pass"}, "qwen": {"status": "pass"}, "kitten": {"status": "pass", "tq1": {"status": "pass"}}}
        self.assertEqual(gate.evaluate(cpu, gpu, proof, {"status": "pass"}), "pass")
        self.assertEqual(gate.evaluate(cpu, gpu, proof, {"status": "waived", "waiver": "no phone"}), "pass")
        self.assertEqual(gate.evaluate(cpu, gpu, proof, {"status": "fail"}), "fail")
        self.assertEqual(gate.evaluate(cpu, gpu, proof, {"status": "incomplete"}), "incomplete")
        self.assertEqual(gate.evaluate(cpu, gpu, proof, {}), "incomplete")

    def device_report(self, root, **changes):
        flows = gate.device_flow_names(root)
        report = {"schema": gate.DEVICE_FLOWS_SCHEMA, "commit": "abc", "dirty": False, "passed": True,
                  "flows": [{"name": n, "passed": True} for n in flows]}
        report.update(changes)
        path = Path(tempfile.mkdtemp()) / "report.json"
        path.write_text(json.dumps(report), encoding="utf-8")
        return path, flows

    def test_a_device_report_passes_only_for_every_flow_on_the_gated_commit(self):
        root = Path(__file__).resolve().parents[1]
        flows = gate.device_flow_names(root)
        self.assertIn("story-154", flows)
        self.assertIn("fresh-install", flows)
        path, flows = self.device_report(root)
        self.assertEqual(gate.check_device_report(path, "abc", flows)["status"], "pass")
        # Another commit, a dirty tree, or a partial run is not evidence: incomplete, never pass.
        self.assertEqual(gate.check_device_report(path, "def", flows)["status"], "incomplete")
        path, _ = self.device_report(root, dirty=True)
        self.assertEqual(gate.check_device_report(path, "abc", flows)["status"], "incomplete")
        path, _ = self.device_report(root, flows=[{"name": flows[0], "passed": True}])
        entry = gate.check_device_report(path, "abc", flows)
        self.assertEqual(entry["status"], "incomplete")
        self.assertIn("story-154", entry["reason"])
        # One failed flow fails the stage, naming it.
        failed = [{"name": n, "passed": n != "story-154"} for n in flows]
        path, _ = self.device_report(root, flows=failed, passed=False)
        entry = gate.check_device_report(path, "abc", flows)
        self.assertEqual(entry["status"], "fail")
        self.assertIn("story-154", entry["reason"])
        path, _ = self.device_report(root, schema="other")
        self.assertNotEqual(gate.check_device_report(path, "abc", flows)["status"], "pass")
        self.assertEqual(gate.check_device_report(Path(tempfile.mkdtemp()) / "none.json", "abc", flows)["status"],
                         "incomplete")

    def size_report(self, root, rtf=None, first=None, model="SM-F946B", silence=None):
        """A device report whose size-ladder reads (every text of the clip-size fixture, three per size) all complete
        at RTF 0.60, first audio 3.0 s and no silence after first audio, except where `rtf`, `first` or `silence`
        name a size (every text at that size) or a read label. `silence` gives the gaps after each piece, as the
        engine log yields them. The model has no stored baseline unless a test gives one."""
        df = GATED_SPEED_CHECK(root).__globals__
        rtf, first, silence = rtf or {}, first or {}, silence or {}

        def pick(table, rung, default):
            return table.get(rung["label"], table.get(rung["size"], default))

        rungs = df["ladder"]("test")
        reads = [{"label": r["label"], "ended": "completed", "first_audio_s": pick(first, r, 3.0),
                  "rtf_line": f"RTF {pick(rtf, r, 0.60):.2f}: generation time 6.0 s for 10.0 s of audio",
                  "engine": {"silences_s": pick(silence, r, [0.0, 0.0])}}
                 for r in rungs]
        flows = [{"name": n, "passed": True, **({"reads": reads} if n == "size-ladder" else {})}
                 for n in gate.device_flow_names(root)]
        ladder = [{k: r[k] for k in ("size", "id", "label", "source", "characters", "position")} for r in rungs]
        return self.device_report(root, flows=flows, phone={"model": model}, ladder=ladder)

    def test_a_clip_size_at_rtf_1_or_more_fails_the_device_stage(self):
        root = Path(__file__).resolve().parents[1]
        speed = gate.device_speed_check(root)
        path, flows = self.size_report(root)
        entry = gate.check_device_report(path, "abc", flows, speed)
        self.assertEqual(entry["status"], "pass", entry.get("reason"))
        self.assertEqual(entry["speed"]["bars"]["rtf_bar"], 1.0)
        # The plant: one size at RTF 1.05. The stage fails and the reason names the size and the number.
        path, flows = self.size_report(root, rtf={60: 1.05})
        entry = gate.check_device_report(path, "abc", flows, speed)
        self.assertEqual(entry["status"], "fail")
        self.assertIn("size 60 (59-60 characters): RTF 1.05", entry["reason"])
        self.assertIn("median of 3", entry["reason"])
        self.assertNotIn("size 100", entry["reason"])
        # The bar is 1.0 itself, not just above it, from 60 characters up.
        path, flows = self.size_report(root, rtf={60: 1.00})
        entry = gate.check_device_report(path, "abc", flows, speed)
        self.assertEqual(entry["status"], "fail")
        self.assertIn("size 60 (59-60 characters): RTF 1.00, at or above the bar 1.00", entry["reason"])
        # Each size under 60 characters is held to its own bar, set from cold runs (#971, #991): just under it passes,
        # the bar itself fails, and 1.05 at 30 characters, which the 1.0 bar would fail, passes.
        bars = {15: 1.44, 20: 1.32, 25: 1.22, 30: 1.46}
        self.assertEqual(entry["speed"]["bars"]["short_rtf_bars"], {str(k): v for k, v in bars.items()})
        self.assertEqual(entry["speed"]["bars"]["short_read_chars"], 60)
        path, flows = self.size_report(root, rtf={30: 1.05})
        self.assertEqual(gate.check_device_report(path, "abc", flows, speed)["status"], "pass")
        for size, bar in bars.items():
            path, flows = self.size_report(root, rtf={size: round(bar - 0.01, 2)})
            self.assertEqual(gate.check_device_report(path, "abc", flows, speed)["status"], "pass", size)
            path, flows = self.size_report(root, rtf={size: bar})
            entry = gate.check_device_report(path, "abc", flows, speed)
            self.assertEqual(entry["status"], "fail", size)
            self.assertIn(f"RTF {bar:.2f}, at or above the bar {bar:.2f}", entry["reason"])
            self.assertIn(f"size {size} (", entry["reason"])
        path, flows = self.size_report(root, rtf={240: 0.99})
        self.assertEqual(gate.check_device_report(path, "abc", flows, speed)["status"], "pass")
        # A gated size the ladder never measured is not a pass.
        path, flows = self.size_report(root)
        data = json.loads(path.read_text(encoding="utf-8"))
        ladder = next(f for f in data["flows"] if f["name"] == "size-ladder")
        ladder["reads"] = ladder["reads"][:-1]
        path.write_text(json.dumps(data), encoding="utf-8")
        entry = gate.check_device_report(path, "abc", flows, speed)
        self.assertEqual(entry["status"], "incomplete")
        self.assertIn("size " + str(df_last_size(data)), entry["reason"])

    def test_each_size_is_judged_by_the_median_of_its_three_texts(self):
        root = Path(__file__).resolve().parents[1]
        speed = gate.device_speed_check(root)
        # One slow text of three: the median stays under the bar and the size passes.
        path, flows = self.size_report(root, rtf={"size 60 hk-060-a": 1.30})
        entry = gate.check_device_report(path, "abc", flows, speed)
        self.assertEqual(entry["status"], "pass", entry.get("reason"))
        row = next(r for r in entry["speed"]["sizes"] if r["size"] == 60)
        self.assertEqual((row["measured"], row["rtf"], row["rtf_range"]), (3, 0.60, [0.60, 1.30]))
        # Two of three: the median is over and the size fails, naming the range.
        path, flows = self.size_report(root, rtf={"size 60 hk-060-a": 1.30, "size 60 hk-060-c": 1.10})
        entry = gate.check_device_report(path, "abc", flows, speed)
        self.assertEqual(entry["status"], "fail")
        self.assertIn("size 60 (59-60 characters): RTF 1.10, at or above the bar 1.00 (median of 3, range "
                      "0.60-1.30)", entry["reason"])

    def test_live_tuning_checks_each_delivery_before_rtf(self):
        root = Path(__file__).resolve().parents[1]
        df = gate.device_speed_check(root).__globals__
        path, _ = self.size_report(root)
        data = json.loads(path.read_text(encoding="utf-8"))
        reads = next(f["reads"] for f in data["flows"] if f["name"] == "size-ladder")
        for read in reads:
            read["engine"].update(family="voxcpm", pieces=2, reported_pieces=2,
                                  piece_wall_s=[3.0, 4.8], piece_audio_s=[1.0, 1.0])
            read["engine"]["silences_s"] = [0.8]
        check = df["live_tuning"]
        self.assertEqual(check(data)["status"], "pass")
        # Repeated sub-threshold pauses must not hide behind a good longest gap.
        for read in reads:
            read["engine"].update(pieces=3, reported_pieces=3, piece_wall_s=[3.0, 4.6, 6.2],
                                  piece_audio_s=[1.0, 1.0, 1.0])
        self.assertEqual(check(data)["status"], "fail")
        self.assertEqual(check(data)["long_gaps"], 0)
        for read in reads:
            read["engine"].update(pieces=2, reported_pieces=2, piece_wall_s=[3.0, 4.8],
                                  piece_audio_s=[1.0, 1.0])
        one = reads[0]
        one["engine"]["piece_wall_s"][1] = 4.801
        one["engine"]["silences_s"] = [0.801]
        one["rtf_line"] = "RTF 0.10"
        verdict = df["check_speed"](data, baselines={"devices": {}})
        self.assertEqual(verdict["gaps"]["status"], "pass")
        self.assertEqual(verdict["live_tuning"]["status"], "fail")
        self.assertEqual(verdict["live_tuning"]["long_gaps"], 1)
        self.assertIn(one["label"], verdict["live_tuning"]["problems"][0])
        self.assertIn("live tuning: fail", df["speed_table"](verdict))
        one["engine"]["piece_wall_s"][1] = 4.0
        one["first_audio_s"] = 10.001
        self.assertEqual(check(data)["status"], "fail")
        one["first_audio_s"] = 10.0
        self.assertEqual(check(data)["status"], "pass")
        one["engine"]["reported_pieces"] = 3
        self.assertEqual(check(data)["status"], "incomplete")
        one["engine"]["reported_pieces"] = 2
        reads.pop()
        self.assertEqual(check(data)["status"], "incomplete")

    def test_a_planted_4_s_gap_is_found_and_reported_and_fails_once_gaps_block(self):
        root = Path(__file__).resolve().parents[1]
        speed = gate.device_speed_check(root)
        df = speed.__globals__
        self.assertIs(df["GAPS_BLOCK"], False)  # report-only until a default plan passes the bar
        self.assertEqual(df["GAP_BAR_S"], 1.0)
        # No silence: the gap check passes.
        path, flows = self.size_report(root)
        entry = gate.check_device_report(path, "abc", flows, speed)
        self.assertEqual(entry["status"], "pass", entry.get("reason"))
        self.assertEqual(entry["speed"]["gaps"]["status"], "pass")
        # The plant: a 4 s gap after the first piece on every 100-character read. Found and named, not failing yet.
        path, flows = self.size_report(root, silence={100: [4.0, 0.0, 0.0]})
        entry = gate.check_device_report(path, "abc", flows, speed)
        self.assertEqual(entry["status"], "pass", entry.get("reason"))
        gaps = entry["speed"]["gaps"]
        self.assertEqual((gaps["status"], gaps["blocking"]), ("fail", False))
        self.assertIn("size 100: median silence after first audio 4.0 s, over the bar 1.0 s", gaps["problems"][0])
        # The one-line switch: with GAPS_BLOCK on, the same report fails the device stage.
        df["GAPS_BLOCK"] = True
        entry = gate.check_device_report(path, "abc", flows, speed)
        self.assertEqual(entry["status"], "fail")
        self.assertIn("size 100: median silence after first audio 4.0 s", entry["reason"])
        # Every gap counts, not only the first: two 0.6 s gaps later in the read are 1.2 s of silence.
        path, flows = self.size_report(root, silence={150: [0.0, 0.6, 0.0, 0.6]})
        entry = gate.check_device_report(path, "abc", flows, speed)
        self.assertEqual(entry["status"], "fail")
        self.assertIn("size 150: median silence after first audio 1.2 s", entry["reason"])
        # Under the bar passes; a read with no engine log is not measured, so not a pass.
        path, flows = self.size_report(root, silence={150: [0.5, 0.4]})
        self.assertEqual(gate.check_device_report(path, "abc", flows, speed)["status"], "pass")
        path, flows = self.size_report(root, silence={"size 25 hk-025-b": None})
        entry = gate.check_device_report(path, "abc", flows, speed)
        self.assertEqual(entry["status"], "incomplete")
        self.assertIn("size 25: silence not measured on 1 of 3 reads", entry["reason"])

    def test_a_ladder_from_one_source_text_is_refused(self):
        root = Path(__file__).resolve().parents[1]
        speed = gate.device_speed_check(root)
        path, flows = self.size_report(root)
        data = json.loads(path.read_text(encoding="utf-8"))
        # The pre-#991 ladder: one rung per size cut from the story, so one source text.
        for rung in data["ladder"]:
            rung.pop("source")
        path.write_text(json.dumps(data), encoding="utf-8")
        entry = gate.check_device_report(path, "abc", flows, speed)
        self.assertEqual(entry["status"], "incomplete")
        self.assertIn("every ladder size comes from one source text", entry["reason"])
        self.assertIn("crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json", entry["reason"])
        for rung in data["ladder"]:
            rung["source"] = "one story"
        path.write_text(json.dumps(data), encoding="utf-8")
        self.assertEqual(gate.check_device_report(path, "abc", flows, speed)["status"], "incomplete")

    def test_the_engine_log_gives_each_read_its_gaps_and_step_times(self):
        root = Path(__file__).resolve().parents[1]
        df = GATED_SPEED_CHECK(root).__globals__
        start = 1765400000.0
        steps = {"frames": 120, "talker_step_ms": 61.2, "code_predictor_ms": 38.5, "decode_ms": 7.1}

        def line(t, text):
            return f"  {start + t:.3f}  26919 27570 I ggtts   : ggtts: {text}"

        log = [
            line(0.0, "read start: scheduler batched, stream unit chunk, backend ggml-cpu, 3 chunks of [19, 40, 36] "
                      'characterscomponent="render"event="start"fields_json={"backend":"ggml-cpu"}'),
            line(4.0, 'piece 1: 4.00 s of audio, handed over after 4.00 s of engine time (4.00 s of audio so far)'
                      'component="render"event="piece"fields_json={"index":1,"audio_s":4.0,"at_s":4.0}'),
            # Piece 2 arrives 6 s after piece 1 started playing: 2 s of silence.
            line(10.0, 'piece 2: 8.00 s of audio, handed over after 10.00 s of engine time (12.00 s of audio so far)'
                       'component="render"event="piece"fields_json={"index":2,"audio_s":8.0,"at_s":10.0}'),
            # Piece 3 arrives while piece 2 plays (it ends at 18 s): no silence.
            line(15.0, 'piece 3: 7.00 s of audio, handed over after 15.00 s of engine time (19.00 s of audio so far)'
                       'component="render"event="piece"fields_json={"index":3,"audio_s":7.0,"at_s":15.0}'),
            line(15.1, "read done: 3 pieces, 19.00 s of audio in 15.10 s of engine time (RTF 0.795; 15.10 s wall)"
                       'component="render"event="end"fields_json=' + json.dumps({"rtf": 0.795, "steps": steps, "pieces": 3})),
            "--------- beginning of main",
        ]
        reads = df["engine_reads"](log)
        self.assertEqual(len(reads), 1)
        self.assertEqual(reads[0]["chunk_chars"], [19, 40, 36])
        self.assertEqual(df["silences"](reads[0]["pieces"]), [2.0, 0.0])
        flows = [{"name": "size-ladder", "reads": [
            {"label": "a", "characters": "95 characters", "started_epoch_ms": (start - 0.1) * 1000,
             "ended_epoch_ms": (start + 30) * 1000},
            {"label": "replayed", "started_epoch_ms": (start + 60) * 1000, "ended_epoch_ms": (start + 61) * 1000}]}]
        self.assertEqual(df["attach_engine"](flows, reads), 1)
        got = flows[0]["reads"][0]["engine"]
        self.assertEqual(got["reported_pieces"], 3)
        self.assertEqual((got["silences_s"], got["steps"], got["pieces"]), ([2.0, 0.0], steps, 3))
        self.assertNotIn("engine", flows[0]["reads"][1])
        self.assertEqual(df["silence_s"](flows[0]["reads"][0]), 2.0)
        # Two adjacent reads under 1 s apart: the second read's engine log never goes to the first, which ended before
        # it started, and each engine read goes to one app read.
        second = [line(30.6, "read start: scheduler batched, stream unit chunk, backend ggml-cpu, 1 chunks of [15] "
                             'characterscomponent="render"event="start"fields_json={}'),
                  line(33.0, 'piece 1: 3.00 s of audio, handed over after 2.40 s of engine time'
                             'component="render"event="piece"fields_json={"index":1,"audio_s":3.0,"at_s":2.4}'),
                  line(33.1, 'read done: 1 pieces, 3.00 s of audio in 2.50 s of engine time (RTF 0.833; 2.50 s wall)'
                             'component="render"event="end"fields_json={"rtf":0.833}')]
        reads = df["engine_reads"](log[:-1] + second)
        self.assertEqual(len(reads), 2)
        flows = [{"name": "size-ladder", "reads": [
            {"label": "first", "characters": 95, "started_epoch_ms": start * 1000, "ended_epoch_ms": (start + 30) * 1000},
            {"label": "second", "characters": 15, "started_epoch_ms": (start + 30.5) * 1000,
             "ended_epoch_ms": (start + 36) * 1000}]}]
        self.assertEqual(df["attach_engine"](flows, reads), 2)
        self.assertEqual(flows[0]["reads"][0]["engine"]["chunk_chars"], [19, 40, 36])
        self.assertEqual(flows[0]["reads"][1]["engine"]["chunk_chars"], [15])
        # The first read alone (the second read's app record lost): it still keeps its own log, not the later one.
        flows = [{"name": "size-ladder", "reads": [
            {"label": "first", "characters": 95, "started_epoch_ms": start * 1000,
             "ended_epoch_ms": (start + 30) * 1000}]}]
        df["attach_engine"](flows, reads)
        self.assertEqual(flows[0]["reads"][0]["engine"]["chunk_chars"], [19, 40, 36])
        # A replay (no engine read of its own) beside a rendered read: the replay gets nothing, and the rendered read
        # that follows gets its own log even though the replay ended 0.4 s before it started.
        flows = [{"name": "replay-saved", "reads": [
            {"label": "replay", "characters": 95, "started_epoch_ms": (start - 5) * 1000,
             "ended_epoch_ms": (start - 0.4) * 1000},
            {"label": "rendered", "characters": 95, "started_epoch_ms": start * 1000,
             "ended_epoch_ms": (start + 30) * 1000}]}]
        self.assertEqual(df["attach_engine"](flows, reads[:1]), 1)
        self.assertNotIn("engine", flows[0]["reads"][0])
        self.assertEqual(flows[0]["reads"][1]["engine"]["silences_s"], [2.0, 0.0])
        # A plan whose character total is not the read's: refused, and the read's silence is not measured.
        flows = [{"name": "size-ladder", "reads": [
            {"label": "other text", "characters": "60 characters", "started_epoch_ms": start * 1000,
             "ended_epoch_ms": (start + 30) * 1000}]}]
        self.assertEqual(df["attach_engine"](flows, reads[:1]), 0)
        self.assertIn("planned 95 characters, the app counted 60", flows[0]["reads"][0]["engine"]["mismatch"])
        self.assertIsNone(df["silence_s"](flows[0]["reads"][0]))
        # A late piece after the read had caught up counts again: silence before pieces 2 and 3.
        self.assertEqual(df["silences"]([{"wall_s": 0, "audio_s": 1}, {"wall_s": 3, "audio_s": 1},
                                         {"wall_s": 6, "audio_s": 1}]), [2.0, 2.0])

    def test_the_short_read_bars_are_per_size_and_end_at_60_characters(self):
        df = gate.device_speed_check(Path(__file__).resolve().parents[1]).__globals__
        self.assertEqual([df["rtf_bar"](n) for n in (14, 15, 19, 20, 25, 30, 59, 60, 243)],
                         [1.44, 1.44, 1.44, 1.32, 1.22, 1.46, 1.46, 1.0, 1.0])

    def regression_report(self, root, changes=None, ended=None):
        """A report reading exactly the fixture baseline's numbers for its first phone, every flow passed and the
        ladder under the bar, with (flow, label) -> (rtf, first audio) overrides in `changes`."""
        df = GATED_SPEED_CHECK(root).__globals__
        model, base = next(iter(df["load_baselines"](FIXTURE_BASELINES)["devices"].items()))
        changes, ended = changes or {}, ended or {}
        path, flows = self.size_report(root, model=model)
        data = json.loads(path.read_text(encoding="utf-8"))
        for flow in data["flows"]:
            for label, was in (base["reads"].get(flow["name"]) or {}).items():
                rtf, first = changes.get((flow["name"], label), (was["rtf"], was["first_audio_s"]))
                if label == df["BENCHMARK_LABEL"]:
                    flow["notes"] = ["benchmark " + json.dumps({"runs": [
                        {"warmup": False, "status": "complete", "render_wall_rtf": rtf,
                         "first_software_output_ms": first * 1000}]})]
                    continue
                flow.setdefault("reads", []).append({
                    "label": label, "ended": ended.get((flow["name"], label), was["ended"]), "first_audio_s": first,
                    "rtf_line": None if rtf is None else f"RTF {rtf:.2f}: generation time 1.0 s for 1.0 s of audio"})
        path.write_text(json.dumps(data), encoding="utf-8")
        return path, flows, model

    def test_the_committed_baseline_is_seeded_and_holds_only_numbers(self):
        root = Path(__file__).resolve().parents[1]
        df = GATED_SPEED_CHECK(root).__globals__
        for data in (df["load_baselines"](), df["load_baselines"](FIXTURE_BASELINES)):
            self.assertIn("SM-F946W", data["devices"])
            for model, entry in data["devices"].items():
                self.assertLessEqual({"release", "commit", "reads"}, set(entry), model)
                self.assertLessEqual(set(entry), {"release", "commit", "reads", "sources"}, model)
                for flow, source in (entry.get("sources") or {}).items():
                    self.assertIn(flow, entry["reads"], (model, flow))
                    self.assertEqual(set(source), {"release", "commit"}, (model, flow))
                    self.assertRegex(source["release"], r"^v\d+\.\d+\.\d+$", (model, flow))
                    self.assertRegex(source["commit"], r"^[0-9a-f]{40}$", (model, flow))
                self.assertRegex(entry["release"], r"^v\d+\.\d+\.\d+$", model)
                self.assertRegex(entry["commit"], r"^[0-9a-f]{40}$", model)
                self.assertTrue(entry["reads"], model)
                for flow, reads in entry["reads"].items():
                    for label, row in reads.items():
                        self.assertEqual(set(row), {"ended", "rtf", "first_audio_s"}, (model, flow, label))
                        self.assertIsInstance(row["ended"], str, (model, flow, label))
                        for key in ("rtf", "first_audio_s"):
                            value = row[key]
                            self.assertTrue(value is None or (isinstance(value, (int, float))
                                                              and not isinstance(value, bool)), (model, flow, label, key))

    def test_one_noisy_ladder_read_cannot_fail_the_gate_but_a_shifted_size_median_does(self):
        df = GATED_SPEED_CHECK(Path(__file__).resolve().parents[1]).__globals__
        labels = [f"size 60 hk-060-{c}" for c in "abc"]
        baselines = {"devices": {"SM-X": {"release": "v9.9.9", "commit": "c" * 40, "reads": {
            "size-ladder": {l: {"ended": "completed", "rtf": 0.60, "first_audio_s": 3.0} for l in labels},
            "story-154": {"story start": {"ended": "completed", "rtf": 0.60, "first_audio_s": 3.0}}}}}}

        def check(ladder, story=(0.60, 3.0)):
            reads = [{"label": l, "ended": "completed", "first_audio_s": fa,
                      "rtf_line": f"RTF {rtf:.2f}: generation time 6.0 s for 10.0 s of audio"}
                     for l, (rtf, fa) in zip(labels, ladder)]
            report = {"phone": {"model": "SM-X"}, "flows": [
                {"name": "size-ladder", "reads": reads},
                {"name": "story-154", "reads": [{"label": "story start", "ended": "completed", "first_audio_s": story[1],
                                                 "rtf_line": f"RTF {story[0]:.2f}: generation time 1 s for 1 s"}]}]}
            return df["check_regressions"](report, baselines)

        # One read far slower and later than its baseline (RTF +0.30, first audio +3 s): the size's median holds, so
        # the gate passes. The read is still in the report, marked as judged by its size.
        verdict = check([(0.90, 6.0), (0.60, 3.0), (0.62, 3.1)])
        self.assertEqual(verdict["status"], "pass", verdict["problems"])
        noisy = next(r for r in verdict["compared"] if r["read"] == labels[0])
        self.assertEqual((noisy["rtf"], noisy["first_audio_s"], noisy["gated"]), (0.90, 6.0, False))
        self.assertEqual(verdict["ladder_sizes"], [{"size": 60, "reads": 3, "rtf": 0.62, "rtf_baseline": 0.60,
                                                    "first_audio_s": 3.1, "first_audio_baseline_s": 3.0}])
        # Two of three reads slower: the median shifts by 0.15, over the allowed 0.10, and the size fails.
        verdict = check([(0.75, 3.0), (0.75, 3.0), (0.60, 3.0)])
        self.assertEqual(verdict["status"], "fail")
        self.assertEqual(verdict["problems"], ["size-ladder / size 60 median of 3: RTF 0.60 -> 0.75 (+0.15, allowed "
                                               "+0.10) against the SM-X v9.9.9 baseline"])
        # Likewise a shifted first-audio median.
        verdict = check([(0.60, 5.0), (0.60, 5.0), (0.60, 3.0)])
        self.assertEqual(verdict["status"], "fail")
        self.assertIn("size-ladder / size 60 median of 3: first audio 3.00 s -> 5.00 s", verdict["problems"][0])
        # Other flows are still judged read by read.
        verdict = check([(0.60, 3.0)] * 3, story=(0.90, 3.0))
        self.assertEqual(verdict["status"], "fail")
        self.assertIn("story-154 / story start: RTF 0.60 -> 0.90", verdict["problems"][0])

    def engine_report(self, root, family, changes=None):
        """regression_report with every read marked as the engine log marks it: read by `family`."""
        path, flows, model = self.regression_report(root, changes)
        data = json.loads(path.read_text(encoding="utf-8"))
        for flow in data["flows"]:
            for read in flow.get("reads") or []:
                read.setdefault("engine", {})["family"] = family
        path.write_text(json.dumps(data), encoding="utf-8")
        return path, flows, model

    def test_each_engine_is_compared_with_its_own_baseline(self):
        root = Path(__file__).resolve().parents[1]
        check = GATED_SPEED_CHECK(root)
        df = check.__globals__
        fixture = df["load_baselines"](FIXTURE_BASELINES)
        # The engine's log names the family at each read's start, and the read keeps it.
        start = 1_700_000_000.0
        log = [f"{start:.3f}  1234  1250 I ggtts   : read start: scheduler batched, stream unit chunk, backend "
               'ggml-cpu, 1 chunks of [15] characterscomponent="render"event="start"fields_json='
               + json.dumps({"backend": "ggml-cpu", "settings": {"engine": "voxcpm"}}),
               f"{start + 3:.3f}  1234  1250 I ggtts   : read done: 1 pieces, 3.00 s of audio in 2.50 s of engine time "
               '(RTF 0.833; 2.50 s wall)component="render"event="end"fields_json={"rtf":0.833}']
        reads = df["engine_reads"](log)
        self.assertEqual([r["family"] for r in reads], ["voxcpm"])
        flows = [{"name": "short-line", "reads": [{"label": "short line", "characters": 15,
                                                    "started_epoch_ms": start * 1000,
                                                    "ended_epoch_ms": (start + 5) * 1000}]}]
        self.assertEqual(df["attach_engine"](flows, reads), 1)
        self.assertEqual(df["report_engine"]({"flows": flows}), ("voxcpm", None))
        # A report from before the log named the engine is the first engine's.
        self.assertEqual(df["report_engine"]({"flows": [{"name": "f", "reads": [{"label": "r"}]}]}),
                         (df["DEFAULT_ENGINE"], None))

        # AC5: an engine with no baseline on the phone is unmeasured, and the gate does not pass it. The first
        # engine's baseline on the same phone is not used for it, though every number matches it.
        path, names, model = self.engine_report(root, "voxcpm")
        entry = gate.check_device_report(path, "abc", names, lambda r, sizes=True: check(r, fixture, sizes))
        self.assertEqual(entry["status"], "incomplete", entry.get("reason"))
        self.assertIn(f"unmeasured: no voxcpm baseline for {model}", entry["reason"])
        self.assertIsNone(entry["speed"]["regressions"]["baseline"])
        self.assertEqual(entry["speed"]["regressions"]["compared"], [])
        # The same reads marked as the first engine's pass against that phone's own entry, as before.
        path, names, _ = self.engine_report(root, df["DEFAULT_ENGINE"])
        entry = gate.check_device_report(path, "abc", names, lambda r, sizes=True: check(r, fixture, sizes))
        self.assertEqual(entry["status"], "pass", entry.get("reason"))

        # With a baseline of its own the engine is held to it: equal numbers pass, a slower read fails and names
        # the engine, and the first engine's entry beside it is untouched by either.
        own = json.loads(json.dumps(fixture))
        phone = own["devices"][model]
        phone["engines"] = {"voxcpm": {"release": "v9.9.9", "commit": "c" * 40,
                                       "reads": json.loads(json.dumps(phone["reads"]))}}
        path, names, _ = self.engine_report(root, "voxcpm")
        entry = gate.check_device_report(path, "abc", names, lambda r, sizes=True: check(r, own, sizes))
        self.assertEqual(entry["status"], "pass", entry.get("reason"))
        self.assertEqual(entry["speed"]["regressions"]["baseline"]["engine"], "voxcpm")
        path, names, _ = self.engine_report(root, "voxcpm", {("story-154", "story start"): (9.0, 99.0)})
        entry = gate.check_device_report(path, "abc", names, lambda r, sizes=True: check(r, own, sizes))
        self.assertEqual(entry["status"], "fail")
        self.assertIn(f"against the {model} voxcpm v9.9.9 baseline", entry["reason"])
        # Its own baseline, however slow, never judges the first engine.
        slow = json.loads(json.dumps(own))
        for labels in slow["devices"][model]["engines"]["voxcpm"]["reads"].values():
            for was in labels.values():
                was["rtf"] = None if was["rtf"] is None else 0.01
        path, names, _ = self.engine_report(root, df["DEFAULT_ENGINE"])
        entry = gate.check_device_report(path, "abc", names, lambda r, sizes=True: check(r, slow, sizes))
        self.assertEqual(entry["status"], "pass", entry.get("reason"))

        # Reads on two engines are no one engine's speed.
        path, names, _ = self.engine_report(root, "voxcpm")
        data = json.loads(path.read_text(encoding="utf-8"))
        next(r for f in data["flows"] for r in f.get("reads") or [])["engine"]["family"] = "qwen3-tts"
        path.write_text(json.dumps(data), encoding="utf-8")
        entry = gate.check_device_report(path, "abc", names, lambda r, sizes=True: check(r, own, sizes))
        self.assertEqual(entry["status"], "incomplete")
        self.assertIn("the reads ran on more than one engine (qwen3-tts, voxcpm)", entry["reason"])

    def test_a_baseline_is_recorded_for_the_engine_that_read_it(self):
        root = Path(__file__).resolve().parents[1]
        df = GATED_SPEED_CHECK(root).__globals__
        tmp = Path(tempfile.mkdtemp())
        store = tmp / "baselines.json"
        store.write_text(FIXTURE_BASELINES.read_text(encoding="utf-8"), encoding="utf-8")
        before = df["load_baselines"](store)["devices"]["SM-F946W"]

        def report(name, flow, family, rtf):
            data = {"commit": "c" * 40, "dirty": False, "phone": {"model": "SM-F946W"},
                    "flows": [{"name": flow, "passed": True, "reads": [
                        {"label": "read", "ended": "completed", "first_audio_s": 2.0, "engine": {"family": family},
                         "rtf_line": f"RTF {rtf:.2f}: generation time 5.0 s for 10.0 s of audio"}]}]}
            path = tmp / name
            path.write_text(json.dumps(data), encoding="utf-8")
            return path

        self.assertEqual(df["record_baseline"]([report("v.json", "replay", "voxcpm", 0.7)], "v9.9.9", store), 0)
        phone = df["load_baselines"](store)["devices"]["SM-F946W"]
        # The phone's own entry (the first engine's) is as it was; the new engine's sits beside it.
        self.assertEqual({k: v for k, v in phone.items() if k != "engines"}, before)
        own = phone["engines"]["voxcpm"]
        self.assertEqual((own["release"], own["commit"]), ("v9.9.9", "c" * 40))
        self.assertEqual(own["reads"], {"replay": {"read": {"ended": "completed", "rtf": 0.7, "first_audio_s": 2.0}}})
        self.assertEqual(df["engine_baseline"](df["load_baselines"](store), "SM-F946W", "voxcpm"), own)
        self.assertIsNone(df["engine_baseline"](df["load_baselines"](store), "SM-F946W", "kitten-tts-2"))
        # A later baseline of the first engine keeps the other engine's.
        self.assertEqual(df["record_baseline"]([report("q.json", "replay", "qwen3-tts", 0.5)], "v9.9.10", store), 0)
        phone = df["load_baselines"](store)["devices"]["SM-F946W"]
        self.assertEqual(phone["release"], "v9.9.10")
        self.assertEqual(phone["engines"]["voxcpm"], own)
        # Reports from two engines are not one baseline, and the store is untouched.
        text = store.read_text(encoding="utf-8")
        both = [report("a.json", "replay", "voxcpm", 0.7), report("b.json", "story-154", "qwen3-tts", 0.5)]
        self.assertEqual(df["record_baseline"](both, "v9.9.11", store), 1)
        self.assertEqual(store.read_text(encoding="utf-8"), text)

    def test_the_size_table_reports_gaps_before_speed(self):
        root = Path(__file__).resolve().parents[1]
        df = GATED_SPEED_CHECK(root).__globals__
        read = {"engine": {"silences_s": [2.0, 0.0, 3.5]}}
        self.assertEqual((df["silence_s"](read), df["longest_gap_s"](read)), (5.5, 3.5))
        self.assertEqual(df["longest_gap_s"]({"engine": {"silences_s": []}}), 0.0)
        self.assertIsNone(df["longest_gap_s"]({}))
        path, _ = self.size_report(root)
        data = json.loads(path.read_text(encoding="utf-8"))
        ladder = next(f for f in data["flows"] if f["name"] == "size-ladder")
        for r in ladder["reads"]:
            r["engine"] = {"silences_s": [1.0, 2.5], "steps": {"lm_step_ms": 41.0, "flow_ms": 77.5, "frames": 9}}
        verdict = df["check_speed"](data, baselines={"devices": {}})
        row = verdict["sizes"][0]
        self.assertEqual((row["silence_s"], row["longest_gap_s"]), (3.5, 2.5))
        line = next(l for l in df["speed_table"](verdict).splitlines() if l.lstrip().startswith("size "))
        order = [line.index(k)
                 for k in ("silence after first audio 3.5 s", "longest gap 2.5 s", "RTF ", ", first audio ")]
        self.assertEqual(order, sorted(order), line)
        # Step times are printed under the names the engine gives them.
        self.assertIn("ms a frame: lm_step_ms 41.0, flow_ms 77.5", df["speed_table"](verdict))

    def test_a_baseline_from_several_reports_replaces_only_their_flows(self):
        root = Path(__file__).resolve().parents[1]
        df = GATED_SPEED_CHECK(root).__globals__
        tmp = Path(tempfile.mkdtemp())
        store = tmp / "baselines.json"
        store.write_text(FIXTURE_BASELINES.read_text(encoding="utf-8"), encoding="utf-8")
        old = df["load_baselines"](store)["devices"]["SM-F946W"]

        def report(name, flows, **extra):
            data = {"commit": "c" * 40, "dirty": False, "phone": {"model": "SM-F946W"},
                    "flows": [{"name": f, "passed": True, "reads": [
                        {"label": "read", "ended": "completed", "first_audio_s": 2.0,
                         "rtf_line": "RTF 0.50: generation time 5.0 s for 10.0 s of audio"}]} for f in flows]}
            data.update(extra)
            path = tmp / name
            path.write_text(json.dumps(data), encoding="utf-8")
            return path

        a, b = report("a.json", ["replay"]), report("b.json", ["ui-benchmark"])
        self.assertEqual(df["record_baseline"]([a, b], "v9.9.9", store), 0)
        new = df["load_baselines"](store)["devices"]["SM-F946W"]
        self.assertEqual((new["release"], new["commit"]), ("v9.9.9", "c" * 40))
        self.assertEqual(new["reads"]["replay"], {"read": {"ended": "completed", "rtf": 0.5, "first_audio_s": 2.0}})
        self.assertEqual(new["sources"]["ui-benchmark"], {"release": "v9.9.9", "commit": "c" * 40})
        # A flow no report ran keeps its numbers and says where they came from.
        self.assertEqual(new["reads"]["long-chunks"], old["reads"]["long-chunks"])
        self.assertEqual(new["sources"]["long-chunks"], {"release": old["release"], "commit": old["commit"]})
        # Refused, and the store untouched: a dirty report, two commits, or one flow twice.
        before = store.read_text(encoding="utf-8")
        for paths in ([report("d.json", ["replay"], dirty=True)], [a, report("e.json", ["story-154"], commit="d" * 40)],
                      [a, report("f.json", ["replay"])]):
            self.assertEqual(df["record_baseline"](paths, "v9.9.9", store), 1)
            self.assertEqual(store.read_text(encoding="utf-8"), before)

    def test_the_fixture_baseline_is_the_v1_0_7_fold5(self):
        root = Path(__file__).resolve().parents[1]
        entry = GATED_SPEED_CHECK(root).__globals__["load_baselines"](FIXTURE_BASELINES)["devices"]["SM-F946W"]
        self.assertEqual(entry["release"], "v1.0.7")
        self.assertEqual(entry["reads"]["long-chunks"]["long chunks (ceiling 120)"]["rtf"], 1.26)

    def test_an_unchanged_report_passes_the_baseline_comparison(self):
        root = Path(__file__).resolve().parents[1]
        path, flows, _ = self.regression_report(root)
        entry = gate.check_device_report(path, "abc", flows, fixture_speed(root))
        self.assertEqual(entry["status"], "pass", entry.get("reason"))
        self.assertGreater(len(entry["speed"]["regressions"]["compared"]), 10)
        self.assertEqual(entry["speed"]["regressions"]["baseline"]["release"], "v1.0.7")

    def test_a_regression_under_rtf_1_fails_naming_flow_read_and_numbers(self):
        root = Path(__file__).resolve().parents[1]
        speed = fixture_speed(root)
        # Planted: the whole story 0.64 -> 0.75 (+0.11, over the allowed +0.10), still well under RTF 1.
        path, flows, model = self.regression_report(root, {("story-46s", "whole story"): (0.75, 2.6)})
        entry = gate.check_device_report(path, "abc", flows, speed)
        self.assertEqual(entry["status"], "fail")
        self.assertIn(f"story-46s / whole story: RTF 0.64 -> 0.75 (+0.11, allowed +0.10) against the {model} "
                      "v1.0.7 baseline", entry["reason"])
        # Within the allowance: +0.10 exactly passes; above 1 the allowance is 15%: 1.26 -> 1.44 (+0.18) passes.
        for change in ({("story-46s", "whole story"): (0.74, 2.6)},
                       {("long-chunks", "long chunks (ceiling 120)"): (1.44, 80.6)}):
            path, flows, _ = self.regression_report(root, change)
            self.assertEqual(gate.check_device_report(path, "abc", flows, speed)["status"], "pass", change)
        path, flows, _ = self.regression_report(root, {("long-chunks", "long chunks (ceiling 120)"): (1.46, 80.6)})
        self.assertIn("long-chunks / long chunks (ceiling 120): RTF 1.26 -> 1.46 (+0.20, allowed +0.19)",
                      gate.check_device_report(path, "abc", flows, speed)["reason"])
        # First audio: +1.5 s passes, more fails; the ui-benchmark median is compared like a read.
        path, flows, _ = self.regression_report(root, {("long-chunks", "long chunks (ceiling 120)"): (1.26, 82.1)})
        self.assertEqual(gate.check_device_report(path, "abc", flows, speed)["status"], "pass")
        path, flows, _ = self.regression_report(root, {("long-chunks", "long chunks (ceiling 120)"): (1.26, 88.4),
                                                      ("ui-benchmark", "benchmark median"): (1.70, 15.2)})
        reason = gate.check_device_report(path, "abc", flows, speed)["reason"]
        self.assertIn("long-chunks / long chunks (ceiling 120): first audio 80.60 s -> 88.40 s (+7.80 s", reason)
        self.assertIn("ui-benchmark / benchmark median: RTF 1.44 -> 1.70", reason)

    def test_stopped_reads_and_replays_are_compared_only_with_their_own_baselines(self):
        root = Path(__file__).resolve().parents[1]
        speed = fixture_speed(root)
        # A stopped read and a replay that slow down fail against their own baselines.
        path, flows, _ = self.regression_report(root, {("stop-and-speak-again", "stopped story"): (1.70, 4.2),
                                                      ("replay", "story start, spoken again"): (None, 2.5)})
        reason = gate.check_device_report(path, "abc", flows, speed)["reason"]
        self.assertIn("stop-and-speak-again / stopped story: first audio 2.60 s -> 4.20 s", reason)
        self.assertIn("replay / story start, spoken again: first audio 0.50 s -> 2.50 s", reason)
        # A read that ended another way than its baseline is not compared with it.
        path, flows, _ = self.regression_report(root, {("epub-chapter", "chapter 1 start"): (3.21, 6.2)},
                                                ended={("epub-chapter", "chapter 1 start"): "completed"})
        entry = gate.check_device_report(path, "abc", flows, speed)
        self.assertEqual(entry["status"], "pass", entry.get("reason"))
        self.assertIn("epub-chapter / chapter 1 start: ended completed, baseline ended stopped",
                      entry["speed"]["regressions"]["not_compared"])

    def test_a_stopped_read_is_judged_on_first_audio_only(self):
        root = Path(__file__).resolve().parents[1]
        speed = fixture_speed(root)
        read = ("epub-chapter", "chapter 1 start")  # stopped in the v1.0.7 baseline: RTF 0.90, first audio 5.9 s
        # RTF 3.2 with first audio unchanged: the stop landed earlier, nothing regressed. Reported, not judged.
        path, flows, _ = self.regression_report(root, {read: (3.2, 5.9)})
        entry = gate.check_device_report(path, "abc", flows, speed)
        self.assertEqual(entry["status"], "pass", entry.get("reason"))
        row = next(r for r in entry["speed"]["regressions"]["compared"] if (r["flow"], r["read"]) == read)
        self.assertEqual((row["rtf"], row["rtf_judged"]), (3.2, False))
        # The same read with first audio 1.6 s later fails, naming the numbers.
        path, flows, _ = self.regression_report(root, {read: (3.2, 7.5)})
        entry = gate.check_device_report(path, "abc", flows, speed)
        self.assertEqual(entry["status"], "fail")
        self.assertIn("epub-chapter / chapter 1 start: first audio 5.90 s -> 7.50 s (+1.60 s", entry["reason"])
        self.assertNotIn("chapter 1 start: RTF", entry["reason"])
        # A completed read's RTF is still judged.
        path, flows, _ = self.regression_report(root, {("story-46s", "whole story"): (0.75, 2.6)})
        self.assertEqual(gate.check_device_report(path, "abc", flows, speed)["status"], "fail")

    def test_an_rtf_line_that_does_not_parse_is_reported_as_not_compared(self):
        root = Path(__file__).resolve().parents[1]
        path, flows, _ = self.regression_report(root)
        data = json.loads(path.read_text(encoding="utf-8"))
        read = next(r for f in data["flows"] if f["name"] == "story-46s" for r in f["reads"])
        read["rtf_line"] = "Real-time factor unavailable"
        path.write_text(json.dumps(data), encoding="utf-8")
        entry = gate.check_device_report(path, "abc", flows, fixture_speed(root))
        self.assertEqual(entry["status"], "pass", entry.get("reason"))
        self.assertIn("story-46s / whole story: RTF not compared, the RTF line 'Real-time factor unavailable' does "
                      "not parse (baseline RTF 0.64)", entry["speed"]["regressions"]["not_compared"])
        # A replay has no RTF in its baseline either: nothing to report there.
        self.assertFalse([n for n in entry["speed"]["regressions"]["not_compared"] if "spoken again" in n])

    @patch.object(gate, "device_speed_check", fixture_speed)
    def test_the_device_stage_applies_the_speed_bars_from_the_gated_commit(self):
        root = Path(__file__).resolve().parents[1]
        path, _ = self.size_report(root, rtf={100: 1.05})
        args = type("A", (), {"device_serial": None, "device_report": str(path), "device_waiver": None})()
        entry = gate.device_stage(args, root, Path(tempfile.mkdtemp()), "abc")
        self.assertEqual(entry["status"], "fail")
        self.assertIn("size 100 (98-100 characters): RTF 1.05", entry["reason"])
        path, _ = self.size_report(root)
        args.device_report = str(path)
        self.assertEqual(gate.device_stage(args, root, Path(tempfile.mkdtemp()), "abc")["status"], "pass")
        path, _, _ = self.regression_report(root, {("story-46s", "whole story"): (0.75, 2.6)})
        args.device_report = str(path)
        entry = gate.device_stage(args, root, Path(tempfile.mkdtemp()), "abc")
        self.assertEqual(entry["status"], "fail")
        self.assertIn("story-46s / whole story: RTF 0.64 -> 0.75", entry["reason"])

    def test_the_ladder_reads_every_fixture_text_in_an_order_shuffled_per_run(self):
        root = Path(__file__).resolve().parents[1]
        df = GATED_SPEED_CHECK(root).__globals__
        fixture = json.loads((root / "crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json").read_text(encoding="utf-8"))
        one, two = df["ladder"]("20261210T000000Z"), df["ladder"]("20261211T000000Z")
        # Every fixture text once, three per size, each naming its source and labelled by size and id.
        self.assertEqual(sorted(r["id"] for r in one), sorted(i["id"] for i in fixture))
        self.assertEqual(sorted({r["size"] for r in one}), df["LADDER"])
        self.assertEqual({sum(1 for r in one if r["size"] == n) for n in df["LADDER"]}, {3})
        texts = {i["id"]: i["text"] for i in fixture}
        for r in one:
            self.assertEqual(r["text"], texts[r["id"]])
            self.assertEqual(r["label"], f"size {r['size']} {r['id']}")
            self.assertEqual(r["source"], f"crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json#{r['id']}")
        self.assertEqual([r["position"] for r in one], list(range(24)))
        # Shuffled per run, and the same run id gives the same order.
        self.assertNotEqual([r["id"] for r in one], [r["id"] for r in two])
        self.assertEqual([r["id"] for r in one], [r["id"] for r in df["ladder"]("20261210T000000Z")])
        self.assertNotEqual([r["id"] for r in one], sorted(r["id"] for r in one))
        # The order effect is reported: a read's place in the run against its RTF over its size's median.
        path, _ = self.size_report(root)
        data = json.loads(path.read_text(encoding="utf-8"))
        order = df["check_speed"](data, baselines={"devices": {}})["order"]
        self.assertEqual(order["reads"], 24)

    def test_a_waiver_is_recorded_beside_what_the_device_stage_found(self):
        root = Path(__file__).resolve().parents[1]
        path, flows = self.device_report(root, commit="other")
        args = type("A", (), {"device_serial": None, "device_report": str(path), "device_waiver": "phone away",
                              "device_waiver_scope": "stage"})()
        entry = gate.device_stage(args, root, Path(tempfile.mkdtemp()), "abc")
        self.assertEqual(entry["status"], "waived")
        self.assertEqual(entry["waiver"], "phone away")
        self.assertEqual(entry["scope"], "stage")
        self.assertEqual(entry["without_waiver"]["status"], "incomplete")
        args.device_waiver = None
        args.device_report = None
        self.assertEqual(gate.device_stage(args, root, Path(tempfile.mkdtemp()), "abc")["status"], "incomplete")

    def test_a_speed_only_waiver_refuses_what_a_whole_stage_waiver_passes(self):
        root = Path(__file__).resolve().parents[1]
        flows = gate.device_flow_names(root)
        failed, _ = self.device_report(root, flows=[{"name": n, "passed": n != "story-154"} for n in flows],
                                       passed=False)
        other, _ = self.device_report(root, commit="other")
        dirty, _ = self.device_report(root, dirty=True)
        partial, _ = self.device_report(root, flows=[{"name": flows[0], "passed": True}])
        missing = Path(tempfile.mkdtemp()) / "none.json"
        cases = {"a failed flow": (failed, "fail", "story-154"),
                 "another commit": (other, "incomplete", "not the gated commit"),
                 "an uncommitted tree": (dirty, "incomplete", "uncommitted changes"),
                 "flows not run": (partial, "incomplete", "flows not run"),
                 "a missing report": (missing, "incomplete", "unreadable device report")}
        for name, (path, status, why) in cases.items():
            with self.subTest(name):
                args = type("A", (), {"device_serial": None, "device_report": str(path),
                                      "device_waiver": "slow phone", "device_waiver_scope": "speed"})()
                entry = gate.device_stage(args, root, Path(tempfile.mkdtemp()), "abc")
                self.assertEqual(entry["status"], status)
                self.assertIn("a speed-only waiver does not cover", entry["reason"])
                self.assertIn(why, entry["reason"])
                self.assertEqual((entry["scope"], entry["waiver"]), ("speed", "slow phone"))
                self.assertNotEqual(gate.evaluate({}, {}, {}, entry), "pass")
                args.device_waiver_scope = "stage"
                entry = gate.device_stage(args, root, Path(tempfile.mkdtemp()), "abc")
                self.assertEqual((entry["status"], entry["scope"]), ("waived", "stage"))
                self.assertEqual(entry["without_waiver"]["status"], status)
        # No report at all, waived: only a whole-stage waiver covers it.
        args = type("A", (), {"device_serial": None, "device_report": None, "device_waiver": "no phone",
                              "device_waiver_scope": "speed"})()
        self.assertEqual(gate.device_stage(args, root, Path(tempfile.mkdtemp()), "abc")["status"], "incomplete")
        args.device_waiver_scope = "stage"
        self.assertEqual(gate.device_stage(args, root, Path(tempfile.mkdtemp()), "abc")["status"], "waived")

    def test_a_speed_only_waiver_passes_a_run_that_missed_only_the_speed_bars(self):
        root = Path(__file__).resolve().parents[1]
        path, flows = self.device_report(root, passed=False)
        slow = lambda data, sizes: {"status": "fail", "problems": ["size 15: RTF 1.54, at or above the bar 1.44"]}
        entry = gate.check_device_report(path, "abc", flows, slow)
        self.assertEqual((entry["status"], entry["functional"]), ("fail", "pass"))
        waived = gate.waive_device(entry, "short reads slow on this phone", "speed")
        self.assertEqual((waived["status"], waived["scope"]), ("waived", "speed"))
        self.assertEqual(waived["without_waiver"]["speed"]["status"], "fail")
        cpu = {k: "pass" for k in ("fmt", "clippy", "build", "test")}
        self.assertEqual(gate.evaluate(cpu, {}, {}, waived), "incomplete")  # the other stages are unrun here
        self.assertNotIn("fail", [waived["status"]])
        # A flow failing as well as the speed bars is still refused.
        failed, _ = self.device_report(root, flows=[{"name": n, "passed": n != flows[-1]} for n in flows],
                                       passed=False)
        entry = gate.check_device_report(failed, "abc", flows, slow)
        self.assertEqual(gate.waive_device(entry, "slow", "speed")["status"], "fail")
        with self.assertRaises(ValueError):
            gate.waive_device(entry, "slow", "everything")

    def test_the_device_gate_records_its_run_times(self):
        root = Path(__file__).resolve().parents[1]
        times = {"started": "2026-12-12T06:00:00Z", "finished": "2026-12-12T07:05:00Z"}
        path, flows = self.device_report(root, **times)
        entry = gate.check_device_report(path, "abc", flows)
        self.assertEqual(entry["run"], times)
        here = ("2026-12-12T08:00:00+00:00", "2026-12-12T08:01:00+00:00")
        # A report read with --device-report: its own run's times.
        got = gate.device_gate_times(entry, *here)
        self.assertEqual((got["started"], got["finished"], got["source"]),
                         ("2026-12-12T06:00:00Z", "2026-12-12T07:05:00Z", "device report"))
        # The same report behind a waiver: still the run's times.
        waived = {"status": "waived", "waiver": "x", "without_waiver": entry}
        self.assertEqual(gate.device_gate_times(waived, *here)["started"], "2026-12-12T06:00:00Z")
        # Flows run on a phone attached here: timed here, the native build included.
        got = gate.device_gate_times(dict(entry, command=["python3"]), *here)
        self.assertEqual((got["started"], got["finished"]), ("2026-12-12T08:00:00Z", "2026-12-12T08:01:00Z"))
        # A report from before device_flows.py recorded its times, or a waiver with nothing behind it: no times,
        # and the release's timing check names the stage.
        path, _ = self.device_report(root)
        old = gate.check_device_report(path, "abc", flows)
        self.assertNotIn("run", old)
        for entry in (old, {"status": "waived", "waiver": "x", "without_waiver": {"status": "incomplete"}}):
            got = gate.device_gate_times(entry, *here)
            self.assertEqual((got["started"], got["finished"]), (None, None))
            self.assertIn("device_gate: no started time (", gate.timings.problems({"device_gate": got},
                                                                                  required=("device_gate",))[0])

    def test_tq1_entry_passes_only_when_the_checks_ran(self):
        self.assertEqual(gate.tq1_entry(None)["status"], "incomplete")
        self.assertIn("tq1: not run", gate.tq1_entry(None)["reason"])
        with tempfile.TemporaryDirectory() as d:
            model = Path(d) / "tq1.gguf"
            model.write_text("model")
            sha = gate.file_sha256(model)
            ran = gate.tq1_entry(model, 0, "PASS  TQ1 ternary arm\n== result: ALL PASS\n", sha)
            self.assertEqual((ran["status"], ran["input"]["sha256_tree"]), ("pass", gate.digest(model)))
            self.assertEqual((ran["sha256"], ran["expected_sha256"]), (sha, sha))
            # The checks passed, but nothing says which model they were meant to pass on: incomplete, not a pass.
            unpinned = gate.tq1_entry(model, 0, "== result: ALL PASS\n")
            self.assertEqual((unpinned["status"], unpinned["sha256"], unpinned["expected_sha256"]),
                             ("incomplete", sha, None))
            self.assertIn("no expected sha256", unpinned["reason"])
            # Planted: a model that is not the expected one fails, whatever the probe said.
            wrong = gate.tq1_entry(model, 0, "== result: ALL PASS\n", "0" * 64)
            self.assertEqual(wrong["status"], "fail")
            self.assertIn(sha, wrong["reason"])
            self.assertEqual(gate.tq1_entry(model, None, "", "0" * 64)["status"], "fail")
            skipped = gate.tq1_entry(model, 0, "== result: PASS, TQ1_0 NOT RUN\n")
            self.assertEqual(skipped["status"], "incomplete")
            self.assertIn("tq1: not run", skipped["reason"])
            self.assertEqual(gate.tq1_entry(model, 1, "== result: SOME FAIL\n")["status"], "fail")
            self.assertEqual(gate.tq1_entry(model)["status"], "incomplete")

    def test_hash_changes_on_file_or_name_change(self):
        with tempfile.TemporaryDirectory() as d:
            f = Path(d) / "a"
            f.write_text("one")
            before = gate.digest(d)
            f.write_text("two")
            self.assertNotEqual(before, gate.digest(d))
            before = gate.digest(d)
            f.rename(Path(d) / "b")
            self.assertNotEqual(before, gate.digest(d))

    def test_gate_missing_and_failed_gpu_and_success(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            (root / "rust-toolchain.toml").write_text('channel = "1.2.3"\n')
            paths = ["QWEN3_TTS_CPP", "QWEN3_TTS_BUILD", "TALKER", "CODEC", "GGML_LIB_DIR",
                     "KITTEN_REPO", "S3_GGUF", "REF_LM", "REF_S3", "REF_COND", "VOICE", "VOXCPM_PARITY_MODEL", "VOXCPM_GGUF"]
            env = {}
            for name in paths:
                p = root / name
                p.mkdir()
                (p / "fixture").write_text(name)
                env[name] = str(p)
            lib = root / "QWEN3_TTS_BUILD" / "ggml" / "src"
            lib.mkdir(parents=True)
            (lib / "lib.a").write_text("library")
            def output(cmd, **kwargs):
                if cmd[0] == "rustc":
                    return "rustc 1.2.3"
                if "status" in cmd:
                    return ""
                if "rev-parse" in cmd and "--show-toplevel" in cmd:
                    return str(root)
                return "abc123"
            model = root / "tq1.gguf"
            model.write_text("tq1 model")
            seen = {}
            def run_case(missing=False, failing=False, tq1=True, probe_result="ALL PASS"):
                run_env = dict(env)
                if missing:
                    del run_env["VOICE"]
                if tq1:
                    run_env["TQ1_GGUF"] = str(model)
                    run_env["TQ1_GGUF_SHA256"] = gate.file_sha256(model)
                def command(cmd, cwd, log, env=None):
                    if cmd[0] == "bash" and "kitten" in cmd[1]:
                        seen["TQ1_GGUF"] = env.get("TQ1_GGUF")
                        log.parent.mkdir(parents=True, exist_ok=True)
                        log.write_text(f"== result: {probe_result}\n")
                    return int(failing and cmd[0] == "bash" and "kitten" in cmd[1])
                args = ["rc_gate.py", "--work", str(root / "scratch"), "--out", str(root / "report.json"),
                        "--no-reuse", "--cpu-stage"]
                with patch.dict(os.environ, run_env, clear=True), patch.object(gate.sys, "argv", args), \
                     patch.object(gate, "python_requirements", return_value=PYTHON_OK), \
                     patch.object(gate.subprocess, "check_output", side_effect=output), \
                     patch.object(gate, "command", side_effect=command), \
                     patch.object(gate, "instrument_proof", return_value={"cpu": {"status": "pass"},
                                                                           "cuda": {"status": "pass"}}),                      patch.object(gate, "device_stage", return_value=DEVICE_OK), \
                     contextlib.redirect_stdout(io.StringIO()):
                    code = gate.main()
                return code, json.loads((root / "report.json").read_text())
            code, report = run_case(missing=True)
            self.assertEqual((code, report["result"], report["gpu"]["kitten"]["status"]), (1, "incomplete", "incomplete"))
            code, report = run_case(failing=True)
            self.assertEqual((code, report["result"], report["gpu"]["kitten"]["status"]), (1, "fail", "fail"))
            code, report = run_case()
            self.assertEqual((code, report["result"], report["gpu"]["qwen"]["status"]), (0, "pass", "pass"))
            self.assertEqual(report["commit"], "abc123")
            tq1 = report["gpu"]["kitten"]["tq1"]
            self.assertEqual((tq1["status"], tq1["input"]["sha256_tree"]), ("pass", gate.digest(model)))
            self.assertEqual(seen["TQ1_GGUF"], str(model.resolve()))
            # No TQ1 model: every other check passes, the report says tq1 was not run, and the gate is incomplete.
            code, report = run_case(tq1=False, probe_result="PASS, TQ1_0 NOT RUN")
            kitten = report["gpu"]["kitten"]
            self.assertEqual((code, report["result"], kitten["status"], kitten["tq1"]["status"]),
                             (1, "incomplete", "pass", "incomplete"))
            self.assertIn("tq1: not run", kitten["tq1"]["reason"])
            self.assertIsNone(seen["TQ1_GGUF"])
            # A model was given but the probe's own result line says its TQ1 checks did not run.
            code, report = run_case(probe_result="PASS, TQ1_0 NOT RUN")
            self.assertEqual((code, report["result"], report["gpu"]["kitten"]["tq1"]["status"]), (1, "incomplete", "incomplete"))
            code, report = run_case(failing=True)
            self.assertEqual(report["gpu"]["kitten"]["tq1"]["status"], "fail")


def git(repo, *args):
    return subprocess.run(["git", "-C", str(repo), *args], check=True, capture_output=True, text=True).stdout.strip()


def make_repo(path):
    """A small repository shaped like this one: an engine crate, the core crate, a lockfile and some docs."""
    git(path.parent, "init", "-q", str(path))
    git(path, "config", "user.email", "gate@example.invalid")
    git(path, "config", "user.name", "gate test")
    git(path, "config", "commit.gpgsign", "false")
    git(path, "config", "core.autocrlf", "false")
    files = {"rust-toolchain.toml": 'channel = "1.2.3"\n', "Cargo.lock": "lock\n", "Cargo.toml": "[workspace]\n",
             "crates/ggtts-core/src/lib.rs": "core\n", "crates/ggtts-qwen3-tts/src/lib.rs": "qwen\n",
             "crates/ggtts-qwen3-tts/scripts/cuda_probe.sh": "probe\n", "crates/ggtts-kitten/src/lib.rs": "kitten\n",
             "crates/ggtts-kitten/scripts/cuda_probe.sh": "probe\n", "crates/ggtts-voxcpm/src/lib.rs": "voxcpm\n",
             "crates/ggtts-voxcpm/scripts/cuda_probe.sh": "probe\n", "docs/notes.md": "notes\n"}
    for rel, text in files.items():
        (path / rel).parent.mkdir(parents=True, exist_ok=True)
        (path / rel).write_text(text)
    return commit(path, "start")


def commit(repo, message, **changes):
    for rel, text in changes.items():
        (repo / rel).parent.mkdir(parents=True, exist_ok=True)
        (repo / rel).write_text(text)
    git(repo, "add", "-A")
    git(repo, "commit", "-q", "--allow-empty", "-m", message)
    return git(repo, "rev-parse", "HEAD")


QWEN_PATHS = ["Cargo.lock", "Cargo.toml", "crates/ggtts-core", "crates/ggtts-ggml-sys", "crates/ggtts-qwen3-tts",
              "rust-toolchain.toml"]
MACHINE = {"gpu": "NVIDIA GeForce RTX 3080 Ti", "driver": "566.03", "cuda_home": "/usr/local/cuda-12.6",
           "cuda_toolkit": "Cuda compilation tools, release 12.6, V12.6.85", "rustflags": "",
           "cargo_encoded_rustflags": ""}
INPUTS = {"TALKER": {"path": "/models/talker.gguf", "sha256_tree": "aa"}, "QWEN3_TTS_CPP": {"path": "/ref"},
          "reference_commit": "r1", **MACHINE}


def passing(commit_sha, **gpu):
    return {"schema": gate.SCHEMA, "result": "pass", "commit": commit_sha, "gpu": gpu}


class ReuseTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)  # git objects are read-only on Windows
        self.repo = Path(self.tmp.name) / "repo"
        self.base = make_repo(self.repo)
        self.prev = passing(self.base, qwen={"status": "pass", "inputs": INPUTS, "log": "/old/qwen.log"})

    def tearDown(self):
        self.tmp.cleanup()

    def reuse(self, commit_sha, inputs=INPUTS, previous=None, name="qwen", tq1=None, paths=QWEN_PATHS):
        return gate.reuse_probe(self.repo, previous or self.prev, "/reports/rc-gate.json", name, commit_sha, paths,
                                inputs, tq1)

    def test_an_unchanged_input_set_reuses(self):
        later = commit(self.repo, "docs only", **{"docs/notes.md": "more notes\n"})
        entry, why = self.reuse(later, inputs=dict(INPUTS, TALKER={"path": "/elsewhere", "sha256_tree": "aa"}))
        self.assertIsNone(why)
        self.assertEqual(entry["status"], "pass")
        self.assertEqual(entry["note"], f"reused from {self.base} (/reports/rc-gate.json)")
        self.assertEqual(entry["reused"]["commit"], self.base)
        self.assertEqual(entry["inputs"]["TALKER"]["path"], "/elsewhere")
        self.assertEqual(entry["log"], "/old/qwen.log")

    def test_a_touched_input_reruns(self):
        for rel in ("crates/ggtts-core/src/lib.rs", "crates/ggtts-qwen3-tts/scripts/cuda_probe.sh", "Cargo.lock",
                    "crates/ggtts-ggml-sys/ggml-pin"):
            later = commit(self.repo, "touch " + rel, **{rel: "changed " + rel + "\n"})
            entry, why = self.reuse(later)
            self.assertIsNone(entry, rel)
            self.assertIn(rel, why)

    def test_another_engines_crate_does_not_rerun_this_probe(self):
        later = commit(self.repo, "kitten", **{"crates/ggtts-kitten/src/lib.rs": "kitten 2\n"})
        entry, _ = self.reuse(later)
        self.assertIsNotNone(entry)

    def test_a_changed_model_hash_reruns(self):
        later = commit(self.repo, "docs", **{"docs/notes.md": "x\n"})
        for inputs in (dict(INPUTS, TALKER={"path": "/models/talker.gguf", "sha256_tree": "bb"}),
                       dict(INPUTS, reference_commit="r2"),
                       {k: v for k, v in INPUTS.items() if k != "TALKER"}):
            entry, why = self.reuse(later, inputs=inputs)
            self.assertIsNone(entry)
            self.assertIn("sha256", why)

    def test_a_different_machine_reruns(self):
        # The same commit: only the machine differs, and the reason names what.
        for key, value in (("driver", "570.10"), ("cuda_toolkit", "Cuda compilation tools, release 12.8, V12.8.61"),
                           ("gpu", "NVIDIA GeForce RTX 4090"), ("cuda_home", "/usr/local/cuda-12.8"),
                           ("rustflags", "-C target-cpu=native"), ("cargo_encoded_rustflags", "-Ctarget-cpu=native")):
            entry, why = self.reuse(self.base, inputs=dict(INPUTS, **{key: value}))
            self.assertIsNone(entry, key)
            self.assertIn("the machine differs", why)
            self.assertIn(key, why)
            self.assertIn(value, why)
        # A report from before the machine was recorded, or a machine field left out now, is a difference too.
        entry, why = self.reuse(self.base, inputs={k: v for k, v in INPUTS.items() if k != "driver"})
        self.assertIsNone(entry)
        self.assertIn("driver", why)
        self.assertIsNotNone(self.reuse(self.base)[0])

    def test_an_unreadable_machine_field_never_reuses(self):
        # Equal is not enough: "unavailable" on both sides compares equal and proves nothing about the machine.
        for key, value in (("cuda_toolkit", "unavailable (FileNotFoundError)"), ("gpu", "unavailable"),
                           ("driver", "unavailable")):
            unread = dict(INPUTS, **{key: value})
            prev = passing(self.base, qwen={"status": "pass", "inputs": unread})
            entry, why = self.reuse(self.base, inputs=unread, previous=prev)
            self.assertIsNone(entry, key)
            self.assertIn(f"{key} (earlier and now)", why)
            entry, why = self.reuse(self.base, inputs=unread)
            self.assertIsNone(entry, key)
            self.assertIn(f"{key} (now)", why)

    def test_a_failed_earlier_report_never_reuses(self):
        later = commit(self.repo, "docs", **{"docs/notes.md": "x\n"})
        report = Path(self.tmp.name) / "rc-gate.json"
        # Planted: the same earlier report, its result failed (and, separately, its probe failed under a passing result).
        report.write_text(json.dumps(dict(self.prev, result="fail")))
        loaded, why = gate.load_previous(report)
        self.assertIsNone(loaded)
        self.assertIn("did not pass", why)
        failed_probe = passing(self.base, qwen={"status": "fail", "inputs": INPUTS})
        entry, why = self.reuse(later, previous=failed_probe)
        self.assertIsNone(entry)
        self.assertIn("did not pass", why)
        entry, why = gate.reuse_probe(self.repo, None, report, "qwen", later, QWEN_PATHS, INPUTS)
        self.assertIsNone(entry)

    def test_a_missing_or_other_schema_report_never_reuses(self):
        report = Path(self.tmp.name) / "rc-gate.json"
        self.assertIn("no earlier report", gate.load_previous(report)[1])
        old = dict(self.prev)
        del old["schema"]  # every report written before reuse existed
        report.write_text(json.dumps(old))
        self.assertIn("schema", gate.load_previous(report)[1])
        report.write_text(json.dumps(dict(self.prev, schema="ggtts-rc-gate/1")))
        self.assertIsNone(gate.load_previous(report)[0])
        report.write_text("{not json")
        self.assertIsNone(gate.load_previous(report)[0])
        report.write_text(json.dumps(self.prev))
        self.assertEqual(gate.load_previous(report)[0]["commit"], self.base)

    def test_a_reused_entry_is_compared_from_where_the_probe_ran(self):
        # The earlier report itself reused the probe from `base`. Planted: core changed between base and that report.
        middle = commit(self.repo, "core", **{"crates/ggtts-core/src/lib.rs": "core 2\n"})
        chained = passing(middle, qwen={"status": "pass", "inputs": INPUTS,
                                        "reused": {"commit": self.base, "report": "/reports/first.json"}})
        entry, why = self.reuse(middle, previous=chained)
        self.assertIsNone(entry)
        self.assertIn("crates/ggtts-core", why)
        # Without that change the origin is carried forward, not the intermediate report.
        repo2 = Path(self.tmp.name) / "repo2"
        first = make_repo(repo2)
        second = commit(repo2, "docs", **{"docs/notes.md": "y\n"})
        chained = passing(second, qwen={"status": "pass", "inputs": INPUTS,
                                        "reused": {"commit": first, "report": "/reports/first.json"}})
        entry, why = gate.reuse_probe(repo2, chained, "/reports/second.json", "qwen", second, QWEN_PATHS, INPUTS)
        self.assertEqual(entry["note"], f"reused from {first} (/reports/first.json)")

    def test_an_unknown_earlier_commit_never_reuses(self):
        entry, why = self.reuse(self.base, previous=passing("0" * 40, qwen={"status": "pass", "inputs": INPUTS}))
        self.assertIsNone(entry)
        self.assertIn("cannot compare", why)

    def test_kitten_reuse_needs_the_same_tq1_model_and_its_expected_hash(self):
        later = commit(self.repo, "docs", **{"docs/notes.md": "x\n"})
        tq1 = {"status": "pass", "sha256": "t1", "expected_sha256": "t1", "input": {"path": "/m", "sha256_tree": "x"}}
        prev = passing(self.base, kitten={"status": "pass", "inputs": INPUTS, "tq1": tq1})
        now = {"status": "incomplete", "sha256": "t1", "expected_sha256": "t1", "input": {"path": "/n", "sha256_tree": "x"}}
        entry, why = self.reuse(later, previous=prev, name="kitten", tq1=now)
        self.assertIsNone(why)
        self.assertEqual((entry["tq1"]["status"], entry["tq1"]["input"]["path"]), ("pass", "/n"))
        for planted in (dict(now, sha256="t2"), dict(now, expected_sha256=None), None):
            entry, why = self.reuse(later, previous=prev, name="kitten", tq1=planted)
            self.assertIsNone(entry, planted)
            self.assertIn("TQ1_0", why)


def check_run(name, conclusion="success", status="completed", app="github-actions"):
    return {"name": name, "status": status, "conclusion": conclusion if status == "completed" else None,
            "app": {"slug": app}}


class CiChecksTest(unittest.TestCase):
    def api(self, overrides):
        def call(path):
            name = next(n for n in gate.REQUIRED_CI_CHECKS if gate._quote(n) in path)
            return {"check_runs": overrides.get(name, [check_run(name)])}
        return call

    def test_green_ci_skips_the_cpu_stage(self):
        ok, detail = gate.ci_cpu_checks("o/r", "abc", self.api({}))
        self.assertTrue(ok)
        self.assertEqual(set(detail["checks"].values()), {"success"})

    def test_anything_but_success_on_a_required_check_is_not_a_pass(self):
        name = gate.REQUIRED_CI_CHECKS[1]
        for planted in ([check_run(name, "failure")], [check_run(name, "skipped")], [check_run(name, "cancelled")],
                        [check_run(name, status="in_progress")], [], [check_run(name, app="someone-else")],
                        [check_run(name), check_run(name, "failure")]):
            ok, detail = gate.ci_cpu_checks("o/r", "abc", self.api({name: planted}))
            self.assertFalse(ok, planted)
            self.assertNotEqual(detail["checks"][name], "success")

    def test_an_unreadable_api_is_not_a_pass(self):
        def broken(path):
            raise subprocess.CalledProcessError(1, ["gh"])
        self.assertFalse(gate.ci_cpu_checks("o/r", "abc", broken)[0])


class PythonRequirementsTest(unittest.TestCase):
    def test_a_missing_or_wrong_package_is_named_with_its_requirements_file(self):
        with tempfile.TemporaryDirectory() as d:
            req = Path(d) / "instruments/req.txt"
            req.parent.mkdir()
            req.write_text("# comment\nggtts-surely-absent-package==1.0\n\n")
            with patch.object(gate, "PYTHON_REQUIREMENTS", ("instruments/req.txt",)):
                result = gate.python_requirements(d, sys.executable)
                self.assertEqual(len(result["problems"]), 1)
                self.assertIn("ggtts-surely-absent-package is not installed", result["problems"][0])
                self.assertIn("instruments/req.txt", result["problems"][0])
                req.write_text("librosa==0.11.0\nnumpy\n")
                fake = subprocess.CompletedProcess([], 0, json.dumps({"librosa": "0.10.2", "numpy": "1.0"}), "")
                with patch.object(gate.subprocess, "run", return_value=fake):
                    result = gate.python_requirements(d, "py")
                self.assertEqual(result["problems"], ["librosa 0.10.2 is installed for py; instruments/req.txt requires 0.11.0"])
                fake = subprocess.CompletedProcess([], 0, json.dumps({"librosa": "0.11.0", "numpy": "2.0"}), "")
                with patch.object(gate.subprocess, "run", return_value=fake):
                    self.assertEqual(gate.python_requirements(d, "py")["problems"], [])

    def test_the_shipped_requirements_files_parse(self):
        root = Path(__file__).resolve().parent.parent
        for rel in gate.PYTHON_REQUIREMENTS:
            self.assertIn("librosa", gate.read_requirements(root / rel))


class MachineTest(unittest.TestCase):
    def test_device_identity_reads_the_query_log(self):
        with tempfile.TemporaryDirectory() as d:
            log = Path(d) / "device.log"
            log.write_text("$ nvidia-smi --query-gpu=name,driver_version --format=csv,noheader\n"
                           "NVIDIA GeForce RTX 3080 Ti, 566.03\nNVIDIA RTX A2000, 566.03\n")
            self.assertEqual(gate.device_identity(log),
                             ("NVIDIA GeForce RTX 3080 Ti | NVIDIA RTX A2000", "566.03 | 566.03"))
            log.write_text("$ nvidia-smi\nNVIDIA-SMI has failed\n")
            self.assertEqual(gate.device_identity(log), (None, None))
            self.assertEqual(gate.device_identity(Path(d) / "absent.log"), (None, None))

    @unittest.skipUnless(os.name == "posix", "a shell-script nvcc")
    def test_cuda_toolkit_and_machine_inputs(self):
        with tempfile.TemporaryDirectory() as d:
            home = Path(d) / "cuda-12.6"
            (home / "bin").mkdir(parents=True)
            nvcc = home / "bin" / "nvcc"
            nvcc.write_text("#!/bin/sh\necho 'nvcc: NVIDIA (R) Cuda compiler driver'\n"
                            "echo 'Cuda compilation tools, release 12.6, V12.6.85'\necho 'Build cuda_12.6.r12.6/compiler.1'\n")
            nvcc.chmod(0o755)
            self.assertEqual(gate.cuda_toolkit(home),
                             "Cuda compilation tools, release 12.6, V12.6.85 / Build cuda_12.6.r12.6/compiler.1")
            self.assertTrue(gate.cuda_toolkit(Path(d) / "none").startswith("unavailable"))
            link = Path(d) / "cuda"
            link.symlink_to(home)
            log = Path(d) / "device.log"
            log.write_text("NVIDIA GeForce RTX 3080 Ti, 566.03\n")
            with patch.dict(os.environ, {"CUDA_HOME": str(link), "RUSTFLAGS": "-C opt-level=2",
                                         "CARGO_ENCODED_RUSTFLAGS": "-Cdebuginfo=0"}):
                machine = gate.machine_inputs(True, log)
                self.assertEqual(machine, {"gpu": "NVIDIA GeForce RTX 3080 Ti", "driver": "566.03",
                                           "cuda_home": str(home.resolve()), "cuda_toolkit": gate.cuda_toolkit(home),
                                           "rustflags": "-C opt-level=2", "cargo_encoded_rustflags": "-Cdebuginfo=0"})
                self.assertEqual(gate.machine_inputs(False, log)["gpu"], "unavailable")
            self.assertEqual(set(machine), set(gate.MACHINE_KEYS))


class MainTest(unittest.TestCase):
    """The gate end to end on a real repository, with the cargo, probe and GPU commands replaced."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
        self.top = Path(self.tmp.name)
        self.repo = self.top / "repo"
        self.base = make_repo(self.repo)
        names = ["QWEN3_TTS_CPP", "QWEN3_TTS_BUILD", "TALKER", "CODEC", "GGML_LIB_DIR", "KITTEN_REPO", "S3_GGUF",
                 "REF_LM", "REF_S3", "REF_COND", "VOICE", "VOXCPM_PARITY_MODEL", "VOXCPM_GGUF"]
        # The real environment (git on Windows needs it), less anything the gate reads.
        self.env = {k: v for k, v in os.environ.items()
                    if k not in names and not k.startswith(("TQ1_", "GGTTS_", "GPU_WAIT"))}
        for name in ["QWEN3_TTS_CPP", "QWEN3_TTS_BUILD", "TALKER", "CODEC", "GGML_LIB_DIR", "KITTEN_REPO", "S3_GGUF",
                     "REF_LM", "REF_S3", "REF_COND", "VOICE", "VOXCPM_PARITY_MODEL", "VOXCPM_GGUF"]:
            p = self.top / "inputs" / name
            p.mkdir(parents=True)
            (p / "fixture").write_text(name)
            self.env[name] = str(p)
        lib = self.top / "inputs" / "QWEN3_TTS_BUILD" / "ggml" / "src"
        lib.mkdir(parents=True)
        (lib / "lib.a").write_text("library")
        model = self.top / "inputs" / "tq1.gguf"
        model.write_text("tq1 model")
        self.env.update(TQ1_GGUF=str(model), TQ1_GGUF_SHA256=gate.file_sha256(model))
        self.gpu = "NVIDIA GeForce RTX 3080 Ti, 566.03"
        self.toolkit = "Cuda compilation tools, release 12.6, V12.6.85"

    def tearDown(self):
        self.tmp.cleanup()

    def run_gate(self, *extra, python=PYTHON_OK, ci=(False, {})):
        calls = []
        real = subprocess.check_output

        def output(cmd, **kwargs):
            if cmd[0] == "rustc":
                return "rustc 1.2.3"
            if cmd[:2] == ["git", "rev-parse"] and "--show-toplevel" in cmd:
                return str(self.repo)
            if cmd[:3] == ["git", "-C", self.env["QWEN3_TTS_CPP"]]:
                return "reference-commit"
            return real(cmd, **kwargs)

        def command(cmd, cwd, log, env=None):
            calls.append(cmd)
            if cmd[0] == "nvidia-smi":
                log.parent.mkdir(parents=True, exist_ok=True)
                log.write_text("$ nvidia-smi\n" + self.gpu + "\n")
            if cmd[0] == "bash" and "kitten" in cmd[1]:
                log.parent.mkdir(parents=True, exist_ok=True)
                log.write_text("== result: ALL PASS\n")
            return 0

        args = ["rc_gate.py", "--work", str(self.top / "scratch"), "--out", str(self.top / "rc-gate.json"), *extra]
        with patch.dict(os.environ, self.env, clear=True), patch.object(gate.sys, "argv", args), \
             patch.object(gate.subprocess, "check_output", side_effect=output), \
             patch.object(gate, "command", side_effect=command), \
             patch.object(gate, "python_requirements", return_value=python), \
             patch.object(gate, "github_repo", return_value="o/r"), \
             patch.object(gate, "ci_cpu_checks", return_value=ci), \
             patch.object(gate, "crate_paths", side_effect=lambda work, name: {
                 gate.PROBES[name]["script"].split("/scripts")[0]}), \
             patch.object(gate, "cuda_toolkit", side_effect=lambda home: self.toolkit), \
             patch.object(gate, "instrument_proof", return_value={"cpu": {"status": "pass"}, "cuda": {"status": "pass"}}),              patch.object(gate, "device_stage", return_value=DEVICE_OK), \
             contextlib.redirect_stdout(io.StringIO()):
            code = gate.main()
        report = json.loads((self.top / "rc-gate.json").read_text())
        probes = [c[1] for c in calls if c[0] == "bash"]
        cargo = [c[1] for c in calls if c[0] == "cargo"]
        return code, report, probes, cargo

    def test_reuse_skips_unchanged_probes_and_reruns_touched_ones(self):
        code, report, probes, _ = self.run_gate()
        self.assertEqual((code, report["result"], report["schema"]), (0, "pass", gate.SCHEMA))
        self.assertEqual(len(probes), len(gate.PROBES))
        self.assertIn("no earlier report", report["reuse"]["refused"])
        commit(self.repo, "docs", **{"docs/notes.md": "x\n"})
        code, report, probes, _ = self.run_gate()
        self.assertEqual((code, report["result"], probes), (0, "pass", []))
        for name in ("qwen", "kitten", "voxcpm"):
            self.assertTrue(report["gpu"][name]["note"].startswith(f"reused from {self.base} ("), report["gpu"][name])
            self.assertTrue(Path(report["gpu"][name]["reused"]["report"]).is_file())
        commit(self.repo, "kitten", **{"crates/ggtts-kitten/src/lib.rs": "kitten 2\n"})
        code, report, probes, _ = self.run_gate()
        self.assertEqual((code, report["result"]), (0, "pass"))
        self.assertEqual([("kitten" in p) for p in probes], [True])
        self.assertIn("crates/ggtts-kitten", report["gpu"]["kitten"]["reuse_refused"])
        self.assertIn("reused", report["gpu"]["qwen"])
        code, report, probes, _ = self.run_gate("--no-reuse")
        self.assertEqual((code, len(probes), report["reuse"]["refused"]), (0, len(gate.PROBES), "--no-reuse"))
        # A changed model hash reruns the probe that reads it.
        (Path(self.env["TALKER"]) / "fixture").write_text("another talker")
        code, report, probes, _ = self.run_gate()
        self.assertEqual([("qwen" in p) for p in probes], [True])
        self.assertIn("sha256", report["gpu"]["qwen"]["reuse_refused"])

    def assert_reruns(self, probes, report, names, reason):
        self.assertEqual(sorted(p.split("/")[1] for p in probes), sorted(f"ggtts-{n}" for n in names))
        for name, crate in (("qwen", "qwen3-tts"), ("kitten", "kitten"), ("voxcpm", "voxcpm")):
            if crate in names:
                self.assertIn(reason, report["gpu"][name]["reuse_refused"])
            else:
                self.assertIn("reused", report["gpu"][name])

    def test_the_machine_is_an_input(self):
        names = ("qwen3-tts", "kitten", "voxcpm")
        self.run_gate()
        code, report, probes, _ = self.run_gate()
        self.assertEqual((code, probes), (0, []))
        self.assertEqual(report["gpu"]["qwen"]["inputs"]["driver"], "566.03")
        self.assertEqual(report["machine"]["cuda_toolkit"], self.toolkit)
        # The same commit throughout: a driver upgrade, a toolkit upgrade, another card, then RUSTFLAGS.
        self.gpu = "NVIDIA GeForce RTX 3080 Ti, 570.10"
        code, report, probes, _ = self.run_gate()
        self.assert_reruns(probes, report, names, "driver '566.03' -> '570.10'")
        self.toolkit = "Cuda compilation tools, release 12.8, V12.8.61"
        code, report, probes, _ = self.run_gate()
        self.assert_reruns(probes, report, names, "cuda_toolkit")
        self.gpu = "NVIDIA GeForce RTX 4090, 570.10"
        code, report, probes, _ = self.run_gate()
        self.assert_reruns(probes, report, names, "gpu 'NVIDIA GeForce RTX 3080 Ti' -> 'NVIDIA GeForce RTX 4090'")
        self.env["RUSTFLAGS"] = "-C target-cpu=native"
        code, report, probes, _ = self.run_gate()
        self.assert_reruns(probes, report, names, "rustflags")
        self.assertEqual(report["result"], "pass")
        code, report, probes, _ = self.run_gate()
        self.assertEqual(probes, [])

    def test_nvcc_or_nvidia_smi_missing_in_both_runs_reruns(self):
        names = ("qwen3-tts", "kitten", "voxcpm")
        # No nvcc under CUDA_HOME in either run (a prebuilt GGML_LIB_DIR lets the probes pass without one).
        self.toolkit = "unavailable (FileNotFoundError)"
        code, report, probes, _ = self.run_gate()
        self.assertEqual((code, report["result"], len(probes)), (0, "pass", len(gate.PROBES)))
        code, report, probes, _ = self.run_gate()
        self.assertEqual(report["result"], "pass")
        self.assert_reruns(probes, report, names, "cuda_toolkit (earlier and now)")
        # nvidia-smi answers with nothing readable, in both runs.
        self.toolkit = "Cuda compilation tools, release 12.6, V12.6.85"
        self.gpu = "NVIDIA-SMI has failed because it could not communicate with the NVIDIA driver"
        self.run_gate()
        code, report, probes, _ = self.run_gate()
        self.assert_reruns(probes, report, names, "gpu (earlier and now)")
        self.assertIn("driver (earlier and now)", report["gpu"]["qwen"]["reuse_refused"])

    def test_cargo_config_and_instrument_files_are_inputs(self):
        self.run_gate()
        commit(self.repo, "cargo config", **{".cargo/config.toml": '[build]\nrustflags = ["-C", "target-cpu=native"]\n'})
        code, report, probes, _ = self.run_gate()
        self.assert_reruns(probes, report, ("qwen3-tts", "kitten", "voxcpm"), ".cargo/config.toml")
        for rel in ("instruments/instruments.yaml", "docs/instruments/instruments.schema.json"):
            commit(self.repo, rel, **{rel: "changed\n"})
            code, report, probes, _ = self.run_gate()
            # Kitten and VoxCPM both build ggtts-cli, which reads the instrument catalogue.
            self.assert_reruns(probes, report, ("kitten", "voxcpm"), rel)
        # Files only the crates' own tests read are not inputs.
        commit(self.repo, "scripts", **{"scripts/elsewhere.py": "x\n"})
        code, report, probes, _ = self.run_gate()
        self.assertEqual(probes, [])

    def test_cpu_stage_comes_from_green_ci_or_runs_here(self):
        code, report, _, cargo = self.run_gate("--no-reuse", ci=(True, {"commit": self.base, "checks": {}}))
        self.assertEqual((code, report["cpu_source"]["mode"], cargo), (0, "ci", []))
        self.assertEqual(report["cpu"], dict.fromkeys(("fmt", "clippy", "build", "test"), "pass"))
        # Planted: CI has a failed required check, so the gate runs the stage itself.
        code, report, _, cargo = self.run_gate("--no-reuse", ci=(False, {"checks": {"x": "failure"}}))
        self.assertEqual((report["cpu_source"]["mode"], cargo), ("local", ["fmt", "clippy", "build", "test"]))
        code, report, _, cargo = self.run_gate("--no-reuse", "--cpu-stage", ci=(True, {}))
        self.assertEqual((report["cpu_source"]["reason"], len(cargo)), ("--cpu-stage", 4))

    def test_the_report_records_the_cuda_and_device_gates_times(self):
        code, report, _, _ = self.run_gate()
        self.assertEqual((code, report["result"]), (0, "pass"))
        cuda = report["stages"]["cuda_gate"]
        self.assertEqual(gate.timings.problems(report["stages"], required=("cuda_gate",)), [])
        # Stage times are to the second, the report's own to the microsecond.
        self.assertLessEqual(gate.timings.stamp(report["started"]), cuda["started"])
        self.assertLessEqual(cuda["finished"], gate.timings.stamp(report["finished"]))
        # The stubbed device stage read no report, so its stage is recorded without times, saying why.
        device = report["stages"]["device_gate"]
        self.assertEqual((device["started"], device["finished"]), (None, None))
        self.assertTrue(device["reason"])
        # Nothing the report carried before is dropped.
        for key in ("schema", "started", "commit", "cpu", "gpu", "instrument", "device", "result", "reuse", "limits",
                    "machine", "finished"):
            self.assertIn(key, report)

    def test_missing_python_packages_stop_the_gate_before_any_build(self):
        missing = {"interpreter": "py", "packages": {}, "problems": [
            "librosa is not installed for py (required by instruments/examples/python/loudness-ends/requirements.txt)"]}
        code, report, probes, cargo = self.run_gate(python=missing)
        self.assertEqual((code, report["result"], probes, cargo), (1, "incomplete", [], []))
        self.assertIn("librosa", report["error"])
        self.assertIn("loudness-ends/requirements.txt", report["error"])


if __name__ == "__main__":
    unittest.main()
