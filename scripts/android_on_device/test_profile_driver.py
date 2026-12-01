#!/usr/bin/env python3
"""Host-only safety checks; no Android device or model files are used."""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

SCRIPT = Path(__file__).with_name("profile-device.sh")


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
    *'tail -1'*) printf '%s\\n' 'exit=0' ;;
  esac ;;
esac
""")
        self.adb.chmod(0o755)
        self.env = dict(os.environ, ADB=str(self.adb), LOG=str(self.log), SERIAL="abc123")
        for key in ("TAG", "VARIANT", "TALKER", "CODEC", "EXPECT_MODEL"):
            self.env.pop(key, None)

    def run_driver(self, step, **env):
        return subprocess.run(["sh", str(SCRIPT), step], env={**self.env, **env}, capture_output=True, text=True)

    def calls(self):
        return self.log.read_text() if self.log.exists() else ""

    def test_unsafe_components_rejected_before_adb(self):
        for env in ({"TAG": "*"}, {"TAG": "ok;id"}, {"VARIANT": "x;id"},
                    {"TALKER": "/tmp/bad name.gguf"}, {"CODEC": "/tmp/$(id).gguf"}):
            with self.subTest(env=env):
                p = self.run_driver("profile", **env)
                self.assertNotEqual(p.returncode, 0)
                self.assertEqual(self.calls(), "")

    def test_serial_is_compared_literally(self):
        p = self.run_driver("check", SERIAL="abc.23")
        self.assertNotEqual(p.returncode, 0)
        self.assertNotIn("-s abc.23", self.calls())

    def test_expected_model_checked_before_standalone_mutation(self):
        for step in ("push-build", "push-models", "variant", "profile", "bandwidth", "pull"):
            with self.subTest(step=step):
                self.log.unlink(missing_ok=True)
                p = self.run_driver(step, EXPECT_MODEL="WRONG")
                self.assertNotEqual(p.returncode, 0)
                self.assertIn("getprop ro.product.model", self.calls())
                self.assertNotIn("mkdir", self.calls())
                self.assertNotIn("push ", self.calls())
                self.assertNotIn("frame-profile.sh", self.calls())

    def test_safe_profile_components_reach_only_named_device(self):
        p = self.run_driver("profile", TAG="run_1", VARIANT="android_armv8.6_1",
                            TALKER="/tmp/talker.q8.gguf", CODEC="/tmp/codec-12.gguf",
                            EXPECT_MODEL="SM-X710")
        self.assertEqual(p.returncode, 0, p.stderr)
        calls = self.calls()
        self.assertIn("-s abc123 shell", calls)
        self.assertIn("frame-profile.sh android_armv8.6_1", calls)


if __name__ == "__main__":
    unittest.main()
