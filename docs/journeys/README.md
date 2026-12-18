# Reader journeys

[Explore the reader](reader.md) · [Run Widgetbook](../../apps/widgetbook/README.md)

The map follows a fresh read. Widgetbook simulates generation and the audio clock. A shared playback step can be reached from either completed story. The two examples in the review outline link to their own rows. A generation failure is tested in the app and has no separate preview.

## Edit and verify

Use Node 22 or later in this directory. GitHub renders the generated Mermaid flowchart directly. The local syntax check uses the locked Mermaid version.

```sh
npm ci --ignore-scripts
npm run generate
npm test
```

Commit the input and regenerated Markdown and Dart together. CI runs the drift check and Flutter tests. The generator replaces only the marked section of each guide. The surrounding narrative and screenshot comparisons remain editable.

## Model version 1

- In [reader.json](reader.json), give each step a stable Dart identifier and a short label. Set the start step and list transitions as source, action, destination. Cycles are allowed. Every step must be reachable.
- A story title creates a Widgetbook entry in JSON order. Implement its behavior in the matching preview switch. Omitting the title keeps an evidence-only step off the menu.
- Give each [scenario](reader.feature) one unique tag. Reference it without the @ sign. For an outline append a colon and the first column of the example row, such as `review:Render`. Every compiled example must be linked.
- Supply the repository-relative Flutter test file and the exact single-quoted test title. The generator links its declaration. A matching title establishes a reference only. Cucumber parses examples but does not execute Flutter steps.
- Optional PNG captures use paths relative to this directory. Label simulations explicitly. Current device evidence is limited to the instrumented Tab S9 records under `../android/data/`.
- For a new component, add its lower-case basename to the list in generate.mjs, create matching JSON, feature and Markdown files with the same marker pair, and include the generated Dart part in its preview. Register the component in Widgetbook. Keep voice setup separate from generating speech.
