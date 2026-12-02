import hashlib
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SCRIPTS = Path(__file__).resolve().parent
DECODER = SCRIPTS / 'decode_held_prefix_stage_patch.py'
PATCH = SCRIPTS / 'held_prefix_stage.patch.in'


class DecodePatchTest(unittest.TestCase):
    def run_decoder(self, source, output):
        return subprocess.run([sys.executable, str(DECODER), str(source), str(output)],
                              capture_output=True, check=False)

    def test_exact_decode_and_refuse_overwrite(self):
        with tempfile.TemporaryDirectory() as temp:
            output = Path(temp) / 'out.patch'
            self.assertEqual(self.run_decoder(PATCH, output).returncode, 0)
            self.assertEqual(hashlib.sha256(output.read_bytes()).hexdigest(),
                             'f02de98fbf41d26ddde078af5a3bcd05690e8338f1d5588b36911eb20d27bf5f')
            output.write_bytes(b'sentinel')
            self.assertNotEqual(self.run_decoder(PATCH, output).returncode, 0)
            self.assertEqual(output.read_bytes(), b'sentinel')

    def test_corrupted_input_refused_before_output(self):
        with tempfile.TemporaryDirectory() as temp:
            source, output = Path(temp) / 'bad', Path(temp) / 'out'
            source.write_bytes(PATCH.read_bytes() + b'bad')
            self.assertNotEqual(self.run_decoder(source, output).returncode, 0)
            self.assertFalse(output.exists())


if __name__ == '__main__':
    unittest.main()
