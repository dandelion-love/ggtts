#!/usr/bin/env python3
"""Export the Qwen3-TTS 12 Hz codec decoder as ONE LiteRT file with a signature per window size, sharing weights.

    python3 scripts/litert/codec_export_shared.py RECIPE_DIR SNAPSHOT_DIR OUT.tflite [--frames 64 128 192] [--fp16]

RECIPE_DIR is Google's recipe at the pin `codec_export.sh` fetches (litert-samples
models/qwen/qwen3_tts/converted); its `qtok12/` holds the decoder code this imports. SNAPSHOT_DIR holds
speech_tokenizer/. Each signature `t<FRAMES>` takes codes [1, 16, FRAMES] int32 and returns samples
[1, 1, FRAMES * 1920] float32. `--fp16` stores the weights as float16 (litert-torch's full_fp16_recipe); compute
stays float32 on CPU.

The model is loaded as the recipe's export_codec.py loads it, including its fix for transformers 5.x, which loads
the rotary inv_freq buffer as zeros.
"""
import argparse
import os
import sys

import torch


def load_decoder(recipe, snap):
    sys.path.insert(0, recipe)
    from qtok12.configuration_qwen3_tts_tokenizer_v2 import Qwen3TTSTokenizerV2Config
    from qtok12.modeling_qwen3_tts_tokenizer_v2 import Qwen3TTSTokenizerV2Model

    src = os.path.join(snap, "speech_tokenizer")
    config = Qwen3TTSTokenizerV2Config.from_pretrained(src)
    model = Qwen3TTSTokenizerV2Model.from_pretrained(src, config=config, torch_dtype=torch.float32).eval()
    decoder = model.decoder
    decoder.pre_transformer.config.use_cache = False
    rotary = decoder.pre_transformer.rotary_emb
    dim = decoder.pre_transformer.config.head_dim
    theta = decoder.pre_transformer.config.rope_theta
    with torch.no_grad():
        rotary.inv_freq.copy_(1.0 / (theta ** (torch.arange(0, dim, 2, dtype=torch.float32) / dim)))
    rotary.attention_scaling = 1.0
    return decoder


class CodecDecode(torch.nn.Module):
    def __init__(self, dec):
        super().__init__()
        self.dec = dec

    def forward(self, codes):
        return self.dec(codes)


def main():
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    p.add_argument("recipe")
    p.add_argument("snapshot")
    p.add_argument("out")
    p.add_argument("--frames", type=int, nargs="+", default=[64, 128, 192])
    p.add_argument("--fp16", action="store_true")
    args = p.parse_args()

    import litert_torch

    module = CodecDecode(load_decoder(args.recipe, args.snapshot)).eval()
    conv = None
    for t in sorted(args.frames):
        sample = (torch.zeros(1, 16, t, dtype=torch.int32),)
        conv = litert_torch.signature(f"t{t}", module, sample) if conv is None else conv.signature(f"t{t}", module, sample)
    kw = {}
    if args.fp16:
        from litert_torch.generative.quantize import quant_recipes

        kw["quant_config"] = quant_recipes.full_fp16_recipe()
    conv.convert(**kw).export(args.out)
    print(f"exported {args.out}: signatures {', '.join(f't{t}' for t in sorted(args.frames))}"
          f"{', fp16 weights' if args.fp16 else ''}, {os.path.getsize(args.out):,} bytes")


if __name__ == "__main__":
    main()
