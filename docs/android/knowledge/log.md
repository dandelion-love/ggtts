# Log

## 2027-01-01

- Removed the native demo app (#446). Its place as the example of the AAR is taken by `android/sample`. Two decisions
  that described the demo say so. The measurement scripts in `scripts/android_on_device` now read models from
  `/data/local/tmp/ggtts/models`, or from `GGTTS_MODELS`; they used the demo's own folder.

## 2026-12-18

- Restated the cost model in generation steps (#1158), so an engine other than Qwen3-TTS can be planned against it.
  A step makes `step_audio_s` of audio, the engine computes the rate from its load, and a decode term covers a
  decoder that shares the processor with generation. Qwen3-TTS's constants and its live plans on the 24 size texts
  are unchanged, to the bit. `render.stream_unit` `auto` lets the planner stream a first chunk by frame only when the
  rate predicts no silence over the objective. No flow engine has been fitted yet.

## 2026-12-17

- Read VoxCPM2 and VoxCPM 1.5 from their code, model cards and report, and twelve TTS runtimes from source, to plan
  an engine whose intermediate is continuous. VoxCPM has no codec: each 160 ms is a language-model step and a flow
  solve (nine evaluations at batch two by default), decoded by a causal VAE. No VoxCPM2 phone measurement exists;
  our derived estimate for a Snapdragon 8 Gen 2 is about twice slower than real time on the CPU at defaults, and
  about 1.1 to 1.2 for VoxCPM 1.5, which is not offered in Cantonese. The design is `docs/engine-middle-layer.md`.

## 2026-12-10

- Wrote the cost model a live read is planned against (#672). It fits the Fold5 ladder it was fitted to (frames
  within 8%, RTF within 14% on every rung, mean 7.2%), and predicts the frames of the 24 held-out size texts, from one
  desktop CLI render, within 0.4% in total. A first fit within 10% costed a pass's last live row at one row's step;
  a padded graph steps every row, so it was retracted. The live plan now draws up to six of its first chunks alone
  (or all of them), each on a graph of one row, and starts within about a second of today's first audio with under
  a second of silence on 23 of 29 reads. It misses on 6: on 5 a bound shows no plan can, and on the whole story
  none was found; all 6 stay gap-free. The planning search is bounded to 12 chunks ahead: a 9,400-character read
  plans in about 22 ms.

## 2026-12-03

- Timed the same int8 one-call K=4 pass on a Tab S9 (#756). Parity passes on the NPU (worst 0.99994) and on LiteRT's
  CPU, and a code costs 2.87 ms against ggml's 3.09 in the same rounds (−7.2%; rounds −2.9, −7.4, −8.1%). Two phones
  of one chip straddle the 5% bar, so the margin is about the spread between devices.
- Ran a 1.7B talker step on the Fold5's NPU through LiteRT (#795), at 4 and 8 of its 28 layers. It matches torch
  (0.9990 or better), but costs 3.15 ms a layer: about 88 ms a step against ggml's 44.5 ms on 4 threads in the same
  rounds (+97%). int8 weights ran no faster and failed parity. The talker stays on the CPU.
- Timed the speculative pass's heads as one call (#793). Seven different fp32 heads cost about 1.5 ms however they are
  batched, because each reads its own 8 MB. Earlier timings reused head 0 from cache. With int8 heads on the CPU, a K=4
  pass costs 2.93 ms a code against ggml's 3.08 in the same rounds (−4.9%). That misses the preset 5% bar, and
  speculation on the NPU is closed.
- Ran the code predictor's verify pass whole on the Fold5's NPU through LiteRT (#756). The NPU computes K and V
  repeated to 16 heads wrong (scores saturate at about 11,600), so the export gained `--gqa reshape`, which matches
  torch at 0.99994. The NPU's part of a pass is 4.1 to 4.3 ms at 1 to 8 rows, but a whole K=4 pass, with the cache
  copy and its heads on LiteRT's CPU, costs 3.18 ms a code against ggml's 2.95 ms one row on one thread (+7.9%; K=8
  +26.6%). Speculative codebooks do not pay on the NPU either. The Tab S9 was not measured.
- Measured LiteRT's GPU fp16 codec decode against fp32 and ggml on 24 lines (#759): its log-mel distance from fp32
  is 10.2x the no-op floor's largest (fp32 against ggml), with ASR CER inside the floor's spread, and 20 and 30 dB of
  planted noise were seen. Measurably different with no functional failure; audibly untested until a blind listen.
- ggtts decodes on the phone GPU (#758): `load.codec_runtime litert-gpu`, LiteRT at fp32 with the CPU for the 167 ops
  the GPU cannot run. On the Fold5 a render takes 1.77 s per s of audio against ggml's 2.44, with LiteRT CPU's parity.
  A three-window decoder file holds 3.1 GB of GPU memory and slowed generation badly under memory pressure; a
  single-window file holds 1.35 GB at 1.81.
- Split a 1.7B q8_0 frame on a Tab S9 and the Fold5 (#585): per second of audio, talker 0.5 s, code predictor 0.8 to
  1.0 s, decoder 1.0 to 1.2 s. One predictor frame is 61 ms on the S9; building its graphs costs nothing, q4_K saves
  6 to 16%, and on q8_0 one thread is 25% faster than four on the S9, so the step is bound by thread sync, not weights.

## 2026-12-02

- Found why LiteRT's GPU decoded the codec wrong (#747): it computes the ConvNeXt layer-scale broadcast multiply
  wrong, and returns NaN from the transformer once the sliding window masks anything (float-minimum masks). Both are
  rewritten in the export by default. The GPU at fp32 now matches ggml at every window and decodes 2.5 to 2.9x faster
  than LiteRT's CPU. fp16 still drifts (#759). The bench report refuses a speed whose output fails parity.
- Exported the 0.6B talker to LiteRT and timed a step on a Tab S9 (#585): none is faster than ggml q8_0's 16.4 ms.
  Channelwise int8 (24.8 ms) and Google's blockwise int4 (20.1 ms) miss torch parity; fp16 matches it at 56 ms on the
  CPU and 33.7 ms on the GPU, flat to 8 rows there. Speculation stays closed.
- Timed the code predictor's k-row verify on LiteRT on the Fold5 (#585): flat from 1 to 8 rows on the CPU, but one row
  costs twice ggml's, so a 4-row pass is 1.6 of ggml's one-row passes and speculative codebooks still do not pay.
- Rendered with the LiteRT codec decoder inside ggtts on the Fold5 (#583): the decoder is about 1.5x faster than
  ggml's with the same codes; XNNPACK's weight cache brings its peak memory from 4.6 GB to 3.80 GB, against ggml's
  3.28 GB and a 3.0 GB budget.
- Profiled the code predictor's LiteRT verify (#585) and reran it clean on a Tab S9 and the Fold5: no per-call cost to
  cut, the drafter's heads do not slow it, and LiteRT's one row is 1.7 to 2.2x ggml's. No K=4, K=8 or tree pass meets
  the bar against either runtime's one row, so speculative codebooks are at their practical maximum on mobile CPU.
  An earlier warmed "about 5%" came from rounds another benchmark shared, and is void.
- Timed the LiteRT codec decoder on the Fold5: its CPU is about 1.7x faster than ggml's decoder with the same audio;
  its GPU is about 5.5x faster again but its audio is wrong (#747). The talker story (#585) should start.

## 2026-11-14

- The screen became a reading screen (a voice card and sheet, the text in a card, a docked player), following the
  survey of read-aloud apps. Voice samples are made on the phone by the app itself, so each is the voice as these
  files produce it.
- Surveyed how ten read-aloud apps and engines lay out their screens. They are built around a player, not a form,
  so the next screen is a reading view with a docked player and a voice sheet.
- The screen was reordered for a first-time user: voice, text, Speak and progress first; About and Advanced closed
  below. Dark mode is followed. On the phone, a closed Spinner using the dropdown row layout measured 0 px high under
  the DayNight theme, so the closed view now uses `simple_spinner_item`.
- Gap 3 closed: the app lists voices made from what its files say they are, selects the first, and keeps the
  engine's parts under "Advanced". On the phone, Speak with no files named read through hk_voice_343 (first audio at
  18 s). The files declare no language, so a Kitten-TTS 2 Cantonese voice shows as English.

## 2026-11-13

- The app read as a store listing would be: eight gaps, ranked. The first, no stated purpose, is closed: the screen
  opens with what the app does, what it costs and what it is not for, held to the manifest and the measured costs by
  a test. Getting a voice inside the app and choosing a named voice come next.

## 2026-11-12

- A Kitten-TTS 2 step profiled in the engine's own graph (desktop): layer products about 27 to 30 ms, the head 16 ms,
  copying the V cache 26 ms (filed as 257). On the phone, TQ1_0's products take 1.6 to 1.7 times Q4_0's while padded
  TQ2_0 is level with Q4_0: the kernel, not the padding. The head now computes 6,571 rows (first end id to the end of
  the vocabulary; the reference end marker reaches the top-50 at line ends, so the audio ids alone were not exact):
  identical tokens on 44 lines, smallest top-k margin 4.3, about 1.2x on the phone and desktop.
- ggml built with armv8.6-a+dotprod+i8mm+fp16 on the phone: the released TQ1_0 LM runs 1.23x faster with
  byte-identical audio; Q4_0 gains 1.12x (within drift) and changes its draw; the decoder is unchanged. Shipping it
  needs CPU variants chosen at run time, since the build crashes on CPUs without i8mm.

- Kitten-TTS 2 on the phone with the released Cantonese TQ1_0 LM against the base Q4_0: 195 MB lower peak, 24% and 35%
  slower generation in two pairs. The 3.78 GB peak is two load-time spikes (whole-file reads and per-tensor copies), about 0.9 GB
  above what a render holds. Peak-memory figures corrected for a KiB slip (3.69 to 3.78 GB, 2.93 to 3.00 GB), here and
  in the demo's cost line. The landscape's unsourced "default on many phones" is removed.

- Review corrections. The benchmark's 440 ms and Kokoro's 8.2 s and 15.3 s are whole-utterance synthesis times,
  not time to first audio, and its "Android System TTS" names no vendor; the rows say so. Work still in open PRs
  (233, 234, 235, 237, 240) is marked by PR, not Done, and Integration is 2 until PR 235 lands. Each first-audio
  figure now cites one run. RHVoice's quote and what its listing names are corrected.

- Off-screen reads: Android confines the app to three little cores even under a foreground service, and four
  threads on three cores stall (#236 filed for the engine fix). Pattern 3 built (#222, PR 237).

- Pattern 1 built: ggtts as a system TTS engine (#221, PR 235). Integration was rated 3 (from 2) here; corrected
  above to 3 only once PR 235 lands.

- Added the low-memory decision (warn on the first Speak, load on the second) and the streaming measurements on the
  phone. Pattern 5 built: the screen states each engine's costs (#223, PR 234).

- Bundle started for the Android track. It holds:
  - five decisions: the integration branch, 16 KB alignment, user-supplied models with checked imports, streaming
    playback, and measuring through the CLI;
  - the on-device parity and budget finding, the landscape of other Android TTS with Play ratings read that day, our
    limitations with a stated rating, and the thread measurement;
  - the UX patterns worth copying, with issues #221, #222 and #223 filed for the ones not yet done.
