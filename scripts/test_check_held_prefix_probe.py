import unittest
from check_held_prefix_probe import NAME, check

class EvidenceTest(unittest.TestCase):
    def test_list_and_run_require_exactly_one_match(self):
        for mode, valid in [('list', NAME + ': test'), ('run', 'test ' + NAME + ' ... ok')]:
            check(mode, valid + '\n')
            for bad in ('0 tests\n', valid + '\n' + valid + '\n', valid + '_other\n'):
                with self.subTest(mode=mode, bad=bad), self.assertRaises(ValueError):
                    check(mode, bad)

if __name__ == '__main__':
    unittest.main()
