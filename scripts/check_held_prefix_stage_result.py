"""Accept only a complete strict probe result and successful capture marker."""
import re
import sys
from pathlib import Path

NAME = 'held_prefix_intervals_and_controls'
MARKER = 'stage captures written, per-shape tapped and untapped PCM bit-identical'


def check(status, log):
    lines = log.splitlines()
    if lines.count(MARKER) != 1:
        raise ValueError('missing or duplicated stage capture marker')
    if sum(bool(re.fullmatch(r'codes_sha256=[0-9a-f]{64} codes=1024', line)) for line in lines) != 1:
        raise ValueError('missing or duplicated synthetic code hash')
    if lines.count('same-run prefix48 frames 4..16 mismatch confirmed') != 1:
        raise ValueError('missing or duplicated same-run mismatch marker')
    if status != 101:
        raise ValueError('expected strict same-run parity failure')
    if lines.count(f'test {NAME} ... FAILED') != 1:
        raise ValueError('missing or duplicated failed test')
    if sum('held-prefix output differs from the batch in an emitted interval' in line for line in lines) != 1:
        raise ValueError('failure is not the original strict assertion')
    if sum(bool(re.match(r'^test result: FAILED\. 0 passed; 1 failed;', line)) for line in lines) != 1:
        raise ValueError('unexpected failing test count')



if __name__ == '__main__':
    try:
        check(int(sys.argv[1]), Path(sys.argv[2]).read_text())
    except (IndexError, OSError, ValueError) as error:
        print('invalid stage evidence:', error, file=sys.stderr)
        raise SystemExit(1)
