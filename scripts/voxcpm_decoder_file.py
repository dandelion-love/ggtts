#!/usr/bin/env python3
"""Write a VoxCPM model file's audio decoder to a file of its own.

    voxcpm_decoder_file.py MODEL.gguf DECODER.gguf [--check]

A VoxCPM GGUF quantized as a whole has its decoder's weights quantized with the rest. The engine can read the decoder
from a second file (the `vae` role, `load.codec`), and this writes that file from a model file whose decoder is not
quantized: every key of MODEL.gguf, and its `audio_vae.decoder.*` tensors as they are stored, bit for bit. Nothing
else is copied, so the result is about 95 MB from a 16-bit VoxCPM2 file and 190 MB from a 32-bit one.

It refuses a model file whose decoder holds a quantized tensor (anything but plain floats and whole numbers): a
quantized decoder is what the second file is there to replace.

--check reads DECODER.gguf back and compares every tensor's bytes, type and shape, and every key, with MODEL.gguf's.

Needs the `gguf` package (pip install gguf).
"""
from __future__ import annotations

import argparse
import sys
from pathlib import Path

PREFIX = "audio_vae.decoder."
# Keys the writer makes itself.
WRITTEN = ("GGUF.version", "GGUF.tensor_count", "GGUF.kv_count", "general.architecture", "general.alignment")


def fields_of(reader):
    return {name: f for name, f in reader.fields.items() if not name.startswith("GGUF.")}


def write(src: Path, dst: Path) -> dict:
    from gguf import GGMLQuantizationType, GGUFReader, GGUFValueType, GGUFWriter

    reader = GGUFReader(str(src))
    tensors = [t for t in reader.tensors if t.name.startswith(PREFIX)]
    if not tensors:
        raise SystemExit(f"{src}: no {PREFIX}* tensor; is it a VoxCPM model file?")
    # Whole numbers (the sample-rate bins of VoxCPM2's decoder) are stored as they are in every file.
    Q = GGMLQuantizationType
    plain = (Q.F32, Q.F16, Q.F64, Q.I8, Q.I16, Q.I32, Q.I64)
    quantized = [t for t in tensors if t.tensor_type not in plain]
    if quantized:
        t = quantized[0]
        raise SystemExit(f"{src}: the decoder is quantized ({len(quantized)} of {len(tensors)} tensors; "
                         f"{t.name} is {t.tensor_type.name}). Give a model file whose decoder is 32- or 16-bit.")
    arch = reader.fields["general.architecture"].contents()
    writer = GGUFWriter(str(dst), arch=arch)
    for name, field in fields_of(reader).items():
        if name in WRITTEN:
            continue
        kind = field.types[0]
        sub = field.types[-1] if kind == GGUFValueType.ARRAY else None
        writer.add_key_value(name, field.contents(), kind, sub_type=sub)
    for t in tensors:
        writer.add_tensor(t.name, t.data, raw_dtype=t.tensor_type)
    writer.write_header_to_file()
    writer.write_kv_data_to_file()
    writer.write_tensors_to_file()
    writer.close()
    return {"tensors": len(tensors), "values": int(sum(int(t.n_elements) for t in tensors)),
            "bytes": dst.stat().st_size, "types": sorted({t.tensor_type.name for t in tensors})}


def check(src: Path, dst: Path) -> list[str]:
    """What differs between the decoder file and the model file it was written from. Empty when nothing does."""
    from gguf import GGUFReader

    a, b = GGUFReader(str(src)), GGUFReader(str(dst))
    wrong = []
    want = {t.name: t for t in a.tensors if t.name.startswith(PREFIX)}
    got = {t.name: t for t in b.tensors}
    if set(want) != set(got):
        wrong.append(f"tensor names differ: {len(set(want) ^ set(got))} on one side only")
    for name in sorted(set(want) & set(got)):
        x, y = want[name], got[name]
        if x.tensor_type != y.tensor_type or list(x.shape) != list(y.shape):
            wrong.append(f"{name}: {x.tensor_type.name} {list(x.shape)} became {y.tensor_type.name} {list(y.shape)}")
        elif x.data.tobytes() != y.data.tobytes():
            wrong.append(f"{name}: the values differ")
    fa, fb = fields_of(a), fields_of(b)
    for name in sorted(set(fa) | set(fb)):
        if name == "general.alignment":
            continue
        if name not in fa or name not in fb:
            wrong.append(f"key {name}: on one side only")
        elif fa[name].contents() != fb[name].contents():
            wrong.append(f"key {name}: the value differs")
    return wrong


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("model", type=Path)
    ap.add_argument("decoder", type=Path)
    ap.add_argument("--check", action="store_true", help="read the decoder file back and compare it with the model")
    a = ap.parse_args()
    done = write(a.model, a.decoder)
    print(f"{a.decoder}: {done['tensors']} tensors, {done['values']} values, {done['bytes']} bytes, "
          f"{'/'.join(done['types'])}")
    if a.check:
        wrong = check(a.model, a.decoder)
        for line in wrong[:20]:
            print(f"  DIFFERS {line}", file=sys.stderr)
        if wrong:
            return 1
        print("  read back: every decoder tensor and every key equals the model file's")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
