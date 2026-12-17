# ggtts user journeys

[Explore Speak and Render](reader.md) · [Run Widgetbook](../../apps/widgetbook/README.md)

<!-- catalog:start -->
| Journey | Surface | Steps | Preview |
| --- | --- | ---: | --- |
| [Reader](reader.md) | Flutter | 10 | Widgetbook |
| [Android system speech](system.md) | Android · Flutter APK | 12 | Guide |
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
- Supply one evidence object per step. Use repository-relative path and anchor. For dart use the exact single-quoted test title on one line. The original test pair remains valid. For kotlin, rust and python use the exact test function name. The checker recognizes simple declarations only. For source use a unique literal excerpt and explain its limits in `limit`. For gap omit path and anchor and explain what remains unverified in `limit`.
- For an optional PNG, record its relative path, kind, SHA-256 and repository-relative provenance source in [captures.json](captures.json). Review the origin before assigning a device label. The hash pins the image to the reviewed entry. Simulations use the Simulation label.
