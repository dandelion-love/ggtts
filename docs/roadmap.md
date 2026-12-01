# What is being built now

Four pieces of work, each serving an instrument in the [labelling loop](labelling-loop.md).

![The four directions](images/building-now.svg)

**Fast on Android.** Render on the phone at a usable speed. The decode work is being moved to LiteRT, the runtime for running models on phones. The known ceiling is the per-frame structure of the decoder: each 80 ms frame is one talker step plus 15 small code-predictor steps, and at these sizes the time goes into overhead, not arithmetic. The point is that the renderer, and the marking that goes with it, works where people actually listen.

**Ebooks mode.** Read an EPUB, render it chapter by chapter, listen and mark as you go. A whole book is listening material at scale. `ggtts-book` already reads a book into chapters and plans every chunk with its seed; rendering chapters with a real engine and exporting a chaptered audiobook are the steps being finished. See [book.md](book.md).

**Mark UI in the Flutter app.** The human-feedback instrument, native in the app where you listen, not on a separate web page. Listening pages exist on the web today; the work is to bring that UI into the Flutter app so a mark is one tap in the same place as the listen. See [../apps/flutter/README.md](../apps/flutter/README.md).

**One central store.** Where every instrument reading lands. What a record holds is in [instruments.md](instruments.md). This is the part being defined now; until it exists, marks live on listening pages and in per-render reports.
