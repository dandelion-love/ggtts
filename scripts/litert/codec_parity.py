#!/usr/bin/env python3
"""Compare the LiteRT codec decoder with ggtts's ggml decoder on the same codes, a whole chunk per call.

    python3 scripts/litert/codec_parity.py --codec codec-f32.gguf --decode target/release/examples/decode \
        --tflite codec_decode_t64.tflite --tflite codec_decode_t192.tflite ... \
        [CODES.json ...]              # ggtts codes (docs/codes.md) or golden fixtures; none: random codes

How the LiteRT side decodes, and why. Each exported graph takes a fixed number of frames T. The decoder is causal end
to end (crates/ggtts-qwen3-tts/src/stream.rs), so a chunk right-padded to T decodes, in exact arithmetic, to the
chunk's own samples followed by samples to drop. So a chunk is decoded in one call by the smallest graph with
T >= its frames, the way ggtts decodes it: whole. Windows with a short left context (Google's sample uses 25
frames) are not used: the attention looks back 72 frames and the stack's receptive field is about 45 s, so a short
context changes the samples (measured: correlation 0.90 against the whole decode on 200 random frames).

Three checks, each printed as one JSON object per input, exit 1 if any fails:
* `ggml`: the LiteRT decode against ggtts's ggml decode (the decode example) of the same codes: correlation at least
  --min-corr and RMS difference at most --max-rms.
* `pad`: the same chunk through the largest graph instead of the smallest agrees within --max-pad (right-padding is
  exact, so only floating-point reduction order differs).
* `plant`: the chunk decoded as two halves, the second with no left context, must FAIL the `ggml` thresholds, or
  they are too loose to see a seam. Needs at least 8 frames. The seam is caught by the correlation threshold, not
  by the RMS threshold alone.
"""
import argparse
import json
import os
import subprocess
import sys
import tempfile

import numpy as np

UPSAMPLE = 1920  # samples per 12.5 Hz frame at 24 kHz
CODEBOOKS = 16


class Graph:
    """One fixed-T graph: a .tflite file, or one signature of a file (`FILE#SIGNATURE`, as codec_export_shared.py
    writes them)."""

    def __init__(self, spec, threads):
        from ai_edge_litert.interpreter import Interpreter

        path, _, sig = spec.partition("#")
        self.path = spec
        self.it = Interpreter(model_path=path, num_threads=threads)
        if sig:
            self.runner = self.it.get_signature_runner(sig)
            (self.in_name, d), = self.runner.get_input_details().items()
        else:
            self.runner = None
            self.it.allocate_tensors()
            d = self.it.get_input_details()[0]
            self.inp, self.out = d, self.it.get_output_details()[0]
        self.frames = int(d["shape"][-1])

    def decode(self, codes):
        """codes [frames <= T, 16] -> the chunk's samples."""
        n = len(codes)
        buf = np.zeros((1, CODEBOOKS, self.frames), np.int32)
        buf[0, :, :n] = codes.T
        if self.runner is not None:
            out = next(iter(self.runner(**{self.in_name: buf}).values()))
        else:
            self.it.set_tensor(self.inp["index"], buf)
            self.it.invoke()
            out = self.it.get_tensor(self.out["index"])
        return out.reshape(-1)[: n * UPSAMPLE].astype(np.float32)


def smallest(graphs, frames):
    fit = [g for g in graphs if g.frames >= frames]
    if not fit:
        sys.exit(f"{frames} frames is longer than every graph ({', '.join(str(g.frames) for g in graphs)})")
    return min(fit, key=lambda g: g.frames)


def ggml_decode(decode, codec, codes, threads):
    with tempfile.TemporaryDirectory(prefix="ggtts-litert-parity-") as d:
        cj = os.path.join(d, "codes.json")
        with open(cj, "w") as f:
            json.dump({"frames": len(codes), "codebooks": CODEBOOKS, "codes": codes.reshape(-1).tolist()}, f)
        out = os.path.join(d, "out.f32")
        subprocess.run([decode, codec, cj, out, str(threads)], check=True, stdout=subprocess.DEVNULL)
        return np.fromfile(out, dtype="<f4")


def diff(a, b):
    n = min(len(a), len(b))
    if len(a) != len(b):
        return {"lengths": [len(a), len(b)], "corr": None, "rms": None, "max": None}
    d = np.abs(a[:n] - b[:n])
    return {"corr": float(np.corrcoef(a[:n], b[:n])[0, 1]), "rms": float(np.sqrt(np.mean(d * d))),
            "max": float(d.max())}


def read_codes(path):
    with open(path) as f:
        text = f.read()
    try:
        v = json.loads(text)
    except json.JSONDecodeError:
        v = json.loads(text.splitlines()[0])  # a ggtts-codes/1 file: its first line
    if v["codebooks"] != CODEBOOKS:
        sys.exit(f"{path}: {v['codebooks']} codebooks, not {CODEBOOKS}")
    return np.asarray(v["codes"], np.int32).reshape(v["frames"], CODEBOOKS)


def main():
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    p.add_argument("codes", nargs="*")
    p.add_argument("--tflite", action="append", required=True,
                   help="an exported graph, or FILE#SIGNATURE; repeat for each size")
    p.add_argument("--codec", required=True, help="the codec GGUF the ggml decoder reads")
    p.add_argument("--decode", required=True, help="the ggtts-qwen3-tts decode example binary")
    p.add_argument("--frames", type=int, default=120, help="random codes' length when no CODES are given")
    p.add_argument("--seed", type=int, default=1)
    p.add_argument("--threads", type=int, default=4)
    p.add_argument("--min-corr", type=float, default=0.995)
    p.add_argument("--max-rms", type=float, default=0.01)
    p.add_argument("--max-pad", type=float, default=1e-4)
    args = p.parse_args()

    graphs = sorted((Graph(t, args.threads) for t in args.tflite), key=lambda g: g.frames)
    inputs = [(c, read_codes(c)) for c in args.codes] or [
        (f"random seed {args.seed}", np.random.default_rng(args.seed).integers(0, 2048, (args.frames, CODEBOOKS),
                                                                               dtype=np.int32))]
    ok = True

    def passes(r):
        return r["corr"] is not None and r["corr"] >= args.min_corr and r["rms"] <= args.max_rms

    for name, codes in inputs:
        n = len(codes)
        g = smallest(graphs, n)
        ref = ggml_decode(args.decode, args.codec, codes, args.threads)
        got = g.decode(codes)
        rep = {"codes": os.path.basename(name), "frames": n, "graph_frames": g.frames,
               "codec": os.path.basename(args.codec), "ggml": diff(got, ref)}
        rep["ggml"]["pass"] = passes(rep["ggml"])
        big = graphs[-1]
        if big is not g:
            rep["pad"] = diff(big.decode(codes), got)
            rep["pad"]["graph_frames"] = big.frames
            rep["pad"]["pass"] = rep["pad"]["max"] is not None and rep["pad"]["max"] <= args.max_pad
        if n >= 8:
            h = n // 2
            seam = np.concatenate([g.decode(codes[:h]), g.decode(codes[h:])])
            rep["plant"] = diff(seam, ref)
            rep["plant"]["refused"] = not passes(rep["plant"])
        good = rep["ggml"]["pass"] and rep.get("pad", {}).get("pass", True) and rep.get("plant", {}).get("refused", True)
        rep["ok"] = good
        ok &= good
        print(json.dumps(rep))
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
