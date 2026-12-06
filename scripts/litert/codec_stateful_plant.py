#!/usr/bin/env python3
"""Plant an overflowing b<frames> key in a stateful LiteRT model for an on-device refusal check.

    python scripts/litert/codec_stateful_plant.py INPUT.tflite OUTPUT.tflite

The original input and output tensors and any external weight buffers are unchanged.
The forged key wraps to 16 if silently truncated to i32, so accepting it is a defect.
Never use the resulting model for synthesis.
"""
import argparse
from pathlib import Path
import struct

import ai_edge_litert.schema_py_generated as schema

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("input")
parser.add_argument("output")
args = parser.parse_args()
raw = bytearray(Path(args.input).read_bytes())
model = schema.Model.GetRootAsModel(raw, 0)
matches = [model.SignatureDefs(i) for i in range(model.SignatureDefsLength())
           if model.SignatureDefs(i).SignatureKey() == b"b16"]
if len(matches) != 1:
    parser.error("input must have exactly one b16 signature")
table = matches[0]._tab
field = table.Pos + table.Offset(8)
key = b"b4294967312"
raw.extend(b"\0" * (-len(raw) % 4))
address = len(raw)
raw.extend(struct.pack("<I", len(key)) + key + b"\0")
if address - field > 0xffffffff:
    parser.error("input is too large for a flatbuffer offset")
struct.pack_into("<I", raw, field, address - field)
Path(args.output).write_bytes(raw)
print("created planted oversized-signature model")
