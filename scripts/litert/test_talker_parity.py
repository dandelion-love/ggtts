#!/usr/bin/env python3
"""Tests for talker_parity.py, the talker exports' parity gate (#795), on outputs written here.

The gate passes a near-identical run and refuses each of these:
- an all-zero output, which a plain `min` passed because its correlation is NaN;
- a constant output;
- a missing output;
- an output of the wrong size;
- an output with a low correlation;
- a directory with no outputs.

It also checks that `talker_export.py --check` takes the same NaN-aware minimum. Needs numpy; runs on any host.
"""
import math
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
SCRIPT = HERE / "talker_parity.py"
sys.path.insert(0, str(HERE))
import talker_parity  # noqa: E402

SHAPES = [(1, 3072), (1, 2048), (4, 1, 8, 1, 128), (4, 1, 8, 1, 128)]


def write(d, tag, i, a):
    np.asarray(a, dtype="<f4").tofile(os.path.join(d, f"{tag}-step-o{i}.f32"))


def case(d, seed=0):
    """torch's outputs and a bench run (`npu`) that matches them to about 1e-3."""
    rng = np.random.default_rng(seed)
    for i, shape in enumerate(SHAPES):
        a = rng.standard_normal(shape).astype(np.float32)
        write(d, "torch", i, a)
        write(d, "npu", i, a + 1e-3 * rng.standard_normal(shape))


def run(d, *extra):
    p = subprocess.run([sys.executable, str(SCRIPT), d, "npu", *extra], capture_output=True, text=True)
    return p.returncode, p.stdout


class Gate(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.d = self.tmp.name

    def tearDown(self):
        self.tmp.cleanup()

    def refused(self, needle=None):
        code, out = run(self.d)
        self.assertEqual(code, 1, out)
        self.assertIn("REFUSED", out)
        if needle:
            self.assertIn(needle, out)

    def test_matching_run_passes(self):
        case(self.d)
        code, out = run(self.d)
        self.assertEqual(code, 0, out)
        self.assertIn("PASS", out)

    def test_all_zero_output_is_refused(self):
        """The planted case from the review: np.corrcoef gives NaN, and min(1.0, nan) is 1.0."""
        case(self.d)
        write(self.d, "npu", 0, np.zeros(SHAPES[0]))
        self.refused("correlation undefined")

    def test_constant_output_is_refused(self):
        case(self.d)
        write(self.d, "npu", 3, np.full(SHAPES[3], 0.5))
        self.refused("correlation undefined")

    def test_missing_output_is_refused(self):
        case(self.d)
        os.remove(os.path.join(self.d, "npu-step-o2.f32"))
        self.refused("npu wrote no output")

    def test_wrong_size_is_refused(self):
        case(self.d)
        write(self.d, "npu", 1, np.ones(100))
        self.refused("size 100")

    def test_low_correlation_is_refused(self):
        case(self.d)
        write(self.d, "npu", 1, np.random.default_rng(9).standard_normal(SHAPES[1]))
        self.refused()

    def test_no_outputs_is_refused(self):
        self.refused()


class Lowest(unittest.TestCase):
    def test_plain_min_hides_nan(self):
        """Why the gate needs `lowest`: the plain minimum the old gate took drops a NaN that comes second."""
        self.assertEqual(min(1.0, math.nan), 1.0)

    def test_lowest_keeps_nan(self):
        self.assertTrue(math.isnan(talker_parity.lowest(1.0, math.nan)))
        self.assertTrue(math.isnan(talker_parity.lowest(math.nan, 0.5, 0.9)))
        self.assertEqual(talker_parity.lowest(1.0, 0.9995, 0.99999), 0.9995)

    def test_corr_of_a_constant_is_nan(self):
        x = np.random.default_rng(1).standard_normal(64)
        self.assertTrue(math.isnan(talker_parity.corr(np.zeros(64), x)))
        self.assertAlmostEqual(talker_parity.corr(x, 2 * x + 1), 1.0, places=12)

    def test_talker_export_uses_the_nan_aware_minimum(self):
        import talker_export

        self.assertIs(talker_export.lowest, talker_parity.lowest)
        self.assertIs(talker_export.corr, talker_parity.corr)


if __name__ == "__main__":
    unittest.main()
