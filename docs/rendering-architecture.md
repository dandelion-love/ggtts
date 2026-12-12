# Rendering: concepts and control boundaries

A read has two jobs: produce speech in the right order and deliver it at a
rate the listener can use. The fastest complete render is not necessarily the
one with the shortest wait for the next sentence. This map names the decisions
separately so a change to one does not have to imply a change to the others.
The existing shared entry points and option schema remain authoritative; this
page describes their responsibilities, not a new wire protocol.

```mermaid
flowchart LR
  T[Text and position] --> P[Text planning]
  P --> S[Execution scheduling]
  S --> G[Model generation]
  G --> D[Audio decoding]
  D --> K[Judge, trim, ordered delivery]
  K --> B[Playback buffer policy]
  B --> O[Output device]
  M[Measurements] -.-> P
  M -.-> S
  M -.-> B
```

## Responsibilities

| Concept | Owns | Does not own | Current starting point |
|---|---|---|---|
| Planning | Ordered text spans, paragraph and punctuation boundaries, identity in a read | Execution concurrency or audio samples | `planning::ParagraphPlanner`, `text`, `Profile` chunking fields |
| Scheduling | When planned draws and decodes run, and when an ordered result can be delivered | The model's kernels, text segmentation, playback policy | `pipeline::Scheduler`, `pipeline/scheduling/` |
| Generation | Codes for one request or a batch, with its seed, stop reason and cancellation | Audio output or the order of already delivered pieces | `engine::ChunkGenerator` |
| Decoding | Codes to PCM, optionally with state for incremental output | How far ahead the reader plans or how long the user waits | `engine::ChunkDecoder` and `FrameStream`; engine-specific codecs |
| Render lifecycle | Judge and redraw, trim, ordered events, gaps, leveling, and cancellation/error propagation | Device output buffers | `pipeline::render_plan` and `render_chunk` |
| Buffer policy | Software reserve, observed generation rate, release gates, backpressure and terminal states | Physical audibility or model execution | `adaptive_buffer::AdaptiveBuffer` |
| Buffer coordination | Safe blocking and waking of a producer and consumer around that policy | Audio routing or hardware presentation | `adaptive_buffer::SharedAdaptiveBuffer` |
| Playback | Send PCM to an output, handle route/pause/stop and, where supported, report presentation progress | Inference scheduling and textual meaning | Flutter `playback_session.dart` and platform output |
| Observation | Report defined timestamps, counts and rates | Change a render or turn software handoff into an audible claim | `read_timings.dart`, pipeline timings and traces |

The concrete implementations are examples of these roles, not the roles
themselves. For example, batching is one scheduling policy and LiteRT is one
decoder; neither is a text planner or a playback buffer. The app owns device
integration while all render capabilities use the shared options and
conformance surface described in [architecture-direction.md](architecture-direction.md).

## Questions a change must answer

* **Planning horizon:** what text is kept and planned ahead? `ParagraphPlanner`
  can plan successive paragraphs without holding earlier ones; the current
  binding still collects the supplied text into a complete plan. The Flutter
  book path currently supplies the selected chapter and the remaining text,
  and `render_plan` retains the joined samples and chunk records in its `Read`
  even for streamed output. This extraction does **not** make novel rendering
  bounded. A rolling consumer must bound the plan, pending work, retained
  samples and records, and preserve global chunk/paragraph identity, seed
  derivation, punctuation, source positions, cancellation and resume across
  windows. Measure each memory component before naming the dominant cost.
* **Execution:** how many rows run, which output is urgent, and when may a
  decoded result pass earlier work? The scheduler chooses these independently
  of the planner. Results remain in plan order and refused output or a stop
  must not lead to later output. A batch can improve throughput but delay an
  early row; frame output can reduce wait while lowering throughput.
* **Audio and buffer:** what is generated versus already queued, submitted,
  or presented? Those are different positions. A bounded queue and a target
  do not establish a hardware or audible position. A reserve trades startup
  time for resilience; a finite reserve cannot sustain an indefinitely slow
  producer. Stops and downstream failure must wake waiting parties.
* **Identity and quality:** a different segmentation, sampler order, streaming
  mode, or decoder may change output. State the identity class and evaluate
  affected pronunciation and phrasing rather than assuming equivalence.
* **Time:** first software handoff is not the time a listener hears sound;
  a callback gap is not itself silence. Generation RTF excludes some load,
  callback and playback costs and can hide a long opening gap. Report the
  time origin, what was timed, audio length, output mode and limitations.

## Extension points

## Render timing trace

The pipeline can also emit the separate `ggtts-read-timing/1` event stream. It
does not extend `ggtts-trace/3`: that format records model/replay events. Timing
events use a per-read `read_start` monotonic origin, opaque read and piece IDs,
and piece order. They contain no text, paths or PCM. Planned readiness is an
estimate from the same `predict_playback` inputs used by live hold planning;
measured callback delivery has its own observed offset. Per-piece decode, judge
and trim durations are recorded when measured; shared batch generation is not
apportioned to rows and its per-piece stage is marked unsupported. When measured,
`read_end.generation_ms` carries the aggregate generation wall time for the read.
It can support read-level retained RTF, but must not be treated as a piece's
generation time. Unavailable stages are explicitly marked unsupported. A piece
plan carries source character indices
only when every rendered chunk exactly matches forward in the source; otherwise
all source spans are omitted. Row-completion and ordered-wait offsets remain
unsupported because their pipeline clock is not joined to the callback clock.

Each successful piece delivery carries its raw decoded sample count and decoder
rate, trim edge counts, frame count and stop reason, plus exact piece-local
half-open sample ranges for inserted lead, retained trimmed audio, normal
punctuation and extra hold. `sample_rate` is the callback's read rate (the first
chunk's rate); `decoded_sample_rate` is that piece's decoder rate. Later chunks
are not resampled or checked against the first. The ranges cover
`[0, delivered_samples)` with no overlap or gap. Retained audio may contain
silence. Timing callbacks are buffered until render completion so an observer
cannot delay the live piece callback and change adaptive holds. Failed and cancelled streams end with a terminal
status and the count actually handed to the callback; no missing piece is
invented. This is software handoff timing, not evidence that audio was presented
or heard.

The Rust pipeline produces the event DTO. C ABI 20 carries it through the
additive `ggtts_render_opts_timing_cancellable` entry point; legacy callbacks do
not gain fields. Flutter's Dart binding consumes these events and owns the
timeline reducer. Kotlin and Python do not expose the timing event stream and
must report those fields as unsupported.

For a long read, a future controller can feed the paragraph planner a bounded
window, pass planned work to a scheduler, and adjust its lookahead using queue
and generation observations. That requires an explicit global identity and
resume design and a bound on queued work; it is not supplied by simply
constructing `ParagraphPlanner`. Likewise, the adaptive buffer is an opt-in
policy with a bounded wait, not a promise of uninterrupted playback. Do not
add per-platform options when a render capability belongs on the shared surface.

Measure a proposed policy on representative stories and long reads with the
same model and device: first handoff, chunk-boundary and presented-audio
observations where available, total render time, software buffer events,
quality and memory. Include slow producer, cancellation, output refusal and
resume cases. A single end-to-end RTF is not enough to decide between policies.
