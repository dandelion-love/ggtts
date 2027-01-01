# Options

For the default model files, cache, offline use and their complete download table, see [Model downloads](model-downloads.md).
Run `ggtts-render --models` to list the named models, or select one with `--model hk-cantonese-1.7b`. That name is
v0.0.6. To stay on v0.0.5, use `--model hk-cantonese-1.7b-v0.0.5`
([more](model-downloads.md#moving-from-v005-to-v006)).
The detailed renderer and engine guide is in the [technical reference](rc-technical-reference.md).
Current trace output is `ggtts-trace/3`; readers also accept `/2`, while `/1` is no longer read.


Every option a ggtts front end takes is defined once, in `ggtts_core::options`: a value (`Options`) with a version and
five sections, and a table (`options::TABLE`) with one row per option. The schema,
[`schemas/ggtts-options-1.schema.json`](../schemas/ggtts-options-1.schema.json), is generated from the table, and a test
fails when the committed file differs (`GGTTS_BLESS=1` rewrites it). This is the first step of the
[one render surface](architecture-direction.md). `ggtts-render` reads its command line and its environment through it
([#289](https://github.com/dandelion-love/ggtts/issues/289)): `Options::from_args` over `Options::from_env`, a flag
winning over its variable. Its output, its `--help` and the words of its refusals did not change.

## The document

```json
{
  "version": 1,
  "load":    {"engine": "qwen3-tts", "device": "cuda", "threads": 8},
  "render":  {"text": "一句話。", "seed_salt": "take-2", "instruction": "Speak slowly and softly."},
  "observe": {"trace": "read.trace.jsonl", "trace_level": 2},
  "output":  {"out": "read.flac", "stream": "-", "stream_raw": true},
  "book":    {"seed_root": "book-1"}
}
```

An option left out is unset; what unset means is in its row's help (for example `device` unset is `cpu`, `redraw`
unset is the engine profile's). `Options::to_json` writes only what is set, and `from_json(to_json(x)) == x`.
`fixtures/options/` holds a document per section.

| Section | Phase | What it holds |
|---|---|---|
| `load` | load | what opens an engine: the engine, model, codec and voice files, the speaker, device, threads, offline and the model cache. `ggtts_load::Request` is this section. |
| `render` | render | what one render is asked to do: the text or story, the seed keys, the instruction, steering, redraws and edge trim. |
| `observe` | render | what watches it: the trace and its level, the timing and duration reports, logging, instruments and their report. |
| `output` | render | where the audio goes: the FLAC, the stream and its form. |
| `book` | render | what only a book render takes: the seed root, and whether to include skippable parts. |

Each row also carries every spelling of the option: its flags, its environment variable, and its name in the Python
binding, the C ABI and the Kotlin binding. A test reads each front end's source (`ggtts-render`'s flags,
`ggtts.load` and the render methods, `ggtts_settings` and `ggtts_load_with`, `Ggtts.load`) and fails on a spelling no
row has.

### Adaptive playback buffering

`output.adaptive_buffer_ms` is an optional integer from 0 to 20000; unset or 0
disables the policy. A supporting playback sink uses a positive value as a
maximum active wait for a software-buffer release decision. This bound excludes
user pause and waiting for previously submitted output to advance. It is not a
guarantee of first audio: generation and model setup may take longer. A sink must reject a
request it cannot honor, and bindings that do not play audio refuse this option.
Finite buffering trades startup and refill wait against gaps; it does not prove
audible continuity or overcome a sustained slower-than-playback generator.

### Playback buffering

`output.playback_prebuffer_ms` is an optional integer from 0 to 20000. Unset or 0 leaves playback unbuffered;
there is no calibrated default. A supporting playback sink waits for the chosen amount in its bounded software
queue before output and may wait again when the queue falls to one quarter of the target. That low-water rule is a
policy choice, not a measured guarantee. The sink releases a shorter final tail when input ends.
The Flutter reader validates this option and passes it to its audio sink, not the model's render document. An
unsupported sink refuses the request; the model bindings, which deliver PCM to a caller rather than playing it,
also refuse it. A target above a device sink's queue capacity is refused. Buffering increases startup or rebuffer
waiting and cannot guarantee continuous or audible playback.

### Device profiles

`load.profile` ([#830](https://github.com/dandelion-love/ggtts/issues/830)) names the speed-only settings that are
fastest on a kind of device. The profiles are data in one place, `ggtts_models::profiles`; one step,
`ggtts_load::profile`, picks one and applies it for every front end before anything is planned or loaded.

| Profile (Qwen3-TTS) | `auto` picks it on | Files | Unset `load.threads` | Unset `load.device` |
|---|---|---|---|---|
| `android-gpu` | an Android build with LiteRT | talker, codec, the codec's LiteRT export | 4 | cpu |
| `android-cpu` | an Android build without LiteRT | talker, codec | 4 | cpu |
| `desktop-cuda` | a CUDA build with `load.device` `cuda` | talker, codec | 4 | `cuda` |
| `desktop-cpu` | anything else | talker, codec | the performance cores, at most 8 and at most the CPUs allowed | cpu |

Unset is `auto`. An option given explicitly always wins: a profile fills only what is unset. `auto` never moves a
load onto CUDA by itself, since CUDA's output is not the CPU's. A desktop reads its performance cores from the OS:
on Windows each core's efficiency class (`GetSystemCpuSetInformation`), on Linux the `cpu_core` list of a hybrid
Intel part (and on Arm each core's cpufreq maximum), on macOS `hw.perflevel0.physicalcpu`. A performance core is
any core outside the slowest class, counted once whatever its threads. A part with one kind of core counts its
physical cores (`num_cpus`), and so does a hybrid part none of these names, such as an AMD Zen 5 part with Zen 5c cores on Linux. Either way the count is capped at 8. Every setting a profile has
leaves the output byte-identical: the codes and samples do not depend on the thread count. On an i9-12900K (8
performance and 8 efficiency cores) a line read at RTF 1.31 with 4 threads and 0.88 with 8, and 16 was no faster
than 8 ([#602](https://github.com/dandelion-love/ggtts/issues/602)). `ggtts-render`'s timing report carries the
profile, whether `auto` picked it, what it filled, and the facts it was picked from. Profiles are
held per engine: each profile names the engine it was measured with (all four are Qwen3-TTS's today), and an
engine's registry row says whose profiles it takes. An engine no device was measured with (Kitten-TTS 2, and the
latent test engine) keeps its own defaults and the plain plan, and a profile named for it is refused.

#### Setting up an install: configure

A person sets their own install up for their device once, with **configure**. It picks the profile (`auto` from the
platform, or the one named), downloads the files that profile renders with that the cache lacks (never offline), and
saves the choice as `profile.json` in the cache root. Every later load with `load.profile` unset then uses the saved
profile, and the timing report says `picked_by: configured`. `load.profile` `auto` picks from the platform again, and an
option given explicitly still wins. A saved file that cannot be used (unreadable, another format, a profile this build
does not have, or one it cannot run, such as `desktop-cuda` saved by a CUDA build that shares the cache) never fails a
load: `auto` picks, the load's notice says why (each front end hands it on as it does a download notice), and so does
the timing report's `saved_ignored`. Configure refuses to save a profile this build cannot run, and a `--device cuda`
that a build without CUDA cannot use is said on its first line, never saved. Run it again to change the choice.

It is one function, `ggtts_load::profile::configure`, and every front end calls it with the same request: `load.engine`,
`load.profile`, `load.device`, `load.offline` and `load.cache_dir`. Any other option is refused by name.

| Front end | Call |
|---|---|
| `ggtts-render` | `ggtts-render --configure [--profile P] [--device cpu\|cuda] [--offline]` (`GGTTS_CACHE_DIR` sets the cache) |
| C ABI | `ggtts_configure(options_json, &report)` (version 13) |
| Python | `ggtts.configure({"load": {...}})` |
| Kotlin | `Ggtts.configure(optionsJson)` |
| The app | **Optimize for this device**, beside the model status; a first install runs it too (`Ggtts.configure` over the C ABI) |

The app installs by profile. A first install runs configure (offline, since the app fetches the files into the
model folder itself) and fetches exactly the files of the profile it picked: on an Android build with LiteRT
(`android-gpu`) the talker, the codec and the codec's LiteRT export, elsewhere the talker and the codec. An install
that lacks an optional file its profile names still loads, and shows the one-line offer to fetch it. **Optimize for
this device** picks again from the device, fetches what the new profile names, and loads with it; the app shows the
profile and how it was picked (`Device profile: android-gpu (auto)`).

Each returns the saved record: the profile, how it was picked, the settings it fills, the platform facts, and each file
with whether it is present, its size and whether this run fetched it. On a desktop:

```
$ ggtts-render --configure
profile desktop-cpu (auto): threads 8
  talker   qwen3-tts-...-q4_0.gguf, 1.30 GB (1298869504 bytes): present
  codec    qwen3-tts-...-codec.gguf, 291.15 MB (291150624 bytes): present
saved C:\Users\me\AppData\Local\ggtts\cache\profile.json
```

## Phases

A **load** option is fixed when the engine is opened; a **render** option is chosen per render. A render document
(`Options::from_render_json`: the options of one render on an engine already loaded) refuses a load option, for
example `load.device`, by name.

The style instruction is a render option. On VoxCPM2 it is a voice description: the engine puts it in front of each
chunk's text in brackets, as upstream VoxCPM2's `(control)text`, with no voice or a reference voice (including a read's
`render.anchor`). A load that continues a clip with its transcript, and VoxCPM 1.5, refuse one and say why. The bindings take it at load today, as the default for every render, and
the engine checks it there; moving it is a later step, and this table only records its phase.

## Sampler settings, frame cap and language

Qwen3-TTS samples with the reference CLI's settings unless a load option changes one. Each is unset by default, and
unset is the value every render had before these options existed, so a render that gives none is unchanged.

| Key | Flag | Unset is | Notes |
|---|---|---|---|
| `load.temperature` | `--temperature` | 0.9 (VoxCPM: 1) | above 0: greedy decoding does not terminate on this model, and 0 or less is refused with that reason. On VoxCPM it is what each patch's starting noise is multiplied by |
| `load.top_k` | `--top-k` | 50 | 0 is off; 1 keeps only the most likely token, which is greedy decoding, and is refused |
| `load.top_p` | `--top-p` | 1.0 | 0 and 1.0 are off |
| `load.repetition_penalty` | `--repetition-penalty` | 1.05 | codebook 0 only; above 0 |
| `load.subtalker_temperature` | `--subtalker-temperature` | the talker's | the code predictor (codebooks 1 to 15); above 0, for the same reason |
| `load.subtalker_top_k` | `--subtalker-top-k` | the talker's | 1 is greedy decoding, and is refused |
| `load.subtalker_top_p` | `--subtalker-top-p` | the talker's | 0 and 1.0 are off |
| `load.subtalker_speculate` | `--subtalker-speculate` | off (`1`) | speculative codebooks ([#628](https://github.com/dandelion-love/ggtts/issues/628)): `2`, `4` or `8` codes per code-predictor pass, drafted by the later depths' heads and accepted by rejection sampling. A variant option, identity class `distribution`: the same seed gives different codes from the same distribution. Refused beside a greedy sub-talker. |
| `load.subtalker_draft_offsets` | `--subtalker-draft-offsets` | none | trained offsets for the speculative codebooks' drafter ([#685](https://github.com/dandelion-love/ggtts/issues/685)): a safetensors file of `draft.{j}.{d}.down` and `draft.{j}.{d}.up` tensors made for the talker. Each draft's hidden row is moved by its offset before the later depth's head, so more drafts are accepted; the verifier is unchanged, so the codes keep their distribution. Refused without `load.subtalker_speculate` above 1, and at load when a tensor does not fit the talker. |
| `load.subtalker_draft_tree` | `--subtalker-draft-tree` | none | a tree of drafted codebooks to verify per code-predictor pass, a JSON file (`draft_tree measure` writes one per node budget), checked in one pass whose mask lets a node see only its ancestors. `{"nodes": [[0], [1], [0, 0], ...]}` ([#724](https://github.com/dandelion-love/ggtts/issues/724)) lists candidate-rank paths and draws every code with the default predictor's own uniform, so the codes are the default's (identity class exact). `{"branching": [4, 1, 1]}` ([#728](https://github.com/dandelion-love/ggtts/issues/728)) samples that many drafts per node at each depth and accepts by multi-round speculative sampling against the residual (identity class distribution, as the chain). Needs `load.subtalker_speculate` above 1, and replaces its chain. |
| `load.subtalker_threads` | `--subtalker-threads` | 2 on Android, `load.threads` elsewhere | CPU threads for the default code predictor, at most `load.threads`. Its step is about 190 small nodes, so on a phone a few threads beat four ([#585](https://github.com/dandelion-love/ggtts/issues/585)); on Android's persistent pool two beat one ([#984](https://github.com/dandelion-love/ggtts/issues/984)). The talker step and the decoder keep `load.threads`. |
| `load.decoder_threads` | `--decoder-threads` | `load.threads` | CPU threads for the decoder: Qwen3-TTS's codec decoder ([#595](https://github.com/dandelion-love/ggtts/issues/595)) or VoxCPM's audio decoder. Given or not, the decoder's threads are capped so that they and generation's (on Qwen3-TTS the larger of `load.threads` and `load.subtalker_threads`; on VoxCPM `load.threads`) fit the CPUs the process may use, since under `render.scheduler` `overlapped` they run at once; at the defaults (4 and 4) the cap bites only below 8 CPUs. The decoded samples do not depend on the count. Zero or a negative count is refused. |
| `load.cpu_threadpool` | `--cpu-threadpool` | `persistent` for Qwen3-TTS on Android, `per_compute` elsewhere | Qwen3-TTS and VoxCPM. `per_compute` creates a pool per graph. `persistent` keeps one pool per CPU backend for the engine lifetime. VoxCPM requires CPU for this option. Its native ggml workers sleep between graphs on Android. OpenMP builds manage their own workers. Both have identity class `exact`. |
| `load.max_frames` | `--max-frames` | the engine's own cap | the frame cap of one chunk, in the engine's own frames. Qwen3-TTS: 12.5 frames a second, unset 1200. VoxCPM: 25 latent frames a second, capped at the last whole patch of four; unset is six patches for each text token and ten more |
| `load.max_audio_s` | `--max-audio-s` | the engine's own cap | the cap of one chunk's draw in seconds of audio, above 0: the draw stops at the last whole frame within it. Works on every engine that caps a draw's length. Refused with `load.max_frames`, which caps the same draw in frames |
| `load.flow_steps` | `--flow-steps` | the model's own | on an engine that makes audio by a flow-matching solve: the solver steps of one generation step, within the range the engine declares. Fewer steps are faster and coarser |
| `load.flow_guidance` | `--flow-guidance` | the model's own | the guidance scale of that solve, within the range the engine declares. The low end of that range turns guidance off, which halves the solver's work (1 on VoxCPM) |
| `load.language` | `--language` | `zh` | the language the talker is prompted with: `auto`, `en`, `ru`, `zh`, `ja`, `ko`, `de`, `fr`, `es`, `it`, `pt`, `yue` (Cantonese) or `cmn` (Mandarin). The model decides what each one means: see [below](#what-each-language-value-means) |
| `load.codec_runtime` | `--codec-runtime` | the fastest that loads | the runtime the codec decoder runs on ([#583](https://github.com/dandelion-love/ggtts/issues/583)). Unset ([#800](https://github.com/dandelion-love/ggtts/issues/800)), it is the fastest that loads: with `load.codec_litert` given and a CPU talker, `litert-gpu-fp16`, then `litert-gpu`, then `ggml`, each tried when the one before fails to load (`litert-cpu` only when named, [#818](https://github.com/dandelion-love/ggtts/issues/818)); without a LiteRT file, `ggml`. On Android builds with LiteRT the default model's codec brings its LiteRT export as `load.codec_litert` when none is given, so an unset runtime decodes there on the GPU. That holds only where the process can load an OpenCL driver (`libOpenCL.so`, `libOpenCL-pixel.so` or `libOpenCL-car.so`; an app must declare it with `<uses-native-library>`). Without one, LiteRT's GPU would run on OpenGL, which is unchecked against ggml and whose memory grew over a long read until the app was killed. So an unset or `auto` runtime decodes with `ggml`, with a load notice saying why, and a named GPU runtime is used with a warning ([#853](https://github.com/dandelion-love/ggtts/issues/853)). The check only asks whether a driver library opens: a stub `libOpenCL.so`, or a driver whose context creation fails, still lets LiteRT fall back to OpenGL, and this rule does not catch that. The engine's `backend` (in the capabilities statement and every record) names the one that loaded, for example `ggml-cpu+litert-gpu-fp16`. A runtime named here is used or refused, never swapped, except for a chunk longer than a LiteRT file holds (below). The values: `ggml`, ggtts's own; `litert-cpu`, Google's LiteRT on the CPU, in builds with the `litert` feature (capabilities list it), from the file `load.codec_litert` names. A file with stateful blocks carries the earlier context across blocks; a whole-window file pads a chunk to the smallest window that holds it. A chunk longer than a whole-window-only file decodes on ggml's decoder instead, loaded the first time one comes and kept, with one `tracing` warning (target `ggtts`, event `long_chunk_fallback`) ([#869](https://github.com/dandelion-love/ggtts/issues/869)); windows of the file's size would not match, since the codec reaches back about 45 s. It decodes through ggml's carried stream, 12 frames at a time with every earlier frame's context kept, so its memory stays flat in the chunk's length (a 416-frame chunk peaked at 0.50 GB resident on a desktop CPU, against 2.73 GB decoded in one graph, which ran a Galaxy Z Fold5 out of memory). Its samples differ from a one-graph ggml decode by at most 670 in 32,767 on two real 410- and 416-frame chunks (4 to 5 on average), from the attention's reduction length. On the Fold5 it is slow: a story chunked at `render.chunk_ceiling` 120 gave first audio after 121 s (the stateful decoder in [#820](https://github.com/dandelion-love/ggtts/issues/820) moves these chunks to the GPU). Never exact (fp16 weights; parity `unmeasured`). `litert-gpu`, LiteRT on the GPU at fp32 precision ([#758](https://github.com/dandelion-love/ggtts/issues/758)), from the same file, which must be exported with the GPU fixes (`codec_export_shared.py` marks it with a `gpufix1` signature; without it LiteRT 2.4.1's GPU decodes wrong with no error, [#747](https://github.com/dandelion-love/ggtts/issues/747)); it needs LiteRT's GPU accelerator `libLiteRtClGlAccelerator.so` beside `libLiteRt.so`, and is refused at load when no GPU accelerator registers, never run on the CPU alone; the CPU runs only the ops the GPU delegate cannot (the codebook lookup and the weights' dequantize, about 170 of each decode size's 1,160). `litert-gpu-fp16`, the same GPU decode at fp16 precision ([#759](https://github.com/dandelion-love/ggtts/issues/759)): the first an unset runtime tries, never what `litert-gpu` runs, with the same file, library and refusals as `litert-gpu`. On a Galaxy Z Fold5 it took about 119 ms per second of audio against fp32's 262, with about half the GPU memory. Its output is measurably different from fp32's (log-mel L1 about 10x the distance between two equivalent decoders, with no rise in ASR errors; `docs/android/knowledge/research/litert-gpu-fp16-decode.md`), and a blind A/B listen of the earlier whole-window decoder heard no difference on 6 of 6 pairs (6 pairs, one voice, one phone GPU, Adreno 740). For the stateful decoder, the owner found one FP16 clip acceptable in an informal unblinded check; broader quality and other GPUs remain unmeasured. Named, a missing library or file is an error naming the option, never a fallback to ggml. VoxCPM2 ([#1232](https://github.com/dandelion-love/ggtts/issues/1232)): the runtime its audio decoder runs on, from its stateful export (`scripts/litert/voxcpm_vae_export.py`) given as `load.codec_litert`, with the same values and the same rule: unset, `litert-gpu-fp16`, then `litert-gpu`, then `ggml`, and `litert-cpu` only when named. Before a LiteRT decoder is used it decodes three fixed blocks beside the ggml decoder and must come within 1e-2 of it on every sample; one that does not is passed over when unset and refused when named. The engine's `backend` names the decoder's runtime when it is not ggml, for example `ggml-cpu+litert-gpu-fp16`, as for Qwen3-TTS. VoxCPM2's flow head follows the same runtime when its export (`scripts/litert/voxcpm_flow_export.py`) is given as `load.file` `flow_litert=PATH` ([#1236](https://github.com/dandelion-love/ggtts/issues/1236)): it is chosen apart from the decoder by the same rule, must answer fixed inputs for one row and four within 1e-1 of the ggml flow head before it is used (set between the largest correct export's distance, 2.05e-2 on a Galaxy Z Fold3, and the smallest planted fault's, 0.77), and is named in `backend` as `+flow-<runtime>`. Given only the flow head's file, a named LiteRT runtime is the flow head's and the decoder stays on ggml. The export must come from the model's own flow weights: the f16 export against the 4-bit release answers 0.54 from its ggml flow head and is refused at load. |
| `load.codec_litert` | `--codec-litert` | none; on Android builds with LiteRT, the default model's export when the codec is the release's | A LiteRT codec decoder file. Whole-window signatures `t<N>` decode N frames, while an optional `b<N>` signature carries context between blocks, including longer chunks. The default Android export contains a stateful `b16` signature; it is downloaded and verified like the model files. A file without a stateful signature falls back to ggml for chunks longer than its largest whole window. The selected LiteRT runtime must be built and available; `load.codec` still names the codec GGUF. A file explicitly given by the caller is used instead of the default. VoxCPM2: its audio decoder's stateful export, with a `b<N>` signature for each block size (`scripts/litert/voxcpm_vae_export.py` writes `b4` and `b16`); there is no default file. |
| `load.file` | `--file ROLE=PATH` (repeatable) | none | a model file by its role in the engine ([file roles](model-downloads.md#file-roles-what-each-engine-is-loaded-from)), for a role that no option of its own names. `load.model`, `load.codec` and `load.voice` give an engine's first three roles in order. A role the engine does not have is refused, naming the engine's roles |

They are load options because the engine reads them when it opens: to compare settings, load once per setting. The
reference CLI has no sub-talker settings (its code predictor samples with the talker's temperature, top-k and top-p,
and no repetition penalty), so the `subtalker_*` keys are ggtts's own.

Each of these options names the **capability key** it needs (`Descriptor::needs`, written to the schema as
`x-ggtts-needs`), and an engine declares the keys it has (`Capabilities::has`). An engine without an option's key
refuses the option given, under the option's own schema key, and the message names the engines that have it, read
from the engine registry:

| Capability key | Options | Qwen3-TTS | Kitten-TTS 2 | VoxCPM | fake | fake-latent |
|---|---|---|---|---|---|---|
| `sampler.tokens` | `load.top_k`, `load.top_p`, `load.repetition_penalty` | yes | no | no | no | no |
| `sampler.temperature` | `load.temperature` | yes | no | yes | no | no |
| `sampler.subtalker` | the seven `load.subtalker_*` options | yes | no | no | no | no |
| `language` | `load.language`, `render.read_language` | yes | no | no | no | yes |
| `length_cap` | `load.max_frames`, `load.max_audio_s` | yes | no | yes | no | yes |
| `codec_runtime` | `load.codec_runtime`, `load.codec_litert` | yes | no | yes | no | no |
| `decoder_threads` | `load.decoder_threads` | yes | no | yes | no | no |
| `threadpool` | `load.cpu_threadpool` | yes | no | yes | no | no |
| `flow` | `load.flow_steps`, `load.flow_guidance` | no | no | yes | no | yes |
| `instruction` | `render.instruction` | some checkpoints | no | VoxCPM2 | no | no |
| `steering` | `render.steer` | yes | no | no | no | no |
| `speakers` | `load.speaker` | yes | no | no | no | no |
| `full_head` | `load.kitten_full_head` | no | yes | no | no | no |

So an engine that takes a temperature and a length cap and no token sampler says exactly that, and
`load.top_k` on it is refused while `load.temperature` is not.

An engine with the `flow` key also declares the steps and guidance scales it takes and the model's own
(`Capabilities::flow`, the capability statement's `flow`). A value outside that range is refused under the option's
key before anything loads. VoxCPM declares `flow` (2 to 100 steps, guidance 1 to 10): Qwen3-TTS has no flow, and
Kitten-TTS 2's decoder solves a fixed two-step flow, which is not a setting. The latent test engine declares it too, so every front
end's handling of the two options is tested. The C ABI, Python (`options=`) and Kotlin
(`options`) take them in a load document, and the Android app through the Kotlin binding.
`crates/ggtts-qwen3-tts/scripts/sampler_parity.sh` checks each against the reference CLI on CPU.

### What each language value means

`load.language` names the language of every read, and `render.read_language` that of one read. Both take the same
values, and the loaded model decides which row of its own table answers one. The file's table wins
(`qwen3-tts.codec.language_names` and `language_ids`). A name the file lacks keeps the built-in row it has always had.
It is refused when the file gives that row to another language of this option. If the file gives the row to a name ggtts
does not know, ggtts does not notice, and uses the row. `yue` (Cantonese) and `cmn` (Mandarin) have no built-in row.

Most files name only `chinese`, and that does not say which Chinese the model speaks. So `yue` and `cmn` are answered
only by a file that declares them, or by a release whose language ggtts knows. ggtts never answers one with another
model's Chinese: it refuses, and the message says why and what to use instead.

| Value | `hk-cantonese-1.7b` | `hk-cantonese-1.7b-q8` | `hk-cantonese-1.7b-v0.0.5` | `hk-cantonese-1.7b-v0.0.5-q8` | `hk-cantonese-0.6b` | a file ggtts does not know |
|---|---|---|---|---|---|---|
| unset | Cantonese | Cantonese | Cantonese | Cantonese | Cantonese | its Chinese |
| `zh` | Cantonese | Cantonese | Cantonese | Cantonese | Cantonese | its Chinese |
| `yue` | Cantonese | Cantonese | Cantonese | Cantonese | Cantonese | refused |
| `cmn` | Mandarin | Mandarin | refused | refused | refused | refused |
| `auto` | no language named | no language named | no language named | no language named | no language named | no language named |
| `en` | English | English | English | English | English | English |
| `ru` | Russian | Russian | Russian | Russian | Russian | Russian |
| `ja` | Japanese | Japanese | Japanese | Japanese | Japanese | Japanese |
| `ko` | Korean | Korean | Korean | Korean | Korean | Korean |
| `de` | German | German | German | German | German | German |
| `fr` | French | French | French | French | French | French |
| `es` | Spanish | Spanish | Spanish | Spanish | Spanish | Spanish |
| `it` | Italian | Italian | Italian | Italian | Italian | Italian |
| `pt` | Portuguese | Portuguese | Portuguese | Portuguese | Portuguese | Portuguese |

* The last column is a Qwen3-TTS file that declares neither `yue` nor `cmn`. A file that declares one of them speaks it
  with no new version of ggtts.
* On each of these releases, `yue`, `zh` and an unset option ask for the same row and draw the same tokens.
* `cmn` is on the 1.7B from v0.0.6. The [model card](https://huggingface.co/jmtl/hk-cantonese-cc0-qwen3-tts-GGUF) says how
  its languages were checked.
* A release is recognised by its content, not its name. A copy under another name counts, and a converted or
  re-quantised copy does not. A file given as a path is read whole once, the first time a load asks for `yue`, and the
  answer is remembered.
* `auto` names no language to the model, which goes by the text alone.
* The other languages are the ones the release's file declares. ggtts does not say how well a release speaks them.
* A name with a region, such as `zh-HK`, is not a value of this option.
* A file may also declare a language this option has no value for, such as a dialect. It cannot be asked for, and the
  lists below and the reader's list leave it out.
* `hk-cantonese-kitten-tq1`, `voxcpm2-2b-q4k` and `voxcpm-1.5-0.8b-q4k` take no language, so they refuse the option.

A front end reads the same answers instead of repeating this table: the reader's **Reading language** list is made from
them. The capability statement of a loaded engine and each release in the model catalogue carry four keys:

| Key | What it holds |
|---|---|
| `languages` | the languages the model speaks: `code`, `id` (its row), `names` (as the file spells them), `asked_as` (every value that asks for it) and `default` (true for the one an unset `load.language` means; an unset `render.read_language` is the language of the load, which this list does not mark) |
| `languages_missing` | the values it refuses, each with its reason (`why`) |
| `languages_unchecked` | values the model may have. ggtts has not compared the file with the release of the same size yet, because that reads the whole file, and does it when `load.language` first asks for the value. Offer these: asking gives the language or the reason. `render.read_language` does not compare, so it refuses them |
| `languages_defect` | why the file's table was not used, or null. A table that is malformed (its two lists differ in length, it has more names than the model has rows, a row is out of range, a name appears twice with two rows) is ignored as a whole, and the built-in rows answer. A language that the table puts on a row other than its built-in one is refused |

A render with a refused `load.language` stops before the model's weights are read, and before a named or default release
is downloaded. A refused `render.read_language` stops that read before anything is drawn, and the model stays loaded.
`ggtts-render` loads a model for one read, so it refuses that too before a named or default release is downloaded. A
render refused for either leaves the audio, trace and codes files of an earlier one as they were.

### What a reference clip must come with

An engine that clones a voice from a recorded clip (`load.voice`) declares what the clip must come with
(`Capabilities::reference`, the capability statement's `reference`; `null` on an engine that takes no clip):

| Field | Meaning | Qwen3-TTS | VoxCPM2 | VoxCPM 1.5 |
| --- | --- | --- | --- | --- |
| `transcript` | whether what is said in the clip must be given: `required`, or `optional` where a clip alone is also taken | `required` | `optional` | `required` |
| `sample_rate` | the rate the engine reads a clip at; a recorder records at it, and a clip at another rate is resampled | 24000 | 16000 | 44100 |

VoxCPM states its rate once a model is loaded, since its two versions differ (`null` before). A front end reads
these and does not name an engine: the Android app records a new reference at the loaded engine's rate, and at
24000 when none is stated.

## Seed keys

Three keys, three meanings; no key means two things.

| Key | What it is | Spelled |
|---|---|---|
| `render.seed` | the sampler seed of a one-chunk plan only: one chunk, one draw, kept whole | `ggtts-render --text --seed`, and `render.seed` in every binding's render document |
| `render.seed_salt` | the story seed derivation's salt, appended to every chunk's seed key | the `seed` argument of every binding's render |
| `book.seed_root` | a book's root, from which every chunk's seed is derived | `ggtts-book --seed-root` |

`render.seed_salt` is the **read's seed**
([#1307](https://github.com/dandelion-love/ggtts/issues/1307)): one value for the whole plan, from which every chunk's
seed is derived as above, so the same salt, text, model and settings give the same chunk seeds on every front end. The
Flutter reader writes a read seed `N` as the salt `"N"` (`readSeedSalt`); unset keeps the seeds earlier reads used. Its
**Try another voice** and **Keep this voice** choose and keep that seed ([#1308](https://github.com/dandelion-love/ggtts/issues/1308)); a kept
voice stores the seed with the story id every binding render uses (`ggtts-binding`), since a chunk's seed depends on both.
A book derives its seeds from `book.seed_root` and refuses `render.seed_salt`, so the reader's audiobook export reads with
the default seeds.
`crates/ggtts-core/tests/read_seed.rs` holds the derivation.

A one-chunk render at an exact seed is built in one place, `ggtts_core::pipeline::exact`, which `ggtts-render --text`
and every binding's render document use, so the same text, seed, model and settings give the same samples on each.

## Refusals

`from_args`, `from_json`, `from_render_json` and `from_env` refuse, with a `Refusal { key, message }` whose `key` is the
schema name (`section.name`; an unknown flag by its spelling; `$` for a document that is not a JSON object):

* an unknown section, key or flag;
* a value of the wrong type or out of range (`"threads": "four"`, `"trace_level": 3`, a `--steer-scale` of `NaN`);
* an option given without the one it needs (`stream_raw` without `stream`, `trace_level` without `trace`,
  `steer_scale` or `steer_layers` without `steer`);
* a `version` other than 1;
* a load option in a render document.

## The environment rule

An environment variable is a spelling of an option, like a flag: `GGTTS_LOG_LEVEL` (`observe.log_level`),
`GGTTS_LOG_FORMAT` (`observe.log_format`), `GGTTS_CACHE_DIR` (`load.cache_dir`) and `GGTTS_KITTEN_FULL_HEAD`
(`load.kitten_full_head`) are columns of the table, read by `Options::from_env`.

Every value the parsers set is marked with where it came from: a flag, a document or the environment.
`Options::layer` lays one value on another, so `from_env(..)?.layer(from_args(..)?)` is the environment with every
flag winning over it.

For an option the engine does not have (`Options::apply_engine_rule`):

* a value given **as a flag or in a document** is a request for this render, so it is refused;
* a value that comes **only from the environment** is ambient (exported in a shell, or set for another engine), so it
  is ignored, one warning line names the variable, and the record lists it under `ignored`.

Which options an engine has is its capability statement (`Capabilities`), which `options::check` reads. For
example `load.kitten_full_head` (`--kitten-full-head`, `GGTTS_KITTEN_FULL_HEAD`) is a Kitten-TTS 2 switch: with
`GGTTS_KITTEN_FULL_HEAD=1` exported, a qwen3-tts or fake render goes ahead with one warning and lists it as ignored,
while `--kitten-full-head` on those engines is refused. The bindings take no option for it; their Kitten-TTS 2 engine
reads `GGTTS_KITTEN_FULL_HEAD=1` from the environment itself.

## RenderOptions and the record

`Options::render_options(&profile)` fills the pipeline's `RenderOptions` from the render section: `redraw`, `seed_salt`,
`edge_s`, `measure_timings` (also on when a timing report is asked for), `instruction`, `steer`, `read_language` and
`scheduler`, with the profile's defaults where the section leaves them unset. With nothing set it is
`RenderOptions::for_profile`. A steering file is read first, with `Options::read_steering`.

`options::record(&options, &engine_info)` is the provenance record: the engine, backend and parity; the instruction
(when not empty) and the steering record (`sha256`, `layers`, `scale`), as `ggtts-render`'s trace header and reports
write them; the read's language when one is given (`read_language`); the seed keys given; the speaker given;
`kitten_full_head` when it is on; `sampling`, the sampler settings, frame cap and language given (an object of the keys
given, by their name in the load section); the device; the trace level (0 when untraced); `scheduler`, the scheduler
that ran with its identity class (`{"name": "sequential", "identity": "exact"}`); and the environment values the engine
ignored. `options::reported(&record)` is the part the timing and duration reports and the trace header carry
(`options::REPORTED`: the instruction, the steering, the read's language, `kitten_full_head` and `sampling`), so they
are written from the record and cannot disagree with it. Of these, an instrument's inputs take only the instruction and
the steering.

## Variants and their identity class

A variant option chooses how a render is computed, not what it says: a scheduler, a component implementation, a thread
split, a weight format. Its row carries `variants` (`crates/ggtts-core/src/variants.rs`): every value with the
identity class it claims against the default, in the words `EngineInfo.parity` uses:

* `exact`: tokens and PCM byte-equal to the default;
* `distribution`: different draws, the same distribution;
* `unmeasured`: the numerics change, compared by SNR and held for a listening check.

The schema writes them as `x-ggtts-identity` on the property, an annotation added within `ggtts-options-1`: it changes
no document's validity, so no version bump. An option that is not a variant has no `variants` and no annotation.

The first is `render.scheduler`: type enum, default `auto` (exact), phase render, flag `--scheduler`, document
key `render.scheduler`. `sequential` (exact) runs each chunk's generation and decode before the next. `overlapped`
(exact, qwen3-tts and voxcpm, [#595](https://github.com/dandelion-love/ggtts/issues/595)) decodes chunk k on its own thread
while chunk k+1 generates, with the same tokens and samples; named, an engine that does not split refuses it. `auto`
(exact, every engine, [#800](https://github.com/dandelion-love/ggtts/issues/800)) runs `overlapped` where it runs and
`sequential` where a named `overlapped` would refuse: an engine that does not split, layer statistics, or `frame_all`.
`batched` (distribution, qwen3-tts and voxcpm, [#814](https://github.com/dandelion-love/ggtts/issues/814)) draws the first
chunk alone, then the following chunks through one batched pass of the engine's `batch_rows` rows
([#353](https://github.com/dandelion-love/ggtts/issues/353)) while the earlier ones decode on a worker thread, and
keeps them in order. A chunk the judge redraws is redrawn in a later pass, so on a live read forced to `batched` a redrawn chunk, and every chunk after it, waits for that pass before it plays. On qwen3-tts and voxcpm a chunk that stops hands its row to the next chunk
([#811](https://github.com/dandelion-love/ggtts/issues/811)), so every chunk after the first is one pass and no row
runs empty while a chunk waits; `GGTTS_BATCH_REFILL=0` draws batches of `batch_rows` instead, each as long as its
longest chunk. A chunk's tokens are the same either way. On a Galaxy Z Fold5 (1.7B q4_0 story, three alternating
rounds, same build) refilling cut generation from 86.6 to 54.8 s and RTF from 1.16 to 0.98 (medians), with identical
audio; more of the read's decoding then waits at the end (15 to 20 s against 2 s), which
[#818](https://github.com/dandelion-love/ggtts/issues/818) addresses. Each chunk keeps its own seed, but a batched row is summed in another order, so its tokens are
the same distribution as `sequential`'s, not the same draw. `auto` runs it only under a device profile that asks for it
(`android-gpu` and `android-cpu`, [#885](https://github.com/dandelion-love/ggtts/issues/885)), on a read of two or
more chunks with nothing that `batched` refuses; elsewhere `auto` is as above. Under `auto` a read that one pass holds
(at most `batch_rows` chunks) is drawn in that one pass, its first chunk included; a longer read draws its first chunk
alone, then the rest ([#971](https://github.com/dandelion-love/ggtts/issues/971)). Under such a profile the read is also
planned for the batch: each paragraph is chunked toward the read's length over the batch's four rows, never above the
story ceiling, never below the paragraph's longest clause or 8 characters, and the first paragraph opens at the last
clause mark within 12 characters. So a short line is split at its clause marks and drawn as one pass of several rows,
since one row of generation is slower than real time on a phone. A read the story ceiling already fills (the 243-character
story fixture) keeps the plan it had. A nonzero `render.first_chunk_ceiling` sets the opener instead; `render.chunk_ceiling`, a
scheduler other than `auto` or `batched`, steering, a trace, layer statistics and `frame_all` each turn this planning off. On a Galaxy Z Fold5 (story reads,
median of three) batched read the 1.7B q4_0 at RTF 1.13 against overlapped's 1.49, and the 0.6B q8_0 at 0.57
against 1.01. Its audio matched overlapped's byte for byte on 10 of 11 renders; on the eleventh (a 0.6B q4_0) one
chunk was a different draw, as the distribution class allows. A rejected chunk is redrawn
alone. Named, it refuses a trace, hooks, steering, layer statistics, `frame_all`, an engine that does not split or
does not batch, and a decoder that may not move threads.
The record names the scheduler that ran, never `auto`. Each front end:

* `ggtts-render` (`--story` and `--text`): carried, by flag or document;
* `ggtts-book`: carried, and recorded in each chapter's render identity when it is not exact;
* the C ABI: carried through the render document (`ggtts_render_opts`);
* Python: carried through the render document (`options=`);
* Kotlin: carried through the render document (`render(..., options =)`);
* the Android app: carried, by handing its document to the Kotlin binding.

An engine states the values it runs (`Capabilities::schedulers`, `schedulers` in the C ABI's statement). An unknown
value is refused by the parser and one the engine does not run by its capabilities, both under `render.scheduler` and
before anything is drawn, on every front end. The record names the one that ran: `"scheduler": {"name", "identity"}`.

Text in a script with spaces between words ([#1390](https://github.com/dandelion-love/ggtts/issues/1390)), such as
English, Russian or Korean, is never split inside a word, in a story, a book or a live read. It is split at the end of
a sentence, else at a clause mark, else at a space. Its pieces hold 8 letters for every 3 characters of the chunk
ceiling (Korean: one for one), up to what a ceiling of 45 gives: 120 letters. Text with any Chinese, Japanese or Thai
in it keeps the character ceiling, with a Latin word in it kept whole.

`render.first_chunk_ceiling` ([#863](https://github.com/dandelion-love/ggtts/issues/863)): type integer, default
unset (the model's profile, 0 for both engines, which is off), phase render, flag `--first-chunk-ceiling`. A story's
first chunk closes at the last clause mark within this many code points, and the rest of the first paragraph is
chunked at the chunk ceiling. A first clause longer than it, a one-chunk paragraph, or a value not under the chunk
ceiling leaves the plan as without it. Measured on a Galaxy Z Fold5 it is not the default: a story whose first
chunk is already short (a title line) gains nothing, and at an RTF above 1 a short first piece only moves the wait
to after it. `ggtts-book` and `ggtts-render --text` refuse it.

The second is `render.stream_unit` ([#626](https://github.com/dandelion-love/ggtts/issues/626)): type enum,
default `chunk` (exact), phase render, flag `--stream-unit`, document key `render.stream_unit`. `chunk` hands the
output each kept chunk, judged and trimmed, as every render always has. `frame` (qwen3-tts only, class unmeasured)
hands it the plan's first chunk as its frames are decoded by the carried-state frame decoder (or, where the codec
decoder carries no state, as the LiteRT decoder does not, by the exact prefix decoder), in blocks of about a
second, so on a raw stream first audio no longer waits for the whole first chunk (a levelled stream writes first
when its hold is full, by default 5 s of audio, so there `frame` gains only when the hold is short); that chunk is drawn once and not trimmed, and later
chunks stream by chunk (contract C6's frame clause in [render-pipeline.md](render-pipeline.md)). The opt-in
`frame_all` mode (qwen3-tts only, identity unmeasured) streams every chunk by frame, in sequential order over raw
PCM. Each chunk is drawn once, untrimmed and not redrawn; its frame pieces are provisional until completion.
Generated audio can differ from `chunk` and `frame`, and uninterrupted playback is not guaranteed. Legacy evidence
streams and non-streaming or levelled output refuse this mode. Each front end:

* `ggtts-render` (`--story` and `--text`): carried, by flag or document;
* `ggtts-book`: refused, as the stream options are (a book is written as one FLAC per chapter, not streamed);
* the C ABI, Python and Kotlin: carried through the render document;
* the Android app: carried, by handing its document to the Kotlin binding.

`auto` ([#1158](https://github.com/dandelion-love/ggtts/issues/1158)) leaves the choice between `chunk` and `frame`
to the planner, and runs on every engine. It picks `frame` only when all of these hold: the read goes to a raw stream
with no read progress; the engine and its loaded decoder stream by frame; the engine declares a cost model; and that
model predicts no silence longer than `render.max_gap_s`, at its rate and at 1.4 times its step times. Otherwise it
runs `chunk`. A read with a timing trace, a book, and a read returned whole run `chunk`. The record names `auto`, not
the unit it picked.

An engine states the units it runs (`Capabilities::stream_units`, `stream_units` in the C ABI's statement); Kitten-TTS 2
and the fake engine run `chunk` and `auto` only and refuse frame modes under `render.stream_unit` before anything is drawn,
as does a stream that carries evidence. The record names the unit that ran: `"stream_unit": {"name", "identity"}`.

`render.live_plan` ([#672](https://github.com/dandelion-love/ggtts/issues/672),
[#1003](https://github.com/dandelion-love/ggtts/issues/1003)): type bool; unset is on; phase render, flags
`--live-plan` and `--no-live-plan`, document key `render.live_plan`. When on, a read heard as it is made (handed to a sink, or
`--stream`) and able to batch is planned against the engine's cost model (`Profile::stream_rate`) rather than balanced:
pieces sized so queued audio covers the predicted wait for the next, its first chunks drawn alone where that is predicted
to help. It is on by default since a Galaxy Z Fold5 round with holds (`render.pause_holds`): from 60 characters up the
median silence after first audio fell from 1.0 to 13.2 s to 0.04 to 3.2 s, and first audio up to 30 characters stayed
within 1 s of the balanced plan ([cost-model.md](android/knowledge/research/cost-model.md)). Off
(`--no-live-plan`), a live read keeps the balanced plan, as a file does. A read written whole ignores it, so offline
output is unchanged. Front ends: `ggtts-render` (`--story` and `--text`, where one chunk leaves nothing to plan), the C ABI,
Python, Kotlin and the Android app carry it through the render document; `ggtts-book` refuses it with the other chunking
options; the Kitten parity tool refuses it.

`render.pause_holds` ([#1003](https://github.com/dandelion-love/ggtts/issues/1003)): type bool; unset is on wherever
`render.live_plan` is on; phase render, flags `--pause-holds` and `--no-pause-holds`, document key
`render.pause_holds`; it has no effect when `render.live_plan` is false. With the live plan, the silence a streamed read cannot avoid is held
at the existing clause and sentence marks between its chunks, up to the model profile's cap at each
(`Profile::hold_clause_s` and `hold_sentence_s`: 0.4 s and 0.8 s for a batching Qwen3-TTS voice), and what the marks
cannot absorb is held before first audio, never as a gap inside a piece. The live plan chooses its chunks and its holds
together, and the holds are planned again as each piece arrives, from how early or late it came. Off, a live read leaves
an unavoidable wait as a gap. **It changes the chunk plan, not only the silence:** the live plan chooses its chunks
knowing each mark may hold, and may grow a chunk to arrive up to the hold at the mark before it, so the same text can be
cut differently with holds on and off (always at real clause marks). A read written whole (a file, a book) never holds, so its output is the same samples with
the option on or off. Front ends: as `render.live_plan`.

`render.anchor`: type bool; unset is on; phase render, flags `--anchor` and `--no-anchor`, document key
`render.anchor`. On an engine that clones a chunk from audio given with its request (capability `chunk_reference`:
VoxCPM2 loaded with no voice), the first chunk whose kept audio is at least 1 s long sets the read's voice, and every
later chunk is cloned from that chunk's first 10 s, so a long read keeps one narrator instead of a new voice a chunk.
A shorter first chunk (a chapter title, say), or one whose kept draw is judged silent, is kept as it is and the next
chunk is tried. The chunks up to the one that
sets the voice are drawn in order, so no chunk is generated before the audio it is cloned from: `overlapped` and
`batched` start drawing ahead after it. With the option off, or on an engine without the capability (every engine with
speakers, VoxCPM 1.5, and VoxCPM2 loaded with a voice), each chunk is drawn as before. Front ends: as
`render.pause_holds`, and a book takes it too. A book keeps the narrator for the whole book: the first chunk long enough
sets it, it is stored in the work directory (`anchor.f32` and `anchor.json`) the moment it is set, and every later
chapter, and a resumed render, is cloned from it. A stored anchor is dropped, and set again, when the chunk that set it
is drawn again (a new plan, or a kill before that chunk was saved). A resume with `--no-anchor` starts a chapter again.
A book begun on another build starts over when resumed, because its render identity includes the ggtts build, so it
is anchored from its first chunk again. On the core API a read returns the anchor it used (`Read::anchor`,
and `render_kept_plan`'s result), hands it to `Observers::on_anchor` the moment a chunk sets it, and takes a given one
as `RenderOptions::anchor_clip`.

`render.anchor_clip` and `render.anchor_out` ([#1323](https://github.com/dandelion-love/ggtts/issues/1323)): type path;
unset is none; phase render, flags `--anchor-clip FILE` and `--anchor-out FILE`, document keys as named. They keep a
narrator across reads. `render.anchor_out` names a new file the read's anchor is written to, as mono 32-bit float WAV
holding its samples exactly, the moment a chunk sets it and before that chunk's audio is handed on; an existing file is
refused. `render.anchor_clip` names a clip (WAV or FLAC, read as every reference clip is) given to every chunk as the
read's anchor, so no new one is set and nothing is written to `render.anchor_out`. Where the read does not anchor (the
option off, or an engine without `chunk_reference`) neither does anything. A front end keeps a read's narrator by
naming `render.anchor_out` on the first read and giving that file as `render.anchor_clip` to the next: rendering
chapter 3 with `--anchor-out narrator.wav`, then chapter 1 with `--anchor-clip narrator.wav`, reads both with one
voice. Front ends: `ggtts-render` and every binding (C ABI, Kotlin, Python, and Dart through the C ABI) carry both in
the render document. A book refuses both: it keeps its anchor in its work directory.

`render.max_read_s` ([#1325](https://github.com/dandelion-love/ggtts/issues/1325)): type number, more than 0; unset
reads the whole text; phase render, flag `--max-read-s`, document key `render.max_read_s`. The longest the read's audio
may be, in seconds. The chunk that reaches it is cut there and is the read's last, and no later chunk is drawn, through
every scheduler; a cap that falls in the gap after a chunk ends the read in that gap. It is for a short preview of a
voice through a loaded model: `load.max_audio_s` caps one chunk's draw instead, and changing it reloads the model. A
capped read streams by chunk, so an explicit `render.stream_unit` of `frame` or `frame_all` is refused with it, and
`auto` settles on `chunk`. `ggtts-book` refuses it: a book renders whole chapters.

`render.read_language` ([#1391](https://github.com/dandelion-love/ggtts/issues/1391)): type enum, the values of
`load.language`; phase render, flag `--read-language`, document key `render.read_language`. The language of one read,
without loading the model again. [What each value means](#what-each-language-value-means) is the same as for
`load.language`, and it wins over `load.language` for that read. Unset is the language the model was loaded with,
whatever the read before it was in. A value the model does not have is refused under this key before anything is drawn,
and the model stays loaded for the next read. A read never compares a file given by path with a release, because that
reads the whole file. So such a file refuses `yue` for a read until it has been loaded once with `load.language` `yue`,
and takes `zh`. A model that is already loaded keeps refusing it; load it again. The option is recorded, when given, as
`read_language` in the trace header and the reports, and a replay of the trace reads in it. Front ends: `ggtts-render`
and every binding (C ABI, Kotlin, Python, and Dart through the C ABI) carry it, in the render document. A book refuses
it, in `ggtts-book` and in the C ABI's book export: a book is read in one language, which is `load.language`.

`render.max_gap_s`, `render.max_first_audio_s` and `render.rtf_tie`
([#1003](https://github.com/dandelion-love/ggtts/issues/1003)): type number, at least 0; unset is the model profile's
`Profile::objectives` (0.8 s, 10 s and 0.05 for every voice today); phase render, flags `--max-gap-s S`,
`--max-first-audio-s S` and `--rtf-tie F`, document keys as named. They need no `render.live_plan`, which is on unless
set false; they have no effect when it is false, or for a voice that does not batch (no live plan runs there). The live
plan picks its chunks and how many of its first chunks are drawn alone in this order:
1. **No long silence.** Only plans whose longest gap mid-read is at most `max_gap_s`, at the predicted rate and with
   steps 1.4 times as long, stay. Holds at marks within their caps are not gaps, nor is the wait before first audio. If
   none qualifies, the plans with the shortest longest gap at the slower rate stay. This fallback ranks on the
   slow-rate gap only; the gap at the predicted rate is not compared.
2. **The start ceiling.** Plans predicted to start after `max_first_audio_s` are dropped; if that drops them all, the
   earliest is taken.
3. **The lowest RTF.** Plans within `rtf_tie` (a fraction) of the lowest predicted RTF count as tied. The 5% default
   is the cost model's resolution, not the phone's run-to-run spread, which is about 15%; the research note below says
   why, and what a 15% tie would change.
4. **The earliest first audio** among the tied.

No earlier start or lower RTF ever buys a long gap. Plans are cut only at real clause marks. Why this order and these
defaults: [what a listener minds in a live read](android/knowledge/research/live-playback-ux.md). With holds on, the
marks and a hold before first audio absorb what a plan cannot cover, so in practice the ceiling bounds the start and RTF
decides the rest. On a Galaxy Z Fold5, drawing a 25 or 30-character read in one pass gave RTF 0.83 and 0.96, against
1.14 and 1.11 with its first chunk drawn alone. `--rtf-tie 100` makes every RTF a tie, so the plan takes the earliest
start without a long gap. A read written whole ignores all three. Front ends: as `render.live_plan`.

`render.batch_decode` ([#977](https://github.com/dandelion-love/ggtts/issues/977)): type enum `auto`, `whole`,
`carried`; unset is `auto`; phase render, flag `--batch-decode`, document key `render.batch_decode`. It says how the
batched scheduler decodes its chunks: `whole` each at once when it stops, `carried` block by block through the decoder's
carried-state signature as it is generated (qwen3-tts on LiteRT, and voxcpm, a patch a block), `auto` carried where the
decoder can. Other schedulers
decode whole. Front ends: `ggtts-render`, the C ABI, Python, Kotlin and the Android app carry it as they carry
`render.scheduler`; `ggtts-book` refuses it (a book decodes whole, so a resumed chapter draws the same samples); the
Kitten parity tool refuses it with the scheduler. See [render-pipeline.md](render-pipeline.md).

The test-only `plant` feature adds one planted scheduler, which the tests select as data; it is never in the table or
the schema. `GGTTS_CPU_VARIANT` is not a variant option: it is machine configuration
([architecture-direction.md](architecture-direction.md#environment-variables)).
