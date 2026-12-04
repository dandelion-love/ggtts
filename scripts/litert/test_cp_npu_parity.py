#!/usr/bin/env python3
"""Tests for cp_npu_parity.py, on outputs written here: it passes a near-identical run, and refuses a wrong row, a
wrong written cache slot, a run missing one output, a run with no outputs, and slots that do not fit the cache. It
reads the caches at the case's `--start`. Needs numpy; runs on any host."""
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import numpy as np

SCRIPT = Path(__file__).resolve().parent / "cp_npu_parity.py"
CACHE = (5, 1, 8, 17, 128)


def write(d, tag, sig, i, a):
    np.asarray(a, dtype="<f4").tofile(os.path.join(d, f"{tag}-{sig}-o{i}.f32"))


def case(d, rows=(1, 4, 8), seed=0):
    """A reference run (`ref`) and a test run (`npu`) that matches it to about 1e-4."""
    rng = np.random.default_rng(seed)
    for k in rows:
        for i, shape in enumerate([(k, 1024), CACHE, CACHE]):
            a = rng.standard_normal(shape).astype(np.float32)
            write(d, "ref", f"v{k}", i, a)
            write(d, "npu", f"v{k}", i, a + 1e-4 * rng.standard_normal(shape))


def run(d, *extra):
    p = subprocess.run([sys.executable, str(SCRIPT), d, "ref", "npu", *extra], capture_output=True, text=True)
    return p.returncode, p.stdout


class Parity(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.d = self.tmp.name

    def tearDown(self):
        self.tmp.cleanup()

    def test_matching_run_passes(self):
        case(self.d)
        code, out = run(self.d)
        self.assertEqual(code, 0, out)
        self.assertIn("PASS", out)

    def test_one_wrong_row_is_refused(self):
        case(self.d)
        a = np.fromfile(os.path.join(self.d, "npu-v8-o0.f32"), dtype="<f4").reshape(8, 1024)
        a[5] = np.random.default_rng(9).standard_normal(1024)
        write(self.d, "npu", "v8", 0, a)
        code, out = run(self.d)
        self.assertEqual(code, 1, out)
        self.assertIn("REFUSED", out)

    def test_missing_output_is_refused(self):
        case(self.d)
        os.remove(os.path.join(self.d, "npu-v8-o0.f32"))
        code, out = run(self.d)
        self.assertEqual(code, 1, out)
        self.assertIn("npu wrote no output", out)
        self.assertIn("REFUSED", out)

    def test_whole_signature_missing_is_refused(self):
        case(self.d)
        for i in range(3):
            os.remove(os.path.join(self.d, f"npu-v8-o{i}.f32"))
        code, out = run(self.d)
        self.assertEqual(code, 1, out)

    def test_no_outputs_is_refused(self):
        code, out = run(self.d)
        self.assertEqual(code, 1, out)

    def test_cache_read_at_start(self):
        case(self.d, rows=(4,))
        # Spoil the slots a pass from slot 6 writes, and leave 1..4 intact.
        a = np.fromfile(os.path.join(self.d, "npu-v4-o1.f32"), dtype="<f4").reshape(CACHE)
        a[:, :, :, 6:10, :] = np.random.default_rng(7).standard_normal(a[:, :, :, 6:10, :].shape)
        write(self.d, "npu", "v4", 1, a)
        self.assertEqual(run(self.d)[0], 0, "slots 1..4 are intact, so the default start passes")
        code, out = run(self.d, "--start", "6")
        self.assertEqual(code, 1, out)
        self.assertIn("written slots 6..9", out)

    def test_slots_past_the_cache_are_refused(self):
        case(self.d, rows=(8,))
        code, out = run(self.d, "--start", "12")
        self.assertEqual(code, 1, out)
        self.assertIn("do not fit", out)


if __name__ == "__main__":
    unittest.main()
