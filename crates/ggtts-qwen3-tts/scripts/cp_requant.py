#!/usr/bin/env python3
"""Requantize a Qwen3-TTS talker GGUF's code-predictor matrices to another ggml type, for timing (#585).

    python3 crates/ggtts-qwen3-tts/scripts/cp_requant.py IN.gguf OUT.gguf --type q4_0|q4_K|q8_0 --libggml PATH

Every `code_pred.*` matrix that only a product reads (the five layers' attention and FFN weights, the 15 heads and,
on the 1.7B, the projection into the predictor) is dequantized and quantized again with ggml's own
`ggml_quantize_chunk` from the libggml-base given. Embedding tables and norms, and everything outside the code
predictor, are copied byte for byte, as is the metadata. Quantizing from a q8_0 file quantizes twice, so the result
is for timing a weight type, not for listening: for audio, quantize from the float checkpoint.
"""
import argparse
import ctypes
import sys

import numpy as np

import gguf


def main():
    p = argparse.ArgumentParser(description=__doc__.split('\n\n')[0])
    p.add_argument('src')
    p.add_argument('dst')
    p.add_argument('--type', required=True, choices=['q4_0', 'q4_K', 'q5_K', 'q6_K', 'q8_0'])
    p.add_argument('--libggml', required=True, help='a host libggml-base.so (any ggtts build has one)')
    a = p.parse_args()
    qtype = gguf.GGMLQuantizationType[a.type.upper()]
    lib = ctypes.CDLL(a.libggml)
    lib.ggml_quantize_chunk.restype = ctypes.c_size_t
    lib.ggml_quantize_chunk.argtypes = [ctypes.c_int, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_int64, ctypes.c_int64,
                                        ctypes.c_int64, ctypes.c_void_p]
    lib.ggml_row_size.restype = ctypes.c_size_t
    lib.ggml_row_size.argtypes = [ctypes.c_int, ctypes.c_int64]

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
        is_matrix = t.name.startswith('code_pred.') and t.name.endswith('.weight') and len(t.shape) == 2 \
            and 'embd' not in t.name and 'embed' not in t.name and 'norm' not in t.name
        if is_matrix and t.tensor_type != qtype:
            rows_f = gguf.quants.dequantize(t.data, t.tensor_type).astype(np.float32)
            nrows, ncols = rows_f.shape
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
    for _, data, _ in out:
        w.write_tensor_data(data, tensor_endianess=r.endianess)
    w.close()
    print(f'{changed} code-predictor matrices -> {a.type}; {len(out) - changed} tensors copied; wrote {a.dst}',
          file=sys.stderr)


if __name__ == '__main__':
    main()
