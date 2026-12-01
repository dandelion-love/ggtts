# What ggtts is today

A text-to-speech engine on ggml, written in Rust: one engine per model architecture, a pluggable compute stack, and token-exact parity tests. Qwen3-TTS first, Kitten-TTS 2 second. Long text is split into chunks with a deterministic rule, each chunk gets its own seed, and the read is levelled and written as FLAC with a provenance manifest. A render can be reproduced from its command line and its manifest.

![Front ends over one shared surface over the engines](images/architecture.svg)

The design rule that governs new work is in [architecture-direction.md](architecture-direction.md): a capability is defined once, as data with a schema, on one shared surface, and front ends pass it through.

| Binary | Job |
| --- | --- |
| `ggtts-render` | Render text or a story to FLAC and/or a live stream |
| `ggtts-book` | Render an EPUB chapter by chapter |
| `ggtts-measure` | Run instruments on existing audio |
| `ggtts-kitten-convert` | Convert the published Kitten-TTS 2 model and its decoder to GGUFs |
| `ggtts-kitten` | Prepare a Kitten reference voice from a short clip and its transcript |

ggtts can also be called from your own code: the C library (`include/ggtts.h`), a Kotlin class for Android over JNI, and a Python package, `import ggtts`. Start at [bindings](bindings/README.md).

Each release has three archives, named `ggtts-<tag>-<platform>-ggml-<ggml pin>`: Linux CPU, Linux CUDA, and Windows CPU. All three need an x86-64 CPU with AVX2, FMA, F16C and BMI2. Which archive, what it needs, and how parity is tested across platforms are in the release notes and [options.md](options.md).
