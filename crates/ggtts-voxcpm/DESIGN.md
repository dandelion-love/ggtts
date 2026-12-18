# The VoxCPM engine: design notes

VoxCPM is a family of text-to-speech models from OpenBMB that use no audio tokenizer. A language model reads the text
and, one step at a time, a flow head turns its hidden state into a *patch* of continuous latent frames; a VAE decodes
the frames to audio. One engine family covers both released sizes, because they differ in sizes and three details,
not in structure.

| | VoxCPM 1.5 | VoxCPM2 |
|---|---|---|
| Architecture key | `voxcpm` | `voxcpm2` |
| Base language model | 24 layers, hidden 1024 | 28 layers, hidden 2048 |
| Residual language model | 8 layers | 8 layers, no rotary positions |
| Local encoder and flow head | 8 layers each, hidden 1024 | 12 layers each, hidden 1024 |
| Attention head width | hidden / heads (64) | stated in the file (128) |
| Fusion layer between the two language models | none | `proj.fusion_concat` |
| Latent frame | 64 channels | 64 channels |
| One step | 4 frames, 0.16 s of audio | 4 frames, 0.16 s of audio |
| Output sample rate | 44.1 kHz | 48 kHz (reads 16 kHz) |

Every figure in the table is read from the files by `examples/voxcpm_inspect.rs`; none is hard-coded in the engine.

## What is built

**The layout reader (`src/layout.rs`).** It reads a model file's GGUF header, never its tensor data, and:

1. finds the architecture key and refuses a file that has none (another model) or one it does not know (a later
   version);
2. reads every size from the metadata into a `Config`;
3. derives the name and shape of each generator tensor from that `Config` and checks the file's tensor directory
   against it: a missing tensor, a shape that disagrees with the metadata, a storage type ggml does not read, and a
   file that ends before a tensor's data are each refused by name.

It needs no compute backend, so it runs in the default workspace build and in CI on tiny synthetic files
(`tests/layout.rs`). The four released files below pass it, which is the check that the derived shapes are the real
ones.

**The tokenizer (`src/tokenizer.rs`).** The vocabulary and merges are read from the model file. The text is encoded
by byte pairs over the whole string, with a word-start mark for each space and one at the front, and a character
outside the vocabulary as its UTF-8 bytes. VoxCPM's own step follows: a token that is two or more CJK ideographs is
replaced by its characters, so Chinese is read one character a step. The request's tokens are these and then the
audio-start token (101).

It gives the reference implementation's ids on the 37 fixture texts (2,391 ids) for both models
(`tests/tokens.rs`, which needs a model file; `fixtures/tokens/README.md` says how the reference ids were made).
One difference is deliberate: the reference reads the spelling of a control token in the text (`<s>`,
`<|im_end|>`) as that control token; this engine reads it as ordinary characters, so a story's text cannot inject
the tokens that start and end audio.

**The generator (`src/generator.rs`, with the `ggml` feature).** `Model::load` reads the generator's tensors at the
types the file stores them in, onto a ggml backend. `Model::generate` takes the text's tokens and gives latent
patches:

1. **Prefill.** The base language model reads the tokens; the residual language model reads its states. The
   keys and values of every layer are kept, so each later step runs one position.
2. **A patch.** The two models' last states make the flow head's conditioning. The flow head starts from noise and
   takes the Euler steps `src/solver.rs` schedules, each one a guided velocity: the head run with the conditioning
   and without it, combined by the guidance rule. The previous patch is the head's local context (zeros for the
   first).
3. **The stop decision.** The stop head reads the base model's state. Generation ends when it says stop on a patch
   past the minimum (2), when the length cap is reached, or when the render is cancelled.
4. **A step.** The local encoder turns the patch into one embedding; the base model reads it, its state is
   quantised (each channel rounded to a level), and the residual model reads the result. Back to 2.

`on_patch` is called with every patch as it is made, so a decoder can stream; what it leaves in the patch is what
the model continues from.

What a render can set is `Settings`: the flow's step count, the guidance scale, the temperature, the patch cap and
the minimum; the seed is the `Noise` it passes. `tests/generate.rs` checks each on tiny synthetic models of both
versions, in CI's ggml job. Capability keys and the registry row wait for the decoder: a row there offers the
engine on every front end, and until it decodes there is nothing to offer.

`Timings` reports the four components: prefill, the flow head, the local encoder and the language-model step.
`examples/voxcpm_generate.rs` prints them for a text.

**Noise (`src/noise.rs`).** Each patch's flow starts from `channels x frames` standard normal values, multiplied
by the temperature. They come from the seed in this order, which is part of the engine's contract because the
same seed must give the same render on every machine:

* patch `i` has its own generator: xoshiro256++ whose four words are the first four outputs of SplitMix64 started
  at `seed + i * 0xD1B54A32D192ED03` (wrapping). A patch's noise therefore does not depend on how many came
  before, and one patch can be re-rendered alone;
* a uniform in [0, 1) is the top 53 bits of an output times 2^-53;
* two uniforms `a`, `b` give two normals by Box-Muller in 64-bit floats, `r = sqrt(-2 ln(1 - a))`, then
  `r cos(2 pi b)` and `r sin(2 pi b)`, each rounded to 32 bits;
* values fill the patch channel by channel (channel 0's frames first).

`fixtures/noise-seed-20261218-patch-0.txt` pins the first four values; `tools/dump_reference.py --noise-check`
prints them from a second statement of the generator in Python. A test can pass `Injected` noise instead.

This is not the reference implementation's noise: that is PyTorch's generator, whose stream no other runtime
reproduces. So a seed here and the same seed there give different, equally valid renders.

**Parity with the reference (`tests/parity.rs`).** `tools/dump_reference.py` runs the upstream package in 32-bit
floats on the CPU, handing it this engine's noise in place of its own draws, and records the states after the
text and every patch. The test runs the engine on the 32-bit float model file with the same seed and compares.
Six texts a model are in `fixtures/parity/` (lines 1, 2, 3, 7, 13 and 25 of the tokenizer fixture: 13 to 68
tokens, 18 to 63 patches). Each is generated twice:

* **on the reference's history**: after each patch is compared the model continues from the reference's patch,
  so every patch is judged on the same past;
* **on its own**: as a render runs. A difference in one patch feeds the next here, so the latents are printed and
  not held to a tolerance; what is held is that generation stops at the reference's patch. On the longest text
  VoxCPM2's own continuation ends 2.2 away from the reference's (latents are of order 1) and still stops at the
  same patch.

| | VoxCPM 1.5 | VoxCPM2 |
|---|---|---|
| States after the text, worst difference | 5.7e-6 | 7.6e-6 |
| Latents on the reference's history, worst | 2.7e-5 | 4.9e-5 |
| Latents on its own, worst (printed, not held) | 4.1e-3 | 2.2 |
| Stop patch | the reference's, 6 of 6, both ways | the reference's, 6 of 6, both ways |

**The tolerances and how they were chosen.** States after the text: 1e-4, over ten times the worst measured.
Latents on the reference's history: 2e-3. The worst measured is under 1e-4 with the engine's noise, and was 3.7e-4
in an earlier run on the reference's own draws, so the tolerance is five times the worst seen; latent values are of
order 1, and the one real divergence met (below) showed as 4e-2 and more.

**One exemption, measured.** The quantiser between the two language models rounds each channel (256 of them in
VoxCPM 1.5, 512 in VoxCPM2) to the nearest ninth. When a channel lands within a hair of a rounding boundary, two
correct implementations whose arithmetic differs in the last bits round it different ways, and from there they are two different, equally valid
continuations. It was seen once: with the reference's own draws, the third text ran 7.6e-6 of a level from a
boundary before patch 10, and the difference jumped from 2e-5 to 4e-2 at that patch (and both sides still stopped
at the same patch). The engine reports how close each step came (`Output::quantiser_margins`). On the reference's
history, a patch is exempt from the latent tolerance only when the margin of the step before it is under 1e-4 of a
level. The test prints every exemption it takes, and the stop patch is never exempt. With the committed fixtures it
takes none.

**What parity does not cover.** The quantised model files (Q4_K, Q8_0) run through the same code but have no
reference to equal, and how they sound is a listening question for the decoder's story. The reference was run
without a prompt clip; voice cloning has its own story.

**Timings.** On a desktop CPU, half its cores, 32-bit float weights, for one patch (0.16 s of audio):

| | VoxCPM 1.5 | VoxCPM2 |
|---|---|---|
| Flow head (10 steps, guided) | 235 ms | 450 ms |
| Language-model step | 38 ms | 130 ms |
| Local encoder | 11 ms | 16 ms |
| Prefill, 13 to 68 tokens | 55 to 270 ms | 210 to 960 ms |

So the flow head is about four fifths of a render, and before any decoding the 32-bit files run at about 1.8 times
the audio's length (VoxCPM 1.5) and 3.7 times (VoxCPM2).

The Q4_K files run through the same code faster: on the same machine and one short text, a patch costs 107 ms in
the flow head, 8 ms in the language-model step and 4 ms in the local encoder for VoxCPM 1.5 (0.75 times the audio's
length), and 215, 21 and 6 ms for VoxCPM2 (1.6 times). One known cost is left in: each Euler step builds and plans
its graph again. That is for the speed story, which starts from these numbers.

## What is not built yet

The decoder (the VAE), voice cloning, the engine's capability keys and its registry row. The engine is not listed in
the registry until it can render: a row there offers the engine on every front end.

## The model file layout

**Decision: read the community GGUF layout; do not write a converter.** The files published as
[`bluryar/VoxCPM-GGUF`](https://huggingface.co/bluryar/VoxCPM-GGUF) (revision
`7a16c13bad65c5505e38df153d69e02f96eb3960`) are written by the converter of
[VoxCPM.cpp](https://github.com/bluryar/VoxCPM.cpp) (Apache-2.0, commit
`e5b89534e379c79b923c9969b79c3858d140bedb`) from OpenBMB's weights (Apache-2.0). They carry every size as metadata
and every tensor under a stable name, in the quantizations a phone needs (Q4_K, Q8_0), so a second layout would add
a conversion step and a second set of files for no gain. Undo: add a converter that writes the same keys and names;
the reader does not change.

Only the format is taken: the key names, the tensor names and their shapes, read from the files themselves. No code
is copied from VoxCPM.cpp.

**Keys.** `voxcpm_architecture` names the version. Sizes are under `voxcpm_lm_config_*` (the language models),
`voxcpm_encoder_config_*`, `voxcpm_dit_config_*` (the flow head), `voxcpm_audio_vae_config_*`, and the top-level
`voxcpm_feat_dim`, `voxcpm_patch_size`, `voxcpm_residual_lm_num_layers`, `voxcpm_scalar_quantization_*` and
`voxcpm_max_length`. `general.architecture` is `llama` in these files, so it does not identify the model; the
`voxcpm_architecture` key does.

**Tensors.** GGUF stores dimensions fastest-varying first, so a linear weight is `(inputs, outputs)`.

| Part | Names |
|---|---|
| Token embedding | `token_embd.weight` |
| Base language model | `blk.N.{attn_norm,attn_q,attn_k,attn_v,attn_output,ffn_norm,ffn_gate,ffn_up,ffn_down}.weight`, `output_norm.weight` |
| Residual language model | the same under `residual_lm.` |
| Local encoder | the same under `locenc.`, with `locenc.in_proj` and `locenc.special_token` |
| Flow head | the same under `locdit.`, with `in_proj`, `cond_proj`, `out_proj`, `time_mlp` and `delta_time_mlp` |
| Between the parts | `proj.enc_to_lm`, `proj.lm_to_dit`, `proj.res_to_dit`, `proj.fusion_concat` (VoxCPM2), `fsq.in_proj`, `fsq.out_proj` |
| Stop predictor | `stop.stop_proj`, `stop.stop_head.weight` |
| VAE (the decoder half) | everything under `audio_vae.` |

The local encoder and flow head take their number of key-value heads from the language model's configuration; the
files state no separate value, and the shapes of all four released files agree with that reading.

## Checked against the released files

`cargo run -p ggtts-voxcpm --example voxcpm_inspect -- FILE...` on the four files of the revision above
(2026-12-18): each loads, with 467 generator and 223 VAE tensors for VoxCPM 1.5 and 577 and 236 for VoxCPM2, at both
Q4_K and Q8_0.
