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

## The decoder

**The VAE decoder (`src/vae.rs`).** Latent frames in, audio out. It is a stack of causal convolutions: a 7-tap
depthwise convolution and a 1×1 convolution on the way in, then one block for each upsampling rate (a transposed
convolution of twice its stride, then three residual units at dilations 1, 3 and 9), then a 7-tap convolution to one
channel and a `tanh`. Between them is the snake activation, `x + sin²(αx) / α`. VoxCPM2 adds a scale and a bias for
each block, chosen by the output sample rate. Every size is read from the file; the stride of each transposed
convolution is half its kernel.

**It is causal, and that is the whole streaming contract.** Every convolution pads on the left only, so a sample
never depends on a later frame. What a block of frames needs from the past is fixed: for each wide convolution the
last `6 × dilation` columns of its input, and for each transposed convolution the half of its last input frame that
lands in the next frame's output. That is the carried state (1.4 MB for VoxCPM 1.5, 2.5 MB for VoxCPM2), handed
back by one block and given to the next. The engine declares it as `DecodeContract::carried(patch, rate)`: blocks
of one patch, no lookahead, no warm-up, and a decoder that shares the generator's thread.

A chunk decoded whole is the same code run over blocks of 16 frames from an empty state, so decoding whole and
decoding as the frames arrive are one path.

**How the graph is built.** A depthwise convolution is seven shifted multiply-adds over the carried columns and the
new ones; a 1×1 convolution is a matrix product, at whatever type the file stores it. A transposed convolution of
kernel `2 × stride` is split at load into two matrices, the half of each input frame that lands in its own output
frame and the half that lands in the next, so each is one matrix product and the "next" half of the last frame is
the state. ggml's own transposed convolution is not used: it has no carried form.

**Checked against the reference.** `tools/dump_decode.py` runs the reference decoder on a patch-aligned latent
sequence from the committed generator fixtures and writes the audio (`fixtures/decode/`). `tests/decode.rs`, given a
model file in `GGTTS_VOXCPM_MODEL`, holds:

| | VoxCPM 1.5, 32-bit floats | VoxCPM2, 16-bit floats |
|---|---|---|
| Worst sample difference from the reference, short text | 1.2e-6 | 1.9e-3 |
| The same, longest text | 2.6e-6 | 9.2e-4 |
| Tolerance | 1e-4 | 5e-3 |
| In blocks of 1, 4 and all frames against whole | the same bits | the same bits |
| Largest step in the first 5 ms against the largest later | 3.8e-5 against 0.14 | 6.1e-3 against 0.35 |
| Decode time against the audio's length | 0.14 | 0.16 |

Samples are in -1 to 1. The tolerance is stated by what the file stores: 1e-4 when every decoder tensor is a 32-bit
float (forty times the worst measured), and 5e-3 when any is a 16-bit float, where the rounding of the weights
themselves is what is measured (two and a half times the worst). A quantised file (Q4_K, Q8_0) stores the
decoder's 1×1 matrices quantised and has no reference to equal; it differs from the reference by about 0.1 at its
worst sample, and how that sounds is a listening question. The test says which case it ran.

**No click at the start of a chunk.** A chunk starts from an empty state, which is what the reference does, so the
check is on the audio: the largest step between samples in the first 5 ms, counting the step up from silence, is
not above the largest step later in the same clip. It is under a twentieth of it on both models. So no warm-up
frames are declared and none are generated.

**Refusals.** The decoder loads beside a generator and is given its version: a file whose decoder is the other
version's is refused naming both, and so is one whose decoder reads a different latent width than the generator
writes. Frames of another width, codec tokens, a block longer than a patch and a block with no state behind it are
each refused naming what was expected and what arrived.

**On synthetic models.** With no model file, `tests/decode.rs` builds a tiny decoder of each version and holds it to
a plain re-statement of the arithmetic (worst difference under 1e-5), in blocks of 1, 2, 5 and all frames (the same
bits), and to the refusals above.

## The decoder as a LiteRT graph

A first step towards decoding on a phone GPU: VoxCPM2's decoder exported as a LiteRT file and checked on a desktop
CPU. Nothing in the engine loads it yet, and nothing here was run on a phone or a GPU.

`scripts/litert/voxcpm_vae_export.py` writes the file from the published `audiovae.pth` (377 MB, held to its
sha256). Each signature `b<frames>` takes a block of latent frames and the decoder's state and returns the block's
audio and the next state: 26 state tensors, 161,856 values, in the order `Vae::state_shape` lists them. A state
of zeros starts a chunk. The default file has `b4` and `b16` over one set of weights.

| File | Size | Weights |
|---|---|---|
| `voxcpm2_vae_fp32.tflite` | 183 MB | 32-bit |
| `voxcpm2_vae_fp16.tflite` (`--fp16`) | 92 MB | 16-bit |

`scripts/litert/voxcpm_vae_parity.py` runs a file on the CPU and compares its audio with this crate's decoder
(`examples/voxcpm_decode.rs`) on the same latent frames. Measured on the 24 texts of the size fixture
(`crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json`, 325 s of audio, latent frames from `voxcpm_generate` on
`voxcpm2-q4_k.gguf`), against this crate's decoder reading `voxcpm2-f16.gguf`. A distance is the largest sample
difference (samples are in -1..1) and the signal-to-difference ratio:

| Compared with the CPU decoder on the f16 file | Worst line | Median line |
|---|---|---|
| The CPU decoder at blocks of 4 against blocks of 16 (the no-op floor) | 0, identical | identical |
| The fp32 graph, `b16` and `b4` | 1.6e-3, 61.8 dB | 63.0 dB |
| The fp16 graph, `b16` and `b4` | 1.3e-3, 63.9 dB | 64.7 dB |
| The CPU decoder on `voxcpm2-q4_k.gguf` | 0.18, 21.9 dB | 23.6 dB |

- In PyTorch the exported module, block by block, is within 1e-7 of the model's own whole decode, and the fp32
  graph is within 9e-7 of PyTorch (two lines). So the graphs' distance in the table is the f16 file's rounding of
  the reference, which is why the fp16 graph sits closer than the fp32 one.
- The script's check can fail: with the graph's audio shifted by one sample (`--plant`), all 24 lines exceed the
  allowed difference of 2e-3 (worst line 17 dB).
- **The last row is a finding about the 4-bit file, not about the graph.** That file stores the decoder's weights at
  4 bits too, and its audio is about 24 dB from the unquantized decoder's on the same latent frames. Whether that
  is audible has not been judged by anyone.

Not done: loading the graph in the engine and its fallback; any run on a phone GPU, where the GPU delegate may not
take every operation (the snake activation's sine, the transposed convolutions); memory; a listen.

## The decoder of a quantized file

A VoxCPM model file quantized as a whole has its decoder's weights quantized with the rest. On the released 4-bit
VoxCPM2 file that puts the audio 21.9 to 26.0 dB (median 23.6 dB, 24 lines of the size fixture, 325 s) from what the
decoder at 16-bit weights gives for the same latent frames. No listener has judged whether that is audible.

So the decoder can be read from a second file. The engine's registry row has a role for it: `vae`, given by
`load.codec` (`--codec`), optional. It is any VoxCPM GGUF of the same version; only its decoder tensors are read,
so it may be a whole model file or a file that holds the decoder alone. `VoxCpm::open_with` takes it, and the
loader's two entry points and `ggtts-render` pass it.

`scripts/voxcpm_decoder_file.py MODEL.gguf DECODER.gguf --check` writes the decoder alone: the model file's keys and
its `audio_vae.decoder.*` tensors, bit for bit, read back and compared. From the 16-bit VoxCPM2 file that is 146
tensors and 94.7 MB. It refuses a model file whose decoder is quantized (9 of the 146 are, in the 4-bit file).

- The draw is unchanged: the generator, the flow head and a cloned voice's encoder all stay the model file's.
- A decoder of the other version is refused, naming both versions, since each version's latent frames are its own.
- A load records the file under `vae` beside the model, so a render's record of its files names both.
- Without the option nothing changes: the model file's decoder is used.

Checked on tiny models whose decoders differ and whose other tensors are equal
(`crates/ggtts-load/tests/voxcpm_decoder_file.rs`): through both entry points the frames are the model file's and
the audio is the second file's decoder's, sample for sample, from a whole second file and from a decoder alone.

Checked on the released files with `ggtts-render` (one 20-character line, 4.96 s): the 4-bit model with the
94.7 MB decoder file gives the same samples as with the whole 16-bit file as its decoder, and both are 21.4 dB from
the 4-bit file's own decoder. A VoxCPM 1.5 file given as VoxCPM2's decoder is refused, and so is the decoder file
given as the model.

Not done: a release that pins a decoder file, and the listen that says whether one is needed. Loading costs one
more file open and nothing else; the decoder's memory is the same wherever it is read from.

## The flow head as a LiteRT graph

The same first step for the flow head, which is most of a render's time. Checked on a desktop CPU only; nothing in
the engine loads it.

`scripts/litert/voxcpm_flow_export.py` writes the file from a model file whose flow weights are unquantized
(`voxcpm2-f16.gguf`; a quantized file is refused): 123 tensors, 212 million values. A signature is one evaluation
of the flow head for R rows, with the solver's steps and the guidance arithmetic left to the caller. The file has
both for each row count the engine draws, 1 and 4 (`BATCH_ROWS`):

| Signature | Takes | Gives |
|---|---|---|
| `r<R>g` | each row's noisy patch, previous patch and steering, and the time's embedding | each row's steered and unsteered velocity, from one pass of 2 R sequences |
| `r<R>` | the same | each row's steered velocity (guidance 1) |

The patches are R x 4 x 64, frame by frame; the steering R x 2 x 1024; the time's embedding 1 x 1024, which the
caller computes as `solver::time_embedding` does. A sequence is 11 positions, so its rotary table is a constant in
the file. Rows do not see each other, so fewer live rows than R are padded. The fp32 file is 840 MB and the fp16
file (`--fp16`) 420 MB.

The reference is the engine itself. `Model::trace_flow` keeps every call a render makes of its flow head, and
`examples/voxcpm_flow_trace.rs` writes them to a file, each with the steered velocity asked for again on its own.
`scripts/litert/voxcpm_flow_parity.py` runs each call through the graph. Measured on one fixture line (`hk-030-a`,
31 patches, 279 calls at 10 steps and guidance 2, velocities up to 7.1 in size), against the engine reading
`voxcpm2-f16.gguf`:

| Compared with the engine's answer | Worst call | Median call |
|---|---|---|
| The engine's steered velocity alone against in a pass of two (the no-op floor) | 0, identical | identical |
| The fp32 graph, steered | 5.0e-3, 59.2 dB | 69.3 dB |
| The fp32 graph, unsteered | 5.0e-3, 62.2 dB | 68.3 dB |
| The fp16 graph | the same to three figures (273 of 279 calls differ in a later digit) | |
| The fp16 graph, four calls of one time in one pass (`r4g`, 252 calls), each row against its own call | 5.0e-3, 59.2 dB | 68.2 dB |
| A whole patch made on the fp16 graph's own velocities (`--solve`, 31 patches up to 7.4 in size), against the engine's patch | 4.2e-2, 44.5 dB | 70.0 dB |

- The distance is rounding on the engine's side: ggml multiplies by 16-bit weights with the other operand rounded
  to 16 bits as well, and the graph does not. It is the same size as the decoder's (64 dB).
- The check can fail: given the noisy patch with its frames reversed (`--plant`), all 279 calls are refused, alone and
  four together (median -1 dB against the allowed difference of 1e-2).
- The patch line takes all 9 evaluations of a solve on the graph's own answers, so its difference is what a patch
  would carry. The script re-states the solve from `solver`, and first takes the engine's velocities through that
  re-statement: it lands within 1e-6 of the engine's own next value at every step, and a wrong `--steps` is
  refused.
- Not measured: how a patch's difference carries into the patches after it (they are read back by the language
  models), more than one line, and anything on a GPU at 16-bit precision.

## Which runtime a part runs on

`src/runtime.rs` holds the rule for where the decoder and the flow head run, ahead of there being a second place.
The engine's load goes through it today and always ends on the CPU, because ggml on the CPU is the only runtime
built.

- **Named** (`load.codec_runtime`'s names: `ggml`, `litert-gpu`, `litert-gpu-fp16`): the runtime is used or the
  load is refused, never swapped for another.
- **Not named:** `litert-gpu-fp16`, then `litert-gpu`, then `ggml`. A runtime that does not load, or loads and
  fails its load check, is passed over with a warning in the log saying why and what is tried next
  (`the voxcpm decoder: litert-gpu-fp16 is not used (...); falling back to litert-gpu`). The CPU's copy is not
  loaded when a faster one is used.
- **The load check** (`check_decoder`): the candidate decodes three fixed blocks one after another, as the CPU
  decoder does, and is refused when a block's audio is not finite, is the wrong length, or is further than
  `DECODER_TOLERANCE` (1e-2, provisional until a phone GPU is measured) from the CPU's. Three blocks, so a
  decoder that drops its carried state is caught on the second.

Checked with the probes planted to fail (`runtime`'s unit tests): no GPU runtime loads, and the CPU is chosen with
both reasons kept; a runtime fails its check and the next is taken; a named runtime that fails is refused and the
CPU is never loaded. On the real CPU decoder (`tests/decode.rs`), the check passes the decoder against itself at
a tolerance of zero and refuses a decoder that starts every block from nothing, at block 1.

Not done: a second runtime. No option row or capability changes until one exists, so `load.codec_runtime` still
lists `ggml` alone for this engine, and the flow head has no load check yet.

## The engine

**`src/engine.rs`** puts the two halves behind the traits the shared pipeline drives, as one family, `voxcpm`, for
both versions. One file is opened twice, on two CPU backends, so the decoder runs on its own thread while the
generator draws the next chunk (see "Every scheduler").

| A render may set | Key | How |
|---|---|---|
| Flow steps, 2 to 100 | `flow` | `--flow-steps`; unset is 10. The first interval is idle, so one step would return the starting noise. |
| Flow guidance, 1 to 10 | `flow` | `--flow-guidance`; unset is the file's own scale (2 in the released files). At exactly 1 the unsteered pass is skipped, which halves the flow's work |
| Temperature | `sampler.temperature` | `--temperature`; what each patch's starting noise is multiplied by; unset is 1 |
| Length cap | `length_cap` | `--max-frames` or `--max-audio-s`, rounded down to whole patches, never under one; unset is six patches a text token and ten more, the reference's ratio |
| Seed | every request's | the noise is drawn from it in a documented order (see the noise section), so the same seed is the same draw |
| Cancellation | asked of the engine | read before each patch |

It also takes a voice to clone (`--voice`, see "A cloned voice"). It declares nothing else: no style instruction, no
steering, no speakers and no tensor hooks, and a request for any of them is refused by name. The device is the CPU.

**The stop probability.** Each patch's step line carries the stop head's probability that the text has been spoken,
read before the patch is made, and the patch's norm.

**The registry row** names two file roles, `model` and the optional `voice`, and a default file. With no `--model`,
VoxCPM2's 4-bit file is downloaded once and verified (`voxcpm2-2b-q4k`, 1.52 GB); `--model voxcpm-1.5-0.8b-q4k`
names VoxCPM 1.5's (0.61 GB). Both are pinned to one commit of
[`bluryar/VoxCPM-GGUF`](https://huggingface.co/bluryar/VoxCPM-GGUF) by size and sha256
(`ggtts_models::VOXCPM2`, `VOXCPM_1_5`). A path is used as given.

## A cloned voice

**`src/reference.rs`** and `VoxCpm::open_in_voice` take a voice to clone as the engine's `voice` file (`--voice`,
`load.voice`), so every front end carries it with no option of its own.

| What is given | How the clip is used | VoxCPM2 | VoxCPM 1.5 |
|---|---|---|---|
| A clip (WAV or FLAC, any rate, 1 to 30 s) | a reference: its patches go before the text, between two marker tokens | yes | refused: it has no reference, and the message says to give the transcript |
| A record, `{"format": "ggtts-voxcpm-voice-v1", "clip": "me.wav", "transcript": "..."}` | a continuation: the transcript is read before each chunk's text and the clip's patches follow it, as audio already spoken | yes | yes |

A record may also say how its clip is used, with `"use"`: `"reference"`, `"continuation"` or `"both"`, as the
reference implementation allows (both is the `b01` parity fixture: the clip as a reference ahead of the text, and
again as a continuation after it). Without `"use"` the table above holds. A use the record or the model cannot
serve is refused when the engine opens, saying why:

| `"use"` | Needs | VoxCPM2 | VoxCPM 1.5 |
|---|---|---|---|
| `"reference"` | the clip | yes; a transcript given is not read | refused: it hears no reference |
| `"continuation"` | the clip and its transcript | yes | yes |
| `"both"` | the clip and its transcript | yes | refused: it hears no reference |

Which use a clip with a transcript gets by default is still continuation. Choosing it from a listen is the rest of
[#1209](https://github.com/dandelion-love/ggtts/issues/1209); to change it, change the default in `Voice::uses`.

**Prepared once.** The clip is resampled to the rate the encoder reads (16 kHz on VoxCPM2, 44.1 kHz on VoxCPM
1.5), padded to whole patches (at the front for a continuation, as the reference implementation pads it, and at
the end for a reference), and encoded by the VAE encoder. The patches are written beside the clip as
`<clip>.<clip hash>-<model hash>-<use>.voxcpm`: a JSON header line and little-endian floats. The model hash covers
the file's length and its first 4 MiB and last 1 MiB, so opening a model does not read gigabytes to name a cache
file. A clip used both ways has two such files, one per padding, and is encoded only for a file it lacks. A later load reads the file back when its header matches, and encodes again when it does not or the file is
damaged. A prepared file that cannot be written is not an error: the voice is encoded on each load.

**Refused, each with its reason:** a clip under 1 s or over 30 s, a file that is not WAV or FLAC, a record of
another format or with no clip, a clip with no transcript on VoxCPM 1.5, a model file with no encoder, and a chunk
whose text with the voice's positions does not fit the model.

**Primed once for a read.** At open the voice's patches are run through the local encoder once, and for a
reference the language models read its positions once and their state is kept (`Model::prime`,
`generator::Primed`). Every chunk then starts from a copy of that state. A continued clip follows each chunk's
text, so its positions are read again for every chunk, and only its local-encoder work is kept. The cap on a
chunk's length is counted from its own text, not from the transcript.

`tests/generate.rs` holds a primed draw to the same draw with the voice read afresh, on tiny models of both
versions and in a two-row batch: the same bits where nothing is kept, and within 3e-7 where the state is copied.

**Measured** with `examples/voxcpm_voice`, on the released VoxCPM2 q4_k file, six desktop CPU threads, beside
other work on the machine. The six voices are VoxCPM2's own, one seed each with no voice given, reading 7 to 10 s
of Cantonese; each was then cloned reading one other sentence.

| | A clip as a reference | A clip continued |
|---|---|---|
| Encoding a 7 to 10 s clip, first load | 1.4 to 2.3 s | 1.2 to 2.1 s |
| Reading it back, a later load (9.8 s clip) | 23 ms | |
| Priming, once a read | 0.7 to 1.6 s | 0.3 to 0.4 s |
| Positions kept of the voice's | all (46 to 63) | none (of 44 to 61) |
| A chunk's prefix, voice primed (median of 21 and of 18) | 0.45 s | 1.28 s |
| A chunk's prefix, voice read afresh | 1.34 s | 1.61 s |

So a reference costs a chunk nothing after the first, about 0.9 s a chunk saved here, and a continued clip costs
each chunk its positions and its transcript's.

**How like the clip.** Cosine similarity of ECAPA-TDNN speaker embeddings
([`speechbrain/spkrec-ecapa-voxceleb`](https://huggingface.co/speechbrain/spkrec-ecapa-voxceleb)), audio at 16
kHz, each cloned render against its own clip and against the five other clips:

| Voice | Reference: own clip | nearest other | Continuation: own clip | nearest other |
|---|---|---|---|---|
| 1 | 0.80 | 0.47 | 0.81 | 0.39 |
| 2 | 0.75 | 0.22 | 0.80 | 0.26 |
| 3 | 0.69 | 0.39 | 0.89 | 0.52 |
| 4 | 0.71 | 0.50 | 0.71 | 0.56 |
| 5 | 0.73 | 0.32 | 0.82 | 0.39 |
| 6 | 0.74 | 0.28 | 0.85 | 0.29 |
| Mean | 0.74 | | 0.81 | |

Every render is nearest its own clip, in both uses. The clips are 0.33 alike on average among themselves (0.55 at
most), and the same sentence rendered with no voice is 0.12 to 0.59 from them. This says the voice is carried. It
does not say how a clone sounds, which is a listening question, and these are the model's own voices: a recorded
person, a noisy room and a phone microphone are untested.

## Rendered through the shared pipeline

`tools/render_fixtures.sh GGTTS_RENDER MODEL OUT_DIR` renders the six parity texts (lines 1, 2, 3, 7, 13 and 25 of
`fixtures/tokens/texts.txt`) and a 235-character story (`crates/ggtts-qwen3-tts/fixtures/story/outing.txt`, eight
chunks) to FLAC with `ggtts-render --engine voxcpm`, seed 20261218, each with its trace, timing report and the
shipped instruments (`render-totals`, `draws`, `edge-trim`, `audio-levels`, `p-stop-early`, `render-timing`). The
story is rendered twice, chunk by chunk and frame by frame, each with its raw stream. The script writes every
command to `OUT_DIR/commands.txt`; `tools/render_summary.py OUT_DIR` prints a row a chunk.

Run on the Q4_K files of both models (2026-12-18, a desktop CPU, six threads):

| | VoxCPM 1.5 | VoxCPM2 |
|---|---|---|
| Renders that wrote audio | 8 of 8 | 8 of 8 |
| Draws, and how each stopped | 22, each at the stop head | 22, each at the stop head |
| Draws the judge rejected | 0 | 0 |
| Seconds of speech a character, Chinese first draws | 0.166 to 0.293 | 0.150 to 0.360 |
| The same, the English text | 0.387 | 0.356 |
| Engine time against the audio's length | 0.90 | 1.71 |
| Story: audio, and engine time | 53.5 s in 46.4 s | 48.0 s in 76.4 s |
| Story, first audio: chunk by chunk, then frame by frame | 8.1 s, 0.26 s | not timed, 0.60 s |
| Instruments | 5 ok on each render | 5 ok on each render |

These are counts and timings. Whether a render sounds right is a listening question and nothing here answers it.

Two limits, both the pipeline's and not this engine's. The `render-timing` instrument needs a stream (`--stream`)
to time first audio, and on a render made frame by frame it reports that it has no decode time for each draw, because
decoding is interleaved with generation there; the first-audio time is in the trace either way. And a stream handed
out as it is made is trimmed and joined as it goes, so its samples are not the chunked stream's (the story's two
streams differ by 20 ms in length); what is the same bits is the decoder, block by block against whole, as above.

## Every scheduler

The engine's halves are apart, each on its own CPU backend, and the decoder may run on another thread. So the
shared pipeline runs all of its schedulers on it, and `render.scheduler` `auto` picks `overlapped`.

**Several chunks in one pass.** `Model::generate_rows` draws up to `engine::BATCH_ROWS` (four) requests together.
The activations of every live row sit side by side in one matrix, `[hidden, positions * rows]`, so each product
with a weight matrix reads the weights once for all rows. What cannot be shared is done a row at a time on a view
of that matrix: attention, since each row has its own cache and its own position, and the rotary tables, which are
built once a position and reused. Under guidance the flow head runs two sequences a row, steered and unsteered, in
the same stack. A row that stops is told to the pipeline at once and its place goes to the next request, whose text
is read alone before it joins the following pass. Requests in one call share the flow's steps, guidance and
temperature; a call that mixes them is refused. A cancellation is read before each pass, so a batch stops within
one patch: the rows being drawn end as cancelled and the call returns nothing for them.

**A row is the solo draw.** Nothing one row computes reads another row's values, so a request drawn in a batch is
the request drawn alone with the same noise. `examples/voxcpm_rows.rs` checks it on a model file: four texts, 16
patches each, at one, two and four rows. On both Q4_K files the largest difference of any latent from the solo
draw was exactly 0. `tests/generate.rs` holds the same on the tiny models, with refill and with rows of unequal
length, to 1e-5.

**What a row costs.** The same run times a pass, by part (2026-12-18, a desktop CPU, six threads, ten flow steps at
guidance 2):

| Model | Rows | Flow head, a pass (ms) | a row | Language models, a pass (ms) | a row | Local encoder, a pass (ms) | a row | Four texts (s) |
|---|---|---|---|---|---|---|---|---|
| VoxCPM 1.5 | 1 | 97.3 | 97.3 | 7.3 | 7.3 | 3.6 | 3.6 | 7.16 |
| VoxCPM 1.5 | 2 | 192.2 | 96.1 | 9.9 | 4.9 | 6.8 | 3.4 | 6.94 |
| VoxCPM 1.5 | 4 | 383.7 | 95.9 | 16.1 | 4.0 | 12.7 | 3.2 | 6.88 |
| VoxCPM2 | 1 | 206.0 | 206.0 | 21.6 | 21.6 | 6.3 | 6.3 | 15.79 |
| VoxCPM2 | 2 | 399.0 | 199.5 | 26.8 | 13.4 | 11.3 | 5.6 | 14.80 |
| VoxCPM2 | 4 | 776.7 | 194.2 | 40.5 | 10.1 | 21.0 | 5.2 | 14.26 |

The language models' step is where rows share: its cost a row halves at four rows, because the weights are most of
what a single position reads. The flow head is nine tenths of a draw. At ten solver steps, one idle interval
leaves nine flow head invocations per patch. Each invocation stacks the steered and unsteered sequences at guidance
2, so `flow_solve.calls` counts 18 estimator rows per patch at guidance 2 and nine at guidance 1. Batches sum the
estimator rows across live draws. At five solver steps the corresponding counts are eight and four. Four rows are 4% faster than one on VoxCPM 1.5 and 10% faster on VoxCPM2. That is why batching is
offered and is not what `auto` picks. A phone gets its own measurement before anything is decided there.

**The story through each scheduler.** The same 235-character story as above, Q4_K files, six threads, each read
with its raw stream and timing report:

| | VoxCPM 1.5: read (s) | first audio (s) | VoxCPM2: read (s) | first audio (s) |
|---|---|---|---|---|
| `sequential` | 44.4 | 7.9 | 73.6 | 14.5 |
| `overlapped` | 38.9 | 13.8 | 70.0 | 24.6 |
| `batched`, decoding whole | 37.2 | 8.7 | 66.5 | 15.5 |
| `batched`, decoding carried blocks | 36.1 | 8.8 | 65.4 | 15.4 |

The four raw streams of each model are the same bytes. Decoding is about 8 s of the sequential read on either
model, and moving it to its own thread is most of what the other schedulers gain. `overlapped` hands a chunk to the
output once the next chunk has been drawn, which is why its first audio is later than `sequential`'s by one chunk's
draw; that is the scheduler's order, the same for every engine. A read that wants audio early streams by frame,
which hands out a patch as it is made.

`tests/schedulers.rs` holds this on the tiny models: the halves split and the decoder decodes on another thread;
six chunks through the batch call are each the chunk alone, handed out patch by patch and told at their end; the
story is the same read through all four; a streamed batch is its pieces; and a batched read cancelled as its first
piece comes out hands out nothing later and leaves the engine fit for the next read.

## The draft story profile

`draft/voxcpm` in `crates/ggtts-core/src/engines.rs`. No story protocol has been recorded for this family, so every
number is either another engine's, kept for a stated reason, or measured above. It is a draft until a listening
test has judged it.

| Number | Value | Where it comes from |
|---|---|---|
| Story ceiling, passage ceiling | 45 and 26 characters | Qwen3-TTS's. The model reads far longer text (60 characters in one draw above, and its context is thousands of tokens), but a draw is judged whole and a chunk is heard only once its first patch is decoded, so a longer chunk loses more to one bad draw. Nothing here has measured a longer one |
| Shortest chunk | 4 characters | Qwen3-TTS's |
| Split marks and sentence ends | the Chinese marks and `. ! ? ; :` | the model speaks Chinese and English, so both sets of marks close a clause |
| Runaway bar | 0.60 s of speech a character | Qwen3-TTS's. The largest of 44 first draws is 0.387, so the bar is half as much again |
| Silent bar | 0.07 s a character of speech span, and a floor: under 0.01 s a character of 10 ms frames above -60 dBFS (`silence_floor`) | The span bar is Qwen3-TTS's. The smallest of 44 first draws is 0.150, twice it, and the judge counts a third of the Latin letters, so English lands in the same range (0.36 to 0.39). The span is measured against the draw's own loudest frame, so a draw quiet from end to end passes it, and a long one reads as a runaway. The floor is measured before the read is levelled. It was chosen on 320 chunks of the `outing.txt` story (VoxCPM2 q4_k, CUDA, seed salts `s01` to `s40`). There, 13 chunks had at most 0.005 s a character above -60 dBFS, and a speech recogniser heard nothing in them. The next lowest had 0.016 and was partly spoken. On held-out salts it flagged only chunks with little or nothing to hear, and missed none whose loudest 10 ms was at or below -37 dBFS after levelling: 2 of 320 on q4_k (`s41` to `s80`), where the span bar flagged one more, and 3 of 160 on the 16-bit file (`s41` to `s60`). The output's level follows a cloned reference's, so a reference about 45 dB below a normal recording would fall under the floor (#1408). A chunk loud enough to pass that still loses its text is not caught (#1409) |
| Redraws | 2, of a silent draw only (`redraw_on`); a runaway is kept | Silent first draws on VoxCPM2 q4_k, CUDA, the `outing.txt` story, judged as above: 15 of 320 at salts `s01` to `s40` (4.7%, 95% interval 2.6 to 7.6%), and 3 of 320 at `s41` to `s80` (0.9%, 0.19 to 2.7%). On the 16-bit file, 3 of 160 at `s41` to `s60` (1.9%, 0.39 to 5.4%). The two q4_k sets differ by more than chance, for reasons not known. 0 of 5 redraws of a silent draw were silent again (95% upper bound 52%), and after two redraws no kept chunk of the 320 at `s41` to `s80` was silent. A silent draw plays as missing text, so a redraw costs one more draw on a few percent of chunks and buys that text back. The 3 runaways seen (of 640 q4_k first draws) were kept. Two lost their text, and one more was silence the floor now catches; whether to redraw a runaway is #1405. A chunk silent after its redraws, or one heard as it was generated, is reported as not spoken. A chunk that passes both bars is neither redrawn nor reported, even if it lost its text |
| Edge kept after trimming, loudness floor | 0.12 s, 40 dB | Qwen3-TTS's |
| Pauses | 0.16 to 0.50 s by mark | Qwen3-TTS's for the Chinese marks, and the same for their Latin counterparts |
| Stream rate | unknown | no device has measured this engine's step cost, so a live read is not planned from one |
| Level | -20 dB RMS target | as the other profiles |

Undo: change the constant. The profile is one value and nothing else depends on its numbers.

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
