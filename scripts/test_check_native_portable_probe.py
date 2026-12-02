import hashlib
import unittest
from check_native_portable_probe import check, NAME, FAILURE, INTERVALS


def sample(mismatch):
    codes = bytes(4096)
    h = hashlib.sha256(codes).hexdigest()
    lines = [f'{NAME}: test', '1 test, 0 benchmarks', f'codes_sha256={h} codes=1024']
    for label in ('batch repeat', 'prefix 36 repeat', 'prefix 48 repeat', 'prefix 60 repeat',
                  'same-shape changed-future frames 0..28'):
        lines.append(label + ': first_sample=None')
    for n, label in enumerate(INTERVALS):
        lines.append(label + (': first_sample=Some(42)' if mismatch and n == 1 else ': first_sample=None'))
    for label in ('short-hold negative control', 'lost-context negative control'):
        lines.append(label + ': first_sample=Some(3)')
    if mismatch:
        lines += [FAILURE, f'test {NAME} ... FAILED', 'test result: FAILED. 0 passed; 1 failed;']
    else:
        lines += [f'test {NAME} ... ok', 'test result: ok. 1 passed; 0 failed; 0 ignored;']
    return '\n'.join(lines), codes


class NativePortableEvidenceTest(unittest.TestCase):
    def test_strict_result_and_controls(self):
        good, codes = sample(False)
        bad, _ = sample(True)
        self.assertEqual(check(0, good, codes), 'match')
        self.assertEqual(check(101, bad, codes), 'mismatch')
        for status, log, data in [(0, '', codes), (101, bad + bad, codes),
                                  (101, bad.replace(FAILURE, 'other failure'), codes),
                                  (101, bad.replace('lost-context negative control: first_sample=Some(3)',
                                                    'lost-context negative control: first_sample=None'), codes),
                                  (101, bad, bytes([1]) + codes[1:]), (124, bad, codes),
                                  (0, good.replace('1 test, 0 benchmarks', '0 tests, 0 benchmarks'), codes)]:
            with self.assertRaises(ValueError):
                check(status, log, data)


if __name__ == '__main__':
    unittest.main()
