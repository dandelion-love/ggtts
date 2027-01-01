Board work (gtd-board-kit): read .gtd/kit/BOARD.md, then .gtd/BOARD.local.md, before touching the board.

## Performance work

See [the cost model](docs/android/knowledge/research/cost-model.md).
- Judge speed on the independent size fixture (`crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json`), never on one story.
- Judge a live read on gaps (silence after first audio) as well as RTF. Judge offline output on RTF.
- Before tuning a plan, say whether a change is per-step (helps every text) or per-plan (depends on the text), and check a per-plan change against the cost model.
- Never split text off real clause marks.

## Downloads

The maintainer's standard from 1 January 2027: every download in the Android reader, updates of the app included, runs in the background.

- It goes on when the person leaves the app or turns the screen off, as a foreground service with a progress notification. Use `ModelDownloadNotice` (`apps/flutter/lib/model_download_notice.dart`).
- The service ends with the download, however it ends. If the person has something to do next, a notification says so.
- A change that adds a download tests this. A download that cannot run in the background is a review finding.

## Human listening tests

Before selecting or rendering samples for human judgment, use the installed `listen-tests` skill through `ggtts-listening`. This includes turning an existing benchmark into a listening comparison, handing off samples, collecting answers and deciding whether a faster setting sounds acceptable. Apply the same rule in worktrees and delegated tasks. Timing-only benchmarks and playback UI checks can proceed independently.

- Register the question, controls and decision rule first. Disclose prior measurements or exposure when reusing recordings. Identical repeats count as one draw.
- Use the standard verified page and return format. Require a separate labelled reference, blind controls, character marks, ties and a private decoding key.
- Run the skill's handoff check before sharing a listening link. If the skill, registration or verified publication is missing, report the blocker. Never substitute a custom page or local file. Keep private evidence and listener data out of this repository.
- A small descriptive screen cannot establish equivalence or justify a new default on its own.
