import json
import unittest

from playback_trace import replay


def piece(index, elapsed_us, frames=24000, rate=24000):
    return "ggtts-piece " + json.dumps(dict(index=index, elapsed_us=elapsed_us, frames=frames, rate=rate))


class TraceReplayTest(unittest.TestCase):
    def test_just_in_time_has_no_extra_start_delay(self):
        result = replay([piece(0, 0), piece(1, 1_000_000)])
        self.assertEqual(result["ideal_continuous_start_seconds"], 0)
        self.assertEqual(result["audio_seconds"], 2)

    def test_late_piece_is_detected(self):
        result = replay([piece(0, 0), piece(1, 2_000_000)])
        self.assertEqual(result["ideal_continuous_start_seconds"], 1)
        self.assertEqual(result["limiting_piece"], 1)

    def test_empty_callback_does_not_start_playback(self):
        result = replay([piece(0, 0, 0, 0), piece(1, 2_000_000)])
        self.assertEqual(result["first_piece_seconds"], 2)
        self.assertEqual(result["ideal_continuous_start_seconds"], 2)
        self.assertEqual(result["limiting_piece"], 1)

    def test_mixed_rates_and_empty_only_are_rejected(self):
        for lines in ([piece(0, 0), piece(1, 1, 48000, 48000)], [piece(0, 0, 0)]):
            with self.subTest(lines=lines), self.assertRaises(ValueError):
                replay(lines)

    def test_result_states_prefix_may_be_incomplete(self):
        self.assertIn("observed prefix", replay([piece(0, 0)])["interpretation"])

    def test_missing_or_out_of_order_records_are_rejected(self):
        for lines in ([], [piece(0, 2), piece(1, 1)], [piece(0, 0), piece(2, 1)]):
            with self.subTest(lines=lines), self.assertRaises(ValueError):
                replay(lines)


if __name__ == "__main__":
    unittest.main()
