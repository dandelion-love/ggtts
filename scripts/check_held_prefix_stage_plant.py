"""Require exactly one listed and successful native stage guard plant."""
import sys
from pathlib import Path

NAMES = {'stage_probe_rejects_wrong_code_hash', 'stage_tap_rejects_perturbed_pcm', 'stage_probe_requires_same_run_mismatch'}


def check(mode, name, output):
    if name not in NAMES:
        raise ValueError('unexpected plant')
    if mode == 'list':
        line = name + ': test'
    elif mode == 'run':
        suffix = ' - should panic ... ok' if name == 'stage_tap_rejects_perturbed_pcm' else ' ... ok'
        line = 'test ' + name + suffix
    else:
        raise ValueError('unexpected check mode')
    if output.splitlines().count(line) != 1:
        raise ValueError('expected exactly one selected and successful plant')
    if mode == 'list' and output.splitlines().count('1 test, 0 benchmarks') != 1:
        raise ValueError('unexpected plant inventory count')
    if mode == 'run' and sum(line.startswith('test result: ok. 1 passed; 0 failed; 0 ignored;') for line in output.splitlines()) != 1:
        raise ValueError('unexpected plant execution count')


if __name__ == '__main__':
    try:
        check(sys.argv[1], sys.argv[2], Path(sys.argv[3]).read_text())
    except (IndexError, OSError, ValueError) as error:
        print('invalid stage plant evidence:', error, file=sys.stderr)
        raise SystemExit(1)
