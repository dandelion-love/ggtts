"""Extract the two Qwen3-TTS Base speaker encoders and shared 12 Hz tokenizer encoder."""
import argparse
from pathlib import Path
import gguf


def speaker(path, width, out, prefix=False):
    writer = gguf.GGUFWriter(out, "qwen3-tts")
    writer.add_uint32("qwen3-tts.spk_enc.embedding_length", width)
    writer.add_uint32("qwen3-tts.spk_enc.sample_rate", 24000)
    tensors = prefix_tensors(path) if prefix else full_tensors(path)
    for key, tensor in tensors:
        if key == "speaker_encoder.fc.bias" and tensor.size != width:
            raise ValueError("Unexpected speaker width")
        name = key.replace("speaker_encoder.", "spk_enc.")
        name = name.replace("spk_enc.blocks.0.conv.", "spk_enc.conv0.")
        name = name.replace("res2net_block.blocks.", "res2net.")
        name = name.replace(".blocks.", ".blk.").replace(".se_block.", ".se.")
        if ".asp.conv." not in name:
            name = name.replace(".conv.", ".")
        writer.add_tensor(name, tensor)
    finish(writer)


def full_tensors(path):
    from safetensors import safe_open

    with safe_open(path, framework="pt", device="cpu") as model:
        for key in model.keys():
            if key.startswith("speaker_encoder."):
                yield key, model.get_tensor(key).float().numpy()


def prefix_tensors(path):
    """The two hash-pinned prefixes contain every speaker tensor in BF16."""
    import json
    import numpy as np

    data = path.read_bytes()
    start = 8 + int.from_bytes(data[:8], "little")
    header = json.loads(data[8:start])
    keys = sorted(k for k in header if k.startswith("speaker_encoder."))
    if len(keys) != 76 or "speaker_encoder.fc.bias" not in keys:
        raise ValueError("Incomplete speaker encoder")
    for key in keys:
        entry = header[key]
        lo, hi = entry["data_offsets"]
        if entry["dtype"] != "BF16" or not 0 <= lo < hi <= len(data) - start:
            raise ValueError(f"Invalid speaker tensor {key}")
        # BF16 stores the high 16 bits of each IEEE float32.
        words = np.frombuffer(data[start + lo:start + hi], dtype="<u2")
        yield key, (words.astype("<u4") << 16).view("<f4").reshape(entry["shape"])


def finish(writer):
    writer.write_header_to_file()
    writer.write_kv_data_to_file()
    writer.write_tensors_to_file()
    writer.close()


def codec(path, out):
    reader = gguf.GGUFReader(path)
    writer = gguf.GGUFWriter(out, "qwen3-tts-tokenizer")
    for key, field in reader.fields.items():
        if key.startswith("qwen3-tts-tokenizer.encoder."):
            writer.add_key_value(key, field.contents(), field.types[0])
    for t in reader.tensors:
        if t.name.startswith("tok_enc."):
            writer.add_tensor(t.name, t.data, raw_dtype=t.tensor_type)
    finish(writer)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ["small", "large", "tokenizer", "output"]:
        parser.add_argument(name, type=Path)
    parser.add_argument("--prefix", action="store_true", help="read verified release speaker prefixes")
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    speaker(args.small, 1024, args.output / "1024.gguf", args.prefix)
    speaker(args.large, 2048, args.output / "2048.gguf", args.prefix)
    codec(args.tokenizer, args.output / "codec.gguf")
