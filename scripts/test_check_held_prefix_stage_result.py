import unittest
from check_held_prefix_stage_result import check, MARKER, NAME


class StageResultTest(unittest.TestCase):
    def test_success_and_expected_strict_failure(self):
        good = f'{MARKER}\ntest {NAME} ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored; 3 filtered out\n'
        check(0, good)
        bad = (f'{MARKER}\nheld-prefix output differs from the batch in an emitted interval\n'
               f'test {NAME} ... FAILED\ntest result: FAILED. 0 passed; 1 failed; 0 ignored\n')
        check(101, bad)
        for status, log in [(0, ''), (0, good + good), (101, bad + bad),
                            (101, bad.replace('held-prefix output differs', 'other failure')),
                            (124, bad)]:
            with self.assertRaises(ValueError):
                check(status, log)


if __name__ == '__main__':
    unittest.main()
