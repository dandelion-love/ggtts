#!/usr/bin/env python3
"""Export the Qwen3-TTS talker to LiteRT, quantized, with k-row signatures, and check it against torch (#585).

    python3 scripts/litert/talker_export.py RECIPE_DIR SNAPSHOT_DIR OUT_DIR [--quant int8|int4b32|fp16|fp32]
        [--cache 512] [--rows 2 4 8] [--check]

RECIPE_DIR is Google's recipe at the pin `codec_export.sh` fetches (litert-samples
models/qwen/qwen3_tts/converted). Its `extract_talker_ckpt.py` turns the talker into a standard Qwen3ForCausalLM
checkpoint (the talker's multimodal RoPE gets the same position on all three streams, so it is standard RoPE; the
recipe verifies that bit-exact) whose lm_head is the codec head plus an identity, so the logits also carry the last
hidden state. This script runs that extraction into OUT_DIR/talker-llm, then exports it with litert-torch's stock
LLM exporter, as the recipe's `export_talker.py` does, with three differences:

* `--quant`: `int8` is ai-edge-quantizer's `dynamic_wi8_afp32` (channelwise int8 weights, int8 compute); `int4b32`
  is the recipe's own `BOCTAV4` (int4 weights with an OCTAV scale per block of 32, int8 embedding lookup), which it
  ships because channelwise int8 and int4 make Qwen3 decoders degenerate over long generations; `fp16` stores fully
  connected weights as float16 (float casting); `fp32` leaves them. A blockwise int8 recipe is not offered:
  ai-edge-quantizer 0.7.0 accepts one and leaves the weights float (the file comes out at fp32's size).
* `--rows`: a prefill signature `prefill_<k>` per row count. A prefill takes k embeddings at k positions with a mask
  over the cache, so it is the talker's k-row verify pass; `decode` is the one-row step.
* `--cache`: the KV cache length (the recipe's 1024 by default; 512 here, enough for a 45-character chunk).

Every 0.6B checkpoint has this talker shape; the 1.7B talker is wider (hidden 2048) and needs its own export.

`--check` feeds the same 32 rows through torch and through the file's `decode`, step by step with the cache carried.
Each row is what the talker takes after a frame: the sum of that frame's 16 codebook embeddings (the talker's own for
the first code, the code predictor's for the other 15), here for random codes, so the logits are as peaked as in use
(random Gaussian rows give flat logits, which overstate a quantizer's error). It and prints the correlation of the codec logits and of the hidden readout against torch, and the
top-1 agreement over the rows after the first 8 (the warm-up of the cache). The stock exporter's `prefill_<k>` returns the cache and no logits, so each is checked through the
cache it writes: `prefill_<k>` from step 24, then one `decode` row, compared with torch.
"""
import argparse
import os
import runpy
import sys

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from talker_parity import corr, lowest  # noqa: E402  (NaN-aware: a constant output is refused, not passed)

NEG = -1e9


def fp16_recipe():
    from ai_edge_quantizer import recipe_manager, qtyping
    from ai_edge_quantizer.algorithm_manager import AlgorithmName

    rp = recipe_manager.RecipeManager()
    rp.add_weight_only_config(
        regex='.*', operation_name=qtyping.TFLOperationName.FULLY_CONNECTED, num_bits=16,
        algorithm_key=AlgorithmName.FLOAT_CASTING)
    return rp.get_quantization_recipe()


def boctav4_recipe():
    """The recipe's BOCTAV4, as its export_talker.py builds it: blockwise-32 OCTAV int4, int8 embedding lookup."""
    import copy

    import ai_edge_quantizer.recipe as recipe_lib

    int4 = recipe_lib.dynamic_wi4_afp32()[0]
    emb = copy.deepcopy(int4)
    emb['op_config']['weight_tensor_config']['num_bits'] = 8
    emb['operation'] = 'EMBEDDING_LOOKUP'
    block = copy.deepcopy(int4)
    block['algorithm_key'] = recipe_lib.AlgorithmName.OCTAV
    block['op_config']['weight_tensor_config']['granularity'] = 'BLOCKWISE_32'
    return [block, emb]


def export(llm, out, quant, cache, rows):
    import typing

    if not hasattr(typing, 'Self'):  # litert-torch 0.9.1's split cache imports typing.Self, which is Python 3.11+
        import typing_extensions

        typing.Self = typing_extensions.Self
    import ai_edge_quantizer.recipe as recipe_lib
    from litert_torch.generative.export_hf.export import export as hf_export

    recipe = {'int8': 'dynamic_wi8_afp32', 'int4b32': 'TALKER_BOCTAV4', 'fp16': 'TALKER_FP16', 'fp32': None}[quant]
    recipe_lib.TALKER_FP16 = fp16_recipe
    recipe_lib.TALKER_BOCTAV4 = boctav4_recipe
    hf_export(
        model=llm, output_dir=out, quantization_recipe=recipe, externalize_embedder=True,
        single_token_embedder=True, cache_length=cache, prefill_lengths=sorted(rows), bundle_litert_lm=False,
        keep_temporary_files=True, use_jinja_template=False, trust_remote_code=True)


def frame_inputs(snapshot, n, rng):
    """n talker step inputs: each the sum of one frame's 16 codebook embeddings, for random codes."""
    from safetensors import safe_open

    r = safe_open(os.path.join(snapshot, 'model.safetensors'), framework='pt')  # bf16 weights: numpy cannot read them
    first = r.get_tensor('talker.model.codec_embedding.weight').float().numpy()
    x = first[rng.integers(0, 2048, n)]
    for i in range(15):
        table = r.get_tensor(f'talker.code_predictor.model.codec_embedding.{i}.weight').float().numpy()
        x = x + table[rng.integers(0, table.shape[0], n)]
    return x.reshape(1, n, -1).astype(np.float32)


def check(llm, path, cache, rows, snapshot):
    import torch
    from ai_edge_litert.compiled_model import CompiledModel
    from transformers import Qwen3ForCausalLM

    rng = np.random.default_rng(585)
    steps = 32
    x = frame_inputs(snapshot, steps + max(rows) + 1, rng)
    with torch.no_grad():
        ref = Qwen3ForCausalLM.from_pretrained(llm, torch_dtype=torch.float32)(
            inputs_embeds=torch.tensor(x), use_cache=False).logits.numpy()[0]

    model = CompiledModel.from_file(path)

    def run(sig, feeds):
        ind = model.get_input_tensor_details(sig)
        outd = model.get_output_tensor_details(sig)
        ib = {n: model.create_input_buffer_by_name(sig, n) for n in ind}
        ob = {n: model.create_output_buffer_by_name(sig, n) for n in outd}
        for n, a in feeds.items():
            ib[n].write(np.ascontiguousarray(a))
        model.run_by_name(sig, ib, ob)
        return {n: ob[n].read(int(np.prod(d['shape'])), np.float32).reshape(d['shape']) for n, d in outd.items()}

    dec_in = model.get_input_tensor_details('decode')
    print('decode inputs:', {n: tuple(d['shape']) for n, d in dec_in.items() if not n.startswith('kv_cache')})
    kv = {n: np.zeros(d['shape'], np.float32) for n, d in dec_in.items() if n.startswith('kv_cache')}
    outs = []
    for t in range(steps):
        mask = np.full((1, 1, 1, cache), NEG, np.float32)
        mask[..., :t + 1] = 0.0
        r = run('decode', dict(embeddings=x[:, t].reshape(1, 1, 1024), input_pos=np.array([t], np.int32),
                               mask=mask, **kv))
        outs.append(r.pop('logits')[0, 0])
        kv = r
    outs = np.stack(outs)[8:]
    want = ref[8:steps]
    worst = 1.0
    c, h = corr(outs[:, :3072], want[:, :3072]), corr(outs[:, 3072:], want[:, 3072:])
    top1 = float((outs[:, :3072].argmax(-1) == want[:, :3072].argmax(-1)).mean())
    print(f'decode, {steps} steps: codec corr {c:.6f}, hidden corr {h:.6f}, top-1 {top1:.0%}')
    worst = lowest(worst, c, h)
    for k in sorted(rows):
        sig = f'prefill_{k}'
        ind = model.get_input_tensor_details(sig)
        mask = np.full((1, 1, k, cache), NEG, np.float32)
        for r_ in range(k):
            mask[0, 0, r_, :steps + r_ + 1] = 0.0
        feeds = dict(embeddings=x[:, steps:steps + k].reshape(1, k, 1024),
                     input_pos=np.arange(steps, steps + k, dtype=np.int32), mask=mask, **kv)
        feeds = {n: a for n, a in feeds.items() if n in ind}
        missing = [n for n in ind if n not in feeds]
        if missing:
            print(sig, 'inputs not fed:', missing)
            continue
        r = run(sig, feeds)
        if 'logits' not in r:
            # The stock exporter's prefill returns the cache only, so a k-row pass is checked through the cache it
            # writes: decode one more row after it and compare that row with torch.
            mask = np.full((1, 1, 1, cache), NEG, np.float32)
            mask[..., :steps + k + 1] = 0.0
            nxt = run('decode', dict(embeddings=x[:, steps + k].reshape(1, 1, 1024),
                                     input_pos=np.array([steps + k], np.int32), mask=mask, **r))['logits'][0, 0]
            c = corr(nxt[:3072], ref[steps + k, :3072])
            print(f'{sig} from step {steps}, then decode: codec corr {c:.6f}, top-1 '
                  f'{int(nxt[:3072].argmax() == ref[steps + k, :3072].argmax())}')
            worst = lowest(worst, c)
            continue
        lg = r['logits'][0]
        c = corr(lg[:, :3072], ref[steps:steps + k, :3072])
        print(f'{sig} from step {steps}: codec corr {c:.6f}')
        worst = lowest(worst, c)
    return worst


def main():
    p = argparse.ArgumentParser(description=__doc__.split('\n\n')[0])
    p.add_argument('recipe')
    p.add_argument('snapshot')
    p.add_argument('out')
    p.add_argument('--quant', choices=['int8', 'int4b32', 'fp16', 'fp32'], default='int8')
    p.add_argument('--cache', type=int, default=512)
    p.add_argument('--rows', type=int, nargs='+', default=[2, 4, 8])
    p.add_argument('--check', action='store_true')
    a = p.parse_args()
    recipe, snap, out = (os.path.abspath(v) for v in (a.recipe, a.snapshot, a.out))
    os.makedirs(out, exist_ok=True)
    os.chdir(out)
    llm = os.path.join(out, 'talker-llm')
    if not os.path.exists(os.path.join(llm, 'model.safetensors')):
        os.environ['QWEN3_TTS_SNAPSHOT'] = snap
        sys.path.insert(0, recipe)
        runpy.run_path(os.path.join(recipe, 'extract_talker_ckpt.py'), run_name='__main__')  # writes out/talker-llm
        os.replace(os.path.join(out, 'out', 'talker-llm'), llm)
    dest = os.path.join(out, f'talker-{a.quant}')
    # The exporter writes model.tflite (float) and, with a recipe, model_quantized.tflite: the file to ship and check.
    name = 'model.tflite' if a.quant == 'fp32' else 'model_quantized.tflite'
    if not os.path.exists(os.path.join(dest, name)):
        export(llm, dest, a.quant, a.cache, a.rows)
    print('exported', dest, sorted(f for f in os.listdir(dest) if f.endswith('.tflite')))
    if a.check:
        model = name
        worst = check(llm, os.path.join(dest, model), a.cache, a.rows, snap)
        print(f'worst correlation against torch: {worst:.6f}')
        if np.isnan(worst):
            sys.exit('REFUSED: a correlation is undefined (an output was constant, such as all zeros)')


if __name__ == '__main__':
    main()
