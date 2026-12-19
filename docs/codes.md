# Codes files (`ggtts-codes/1`) and units files (`ggtts-units/1`)

`ggtts-render --codes FILE` (the option `observe.codes`) writes the codec tokens of every chunk the render keeps,
one JSON object per line, on `--text` and `--story` alike and on every engine and device. An engine whose
generator hands its decoder continuous latent frames, not codec tokens, fills the same file with
[`ggtts-units/1` lines](#units-lines-an-engine-of-latent-frames). These are the tokens the
engine generated and the decoder read, so two renders can be compared code for code: when they differ only in their
audio, the difference is in decoding, not in generation.

Writing them changes no sample: the file is filled from the codes the render already holds, after each chunk is
kept.

## Format

One line per kept chunk, in chunk order:

| Field | Meaning |
|---|---|
| `format` | `"ggtts-codes/1"` |
| `engine` | The engine's family, for example `qwen3-tts`. |
| `chunk` | The chunk's index in the plan (0 for `--text`). |
| `draw` | The kept draw's number: 0, or the redraw that was kept. |
| `seed` | The kept draw's seed. |
| `frames` | Codec frames in the draw. |
| `codebooks` | Tokens per frame: 16 on Qwen3-TTS (codebook 0 from the talker, 1 to 15 from the sub-talker). |
| `codes` | `frames x codebooks` tokens, frame-major: frame `f`, codebook `c` is `codes[f * codebooks + c]`. |

Only kept draws are written; a draw the judge rejected is not decoded into the output, so it has no place here. The
trace's `step` events at `--trace-level 2` (see [hooks.md](instruments/hooks.md)) also carry codebooks 1 onward for
an engine that emits steps, for every draw including rejected ones; the codes file is the record of the audio.

## Units lines: an engine of latent frames

An engine of latent frames has no codec tokens to write, so `--codes FILE` holds one `ggtts-units/1` line per kept
chunk: the latent frames its decoder read. The first five fields are those of a codes line.

| Field | Meaning |
|---|---|
| `format` | `"ggtts-units/1"` |
| `engine`, `chunk`, `draw`, `seed` | As in a codes line. |
| `kind` | `"latents"` |
| `frames` | Latent frames in the draw. |
| `dim` | Values per frame. |
| `latents` | `frames x dim` values, frame-major: frame `f`, value `d` is `latents[f * dim + d]`. Each is written so that it reads back as the same 32-bit float. |

`schemas/ggtts-units-1.schema.json` describes a line. `ggtts_core::units_file` reads a file of either format
(`parse`) and decodes a line with an engine (`Line::decode`): the chunk's draw before the edge trim, the same
samples the render decoded. A line of one kind handed to an engine of the other is refused, naming both: `the file
holds latent frames, and the qwen3-tts engine decodes codec tokens`. A trace replays under the same rule: its
header's `units` says which kind it is of, and a trace written before the header carried `units` is of codec tokens
when its steps carry a `token`.

## Decoding a line again

A line holds the `frames`, `codebooks` and `codes` keys that the Qwen3-TTS decode example reads, so one chunk can be
decoded on its own and compared with the render:

```bash
sed -n 1p out.codes.jsonl > chunk0.json
cargo run --release -p ggtts-qwen3-tts --features ggml --example decode -- codec.gguf chunk0.json chunk0.f32 4
```

`chunk0.f32` is the decoded samples as little-endian f32: the kept draw as the decoder gave it. For a `--text`
render, which has no trim and no level step, they are the FLAC's samples before 16-bit quantisation. A story's line
decodes to its chunk's draw before the edge trim, the pause after it and the read's level step, so it matches the
chunk's span of the FLAC only after those are applied (the trace's `trim` event gives the span kept).

`scripts/codes_decode_check.sh [cpu|cuda]` runs that check end to end on the default model from the cache: it
renders one `--text` line with and without `--codes` (the FLACs must match), decodes the written codes on the same
device, and compares them with the render's samples.
