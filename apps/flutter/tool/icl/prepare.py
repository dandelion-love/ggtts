"""Extract the two Qwen3-TTS Base speaker encoders and shared 12 Hz tokenizer encoder."""
import argparse
from pathlib import Path
import gguf
from safetensors import safe_open


def speaker(path, width, out):
    writer = gguf.GGUFWriter(out, "qwen3-tts")
    writer.add_uint32("qwen3-tts.spk_enc.embedding_length", width)
    writer.add_uint32("qwen3-tts.spk_enc.sample_rate", 24000)
    with safe_open(path, framework="pt", device="cpu") as model:
        if model.get_tensor("speaker_encoder.fc.bias").numel() != width:
            raise ValueError("Unexpected speaker width")
        for key in model.keys():
            if not key.startswith("speaker_encoder."):
                continue
            name = key.replace("speaker_encoder.", "spk_enc.")
            name = name.replace("spk_enc.blocks.0.conv.", "spk_enc.conv0.")
            name = name.replace("res2net_block.blocks.", "res2net.")
            name = name.replace(".blocks.", ".blk.").replace(".se_block.", ".se.")
            if ".asp.conv." not in name:
                name = name.replace(".conv.", ".")
            writer.add_tensor(name, model.get_tensor(key).float().numpy())
    finish(writer)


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
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    speaker(args.small, 1024, args.output / "1024.gguf")
    speaker(args.large, 2048, args.output / "2048.gguf")
    codec(args.tokenizer, args.output / "codec.gguf")
