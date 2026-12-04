#!/usr/bin/env python3
"""Requantize a Qwen3-TTS talker GGUF's matrices to another ggml type (#585, #602).

    python3 crates/ggtts-qwen3-tts/scripts/cp_requant.py IN.gguf OUT.gguf --type q4_0|q4_K|q8_0 [--libggml PATH]
        [--scope code-predictor|blocks]

What is requantized is chosen by --scope:

* `code-predictor` (the default, and the only behaviour before #602): every `code_pred.*` matrix that only a
  product reads (the five layers' attention and FFN weights, the 15 heads and, on the 1.7B, the projection into the
  predictor). For timing a weight type in the code predictor.
* `blocks`: the transformer blocks' linear weights only, every 2-D `talker.blk.*.weight` and
  `code_pred.blk.*.weight` (attention q, k, v and output, FFN gate, up and down). Heads (`talker.codec_head`,
  `code_pred.lm_head.*`), embedding tables, the projections outside the blocks and every norm stay as they are in
  IN. `--type q4_0 --scope blocks` from the released q8_0 talker is the opt-in 4-bit talker measured in #602: about
  1.45x faster generation on a desktop CPU and 1233 MiB against 1943, and judged not worse than q8_0 in a blind
  listen of short lines.

Everything not selected is copied byte for byte, as is the metadata. With --libggml, quantization uses ggml's own
`ggml_quantize_chunk` from the libggml-base given. Without it, gguf-py's reference quantizer is used, which covers
q4_0 and q8_0 and refuses the K types. Nothing here changes a default: the engine renders whichever file
`--model` names, and the pinned default stays q8_0. Quantizing from a q8_0 file quantizes twice; quantizing from
the float checkpoint is the cleaner source when one is at hand.
"""
import argparse
import ctypes
import inspect
import sys

import numpy as np

import gguf


GGUF_PY_TYPES = ('q4_0', 'q8_0')


def code_predictor_matrix(name, shape):
    return name.startswith('code_pred.') and name.endswith('.weight') and len(shape) == 2 \
        and 'embd' not in name and 'embed' not in name and 'norm' not in name


def block_linear(name, shape):
    return name.startswith(('talker.blk.', 'code_pred.blk.')) and name.endswith('.weight') and len(shape) == 2 \
        and 'norm' not in name


SCOPES = {'code-predictor': code_predictor_matrix, 'blocks': block_linear}


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__.split('\n\n')[0])
    p.add_argument('src')
    p.add_argument('dst')
    p.add_argument('--type', required=True, choices=['q4_0', 'q4_K', 'q5_K', 'q6_K', 'q8_0'])
    p.add_argument('--libggml', help='a host libggml-base.so (any ggtts build has one); without it, gguf-py quantizes '
                   '(q4_0 and q8_0 only)')
    p.add_argument('--scope', choices=list(SCOPES), default='code-predictor',
                   help='which matrices to requantize (default: code-predictor)')
    a = p.parse_args(argv)
    qtype = gguf.GGMLQuantizationType[a.type.upper()]
    lib = None
    if a.libggml:
        lib = ctypes.CDLL(a.libggml)
        lib.ggml_quantize_chunk.restype = ctypes.c_size_t
        lib.ggml_quantize_chunk.argtypes = [ctypes.c_int, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_int64,
                                            ctypes.c_int64, ctypes.c_int64, ctypes.c_void_p]
        lib.ggml_row_size.restype = ctypes.c_size_t
        lib.ggml_row_size.argtypes = [ctypes.c_int, ctypes.c_int64]
    elif a.type not in GGUF_PY_TYPES:
        p.error(f'--type {a.type} needs --libggml: gguf-py quantizes only {", ".join(GGUF_PY_TYPES)}')
    selected = SCOPES[a.scope]

    r = gguf.GGUFReader(a.src)
    arch = r.fields[gguf.Keys.General.ARCHITECTURE].contents()
    w = gguf.GGUFWriter(a.dst, arch=arch, endianess=r.endianess)
    for field in r.fields.values():
        if field.name == gguf.Keys.General.ARCHITECTURE or field.name.startswith('GGUF.'):
            continue
        vt = field.types[0]
        sub = field.types[-1] if vt == gguf.GGUFValueType.ARRAY else None
        w.add_key_value(field.name, field.contents(), vt, sub_type=sub)

    out = []
    changed = 0
    for t in r.tensors:
        if selected(t.name, t.shape) and t.tensor_type != qtype:
            rows_f = gguf.quants.dequantize(t.data, t.tensor_type).astype(np.float32)
            nrows, ncols = rows_f.shape
            if lib is None:
                q = gguf.quants.quantize(rows_f, qtype)
                out.append((t.name, q, qtype))
                changed += 1
                continue
            row_bytes = lib.ggml_row_size(int(qtype), ncols)
            dst = np.zeros(nrows * row_bytes, np.uint8)
            src = np.ascontiguousarray(rows_f)
            n = lib.ggml_quantize_chunk(int(qtype), src.ctypes.data, dst.ctypes.data, 0, nrows, ncols, None)
            assert n == dst.nbytes, (t.name, n, dst.nbytes)
            out.append((t.name, dst.reshape(nrows, row_bytes), qtype))
            changed += 1
        else:
            out.append((t.name, t.data, t.tensor_type))
    for name, data, ty in out:
        w.add_tensor_info(name, data.shape, data.dtype, data.nbytes, ty)
    w.write_header_to_file()
    w.write_kv_data_to_file()
    w.write_ti_data_to_file()
    # gguf-py before 0.18 has no tensor_endianess argument; its writer already uses the endianness it was made with.
    takes_endianess = 'tensor_endianess' in inspect.signature(w.write_tensor_data).parameters
    for _, data, _ in out:
        if takes_endianess:
            w.write_tensor_data(data, tensor_endianess=r.endianess)
        else:
            w.write_tensor_data(data)
    w.close()
    print(f'{changed} matrices ({a.scope}) -> {a.type}; {len(out) - changed} tensors copied; wrote {a.dst}',
          file=sys.stderr)
    return changed


if __name__ == '__main__':
    main()
