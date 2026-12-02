#!/usr/bin/env python3
"""Reject a missing, duplicated or non-executed exact diagnostic selection."""
import sys
from pathlib import Path

NAME = 'held_prefix_intervals_and_controls'

def check(mode, output):
    if mode == 'list':
        expected = NAME + ': test'
    elif mode == 'run':
        expected = 'test ' + NAME + ' ... ok'
    else:
        raise ValueError('unknown probe check mode')
    if output.splitlines().count(expected) != 1:
        raise ValueError('expected exactly one selected and successful probe')

if __name__ == '__main__':
    try:
        check(sys.argv[1], Path(sys.argv[2]).read_text())
    except (IndexError, OSError, ValueError) as error:
        print('invalid diagnostic evidence:', error, file=sys.stderr)
        sys.exit(1)
