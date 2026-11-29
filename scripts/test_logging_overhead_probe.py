"""Check optional renderer arguments without running a model."""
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


if __name__ == "__main__":
    unittest.main()

