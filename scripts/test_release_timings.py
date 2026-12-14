"""scripts/release_timings.py: every release stage has a start and an end, in order, and git gives the changelog and
promotion times."""
import contextlib
import importlib.util
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

spec = importlib.util.spec_from_file_location("release_timings", Path(__file__).with_name("release_timings.py"))
rt = importlib.util.module_from_spec(spec)
spec.loader.exec_module(rt)


def complete():
    """Every stage recorded, an hour apart, each taking ten minutes."""
    return {name: {"started": f"2026-12-12T{10 + i:02d}:00:00Z", "finished": f"2026-12-12T{10 + i:02d}:10:00Z",
                   "source": "test"} for i, name in enumerate(rt.STAGES)}


class ProblemsTest(unittest.TestCase):
    def test_a_complete_record_has_no_problems(self):
        self.assertEqual(rt.problems(complete()), [])

    def test_a_missing_stage_is_named(self):
        for name in rt.STAGES:
            stages = complete()
            del stages[name]
            self.assertEqual(rt.problems(stages), [f"{name}: not recorded"], name)

    def test_a_missing_start_or_end_is_named(self):
        for name in rt.STAGES:
            for key in ("started", "finished"):
                for value in (None, ""):
                    stages = complete()
                    stages[name][key] = value
                    self.assertEqual(rt.problems(stages), [f"{name}: no {key} time"], (name, key, value))
            stages = complete()
            del stages[name]["finished"]
            stages[name]["reason"] = "the run stopped"
            self.assertEqual(rt.problems(stages), [f"{name}: no finished time (the run stopped)"])

    def test_an_end_before_its_start_is_named(self):
        for name in rt.STAGES:
            stages = complete()
            stages[name]["finished"] = "2026-12-12T09:59:59Z"
            found = rt.problems(stages)
            self.assertEqual(len(found), 1, found)
            self.assertIn(f"{name}: ends at 2026-12-12T09:59:59Z, before it starts at", found[0])
        # Offsets are compared as instants: 07:00 at UTC-7 is 14:00 UTC, so it ends before a 14:30 UTC start.
        stages = complete()
        stages["promotion"] = {"started": "2026-12-12T14:30:00Z", "finished": "2026-12-12T07:31:00-07:00"}
        self.assertEqual(rt.problems(stages), [])
        stages["promotion"]["finished"] = "2026-12-12T07:00:00-07:00"
        self.assertEqual(len(rt.problems(stages)), 1)

    def test_a_time_without_a_timezone_or_unreadable_is_named(self):
        stages = complete()
        stages["changelog"]["started"] = "2026-12-12T10:00:00"
        stages["promotion"]["finished"] = "yesterday"
        found = rt.problems(stages)
        self.assertEqual(len(found), 2, found)
        self.assertIn("has no timezone", found[0])
        self.assertIn("not an ISO 8601 time", found[1])

    def test_an_unknown_stage_is_named(self):
        stages = complete()
        stages["coffee"] = {"started": "2026-12-12T10:00:00Z", "finished": "2026-12-12T10:01:00Z"}
        self.assertEqual(rt.problems(stages), ["coffee: not a release stage (one of " + ", ".join(rt.STAGES) + ")"])

    def test_stage_records_utc_and_keeps_the_reason_for_a_missing_time(self):
        self.assertEqual(rt.stage("2026-12-12T07:24:45-07:00", 1797086665, "git", pr=1029),
                         {"started": "2026-12-12T14:24:45Z", "finished": "2026-12-12T14:44:25Z", "source": "git",
                          "pr": 1029})
        entry = rt.stage("2026-12-12T07:24:45-07:00", None, "x", reason="the job was cancelled")
        self.assertEqual((entry["finished"], entry["reason"]), (None, "the job was cancelled; no finished time"))
        self.assertIn("no finished time", rt.problems({"changelog": entry}, required=("changelog",))[0])


class RenderTest(unittest.TestCase):
    def test_the_total_and_each_stage(self):
        text = rt.render(complete(), markdown=True)
        self.assertEqual(text.count("| 0:10:00 |"), len(rt.STAGES))
        self.assertIn("Total: 5:10:00 from the first recorded start to the last recorded end; the 6 recorded stages "
                      "took 1:00:00 between them.", text)
        stages = complete()
        del stages["cuda_gate"]
        self.assertIn("| CUDA gate | - | - | not recorded | - |", rt.render(stages, markdown=True))

    def test_files_are_merged_and_a_conflict_is_a_problem(self):
        stages = complete()
        gate = {"schema": "ggtts-rc-gate/2", "result": "pass",
                "stages": {k: stages[k] for k in ("device_gate", "cuda_gate")}}
        release = {"schema": rt.SCHEMA, "stages": {k: v for k, v in stages.items() if k not in gate["stages"]}}
        with tempfile.TemporaryDirectory() as tmp:
            a, b = Path(tmp, "rc-gate.json"), Path(tmp, "release-timings.json")
            a.write_text(json.dumps(gate), newline="\n")
            b.write_text(json.dumps(release), newline="\n")
            out = io.StringIO()
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(rt.main(["render", "--markdown", str(a), str(b)]), 0)
                self.assertEqual(rt.main(["check", str(b)]), 1)  # the gate stages are in the other file
            self.assertIn("Total: 5:10:00", out.getvalue())
            release["stages"]["cuda_gate"] = dict(stages["cuda_gate"], finished="2026-12-12T11:20:00Z")
            b.write_text(json.dumps(release), newline="\n")
            err = io.StringIO()
            with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(err):
                self.assertEqual(rt.main(["check", str(a), str(b)]), 1)
            self.assertIn("cuda_gate: recorded differently", err.getvalue())


def git(repo, *args, when=None):
    env = dict(os.environ, GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@example.com", GIT_COMMITTER_NAME="t",
               GIT_COMMITTER_EMAIL="t@example.com")
    if when:
        authored, committed = when if isinstance(when, tuple) else (when, when)
        env.update(GIT_AUTHOR_DATE=authored, GIT_COMMITTER_DATE=committed)
    return subprocess.check_output(["git", "-C", str(repo), *args], text=True, env=env).strip()


class GitTest(unittest.TestCase):
    """A history shaped like a release: a changelog pull request merged into rc, then a promotion pull request whose
    single commit copies rc onto main, merged and tagged."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
        self.repo = Path(self.tmp.name)
        r = self.repo
        git(r, "init", "-q", "-b", "main")
        (r / "CHANGELOG.md").write_text("# Changelog\n\n## v1.0.0\n\n- First.\n", newline="\n")
        git(r, "add", "-A")
        git(r, "commit", "-qm", "start", when="2026-12-01T00:00:00Z")
        git(r, "tag", "v1.0.0")
        git(r, "checkout", "-qb", "rc")
        (r / "a.txt").write_text("work\n", newline="\n")
        git(r, "add", "-A")
        git(r, "commit", "-qm", "work", when="2026-12-11T00:00:00Z")
        git(r, "checkout", "-qb", "changelog")
        (r / "CHANGELOG.md").write_text("# Changelog\n\n## v1.1.0 (2026-12-12)\n\n- Second.\n\n## v1.0.0\n\n- First.\n", newline="\n")
        git(r, "add", "-A")
        # Written at 14:24, committed again (a rebase) at 14:30: the stage starts when it was written.
        git(r, "commit", "-qm", "CHANGELOG: v1.1.0", when=("2026-12-12T07:24:45-07:00", "2026-12-12T14:30:00Z"))
        git(r, "checkout", "-q", "rc")
        git(r, "merge", "-q", "--no-ff", "changelog", "-m", "Merge pull request #12 from o/changelog",
            when="2026-12-12T14:52:28Z")
        self.rc = git(r, "rev-parse", "HEAD")
        (r / "b.txt").write_text("after\n", newline="\n")  # rc moves on after the promotion; the stage is unchanged
        git(r, "add", "-A")
        git(r, "commit", "-qm", "later", when="2026-12-12T16:00:00Z")
        git(r, "checkout", "-q", "main")
        git(r, "checkout", "-qb", "promote")
        git(r, "checkout", "-q", self.rc, "--", ".")
        git(r, "commit", "-qm", f"Promote rc {self.rc[:8]} to main: v1.1.0", when="2026-12-12T14:52:37Z")
        git(r, "checkout", "-q", "main")
        git(r, "merge", "-q", "--no-ff", "promote", "-m", "Merge pull request #13 from o/promote/rc",
            when="2026-12-12T15:38:25Z")
        git(r, "tag", "-a", "v1.1.0", "-m", "v1.1.0", when="2026-12-12T15:40:00Z")

    def tearDown(self):
        self.tmp.cleanup()

    def test_changelog_and_promotion_come_from_git(self):
        stages = rt.git_stages(self.repo, "v1.1.0")
        self.assertEqual((stages["changelog"]["started"], stages["changelog"]["finished"], stages["changelog"]["pr"]),
                         ("2026-12-12T14:24:45Z", "2026-12-12T14:52:28Z", 12))
        self.assertEqual((stages["promotion"]["started"], stages["promotion"]["finished"], stages["promotion"]["pr"]),
                         ("2026-12-12T14:52:37Z", "2026-12-12T15:38:25Z", 13))
        self.assertEqual(rt.problems(stages, required=("changelog", "promotion")), [])

    def test_a_tag_with_no_changelog_heading_is_missing_with_a_reason(self):
        git(self.repo, "tag", "v9.9.9", "v1.0.0")
        stages = rt.git_stages(self.repo, "v9.9.9")
        self.assertIsNone(stages["changelog"]["started"])
        self.assertIn("'## v9.9.9'", stages["changelog"]["reason"])
        self.assertEqual(rt.git_stages(self.repo, "v0.0.0-nope")["promotion"]["started"], None)

    def test_collect_keeps_every_field_already_in_the_file(self):
        out = self.repo / "release-timings.json"
        out.write_text(json.dumps({"schema": rt.SCHEMA, "kept": {"a": 1}}), newline="\n")
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            code = rt.main(["collect", "--tag", "v1.1.0", "--out", str(out), "--root", str(self.repo),
                            "--release-build-started", "1797090000", "--release-build-finished",
                            "2026-12-12T16:40:00Z", "--asset-upload-started", "2026-12-12T16:40:05Z",
                            "--asset-upload-finished", "2026-12-12T16:41:00Z", "--run", "https://example.invalid/1"])
        data = json.loads(out.read_text())
        self.assertEqual(code, 0)
        self.assertEqual(data["kept"], {"a": 1})
        self.assertEqual(data["stages"]["release_build"]["started"], "2026-12-12T15:40:00Z")
        self.assertEqual(rt.problems(data["stages"], required=("changelog", "promotion", "release_build",
                                                               "asset_upload")), [])
        # With no push time (an empty value from the workflow), the build starts at the tag's creation.
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            rt.main(["collect", "--tag", "v1.1.0", "--out", str(out), "--root", str(self.repo),
                     "--release-build-started", "", "--release-build-finished", "2026-12-12T16:40:00Z"])
        build = json.loads(out.read_text())["stages"]["release_build"]
        self.assertEqual(build["started"], "2026-12-12T15:40:00Z")
        self.assertIn("tag's creation time", build["reason"])


if __name__ == "__main__":
    unittest.main()
