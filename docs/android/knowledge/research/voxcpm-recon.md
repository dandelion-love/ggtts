---
type: Research Finding
title: VoxCPM2 and VoxCPM 1.5 as a ggtts engine
description: What VoxCPM is, component by component, from its code, model cards and report; its Cantonese support, cloning, licence, existing ports and phone measurements, and what they imply for a Snapdragon 8 Gen 2. Read 2026-12-17.
tags: [android, research, engines, voxcpm]
status: draft
generated: { by: claude-code/fable-5.2, at: 2026-12-17T21:30:00-07:00 }
stale_after: 2027-03-17T00:00:00-07:00
sources:
  - { id: repo, resource: "https://github.com/OpenBMB/VoxCPM", title: "OpenBMB/VoxCPM: README, src/voxcpm/model/voxcpm2.py, core.py, modules, conf (read 2026-12-17)" }
  - { id: card2, resource: "https://huggingface.co/openbmb/VoxCPM2", title: "VoxCPM2 model card, config.json and file list" }
  - { id: card15, resource: "https://huggingface.co/openbmb/VoxCPM1.5", title: "VoxCPM1.5 model card, config.json and file list" }
  - { id: report, resource: "https://arxiv.org/abs/2606.06928", title: "VoxCPM2 technical report (v1, 2026-06-05)" }
  - { id: paper1, resource: "https://arxiv.org/abs/2509.24650", title: "VoxCPM (v1) paper" }
  - { id: docs, resource: "https://voxcpm.readthedocs.io/en/latest/", title: "VoxCPM documentation: cookbook and fine-tuning guide" }
  - { id: demo, resource: "https://openbmb.github.io/voxcpm2-demopage", title: "VoxCPM2 demo page" }
  - { id: llamacpp, resource: "https://github.com/ggml-org/llama.cpp/tree/master/tools/mtmd", title: "llama.cpp tools/mtmd: experimental audio generation, VoxCPM2 pipeline (MIT)" }
  - { id: omni, resource: "https://github.com/tc-mb/llama.cpp-omni", title: "llama.cpp-omni: VoxCPM 0.5B, 1.5 and 2 on ggml (MIT)" }
  - { id: voxcpmcpp, resource: "https://github.com/bluryar/VoxCPM.cpp", title: "VoxCPM.cpp, ggml (Apache-2.0)" }
  - { id: gguf-bluryar, resource: "https://huggingface.co/bluryar/VoxCPM-GGUF", title: "VoxCPM GGUF files, Q4_K and Q8_0" }
  - { id: gguf-dennis, resource: "https://huggingface.co/DennisHuang648/VoxCPM2-GGUF", title: "VoxCPM2 GGUF files for llama.cpp-omni" }
  - { id: audiocpp, resource: "https://github.com/0xShug0/audio.cpp", title: "audio.cpp: VoxCPM2 with cloning, streaming and LoRA (Apache-2.0)" }
  - { id: dakeqq, resource: "https://github.com/DakeQQ/Text-to-Speech-TTS-ONNX", title: "ONNX Runtime exports with CPU timings" }
  - { id: coreai, resource: "https://huggingface.co/mlboydaisuke/VoxCPM2-CoreAI", title: "VoxCPM2 on iPhone, int8 LMs" }
  - { id: litert, resource: "https://huggingface.co/soniqo/VoxCPM2-LiteRT-INT8", title: "VoxCPM2 TFLite graphs" }
  - { id: voicebag, resource: "https://github.com/Renakoni/VoiceBag", title: "VoiceBag README: VoxCPM 1.5 on a Xiaomi 14 (AGPL-3.0)" }
---

# VoxCPM2 and VoxCPM 1.5 as a ggtts engine

**Answer.** VoxCPM has no discrete codec. Every 160 ms of speech is one step of a language model followed by a short
flow-matching solve that produces four continuous latent frames, and a causal VAE turns latents into 48 kHz audio
without lookahead. The code and weights are Apache-2.0. VoxCPM2 (2.29B parameters) lists Cantonese as a dialect, but
its own published Cantonese word error rate is 38.6%. VoxCPM 1.5 (0.8B) is the only version measured on a phone and
is officially Chinese and English only. Nobody has published a VoxCPM2 measurement on Android. On a Snapdragon 8 Gen
2 our estimate is that VoxCPM2 at its defaults runs about twice slower than real time on the CPU alone; that estimate
is derived, not measured, and the first two stories of the work measure it.

Everything below is from the sources in the header, read on 2026-12-17, unless marked **derived** (our arithmetic) or
**unconfirmed** (not found in a primary source).

## Versions

| | VoxCPM2 | VoxCPM 1.5 | VoxCPM 0.5B |
|---|---|---|---|
| Parameters (counted from the weight file headers) | 2,290M, bf16 | 802M, bf16 | not counted |
| Languages | 30, plus 9 Chinese dialects | Chinese, English | Chinese, English |
| Output sample rate | 48 kHz | 44.1 kHz | 16 kHz |
| Language-model step | 160 ms (6.25 a second) | 160 ms | 80 ms |
| Speed on an RTX 4090 (RTF) | about 0.30 | about 0.15 | about 0.17 |

No newer version or weights were found.

## How it generates

The four parts, with VoxCPM2's sizes and VoxCPM 1.5's beside them:

| Part | Job | VoxCPM2 | VoxCPM 1.5 |
|---|---|---|---|
| Text-semantic LM | reads text tokens and past audio; a MiniCPM-4 decoder | 1,472M; 28 layers, width 2048, 2 KV heads | 434M; 24 layers, width 1024 |
| Residual acoustic LM | refines the LM state with acoustic detail | 378M; 8 layers, width 2048 | 120M; 8 layers, width 1024 |
| Local encoder | turns the last four latent frames into one LM input | 208M; 12 layers, width 1024 | 120M; 8 layers |
| Local diffusion transformer | the flow-matching head: predicts the next four latent frames | 212M; 12 layers, width 1024 | 124M; 8 layers |
| Audio VAE | latents (64 numbers, 25 a second) to audio, and audio to latents for cloning | 377 MB file; decodes to 48 kHz, encodes from 16 kHz | 346 MB file; 44.1 kHz both ways |

There is no separate text encoder: the tokenizer (73,448 entries, with multi-character Chinese tokens split into
single characters) feeds the text-semantic LM's embedding.

One generation step, as `_inference` in `voxcpm2.py` runs it:

```
prefill   text (and any reference audio, as latent patches) through both LMs; keep both KV caches
each step:
  mu     = the two LMs' current hidden states, projected
  patch  = flow solve(mu, previous patch): 4 latent frames x 64      <- the only place noise is drawn
  emit patch                                                          <- 160 ms of audio, decodable now
  stop?  = argmax of a stop head on the LM state (after a minimum length)
  feed   the patch back through the local encoder, one step of each LM
```

Facts that shape an engine:

* **The flow solve is the expensive part and has two dials.** Ten Euler steps by default, with classifier-free
  guidance at scale 2.0. Guidance runs the head on a batch of two (conditional and unconditional), and the first
  step is skipped, so the default is nine evaluations at batch two per patch. A few-step "mean flow" mode exists in
  the code and is off in the released configuration.
* **The head must sit in the generator.** Each patch is fed back into the LM, so the flow solve cannot be deferred
  to a decoder the way a codec decode can.
* **The decoder is causal and stateful.** `StreamingVAEDecoder` carries its convolution padding between calls: "no
  overlap needed". One patch in, 7,680 samples out, nothing held back. VoxCPM 1.5's upstream streaming instead
  re-decodes the last three patches at every step.
* **Generation is deterministic given the noise.** Nothing is sampled except the flow's starting noise; the stop is
  an argmax. A seed fixes the noise. Whether two backends agree bit for bit is unconfirmed, and with f32 latents it
  should not be expected.
* **Length is capped by the text**: at most six steps per text token plus ten. Upstream's optional retry of a bad
  draw is offline only.

## Cantonese

* VoxCPM2's README lists it under dialects, in these words: "Chinese Dialect: 四川话, 粤语, 吴语, 东北话, 河南话,
  陕西话, 山东话, 天津话, 闽南话". It is not one of the 30 languages, and the report gives no hours of Cantonese
  training data.
* **How it is selected.** The cookbook says to write the text in Cantonese and put "Cantonese" in the control
  instruction (a parenthesised prefix on the text). The demo page's sample is plain Cantonese text with no tag.
* **Published quality** (README, the MiniMax multilingual test set, scored with Whisper large-v3): word error rate
  38.6%, against 30.7% for FishAudio S2, 34.1% for MiniMax and 51.5% for ElevenLabs. Speaker similarity 83.5, the
  best of that row. A Whisper score on Cantonese mixes model errors with scoring errors, so this says "listen before
  believing either way", not "unusable".
* **VoxCPM 1.5** lists Chinese and English only. Its maintainers say dialect output follows the reference clip
  (issues 66 and 82 in the repository): it can at best continue a Cantonese prompt, and nobody has measured that.
  No Cantonese fine-tune of any version was found on Hugging Face.
* **Fine-tuning** is supported for every version with one script: LoRA (on the LMs and the flow head) and full. The
  guide asks for "500+ hours" and a full fine-tune for a new language, and 5 to 50 clips for a speaker.

## Voice cloning

There is no speaker encoder. A reference clip is encoded by the audio VAE's encoder into latent patches, and the
patches are placed in the LM's prompt. So cloning ships the VAE encoder (about 96 MB compiled in one port) on the
device.

| Mode | Needs | VoxCPM2 | VoxCPM 1.5 |
|---|---|---|---|
| Reference only | a clip, no transcript | yes | no |
| Continuation | a clip and its exact transcript | yes | yes, its only mode |
| Both together | the same clip as reference and as prompt; the documented way to the highest similarity | yes | no |
| Voice design | a text description, no clip | yes | no |

* **Cost.** A reference of N seconds adds about 6.25 × N positions to the prompt (64 positions for 10 s), paid in the
  prefill of every chunk. The cookbook asks for at least 5 seconds.
* **Caching.** Upstream's prompt cache holds the encoded latents only, and the prefill runs again on every call.
  Keeping the prompt's KV state across the chunks of a read would be our addition. Two ports save encoded voices to a
  file.
* **Long reads.** Upstream keeps the voice stable across chunks by appending each chunk's generated latents to the
  prompt, which makes every later prefill longer.
* **Similarity** (Seed-TTS-eval, English / Chinese / hard): VoxCPM2 75.3 / 79.5 / 75.3, VoxCPM 1.5 71.4 / 77.0 / 73.1.
* **Unconfirmed:** cloning across languages (for example an English reference reading Cantonese). The report names
  cross-lingual synthesis and gives no result for it.
* **Safety.** The model card forbids impersonation and fraud as a usage note, not a licence term. No watermark is
  implemented.

## Licence and data

Code and weights of all three versions are Apache-2.0. VoxCPM2 was trained on "over 2 million hours"; the corpora
are not named.

## What already runs it

| Port | Runtime | Covers | Licence | Speed it reports |
|---|---|---|---|---|
| llama.cpp `tools/mtmd` | ggml | VoxCPM2 behind an experimental audio-generation interface that carries codes or continuous features | MIT | none |
| llama.cpp-omni | ggml; CPU, Metal, CUDA, Vulkan | 0.5B, 1.5 and 2, streaming, a server | MIT | RTX 4090 F16: 0.26 to 0.38; M4 Pro Metal Q8_0: about 1.76 |
| VoxCPM.cpp | ggml | 1.5, and 2 as "preliminary" | Apache-2.0 | none |
| audio.cpp | ggml | 2, with cloning, design, streaming, LoRA | Apache-2.0 | none |
| ONNX Runtime exports (DakeQQ) | ONNX | 1.5 and 2 | Apache-2.0 | desktop i3-12300, 8-bit: VoxCPM2 3.8, 1.5 1.5, Qwen3-TTS 0.6B 3.1 |
| VoxCPM2-CoreAI | Core ML | 2, int8 LMs | Apache-2.0 | iPhone 17 Pro: 1.19, first audio 0.65 s, about 4.9 GB resident |
| VoxCPM2-LiteRT-INT8 | TFLite | 2, as three graphs | Apache-2.0 | none |
| VoiceBag (Android app) | ggml Q8_0 on CPU, OpenCL VAE, QNN flow head | **1.5 only** | AGPL-3.0 | below |

Model files at 4 bits (Q4_K, with an f16 VAE): VoxCPM2 1.59 GB, VoxCPM 1.5 0.68 GB. At 8 bits: 2.64 GB and 1.03 GB.
ggtts's default Qwen3-TTS 1.7B files are 1.59 GB.

## The only phone numbers: VoxCPM 1.5 on a Snapdragon 8 Gen 3

VoiceBag, on a Xiaomi 14, Q8_0, 4 threads, guidance 2.0, 10 steps, a 4.3 s reference clip, 10 runs:

| Path | RTF short / long | First audio | Flow head per patch |
|---|---|---|---|
| CPU, VAE on the GPU (OpenCL) | 0.861 / 0.865 | 1.30 to 1.46 s | 111 ms |
| the same, flow head on the NPU (QNN, fp16) | 0.504 / 0.462 | 0.93 to 1.11 s | 42 ms |

The budget per patch is 160 ms. In the same app Qwen3-TTS 0.6B reads at 1.105 / 0.781. VoiceBag publishes no
CPU-only figure, no per-part times beyond the flow head, and no memory.

## What this implies for a Snapdragon 8 Gen 2 (derived)

These are estimates to be replaced by the two measurement stories; none is a measurement.

* **The flow head dominates.** At the defaults it reads its weights nine times per patch and computes on about 22
  rows of 11 tokens. VoxCPM2's head has 12 layers to 1.5's 8 at the same width, so about 1.5 times the work: from
  VoiceBag's 111 ms on an 8 Gen 3, about 165 ms, and more on an 8 Gen 2.
* **The text-semantic LM of VoxCPM2 is the size of the Qwen3-TTS 1.7B talker** (28 layers, width 2048), which steps
  in about 45 ms at 8 bits on a Galaxy Z Fold5, and it steps once per 160 ms instead of once per 80 ms. VoxCPM 1.5's
  is the size of the 0.6B talker (about 16 ms).
* **Sum, one row, CPU only, defaults:** VoxCPM2 about 300 ms or more per 160 ms patch (RTF about 2); VoxCPM 1.5 about
  180 ms (RTF about 1.1 to 1.2), consistent with VoiceBag's 0.86 on a faster chip with the VAE on the GPU.
* **The levers**, none measured on this model: fewer flow steps (five halves the head), guidance off or reduced,
  4-bit weights, batching rows, and moving the flow head and the VAE to the GPU or NPU.
  [How ggtts's phone optimizations carry over](../../../engine-middle-layer.md#how-the-android-optimizations-carry-over)
  takes them one by one.
* **Memory.** Weights of 1.6 GB at 4 bits; resident memory on a phone is unmeasured (the iPhone port reports about
  4.9 GB with 8-bit LMs).
* **First audio can be early.** One patch is decodable alone, and the ports report first audio in about a second.
  Whether a read may start that early without later silence depends on the RTF, as it does for Qwen3-TTS.

## Which version

| | VoxCPM2 | VoxCPM 1.5 |
|---|---|---|
| Cantonese | listed, selected by an instruction; published error rate poor | not offered; follows a Cantonese prompt at best |
| Speed on our phones (derived) | about 2 on the CPU; needs every lever | about 1.1 to 1.2 on the CPU; under 1 with one lever |
| Files at 4 bits | 1.59 GB | 0.68 GB |
| Cloning without a transcript | yes | no |
| Same engine code | yes: one pipeline, differing in configuration and in how the VAE streams | yes |

Both run through one code path, so an engine built for one loads the other. VoxCPM 1.5 is the cheaper proof that
the engine reaches real time on a phone; VoxCPM2 is the one that says it speaks Cantonese. Whether either reads Hong
Kong Cantonese acceptably is a listening question no source answers.

## Settled by a desktop render (2026-12-18)

The 24 texts of `crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json` (15 to 240 characters) were rendered on a
desktop CPU with the upstream `voxcpm` 2.0.3 package in bfloat16, one draw per text at seed 20261218, the retry on
a long draw turned off. Weights: `openbmb/VoxCPM2` at revision `7936080b` and `openbmb/VoxCPM1.5` at `cdaae72f`.
The baseline is `jmtl/hk-cantonese-cc0-qwen3-tts` rendered by `ggtts-render`. Each clip was read back by
Qwen3-ASR-1.7B, and the character error rate (CER) is taken after folding both sides to simplified characters.

| Route | Clips | Stopped at the length cap | Silent | Read back as Cantonese | Read back as Mandarin | CER median | Compute seconds per second of audio |
|---|---|---|---|---|---|---|---|
| Baseline (Qwen3-TTS fine-tune) | 24 | 0 | 0 | 24 | 0 | 0.075 | about 0.9 |
| VoxCPM2, plain text | 24 | 0 | 0 | 24 | 0 | 0.062 | 7.4 |
| VoxCPM2, `(粤语)` instruction | 24 | 0 | 0 | 24 | 0 | 0.041 | 6.8 |
| VoxCPM2, continuing a Cantonese clip | 24 | 0 | 0 | 24 | 0 | 0.033 | 7.2 |
| VoxCPM 1.5, continuing the same clip | 24 | 0 | 0 | 24 | 0 | 0.040 | 5.2 (one text, run alone) |
| VoxCPM2, 5 flow steps | 8 | 0 | 0 | 8 | 0 | 0.055 | 4.3 |
| VoxCPM2, guidance 1.0 | 8 | 0 | 0 | 5 | 3 | 0.392 | 9.8 |

What this settles:

* **Cantonese is selected without the instruction.** Plain Hong Kong Cantonese text was read back as Cantonese on
  24 of 24 clips. The instruction lowered the median CER from 0.062 to 0.041; it was not needed to pick the language.
* **Neither version ran to the length cap or produced a silent clip** on these texts, with or without a prompt clip.
* **Guidance cannot be turned off for speed.** At guidance 1.0, 3 of 8 clips were read back as Mandarin and the
  median CER rose to 0.392. Its measured cost (9.8) was no better than the default's, and the cause was not isolated.
* **Halving the flow steps keeps the read-back intact** (median CER 0.055) and takes the cost from about 7 to 4.3.
* **On a desktop CPU the upstream package is about seven times slower than real time**, against about 0.9 for the
  baseline engine. This is PyTorch on a desktop, not a phone figure.

What it does not settle: a read-back scores which characters were said, not how natural, accented or expressive the
voice is. The maintainer's listen decides that. Two caveats on the numbers: the 1.5 arm's full run shared the CPU
with another job, so its speed is quoted from one text run alone; and VoxCPM 1.5's prompt loader failed until
`torchaudio.load` was replaced with a `soundfile` read (its `torchcodec` library would not load).

## Not confirmed

* The hours of Cantonese in training.
* How the Hong Kong Cantonese sounds to a listener: the renders below were counted by machine and a listen is pending.
* Any VoxCPM2 measurement on Android, and any VoxCPM measurement on a Snapdragon 8 Gen 2.
* Whether VoiceBag's GPU and NPU paths run on an 8 Gen 2.
* The VAE's parameter count and its decode cost per second of audio.
* Cross-lingual cloning quality, and Cantonese cloning quality as heard (the continuation renders below are counted, not judged).
* Every figure in the "derived" section.
