#!/usr/bin/env python3
"""Report ggml CPU build configuration, or fail if evidence is incomplete."""
from pathlib import Path
import sys

KEYS = ('GGML_NATIVE', 'GGML_AVX', 'GGML_AVX2', 'GGML_AVX512', 'GGML_F16C', 'GGML_FMA')

def inspect(target, mode):
    base = Path(target) / 'release/build'
    caches = list(base.glob('ggtts-ggml-sys-*/out/build/CMakeCache.txt'))
    flags = list(base.glob('ggtts-ggml-sys-*/out/build/src/CMakeFiles/ggml-cpu.dir/flags.make'))
    if len(caches) != 1 or len(flags) != 1:
        raise ValueError('expected exactly one ggml cache and CPU flags file')
    rows = {}
    for line in caches[0].read_text().splitlines():
        for key in KEYS:
            if line.startswith(key + ':BOOL='):
                rows[key] = line.split('=', 1)[1]
    if set(rows) != set(KEYS) or any(v not in ('ON', 'OFF') for v in rows.values()):
        raise ValueError('missing or invalid ggml CPU options')
    if mode not in ('native', 'portable') or rows['GGML_NATIVE'] != ('ON' if mode == 'native' else 'OFF'):
        raise ValueError('unexpected native selection')
    if mode == 'portable' and rows['GGML_AVX512'] != 'OFF':
        raise ValueError('portable configuration enables AVX512')
    text = flags[0].read_text()
    lines = []
    for prefix in ('C_FLAGS =', 'CXX_FLAGS ='):
        found = [line for line in text.splitlines() if line.startswith(prefix)]
        if len(found) != 1 or not found[0].split('=', 1)[1].strip():
            raise ValueError('missing ' + prefix + ' CPU compiler flags')
        if mode == 'native' and '-march=native' not in found[0].split():
            raise ValueError('missing native selection in ' + prefix)
        if mode == 'portable' and any(flag == '-march' or flag.startswith(('-march=', '-mavx512')) or flag == '-mtune=native' for flag in found[0].split()):
            raise ValueError('nonportable CPU flags in ' + prefix)
        lines.append(found[0])
    return rows, lines

if __name__ == '__main__':
    try:
        rows, flags = inspect(sys.argv[1], sys.argv[2])
        print('ggml options:', rows)
        for line in flags: print('CPU compiler flags:', line)
    except (IndexError, OSError, ValueError) as error:
        print('missing or invalid build evidence:', error, file=sys.stderr)
        sys.exit(1)
