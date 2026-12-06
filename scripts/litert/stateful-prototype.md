# Stateful LiteRT decoder (experimental)

This experimental export and runtime implement #820. A `b<N>` signature decodes N frames with explicit state for causal convolutions, transposed-convolution overlap, attention keys and values, and position. Whole-window `t<N>` signatures remain available. The engine discovers N and the state tensors from the model signature, uses whole-window decode when a chunk fits, and otherwise carries state block by block. An opt-in carried frame stream also uses the same state; its output arrives in blocks of N frames. A short last block is padded only after the stream ends, and its padded state is discarded.

This file is not a released model or a default. FP16 GPU output has not been established equivalent to the whole-window decoder. Choose FP32 for the validation path; FP16 remains a separate explicit runtime. The default decoder export is unchanged.

With the pinned recipe, snapshot and Python environment documented by `codec_export_shared.py`, create an export with:

```sh
python scripts/litert/codec_stateful_export.py RECIPE_DIR SNAPSHOT_DIR OUT.tflite --block-frames 16 --frames 64 96 128 160 192
```

The block size and whole-window sizes are export options and are read from the resulting file; they are not runtime constants. Exporting large numbers of windows raises conversion and compilation costs. The stateful export uses fp16 weights, applies the GPU rewrites, and marks them `gpufix1`. Use it only with a runtime that understands its signature. The separate `codec_stateful_prototype.py` compares the Torch stateful and whole decoders on one codes file. `codec_stateful_inputs.py` and the Android `StatefulProbe.kt` are exploratory instruments, not the engine path.

## Exploratory checks (one code sequence, one Fold5)

On one 207-frame sequence, Torch blocks against Torch whole decode had max absolute sample error 2.91e-6. Prefix lengths 1, 15, 16, 17, 71, 72, 73, 127 and 207 had max errors no greater than 3.18e-6. An FP32 GPU stateful decode differed from the LiteRT CPU stateful reference by about 0.002 16-bit steps on average. The Rust GPU path was bit-identical to the Kotlin GPU probe and, for the same codes, a carried frame stream matched the batch stateful path bit for bit. Both b8 and b16 models ran; b8 versus b16 FP32 GPU output was 122 dB SNR. These checks use prefixes of one sequence, not independent speech samples.

A 205-frame end-to-end renderer run on the phone used the GPU stateful path and produced 16.4 s of audio; decode was 3.85 s and render was 35.12 s. On the separate 207-frame input, two warm b16 FP32 GPU decodes took 3.72 and 3.74 s excluding load and file writes. The optimized ggml carried CPU backend took 15.51 and 16.52 s on the same codes; the FP32 GPU took 3.91 and 3.77 s, approximately 4.2x faster for decode alone. Each arm started after the device cooled (31.9 C CPU, 33.5 C GPU), but arms were not alternated and this is not a release benchmark. CPU model load was 0.61 s and the smaller two-signature GPU model took 5.74 s to load. A combined model containing b16 and t64, t96, t128, t160 and t192 loaded in 13.26 s versus 10.46 s for the existing five-window model (one unrotated run each); their 100-frame window outputs were bit-identical. The combined model's 207-frame stream and batch outputs were also bit-identical. A later full render with the combined model under sustained heat was interrupted after more than five minutes without completion; the process high-water RSS observed while it ran was 4.3 GiB, not a complete GPU-memory measurement. Its cause is unproven. The GPU delegates 1,062 of 1,245 block-graph operations; the remainder run on CPU. State comprises 37 tensors totaling about 5.2 MB and is copied through host memory each block.

The FP16 GPU block result differs considerably from the FP32 reference on this sample. Earlier controls found a state-reset mutant detectable and a graph-layout-dependent difference already in the first block. No stateful listening verdict has been collected. One phone and one sequence do not establish general quality, memory limits, performance under sustained heat, or safe release defaults. Compare multiple voices and devices, measure peak GPU and process memory and first-audio latency, and add a durable replay bundle before release.

The engine changes can be undone by reverting the stateful runtime and routing changes; the regular exporter and non-stateful models continue to work.
