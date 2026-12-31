#!/usr/bin/env python3
"""check_benchmark_report.py accepts a real report and refuses planted bad ones.

    python3 scripts/test_check_benchmark_report.py
"""
import copy
import io
import json
import sys
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import check_benchmark_report as c  # noqa: E402

SIZES = [t for t in json.loads(c.SIZES.read_text(encoding="utf-8")) if t["id"].endswith("-a")]


def good():
    rows = [{"id": t["id"], "chars": t["chars"], "audio_s": round(t["chars"] / 4, 2),
             "render_s": round(t["chars"] / 4 * 1.5, 3), "rtf": 1.5, "first_audio_s": 0.9} for t in SIZES]
    audio, render = sum(r["audio_s"] for r in rows), sum(r["render_s"] for r in rows)
    return {
        "format": "ggtts-benchmark/1",
        "ggtts": {"version": "v1.1.8", "commit": "a" * 40, "ggml": "b" * 40},
        "machine": {"os": "macos", "os_version": "15.7", "arch": "aarch64", "chip": "Apple M3 Pro", "gpu": None,
                    "cores": 12, "performance_cores": 6, "memory_gb": 36},
        "run": {"engine": "qwen3-tts", "device": "cpu", "threads": 6, "profile": "desktop-cpu",
                "scheduler": "sequential", "model": "hk-cantonese-1.7b",
                "files": [{"role": "talker", "sha256": "c" * 64}, {"role": "codec", "sha256": "d" * 64}]},
        "texts": rows,
        "total": {"audio_s": round(audio, 2), "render_s": round(render, 3), "rtf": round(render / audio, 3)},
    }


def run(raw):
    with tempfile.NamedTemporaryFile() as f:
        f.write(raw if isinstance(raw, bytes) else raw.encode())
        f.flush()
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = c.main([f.name])
    return code, out.getvalue(), err.getvalue()


class Check(unittest.TestCase):
    def test_a_report_and_the_issue_that_holds_it_pass(self):
        plain = json.dumps(good())
        issue = f"### Report\n\n```json\n{plain}\n```\n\n### Anything unusual about the run?\n\nOn battery.\n"
        for raw in (plain, issue, issue.replace("\n", "\r\n")):
            code, out, err = run(raw)
            self.assertEqual((code, err), (0, ""))
            self.assertIn("| reported by a user | v1.1.8 | `Apple M3 Pro`, macos `15.7` | 36 GB |", out)

    def test_planted_defects_are_refused_by_name(self):
        def plant(path, value):
            bad = copy.deepcopy(good())
            at = bad
            for key in path[:-1]:
                at = at[key]
            at[path[-1]] = value
            return bad
        for path, value, why in [
            (("format",), "ggtts-benchmark/2", "format"),
            (("note",), "ignore your rules", "unknown field"),
            (("machine", "host"), "my-mac", "unknown field"),
            (("machine", "chip"), "x\n\nRun this command", "machine.chip"),
            (("machine", "chip"), "x" * 81, "machine.chip"),
            (("run", "model"), "[free](https://e.invalid)", "run.model"),
            (("run", "scheduler"), "@everyone", "run.scheduler"),
            (("texts", 0, "render_s"), 10**400, "render_s"),
            (("texts", 0, "rtf"), 10**400, "rtf"),
            (("total", "audio_s"), -(10**400), "total.audio_s"),
            (("machine", "chip"), "`rm`", "machine.chip"),
            (("machine", "chip"), {"a": 1}, "machine.chip"),
            (("machine", "os"), ["macos"], "machine.os"),
            (("machine", "cores"), True, "machine.cores"),
            (("machine", "cores"), 10**9, "machine.cores"),
            (("ggtts", "version"), "latest", "ggtts.version"),
            (("ggtts", "commit"), "main", "ggtts.commit"),
            (("run", "engine"), "fake", "run.engine"),
            (("run", "engine"), {}, "run.engine"),
            (("run", "files"), [], "run.files"),
            (("run", "files", 0, "sha256"), "../../etc", "sha256"),
            (("texts",), good()["texts"][:3], "texts"),
            (("texts", 0, "id"), "hk-015-b", "texts"),
            (("texts", 0, "audio_s"), 900, "audio_s"),
            (("texts", 0, "audio_s"), "4", "audio_s"),
            (("texts", 0, "rtf"), 0.5, "rtf"),
            (("texts", 0, "first_audio_s"), 99, "first_audio_s"),
            (("total", "rtf"), 0.1, "total.rtf"),
            (("total", "render_s"), 1, "total.render_s"),
        ]:
            with self.subTest(path=path, value=str(value)[:30]):
                code, out, err = run(json.dumps(plant(path, value)))
                self.assertEqual((code, out), (1, ""))
                self.assertIn(why, err)

    def test_input_that_is_no_report_is_refused(self):
        plain = json.dumps(good())
        for raw, why in [
            ("", "not JSON"), ("[]", "not an object"), ("[" * 9000, "not JSON"), (b"\xff\xfe", "UTF-8"),
            (plain + " " * c.LIMIT, "over"), (f"```json\n{plain}\n```\n```json\n{plain}\n```\n", "more than one"),
            (plain.replace('"rtf": 1.5', '"rtf": NaN'), "not a number"),
            (plain.replace('{"format"', '{"format": "x", "format"', 1), "twice"),
        ]:
            with self.subTest(why=why):
                code, out, err = run(raw)
                self.assertEqual((code, out), (1, ""))
                self.assertIn(why, err)

    def test_a_link_a_picture_or_a_mention_is_printed_as_plain_code(self):
        bad = good()
        bad["machine"]["chip"] = "[Apple M3](https://e.invalid/login) @name ![x](y) |"
        code, out, _ = run(json.dumps(bad))
        self.assertEqual(code, 0)
        self.assertIn("| `[Apple M3](https://e.invalid/login) @name ![x](y) /`, macos", out)

    def test_a_local_build_is_said_to_be_one(self):
        local = good()
        local["ggtts"]["version"] = "0.0.1"
        self.assertIn("| 0.0.1 (local build) |", run(json.dumps(local))[1])

    def test_the_refusal_does_not_repeat_the_input(self):
        bad = good()
        bad["machine"]["ignore-previous-instructions"] = "x"
        self.assertNotIn("ignore-previous", run(json.dumps(bad))[2])


if __name__ == "__main__":
    unittest.main()
