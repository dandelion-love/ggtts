# ggtts user journeys

[Set up Android system speech](system.md) · [Explore Speak and Render](reader.md) · [Run Widgetbook](../../apps/widgetbook/README.md)

[Open an EPUB](books.md) · [Export an audiobook on Android or Windows](export.md) · [Set up a voice](setup.md)

[Reader acceptance and regression evidence](../android/reader-acceptance.md) · [Refresh the reader previews](../../apps/flutter/README.md#refresh-the-reader-screenshots)

<!-- catalog:start -->
| Journey | Surface | Steps | Preview |
| --- | --- | ---: | --- |
| [Integrate ggtts in your code](bindings.md) | C · Python · Kotlin | 14 | Guide |
| [Open and follow an EPUB](books.md) | Android · Windows | 9 | Guide |
| [Cloning](cloning.md) | Flutter | 9 | Widgetbook |
| [Native Android demo](demo.md) | Android · Kotlin demo APK | 7 | Guide |
| [Inspect a benchmark read](diagnostics.md) | Flutter | 10 | Guide |
| [Export an audiobook](export.md) | Android · Windows | 12 | Guide |
| [Offline desktop feedback](feedback.md) | Desktop · CLI and browser | 5 | Guide |
| [Keep or replay a recording](library.md) | Flutter | 15 | Guide |
| [Listening assignments](listening.md) | Flutter · Android and desktop | 7 | Guide |
| [Measure an existing recording](measure.md) | CLI | 6 | Guide |
| [Set the display language](preferences.md) | Android · Windows | 6 | Guide |
| [Saved reads and queue](queue.md) | Android · Kotlin demo APK | 7 | Guide |
| [Reader](reader.md) | Flutter | 14 | Widgetbook |
| [Install and prepare a voice](setup.md) | Android · Windows | 15 | Guide |
| [Android system speech](system.md) | Android · Flutter APK | 12 | Guide |
| [Terminal rendering](terminal.md) | CLI | 9 | Guide |
| [Paste or share text](text.md) | Android · Windows | 6 | Guide |
<!-- catalog:end -->

Follow a path in the diagram, then use its table to open the acceptance example, preview, evidence or capture. The examples describe expected behavior. Cucumber compiles them for indexing. It does not drive the product. A link to a test identifies a declaration. Check its assertions and run history before drawing conclusions about coverage.

## Edit and verify

Run these commands here with Node 22 or later. Commit the inputs and generated changes together.

```sh
npm ci --ignore-scripts
npm run generate
npm test
```

## Model version 1

- Create matching lower-case JSON, feature and Markdown files. Use [system.json](system.json) for an evidence-only guide or [reader.json](reader.json) for a preview. The component lowercased must match the basename. Supply a surface and an optional display title. Copy the journey marker pair into the guide. Text outside the markers remains editable.
- Set the start step, give each node a stable identifier and short label, and list transitions as source, action, destination. Cycles are allowed. Every step must be reachable.
- Give each scenario one unique tag and reference it without the @ sign. For an outline append a colon and the first column of the example row, such as `review:Render`. Map every compiled example once.
- For Widgetbook, a story title creates an enum entry in JSON order. Include the generated part in the preview, implement the matching switch and register the component. Set `external: true` for a guide with no preview, including system UI and command-line flows.
- Supply one evidence object per step. Use repository-relative path and anchor. For dart use the exact single-quoted test title on one line. The original test pair remains valid. For kotlin, rust and python use the exact test function name. The checker matches simple declaration text. A commented-out declaration can still match. Inspect the linked code and run the test before claiming a pass. For source use a unique literal excerpt and explain its limits in `limit`. For gap omit path and anchor and explain what remains unverified in `limit`.
- For an optional PNG, record its relative path, kind, SHA-256 and repository-relative provenance source in [captures.json](captures.json). Review the origin before assigning a device label. The hash pins the image to the reviewed entry. Simulations use the Simulation label. Emulator captures come from [the walk](../../apps/flutter/tool/happy_path.py), which prints them with `--print-images`. Its test build calls itself 1.1.4.
