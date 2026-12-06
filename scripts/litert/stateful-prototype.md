# Experimental stateful LiteRT decoder

This is a research prototype for ggtts #820, not an integrated engine backend. It exports a 16-frame block signature with explicit convolution, transposed-convolution overlap, transformer key/value and position state. The existing renderer and Flutter app do not call it. Do not select this export for ordinary synthesis.

Using the same pinned recipe, snapshot and Python environment documented in `codec_export_shared.py`, prepare a `ggtts-codes/1` JSONL file from `ggtts-render --codes` and run:

```sh
python scripts/litert/codec_stateful_prototype.py RECIPE_DIR SNAPSHOT_DIR CODES.jsonl
python scripts/litert/codec_stateful_export.py RECIPE_DIR SNAPSHOT_DIR OUT.tflite
python scripts/litert/codec_stateful_inputs.py OUT.tflite CODES.jsonl INPUT_DIR
```

The first command compares Torch block decoding with its full decoder. The export includes experimental `b16` and regular `t16` signatures. `StatefulProbe.kt` is a standalone `app_process` entry point in the optional Android LiteRT benchmark app: it takes `INPUT_DIR`, the model path, and optional `reset`. Use the benchmark APK's native libraries and CLASSPATH as documented for `ggtts.litertbench.Main` in `LiteRtBench.kt`. The probe copies state through host memory between calls; its elapsed time includes those copies. `reset` replaces state with zeros for every block and is a deliberately broken control.

The prototype accepts a final short block by zero-padding, emits only the real samples and must not reuse the state from that padded block. State is specific to a single stream, and must be reset for a new chunk. The test runner assumes a valid model, matching input tensors and 16 codebooks; it is not a validated public API. The prototype has no error recovery or production input validation.

## One exploratory measurement

On a Fold5, one 207-frame sample, Qwen 1.7B Q4, 16-frame blocks, a t208 full-window fp16 GPU reference and the block export used the same generated codec codes. Torch CPU blocks against the Torch whole decode: max difference 2.91e-6, mean 4.59e-8 (float samples). The fp16 LiteRT CPU export against the Torch full decode: max 0.000954, mean 0.0000158. The GPU block runner completed 13 blocks in 9.76 s including state copies, after model compilation, and emitted 397,440 finite samples. Its difference from the 16-bit full-window GPU reference was 20.12 dB SNR, mean absolute difference 102.22 16-bit steps, maximum 6141.85 steps. Resetting the state at every block gave 4.31 dB SNR; the first block matched the stateful run exactly. These are one clip, one device, one run per arm; they are not a quality or performance verdict.

The GPU delegate left 727 of 1248 operations on CPU, including int64 operations used for positions; 521 were assigned to the GPU. There are 37 float state tensors totalling 5,218,944 bytes. The 9.76 s excludes compilation and should not be compared as a controlled A/B with the earlier CPU fallback's first-load timing. Both the GPU waveform difference and state-transfer cost need investigation.

Remaining work: multiple models, voices, block sizes and non-multiple lengths; verified input-state shape/type checks and non-mutation on failure; CPU/GPU parity floors and planted controls; a durable replay bundle; a stateful LiteRT engine implementation with lifetime and buffer safety; long-chunk fallback routing; Android memory, latency and quality checks. The output has not been approved as a release default. Deleting the experimental scripts and Android probe rolls this change back.
