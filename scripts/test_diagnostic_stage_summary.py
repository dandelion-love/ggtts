import json
from pathlib import Path
import struct
import tempfile
import unittest

import diagnostic_stage_summary as summary


class SummaryTest(unittest.TestCase):
    def make_capture(self, directory, frames, value=2.0):
        row = {'label': 'layer', 'dtype': 'f32', 'byte_order': 'little',
               'time_axis': 1, 'origin_frame': 0, 'units_per_frame': 1,
               'input_frames': frames, 'shape': [1, frames, 1, 1],
               'strides': [4, 4, frames * 4, frames * 4],
               'file': f'{frames}_layer.bin', 'repeat_file': f'{frames}_layer_repeat.bin'}
        payload = struct.pack('<' + str(frames) + 'f', *([value] * frames))
        for key in ('file', 'repeat_file'):
            (directory / row[key]).write_bytes(payload)
        (directory / f'{frames}.json').write_text(json.dumps([row]))
        return row

    def test_complete_and_repeat_mismatch(self):
        with tempfile.TemporaryDirectory() as scratch:
            directory = Path(scratch)
            row = self.make_capture(directory, 48)
            self.make_capture(directory, 64)
            self.assertEqual(summary.summarize(directory, 4, 16, ['layer'])[0]['mismatches'], 0)
            (directory / row['repeat_file']).write_bytes(struct.pack('<48f', *([3.0] * 48)))
            with self.assertRaises(ValueError):
                summary.summarize(directory, 4, 16, ['layer'])

    def test_missing_expected_stage_and_path_traversal(self):
        with tempfile.TemporaryDirectory() as scratch:
            directory = Path(scratch)
            row = self.make_capture(directory, 48)
            self.make_capture(directory, 64)
            with self.assertRaises(ValueError):
                summary.summarize(directory, 4, 16, ['other'])
            row['repeat_file'] = row['file']
            (directory / '48.json').write_text(json.dumps([row]))
            with self.assertRaises(ValueError):
                summary.summarize(directory, 4, 16, ['layer'])
            row['file'] = '../outside'
            (directory / '48.json').write_text(json.dumps([row]))
            with self.assertRaises(ValueError):
                summary.summarize(directory, 4, 16, ['layer'])


if __name__ == '__main__':
    unittest.main()
