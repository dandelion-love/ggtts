#!/usr/bin/env python3
"""Compare an exported VoxCPM2 audio decoder with the engine's CPU decoder, line by line.

    voxcpm_vae_parity.py GRAPH.tflite LINES_DIR [--block 16] [--threads 4] [--reference ref16] [--floor ref4]
                         [--also SUFFIX ...] [--json REPORT.json] [--plant]

LINES_DIR holds, for each line `<id>`: `<id>.latents.f32` (from the `voxcpm_generate` example's --out) and the
`voxcpm_decode` example's audio of it: `<id>.ref16.f32` and `<id>.ref4.f32`, decoded at --block 16 and --block 4
from a model file whose decoder weights are not quantized (the f16 file). The graph (voxcpm_vae_export.py) is run on
this machine's CPU, block by block with its state carried, on the same latents.

For each line it prints the graph's distance from the reference beside the no-op floor: the distance between the
CPU decoder's own two block sizes, which decode the same audio. A distance is the largest sample difference and the
signal-to-difference ratio in dB (higher is closer). --also names further decodes of the same latents to place on
the same scale, such as the audio a quantized model file's decoder gives. It exits 1 when any line's graph audio is
more than --max-diff from the reference, 0 otherwise.

--plant proves the comparison can fail: it shifts the graph's audio by one sample and expects every line to exceed
--max-diff (exit 0 when they all do, 1 when any passes).

A tail shorter than the block is padded with zero frames and its audio cut to the frames given: the decoder is
causal, so what follows a frame never changes its samples.
"""
import argparse
import glob
import json
import os
import sys

import numpy as np


def distance(a, b):
    """(largest sample difference, signal-to-difference ratio in dB) of `b` from the reference `a`."""
    n = min(len(a), len(b))
    diff = a[:n].astype(np.float64) - b[:n].astype(np.float64)
    power = float(np.sum(a[:n].astype(np.float64) ** 2))
    noise = float(np.sum(diff ** 2))
    ratio = float("inf") if noise == 0 else 10 * np.log10(max(power, 1e-30) / noise)
    return float(np.max(np.abs(diff))) if n else 0.0, ratio


class Graph:
    def __init__(self, path, block, threads):
        from ai_edge_litert.interpreter import Interpreter

        self.it = Interpreter(model_path=path, num_threads=threads)
        name = f"b{block}"
        if name not in self.it.get_signature_list():
            raise SystemExit(f"{path} has no signature {name} (it has {sorted(self.it.get_signature_list())})")
        self.run = self.it.get_signature_runner(name)
        details = self.run.get_input_details()
        self.inputs = sorted(details, key=lambda k: int(k.rsplit("_", 1)[1]))
        self.shapes = [tuple(details[k]["shape"]) for k in self.inputs]
        self.outputs = sorted(self.run.get_output_details(), key=lambda k: int(k.rsplit("_", 1)[1]))
        self.block, self.channels = block, self.shapes[0][1]

    def decode(self, latents):
        """Audio for `latents` (frames x channels), block by block from a fresh state."""
        frames = latents.shape[0]
        state = [np.zeros(s, np.float32) for s in self.shapes[1:]]
        audio = []
        for start in range(0, frames, self.block):
            part = latents[start:start + self.block]
            z = np.zeros((1, self.channels, self.block), np.float32)
            z[0, :, :part.shape[0]] = part.T
            out = self.run(**dict(zip(self.inputs, [z, *state])))
            wave = out[self.outputs[0]].reshape(-1)
            audio.append(wave[:len(wave) // self.block * part.shape[0]])
            state = [out[k] for k in self.outputs[1:]]
        return np.concatenate(audio)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("graph")
    parser.add_argument("lines")
    parser.add_argument("--block", type=int, default=16)
    parser.add_argument("--threads", type=int, default=4)
    parser.add_argument("--reference", default="ref16", help="the suffix of the reference audio files")
    parser.add_argument("--floor", default="ref4", help="the suffix of the same decoder's audio at another block")
    parser.add_argument("--also", nargs="*", default=[], help="suffixes of other decodes to report beside the graph")
    parser.add_argument("--max-diff", type=float, default=2e-3,
                        help="the largest sample difference a line may have (samples are in -1..1)")
    parser.add_argument("--json")
    parser.add_argument("--plant", action="store_true")
    args = parser.parse_args()
    graph = Graph(args.graph, args.block, args.threads)
    rows = []
    for path in sorted(glob.glob(os.path.join(args.lines, "*.latents.f32"))):
        name = os.path.basename(path)[:-len(".latents.f32")]
        latents = np.fromfile(path, "<f4")
        if latents.size == 0 or latents.size % graph.channels:
            raise SystemExit(f"{path}: {latents.size} values is not a whole number of {graph.channels}-value frames")
        latents = latents.reshape(-1, graph.channels)
        cpu = np.fromfile(os.path.join(args.lines, f"{name}.{args.reference}.f32"), "<f4")
        other = np.fromfile(os.path.join(args.lines, f"{name}.{args.floor}.f32"), "<f4")
        got = graph.decode(latents)
        if len(got) != len(cpu) or len(other) != len(cpu):
            raise SystemExit(f"{name}: {len(got)} samples from the graph, {len(cpu)} and {len(other)} from the CPU")
        if args.plant:
            got = np.concatenate([got[1:], got[-1:]])
        floor, floor_db = distance(cpu, other)
        diff, db = distance(cpu, got)
        rows.append({"line": name, "frames": int(latents.shape[0]), "seconds": round(len(cpu) / 48000, 2),
                     "peak": round(float(np.max(np.abs(cpu))), 4), "floor_max": floor, "floor_db": floor_db,
                     "max": diff, "db": db, "also": {}})
        text = ""
        for suffix in args.also:
            more = np.fromfile(os.path.join(args.lines, f"{name}.{suffix}.f32"), "<f4")
            if len(more) != len(cpu):
                raise SystemExit(f"{name}.{suffix}.f32: {len(more)} samples, the reference has {len(cpu)}")
            d, r = distance(cpu, more)
            rows[-1]["also"][suffix] = {"max": d, "db": r}
            text += f"; {suffix} {d:.2e} ({r:5.1f} dB)"
        print(f"{name}: {rows[-1]['seconds']:6.2f} s, peak {rows[-1]['peak']:.3f}; floor {floor:.2e} "
              f"({floor_db:5.1f} dB); graph {diff:.2e} ({db:5.1f} dB){text}", flush=True)
    if not rows:
        raise SystemExit(f"{args.lines}: no *.latents.f32")
    over = [r["line"] for r in rows if r["max"] > args.max_diff]
    summary = {"graph": os.path.basename(args.graph), "block": args.block, "lines": len(rows),
               "max_diff_allowed": args.max_diff, "planted": args.plant,
               "worst_max": max(r["max"] for r in rows), "worst_db": min(r["db"] for r in rows),
               "median_db": float(np.median([r["db"] for r in rows])),
               "floor_worst_max": max(r["floor_max"] for r in rows),
               "floor_worst_db": min(r["floor_db"] for r in rows), "over": over,
               "also": {k: {"worst_max": max(r["also"][k]["max"] for r in rows),
                            "worst_db": min(r["also"][k]["db"] for r in rows),
                            "median_db": float(np.median([r["also"][k]["db"] for r in rows]))} for k in args.also}}
    print(f"{summary['lines']} lines: graph worst {summary['worst_max']:.2e} ({summary['worst_db']:.1f} dB, median "
          f"{summary['median_db']:.1f} dB); floor worst {summary['floor_worst_max']:.2e} "
          f"({summary['floor_worst_db']:.1f} dB); {len(over)} over {args.max_diff:g}")
    for k, v in summary["also"].items():
        print(f"  {k}: worst {v['worst_max']:.2e} ({v['worst_db']:.1f} dB, median {v['median_db']:.1f} dB)")
    if args.json:
        with open(args.json, "w", encoding="utf-8", newline="\n") as out:
            json.dump({"summary": summary, "rows": rows}, out, indent=1)
            out.write("\n")
    if args.plant:
        return 0 if len(over) == len(rows) else 1
    return 1 if over else 0


if __name__ == "__main__":
    sys.exit(main())
