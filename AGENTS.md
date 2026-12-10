Board work (gtd-board-kit): read .gtd/kit/BOARD.md, then .gtd/BOARD.local.md, before touching the board.

## Performance work

See [the cost model](docs/android/knowledge/research/cost-model.md).
- Judge speed on the independent size fixture (`crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json`), never on one story.
- Judge a live read on gaps (silence after first audio) as well as RTF. Judge offline output on RTF.
- Before tuning a plan, say whether a change is per-step (helps every text) or per-plan (depends on the text), and check a per-plan change against the cost model.
- Never split text off real clause marks.
