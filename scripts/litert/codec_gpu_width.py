"""Where the LiteRT codec decoder's tensors pass the GPU texture width (16,384), for #582.

    python scripts/litert/codec_gpu_width.py codec_decode_shared_fp16.tflite

Lists the ops of the file's first signature (t64) that read or write a tensor wider than 16,384 in any dimension, by
op kind, and the decoder's lengths along its upsampling ladder. A GPU delegate can only take ops below the limit, so
this is where a GPU split has to cut. Needs ai-edge-litert (scripts/litert/codec_export.sh sets it up).
"""
import sys
from ai_edge_litert.interpreter import Interpreter

LIMIT = 16384
path = sys.argv[1]
it = Interpreter(model_path=path)
sigs = it.get_signature_list()
print("signatures:", {k: v for k, v in sigs.items()})
tensors = {t["index"]: t for t in it.get_tensor_details()}
ops = it._get_ops_details()
print(f"{len(ops)} ops, {len(tensors)} tensors")
# Ops by subgraph are not separated in this API; report every op touching a tensor wider than the limit, in op order,
# with the widest dimension it sees, and the op kinds involved.
over = []
for op in ops:
    dims = []
    for idx in list(op["inputs"]) + list(op["outputs"]):
        if idx < 0 or idx not in tensors:
            continue
        shape = list(tensors[idx]["shape"])
        if shape:
            dims.append(max(shape))
    if dims and max(dims) > LIMIT:
        over.append((op["index"], op["op_name"], max(dims)))
kinds = {}
for _, name, w in over:
    kinds.setdefault(name, []).append(w)
print(f"ops touching a tensor wider than {LIMIT}: {len(over)} of {len(ops)}")
for name, ws in sorted(kinds.items(), key=lambda x: -len(x[1])):
    print(f"  {name:<28} {len(ws):>4} ops, widths {min(ws)} to {max(ws)}")
conv = [(i, n, w) for i, n, w in over if "CONV" in n]
print("first and last conv over the limit:", conv[:1], conv[-1:])
# Widest tensor per distinct width, as the stages' lengths: the decoder's upsampling ladder.
widths = sorted({max(list(t["shape"])) for t in tensors.values() if len(t["shape"]) >= 2})
print("distinct widest dims (>= 1024):", [w for w in widths if w >= 1024])
