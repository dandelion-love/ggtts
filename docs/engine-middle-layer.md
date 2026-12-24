# The engine middle layer: carrying more than discrete tokens

## Current implementation

The [registry](../crates/ggtts-core/src/engines.rs) describes families. A loaded [engine](../crates/ggtts-core/src/engine.rs)
reports what that checkpoint and build can do. The scheduler passes typed units between generation and decoding.

```mermaid
flowchart LR
    CLI[CLI and library] --> Load[load_voxcpm]
    Load --> Tune[Tuning.open_voxcpm]
    App[Flutter via FFI] --> Binding[Binding]
    Binding --> Tune
    Tune --> Vox[VoxCPM]
    Vox --> Engine[Engine contract]
    Other[Qwen and Kitten] --> Engine
    Engine --> Gen[Generate]
    Gen --> Codes[Codes]
    Gen --> Latents[Latents]
    Codes --> Decode[Engine decoder]
    Latents --> Decode
    Decode --> PCM[PCM delivery]
```

The two loading paths shown are specific to VoxCPM. Callers resolve paths and validate input.
Bindings also own handle lifetime and translate the bundled decoder sentinel. The
[loader](../crates/ggtts-load/src/lib.rs) translates solver, device and decoder settings once.

## Where live planning applies

```mermaid
flowchart TD
    Request[Read] --> Mode{Playback sink or stream?}
    Mode -->|No| File[Offline throughput]
    Mode -->|Yes| Eligible{Live plan enabled and batching eligible?}
    Eligible -->|No including frame_all| Plain[No live holds]
    Eligible -->|Yes| Rate{Known stream rate?}
    Rate -->|No| Plain
    Rate -->|Yes| Live[Predict waits and apply allowed holds]
    File --> Run[Generate and decode]
    Plain --> Run
    Live --> Run
    Run --> Out[Deliver PCM]
```

[Chunk planning](../crates/ggtts-core/src/options.rs) clears the live rate and holds on fallback.
VoxCPM currently lacks a calibrated rate. Even with one, sequential `frame_all` needs its own
eligibility decision. Keep the narrator cache inside the engine. Future timing events should
distinguish cache misses, reference encoding and priming from steady generation. Measure time
to first PCM separately from playback start, deliberate pauses and unplanned starvation.

## Change tests

| Change | Expected boundary | Evidence |
| --- | --- | --- |
| Register or retire a family | The shared capability matrix follows the registry. Concrete loading and packaging still need integration. | [Capability matrix](../crates/ggtts-core/tests/capabilities.rs) |
| Toggle instructions on a synthetic family | The same loaded engine accepts, then refuses before generating. Plain reads continue. | [Capability transitions](../crates/ggtts-core/tests/capabilities.rs) |
| Lose calibration or switch to frame streaming | Both hold limits clear. Restoring the inputs reproduces the original profile. | [Playback plans](../crates/ggtts-core/tests/playback_plan.rs) |
| Add a solver setting | Review its public option and tuning mapping. Only one opener should translate it to native settings. | [VoxCPM opener](../crates/ggtts-load/src/lib.rs) |

## Original proposal

The following records the design at the start of [#1149](https://github.com/dandelion-love/ggtts/issues/1149).
It describes the pre-migration implementation in the present tense.

**In one paragraph.** Between text and audio, ggtts passes one concrete type: frames of 16-bit codec tokens. That
fits Qwen3-TTS and, by squeezing, Kitten-TTS 2. It cannot carry an engine whose intermediate is continuous, such as
VoxCPM, where a language model emits latent frames through a short flow-matching solve and a VAE decodes them. The
proposal keeps the generator and decoder halves, the schedulers, the live plan and the bindings as they are, and
changes what flows between the halves from "codes" to a typed **units** value: codes or latents. Around that it
makes five things data that are code today: the engine list, each option's requirement, the decoder's streaming
contract, the step cost a live read is planned from, and a model's files. Qwen3-TTS and Kitten-TTS 2 produce the
same tokens and samples before and after every stage, and each stage is checked against the existing parity tests
and release gate.

Background, read from source:

* [VoxCPM2 and VoxCPM 1.5 as a ggtts engine](android/knowledge/research/voxcpm-recon.md): the model, its Cantonese
  support, cloning, ports and phone numbers.
* [How other TTS runtimes carry more than one kind of engine](android/knowledge/research/tts-runtime-prior-art.md):
  twelve runtimes and the six patterns they share.

## What the middle layer assumes today

The seams, from a survey of `rc` on 2026-12-17. The bindings and the release gate are already neutral: every piece
of audio carries its own sample rate, no binding passes codes, and the live-read bars are in seconds.

| Seam | Where | What it assumes |
|---|---|---|
| The hand-off | `engine.rs`: `Codes { codebooks, frames: Vec<u16> }`, `Generated { codes, stop }` | every engine's intermediate is 16-bit tokens |
| Frame callbacks | `generate_framed` and `generate_batch` (`on_frame: &[u16]`), `FrameStream::push(&[u16])` | a frame is a slice of tokens |
| Decode has no request | `decode(&Codes)` | a decoder needs nothing but the codes. Kitten-TTS 2's decoder draws flow noise, so it keeps the seed in engine state between `generate` and `decode`, which is one reason it cannot split into halves |
| The live cost model | `planning::StreamRate`: `frames_per_char`, `frame_s`, step costs | one model step makes one frame, and a step's cost is fixed for the engine |
| Records and timings | `frames_generated`, `DrawRecord.frames`, `ComponentTimings` (`talker_*`, `code_predictor_*`), the `ggtts-timing/2` schema | counts are codec frames; components are Qwen3-TTS's |
| Trace and hooks | `Event::Step { token, cb, .. }`, `hooks::Step { token, logits, .. }`, the `ggtts-codes/1` file | a step has a token and logits |
| Options | `options::SAMPLER`, 17 options behind one flag `caps.sampler`; `load.max_frames` at 12.5 frames a second | sampling means Qwen3-TTS's sampler; the cap is in codec frames |
| Refusals | `capabilities.rs`, `options.rs`, `variants.rs` name `qwen3-tts` in conditions and messages | which engine can stream, batch or carry state is decided by its name |
| Engine lists | `ggtts-load`, `ggtts-render`, `ggtts-book`, `Capabilities::of`, `variants.rs`, the Kotlin demo, the Flutter settings | seven hand-kept lists |
| Model files | `ggtts-models` releases and device profiles; `ggtts_load_with(engine, model, codec, voice)` | a model is a talker and a codec |
| The fake engine | `ggtts-fake`: 24 kHz, 12.5 frames a second, 16 codebooks | the conformance tests only ever see codes |
| One rate in the app | `voice_reference_store.dart`: 24,000 | a reference clip is 24 kHz |

## What VoxCPM needs from it

From the recon:

* **The intermediate is continuous.** A step emits a patch of 4 latent frames of 64 numbers, 160 ms of audio.
* **A step contains a solve.** By default nine evaluations of the flow head at batch two (classifier-free guidance).
  The number of steps and the guidance scale are user-facing dials that change speed and quality.
* **The solve belongs to the generator**, because each patch is fed back into the language model. The decoder half
  is the VAE alone.
* **The decoder is causal with carried state and no lookahead**, at 48 kHz (44.1 kHz for VoxCPM 1.5).
* **Randomness is one draw of noise per patch**, fixed by the seed. There is no token sampling.
* **Cloning needs an encoder**: the VAE's encoder turns a reference clip into latents for the prompt.

Kitten-TTS 2 already strains the same seams from the other side: it has a flow solve inside its decoder, with a seed
the decode call cannot carry. The design serves both.

## What prior art says

Twelve runtimes fall into six patterns ([the survey](android/knowledge/research/tts-runtime-prior-art.md)). ggtts
already uses four of them for codes: a typed two-stage interface, a stateful decoder step, generator and decoder on
separate threads, and declared capabilities with refusals. The design keeps all four and takes three things:

* from **llama.cpp's audio-generation interface**: an intermediate that is either codes or continuous features, and
  flow steps and guidance as declared options. We make the choice a type instead of a convention;
* from **moshi's streaming modules and VoxCPM's VAE**: the decoder as a stateful step with an explicit end, never a
  re-decode of a growing prefix, which XTTS, CosyVoice and one VoxCPM server each had to engineer around;
* from **pocket-tts**: the decoder drains whatever the generator has queued, and a fresh decoder state is warmed or
  faded.

## The design

### 1. Units: what a generator hands a decoder

```rust
/// What a generator makes and a decoder consumes, frame-major.
pub enum Units {
    /// Codec tokens: `frames[f * codebooks + c]`. Today's `Codes`, unchanged.
    Codes(Codes),
    /// Continuous latent frames: `frames[f * dim + d]`.
    Latents(Latents),
}

pub struct Latents { pub dim: u16, pub frames: Vec<f32> }

/// One frame, or a run of frames, as a generator hands it out while it works.
pub enum UnitsRef<'a> { Codes(&'a [u16]), Latents(&'a [f32]) }

/// What an engine's units are, declared once at load.
pub struct UnitFormat {
    pub kind: UnitKind,          // Codes { codebooks } or Latents { dim }
    pub frames_per_step: u16,    // 1 for Qwen3-TTS and Kitten-TTS 2, 4 for VoxCPM
    pub step_audio_s: f64,       // 0.08 for Qwen3-TTS, 0.16 for VoxCPM
    pub sample_rate: u32,        // 24_000, 44_100 or 48_000
}

pub struct Generated { pub units: Units, pub stop: Stop }
```

* `generate_framed` and `generate_batch` hand `UnitsRef` to `on_frame`; `FrameStream::push` takes one. A VoxCPM
  generator calls `on_frame` once per patch, with four frames.
* **Cost to Qwen3-TTS: one enum tag per frame.** `Units::Codes` holds the same `Vec<u16>`; nothing is copied or
  converted, and inside the Qwen3-TTS crate nothing changes. A frame costs about 80 ms of compute.
* A decoder given the wrong variant refuses, as `QwenDecoder::decode` refuses a codebook count other than 16 today.
* Considered and rejected: a generic engine (`Engine<U>`), which would make the scheduler, the bindings and every
  `dyn Engine` generic or erased again; and an opaque byte buffer, which gives up the checked seam the parity ladder
  and the trace use.

### 2. A decode request, and a streaming contract as data

```rust
pub struct DecodeRequest<'a> {
    pub units: &'a Units,
    /// The draw's seed, for a decoder that draws noise (Kitten-TTS 2's flow and vocoder).
    pub seed: u64,
}

/// How a decoder streams, declared instead of discovered by engine name.
pub struct DecodeContract {
    pub carried_state: bool,        // true: each block decoded once, state held by the caller
    pub block_frames: usize,        // the block a carried decode takes; 0 for any size
    pub lookahead_frames: usize,    // frames it must see past a block before emitting it
    pub left_context_frames: usize, // frames it re-reads when it has no carried state
    pub sendable: bool,             // may run on another thread while the generator runs
}
```

| Decoder | carried state | block | lookahead | left context |
|---|---|---|---|---|
| Qwen3-TTS codec, ggml or LiteRT | yes | 16 frames (the LiteRT file's block) | 0 | 0 |
| Kitten-TTS 2 (flow and vocoder, whole chunk) | no | whole chunk | whole chunk | 0 |
| VoxCPM2 VAE | yes | any; 4 frames is one patch | 0 | 0 |
| VoxCPM 1.5 VAE as upstream streams it | no | 4 frames | 0 | 12 frames (three patches) |

* `carried_block_frames` and `carried_block` keep their shape; the contract replaces the `Option` they return and
  the `family != "qwen3-tts"` checks around them. `CarriedState` stays opaque to the caller.
* With the seed in the request, Kitten-TTS 2 no longer stores it between `generate` and `decode`. That removes one
  of the two things keeping it joined; splitting it is not part of this work.
* A fresh carried state may click (pocket-tts measures it). The VoxCPM story checks the first samples of a chunk and
  warms or fades if needed; the contract does not need a field for it.

### 3. Where the flow solve lives, and what parity means

The flow head is part of the generator: `text -> [language models + local encoder + flow head] -> Latents -> [VAE] ->
audio`. So the seam still divides the work into the part that decides what is said and the part that renders it, and
both halves can run on separate threads as they do for Qwen3-TTS.

Parity for a continuous engine cannot be token-exact. The ladder becomes:

1. **Injected noise.** The engine draws each patch's noise from the seed in a fixed, documented order (the
   counterpart of the Qwen3-TTS draw-order contract), and a test can supply the noise instead. With the same noise
   as the reference implementation, latents are compared within a stated tolerance, patch by patch, and the stop
   step must be identical.
2. **Decoder.** Reference latents in, audio compared within a tolerance, whole and streamed. Streamed against whole
   is exact for a causal decoder with carried state, as contract C8 requires of the codec today.
3. **End to end**, by the existing instruments.

`EngineInfo::parity` gains the value `tolerance` beside `exact` and `distribution`. A latents file
(`ggtts-units/1`: a header with kind, dimension and frame count, then f32 frames) sits beside `ggtts-codes/1` for
`observe.codes`, so a recorded draw can be replayed through a decoder as codes are.

### 4. Steps, not frames: records, timings and the trace

* Counts keep their names and gain their unit. `frames_generated` stays (it is the number of unit frames), and a
  read's provenance records the engine's `UnitFormat`. `generated_frames_per_second` is unchanged for Qwen3-TTS.
* `ComponentTimings` becomes a list of named components, `{ name, ns, calls }`, declared by the engine. Qwen3-TTS
  reports `talker_prefill`, `talker_step`, `code_predictor`, `code_predictor_prefill`; VoxCPM reports `lm_prefill`,
  `lm_step`, `local_encoder`, `flow_head`. The per-live-rows table stays, keyed the same way. This is a new schema,
  `ggtts-timing/3`; version 2 keeps being written for Qwen3-TTS until its consumers have moved.
* The trace's `step` event keeps `token` and the codebook fields as optional, and adds, for a latent step, the
  patch's norm and the stop head's probability. `hooks::Step` likewise. An engine with no logits says so in its
  capabilities, as today.
* The live-read timing stream (`ggtts-read-timing/1`) is already in milliseconds and samples and does not change.

### 5. Options: each one names what it needs

Today 17 options sit behind one flag, and refusals test the engine's name. Instead:

* **Each row of the options table names a capability key it requires**, and each engine declares the keys it has.
  `Capabilities::check_render` and `options::check` refuse from that data with the one refusal message. No condition
  or message names an engine; a message lists the engines that declare the key, read from the registry.
* **The sampler group splits** into what it actually contains:

  | Key | Options | Qwen3-TTS | Kitten-TTS 2 | VoxCPM |
  |---|---|---|---|---|
  | `sampler.tokens` | `load.top_k`, `top_p`, `repetition_penalty` | yes | no | no |
  | `sampler.temperature` | `load.temperature` | yes | no | yes: scales the flow's starting noise |
  | `sampler.subtalker` | the seven `load.subtalker_*` options | yes | no | no |
  | `flow` | **new** `load.flow_steps`, `load.flow_guidance` | no | no | yes |
  | `language` | `load.language`, `render.read_language` | yes | no | no |
  | `length_cap` | `load.max_frames`, and **new** `load.max_audio_s` | yes | no | yes |
  | `codec_runtime` | `load.codec_runtime`, `load.codec_litert` | yes | no | later |

* **`load.flow_steps` and `load.flow_guidance`** enter the table once, with their spellings, and every front end
  carries them through the options document; an engine without `flow` refuses them. Unset, each engine uses its
  model's default (10 and 2.0 for VoxCPM). They change the audio, so their identity class is `distribution`.
* **`load.max_audio_s`** caps a draw in seconds of audio and works on every engine with `length_cap`.
  `load.max_frames` keeps its meaning and its default; setting both is refused.
* The style instruction (`render.instruction`) is already engine-neutral. VoxCPM2 declares it: its control
  instruction is the same idea, a short description placed before the text.
* The conformance test's table gains the new rows for every front end; `conformance/gaps.txt` may only shrink.

### 6. One engine registry

One table in `ggtts-core` (or a small `ggtts-engines` crate the loaders depend on) holds, per engine: its name, its
capabilities before load, its story profile, its variants, its file roles and its releases. `ggtts-load`,
`ggtts-render`, `ggtts-book`, `Capabilities::of` and `variants.rs` read it. The bindings already expose capabilities
by name; the Kotlin demo and the Flutter settings read the engine list through the binding instead of keeping their
own. A conformance case fails when a front end lists an engine the registry does not, or omits one.

Adding an engine is then: one crate, one registry row, its conformance cells.

### 7. Model files and device profiles per engine

* File roles are already free strings in `ggtts-models`. The registry row names the roles an engine needs and which
  are optional: `talker`, `codec`, `codec_litert` for Qwen3-TTS; `model`, `vae` for VoxCPM, and `vae_encoder` only
  for cloning.
* The C ABI's `ggtts_load_with(engine, model, codec, voice)` maps onto roles in order, so VoxCPM loads as `model`
  and `vae` with no ABI change. The options document already carries any further file by key.
* Device profiles (`profiles.rs`) become per engine, so "Android, batched, 4 rows, 4 threads" is stated for each
  engine that has been measured there, and an unmeasured engine has no device profile and gets the plain plan.

### 8. The live plan: a step cost the engine supplies

Live-read planning ranks long silences worst, then real-time factor, then a slow start, and that order does not
change. `Objectives` and the benchmark are in seconds and do not change either. What changes is where the cost model's
numbers come from.

* `StreamRate` is renamed in steps: `edge_steps`, `steps_per_char`, `step_audio_s`. Its cost terms keep their shape:
  a solo step, a batched pass plus a term per live row, and a context term. For Qwen3-TTS the numbers are the same
  numbers.
* **A step's cost depends on options for a flow engine**, so the engine supplies the rate from its load:
  `fn stream_rate(&self) -> StreamRate` computed as `lm_step + flow_evals(flow_steps, guidance) * flow_eval`, each
  term fitted on the device as the Qwen3-TTS terms were. Halving `flow_steps` then shortens the planned holds
  without anyone editing a constant.
* **Decode cost enters the model.** It is left out today because the codec decode runs on the GPU beside
  generation. A VAE decoding 48 kHz on the CPU would compete with the generator, so `StreamRate` gains
  `decode_s_per_audio_s`, zero for Qwen3-TTS's GPU decode.
* **Patch streaming is a `stream_unit`, with the same warning.** A causal decoder lets a read start after one patch,
  about a second on the ports that report it. ggtts measured what an early start costs when generation is slower than
  playback: a frame-streamed read handed off at 1.1 s and then missed 4.4 s. So the default stays the planned read
  with holds, and `render.stream_unit frame` is declared by VoxCPM and chosen by the planner only when the fitted
  rate says the read stays ahead of playback.
* An engine with no fitted rate keeps `StreamRate::UNKNOWN` and the balanced plan, as Kitten-TTS 2 does.

### 9. Scheduling and batching

* **Sequential and overlapped** need only the split halves and a `sendable` decoder. VoxCPM's VAE has its own state,
  so it qualifies.
* **Batched** needs `generate_batch`. For VoxCPM a batch of `r` rows is `r` rows through both language models and
  `2r` through the flow head (guidance doubles it). Row refill, early row delivery and the one-row graph for a single
  request are properties of the scheduler and carry over. Whether a batch pays is a measurement: see the next
  section.
* **Carried batch decode** works unchanged through the contract: each row's latents are decoded in blocks while the
  batch generates.

### 10. Voice references on one surface

The app already saves reference clips with transcripts for Qwen3-TTS. The shared capability is "a saved reference
voice"; what an engine makes of it is the engine's.

* A reference is a clip and an optional transcript. An engine declares `reference` and whether it needs the
  transcript: Qwen3-TTS's in-context mode does, VoxCPM 1.5 does, VoxCPM2 does not (and scores higher with one).
* An engine prepares a reference into its own cached form: Kitten-TTS 2 already writes a prepared-voice file;
  VoxCPM's is the VAE encoder's latents. The cache is keyed by the clip's hash and the model's, so the encoder runs
  once per voice.
* The reference's resampling target comes from the engine (16 kHz for VoxCPM2's encoder), replacing the 24 kHz
  constant in the app's store.
* **Within a read, the reference's prompt is computed once.** The language models' KV state after the reference
  prefix is kept and each chunk continues from it, so a 10 s reference costs its 64 positions once per read, not
  once per chunk. Upstream recomputes it on every call; this is our addition, and it is exact.
* **As built:** this holds in full for a clip used as a reference, whose positions come before the text. A clip
  that is continued comes after each chunk's text, so the language models read it again for every chunk; what is
  kept for the read is the clip's encoded patches and their local-encoder embeddings.
  `crates/ggtts-voxcpm/DESIGN.md`, "A cloned voice", has the measured cost of each.
* Voice design (a description with no clip) is the style instruction on an engine that declares it; no new surface.
* The model card forbids impersonation as a usage note. The app's existing reference flow, which records the user's
  own voice or a file they supply, does not change.

### 11. Sample rates

Every piece already carries its rate through the pipeline, the C ABI, Kotlin, Python and Flutter, and the Android
system engine declares the rate per request. Three things to state and test:

* a read has one rate, its engine's, and the app's player is opened at it (48 kHz doubles the queued samples per
  second of audio against Qwen3-TTS; the 20 s output queue is sized in time, not samples);
* gaps, trims and holds are computed from the rate, which they already are;
* levelling and the instruments take the rate from the file, which they already do.

## How the Android optimizations carry over

ggtts's phone work, one item at a time. "Measured" figures are ggtts's own for Qwen3-TTS; everything said about
VoxCPM is expectation until the measurement stories run.

| Optimization (Qwen3-TTS result) | On VoxCPM | Why |
|---|---|---|
| Run-time CPU variant, i8mm and dot-product kernels (RTF 5.53 to 3.20) | **carries as is** | the same ggml kernels run every matrix product |
| Repacked 4-bit and 8-bit weights (about 8%; a 4-bit frame 76 ms against 118) | **carries as is** | same kernels |
| 4-bit language model blocks (1.45x; the talker is close to memory-bandwidth bound) | **carries for the text-semantic LM**, which is the same size and shape; **to measure for the flow head** | the head reads its weights nine times a patch, so bandwidth matters even more, but a 4-bit head's effect on audio is unknown |
| Four threads for the LM, pinned to the middle cores (stalls of 13 to 35 s removed) | **carries as is** | scheduler behaviour, not model behaviour |
| Thread cap to the allowed cores; keep the screen on | **carries as is** | the same |
| Two threads and a persistent pool for the code predictor (38 to 41 ms down to 29 to 32) | **the lesson carries, to the local encoder and flow head** | they are also many small products where thread hand-off can cost more than the work; the thread count is refitted |
| Batched pass of 4 rows (RTF 1.49 to 1.13; a 4-row product costs 1.4 to 1.7x one row) | **likely carries for the LMs; to measure for the head** | the LMs read each weight once for all rows. The head already runs 22 rows at one request, so four requests are 88 rows, and the gain depends on where the row curve flattens |
| Row refill, early row delivery, one-row graph for one request | **carries as is** | scheduler |
| Codec decode on the GPU through LiteRT, fp16 (0.119 s per second of audio against 1.07 on the CPU) | **the approach carries; the export is new work** | the VAE decoder is a causal convolution stack, the kind of graph the GPU ran 9x faster. The codec needed two graph rewrites before the GPU decoded correctly, so expect the same class of work, and 48 kHz output is twice the samples |
| Stateful fixed-block decoder file; carried batch decode | **carries** | the VAE is stateful by design, so the block file is the natural export |
| Balanced plan, live plan with holds, context term, draw spread (silence of 7 to 13 s down to 0 to 3.2 s) | **carries, refitted** | the planner is engine-neutral once the rate comes from the engine (section 8). VoxCPM's stop is capped by text length, which should make its step counts more predictable than Qwen3-TTS's |
| 20 s output queue; replay of saved audio | **carries as is** | playback |
| Speculative codebooks (never reached 5%) | **does not apply** | there is no code predictor |
| Language model on the NPU (+97%) or the GPU (2x slower) | **does not transfer to the LMs; reopens for the flow head** | a one-row step with a KV cache was the bad case for both. The head is the opposite case: a fixed shape, no cache, 22 rows of 11 tokens, nine times a patch. The GPU step was flat from 1 to 8 rows, and the one phone app that runs VoxCPM 1.5 takes the head from 111 ms to 42 ms on the NPU |
| Splitting text off real clause marks (rejected) | **stays rejected** | a property of the text, not the engine |

New levers with no Qwen3-TTS counterpart, all changing the audio and so each needing a listen:

* **Fewer flow steps.** Cost is close to linear in evaluations: five steps is about half the head's time.
* **Less guidance.** Guidance at scale 1 needs no unconditional row and halves the head's rows.
* **The few-step mode in the code**, which the released weights were not trained for.

In the order ggtts judges a live read:

* **Long silences.** The planner and its holds carry over, and the per-step cost of VoxCPM should vary less (no
  second sampler, a text-bound stop). Whether a read owes silence depends on the RTF below.
* **Real-time factor (derived, unmeasured).** CPU only at defaults on a Snapdragon 8 Gen 2: VoxCPM 1.5 about 1.1 to
  1.2, VoxCPM2 about 2. VoxCPM 1.5 needs one lever to pass 1; VoxCPM2 needs the head off the CPU or about half its
  evaluations, plus batching.
* **Slow starts.** Better placed than Qwen3-TTS: a patch decodes alone with no lookahead. It can be spent only when
  the RTF allows.

## Stages

Each stage leaves `rc` shippable and Qwen3-TTS and Kitten-TTS 2 unchanged in tokens, samples and speed, checked by the
parity tests, the conformance test and the release gate's live-read bars. The epic lists them as stories.

| Stage | Story |
|---|---|
| 1 | [#1150](https://github.com/dandelion-love/ggtts/issues/1150) listen, [#1151](https://github.com/dandelion-love/ggtts/issues/1151) phone timings |
| 2 | [#1152](https://github.com/dandelion-love/ggtts/issues/1152) |
| 3 | [#1153](https://github.com/dandelion-love/ggtts/issues/1153) |
| 4 | [#1154](https://github.com/dandelion-love/ggtts/issues/1154) |
| 5 | [#1155](https://github.com/dandelion-love/ggtts/issues/1155) |
| 6 | [#1156](https://github.com/dandelion-love/ggtts/issues/1156), [#1157](https://github.com/dandelion-love/ggtts/issues/1157) |
| 7 | [#1158](https://github.com/dandelion-love/ggtts/issues/1158) |
| 8 | [#1159](https://github.com/dandelion-love/ggtts/issues/1159) |
| 9 | [#1160](https://github.com/dandelion-love/ggtts/issues/1160), [#1161](https://github.com/dandelion-love/ggtts/issues/1161), [#1162](https://github.com/dandelion-love/ggtts/issues/1162) |
| 10 | [#1163](https://github.com/dandelion-love/ggtts/issues/1163) |
| 11 | [#1164](https://github.com/dandelion-love/ggtts/issues/1164), [#1165](https://github.com/dandelion-love/ggtts/issues/1165) |
| 12 | [#1166](https://github.com/dandelion-love/ggtts/issues/1166) |

1. **Two measurements first, on existing ports, before any ggtts code:** hear VoxCPM2 and 1.5 read Hong Kong
   Cantonese on a desktop; time both, part by part, on the two target phones.
2. One engine registry.
3. Units at the seam, with a latent mode in the fake engine so the pipeline, schedulers and bindings are exercised
   on latents before a real engine exists.
4. The decode request and the decode contract.
5. Engine-neutral records, timings and trace.
6. Options by capability key, with `flow` and the cap in seconds.
7. The engine-supplied step cost, with decode in the model.
8. Files and device profiles per engine.
9. The VoxCPM engine on desktop CPU: load, parity with injected noise, the streaming VAE, batched rows.
10. Voice references through the shared surface.
11. The phone: fitted rate, the flow head and VAE on the GPU, the benchmark and gate per engine.
12. The app: choosing the engine and its voices.

Stages 2 to 8 are worth doing if VoxCPM is dropped: they remove seven engine lists, name-based refusals and
Kitten-TTS 2's hidden seed, and they make the next engine (pocket-tts and CosyVoice have the same needs) a crate and
a row.

## Decisions, and how to undo each

| Decision | Why | Undo |
|---|---|---|
| A sum type (`Units`) at the seam, not a generic or an opaque buffer | keeps `dyn Engine`, one scheduler, and a checked seam for parity and the trace | it is one type and its matches; revert the stage's change |
| Two halves (generator, decoder), not llama.cpp's three (backbone, frame step, decoder) with the caller driving | ggtts's scheduler batches rows and plans live reads without knowing an engine's insides; a three-way split would put each engine's loop in every caller | expose a finer step inside one engine crate, as Qwen3-TTS's frame-level traits already are |
| The flow head is in the generator | each patch feeds the language model; the decoder stays a pure renderer that can run elsewhere | none needed: it is the model's structure |
| Parity by injected noise within a tolerance | f32 latents cannot be exact across kernels; fixing the noise isolates the model from the sampler | tighten or loosen the tolerance in the engine's test |
| One engine family, `voxcpm`, covering 1.5 and 2 | one pipeline upstream, differing in configuration, as `qwen3-tts` covers 0.6B and 1.7B | split the registry row |
| Port from llama.cpp's VoxCPM2 pipeline (MIT), checking against the upstream Python | it is ggml already, maintained, and licence-compatible; VoiceBag (AGPL-3.0) is read for numbers only and no code is taken from it | choose VoxCPM.cpp (Apache-2.0) as the reference instead |
| `flow_steps` and `flow_guidance` are options from the first engine story | they are the main speed dial, and an undeclared dial is what the direction page forbids | remove the two rows; the engine keeps its defaults |
| Measure before building the engine | the Cantonese error rate and the phone speed are both open, and both are cheap to answer with existing ports | skip the stage; nothing depends on its code |
| Default to the planned read, not patch streaming | an early start with RTF above 1 cost 4.4 s of silence on Qwen3-TTS | flip the default in the engine's profile |
| The abstraction stages do not wait for the measurements | they pay for themselves on the existing engines | hold them behind the first stage |

## Open questions

* Does VoxCPM2 read Hong Kong Cantonese well enough to be worth an engine, and does VoxCPM 1.5 follow a Cantonese
  prompt? A listen answers it; the published error rate does not.
* What do the parts cost on a Snapdragon 8 Gen 2, and where does the flow head's row curve flatten?
* How few flow steps, and how little guidance, still sound right in Cantonese?
* Does the VAE decoder export to the phone GPU correctly at fp16, as the codec eventually did?
* How much resident memory does VoxCPM2 need on a phone at 4 bits?
