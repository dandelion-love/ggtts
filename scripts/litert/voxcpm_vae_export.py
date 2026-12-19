#!/usr/bin/env python3
"""Export VoxCPM2's audio decoder (the VAE decoder) to a LiteRT graph of fixed blocks with explicit state.

    voxcpm_vae_export.py AUDIOVAE.pth OUT.tflite [--block-frames 4 16] [--fp16] [--check]

AUDIOVAE.pth is `audiovae.pth` of the published VoxCPM2 model (377 MB); the script refuses any other file (by
sha256) unless --any-weights is given. OUT.tflite gets one signature per block size, `b<frames>`, sharing one set
of weights. Each takes a block of latent frames `z` (1 x 64 x frames) and the decoder's state, and returns the
block's audio (1 x 1 x frames * 1920, at 48 kHz) and the state for the next block. The state is one tensor per
causal convolution with a reach (its last inputs) and one per upsampling convolution (its last input), in the order
the decoder runs them. All zeros starts a chunk, which is what the model's own decoder pads with, so decoding block
by block gives what decoding the whole chunk gives.

--fp16 stores the weights as 16-bit floats. --check decodes random latents block by block and whole, in PyTorch,
and prints the largest difference (it should be rounding only).

Needs a Python with the `voxcpm` package (for the decoder's definition), torch, and litert-torch 0.9.1. Nothing it
writes is committed.
"""
import argparse
import hashlib
import os
import sys

import torch
import torch.nn.functional as F
from torch import nn

AUDIOVAE_SHA256 = "94b5d51e107e0507d4acc976cfdadb64edd6fd06d1f751dadbf2fd1594274bf1"  # openbmb/VoxCPM2 at 7936080b
OUT_RATE = 48000


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as source:
        for block in iter(lambda: source.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def load_vae(path):
    """The published decoder with its weight norms folded in, from the upstream definition."""
    # The decoder's definition alone: importing the package would load the whole model and its audio libraries.
    import importlib.util

    package = importlib.util.find_spec("voxcpm")
    if package is None or not package.submodule_search_locations:
        raise SystemExit("the voxcpm package is not installed for this Python (it holds the decoder's definition)")
    source = os.path.join(list(package.submodule_search_locations)[0], "modules", "audiovae", "audio_vae_v2.py")
    spec = importlib.util.spec_from_file_location("voxcpm_audio_vae_v2", source)
    v2 = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(v2)

    vae = v2.AudioVAE(v2.AudioVAEConfig())
    state = torch.load(path, map_location="cpu", weights_only=True)
    state = state.get("state_dict", state)
    missing, unexpected = vae.load_state_dict(state, strict=False)
    missing = [k for k in missing if k.startswith("decoder.")]
    if missing:
        raise SystemExit(f"{path}: not VoxCPM2's decoder, it lacks {missing[:3]} and {max(len(missing) - 3, 0)} more")
    for module in vae.decoder.modules():
        if hasattr(module, "weight_g"):
            nn.utils.remove_weight_norm(module)
    return vae.eval(), v2


class StatefulDecoder(nn.Module):
    """The decoder over one block, with every convolution's memory passed in and handed back."""

    def __init__(self, vae, v2):
        super().__init__()
        self.decoder = vae.decoder
        self.v2 = v2
        # The output rate picks one row of each conditioning table; the graph carries that row, not the lookup.
        bucket = int(torch.bucketize(torch.tensor([OUT_RATE], dtype=torch.int32), self.decoder.sr_bin_boundaries))
        self.bucket = bucket

    def layers(self):
        """The decoder's steps in order: ('scale', layer), ('conv', m, reach), ('up', m, trim), ('snake', m),
        ('res_open',), ('res_close',), ('tanh',)."""
        v2, out = self.v2, []

        def walk(module):
            if isinstance(module, v2.CausalResidualUnit):
                out.append(("res_open",))
                for child in module.block:
                    walk(child)
                out.append(("res_close",))
            elif isinstance(module, v2.CausalConv1d):
                reach = module._CausalConv1d__padding * 2 - module._CausalConv1d__output_padding
                out.append(("conv", module, reach))
            elif isinstance(module, v2.CausalTransposeConv1d):
                trim = module._CausalTransposeConv1d__padding * 2 - module._CausalTransposeConv1d__output_padding
                if (module.kernel_size[0] - 1) // module.stride[0] != 1:
                    raise SystemExit("an upsampling convolution reaches back more than one input: not this decoder")
                out.append(("up", module, trim))
            elif isinstance(module, v2.Snake1d):
                out.append(("snake", module))
            elif isinstance(module, nn.Tanh):
                out.append(("tanh",))
            elif isinstance(module, (nn.Sequential, v2.CausalDecoderBlock)):
                for child in (module.block if isinstance(module, v2.CausalDecoderBlock) else module):
                    walk(child)
            else:
                raise SystemExit(f"the decoder holds a {type(module).__name__}, which this export does not know")

        for layer, cond in zip(self.decoder.model, self.decoder.sr_cond_model):
            if cond is not None:
                if cond.cond_type not in ("scale_bias", "scale_bias_init") or not isinstance(cond.out_layer, nn.Identity):
                    raise SystemExit("the decoder's rate conditioning is not a scale and a bias: not this decoder")
                out.append(("scale", cond))
            walk(layer)
        return out

    def initial_state(self, batch=1):
        state = []
        for step in self.layers():
            if step[0] == "conv" and step[2] > 0:
                state.append(torch.zeros(batch, step[1].in_channels, step[2]))
            elif step[0] == "up":
                state.append(torch.zeros(batch, step[1].in_channels, 1))
        return state

    def forward(self, z, *state):
        state, new, held = list(state), [], []
        x = z
        for step in self.layers():
            kind = step[0]
            if kind == "scale":
                cond = step[1]
                x = x * cond.scale_embed.weight[self.bucket].view(1, -1, 1) \
                    + cond.bias_embed.weight[self.bucket].view(1, -1, 1)
            elif kind == "conv":
                module, reach = step[1], step[2]
                if reach > 0:
                    full = torch.cat([state.pop(0), x], dim=-1)
                    new.append(full[:, :, -reach:])
                    x = nn.Conv1d.forward(module, full)
                else:
                    x = nn.Conv1d.forward(module, x)
            elif kind == "up":
                module, trim = step[1], step[2]
                full = torch.cat([state.pop(0), x], dim=-1)
                new.append(x[:, :, -1:])
                y = nn.ConvTranspose1d.forward(module, full)
                left = module.stride[0]
                x = y[..., left:-trim] if trim > 0 else y[..., left:]
            elif kind == "snake":
                alpha = step[1].alpha
                x = x + (alpha + 1e-9).reciprocal() * torch.sin(alpha * x).pow(2)
            elif kind == "res_open":
                held.append(x)
            elif kind == "res_close":
                x = held.pop() + x
            else:
                x = torch.tanh(x)
        return (x, *new)


def check(vae, model, frames, blocks=5):
    """The largest sample difference between decoding block by block and decoding the whole chunk at once."""
    torch.manual_seed(0)
    z = torch.randn(1, vae.latent_dim, frames * blocks)
    with torch.inference_mode():
        whole = vae.decode(z)
        state, parts = model.initial_state(), []
        for b in range(blocks):
            audio, *state = model(z[:, :, b * frames:(b + 1) * frames], *state)
            parts.append(audio)
        return float((torch.cat(parts, dim=-1) - whole).abs().max()), float(whole.abs().max())


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("weights")
    parser.add_argument("out")
    parser.add_argument("--block-frames", type=int, nargs="+", default=[4, 16])
    parser.add_argument("--fp16", action="store_true", help="store the weights as 16-bit floats")
    parser.add_argument("--check", action="store_true", help="compare block by block with whole, in PyTorch")
    parser.add_argument("--any-weights", action="store_true", help="do not hold the weights to the published sha256")
    args = parser.parse_args()
    if any(n < 1 for n in args.block_frames) or len(set(args.block_frames)) != len(args.block_frames):
        parser.error("block sizes must be positive and distinct")
    have = sha256(args.weights)
    if have != AUDIOVAE_SHA256 and not args.any_weights:
        raise SystemExit(f"{args.weights} is {have}, not VoxCPM2's published audiovae.pth ({AUDIOVAE_SHA256})")
    torch.set_num_threads(4)
    vae, v2 = load_vae(args.weights)
    model = StatefulDecoder(vae, v2).eval()
    state = model.initial_state()
    print("STATE_COUNT", len(state), "STATE_VALUES", sum(t.numel() for t in state),
          "SAMPLES_PER_FRAME", vae.decode_chunk_size, flush=True)
    if args.check:
        for frames in args.block_frames:
            diff, peak = check(vae, model, frames)
            print(f"CHECK b{frames}: largest difference {diff:.3e} against a peak of {peak:.3f}", flush=True)
    import litert_torch

    converter = None
    for frames in sorted(args.block_frames):
        sample = (torch.zeros(1, vae.latent_dim, frames), *state)
        converter = (litert_torch if converter is None else converter).signature(f"b{frames}", model, sample)
    if args.fp16:
        from litert_torch.generative.quantize import quant_recipes

        edge = converter.convert(quant_config=quant_recipes.full_fp16_recipe())
    else:
        edge = converter.convert()
    edge.export(args.out)
    print("EXPORTED", args.out, os.path.getsize(args.out), sha256(args.out), flush=True)


if __name__ == "__main__":
    sys.exit(main())
