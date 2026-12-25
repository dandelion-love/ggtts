"""Offline regression tests for the Android flow-head case format and verdict."""
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import unittest


SCRIPT = Path(__file__).with_name("voxcpm_flow_npu_case.py")


class FlowNpuCaseTest(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.trace = Path(work.name) / "trace.f32"
        self.trace.write_bytes(struct.pack("<3329f", *range(2560), 0.5, *range(2561, 3329)))
        self.case = Path(work.name) / "case"
        self.plant = Path(work.name) / "plant"

    def invoke(self, action, directory, *options):
        return subprocess.run(
            [sys.executable, SCRIPT, action, self.trace, directory, "--call", "0", *options],
            capture_output=True, text=True,
        )

    def write_outputs(self, *, reverse=False):
        values = (range(2561, 2817), range(2817, 3073))
        if reverse:
            values = tuple(reversed(values))
        for i, output in enumerate(values):
            (self.case / f"cpu-r1g-o{i}.f32").write_bytes(struct.pack("<256f", *output))

    def test_inputs_follow_signature_order_and_plant_only_reverses_x(self):
        self.assertEqual(self.invoke("prepare", self.case).returncode, 0)
        self.assertEqual(self.invoke("prepare", self.plant, "--plant").returncode, 0)
        x, previous, steer, time = [(self.case / f"r1g-i{i}.bin").read_bytes() for i in range(4)]
        self.assertEqual(struct.unpack("<256f", x), tuple(range(256)))
        self.assertEqual(struct.unpack("<256f", previous), tuple(range(256, 512)))
        self.assertEqual(struct.unpack("<2048f", steer), tuple(range(512, 2560)))
        time_values = struct.unpack("<1024f", time)
        self.assertAlmostEqual(time_values[0], -0.4677718)
        self.assertAlmostEqual(time_values[512], -0.8838493)
        plant_x = (self.plant / "r1g-i0.bin").read_bytes()
        self.assertEqual(plant_x, x[768:] + x[512:768] + x[256:512] + x[:256])
        for i, original in enumerate((previous, steer, time), start=1):
            self.assertEqual((self.plant / f"r1g-i{i}.bin").read_bytes(), original)

    def test_exact_outputs_and_swapped_outputs(self):
        self.case.mkdir()
        self.write_outputs()
        self.assertEqual(self.invoke("verify", self.case, "--tag", "cpu").returncode, 0)
        self.assertEqual(self.invoke("verify", self.case, "--tag", "cpu", "--plant").returncode, 1)
        self.write_outputs(reverse=True)
        self.assertEqual(self.invoke("verify", self.case, "--tag", "cpu").returncode, 1)
        self.assertEqual(self.invoke("verify", self.case, "--tag", "cpu", "--plant").returncode, 0)

    def test_missing_short_and_nonfinite_outputs_fail_even_with_plant(self):
        self.case.mkdir()
        self.write_outputs(reverse=True)
        output = self.case / "cpu-r1g-o0.f32"
        for malformed in (b"", struct.pack("<256f", *([float("nan")] * 256))):
            output.write_bytes(malformed)
            self.assertEqual(self.invoke("verify", self.case, "--tag", "cpu", "--plant").returncode, 1)
        output.unlink()
        self.assertEqual(self.invoke("verify", self.case, "--tag", "cpu", "--plant").returncode, 1)

    def test_short_trace_fails_before_creating_case(self):
        self.trace.write_bytes(self.trace.read_bytes()[:-4])
        self.assertEqual(self.invoke("prepare", self.case).returncode, 1)
        self.assertFalse(self.case.exists())


if __name__ == "__main__":
    unittest.main()
