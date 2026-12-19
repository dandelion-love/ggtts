---
type: Research Finding
title: How other TTS runtimes carry more than one kind of engine
description: The interface between text and audio in sherpa-onnx, llama.cpp, mlx-audio, Coqui, ESPnet, CosyVoice, VoxCPM, Piper, Android, moshi and pocket-tts, read from source on 2026-12-17, and the six patterns they share.
tags: [research, engines, architecture]
status: draft
generated: { by: claude-code/fable-5.2, at: 2026-12-17T21:30:00-07:00 }
stale_after: 2027-06-17T00:00:00-07:00
sources:
  - { id: sherpa, resource: "https://github.com/k2-fsa/sherpa-onnx", title: "sherpa-onnx: csrc/offline-tts.h, offline-tts-impl.h, offline-tts-model-config.h, offline-tts-pocket-impl.h, c-api/c-api.h" }
  - { id: llamacpp, resource: "https://github.com/ggml-org/llama.cpp/tree/master/tools/mtmd", title: "llama.cpp: tools/mtmd/mtmd.h, mtmd-helper.h, mtmd-helper-gen.cpp" }
  - { id: ttscpp, resource: "https://github.com/mmwillet/TTS.cpp", title: "TTS.cpp: include/common.h" }
  - { id: mlx, resource: "https://github.com/Blaizzy/mlx-audio", title: "mlx-audio: tts/models/base.py, tts/generate.py, models/qwen3_tts, models/voxcpm" }
  - { id: coqui, resource: "https://github.com/idiap/coqui-ai-TTS", title: "Coqui TTS: TTS/utils/synthesizer.py, TTS/tts/models/xtts.py" }
  - { id: espnet, resource: "https://github.com/espnet/espnet", title: "ESPnet2: espnet2/bin/tts_inference.py" }
  - { id: cosyvoice, resource: "https://github.com/FunAudioLLM/CosyVoice", title: "CosyVoice: cosyvoice/cli/model.py, cosyvoice/flow/flow.py, cosyvoice2.yaml" }
  - { id: voxcpm, resource: "https://github.com/OpenBMB/VoxCPM", title: "VoxCPM: model/voxcpm2.py, modules/audiovae/audio_vae_v2.py" }
  - { id: vllm, resource: "https://vllm.ai/blog/2026-06-23-vllm-omni-tts", title: "vLLM-Omni TTS serving notes" }
  - { id: piper, resource: "https://github.com/OHF-Voice/piper1-gpl", title: "Piper: libpiper/include/piper.h" }
  - { id: android, resource: "https://developer.android.com/reference/android/speech/tts/SynthesisCallback", title: "Android SynthesisCallback" }
  - { id: moshi, resource: "https://github.com/kyutai-labs/moshi", title: "moshi: rust/moshi-core/src/streaming.rs, mimi.rs, tts_streaming.rs" }
  - { id: pocket, resource: "https://github.com/kyutai-labs/pocket-tts", title: "pocket-tts: pocket_tts/models/tts_model.py" }
---

# How other TTS runtimes carry more than one kind of engine

**Answer.** Runtimes that host many model families settle on one of two shapes. Most hide everything between text
and audio inside each engine and hand out audio chunks. A few expose a typed two-stage interface with the
intermediate visible. Only the second keeps what ggtts relies on: a place to compare a generator and a decoder
separately, and to run them on different threads. The closest prior art is llama.cpp's experimental
audio-generation interface, which already carries either discrete codes or continuous features and includes a
VoxCPM2 pipeline. For streaming, the stateful step with carried state (moshi, VoxCPM's VAE, pocket-tts) has replaced
re-decoding a growing prefix wherever both were tried.

Read from each project's default branch on 2026-12-17. "Not read" marks what was not checked.

## What each one does

| Runtime | Engine interface | Intermediate | Streaming | Options an engine lacks | Sample rate |
|---|---|---|---|---|---|
| sherpa-onnx | `OfflineTtsImpl::Generate(text, config, callback)`; one sub-config per family | hidden | a callback per sentence (per 15 latent frames for pocket-tts); return 0 to stop | typed common fields plus a string map; unknown keys ignored | each engine reports its own; no resampling |
| llama.cpp `tools/mtmd` | `mtmd_gen_audio_process(ctx, state, in, out)` in two phases, "code" then "wav" | exposed: `codes` (int32) or `feats` (float), chosen by convention | caller-driven: one frame per step, audio returned when a window fills, `flush` for the tail | virtual `supports_cfg`, `supports_flow_steps`, ...; an unsupported value is refused with a message | reported per model |
| TTS.cpp | `generate(sentence, response, config)` | hidden | none | one generic struct | fixed per runner |
| mlx-audio | each model's `generate(**kwargs)` yields results | hidden | `streaming_interval` seconds; Qwen3-TTS has a stateful decoder and, for batches, a re-decode with 25 frames of left context | keyword arguments; unknown ones ignored | carried on each result |
| Coqui TTS | acoustic model plus optional vocoder; XTTS `inference_stream` | mel, inside the synthesizer | XTTS re-decodes every latent so far for each chunk, then crossfades 1,024 samples | per model | mel interpolated to the vocoder's rate |
| ESPnet2 | `Text2Speech.__call__` returns a dictionary | exposed (`feat_gen`, and `wav` if a vocoder is attached) | none | per model | the vocoder's |
| CosyVoice 2 | LM thread, flow decoder, vocoder | tokens, then mel | chunks of 25 tokens growing to 100, 3 tokens of lookahead, the flow re-run on the whole prefix, mel and vocoder caches | per model; speed cannot be streamed | 24 kHz |
| VoxCPM | generator yields latent patches | latents | one 160 ms patch at a time through a stateful causal VAE, no overlap | per call | 48 kHz |
| Piper | `synthesize_start`, then `synthesize_next` until done | hidden | pull, a chunk per sentence | typed struct, versioned by size | carried on each chunk |
| Android system TTS | `SynthesisCallback.start(rate, format, channels)`, `audioAvailable`, `done` | not applicable | push, buffers up to a maximum size; a return value signals stop | not applicable | declared once per request |
| moshi (Rust) | `trait StreamingModule { fn step(&mut self, xs, mask); fn reset_state(&mut self); }` | tensors, possibly empty ("no output yet") | every module steps with carried state; a mask marks the live batch rows | not applicable | fixed |
| pocket-tts | generator and a decoder thread joined by a queue | continuous latents | the decoder drains everything queued in one call; a fresh state is faded in over 5 ms | per call | 24 kHz |

Not read: chatterbox.cpp, CosyVoice's ggml ports, Apple's speech-synthesis audio unit, the transformers audio
streamer.

Details worth keeping:

* **llama.cpp splits a speech model three ways, and the caller drives the loop.** The backbone language model runs
  in the ordinary text-model context. The audio add-on has two steps behind one call: "gen code" turns the backbone's
  hidden state into one frame (for VoxCPM2: the residual LM, the flow solve and the local encoder; for Qwen3-TTS: the
  code predictor) and returns the embedding to feed back, and "gen wav" turns queued frames into audio. This suits a
  runtime whose main product is the backbone. It leaves batching rows and planning a read to each caller, and it
  keeps every engine's particulars as comments on one shared struct.
* **llama.cpp states the continuous case in its interface.** The input to a step carries `n_steps` ("flow matching:
  steps of the ODE solver") and `cfg_scale`; the output carries `feats`, "continuous counterpart of codes". Decoder
  state lives in a separate state object, so one model can serve several streams. Per engine it fixes how many frames
  a decode call takes: 72 for Qwen3-TTS, 8 for pocket-tts, up to 16 for VoxCPM2 with two patches (0.32 s) per stream
  piece. The interface is marked experimental and subject to breaking changes.
* **Re-decoding a prefix is the recurring cost trap.** XTTS decodes all latents so far for every chunk. CosyVoice 2
  re-runs its flow on the whole prefix and grows the chunk "to avoid duplicate inference". vLLM-Omni moved VoxCPM's
  VAE "from re-decoding the full prefix to a sliding window". Stateful decoders avoid it entirely.
* **A fresh decoder state can click.** pocket-tts measures it at about -41 dBFS and fades the first 5 ms, or warms
  the state on 12 earlier frames when continuing.
* **Silently ignored options are common** (sherpa-onnx's string map, mlx-audio's keyword arguments) and are the
  failure ggtts's refusal rule exists to prevent.

## The patterns

| Pattern | Used by | What it costs |
|---|---|---|
| 1. Opaque engine, audio chunks out | sherpa-onnx, Piper, Android, mlx-audio, TTS.cpp, Coqui | no seam to test or schedule the two halves apart; chunk size fixed inside each engine |
| 2. Two typed stages with a tagged intermediate | llama.cpp, ESPnet, CosyVoice | the tag is a convention in comments unless the type system carries it |
| 3. Stateful step: `step`, `reset`, and a flush | moshi, VoxCPM's VAE, llama.cpp's state object, pocket-tts | a fresh state needs warming or a fade; moshi notes it lacks a flush |
| 4. Re-decode with left context, then trim or crossfade | XTTS, CosyVoice 1 and 2, mlx-audio's batch path | work grows with the utterance; speed changes cannot stream |
| 5. Generator and decoder on separate threads, chunk size that grows | CosyVoice, pocket-tts, vLLM-Omni | ordering and cancellation must be designed; CosyVoice's LM thread outlives an abandoned read |
| 6. Declared capabilities and stream format | llama.cpp (`supports_*`, refusal), Android (`start`), Piper | none, where the alternative is a silent ignore |

## What this suggests for ggtts (our reading)

ggtts already has patterns 2, 3, 5 and 6 for discrete codes: generator and decoder halves, a carried-state block
decode, a decoder thread, and capability refusals. The gap is that pattern 2's intermediate is one concrete type. The
prior art points to:

* a **typed** intermediate, a sum of codes and latents, rather than llama.cpp's "pass either, depending on the
  pipeline";
* a decoder that **declares** how it streams (lookahead, left context, carried state, block size) as data, so one
  scheduler serves a causal VAE (no lookahead), a codec with carried state, and a flow decoder that needs lookahead,
  instead of two code paths per engine as in mlx-audio;
* the flow solve's steps and guidance as **options with a refusal**, as llama.cpp has them;
* keeping the engine's own rate on every piece, as ggtts and every runtime above already do.

The design that follows from this is [the engine middle layer](../../../engine-middle-layer.md).
