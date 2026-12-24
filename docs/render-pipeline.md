# The render pipeline: components and hand-offs

<!-- check-paths -->

Status: a map of the code on `rc` as it is, written for [#604](https://github.com/dandelion-love/ggtts/issues/604), the
first step of the speed and memory epic [#599](https://github.com/dandelion-love/ggtts/issues/599). It names every
component of a render at both layers, what each one hands the next, the contracts a scheduler that is not today's
sequential loop must keep, and where each #599 story plugs in. The later steps
([#607](https://github.com/dandelion-love/ggtts/issues/607) to [#611](https://github.com/dandelion-love/ggtts/issues/611))
build to it and update it when they rename something.

Every repository path on this page is checked to exist by `scripts/check_doc_paths.py`, which
`scripts/check_doc_examples.py` runs in CI. The direction this page sits under is
[one render surface](architecture-direction.md).

## The two layers

A render has two layers, and only the first is shared by every engine:

* **Chunk level**, in `crates/ggtts-core/src/pipeline.rs`, for every engine. `render_plan` runs `render_chunk` per
  planned chunk, then joins, hands pieces to the output and levels. `render_chunk` runs one chunk's draws: seed,
  generate, decode, judge, redraw while the judge rejects, then trim.
* **Frame level**, inside the Qwen3-TTS engine only (`crates/ggtts-qwen3-tts`), behind `Engine::generate` and
  `Engine::decode`. The talker step and the code predictor make one 16-code frame at a time
  (`crates/ggtts-qwen3-tts/src/talker.rs`), and the codec decoder turns codes into samples, in one batch
  (`crates/ggtts-qwen3-tts/src/codec.rs`) or prefix by prefix while frames arrive
  (`crates/ggtts-qwen3-tts/src/stream.rs`). The Kitten engine (`crates/ggtts-kitten/src/engine.rs`) and the fake engine
  (`crates/ggtts-fake/src/lib.rs`) have neither a talker nor a code predictor, so nothing at this layer is a
  `ggtts-core` type.

```mermaid
flowchart TB
  subgraph chunk["Chunk level: ggtts-core pipeline.rs (every engine)"]
    plan["plan: PlannedChunk list"] --> seed["seed: SeedSource.seed(chunk, text, draw)"]
    seed --> gen["generate: Engine::generate*(ChunkRequest)"]
    gen -- "Generated { Units, Stop }" --> dec["decode: Engine::decode(Units)"]
    dec -- "Pcm { samples, sample_rate }" --> judge["judge: Judge::judge -> Judgement"]
    judge -- "rejected, draws left" --> seed
    judge -- "kept: last draw" --> trim["trim: trim_edges_f32 -> KeptChunk"]
    trim --> join["join: samples + gap_samples"]
    join --> out["output: Whole, or Stream / StreamEvidence to a Sink"]
    out --> level["level: level() once for the read, or StreamLevel per stream"]
  end
  subgraph frame["Frame level: ggtts-qwen3-tts (Qwen3-TTS only)"]
    prefill["talker prefill: talker_prefill(prompt rows)"] -- "logits, hidden" --> sample0["sample codebook 0: sample_top_k_p(Philox)"]
    sample0 -- "cb0, hidden" --> cp["code predictor: CodePredictor::predict(hidden, cb0, Philox)"]
    cp -- "codebooks 1..15" --> fr["frame: 16 codes"]
    fr -- "frame codes, overlay row, n_past" --> step["talker step: TalkerStep::step"]
    step -- "logits, hidden" --> sample0
    fr -- "on_frame hook" --> inc["CodecDecoder::stream, FrameDecoder::push (render_streamed)"]
    fr -- "all frames" --> batch["CodecDecoder::decode (batch)"]
  end
  gen -. "Qwen3Tts::generate_hooked runs" .-> prefill
  dec -. "Qwen3Tts::decode runs" .-> batch
```

### Chunk-level components

All in `crates/ggtts-core/src/pipeline.rs` unless named otherwise. "Engines" says which engines have the component;
"all" means qwen3-tts, kitten-tts-2 and the fake engine, because the pipeline runs it, not the engine.

| Component | Code | Input | Output | Engines | Timed by |
|---|---|---|---|---|---|
| plan | `plan_story` (`crates/ggtts-core/src/text.rs` `plan`) | paragraphs, the profile's ceiling | `PlannedChunk` list (text, mark, paragraph end) | all | not timed |
| seed | `SeedSource` (`StorySeeds`, `Given`, or a caller's closure) | chunk index, text, draw | `u64` seed in `ChunkRequest::seed` | all | not timed |
| generate | the generator half, `ChunkGenerator::generate`, `generate_traced`, `generate_hooked`, `generate_cancellable` (`crates/ggtts-core/src/engine.rs`), called in `draw_chunk` through `Halves` | `ChunkRequest` (`text`, `seed`, `chunk`, `draw`, `instruction`, `steer`) | `Generated { codes: Codes, stop: Stop }` | all; cancellable only where `supports_cancellation` | `StageTimings::generate_ns`, trace `timing` stage `generate` |
| decode | the decoder half, `ChunkDecoder::decode` | `DecodeRequest { units, seed }`, the draw's units and its seed. `Units`: `Codes` (frame-major, `codebooks` per frame: 16 on Qwen3-TTS, 1 on Kitten) or `Latents` (frame-major `f32`, `dim` per frame) | `Pcm { samples, sample_rate }` | all | `StageTimings::decode_ns`, stage `decode` |
| judge and redraw | `Judge` (`DurationJudge`; a text judge in `crates/ggtts-core/src/textjudge.rs`), the `for k in 0..=opts.redraw` loop, which redraws only the verdicts `opts.redraw_on` names (`Profile::redraw_on`: the VoxCPM profile redraws a silent draw and keeps a runaway; `None`, and any render that sets `render.redraw`, redraws every rejection). A profile's `silence_floor` (VoxCPM's: under 0.01 s a character above -60 dBFS, on the raw draw) judges a draw quiet from end to end silent before the span bars apply, and a chunk kept silent does not set the voice anchor | the draw's `Pcm` and text | `Judgement` (verdict, seconds per character); a reading for the trace; a fault stops the render | all | `StageTimings::judge_ns`, stage `judge` |
| trim | `trim_edges_f32` (`crates/ggtts-core/src/audio.rs`), when `RenderOptions::trim` | the kept draw's samples | `KeptChunk` (trimmed samples, every `DrawRecord`) | all | not timed separately |
| join | `render_plan` / `render_plan_with`, `gap_samples`, after the `Scheduler` (`Sequential` by default) hands each kept chunk on | each `KeptChunk` in order | the read's samples, with each chunk's `span` | all | inside `render_ms` |
| output | `Output::Whole`, `Output::Stream`, `Output::StreamEvidence`; `Streamer` and its `Sink` / `EvidenceSink` | each chunk's piece as it is joined | `StreamPiece` / `StreamEvidencePiece` to the sink; `StreamReport` | all | `StreamReport::level_ns`; the CLI's `stream.write_ns` |
| level | `level` for the whole read; `StreamLevel` (`crates/ggtts-core/src/stream.rs`) for a levelled stream | the joined samples | levelled samples and `Read::gain` | all | a streamed read only: `stream.preparation_ns` in the timing report; the whole read's `level` is inside `render_ms` and not timed apart |

Observers ride beside the stages and change no sample: trace `Events`, tensor `Hooks`, the codes observer
(`Observers::codes`), layer statistics and the cancellation signal (`Observers::cancel`). The timing fields and what
each one includes are in [timing and logging](timing-and-logging.md).

### Units: what the generator hands the decoder

A draw's units are `engine::Units`, one of two kinds:

| Kind | Type | A frame is | Engines |
|---|---|---|---|
| codec tokens | `Codes { codebooks, frames: Vec<u16> }` | `codebooks` tokens | Qwen3-TTS (16), Kitten-TTS 2 (1), the fake engine (16) |
| latent frames | `Latents { dim, frames: Vec<f32> }` | `dim` values | the latent fake engine (`ggtts_fake::latent`, 8) |

An engine declares its kind, width, frames per generation step, audio per step and sample rate in
`Engine::unit_format`. The pipeline and its schedulers carry `Units` without reading them: they count frames, cut
blocks (`Units::slice`) and buffer frames a generator reports as it goes (`UnitsRef`, which may carry several frames
of one step). A decoder asks for its own kind (`Units::codes_for`, `Units::latents_for`) and a decoder handed the
other kind, or latent frames of another dimension, refuses by name: "the fake latent decoder takes latent frames and
was handed codec tokens". Nothing in the pipeline assumes a sample rate; a read's rate is its first chunk's.

The codes observer and the `--codes` file hold codec tokens, so they refuse a draw of latent frames.

The latent fake engine (`load.engine` `fake-latent`) is the test engine for this path. It makes two 8-value frames a
step at 25 frames a second, decodes at 48 kHz, and runs every scheduler and stream unit with no model file. Every
front end renders it in `crates/ggtts-cli/tests/conformance.rs` and `crates/ggtts-book/tests/shared_options.rs`.

### The decode request and the decoder's contract

A decoder is handed a `DecodeRequest`: the draw's units and the draw's seed. A decoder that draws noise (a flow, a
diffusion decoder) takes it from the request, so nothing is kept between `generate` and `decode` and a draw decoded
on another thread, or later, decodes the same. Kitten-TTS 2 reads its seed there; the Qwen3-TTS codec draws none.

How a decoder streams is data it declares, `ChunkDecoder::contract` (`Engine::decode_contract` for an engine that
does not split), a `DecodeContract`:

| Field | Meaning |
|---|---|
| `carried_state` | blocks decode once each through `carried_block`, the caller holding the state between them |
| `block_frames` | frames in one block; 0 for any size |
| `lookahead_frames` | frames it must see past a block before the block's samples are final; `ALL` when it takes the whole chunk |
| `left_context_frames` | frames before a block it re-reads when it carries no state; `ALL` for every earlier frame |
| `sendable` | it may run on another thread while the generator runs |
| `sample_rate` | the rate of its samples |

| Decoder | Contract |
|---|---|
| Qwen3-TTS, LiteRT file with the carried-state signature | carried state, blocks of that signature's size (16 frames), another thread |
| Qwen3-TTS, ggml, and a LiteRT file without the signature | no carried state through this interface: every earlier frame as left context, 32 frames of lookahead, blocks of 12, another thread. Its own frame stream is used for `frame` |
| Kitten-TTS 2 | whole chunk, the generating thread; reads the request's seed |
| the fake engine | whole chunk, the generating thread |
| the latent fake engine | each frame on its own, or carried blocks of 5, or a lookahead, or a left context, as it is built; another thread |

The schedulers read the contract and never an engine's name. `batched` decodes in carried blocks where
`carried_state` is set, `overlapped` and `batched` move the decode to another thread where `sendable` is set, and
`frame` streams through `pipeline::frame_stream`: the decoder's own stream where it has one
(`ChunkDecoder::native_frame_stream`), else `ContractStream`, which decodes carried blocks or windows of whole
decodes (a block with its left context before it and its lookahead after it) and keeps each block's samples. A
decoder whose contract takes a whole chunk is refused `frame` and `frame_all`, and one without carried state is
refused `carried`, before anything is drawn (`pipeline::check_contract`). The engine's capabilities say what its
family can do before a file is loaded; the contract says what the decoder that was loaded does.

Pinned in `crates/ggtts-fake/tests/latent_pipeline.rs`: a decoder with a lookahead of 3 frames and one with 12
frames of left context and no carried state each stream a draw whose joined samples are the whole decode's
(`a_lookahead_and_a_left_context_stream_the_whole_decode`, with a control that a stream without the lookahead
differs), by frame through the pipeline (`every_streaming_contract_renders_the_whole_decode_by_frame`), and the
refusals come before a draw (`a_contract_without_frame_streaming_or_carried_state_is_refused_before_a_draw`).

### The engine registry

Every engine ggtts knows has one row in `ggtts_core::engines::REGISTRY` (`crates/ggtts-core/src/engines.rs`). A row
states what is true of the engine before it is loaded:

| Field | What it says | Who reads it |
| --- | --- | --- |
| `name` | the name `load.engine` takes, and the engine's family | the options table and schema, the loader, every front end |
| `scripted` | a test engine that needs no model files | the loader, `ggtts-render`, the Python binding's `ENGINES` |
| `roles` | the files it loads from (`model`, `codec`, `voice`), and which are required | the loader's file refusals |
| `capabilities` | its capabilities before load | `Capabilities::of` |
| `profile` | the profile it plans a story with | `ggtts-render` and `ggtts-book` planning |
| `variants` | the values of each variant option it runs beyond the default | `Variant::runs_on`, so the schedulers and stream units |

The options schema states the registry under `load.engine`: its `enum` is `auto` and every registered name, and
`x-ggtts-engines` lists the model engines and the scripted ones. The Android demo and the Flutter app read their
engine lists from that schema through their bindings, and keep none of their own. A name that is not registered gets
one refusal, `ggtts_core::engines::unknown`, which lists the registered engines.

Adding an engine is two edits: its row in the registry, and the arm that opens it in `ggtts_load::load`
(`crates/ggtts-load/src/lib.rs`). `every_front_end_knows_every_registered_engine` in
`crates/ggtts-cli/tests/conformance.rs` walks the registry on the C ABI, Python, Kotlin and `ggtts-render`.

### Frame-level components (Qwen3-TTS)

| Component | Code | Input | Output | Notes |
|---|---|---|---|---|
| prompt and prefill | `Talker::generate_steered_inner`, `talker_prefill` (`crates/ggtts-qwen3-tts/src/talker.rs`) | text tokens, instruction, speaker, language | first logits and hidden row | one graph per chunk; the KV cache is sized to the request and reused when it fits |
| codebook 0 | `repetition_penalty`, `sample_top_k_p` with `Philox` | talker logits | codebook 0, or end of speech (`Stop::Eos`) | draws from the shared stream |
| code predictor | interface `CodePredictor`; default `GraphCodePredictor`, which runs `TalkerModel::predict_codes` | the talker's hidden row and codebook 0 | codebooks 1 to 15 | a prefill and 14 steps, one graph each, 15 draws from the same stream; replaced with `Talker::set_code_predictor` |
| talker step | interface `TalkerStep`; default `GraphTalkerStep`, which runs `TalkerModel::talker_step` | the frame's 16 codes, an overlay row, `n_past` | next logits and hidden row | one graph per frame; draws nothing; replaced with `Talker::set_talker_step` |
| batch decoder | interface `CodecDecoder::decode`; default `Decoder` (`crates/ggtts-qwen3-tts/src/codec.rs`) | every frame's codes | 24 kHz samples | bit-identical to the reference on CPU |
| incremental decoder | `CodecDecoder::stream` returns a `FrameDecoder`; `Decoder`'s is `IncrementalDecoder` (`crates/ggtts-qwen3-tts/src/stream.rs`), driven by `Qwen3Tts::render_streamed` (`crates/ggtts-qwen3-tts/src/engine.rs`) | frames as they arrive (the `on_frame` hook) | samples up to `frames - hold` | re-decodes the whole prefix every `every` frames: 3 to 7 times the batch work; a carried-state decoder is [#597](https://github.com/dandelion-love/ggtts/issues/597) |
| execution context | `Cpu` (`crates/ggtts-qwen3-tts/src/cpu.rs`), ggml's scheduler, the CPU variant (`crates/ggtts-ggml-sys/src/lib.rs`) | thread count, device | where and how each graph runs | threads are capped per compute; graphs are rebuilt per call today |

`Qwen3Tts` (`crates/ggtts-qwen3-tts/src/engine.rs`) holds its generator half, `QwenGenerator` (the `Talker`, the
voice and its trace), and its decoder half, `QwenDecoder` (a `Box<dyn CodecDecoder>`), as separate fields, and hands
them out as two borrows (`Engine::split`, since [#607](https://github.com/dandelion-love/ggtts/issues/607)). A
scheduler drives any engine through `Halves`: an engine's own split, or, for an engine that does not split (every
other engine today), the engine whole as both halves (`Joined`), so only one runs at a time. `Sequential`, the only
`Scheduler`, is today's loop.

Since [#608](https://github.com/dandelion-love/ggtts/issues/608) the frame-level components sit behind named
interfaces, all internal to `ggtts-qwen3-tts`, because the Kitten and fake engines have none of them:

* `TalkerStep` and `CodePredictor` (`crates/ggtts-qwen3-tts/src/talker.rs`) run over a `TalkerModel`, which holds
  the weights, caches and execution context. `Talker` is the model plus one of each, and its generation loop (prompt,
  prefill, codebook 0, hooks) calls them only through the interfaces. A variant such as speculative codebooks
  ([#594](https://github.com/dandelion-love/ggtts/issues/594)) replaces one with `set_talker_step` or
  `set_code_predictor`.
* `CodePredictor::predict` gets the `Philox` stream codebook 0 was drawn from and must draw from it in codebook
  order and nothing else (contract C5), so the next frame's codebook 0 draws where it did.
* `CodecDecoder` (`crates/ggtts-qwen3-tts/src/codec.rs`) covers the batch decode and, through `stream`, a
  `FrameDecoder` (`crates/ggtts-qwen3-tts/src/stream.rs`) for frames as they arrive. A carried-state decoder
  ([#597](https://github.com/dandelion-love/ggtts/issues/597)) implements both halves; contract C8 says when it may
  be the default.
* The defaults are the code that ran before the interfaces, unchanged, and the identity tests run through them.

### Hand-offs

| From | To | What crosses | Where it is defined |
|---|---|---|---|
| seed source | generate | `ChunkRequest` (the seed, chunk index and draw; the last two are for events only) | `crates/ggtts-core/src/engine.rs` |
| generate | decode | `Units` (`Codes`, frame-major `u16`, or `Latents`, frame-major `f32`) and `Stop` | `crates/ggtts-core/src/engine.rs` |
| decode | judge | `Pcm` | `crates/ggtts-core/src/engine.rs` |
| judge | redraw or keep | `Judgement`; `DrawRecord` per draw | `crates/ggtts-core/src/audio.rs`, `pipeline.rs` |
| `render_chunk` | `render_plan` / a book | `KeptChunk` | `crates/ggtts-core/src/pipeline.rs` |
| join | sink | `StreamPiece` (chunk, start, samples, rate) or `StreamEvidencePiece` (also text, seed, draw, stop) | `crates/ggtts-core/src/pipeline.rs` |
| talker | code predictor | the hidden row as host `f32`, codebook 0, the `Philox` stream by `&mut` | `crates/ggtts-qwen3-tts/src/talker.rs` |
| code predictor | talker step | the 16-code frame | `crates/ggtts-qwen3-tts/src/talker.rs` |
| talker | incremental decoder | each frame through the `FrameHook` | `crates/ggtts-qwen3-tts/src/talker.rs`, `stream.rs` |

## Scheduler contracts

Today one sequential loop runs everything (`Sequential`, the default `Scheduler` in
`crates/ggtts-core/src/pipeline.rs`): chunk k is generated, decoded, judged, trimmed, joined and handed to the
sink before chunk k+1 is generated, and inside generate each frame is sampled, predicted and stepped in order. A
scheduler that overlaps or batches any of this (#595, #353, #594) must keep these contracts, or change one explicitly
in its own story and its test. Every test named here is on `rc`.

`Overlapped` (`render.scheduler` `overlapped`, #595, qwen3-tts only) is the first that overlaps: chunk k's draw decodes
on a worker thread while the calling thread generates chunk k+1's first draw. The judge, the observers, the hooks, the
trace and the keep stay on the calling thread, each chunk's draws are judged and redrawn in order, and every draw's
seed comes from the plan, so its tokens and samples are `Sequential`'s (identity class exact). It restates C1 and C2
below. C3 and C6 hold unchanged under it (`c3_a_cancelled_render_stops_with_nothing_further_kept`,
`c6_a_judge_that_faults_stops_the_render` in `crates/ggtts-core/tests/overlapped.rs`). A first chunk streamed by frame
(C6's frame clause) is drawn as `Sequential` draws it, and the overlap starts at chunk 1; `frame_all` and layer
statistics refuse it. Frame-level streaming (`render_streamed`) does not go through a scheduler and is unchanged.

`Auto` (`render.scheduler` `auto`, #800) is the default: `Overlapped` where it runs, `Sequential` where a named
`overlapped` would refuse (an engine that does not split, a decoder that may not move threads, layer statistics,
`frame_all`). So every contract below holds under the default as it holds under the scheduler it runs
(`the_default_scheduler_overlaps_where_it_can_and_runs_in_order_where_it_cannot` in
`crates/ggtts-core/tests/overlapped.rs`).

`Batched` (`render.scheduler` `batched`, #814, qwen3-tts only) draws the first chunk alone, then the following chunks
in batches of the generator's `batch_rows` through one batched pass (#353), each row sent to a decode worker as soon
as it stops (`on_row_end`), while the batch's longer rows are still drawn. A generator that refills
(`ChunkGenerator::batch_refills`, qwen3-tts unless `GGTTS_BATCH_REFILL=0`, #811) gets every chunk left in one call:
a chunk that stops hands its row to the next, prefilled into that row's lane, so the read is one batch and no row runs
empty while a chunk waits (`a_refilling_engine_gets_every_chunk_left_in_one_batch`; on the tiny model
`refilled_chunks_give_what_each_gives_alone`). A redraw then waits for that one batch to end. Between the batch's steps and after it, the chunks whose decodes are back are judged and kept
in order on the calling thread; a rejected chunk is redrawn alone, ahead of the chunks behind it, and a lone last chunk
is drawn alone. Every seed comes from the plan, but a batched row is summed in another order, so its identity class is
distribution, not exact, and `auto` runs it only for an engine whose device profile asks for it
(`ChunkGenerator::auto_batches`, set from the Android profiles, #885) on a read of two or more chunks it can batch
(`Auto::batches`, #971); the record then names `batched` with `picked_by` `auto`. Under `auto` the first chunk is drawn
alone only when the plan is longer than one pass (`Auto::starts_alone`); a plan one pass holds is drawn in it
(`auto_draws_a_read_one_pass_holds_in_that_pass`). Such an engine's profile also balances the plan for its rows
(`Profile::balance_rows`, applied by `ParagraphPlanner::for_read`, so by `StoryPlanner` and `text::plan` alike;
`crates/ggtts-core/tests/balanced_plan.rs`). It stays a distribution-class choice:
on the phones measured its audio usually matches overlapped's byte for byte, but not always. C1 and C2 hold at batch granularity: a sink that refuses piece k
stops the render once the batch in flight has run to its end (a batch is not cut short; refilled, that is the rest of the read), and piece k reaches the sink before the batch after the one
in flight begins. C3 holds: the signal is polled at every step
(`a_cancelled_batched_render_stops`). The record's `batches` lists the chunks each pass drew together. It refuses a trace (a batch emits no per-chunk events yet, #813), hooks,
steering, layer statistics and `frame_all` before any draw
(`batched_refuses_what_it_cannot_run_before_any_draw`). On a fake whose batch is exact it keeps what `Sequential`
keeps, redraws included (`batched_keeps_what_sequential_keeps_on_an_exact_batch`).

How a batched chunk is decoded is `render.batch_decode` ([#977](https://github.com/dandelion-love/ggtts/issues/977)).
`whole` decodes each chunk at once when its row stops. `carried` sends each row's frames to the decode worker in blocks
of the decoder's carried-state window (16 frames on qwen3-tts's LiteRT decoder) as they are generated, so the decode
runs beside generation; when the row stops only its last partial block is left. The worker keeps each draw's carried
state between blocks and checks that the draw's final codes begin with the frames it decoded; a block that fails, or
codes that do not match, fall back to a whole decode. The codes are unchanged. On the default Android LiteRT decoder
file a whole decode of a chunk longer than its whole windows is itself that carried stream, from position 0 in the
same blocks, so `carried` gives the whole decode's samples bit for bit: measured on a Galaxy Z Fold5, the 15-character
line and the 154-character story start were byte-identical FLACs under both. On a decoder whose whole windows hold the
chunk the samples are the carried stream's, not the whole decode's (class unmeasured, as `frame`'s). `auto`, the default, is `carried` where the decoder offers
carried-state blocks (its `DecodeContract::carried_state`) and `whole` elsewhere; `carried` on a decoder without them
is refused before any draw. A redrawn or lone chunk is decoded whole. A book decodes whole, so a resumed chapter draws
the same samples. Pinned on the fake engine by `a_carried_batch_decode_runs_beside_generation_and_keeps_the_same_read`.

| # | Contract | Pinned by | State |
|---|---|---|---|
| C1 | A sink that returns an error stops the render before the next chunk is generated (`RenderError::Sink`). | `a_failing_sink_stops_the_render_before_the_next_chunk` (`crates/ggtts-core/tests/stream.rs`); `failing_sink_stops_the_evidence_stream` (`crates/ggtts-core/tests/stream_evidence_independent.rs`) | pinned, runs in CI |
| C1, overlapped ([#595](https://github.com/dandelion-love/ggtts/issues/595)) | Under `render.scheduler` `overlapped`, chunk k+1's first draw generates while chunk k decodes, so a sink that refuses piece k stops the render before chunk k+2 is generated; chunk k+1's draw, if it ran, is discarded unheard. | `c1_a_failing_sink_stops_the_render_before_chunk_k_plus_2` (`crates/ggtts-core/tests/overlapped.rs`) | pinned, runs in CI |
| C2 | A raw stream's piece for chunk k reaches the sink before chunk k+1 begins. #595 changes this on purpose (k+1 generates while k decodes) and must restate it, for example "before chunk k+2 begins". | `each_piece_arrives_before_the_next_chunk_is_generated` (`crates/ggtts-core/tests/stream.rs`) | pinned, runs in CI |
| C2, overlapped ([#595](https://github.com/dandelion-love/ggtts/issues/595)) | Under `overlapped`, a raw stream's piece for chunk k reaches the sink before chunk k+2 begins. Chunks are still kept, and pieces handed out, in plan order. | `c2_each_piece_arrives_before_chunk_k_plus_2_begins` (`crates/ggtts-core/tests/overlapped.rs`) | pinned, runs in CI |
| C3 | Cancellation: a cancelled render returns `RenderError::Stopped`, decodes nothing further and delivers no partial draw; an engine that cannot poll is refused before generating. | `unsupported_engine_refuses_before_generation_even_if_already_cancelled`, `pipeline_stops_blocked_generation_without_decode_or_delivery`, `cancellation_during_judge_prevents_keep_and_stream_callback` (`crates/ggtts-core/tests/cancellation.rs`) | pinned, runs in CI |
| C4 | Every draw's seed comes from the seed source, for (chunk, text, draw), never from render order; only the kept draw and its seed are heard. This is what keeps a chunk generated early identical. | `the_step_takes_its_seeds_and_its_judge_from_the_caller` (`crates/ggtts-core/tests/render_plan.rs`); `multi_chunk_redraw_keeps_only_the_heard_draw_and_its_seed` (`crates/ggtts-core/tests/layer_stats_pipeline.rs`) | pinned, runs in CI |
| C5 | When sampling, the talker and the code predictor draw from one `Philox` stream in a fixed order: codebook 0, then codebooks 1 to 15, frame by frame; an observer never draws. At a temperature of 0 or below the sampler takes the argmax and draws nothing (`sample_top_k_p`, `crates/ggtts-qwen3-tts/src/talker.rs`); greedy talker and sub-talker sampling are both refused at load (`Sampling::check`), so a render always draws. | `sampler_refactor_preserves_previous_draws_weights_and_rng` (unit test, `crates/ggtts-qwen3-tts/src/talker.rs`): the sampler alone. `a_quiet_hook_changes_no_token_and_a_drawing_hook_is_red_on_the_tiny_model` (`crates/ggtts-qwen3-tts/tests/tiny_model.rs`, in CI): an observer that draws is caught, but a reorder in both arms is not. `an_unsteered_render_is_the_render_before_steering` (`crates/ggtts-qwen3-tts/tests/steer.rs`): recorded token hashes on the tiny fixture, but CI does not run it. `codec_tokens_are_identical_to_the_reference` (`crates/ggtts-qwen3-tts/tests/token_identity.rs`): end to end, ignored, needs the published talker. | **gap**: no CI check fails when the order changes on a real graph. Captured as [#612](https://github.com/dandelion-love/ggtts/issues/612). |
| C5, speculative clause ([#594](https://github.com/dandelion-love/ggtts/issues/594)) | Under `SpeculativeCodePredictor` the code predictor's draws are not one per codebook in order, so C5's order is restated for it. Codebook *j* (1 to 15) of a frame owns the shared stream's subsequence *base + j − 1*, where *base* is the stream's position when the predictor is called. Its uniform there is either its sampling draw (codebook 1, the first codebook of each verify pass, and a pass's bonus) or the acceptance test of its draft. A rejected draft's replacement, and every draw the drafter makes, come from a private stream at `PRIVATE_BASE + 64 × base`, in the order they are made. The shared stream is left at *base + 15* whatever was accepted, so the next frame's codebook 0 draws where it always did. At K = 1 nothing is drafted and the codes are `GraphCodePredictor`'s bit for bit. | `speculative_codebooks_are_drawn_from_the_default_distribution_on_the_tiny_model` (`crates/ggtts-qwen3-tts/tests/tiny_model.rs`, in CI): K = 1 bit-identical to the default; the same seed and K give the same codes twice; every frame leaves the shared stream at 15; at K = 4 the per-position code histograms match the default's (two-sample chi-square, p ≥ 1e-4, 1,200 draws per arm) with a uniform, a repeat and an empirical drafter; a planted predictor that accepts every draft fails it. | pinned, runs in CI |
| C6 | A judge that faults stops the render; a draw it could not judge is never kept. | `a_worker_that_dies_mid_story_stops_the_render` (`crates/ggtts-cli/tests/judge_cli.rs`) | pinned, runs in CI |
| C6, frame clause ([#626](https://github.com/dandelion-love/ggtts/issues/626)) | Under `render.stream_unit` `frame` the plan's first chunk is heard as its frames are decoded, before the judge sees the draw, so it is drawn once: it is judged and recorded, and kept whatever the verdict (its `redraws` is 0). It is not trimmed, because the edge trim measures each window against the whole draw's loudest one, which is not known until the draw ends; a leading or trailing silence in that chunk plays out. Every later chunk is judged, redrawn and trimmed as by `chunk`. The frames are decoded by the engine's carried-state frame decoder (#597) in blocks of 12 (about a second), so that chunk's samples are the carried stream of its codes, not the batch decode's (class unmeasured, C8). This rule was chosen as the simplest one that never plays a draw the judge could still reject: only the first chunk, where the wait for first audio is, streams by frame, and everything after it keeps the chunk contracts. A stream that carries evidence (`Output::StreamEvidence`) names each piece's kept draw and stop, which a frame piece precedes, so it refuses `frame`. | `the_first_chunk_streams_by_frame_and_is_drawn_once`, `by_chunk_the_first_chunk_is_judged_and_streamed_whole`, `an_engine_without_frame_streaming_refuses_it_before_any_draw`, `a_stream_that_carries_evidence_refuses_frame` (`crates/ggtts-core/tests/frame_stream.rs`); `frame_streaming_hands_out_the_carried_stream_of_the_kept_draw_on_the_tiny_model` (`crates/ggtts-qwen3-tts/tests/tiny_model.rs`, in CI) | pinned, runs in CI |
| C6, all-frame opt-in | `render.stream_unit` `frame_all` sends every planned chunk through the carried-state frame decoder in sequential order, using a raw stream. Each frame is provisional, drawn once, untrimmed and never redrawn; the chunk completion follows its successfully kept draw and gap. A failed or cancelled draw has no completion. Samples may differ from `chunk` or `frame` (identity unmeasured); this mode does not promise continuous playback. Existing `frame` retains its first-chunk-only contract. | `every_chunk_streams_provisionally_without_redraw_or_duplicate_samples`, `all_frame_boundary_events_keep_every_chunk_ordered_and_provisional`, `stopping_on_a_later_frame_never_commits_that_chunk`, `later_frame_sink_failure_never_commits_that_chunk` (`crates/ggtts-core/tests/frame_stream.rs`) | experimental opt-in |
| C7 | Every combination of observers and output gives the same read. | `every_combination_of_observers_and_output_gives_the_same_read` (`crates/ggtts-core/tests/render_plan.rs`) | pinned, runs in CI |
| C8 | The default decode path keeps the streamed decode equal to the batch decode bit for bit at the default hold (32 frames), on a ggml build without AVX-512 (AVX2, SSE or NEON; a `GGML_PORTABLE` build is one). ggml's dot product sums in steps of 64 elements on AVX-512, wider than the hold, so a native AVX-512 build's prefix decodes differed from the batch decode by up to about 2,000 LSB at 16 bits on a hosted runner ([#654](https://github.com/dandelion-love/ggtts/issues/654)); CI pins the parity check's build with `GGML_PORTABLE` so the result does not depend on the runner's CPU. A decoder variant that cannot (such as #597's carried state, if it is not bit-identical) stays opt-in, off by default, and is classed `unmeasured` until #611 measures it. | `the_stream_matches_the_batch_decode_as_declared` (`crates/ggtts-qwen3-tts/tests/stream_identity.rs`); `frame_level_streaming_end_to_end_is_the_batch_decode` (`crates/ggtts-qwen3-tts/tests/frame_hook.rs`) | **gap**: both are ignored and CI runs neither. Captured as [#613](https://github.com/dandelion-love/ggtts/issues/613). |

Byte identity of the whole engine against the reference is a separate instrument, not a scheduler contract:
`crates/ggtts-qwen3-tts/tests/token_identity.rs` and `crates/ggtts-qwen3-tts/tests/decoder_identity.rs`, on the CPU
fixtures in `crates/ggtts-qwen3-tts/fixtures/cpu`, at their recorded thread count. CUDA is not byte-identical to CPU by
construction (`EngineInfo.parity` reports it `unmeasured`).

## Where each #599 story plugs in

The identity classes are the words `EngineInfo.parity` (`crates/ggtts-core/src/engine.rs`) already reports, as
[#611](https://github.com/dandelion-love/ggtts/issues/611) checks them:

* **exact**: tokens and PCM byte-equal to the baseline;
* **distribution**: different draws, the same distribution, checked over at least 20 seeds;
* **unmeasured**: the numerics change; compared by SNR against the baseline and held for a listening check.

The class is what the story claims; #611 measures it before the change lands. The steps form a chain: #604 (this page)
leads to #607 (engine split and `Scheduler`) and #608 (frame-level interfaces); #609 (variants in the options table)
needs #607; #610 (per-component timing) needs #607 and #608; #611 (the A/B command) needs #609 and #610.

| Story | Changes | Layer | Steps it needs | Class | Blocked by on the board |
|---|---|---|---|---|---|
| [#595](https://github.com/dandelion-love/ggtts/issues/595) decode chunk k while k+1 generates | the chunk scheduler: a new `Scheduler` beside `Sequential`; the decoder's own threads | chunk | #607, #609, #611 | exact | #604, #611 |
| [#593](https://github.com/dandelion-love/ggtts/issues/593) persistent threadpool, reused step graphs | execution context; graph building in `talker_step` and `predict_codes` | frame | #608, #610, #611 | exact | #604, #611 |
| [#596](https://github.com/dandelion-love/ggtts/issues/596) fused Snake | the batch and incremental decoder's activation | frame | #608, #610, #611 | exact | #604, #611 |
| [#597](https://github.com/dandelion-love/ggtts/issues/597) stateful streaming decode | the incremental decoder, behind #608's decoder interface | frame | #608, #610, #611 | exact if bit-identical to the batch decode (C8), and then it may become the default; otherwise unmeasured, opt-in, and the default stays today's prefix decode until a listening check passes (#597's AC3) | #604, #611 |
| [#626](https://github.com/dandelion-love/ggtts/issues/626) play audio frame by frame | `render.stream_unit`: the first chunk through the generator's frame hook and the decoder's frame stream, in `draw_chunk` | both | #597, #609, #611 | `chunk` exact; `frame` unmeasured (its first chunk is the carried stream, and it is never redrawn) | #597, #611 |
| [#600](https://github.com/dandelion-love/ggtts/issues/600) profile a frame on a phone | nothing; it measures the frame-level components | frame | #610 | exact (a measurement; no sample changes) | #604, #610 |
| [#601](https://github.com/dandelion-love/ggtts/issues/601) peak memory per stage | nothing; it measures every component | both | #610 | exact (a measurement; no sample changes) | #604, #610 |
| [#353](https://github.com/dandelion-love/ggtts/issues/353) batch a story's chunks | a batching `Scheduler`; the talker and predictor graphs take several rows | both | #607, #608, #609, #611 | exact only if the multi-row kernels sum alike; unmeasured until shown | #604, #611 |
| [#602](https://github.com/dandelion-love/ggtts/issues/602) 4-bit talker and predictor | the weights the talker and predictor load | frame | #609, #611 | unmeasured | #604, #611 |
| [#598](https://github.com/dandelion-love/ggtts/issues/598) llamafile sgemm | the matrix kernel under the talker, predictor and decoder | frame | #609, #611 | unmeasured | #604, #611 |
| [#594](https://github.com/dandelion-love/ggtts/issues/594) speculative codebooks | the code predictor and its draws (changes C5 on purpose) | frame | #608, #609, #611 | distribution | #604, #611 |
| [#603](https://github.com/dandelion-love/ggtts/issues/603) direct conv1d without im2col | the decoder's dilated convs; starts after #595, #593, #596 and #597 (its own sequencing, not board links) | frame | #608, #609, #611 | unmeasured | #604, #611 |

**Why every optimization is blocked by #611**, the audio-identical, engine-internal ones too (#593, #596, #595): the
project's direction is that every optimization is identified, measured and A/B-compared through the shared harness
before it lands. A change claimed exact still has to show its gain, and that its tokens and PCM are byte-equal, through
the same command as every other change, so its gain and its class are measured the same way. #611 needs every earlier
step, so one link to it carries them all; the board does not repeat #607 to #610 on each story.

**The two measurement stories, #600 and #601, are blocked by #610, not #611.** They change no sample and compare no
variants; they need the per-component timers and their timers-off control, which #610 provides. Their links match the
table.

## Decisions

### `GGTTS_CPU_VARIANT`: options table or machine configuration

`GGTTS_CPU_VARIANT` (`crates/ggtts-ggml-sys/src/lib.rs`, `choose_variant`) forces which ggml CPU kernel build a
process loads. Only builds that ship several variants read it: today the arm64 Android build
(`crates/ggtts-ggml-sys/build.rs`, `cpu_variants`; `scripts/android_build.sh`). It is read once per process, and a
variant the CPU cannot run is refused.

* **Option A: move it into the options table** as a load setting, so every front end carries or refuses it.
  Example row: `engine.cpu_variant`, phase load, default `null` (the best this CPU can run), flag `--cpu-variant`,
  env `GGTTS_CPU_VARIANT`, refused on CUDA.
* **Option B: keep it as machine configuration**, out of the table, as
  [Environment variables](architecture-direction.md#environment-variables) already places variables that configure
  the machine rather than a render, and record the variant that ran in every render's provenance. Example: a timing
  report field `"cpu_variant": "android_armv8.6_1"`, and #611 refusing a pair whose arms ran on different variants.

**Recommended: B.** The variant is a property of the machine and the process, not of one render: it is fixed at first
load for the life of the process, so a per-render option would promise something the process cannot change. What a
measurement needs is to know which variant ran, because variants run different kernels and need not give identical
bits. A phone's measurements (#600) are the first that need it. Today nothing records it (`ggtts_ggml_sys::cpu_variant()` has no caller outside its own test), so this
recommendation carries a follow-up: [#614](https://github.com/dandelion-love/ggtts/issues/614) records it in
provenance and has #611 refuse mixed arms.

### Per-component memory: ggml buffer sizes, or left to #601

* **Option A: ggml buffer sizes per component.** Each component reports the buffers it owns: its weights, its KV
  caches (the talker's sized to the request, the predictor's 16 rows) and its compute buffer from the scheduler.
  Example: `talker: weights 1.50 GB, kv 58 MB, compute 21 MB; code_predictor: weights 88 MB, kv 1 MB, compute 4 MB`.
* **Option B: leave it to #601**, which measures peak RSS and the compute-buffer sizes per stage of a render.
  Example: `generate: peak RSS 2.31 GB; decode: peak RSS 2.47 GB`.

**Recommended: A, measured by #601.** Peak RSS is process-wide: once #595 overlaps decode with generation, or #593
keeps a threadpool alive, it can no longer be split between components, while the buffers each component allocates
stay attributable under any scheduler. So per-component memory is defined as ggml buffer sizes (weights, KV cache,
compute buffer) for the talker, the code predictor and the decoder separately, never the talker and predictor summed.
[#601](https://github.com/dandelion-love/ggtts/issues/601) owns it: its acceptance criterion 5 measures exactly
these, and its peak RSS stays the whole-render total beside them. The example numbers above are illustrations of the
shape, not measurements.

## Keeping this page true

`scripts/check_doc_paths.py` checks that every repository path on this page exists, and its tests
(`scripts/test_check_doc_paths.py`) plant a bad path and expect a refusal. Symbol names (`TalkerStep`,
`render_chunk`) and test names are not checked by it; a change that renames one updates it here.

### Extended prefix-stream measurement

The tiny-model gate retains the strict held-prefix identity assertion, carried-stream checks and planted faults. It also measures the no-hold prefix at block 12. The no-hold prefix measurements at blocks 1 and 4 are diagnostic controls, not tolerance assertions; run the same exact test with `GGTTS_EXTENDED_PREFIX_CONTROLS=1` to include them. The regular run still checks each real decoder emits before finish at both block sizes, stopping after the first nonempty push; it reports when the complete measurements did not run. Errors on later pushes or finish are therefore covered only by the extended diagnostic, a deliberate coverage reduction. Moving them reduces real-decoder measurements in the gate; deterministic causal fake-codec tests separately check growing prefix inputs, held ranges, tail delivery and detection of the planted loss of context. These checks do not replace real-model fidelity evidence or change the strict C8 assertion.
