import importlib.util
import pathlib
import struct
import unittest

path = pathlib.Path(__file__).with_name('diagnostic_stage_compare.py')
spec = importlib.util.spec_from_file_location('stage_compare', path)
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


class StageCompareTest(unittest.TestCase):
    def test_strided_time_axis_and_bit_difference(self):
        # Two channels at each time, with padding between time positions.
        data = struct.pack('<6f', 1, 2, 99, 3, 4, 99)
        changed = struct.pack('<6f', 1, 2, 99, 3, -0.0, 99)
        t = ([2, 2, 1, 1], [4, 12, 24, 24], 1, data)
        other = ([2, 2, 1, 1], [4, 12, 24, 24], 1, changed)
        self.assertEqual(module.compare(t, other, 1)[0], 0)
        count, first, first_time, maximum, nonfinite = module.compare(t, other, 2)
        self.assertEqual((count, first, first_time, maximum, nonfinite), (1, (1, 1, 0, 0), 1, 4.0, False))

    def test_bad_layout_and_short_buffer_refused(self):
        valid = ([1, 1, 1, 1], [4, 4, 4, 4], 0, bytes(4))
        for bad in [([1, 1, 1, 1], [1, 4, 4, 4], 0, bytes(4)),
                    ([1, 1, 1, 1], [4, 4, 4, 4], 0, bytes(3))]:
            with self.assertRaises(ValueError):
                module.compare(valid, bad, 1)
        with self.assertRaises(ValueError):
            module.compare(valid, valid, 2)

    def test_signed_zero_nonfinite_and_incompatible_shape(self):
        positive = ([1, 1, 1, 1], [4, 4, 4, 4], 0, struct.pack('<f', 0.0))
        negative = ([1, 1, 1, 1], [4, 4, 4, 4], 0, struct.pack('<f', -0.0))
        self.assertEqual(module.compare(positive, negative, 1)[0], 1)
        nan = ([1, 1, 1, 1], [4, 4, 4, 4], 0, struct.pack('<f', float('nan')))
        self.assertTrue(module.compare(nan, positive, 1)[-1])
        other_axis = ([1, 1, 1, 1], [4, 4, 4, 4], 1, bytes(4))
        with self.assertRaises(ValueError):
            module.compare(positive, other_axis, 1)

    def test_different_valid_strides_and_overlapping_layout(self):
        packed = ([2, 2, 1, 1], [4, 8, 16, 16], 1, struct.pack('<4f', 1, 2, 3, 4))
        padded = ([2, 2, 1, 1], [4, 12, 24, 24], 1, struct.pack('<6f', 1, 2, 99, 3, 4, 99))
        self.assertEqual(module.compare(packed, padded, 2)[0], 0)
        overlapping = ([2, 2, 1, 1], [4, 4, 16, 16], 1, bytes(16))
        with self.assertRaises(ValueError):
            module.compare(packed, overlapping, 2)


    def test_frame_interval_mapping_and_first_time(self):
        left = ([1, 6, 1, 1], [4, 4, 24, 24], 1, struct.pack('<6f', 0, 1, 2, 3, 4, 5))
        right = ([1, 6, 1, 1], [4, 4, 24, 24], 1, struct.pack('<6f', 9, 1, 2, 8, 4, 5))
        result = module.compare_codec_frames(left, right, start_frame=1, end_frame=2,
                                             units_per_frame=2, origin_frame=0)
        self.assertEqual(result[:3], (1, (0, 3, 0, 0), 3))
        with self.assertRaises(ValueError):
            module.compare_codec_frames(left, right, start_frame=0, end_frame=1,
                                        units_per_frame=0, origin_frame=0)
        with self.assertRaises(ValueError):
            module.compare_codec_frames(left, right, start_frame=2, end_frame=4,
                                        units_per_frame=2, origin_frame=0)


    def test_different_graph_lengths_compare_same_absolute_interval(self):
        base = {'label': 'layer', 'dtype': 'f32', 'byte_order': 'little',
                'time_axis': 1, 'origin_frame': 0, 'units_per_frame': 1}
        prefix = dict(base, input_frames=4, shape=[1, 4, 1, 1],
                      strides=[4, 4, 16, 16], data=struct.pack('<4f', 0, 1, 2, 3))
        full = dict(base, input_frames=6, shape=[1, 6, 1, 1],
                    strides=[4, 4, 24, 24], data=struct.pack('<6f', 9, 1, 8, 3, 4, 5))
        self.assertEqual(module.compare_captures(prefix, full, start_frame=1, end_frame=2)[0], 0)
        self.assertEqual(module.compare_captures(prefix, full, start_frame=1, end_frame=4)[:3],
                         (1, (0, 2, 0, 0), 2))
    def test_capture_metadata_fails_closed(self):
        capture = {'label': 'transformer.0', 'dtype': 'f32', 'byte_order': 'little',
                   'time_axis': 1, 'origin_frame': 0, 'units_per_frame': 1, 'input_frames': 2,
                   'shape': [1, 2, 1, 1], 'strides': [4, 4, 8, 8],
                   'data': struct.pack('<2f', 1, 2)}
        self.assertEqual(module.compare_captures(capture, dict(capture),
                                                 start_frame=0, end_frame=2)[0], 0)
        for key, value in [('label', 'different'), ('byte_order', 'big'),
                           ('dtype', 'f16'), ('units_per_frame', 2), ('origin_frame', 1)]:
            other = dict(capture, **{key: value})
            with self.assertRaises(ValueError):
                module.compare_captures(capture, other, start_frame=0, end_frame=2)
        nonfinite = dict(capture, data=struct.pack('<2f', float('nan'), 2))
        with self.assertRaises(ValueError):
            module.compare_captures(capture, nonfinite, start_frame=0, end_frame=2)
        with self.assertRaises(ValueError):
            module.compare_captures(capture, dict(capture, input_frames=3), start_frame=0, end_frame=2)
        incomplete = dict(capture)
        del incomplete['shape']
        with self.assertRaises(ValueError):
            module.compare_captures(incomplete, capture, start_frame=0, end_frame=2)


if __name__ == '__main__':
    unittest.main()
