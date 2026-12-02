import unittest
from check_held_prefix_stage_plant import check, NAMES


class StagePlantTest(unittest.TestCase):
    def test_exact_one_required_for_both_plants(self):
        for name in NAMES:
            listed = f'{name}: test\n\n1 test, 0 benchmarks\n'
            suffix = ' - should panic ... ok' if name == 'stage_tap_rejects_perturbed_pcm' else ' ... ok'
            ran = f'test {name}{suffix}\ntest result: ok. 1 passed; 0 failed; 0 ignored; 3 filtered out\n'
            check('list', name, listed)
            check('run', name, ran)
            for mode, value in [('list', ''), ('list', listed + listed),
                                ('run', ''), ('run', ran + ran),
                                ('run', f'test {name}_extra ... ok\n')]:
                with self.assertRaises(ValueError):
                    check(mode, name, value)
        with self.assertRaises(ValueError):
            check('run', 'unknown', 'test unknown ... ok\n')


if __name__ == '__main__':
    unittest.main()
