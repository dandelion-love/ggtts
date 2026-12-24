# What ggtts is today

ggtts runs Qwen3-TTS, Kitten-TTS 2 and VoxCPM with Rust and ggml. The [Flutter reader](../apps/flutter/README.md)
and the command-line tools use the same engine code. A long read is split into chunks. The render settings,
model files and backend all matter when [comparing results](parity.md).

The [architecture guide](architecture-direction.md) explains how an option travels from the public API to an engine.

| Binary | Job |
| --- | --- |
| `ggtts-render` | Render text or a story to FLAC and/or a live stream |
| `ggtts-measure` | Run instruments on existing audio |
| `ggtts-kitten-convert` | Convert the published Kitten-TTS 2 model and its decoder to GGUFs |
| `ggtts-kitten` | Prepare a Kitten reference voice from a short clip and its transcript |

The [book library](book.md) handles EPUB reading and audiobook export inside the app. The standalone
`ggtts-book` executable has been retired.

You can also call ggtts from your code through the C library (`include/ggtts.h`), a Kotlin class for Android over JNI, and a Python package, `import ggtts`. Start at [bindings](bindings/README.md).

See the [release package guide](../README.md#install) for desktop, Android and library downloads.
The [model catalog](model-downloads.md) lists the separate model files.
