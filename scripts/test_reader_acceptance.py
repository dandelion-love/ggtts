"""A partial Flutter stream cannot satisfy reader acceptance."""
import unittest
from reader_acceptance import CASES, check


class CoverageTest(unittest.TestCase):
    def test_require_each_visible_success(self):
        stream = []
        for names in CASES.values():
            for name in names:
                ident = len(stream)
                stream.extend([{"type": "testStart", "test": {"id": ident, "name": name}},
                               {"type": "testDone", "testID": ident, "result": "success"}])
        self.assertTrue(all(check(stream).values()))
        self.assertFalse(all(check(stream[:-1]).values()))
        for bad in (dict(skipped=True), dict(hidden=True), dict(result="failure")):
            self.assertFalse(all(check(stream[:-1] + [{**stream[-1], **bad}]).values()))


if __name__ == "__main__":
    unittest.main()
