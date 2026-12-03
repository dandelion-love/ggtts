#!/usr/bin/env python3
"""Export the Qwen3-TTS 12 Hz codec decoder as ONE LiteRT file with a signature per window size, sharing weights.

    python3 scripts/litert/codec_export_shared.py RECIPE_DIR SNAPSHOT_DIR OUT.tflite [--frames 64 128 192] [--fp16]
        [--no-gpu-fix]

RECIPE_DIR is Google's recipe at the pin `codec_export.sh` fetches (litert-samples
models/qwen/qwen3_tts/converted); its `qtok12/` holds the decoder code this imports. SNAPSHOT_DIR holds
speech_tokenizer/. Each signature `t<FRAMES>` takes codes [1, 16, FRAMES] int32 and returns samples
[1, 1, FRAMES * 1920] float32. `--fp16` stores the weights as float16 (litert-torch's full_fp16_recipe); compute
stays float32 on CPU.

The model is loaded as the recipe's export_codec.py loads it, including its fix for transformers 5.x, which loads
the rotary inv_freq buffer as zeros.

Two rewrites make LiteRT 2.4.1's GPU delegate (Adreno 740) decode it right, found by bisecting the graph (#747).
Both compute the same function, so the CPU's output barely moves (see `apply_gpu_fixes`):
* `apply_convnext_fix`: every ConvNeXt block's pointwise layers run channel-first as 1x1 convolutions, with the
  layer scale `gamma` folded into the second. The original multiplies `[1, T, C]` by `gamma` `[C]`, and the GPU
  computes that broadcast wrong. The output right before it matches the CPU at correlation 1.00000, the output
  right after it at 0.066, at fp32 precision.
* `apply_attention_mask_fix`: the transformer gets explicit masks with a finite masked value. With transformers'
  float-minimum masks it returns NaN on the GPU once the sliding window masks anything (128 frames and up).
`--no-gpu-fix` exports the graph as written, to reproduce the failures.

A file exported with the fixes also carries a signature named `gpufix1` (one int32 in, plus one out) as a marker:
ggtts's `litert-gpu` decoder refuses a file without it, since the GPU decodes the unfixed graph wrong without any
error. The CPU decoder ignores it.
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


def convnext_fixed(self, hidden_states):
    """Qwen3TTSTokenizerV2ConvNeXtBlock.forward with the pointwise layers channel-first: LayerNorm in [B, T, C] as
    before, then back to [B, C, T], pwconv1 and pwconv2 as 1x1 convolutions, gamma folded into pwconv2. No multiply
    by gamma and no transpose before the residual add reach the delegate."""
    x = self.dwconv(hidden_states)
    x = self.norm(x.permute(0, 2, 1)).permute(0, 2, 1)
    x = self.act(self._pw1(x))
    return hidden_states + self._pw2(x)


def apply_convnext_fix(dec):
    """Rewrite every ConvNeXt block of the decoder as `convnext_fixed` (#747). Returns how many it rewrote."""
    from qtok12.modeling_qwen3_tts_tokenizer_v2 import Qwen3TTSTokenizerV2ConvNeXtBlock as ConvNeXt

    n = 0
    for m in dec.modules():
        if isinstance(m, ConvNeXt):
            with torch.no_grad():
                pw1 = torch.nn.Conv1d(m.pwconv1.in_features, m.pwconv1.out_features, 1)
                pw1.weight.copy_(m.pwconv1.weight.unsqueeze(-1))
                pw1.bias.copy_(m.pwconv1.bias)
                pw2 = torch.nn.Conv1d(m.pwconv2.in_features, m.pwconv2.out_features, 1)
                pw2.weight.copy_((m.gamma.view(-1, 1) * m.pwconv2.weight).unsqueeze(-1))
                pw2.bias.copy_(m.gamma * m.pwconv2.bias)
            m._pw1, m._pw2 = pw1, pw2
            m.forward = convnext_fixed.__get__(m)
            n += 1
    return n


MASKED = -1.0e4  # exp(-1e4) is 0 in float32 and float16; float16 holds it, unlike the float minimum


def apply_attention_mask_fix(dec):
    """Give the decoder's transformer explicit additive masks with a finite MASKED value (#747).

    transformers builds them with the float minimum. On LiteRT 2.4.1's GPU delegate (Adreno 740, fp32), the
    transformer then returns NaN everywhere at 128 frames, where the 72-frame sliding window first masks keys behind
    the query; at 64 frames it never does, and the output was right. These masks allow the same keys: key j for
    query i when j <= i, and for sliding layers also i - j < sliding_window."""
    tr = dec.pre_transformer
    window = tr.config.sliding_window
    orig = tr.forward

    def forward(inputs_embeds=None, **kw):
        t = inputs_embeds.shape[1]
        i = torch.arange(t).view(t, 1)
        j = torch.arange(t).view(1, t)
        causal = j <= i
        zero = torch.zeros((), dtype=inputs_embeds.dtype)
        masked = torch.full((), MASKED, dtype=inputs_embeds.dtype)
        full = torch.where(causal, zero, masked).view(1, 1, t, t)
        sliding = torch.where(causal & (i - j < window), zero, masked).view(1, 1, t, t)
        return orig(inputs_embeds=inputs_embeds, attention_mask={"full_attention": full, "sliding_attention": sliding},
                    **kw)

    tr.forward = forward


def apply_gpu_fixes(dec):
    """Both rewrites the GPU delegate needs (#747). Returns how many ConvNeXt blocks were rewritten."""
    apply_attention_mask_fix(dec)
    return apply_convnext_fix(dec)


GPU_FIX_MARKER = "gpufix1"


class Marker(torch.nn.Module):
    """The `gpufix1` signature's body: nothing but a key the engine can find (`litert.rs`)."""

    def forward(self, x):
        return x + 1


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
    p.add_argument("--no-gpu-fix", action="store_true",
                   help="export the decoder as written, which LiteRT's GPU delegate decodes wrong (#747)")
    args = p.parse_args()

    import litert_torch

    dec = load_decoder(args.recipe, args.snapshot)
    fixed = 0 if args.no_gpu_fix else apply_gpu_fixes(dec)
    module = CodecDecode(dec).eval()
    conv = None
    for t in sorted(args.frames):
        sample = (torch.zeros(1, 16, t, dtype=torch.int32),)
        conv = litert_torch.signature(f"t{t}", module, sample) if conv is None else conv.signature(f"t{t}", module, sample)
    if not args.no_gpu_fix:
        conv = conv.signature(GPU_FIX_MARKER, Marker().eval(), (torch.zeros(1, dtype=torch.int32),))
    kw = {}
    if args.fp16:
        from litert_torch.generative.quantize import quant_recipes

        kw["quant_config"] = quant_recipes.full_fp16_recipe()
    conv.convert(**kw).export(args.out)
    marker = "" if args.no_gpu_fix else f", {GPU_FIX_MARKER}"
    print(f"exported {args.out}: signatures {', '.join(f't{t}' for t in sorted(args.frames))}{marker}"
          f"{', fp16 weights' if args.fp16 else ''}, "
          f"{'as written (no GPU fixes)' if args.no_gpu_fix else f'GPU fixes: masks, {fixed} ConvNeXt blocks'}, "
          f"{os.path.getsize(args.out):,} bytes")


if __name__ == "__main__":
    main()
