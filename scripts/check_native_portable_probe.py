"""Classify one strict one-text run and verify its saved-code identity."""
import hashlib
import re
import sys
from pathlib import Path

NAME = 'held_prefix_intervals_and_controls'
FAILURE = 'held-prefix output differs from the batch in an emitted interval'
INTERVALS = ('prefix 36 emitted frames 0..4', 'prefix 48 emitted frames 4..16',
             'prefix 60 emitted frames 16..28')


def check(status, log, codes):
    lines = log.splitlines()
    if lines.count(f'{NAME}: test') != 1 or lines.count('1 test, 0 benchmarks') != 1:
        raise ValueError('expected exactly one listed probe')
    if len(codes) != 4096:
        raise ValueError('invalid saved-code length')
    digest = hashlib.sha256(codes).hexdigest()
    if lines.count(f'codes_sha256={digest} codes=1024') != 1:
        raise ValueError('missing or mismatched saved-code hash')
    for label in ('batch repeat', 'prefix 36 repeat', 'prefix 48 repeat', 'prefix 60 repeat',
                  'same-shape changed-future frames 0..28'):
        matches = [line for line in lines if line.startswith(label + ': ')]
        if len(matches) != 1 or 'first_sample=None' not in matches[0]:
            raise ValueError('repeatability or causal control failed: ' + label)
    for label in ('short-hold negative control', 'lost-context negative control'):
        matches = [line for line in lines if line.startswith(label + ': ')]
        if len(matches) != 1 or not re.search(r'first_sample=Some\(\d+\)', matches[0]):
            raise ValueError('negative control did not fire: ' + label)
    differences = []
    for label in INTERVALS:
        matches = [line for line in lines if line.startswith(label + ': ')]
        if len(matches) != 1:
            raise ValueError('missing or duplicated emitted interval')
        match = re.search(r'first_sample=(None|Some\(\d+\))', matches[0])
        if match is None:
            raise ValueError('invalid emitted interval')
        differences.append(match.group(1) != 'None')
    if status == 0:
        if any(differences) or lines.count(f'test {NAME} ... ok') != 1:
            raise ValueError('invalid successful strict result')
        if sum(line.startswith('test result: ok. 1 passed; 0 failed; 0 ignored;') for line in lines) != 1:
            raise ValueError('wrong successful test count')
        return 'match'
    if status == 101:
        if not any(differences) or lines.count(f'test {NAME} ... FAILED') != 1:
            raise ValueError('missing strict mismatch')
        if sum(FAILURE in line for line in lines) != 1:
            raise ValueError('failure is not the original strict assertion')
        if sum(line.startswith('test result: FAILED. 0 passed; 1 failed;') for line in lines) != 1:
            raise ValueError('wrong failed test count')
        return 'mismatch'
    raise ValueError('probe did not finish with recognized status')


if __name__ == '__main__':
    try:
        codes_path = Path(sys.argv[3])
        if codes_path.stat().st_size != 4096:
            raise ValueError('invalid saved-code length')
        print(check(int(sys.argv[1]), Path(sys.argv[2]).read_text(), codes_path.read_bytes()))
    except (IndexError, OSError, ValueError) as error:
        print('invalid native-portable evidence:', error, file=sys.stderr)
        raise SystemExit(1)
