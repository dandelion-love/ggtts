"""device_flows.py's dart-defines stay short enough for a Windows command line (#982).

Flutter hands every dart-define to Gradle on its command line. The flow texts (with the size ladder) once went there
as one base64 define, and Gradle failed on Windows with "The command line is too long". They now travel as a file.
"""

import importlib.util
import json
import pathlib
import tempfile
import unittest
import zipfile
from unittest.mock import patch

MODULE = pathlib.Path(__file__).with_name("device_flows.py")
spec = importlib.util.spec_from_file_location("device_flows", MODULE)
flows = importlib.util.module_from_spec(spec)
spec.loader.exec_module(flows)
audio_spec = importlib.util.spec_from_file_location("storybook_audio", MODULE.with_name("storybook_audio.py"))
audio = importlib.util.module_from_spec(audio_spec)
audio_spec.loader.exec_module(audio)


class BaselineTest(unittest.TestCase):
    def test_short_calibration_replays_only_the_historical_filters(self):
        with patch.dict(flows.os.environ, {}, clear=True), patch.object(flows, "git_head", return_value=""):
            chosen = [flows.LADDER_FLOW]
            self.assertNotIn("FLOW_RENDER", flows.flow_defines("clean", chosen))
            for mode in ("off", "on"):
                filters = {"FLOW_SIZES": "15,20,25,30", "FLOW_RENDER": mode}
                flows.os.environ.update(filters)
                defines = flows.flow_defines("short", chosen)
                self.assertEqual({k: defines[k] for k in filters}, filters)
                with self.assertRaises(SystemExit):
                    flows.flow_defines("mixed", chosen + ["fresh-install"])
            del flows.os.environ["FLOW_RENDER"]
            with self.assertRaises(SystemExit):
                flows.flow_defines("partial", chosen)

    def test_cold_candidate_is_replayable_without_changing_the_reference(self):
        data = flows.ROOT / "benchmarks/calibration/fold5-30.json"
        runs = json.loads(data.read_text(encoding="utf-8"))
        self.assertEqual(len({r["run_id"] for r in runs}), 4)
        self.assertEqual(len({r["commit"] for r in runs[:3]}), 1)
        self.assertEqual(len({r["native_sha256"] for r in runs}), 1)
        labels = {r["label"] for r in flows.ladder()}
        for run in runs:
            self.assertFalse(run["dirty"])
            self.assertEqual(run["model"], "SM-F946W")
            self.assertLessEqual(max(run["temperature_c"].values()), 33)
            self.assertCountEqual(run["order"], labels)
            self.assertEqual(set(run["reads"]), labels)
            self.assertTrue(all(r["ended"] == "completed" for r in run["reads"].values()))
            raw = json.loads(data.with_name(f"ladder-{run['run_id']}.json").read_text(encoding="utf-8"))
            self.assertEqual(raw["commit"], run["commit"])
            self.assertEqual(raw["native"]["libggtts_ffi.so"], run["native_sha256"])
            self.assertTrue(raw["ladder_passed"])
            self.assertFalse(raw["cool_down"]["timed_out"])
            self.assertEqual(raw["cool_down"]["end"], run["temperature_c"])
            self.assertEqual([row["label"] for row in raw["reads"]], run["order"])
            for row in raw["reads"]:
                self.assertEqual(run["reads"][row["label"]], {
                    "rtf": flows.parse_rtf(row["rtf_line"]), "first_audio_s": row["first_audio_s"],
                    "ended": row["ended"],
                })
        candidate = json.loads(data.with_name("fold5-30-candidate.json").read_text(encoding="utf-8"))
        short = sorted(label for label in labels if label.startswith("size 30 "))
        self.assertEqual(sorted(candidate), short)
        self.assertEqual(len(short), 3)
        for metric, expected, later in (("rtf", 1.03, 1.12), ("first_audio_s", 8.9, 10.0)):
            by_text = [flows._median([r["reads"][label][metric] for r in runs[:3]]) for label in short]
            self.assertEqual([candidate[label][metric] for label in short], by_text)
            self.assertEqual(flows._median(by_text), expected)
            self.assertEqual(flows._median([runs[3]["reads"][label][metric] for label in short]), later)

    def test_incomplete_ladder_never_replaces_a_whole_flow(self):
        rungs = flows.ladder()
        reads = [{"label": rung["label"], "ended": "completed", "rtf_line": "RTF 0.9",
                  "first_audio_s": 1.2} for rung in rungs]

        def report(declared, observed):
            return {"phone": {"model": "test"}, "commit": "abc", "dirty": False, "ladder": declared,
                    "flows": [{"name": flows.LADDER_FLOW, "passed": True, "reads": observed}]}

        with tempfile.TemporaryDirectory() as folder:
            path = pathlib.Path(folder) / "baseline.json"
            source = pathlib.Path(folder) / "report.json"
            source.write_text(json.dumps(report(rungs, reads)), encoding="utf-8")
            self.assertEqual(flows.record_baseline(source, "v1", path), 0)
            original = path.read_bytes()
            for declared, observed in (
                (rungs[:-1], reads[:-1]), (rungs, reads[:-1]), (rungs, reads + reads[:1]),
                (rungs, reads[:-1] + [dict(reads[-1], ended="stopped")]),
                (rungs, reads[:-1] + [dict(reads[-1], first_audio_s=None)]),
                (rungs, reads[:-1] + [dict(reads[-1], rtf_line="unmeasured")]),
                (rungs[:-1] + [dict(rungs[-1], source="wrong")], reads),
            ):
                source.write_text(json.dumps(report(declared, observed)), encoding="utf-8")
                self.assertEqual(flows.record_baseline(source, "v2", path), 1)
                self.assertEqual(path.read_bytes(), original)


class DefinesTest(unittest.TestCase):
    def test_every_flow_runs_with_short_defines(self):
        defines = flows.flow_defines("20261209T000000Z", list(flows.FLOWS))
        self.assertEqual(defines["FLOW_TEXTS_FILE"], flows.TEXTS_FILE)
        self.assertNotIn("FLOW_TEXTS", defines)
        self.assertLessEqual(sum(len(k) + len(v) for k, v in defines.items()), flows.DEFINES_LIMIT)

    def test_the_texts_would_not_fit_as_a_define(self):
        # The control: what the texts cost as a define, which is why they travel as a file.
        size = len(json.dumps(flows.texts(), ensure_ascii=False).encode())
        self.assertGreater(size * 4 // 3, flows.DEFINES_LIMIT)
        self.assertIn("ladder", flows.texts())

    def test_a_define_over_the_limit_refuses(self):
        with self.assertRaises(SystemExit):
            flows.flow_defines("x" * (flows.DEFINES_LIMIT + 1), ["short-line"])


class FakePhone:
    """An adb stand-in: temperatures from a list (one reading per call, the last repeated), the app's files as a
    dict, and every shell command kept."""

    def __init__(self, temps):
        self.temps, self.files, self.commands = list(temps), {}, []

    def shell(self, cmd, check=True, timeout=120):
        self.commands.append(cmd)
        if cmd == "dumpsys battery":
            bat, _ = self.temps[0]
            return f"Current Battery Service state:\n  level: 80\n  temperature: {int(bat * 10)}\n"
        if cmd == "dumpsys thermalservice":
            _, ap = self.temps.pop(0) if len(self.temps) > 1 else self.temps[0]
            return f"Current temperatures from HAL:\n\tTemperature{{mValue={ap}, mType=0, mName=AP, mStatus=0}}\n"
        prefix = f"run-as {flows.PACKAGE} "
        if cmd.startswith(prefix + "touch files/"):
            self.files[cmd.split("files/", 1)[1]] = ""
        elif cmd.startswith(prefix + "rm -f "):
            for name in cmd.split("files/")[1:]:
                self.files.pop(name.strip(), None)
        return ""


class CoolTest(unittest.TestCase):
    def cooler(self, temps, **kw):
        phone, now = FakePhone(temps), [0.0]
        helper = flows.CoolHelper(phone, 33.0, poll_s=10, clock=lambda: now[0], **kw)
        helper.stop.wait = lambda s: now.__setitem__(0, now[0] + s)  # time passes only when the helper waits
        return helper, phone

    def test_a_flow_waits_the_rest_then_until_both_sensors_are_cool(self):
        # Cool at once: still rests the minimum. Then hot for three polls: waits for the processor too.
        helper, phone = self.cooler([(31.0, 32.0)], min_s=120)
        wait = helper.cool("short-line")
        self.assertEqual((wait["waited_s"], wait["timed_out"]), (120, False))
        self.assertEqual(wait["end"], {"battery_c": 31.0, "ap_c": 32.0})
        self.assertIn(flows.COOL_GO, phone.files)
        helper, _ = self.cooler([(31.0, 40.0)] * 16 + [(31.0, 33.0)], min_s=120)
        wait = helper.cool("size-ladder")
        self.assertGreater(wait["waited_s"], 120)
        self.assertEqual((wait["start"]["ap_c"], wait["end"]["ap_c"], wait["timed_out"]), (40.0, 33.0, False))

    def test_a_phone_that_never_cools_starts_the_flow_at_the_cap(self):
        helper, phone = self.cooler([(36.0, 45.0)], min_s=120, max_s=600)
        wait = helper.cool("replay")
        self.assertEqual((wait["waited_s"], wait["timed_out"]), (600, True))
        self.assertIn(flows.COOL_GO, phone.files)
        self.assertEqual(helper.waits, [wait])

    def test_cool_enough_needs_every_sensor_read_at_or_under_the_target(self):
        self.assertTrue(flows.cool_enough({"battery_c": 33.0, "ap_c": None}, 33.0))
        self.assertFalse(flows.cool_enough({"battery_c": 33.0, "ap_c": 33.1}, 33.0))
        self.assertFalse(flows.cool_enough({"battery_c": None, "ap_c": None}, 33.0))

    def test_the_gate_define_is_set_only_with_cool_to(self):
        self.assertNotIn("FLOW_COOL_GATE", flows.flow_defines("r", ["short-line"]))
        self.assertEqual(flows.flow_defines("r", ["short-line"], cool=True)["FLOW_COOL_GATE"], "true")
        source = (MODULE.parents[1] / "integration_test" / "app_flows_test.dart").read_text(encoding="utf-8")
        self.assertIn("bool.fromEnvironment('FLOW_COOL_GATE')", source)
        self.assertIn(f"'${{dir.path}}/{flows.COOL_WAIT.split('/')[1]}'", source)
        self.assertIn(f"'${{dir.path}}/{flows.COOL_GO.split('/')[1]}'", source)


class ProfileTest(unittest.TestCase):
    """The app's live-read benchmark profile (#1017) is the fixture the ladder reads: the app reads the asset
    (lib/live_benchmark.dart, test/live_benchmark_test.dart) and this runner refuses one that has drifted."""

    def test_the_shipped_profile_is_the_fixture(self):
        profile = flows.load_profile()
        self.assertEqual(len(profile["texts"]), 24)
        self.assertEqual(sorted({t["size"] for t in profile["texts"]}), flows.LADDER)

    def _refused(self, change):
        profile = json.loads(flows.PROFILE.read_text(encoding="utf-8"))
        change(profile)
        with tempfile.TemporaryDirectory() as tmp:
            path = pathlib.Path(tmp) / "profile.json"
            path.write_text(json.dumps(profile, ensure_ascii=False), encoding="utf-8")
            with self.assertRaises(SystemExit):
                flows.load_profile(path)

    def test_a_drifted_profile_is_refused(self):
        self._refused(lambda p: p["texts"][3].update(text=p["texts"][3]["text"] + "。"))
        self._refused(lambda p: p.update(texts_sha256="0" * 64))
        self._refused(lambda p: p["order"].pop())
        self._refused(lambda p: p.update(warmup="nope"))
        self._refused(lambda p: p.update(schema="ggtts-benchmark-profile/2"))

    def test_the_report_must_name_this_profile(self):
        profile = flows.load_profile()
        good = {"profile_id": profile["id"], "texts_sha256": profile["texts_sha256"], "reads": []}
        self.assertEqual(flows.live_benchmark({"notes": ["live " + json.dumps(good)]}, profile), good)
        with self.assertRaises(SystemExit):
            flows.live_benchmark({"notes": ["live " + json.dumps({**good, "profile_id": "other"})]}, profile)

    def test_timing_traces_are_written_with_order_only_filenames(self):
        trace = '{"format":"ggtts-read-timing/1","ev":"read_start","read_id":"opaque"}\n'
        report = {"reads": [
            {"id": "hk-100-a", "timing_trace_jsonl": trace},
            {"id": "hk-100-b", "timing_trace_jsonl": ""},
        ]}
        with tempfile.TemporaryDirectory() as tmp:
            out = pathlib.Path(tmp)
            flows.export_timing_traces(report, out)
            read = report["reads"][0]
            self.assertEqual(read["timing_trace_file"], "timing-traces/read-001.jsonl")
            self.assertEqual(
                (out / read["timing_trace_file"]).read_text(encoding="utf-8"),
                trace,
            )
            self.assertNotIn("timing_trace_file", report["reads"][1])

    def test_timing_trace_export_refuses_text_or_malformed_events(self):
        bad_traces = [
            '{"format":"ggtts-read-timing/1","ev":"read_start","text":"private input"}',
            'not-json',
        ]
        for trace in bad_traces:
            with self.subTest(trace=trace), tempfile.TemporaryDirectory() as tmp:
                with self.assertRaises(SystemExit):
                    flows.export_timing_traces(
                        {"reads": [{"timing_trace_jsonl": trace}]},
                        pathlib.Path(tmp),
                    )

    def test_opt_in_flows_run_only_when_named(self):
        source = (flows.APP / "integration_test/app_flows_test.dart").read_text(encoding="utf-8")
        start = source.index("bool selected(String name)")
        gate = source[start:source.index("return onlyFlows.isEmpty", start)]
        self.assertIn("return onlyFlows.split(',').contains(name);", gate)
        for name in flows.OPT_IN_FLOWS:
            self.assertNotIn(name, flows.FLOWS)
            self.assertIn(f"'{name}',", gate, name)
            self.assertIn(f"flow('{name}'", source, name)


class LeaveAppTest(unittest.TestCase):
    @staticmethod
    def flow(pieces, plan=12, passed=True, engine=True):
        read = {"label": "leave", "ended": "completed"}
        if engine:
            read["engine"] = {"chunk_chars": [10] * plan, "pieces": pieces}
        return {"name": "live-leave-app", "passed": passed, "reads": [read], "notes": []}

    def test_a_read_made_to_the_end_passes(self):
        given = [self.flow(12)]
        flows.check_leave_app(given)
        self.assertTrue(given[0]["passed"])
        self.assertIn("12 of 12", given[0]["notes"][-1])

    def test_a_read_cut_short_fails(self):
        given = [self.flow(3)]
        flows.check_leave_app(given)
        self.assertFalse(given[0]["passed"])
        self.assertIn("3 of 12", given[0]["notes"][-1])

    def test_no_engine_record_fails(self):
        given = [self.flow(12, engine=False)]
        flows.check_leave_app(given)
        self.assertFalse(given[0]["passed"])

    def test_other_flows_and_failed_flows_are_left_alone(self):
        other = dict(self.flow(3), name="live-move")
        failed = self.flow(3, passed=False)
        flows.check_leave_app([other, failed])
        self.assertTrue(other["passed"])
        self.assertEqual(failed["notes"], [])


class StampTest(unittest.TestCase):
    def test_run_times_are_utc_to_the_second(self):
        import datetime as dt
        pacific = dt.timezone(dt.timedelta(hours=-7))
        self.assertEqual(flows.utc_stamp(dt.datetime(2026, 12, 12, 7, 24, 45, 900000, tzinfo=pacific)),
                         "2026-12-12T14:24:45Z")
        # The report carries both (scripts/rc_gate.py copies them into rc-gate.json's device_gate stage).
        source = MODULE.read_text(encoding="utf-8")
        self.assertIn('"started": utc_stamp(run_started)', source)
        self.assertIn('report["finished"] = utc_stamp(', source)


if __name__ == "__main__":
    unittest.main()


class FunctionalFlowTest(unittest.TestCase):
    """every-engine reads with every engine in the catalog (#1259): its reads are never compared as speed, so they
    neither make a report mixed-engine nor need a baseline."""

    def test_every_engine_reads_are_left_out_of_the_speed_check(self):
        def read(label, family):
            return {"label": label, "ended": "completed", "rtf_line": "RTF 0.50", "first_audio_s": 1.0,
                    "engine": {"family": family}}

        report = {"phone": {"model": "SM-F926W"}, "flows": [
            {"name": "short-line", "passed": True, "reads": [read("short line", "qwen3-tts")]},
            {"name": "every-engine", "passed": True,
             "reads": [read("voxcpm2-2b-q4k short line", "voxcpm"),
                       read("hk-cantonese-kitten-tq1 short line", "kitten-tts-2")]},
        ]}
        self.assertIn("every-engine", flows.FLOWS)
        self.assertIn("clip-import", flows.FUNCTIONAL_FLOWS)
        self.assertEqual(flows.report_engine(report), ("qwen3-tts", None))
        self.assertEqual([k[0] for k in flows.flow_reads(report)], ["short-line"])

    def test_the_storybooks_are_made_with_every_chapter(self):
        for book in json.loads(MODULE.with_name("storybooks.json").read_text(encoding="utf-8"))["books"]:
            with tempfile.TemporaryDirectory() as folder:
                made = pathlib.Path(folder) / book["file"]
                flows.make_epub(made, book["title"], book["chapters"], book["language"])
                with zipfile.ZipFile(made) as epub:
                    self.assertIn(f"<dc:language>{book['language']}</dc:language>", epub.read("OEBPS/content.opf").decode())
                    for i, (name, text) in enumerate(book["chapters"]):
                        page = epub.read(f"OEBPS/c{i}.xhtml").decode()
                        self.assertTrue(name in page and all(line in page for line in text))
            # A chapter the emulator reads to its end is one short sentence.
            self.assertTrue(all(len("".join(text)) <= 80 for _, text in book["chapters"][-2:]))

    def test_words_cut_in_half_are_heard_as_wrong(self):
        text = "This is a test of the ggtts android application in English."
        whole = "This is a test of the Geek.N's front-end Android application in English."
        cut = "This is a test like how off-the-greedy-est Android applique. Asian in Ang Lee. 5. Shut bowl."
        self.assertGreaterEqual(audio.share(text, whole), audio.LEAST)
        self.assertLess(audio.share(text, cut), audio.LEAST)

    def test_a_short_chapter_is_judged_with_the_others(self):
        self.assertEqual(audio.problems([("en-3", 14, 1.0), ("en-4", 11, 0.73)]), [])
        self.assertEqual(len(audio.problems([("en-3", 14, 1.0), ("en-4", 7, 0.5)])), 1)
        self.assertEqual(len(audio.problems([("en-3", 14, 0.7), ("en-4", 11, 0.7)])), 1)

    def test_the_kitten_voice_is_named_only_when_pushed(self):
        with patch.object(flows, "git_head", return_value=""):
            self.assertNotIn("FLOW_KITTEN_VOICE", flows.flow_defines("r", ["every-engine"]))
            self.assertEqual(flows.flow_defines("r", ["every-engine"], kitten_voice=True)["FLOW_KITTEN_VOICE"],
                             flows.KITTEN_VOICE_FILE)
