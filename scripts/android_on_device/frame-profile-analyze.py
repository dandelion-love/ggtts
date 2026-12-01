"""Per-component split from frame-profile runs. usage: analyze.py DATA_DIR TAG  (reads TAG-timed-N.timing.json)"""
import json, statistics as st, sys, glob

d, tag = sys.argv[1], sys.argv[2]
TALKER_B = 1497.9e6 + 6.7e6 + 0.0   # talker.blk + talker.codec_head (q8_0 bytes, GGUF header)
CP_BLK, CP_HEAD, CP_PROJ = 83.6e6, 2228224, 2.2e6
rows = []
for p in sorted(glob.glob(f'{d}/{tag}-timed-*.timing.json')):
    j = json.load(open(p)); c = j['components']; s = j['stages']
    n = c['code_predictor_calls']; ts = c['talker_steps']
    cp = c['code_predictor_ns'] / n / 1e6
    pre = c['code_predictor_prefill_ns'] / n / 1e6
    steps = cp - pre
    tstep = c['talker_step_ns'] / ts / 1e6
    gen = s['generate_ns'] / 1e6
    host = gen - (c['talker_prefill_ns'] + c['talker_step_ns'] + c['code_predictor_ns']) / 1e6
    aud = j['audio_seconds']
    rows.append(dict(run=p.split('/')[-1].split('.')[0], frames=j['frames_generated'], audio_s=aud, talker_step_ms=tstep,
        talker_prefill_ms=c['talker_prefill_ns'] / 1e6, cp_ms=cp, cp_prefill_ms=pre, cp_step_ms=steps / 14,
        cp_steps14_ms=steps, host_ms_total=host, host_ms_per_frame=host / n, gen_ms=gen,
        frame_ms=gen / n, decode_ms=s['decode_ns'] / 1e6, decode_s_per_10s=s['decode_ns'] / 1e9 * 10 / aud,
        render_ms=j['render_ms'], load_ms=j['load_ms'], fps=s['generated_frames_per_second']))
keys = [k for k in rows[0] if k != 'run']
print('run  ' + ' '.join(f'{k}' for k in keys))
for r in rows:
    print(r['run'], ' '.join(f'{r[k]:.2f}' for k in keys))
med = {k: st.median(r[k] for r in rows) for k in keys}
print('MEDIAN', ' '.join(f'{k}={med[k]:.2f}' for k in keys))
tp = med['talker_step_ms']; cpm = med['cp_ms']
print(f'talker GB/s  = {TALKER_B / (tp / 1e3) / 1e9:.1f}   ({TALKER_B/1e6:.1f} MB per step)')
cp_bytes = 15 * CP_BLK + 15 * CP_HEAD + CP_PROJ
print(f'predictor GB/s = {cp_bytes / (cpm / 1e3) / 1e9:.1f}   ({cp_bytes/1e6:.1f} MB per frame: 15 passes of the block, 15 heads)')
fr = med['frame_ms']
for k, v in (('talker_step', med['talker_step_ms']), ('cp_prefill', med['cp_prefill_ms']), ('cp_steps14', med['cp_steps14_ms']), ('host', med['host_ms_per_frame'])):
    print(f'share {k}: {v / fr * 100:.1f}% of generate per frame ({fr:.1f} ms)')
tot = fr + med['decode_ms'] / rows[0]['frames']
print(f'share of generate+decode per frame: talker {med["talker_step_ms"]/tot*100:.1f}%, predictor {cpm/tot*100:.1f}%, decode {med["decode_ms"]/rows[0]["frames"]/tot*100:.1f}%')
