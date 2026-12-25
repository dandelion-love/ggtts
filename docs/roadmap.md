# Project direction

The [release notes](../CHANGELOG.md) describe shipped work. For current proposals and unfinished checks,
see the [open issues](https://github.com/dandelion-love/ggtts/issues). These areas connect the reader to
the [feedback workflow](labelling-loop.md).

| Area | Where to start |
| --- | --- |
| Android playback | Compare [startup, playback gaps and speed](journeys/diagnostics.md) on the target device. [Release measurements](../benchmarks/releases/README.md) document which configurations were checked. |
| Books | [Follow a chapter](journeys/books.md) or [export an audiobook](journeys/export.md) on Android and Windows. The book library handles resume and file publication. |
| Feedback | The [reader](journeys/listening.md) handles listening assignments. The [offline workflow](journeys/feedback.md) saves annotations alongside a recording. |
| Measurement | [Instruments](instruments.md) collect evidence about each render. The [architecture guide](architecture-direction.md) describes how options and results reach each client. |
