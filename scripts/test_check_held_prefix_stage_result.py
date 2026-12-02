import unittest
from check_held_prefix_stage_result import check, MARKER, NAME


class StageResultTest(unittest.TestCase):
    def test_requires_same_run_strict_failure(self):
        marker = 'same-run prefix48 frames 4..16 mismatch confirmed'
        bad = (f'codes_sha256={"a" * 64} codes=1024\n{MARKER}\n{marker}\nheld-prefix output differs from the batch in an emitted interval\n'
               f'test {NAME} ... FAILED\ntest result: FAILED. 0 passed; 1 failed; 0 ignored\n')
        check(101, bad)
        for status, log in [(0, bad), (101, ''), (101, bad + bad),
                            (101, bad.replace(marker, 'other interval mismatch')),
                            (101, bad.replace('held-prefix output differs', 'other failure')),
                            (124, bad)]:
            with self.assertRaises(ValueError):
                check(status, log)



if __name__ == '__main__':
    unittest.main()
