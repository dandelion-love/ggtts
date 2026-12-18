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

## What is not built yet

The generator (the language models, local encoder and flow head on ggml, seeded noise, the parity check against the
reference implementation's latents), the decoder (the VAE), voice cloning and the engine's registry row. The engine is not
listed in the registry until it can render: a row there offers the engine on every front end.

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
