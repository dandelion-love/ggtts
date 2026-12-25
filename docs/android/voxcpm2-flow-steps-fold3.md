# VoxCPM2 10-step and 5-step timing on the Galaxy Z Fold3

The five-step candidate changes the flow solve and its output. This run measures
offline render speed for [#1251](https://github.com/dandelion-love/ggtts/issues/1251).
The float trace comparison and blind listening decision
are still open. These results provide no basis for changing the default.

## Setup

- Galaxy Z Fold3 (SM-F926W, Snapdragon 888), Android 15, four CPU threads, ggml decoder and ARM
  repacking enabled. The device was attached by USB. Thermal state was uncontrolled.
- Public 4-bit VoxCPM2 GGUF SHA-256:
  `2cadf3a26b32085366407c1bf8434268d33e78af094dc1fd0b1c25576eb4f15b`.
- Existing Android CLI prototype from the [ARM-repack timing run](https://github.com/dandelion-love/ggtts/pull/1252).
  Its SHA-256 is `8041e336aaf9c08dc92691a5b05e56c2e754b47d75396dc243ccc5b1e534c62a`.
  It identifies itself as `ggtts-render 0.0.1`, with an unknown ggtts revision and ggml
  revision `af97976c7810cdabb1863172f31c432dab767de7`. The CLI and model
  hashes matched between host and phone.
- Independent fixture
  [hk-sizes.json](../../crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json),
  items `hk-015-a`, `hk-030-a`, and `hk-060-a`. The size groups are
  15, 30 and 60 characters. Guidance was 2.0 and seed was 20261219.
- Run the texts in fixture order. For the 15- and 60-character texts run 10, 5,
  5, 10 steps. For the 30-character text run 5, 10, 10, 5. Each invocation
  renders one text once in a fresh process and uses unique output paths. A matched
  pair comprises two sequential invocations, one per setting. The 15-character first pair
  ran as a separate smoke check before the rest of the matrix.

From the Android CLI directory, with its bundled shared libraries available:

```sh
LD_LIBRARY_PATH=. GGTTS_CPU_REPACK=1 ./ggtts-render-repack \
  --engine voxcpm --device cpu --codec-runtime ggml --model "$model" \
  --offline --threads 4 --text "$text" --seed 20261219 \
  --flow-steps "$steps" --flow-guidance 2 --out "$out.flac" \
  --timing-report "$out.json"
```

Report `render_ms` and `render_rtf` directly from the CLI JSON. These timings
exclude model load. Use the total `flow_solve.ns` from `components` for the flow
time. VoxCPM2 emits four frames per patch here. The instrument's nominal call
counter multiplies patches by configured steps and the two guidance branches.
The first step is idle at both settings, and the conditional and unconditional
velocities are returned by one call. Divide flow solve time by emitted patches
times nine or four, respectively, to estimate the solve time per actual call.
That denominator excludes the idle step, while the numerator includes the solver's
own overhead in addition to estimator compute.

## Results

| Text | Repeat | Steps | Render (s) | Audio (s) | RTF | Patches | Flow solve (s) | Solve ms per actual call |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| hk-015-a | 1 | 10 | 12.933 | 3.04 | 4.254 | 19 | 9.953 | 58.21 |
| hk-015-a | 1 | 5 | 7.923 | 3.20 | 2.476 | 20 | 4.764 | 59.55 |
| hk-015-a | 2 | 10 | 13.637 | 3.04 | 4.486 | 19 | 10.568 | 61.80 |
| hk-015-a | 2 | 5 | 7.829 | 3.20 | 2.447 | 20 | 4.688 | 58.59 |
| hk-030-a | 1 | 10 | 22.797 | 4.96 | 4.596 | 31 | 17.470 | 62.62 |
| hk-030-a | 1 | 5 | 15.033 | 5.76 | 2.610 | 36 | 9.061 | 62.93 |
| hk-030-a | 2 | 10 | 22.936 | 4.96 | 4.624 | 31 | 17.556 | 62.92 |
| hk-030-a | 2 | 5 | 15.296 | 5.76 | 2.656 | 36 | 9.215 | 63.99 |
| hk-060-a | 1 | 10 | 40.602 | 8.64 | 4.699 | 54 | 31.195 | 64.19 |
| hk-060-a | 1 | 5 | 29.307 | 9.92 | 2.954 | 62 | 17.076 | 68.85 |
| hk-060-a | 2 | 10 | 41.094 | 8.64 | 4.756 | 54 | 31.429 | 64.67 |
| hk-060-a | 2 | 5 | 32.890 | 9.92 | 3.316 | 62 | 19.545 | 78.81 |

Five steps cut elapsed render time by 20% to 43% and RTF by 30% to 45% across the six pairs.
The five-step arm produced 0.16, 0.80 and 1.28 seconds more audio on the three texts,
respectively, which further lowered its RTF. Flow solve time fell because the
estimator ran fewer times per patch. Average solve time per actual call was similar
across the settings, and varied most on the 60-character text. All 12 logs show 420 weights repacked.

The repeat FLACs within each text and setting had matching hashes. The hashes
differed between settings for each text.

| Text | SHA-256 at 10 steps | SHA-256 at 5 steps |
| --- | --- | --- |
| hk-015-a | `2645111b4de3fa888017ff5e0871d88d36f948fcc710e71c13432ee6b830e28d` | `620a5c685a0bda28406d5076af24a8470495dd2cbb9a04e20926da69652ad338` |
| hk-030-a | `1267cd541b748c9caf8f6203075ab2ccf9ccfd8c96b352b05e5984b8e0f036c8` | `fcdcba7f19ca30f32eac8e45d16de93e99e838a9c50ddf343e7cfcaf04d7706b` |
| hk-060-a | `ced2b0e6165d949e2e48b391b66e36d9fa93bcbfea630589ae33c23d40b92bae` | `d2bfc3cf5a6168cc32e52a1e4a4d7bdfd20ba24965aaeb24d9816499d0612051` |

## Cantonese transcription screen

We checked the six unique first-repeat FLACs against their fixture texts with
[the Cantonese judge](../../instruments/examples/python/asr-qwen/judge_worker.py)
on CPU, qwen-asr 0.0.6 and Qwen3-ASR-1.7B revision
`7278e1e70fe206f11671096ffdd38061171dd6e5`. Each second repeat was byte-identical
to its first. We applied Unicode NFKC, case folding and alphanumeric filtering
to each side before measuring character edit distance. The second count also
applies OpenCC t2s to both sides to reduce script differences.

| Text | Reference characters | Edits (10 / 5) | Edits after t2s (10 / 5) |
| --- | ---: | ---: | ---: |
| hk-015-a | 13 | 5 / 5 | 2 / 2 |
| hk-030-a | 27 | 6 / 6 | 3 / 3 |
| hk-060-a | 54 | 16 / 16 | 2 / 2 |

Both settings scored 7 edits over 94 reference characters after script conversion.
Equal counts on three texts cannot establish equal pronunciation, pacing or
completeness. Recognizer errors and spelling variants can affect both counts.

The candidate remains unqualified. Render time and file duration cannot identify
dropped text, repetition or silence. A trace comparison also needs a shared
input and time or a matched solve endpoint because 10 and 5 steps visit
different solver states. Guidance-off, quantization and other devices were
outside this timing run.
