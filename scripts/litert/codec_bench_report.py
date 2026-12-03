#!/usr/bin/env python3
"""Summarise the LiteRT codec benchmark pulled from a phone, and check its output against ggml's (#584).

    python3 scripts/litert/codec_bench_report.py DIR

DIR holds the litert-bench app's `<tag>.json` and `<tag>-t<frames>.f32` files (tags starting `cpu` or `gpu`) and
`g1.flac`, ggtts-render's output for the same codes. Prints each run's create time, peak RSS and time per second of
audio by signature, then each output's correlation and RMS difference against g1.flac over the frames both cover.
"""
import json, glob, os, sys, statistics as st
import numpy as np, soundfile as sf

d = sys.argv[1]
ref, sr = sf.read(os.path.join(d, 'g1.flac'), dtype='float32')
print('ggml g1.flac', len(ref), sr, 'frames', len(ref) / 1920)

rows = {}
for f in sorted(glob.glob(os.path.join(d, 'cpu*.json')) + glob.glob(os.path.join(d, 'gpu*.json'))):
    j = json.load(open(f))
    tag = os.path.basename(f)[:-5]
    if 'error' in j:
        print(tag, 'ERROR', j['error']); continue
    print(tag, 'create_ms %.0f' % j['create_ms'], 'vm_hwm_MB %.0f' % (j['vm_hwm_kb'] / 1024))
    for s in j['signatures']:
        rows.setdefault((tag[:3], s['signature']), []).append(s)
        print('  ', s['signature'], 'median %.0f ms' % s['median_ms'], '%.0f ms/s' % s['ms_per_audio_s'],
              'native', ['%.0f' % x for x in s['native_ms']])

print('\nper arm and signature, median over rounds of each round median:')
for (arm, sig), ss in sorted(rows.items()):
    meds = [s['ms_per_audio_s'] for s in ss]
    print(arm, sig, 'ms per audio s: rounds', ['%.0f' % m for m in meds], 'median %.0f' % st.median(meds))

def cmp(a, b):
    n = min(len(a), len(b)); a = a[:n]; b = b[:n]
    return float(np.corrcoef(a, b)[0, 1]), float(np.sqrt(np.mean((a - b) ** 2))), n

print('\nparity against ggml g1.flac (first min(len) samples, 127 frames real, rest zero-padded codes):')
for f in sorted(glob.glob(os.path.join(d, '*-t*.f32'))):
    x = np.fromfile(f, dtype='<f4')
    sig = int(os.path.basename(f).split('-t')[1][:-4])
    n = min(sig, 127) * 1920
    c, r, _ = cmp(x[:n], ref[:n])
    print(os.path.basename(f), 'corr %.5f rms %.5f over %d samples' % (c, r, n))
