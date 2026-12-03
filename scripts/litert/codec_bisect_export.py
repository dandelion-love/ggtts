#!/usr/bin/env python3
"""Export the codec decoder cut at each stage, as one LiteRT file with a signature per cut, to find where a delegate
goes wrong (#747).

    python3 scripts/litert/codec_bisect_export.py RECIPE_DIR SNAPSHOT_DIR OUT.tflite [--frames 64] [--fp16]
        [--snake-fix]

Signature `c<NN>` runs the decoder from the codes [1, 16, FRAMES] int32 up to and including stage NN and returns that
stage's output as float32 (STAGES below lists them). Run every signature on two delegates and compare: the first cut
whose outputs disagree holds the op that goes wrong. `--snake-fix` exports with SnakeBeta rewritten (see
`snake_fixed`), to check a fix.
"""
import argparse
import os
import sys

import torch

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from codec_export_shared import apply_attention_mask_fix, apply_convnext_fix, load_decoder  # noqa: E402

STAGES = [
    "quantizer.decode (codebook lookups)",
    "pre_conv",
    "pre_transformer",
    "upsample[0] (transposed conv + ConvNeXt)",
    "upsample[1] (transposed conv + ConvNeXt)",
    "decoder[0] (conv 7)",
    "decoder[1] (SnakeBeta, transposed conv x8, 3 residual units)",
    "decoder[2] (x5)",
    "decoder[3] (x4)",
    "decoder[4] (x3)",
    "decoder[5] (SnakeBeta)",
    "decoder[6] (output conv 7), before the clamp",
]


class Cut(torch.nn.Module):
    def __init__(self, dec, stage):
        super().__init__()
        self.dec = dec
        self.stage = stage

    def forward(self, codes):
        d = self.dec
        h = d.quantizer.decode(codes)
        if self.stage == 0:
            return h
        h = d.pre_conv(h).transpose(1, 2)
        if self.stage == 1:
            return h
        h = d.pre_transformer(inputs_embeds=h).last_hidden_state.permute(0, 2, 1)
        if self.stage == 2:
            return h
        for i, blocks in enumerate(d.upsample):
            for block in blocks:
                h = block(h)
            if self.stage == 3 + i:
                return h
        for i, block in enumerate(d.decoder):
            h = block(h)
            if self.stage == 5 + i:
                return h
        raise ValueError(self.stage)


FINE = [
    "upsample[0][0] transposed conv",
    "upsample[0][1] ConvNeXt: depthwise conv 7",
    "upsample[0][1] ConvNeXt: + LayerNorm",
    "upsample[0][1] ConvNeXt: + pwconv1 and GELU",
    "upsample[0][1] ConvNeXt: + pwconv2, gamma and residual (= c03)",
    "upsample[0][1] ConvNeXt: pwconv2 alone, [B, T, C]",
    "upsample[0][1] ConvNeXt: gamma * pwconv2, [B, T, C]",
    "upsample[0][1] ConvNeXt: gamma * pwconv2 permuted to [B, C, T], before the residual",
]


class FineCut(torch.nn.Module):
    """Inside upsample[0], where the coarse cuts first lose correlation: `f<NN>` signatures, named in FINE."""

    def __init__(self, dec, stage):
        super().__init__()
        self.dec = dec
        self.stage = stage

    def forward(self, codes):
        d = self.dec
        h = d.quantizer.decode(codes)
        h = d.pre_conv(h).transpose(1, 2)
        h = d.pre_transformer(inputs_embeds=h).last_hidden_state.permute(0, 2, 1)
        trans, nx = d.upsample[0][0], d.upsample[0][1]
        h = trans(h)
        if self.stage == 0:
            return h
        x = nx.dwconv(h)
        if self.stage == 1:
            return x
        x = nx.norm(x.permute(0, 2, 1))
        if self.stage == 2:
            return x
        x = nx.act(nx.pwconv1(x))
        if self.stage == 3:
            return x
        y = nx.pwconv2(x)
        if self.stage == 5:
            return y
        y = nx.gamma * y
        if self.stage == 6:
            return y
        y = y.permute(0, 2, 1)
        if self.stage == 7:
            return y
        return h + y


def snake_fixed(self, x):
    """SnakeBeta as x + sin(x * a)^2 * (1 / (b + eps)), with exp(alpha) and 1 / (exp(beta) + eps) folded into
    constants and the square as a product, so no pow and no per-call exp reaches the delegate."""
    a = self._a
    inv_b = self._inv_b
    s = torch.sin(x * a)
    return x + s * s * inv_b


def apply_snake_fix(dec):
    from qtok12.modeling_qwen3_tts_tokenizer_v2 import SnakeBeta

    for m in dec.modules():
        if isinstance(m, SnakeBeta):
            with torch.no_grad():
                m.register_buffer("_a", torch.exp(m.alpha).view(1, -1, 1).clone())
                m.register_buffer("_inv_b", (1.0 / (torch.exp(m.beta) + m.no_div_by_zero)).view(1, -1, 1).clone())
            m.forward = snake_fixed.__get__(m)


def main():
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    p.add_argument("recipe")
    p.add_argument("snapshot")
    p.add_argument("out")
    p.add_argument("--frames", type=int, default=64)
    p.add_argument("--fp16", action="store_true")
    p.add_argument("--snake-fix", action="store_true")
    p.add_argument("--convnext-fix", action="store_true",
                   help="export with the ConvNeXt rewrite (codec_export_shared.apply_convnext_fix)")
    p.add_argument("--mask-fix", action="store_true",
                   help="export with finite attention masks (codec_export_shared.apply_attention_mask_fix)")
    p.add_argument("--stages", type=int, nargs="+", default=None, help="default: every stage")
    p.add_argument("--fine", action="store_true", help="export the f<NN> cuts inside upsample[0] (FINE) instead")
    args = p.parse_args()

    import litert_torch

    dec = load_decoder(args.recipe, args.snapshot)
    if args.snake_fix:
        apply_snake_fix(dec)
    if args.convnext_fix:
        apply_convnext_fix(dec)
    if args.mask_fix:
        apply_attention_mask_fix(dec)
    sample = (torch.zeros(1, 16, args.frames, dtype=torch.int32),)
    conv = None
    names, cls, prefix = (FINE, FineCut, "f") if args.fine else (STAGES, Cut, "c")
    for s in args.stages if args.stages is not None else range(len(names)):
        m = cls(dec, s).eval()
        name = f"{prefix}{s:02d}"
        conv = litert_torch.signature(name, m, sample) if conv is None else conv.signature(name, m, sample)
        with torch.no_grad():
            print(name, names[s], tuple(m(*sample).shape), flush=True)
    kw = {}
    if args.fp16:
        from litert_torch.generative.quantize import quant_recipes

        kw["quant_config"] = quant_recipes.full_fp16_recipe()
    conv.convert(**kw).export(args.out)
    print(f"exported {args.out}: {os.path.getsize(args.out):,} bytes")


if __name__ == "__main__":
    main()
