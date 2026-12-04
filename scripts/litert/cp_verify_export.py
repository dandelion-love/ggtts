"""Export the Qwen3-TTS code predictor's k-row verify pass to LiteRT, one signature per row count (#585).

    python3 scripts/litert/cp_verify_export.py SNAPSHOT_DIR OUT.tflite [--rows 1 2 4 8] [--quant fp32|fp16|int8] [--check]
        [--layers L] [--heads N]

A speculative frame verifies k codes in one pass: k rows through the code predictor's five layers at once, each row
attending to the cache and to the rows before it. Each signature `v{k}` is that pass for k rows:

    inputs : embed [k, 1024] f32, pos [k] i32, mask [1, 1, k, 17] f32 (additive), k_all, v_all [5, 1, 8, 17, 128] f32
    outputs: hidden [k, 1024] f32 (after the final norm), k_all, v_all

The cache is 17 slots and rows are written to their slots with a one-hot update, as in Google's decode-step graph
(litert-samples `models/qwen/qwen3_tts/converted/export_mtp.py`), so no signature needs a dynamic scatter. With k = 1
the graph is that sample's step without its heads.

The heads are a separate signature `head`, [1, 1024] -> [1, 2048] with head 0's weights, because each verify row takes
a different head and no head's weights are shared across rows. A pass of k rows costs `v{k}` plus k `head`s.
The predictor's body is the same shape in every model size (hidden 1024, five layers); the 1.7B differs only by a
projection on the frame's first row, which a verify pass never runs, so one export measures both sizes.

For profiling, `--layers L` keeps only the first L layers (the cost of a layer, against what does not scale with
layers), and `--heads N` exports heads 0 to N-1 as signatures `h0`.. in place of `head`, so a drafter's dependent head
calls can be timed between verify passes with each head's own weights.

`--check` compares each `v{k}` against k one-row steps in torch from the same cache, and the LiteRT output against
torch, and prints the largest difference.

`--gqa reshape` (#756) lets q's 16 heads read the 8 KV heads by reshaping q to `[1, 8, 2k, 128]`, where the default
repeats K and V to 16 heads with `repeat_interleave`. The two are the same function. Qualcomm's NPU (the HTP, through
LiteRT's dispatch) computes the repeated form wrong: the attention scores saturate at about +-11,600 and the hidden
output does not correlate with the CPU's (0.03), while q and the cache match. The reshaped form matches torch at a
worst row correlation of 0.99994. The CPU gives the same output either way.
"""

import argparse
import os

import numpy as np
import torch
import torch.nn.functional as F
from safetensors import safe_open
from torch import nn

LAYERS, HEADS, KV_HEADS, HEAD_DIM, HIDDEN = 5, 16, 8, 128, 1024
VOCAB, CACHE = 2048, 17
EPS, THETA = 1e-6, 1e6
PREFIX = "talker.code_predictor."


GQA = "repeat"


def rms(x, weight):
    return x * torch.rsqrt(x.pow(2).mean(-1, keepdim=True) + EPS) * weight


def rotate_half(x):
    a, b = x[..., : HEAD_DIM // 2], x[..., HEAD_DIM // 2 :]
    return torch.cat((-b, a), dim=-1)


class Verify(nn.Module):
    """k rows through the code predictor at positions `pos`, against a 17-slot cache."""

    def __init__(self, weights):
        super().__init__()
        for key, tensor in weights.items():
            self.register_buffer(key.replace(".", "_"), tensor, persistent=False)
        inv = 1.0 / (THETA ** (torch.arange(0, HEAD_DIM, 2, dtype=torch.float32) / HEAD_DIM))
        self.register_buffer("inv_freq", inv, persistent=False)
        self.register_buffer("slots", torch.arange(CACHE, dtype=torch.float32), persistent=False)

    def w(self, i, name):
        return getattr(self, f"layers_{i}_{name}".replace(".", "_"))

    def forward(self, embed, pos, mask, k_all, v_all):
        k = embed.shape[0]
        x = embed.reshape(1, k, HIDDEN)
        angles = pos.float().reshape(k, 1) * self.inv_freq.reshape(1, -1)
        angles = torch.cat((angles, angles), dim=-1)
        cos = angles.cos().reshape(1, 1, k, HEAD_DIM)
        sin = angles.sin().reshape(1, 1, k, HEAD_DIM)
        # [k, 17]: row r writes slot pos[r]. Summed over rows it is the mask of slots this pass writes.
        hot = (self.slots.reshape(1, CACHE) == pos.float().reshape(k, 1)).float()
        written = hot.sum(0).reshape(1, 1, CACHE, 1)
        scatter = hot.t().reshape(1, 1, CACHE, k)  # slot <- row
        k_new, v_new = [], []
        for i in range(LAYERS):
            h = rms(x, self.w(i, "input_layernorm.weight"))
            q = F.linear(h, self.w(i, "self_attn.q_proj.weight")).view(1, k, HEADS, HEAD_DIM)
            kk = F.linear(h, self.w(i, "self_attn.k_proj.weight")).view(1, k, KV_HEADS, HEAD_DIM)
            vv = F.linear(h, self.w(i, "self_attn.v_proj.weight")).view(1, k, KV_HEADS, HEAD_DIM)
            q = rms(q, self.w(i, "self_attn.q_norm.weight")).transpose(1, 2)
            kk = rms(kk, self.w(i, "self_attn.k_norm.weight")).transpose(1, 2)
            vv = vv.transpose(1, 2)
            q = q * cos + rotate_half(q) * sin
            kk = kk * cos + rotate_half(kk) * sin
            # [1, 8, 17, 128]: the cache with this pass's rows in their slots.
            kc = k_all[i] * (1.0 - written) + torch.matmul(scatter, kk)
            vc = v_all[i] * (1.0 - written) + torch.matmul(scatter, vv)
            k_new.append(kc)
            v_new.append(vc)
            if GQA == "reshape":
                # q head h reads KV head h // G: [1, 16, k, 128] -> [1, 8, G*k, 128], row g*k + r.
                g = HEADS // KV_HEADS
                qg = q.reshape(1, KV_HEADS, g * k, HEAD_DIM)
                mg = torch.cat([mask] * g, dim=2)
                att = torch.matmul(qg, kc.transpose(2, 3)) * (HEAD_DIM**-0.5) + mg
                out = torch.matmul(att.softmax(dim=-1), vc).reshape(1, HEADS, k, HEAD_DIM)
                out = out.transpose(1, 2).reshape(1, k, HEADS * HEAD_DIM)
            else:
                kr = kc.repeat_interleave(HEADS // KV_HEADS, dim=1)
                vr = vc.repeat_interleave(HEADS // KV_HEADS, dim=1)
                att = torch.matmul(q, kr.transpose(2, 3)) * (HEAD_DIM**-0.5) + mask
                out = torch.matmul(att.softmax(dim=-1), vr).transpose(1, 2).reshape(1, k, HEADS * HEAD_DIM)
            x = x + F.linear(out, self.w(i, "self_attn.o_proj.weight"))
            h2 = rms(x, self.w(i, "post_attention_layernorm.weight"))
            gate = F.silu(F.linear(h2, self.w(i, "mlp.gate_proj.weight")))
            x = x + F.linear(gate * F.linear(h2, self.w(i, "mlp.up_proj.weight")), self.w(i, "mlp.down_proj.weight"))
        x = rms(x, self.norm_weight)
        return x.reshape(k, HIDDEN), torch.stack(k_new), torch.stack(v_new)


class Head(nn.Module):
    """One head, [1, 1024] -> [1, 2048]. Every head has this shape, so head 0 stands for all of them."""

    def __init__(self, weight):
        super().__init__()
        self.register_buffer("weight", weight, persistent=False)

    def forward(self, hidden):
        return F.linear(hidden, self.weight)


class HeadsBatch(nn.Module):
    """A pass's heads in one call (#793): `[k, 1024]` hidden rows -> `[k, 2048]` verify logits, row r through its own
    head, and `[k - 1, 2048]` draft logits, the last row through k - 1 further heads. Heads 0..k-1 verify and heads
    1..k-1 draft here; which heads a row takes changes no cost."""

    def __init__(self, verify, draft, form="bmm"):
        super().__init__()
        self.form = form
        self.register_buffer("verify", verify.transpose(1, 2).contiguous(), persistent=False)  # [k, 1024, 2048]
        self.register_buffer("verify_fc", verify.clone(), persistent=False)  # [k, 2048, 1024]
        self.register_buffer("draft", draft.reshape(-1, HIDDEN), persistent=False)  # [(k - 1) * 2048, 1024]
        self.k = verify.shape[0]

    def forward(self, rows):
        if self.form == "bmm":
            v = torch.bmm(rows.unsqueeze(1), self.verify).squeeze(1)
        else:  # one fully connected op per row
            v = torch.cat([F.linear(rows[r : r + 1], self.verify_fc[r]) for r in range(self.k)])
        d = F.linear(rows[-1:], self.draft).reshape(self.k - 1, -1)
        return v, d


def load(snapshot):
    r = safe_open(os.path.join(snapshot, "model.safetensors"), framework="pt")
    weights = {}
    for key in r.keys():
        if key.startswith(PREFIX + "model.layers.") or key == PREFIX + "model.norm.weight":
            weights[key[len(PREFIX + "model.") :]] = r.get_tensor(key).to(torch.float32)
    heads = torch.stack([r.get_tensor(f"{PREFIX}lm_head.{i}.weight").to(torch.float32) for i in range(15)])
    return weights, heads


def sample(k):
    kv = torch.zeros(LAYERS, 1, KV_HEADS, CACHE, HEAD_DIM)
    return (torch.zeros(k, HIDDEN), torch.zeros(k, dtype=torch.int32), torch.zeros(1, 1, k, CACHE), kv, kv.clone())


def inputs_for(k, start, rng):
    """k rows at positions start.. with a cache holding `start` earlier rows and a causal mask."""
    embed = rng.standard_normal((k, HIDDEN)).astype(np.float32) * 0.05
    pos = np.arange(start, start + k, dtype=np.int32)
    mask = np.where(np.arange(CACHE)[None, :] <= pos[:, None], 0.0, -1e9).astype(np.float32).reshape(1, 1, k, CACHE)
    kv = np.zeros((LAYERS, 1, KV_HEADS, CACHE, HEAD_DIM), np.float32)
    kv[:, :, :, :start] = rng.standard_normal((LAYERS, 1, KV_HEADS, start, HEAD_DIM)).astype(np.float32)
    return embed, pos, mask, kv, kv.copy() * 0.5


def check(module, out, rows):
    from ai_edge_litert.compiled_model import CompiledModel

    rng = np.random.default_rng(585)
    tfl = CompiledModel.from_file(out)
    sigs = tfl.get_signature_list()
    worst = 0.0
    for k in rows:
        start = 3
        embed, pos, mask, kc, vc = inputs_for(k, start, rng)
        with torch.no_grad():
            hk, kk, vk = module(*(torch.tensor(a) for a in (embed, pos, mask, kc, vc)))
            # The same rows one at a time from the same cache.
            k1, v1, seq = torch.tensor(kc), torch.tensor(vc), []
            for r in range(k):
                m = np.where(np.arange(CACHE) <= start + r, 0.0, -1e9).astype(np.float32).reshape(1, 1, 1, CACHE)
                h1, k1, v1 = module(torch.tensor(embed[r : r + 1]), torch.tensor(pos[r : r + 1]), torch.tensor(m), k1, v1)
                seq.append(h1)
        d_rows = float((hk - torch.cat(seq)).abs().max())
        name = f"v{k}"
        idx = list(sigs).index(name) if isinstance(sigs, dict) else [s for s in sigs].index(name)
        ins, outs = tfl.create_input_buffers(idx), tfl.create_output_buffers(idx)
        for buf, a in zip(ins, (embed, pos, mask, kc, vc)):
            buf.write(np.ascontiguousarray(a))
        tfl.run_by_index(idx, ins, outs)
        h = outs[0].read(k * HIDDEN, np.float32).reshape(k, HIDDEN)
        d_tfl = float(np.abs(h - hk.numpy()).max())
        rel = d_tfl / float(np.abs(hk.numpy()).max())
        print(f"v{k}: k rows vs k one-row steps (torch) max |d| {d_rows:.2e}; LiteRT vs torch max |d| {d_tfl:.2e} "
              f"({rel:.2e} of the largest value)")
        worst = max(worst, rel)
    return worst


def check_hb(heads, path, ks):
    """Each hb{k} against the heads run one at a time in torch, on Gaussian rows: the worst |difference| over the
    largest |logit|, and the share of rows (verify and draft, 16 draws per k) whose argmax agrees."""
    from ai_edge_litert.interpreter import Interpreter

    tfl = Interpreter(model_path=path)
    rng = np.random.default_rng(793)
    worst, same, total = 0.0, 0, 0
    for k, _ in ((k, n) for k in ks for n in range(16)):
        rows = rng.standard_normal((k, HIDDEN)).astype(np.float32)
        run = tfl.get_signature_runner(f"hb{k}")
        out = run(**{next(iter(run.get_input_details())): rows})
        v, d = sorted(out.values(), key=lambda a: a.shape[0], reverse=True)
        t = torch.from_numpy(rows)
        rv = torch.stack([F.linear(t[r], heads[r]) for r in range(k)]).numpy()
        rd = torch.stack([F.linear(t[-1], heads[1 + j]) for j in range(k - 1)]).numpy()
        for a, b in ((v, rv), (d, rd)):
            assert a.shape == b.shape, (k, a.shape, b.shape)
            worst = max(worst, float(np.abs(a - b).max() / np.abs(b).max()))
            same += int((a.argmax(-1) == b.argmax(-1)).sum())
            total += a.shape[0]
    return worst, same / total


def main():
    global LAYERS, GQA
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    p.add_argument("snapshot")
    p.add_argument("out")
    p.add_argument("--rows", type=int, nargs="+", default=[1, 2, 4, 8])
    p.add_argument("--quant", choices=["fp32", "fp16", "int8"], default="fp32")
    p.add_argument("--check", action="store_true")
    p.add_argument("--layers", type=int, default=LAYERS, help="profiling: keep the first L layers")
    p.add_argument("--heads", type=int, default=1, help="profiling: export heads 0..N-1 as h0.. in place of head")
    p.add_argument("--batched-heads", choices=["bmm", "fc"],
                   help="also export hb{k} for each k > 1: a pass's k verify heads and k - 1 drafter heads in one call "
                   "(#793), as one batched matmul or one fully connected op per row")
    p.add_argument("--heads-only", action="store_true",
                   help="export the heads alone (head, and hb{k} with --batched-heads), for a CPU heads model such as "
                   "--quant int8 beside an fp32 trunk on the NPU (#793)")
    p.add_argument("--gqa", choices=["repeat", "reshape"], default="repeat",
                   help="repeat K and V to 16 heads, or reshape q onto the 8 KV heads (needed on Qualcomm's NPU, #756)")
    args = p.parse_args()
    GQA = args.gqa
    assert 1 <= args.layers <= LAYERS and 1 <= args.heads <= 15
    LAYERS = args.layers
    assert all(1 <= k <= 15 for k in args.rows), "rows are 1 to 15"

    import litert_torch

    weights, heads = load(args.snapshot)
    module = Verify(weights).eval()
    conv = None

    def add(name, mod, args_):
        nonlocal_conv[0] = (litert_torch.signature if nonlocal_conv[0] is None else nonlocal_conv[0].signature)(
            name, mod, args_)

    nonlocal_conv = [None]
    if not args.heads_only:
        for k in sorted(args.rows):
            add(f"v{k}", module, sample(k))
    if args.heads == 1:
        add("head", Head(heads[0].clone()).eval(), (torch.zeros(1, HIDDEN),))
    else:
        for i in range(args.heads):
            add(f"h{i}", Head(heads[i].clone()).eval(), (torch.zeros(1, HIDDEN),))
    if args.batched_heads:
        for k in sorted(r for r in args.rows if r > 1):
            add(f"hb{k}", HeadsBatch(heads[:k].clone(), heads[1:k].clone(), args.batched_heads).eval(),
                (torch.zeros(k, HIDDEN),))
    conv = nonlocal_conv[0]
    kw = {}
    if args.quant != "fp32":
        from litert_torch.generative.quantize import quant_recipes

        kw["quant_config"] = (quant_recipes.full_fp16_recipe() if args.quant == "fp16"
                              else quant_recipes.full_dynamic_recipe())
    conv.convert(**kw).export(args.out)
    trunk = "no trunk" if args.heads_only else ", ".join(f"v{k}" for k in sorted(args.rows))
    print(f"exported {args.out}: {args.layers} layers, signatures {trunk}, "
          f"{'head' if args.heads == 1 else f'h0..h{args.heads - 1}'}; "
          f"{args.quant} weights, {os.path.getsize(args.out):,} bytes")
    if args.check:
        if not args.heads_only:
            worst = check(module, args.out, sorted(args.rows))
            print(f"worst LiteRT difference: {worst:.2e} of the largest value")
        if args.batched_heads:
            worst, agree = check_hb(heads, args.out, sorted(r for r in args.rows if r > 1))
            print(f"hb worst difference: {worst:.2e}; argmax agrees on {agree:.1%} of rows")


if __name__ == "__main__":
    main()
