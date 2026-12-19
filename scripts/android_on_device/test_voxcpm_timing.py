#!/usr/bin/env python3
"""Host-only checks of voxcpm-timing.sh against a stand-in adb; no Android device or model files are used."""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

SCRIPT = Path(__file__).with_name("voxcpm-timing.sh")
FEATURES = "Features\t: fp asimd asimddp i8mm bf16"


class DriverSafety(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.log = self.root / "adb.log"
        self.adb = self.root / "adb"
        self.adb.write_text("""#!/bin/sh
printf '%s\\n' "$*" >> "$LOG"
case "$1" in
  devices) printf 'List of devices attached\\nabcX23\\tdevice\\nabc123\\tdevice\\n' ;;
  -s) shift 2; case "$*" in
    *getprop*) printf '%s\\n' 'SM-X710' ;;
    *cpuinfo*) printf '%s\\n' "$FEATURES" ;;
    *'test -s'*) [ -z "${ALREADY:-}" ] || printf '%s\\n' done ;;
    *'tail -1'*) printf '%s\\n' "${LAST:-exit=0}" ;;
    *'sha256sum /data'*) printf '%s  x\\n' "${DEVICE_HASH:-0}" ;;
  esac ;;
esac
""", newline="\n")
        self.adb.chmod(0o755)
        self.env = dict(os.environ, ADB=str(self.adb), LOG=str(self.log), SERIAL="abc123", FEATURES=FEATURES)
        for key in ("MODEL_FILES", "SETTINGS", "EXPECT_MODEL", "BIN", "MODELS", "OUT"):
            self.env.pop(key, None)

    def run_driver(self, step, **env):
        return subprocess.run(["sh", str(SCRIPT), step], env={**self.env, **env}, capture_output=True, text=True,
                              cwd=self.root)

    def calls(self):
        return self.log.read_text() if self.log.exists() else ""

    def test_unsafe_components_rejected_before_adb(self):
        for env in ({"MODEL_FILES": "a.gguf;id"}, {"MODEL_FILES": "$(id).gguf"}, {"SETTINGS": "10"},
                    {"SETTINGS": "10:2.0;id"}, {"SERIAL": "abc 123"}):
            with self.subTest(env=env):
                p = self.run_driver("run", **env)
                self.assertNotEqual(p.returncode, 0)
                self.assertEqual(self.calls(), "")

    def test_serial_is_compared_literally(self):
        p = self.run_driver("check", SERIAL="abc.23")
        self.assertNotEqual(p.returncode, 0)
        self.assertNotIn("-s abc.23", self.calls())

    def test_expected_model_checked_before_any_change(self):
        for step in ("push-build", "push-models", "run", "pull"):
            with self.subTest(step=step):
                self.log.unlink(missing_ok=True)
                p = self.run_driver(step, EXPECT_MODEL="WRONG")
                self.assertNotEqual(p.returncode, 0)
                self.assertIn("getprop ro.product.model", self.calls())
                self.assertNotIn("mkdir", self.calls())
                self.assertNotIn("push ", self.calls())
                self.assertNotIn("voxcpm-bench.sh", self.calls())

    def test_a_chip_without_int8_matrix_is_refused(self):
        p = self.run_driver("check", FEATURES="Features\t: fp asimd asimddp")
        self.assertEqual(p.returncode, 2)
        self.assertIn("i8mm", p.stderr)
        self.assertEqual(self.run_driver("check").returncode, 0)

    def test_run_covers_every_model_and_setting_on_the_named_device(self):
        p = self.run_driver("run", MODEL_FILES="a-q4_k.gguf b-q8_0.gguf", SETTINGS="10:2.0 5:2.0 10:1.0")
        self.assertEqual(p.returncode, 0, p.stderr)
        runs = [l for l in self.calls().splitlines() if "sh voxcpm-bench.sh" in l]
        self.assertEqual(len(runs), 6)
        self.assertTrue(all(l.startswith("-s abc123 shell") for l in runs))
        self.assertIn("sh voxcpm-bench.sh a-q4_k-s5-g2.0 a-q4_k.gguf 5 2.0", runs[1])
        self.assertIn("sh voxcpm-bench.sh b-q8_0-s10-g1.0 b-q8_0.gguf 10 1.0", runs[5])

    def test_run_skips_what_is_done_and_reports_a_failed_run(self):
        p = self.run_driver("run", MODEL_FILES="a.gguf", SETTINGS="10:2.0", ALREADY="1")
        self.assertEqual(p.returncode, 0, p.stderr)
        self.assertNotIn("sh voxcpm-bench.sh", self.calls())
        self.log.unlink()
        p = self.run_driver("run", MODEL_FILES="a.gguf b.gguf", SETTINGS="10:2.0", LAST="exit=1")
        self.assertEqual(p.returncode, 1)
        self.assertEqual(self.calls().count("sh voxcpm-bench.sh"), 2)   # a failed model does not stop the next

    def test_a_model_is_pushed_only_when_its_hash_differs(self):
        models = self.root / "models"
        models.mkdir()
        (models / "a.gguf").write_bytes(b"weights")
        want = subprocess.run(["sha256sum", str(models / "a.gguf")], capture_output=True, text=True).stdout.split()[0]
        p = self.run_driver("push-models", MODELS=str(models), MODEL_FILES="a.gguf", DEVICE_HASH=want)
        self.assertEqual(p.returncode, 0, p.stderr)
        self.assertNotIn("push ", self.calls())
        self.log.unlink()
        p = self.run_driver("push-models", MODELS=str(models), MODEL_FILES="a.gguf", DEVICE_HASH="0")
        self.assertNotEqual(p.returncode, 0)   # pushed, and the stand-in's hash still differs: refused, not trusted
        self.assertIn("push a.gguf /data/local/tmp/voxcpm/models/a.gguf", self.calls())


if __name__ == "__main__":
    unittest.main()
