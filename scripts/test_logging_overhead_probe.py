"""Check optional renderer arguments without running a model, and the A/B command (`ab_probe.py`) against a fake
renderer; its run on the tiny model is skipped without the model files."""
from contextlib import redirect_stderr, redirect_stdout
import io
import json
import os
import runpy
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch


class SpeakerPassthroughTest(unittest.TestCase):
    def test_optional_speaker_reaches_renderer(self):
        script = Path(__file__).resolve().parent / "logging_overhead_probe.py"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for name in ("render", "story", "model", "codec"):
                (root / name).write_text("placeholder")
            for speaker in (None, "hk_voice_343"):
                with self.subTest(speaker=speaker):
                    args = [str(script), "--render", str(root / "render"),
                            "--story", str(root / "story"), "--model", str(root / "model"),
                            "--codec", str(root / "codec"), "--engine", "qwen3-tts",
                            "--device", "cpu", "--work", str(root / ("with" if speaker else "without"))]
                    if speaker is not None:
                        args += ["--speaker", speaker]
                    calls = []
                    def fake_run(command, **kwargs):
                        calls.append(command)
                        return SimpleNamespace(returncode=7)
                    with patch.object(sys, "argv", args), patch.object(subprocess, "run", fake_run):
                        with self.assertRaisesRegex(RuntimeError, "warmup-0: render failed, exit 7"):
                            runpy.run_path(str(script), run_name="__main__")
                    self.assertEqual(len(calls), 1)
                    if speaker is None:
                        self.assertNotIn("--speaker", calls[0])
                    else:
                        i = calls[0].index("--speaker")
                        self.assertEqual(calls[0][i + 1], speaker)


class TimingFormatTest(unittest.TestCase):
    """Both timing-report versions read; an unknown one, or one without stages, is refused."""

    def probe(self):
        return runpy.run_path(str(Path(__file__).resolve().parent / "logging_overhead_probe.py"))

    def test_a_timing_1_report_reads_and_has_no_components(self):
        p = self.probe()
        old = {"format": "ggtts-timing/1", "stages": {"generate_ns": 5, "decode_ns": 1, "judge_ns": None,
                                                      "generated_frames_per_second": 1.0}}
        self.assertIs(p["check_timing"](old), old)
        self.assertIsNone(p["component"](old, "code_predictor_ns"))

    def test_a_timing_2_report_reads_its_components_and_keeps_nulls(self):
        p = self.probe()
        new = {"format": "ggtts-timing/2", "stages": {"generate_ns": 5},
               "components": {"talker_prefill_ns": None, "code_predictor_ns": 7}}
        p["check_timing"](new)
        self.assertEqual(p["component"](new, "code_predictor_ns"), 7)
        self.assertIsNone(p["component"](new, "talker_prefill_ns"))

    def test_an_unknown_format_or_missing_stages_is_refused(self):
        p = self.probe()
        for bad in ({"format": "ggtts-timing/3", "stages": {"generate_ns": 1}}, {"format": "ggtts-timing/2"}):
            with self.assertRaises(ValueError):
                p["check_timing"](bad)


# ── the A/B command (#611): scripts/ab_probe.py ─────────────────────────────────────────────────────────────────────

# A stand-in for ggtts-render that writes what the A/B command reads: a timing report (ggtts-timing/2), the codes, the
# FLAC, a level-1 trace and a raw s16le stream. Its draws are a function of the seed key, so the same set twice is
# byte-equal. `plant-shifted-draws` draws from the next seed (other tokens, the same distribution), `fake-longer` from
# a longer distribution, `fake-noisy` and `fake-very-noisy` add noise to the PCM, and the planted predictor delay
# (GGTTS_PLANT_PREDICTOR_SLEEP_MS) adds its time to the code predictor only. `fake-wrong-exact` claims exact and
# draws other tokens: the exact check's negative control. Timings carry random jitter.
FAKE_RENDER = r'''
import hashlib, json, math, os, random, struct, sys
a = sys.argv[1:]
def opt(name, default=None):
    return a[a.index(name) + 1] if name in a else default
scheduler = opt("--scheduler", "sequential")
key = opt("--seed") or opt("--seed-salt") or "story"
shift = 1 if scheduler in ("plant-shifted-draws", "fake-wrong-exact") else 0
rng = random.Random(hashlib.sha256(f"{key}/{shift}".encode()).digest())
frames = 40 + rng.randint(0, 20)
if scheduler == "fake-longer":
    frames = int(frames * 1.6)
capped = rng.random() < 0.05
codes = bytes(rng.randrange(256) for _ in range(frames * 16))
pcm = [int(8000 * math.sin(i / 7.0)) for i in range(frames * 40)]
noise = {"fake-noisy": 20, "fake-very-noisy": 4000}.get(scheduler, 0)
if noise:
    nrng = random.Random(7)
    pcm = [max(-32768, min(32767, s + int(nrng.gauss(0, noise)))) for s in pcm]
jitter = random.Random()
def ns(base):
    return int(base * (1 + jitter.uniform(-0.02, 0.02)))
calls = frames
delay = int(os.environ.get("GGTTS_PLANT_PREDICTOR_SLEEP_MS", "0")) * 1_000_000 * calls
components = {"talker_prefill_ns": ns(5_000_000), "talker_step_ns": ns(50_000_000), "talker_steps": calls,
              "code_predictor_ns": ns(60_000_000) + delay, "code_predictor_calls": calls,
              "code_predictor_prefill_ns": ns(6_000_000)}
generate = components["talker_prefill_ns"] + components["talker_step_ns"] + components["code_predictor_ns"]
identity = {"sequential": "exact", "plant-shifted-draws": "distribution", "fake-longer": "distribution",
            "fake-noisy": "unmeasured", "fake-very-noisy": "unmeasured",
            "fake-wrong-exact": "exact"}[scheduler]
timing = {"format": "ggtts-timing/2", "render_ms": ns(generate + 20_000_000) // 1_000_000, "load_ms": ns(100),
          "frames_generated": frames, "stages": {"generate_ns": generate, "decode_ns": ns(20_000_000),
          "judge_ns": None, "generated_frames_per_second": 1.0}, "components": components,
          "scheduler": {"name": scheduler, "identity": identity}}
open(opt("--timing-report"), "w").write(json.dumps(timing))
open(opt("--codes"), "wb").write(codes)
open(opt("--out"), "wb").write(hashlib.sha256(struct.pack(f"{len(pcm)}h", *pcm)).digest())
if opt("--trace"):
    with open(opt("--trace"), "w") as t:
        t.write(json.dumps({"ev": "trace", "format": "ggtts-trace/3", "t_ms": 0}) + "\n")
        t.write(json.dumps({"ev": "chunk_end", "t_ms": 1, "chunk": 0, "draw": 0, "frames": frames,
                            "stop": "cap" if capped else "eos", "ms": 1}) + "\n")
        t.write(json.dumps({"ev": "end", "t_ms": 2, "frames": frames, "seconds": 1.0}) + "\n")
if opt("--stream"):
    open(opt("--stream"), "wb").write(struct.pack(f"<{len(pcm)}h", *pcm))
'''


def ab():
    return runpy.run_path(str(Path(__file__).resolve().parent / "ab_probe.py"))


class AbCommandTest(unittest.TestCase):
    """#611: the A/B command's refusals, identity checks per class and positive controls, against a fake renderer."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        script = self.root / "fake_render.py"
        script.write_text(FAKE_RENDER, encoding="utf8")
        if os.name == "nt":
            self.render = self.root / "fake-render.cmd"
            self.render.write_text(f'@"{sys.executable}" "{script}" %*\n', encoding="utf8")
        else:
            self.render = self.root / "fake-render"
            self.render.write_text("#!" + sys.executable + "\n" + FAKE_RENDER, encoding="utf8")
            self.render.chmod(0o755)
        self.p = ab()

    def tearDown(self):
        self.tmp.cleanup()

    def doc(self, name, render=None, load=None):
        body = {"version": 1, "load": {"engine": "fake", "threads": 4, **(load or {})},
                "render": {"text": "一句話，兩句話。", **(render or {})}}
        path = self.root / (name + ".json")
        path.write_text(json.dumps(body), encoding="utf8")
        return path

    def run_ab(self, a, b, *extra, work="work"):
        out = io.StringIO()
        with redirect_stdout(out), redirect_stderr(io.StringIO()) as err:
            code = self.p["main"]([
                "--render", str(self.render), "--a", str(a), "--b", str(b),
                "--work", str(self.root / work), *extra])
        summary = json.loads(out.getvalue()) if out.getvalue() else None
        return code, summary, err.getvalue()

    # AC4
    def test_a_pair_differing_outside_the_variant_options_is_refused_before_rendering(self):
        base = self.doc("a")
        for name, other, key in (
                ("threads", self.doc("b1", load={"threads": 2}), "load.threads"),
                ("engine", self.doc("b2", load={"engine": "qwen3-tts"}), "load.engine"),
                ("device", self.doc("b3", load={"device": "cuda"}), "load.device"),
                ("model", self.doc("b4", load={"model": "other.gguf"}), "load.model"),
                ("text", self.doc("b5", render={"text": "另一句。"}), "render.text"),
                ("seed", self.doc("b6", render={"seed": 7}), "render.seed")):
            with self.subTest(name):
                code, summary, err = self.run_ab(base, other, work="w-" + name)
                self.assertEqual(code, 2, err)
                self.assertIn("refused before rendering: " + key, err)
                self.assertIsNone(summary)
                self.assertFalse((self.root / ("w-" + name)).exists(), "nothing was rendered")

    def test_an_unknown_variant_or_a_section_the_command_owns_is_refused(self):
        base = self.doc("a")
        for name, other, key in (
                ("unknown", self.doc("u", render={"scheduler": "no-such-scheduler"}), "render.scheduler"),
                ("planted, undeclared", self.doc("p", render={"scheduler": "plant-shifted-draws"}),
                 "render.scheduler")):
            with self.subTest(name):
                code, _, err = self.run_ab(base, other, work="w-" + name.replace(",", "").replace(" ", "-"))
                self.assertEqual(code, 2, err)
                self.assertIn("refused before rendering: " + key + ": unknown variant", err)
        observe = self.root / "observe.json"
        observe.write_text(json.dumps({"render": {"text": "x"}, "observe": {"trace": "t"}}), encoding="utf8")
        code, _, err = self.run_ab(base, observe, work="w-observe")
        self.assertEqual(code, 2)
        self.assertIn("refused before rendering: observe", err)

    # AC2 exact, and AC3's no-op
    def test_the_same_set_twice_is_exact_and_reads_as_no_change(self):
        code, s, err = self.run_ab(self.doc("a"), self.doc("b"))
        self.assertEqual(code, 0, err)
        self.assertEqual(s["format"], "ggtts-ab/1")
        self.assertEqual(s["class"], "exact")
        self.assertTrue(s["identity"]["pass"])
        self.assertTrue(all(p["codes_equal"] and p["audio_equal"] for p in s["identity"]["pairs"]))
        changed = [k for k, v in s["times"].items() if v["changed"]]
        self.assertEqual(changed, [], "a no-op pair reads as no change")
        # Every sample is kept, per component; a value the reports left out is null, never 0.
        self.assertEqual(len(s["times"]["components.code_predictor_ns"]["a"]["samples"]), 6)
        self.assertIsNone(s["times"]["stages.judge_ns"]["a"])
        self.assertIsNone(s["memory"]["a"])

    # AC3: the planted delay shows up in the right component
    def test_the_planted_predictor_delay_is_charged_to_the_code_predictor(self):
        code, s, err = self.run_ab(self.doc("a"), self.doc("b"),
                                   "--control-env", "b:GGTTS_PLANT_PREDICTOR_SLEEP_MS=20")
        self.assertEqual(code, 0, err)
        self.assertEqual(s["class"], "exact")
        self.assertTrue(s["identity"]["pass"], "a delay changes no token")
        t = s["times"]
        self.assertTrue(t["components.code_predictor_ns"]["changed"])
        for other in ("components.talker_step_ns", "components.talker_prefill_ns",
                      "components.code_predictor_prefill_ns", "stages.decode_ns"):
            self.assertFalse(t[other]["changed"], other)
        self.assertGreater(t["components.code_predictor_ns"]["paired_b_minus_a"]["min"], 0)

    # AC2 distribution, and AC3's planted variant on the right side of its class
    def test_the_planted_variant_passes_as_distribution_and_fails_as_exact(self):
        planted = self.doc("p", render={"scheduler": "plant-shifted-draws"})
        code, s, err = self.run_ab(self.doc("a"), planted,
                                   "--test-variant", "render.scheduler=plant-shifted-draws=distribution")
        self.assertEqual(code, 0, err)
        self.assertEqual(s["class"], "distribution")
        d = s["identity"]
        self.assertEqual(d["seeds"], 20)
        self.assertTrue(d["pass"], d)
        self.assertEqual(d["seeds_with_equal_tokens"], 0, "its tokens differ, so an exact claim would fail")
        with self.assertRaisesRegex(RuntimeError, "the build says plant-shifted-draws is distribution"):
            self.run_ab(self.doc("a"), planted, "--test-variant", "render.scheduler=plant-shifted-draws=exact",
                        work="w-misdeclared")

    def test_a_variant_that_claims_exact_and_draws_other_tokens_fails_the_exact_check(self):
        wrong = self.doc("w", render={"scheduler": "fake-wrong-exact"})
        code, s, _ = self.run_ab(self.doc("a"), wrong, "--test-variant", "render.scheduler=fake-wrong-exact=exact")
        self.assertEqual((code, s["class"], s["identity"]["pass"]), (1, "exact", False))
        self.assertFalse(any(p["codes_equal"] for p in s["identity"]["pairs"]))

    def test_a_variant_from_another_distribution_fails_the_distribution_check(self):
        longer = self.doc("l", render={"scheduler": "fake-longer"})
        code, s, _ = self.run_ab(self.doc("a"), longer,
                                 "--test-variant", "render.scheduler=fake-longer=distribution")
        self.assertEqual(code, 1)
        self.assertFalse(s["identity"]["pass"])
        self.assertLess(s["identity"]["frames_per_character"]["p"], 0.01)

    # AC2 unmeasured
    def test_an_unmeasured_variant_is_held_to_its_snr_and_flagged_for_listening(self):
        for name, ok in (("fake-noisy", True), ("fake-very-noisy", False)):
            with self.subTest(name):
                other = self.doc(name, render={"scheduler": name})
                code, s, _ = self.run_ab(self.doc("a"), other, "--test-variant",
                                         f"render.scheduler={name}=unmeasured", work="w-" + name)
                self.assertEqual(s["class"], "unmeasured")
                self.assertEqual(s["identity"]["pass"], ok, s["identity"])
                self.assertTrue(s["identity"]["needs_listening"])
                self.assertEqual(code, 0 if ok else 1)

    def test_the_statistics(self):
        p = self.p
        self.assertGreater(p["mann_whitney"](list(range(20)), list(range(20)))[1], 0.9)
        self.assertLess(p["mann_whitney"](list(range(20)), [x + 15 for x in range(20)])[1], 0.001)
        self.assertAlmostEqual(p["fisher_exact"](1, 19, 1, 19), 1.0)
        self.assertLess(p["fisher_exact"](0, 20, 10, 10), 0.01)
        self.assertAlmostEqual(p["sign_test"]([1] * 6), 2 / 64)
        self.assertEqual(p["sign_test"]([1, -1] * 3), 1.0)
        self.assertEqual(p["snr_db"]([1, 2, 3], [1, 2, 3]), float("inf"))
        self.assertIsNone(p["snr_db"]([1, 2], [1]))
        self.assertAlmostEqual(p["snr_db"]([10, 10], [9, 9]), 20.0)


@unittest.skipUnless(all(os.environ.get(v) for v in ("GGTTS_AB_RENDER", "GGTTS_TINY_TALKER", "GGTTS_CODEC")),
                     "needs GGTTS_AB_RENDER (a ggtts-render built with plant), GGTTS_TINY_TALKER and GGTTS_CODEC")
class AbCommandOnTheTinyModel(unittest.TestCase):
    """#611 AC3 on a real engine: the planted variant, the planted delay and a no-op pair, through ggtts-render."""

    def test_the_positive_controls_on_the_tiny_model(self):
        p = ab()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            story = root / "story.txt"
            story.write_text("今日天氣好好。\n\n我哋去公園行下，食個雪糕。\n", encoding="utf8")

            def doc(name, **render):
                path = root / (name + ".json")
                path.write_text(json.dumps({"load": {"engine": "qwen3-tts", "model": os.environ["GGTTS_TINY_TALKER"],
                                                     "codec": os.environ["GGTTS_CODEC"], "threads": 4,
                                                     "offline": True},
                                            "render": {"story": str(story), **render}}), encoding="utf8")
                return path

            def run(work, *extra, b=None):
                out = io.StringIO()
                with redirect_stdout(out):
                    code = p["main"](["--render", os.environ["GGTTS_AB_RENDER"], "--a", str(doc("a")),
                                      "--b", str(b or doc("b")), "--work", str(root / work), *extra])
                return code, json.loads(out.getvalue())

            code, s = run("noop")
            self.assertEqual((code, s["class"], s["identity"]["pass"]), (0, "exact", True))
            print("no-op changed:", [k for k, v in s["times"].items() if v["changed"]])
            code, s = run("delay", "--control-env", "b:GGTTS_PLANT_PREDICTOR_SLEEP_MS=20")
            self.assertEqual((code, s["identity"]["pass"]), (0, True))
            self.assertTrue(s["times"]["components.code_predictor_ns"]["changed"], s["times"])
            self.assertFalse(s["times"]["components.talker_step_ns"]["changed"], s["times"])
            code, s = run("planted", "--test-variant", "render.scheduler=plant-shifted-draws=distribution",
                          b=doc("planted", scheduler="plant-shifted-draws"))
            self.assertEqual(s["class"], "distribution")
            self.assertEqual(s["identity"]["seeds_with_equal_tokens"], 0)
            self.assertTrue(s["identity"]["pass"], s["identity"])
            print(json.dumps({"no-op": "exact", "planted": s["identity"]}, indent=1))


if __name__ == "__main__":
    unittest.main()
