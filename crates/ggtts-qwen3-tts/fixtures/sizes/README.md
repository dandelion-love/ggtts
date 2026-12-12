# Clip-size test sentences (Hong Kong Cantonese)

`hk-sizes.json` holds 24 original sentences and short passages in colloquial written Hong Kong Cantonese, three at
each of eight target lengths: 15, 20, 25, 30, 60, 100, 150 and 240 characters. They exist to measure render speed
(RTF, first audio) by clip size on a phone or desktop.

- **Counting.** `chars` counts every character, punctuation included, and is within 2 of `target`.
- **Independent items.** No two items share an opening of three or more characters, and no item is a cut of
  another, so a run over several sizes cannot reuse one item's work for another and the sizes can run in any order.
  Short everyday phrases (such as 返到屋企) do recur inside items.
- **Natural breaks only.** Every pause is a real full-width punctuation mark (，。？！、). No item is cut at an
  arbitrary point to hit its length.
- **Content.** Everyday topics, written fresh for this set: no real people, brand slogans, lyrics or quoted text (everyday names such as 八達通 appear). No English,
  and numbers are written as characters.
- **Fields.** `id` (`hk-<target>-<a|b|c>`), `target`, `chars`, `text`, and `jyutping` (one tone-numbered syllable per
  non-punctuation character).

The Jyutping and the colloquial usage have not been checked by a native reviewer.

`hk-sizes-frames.json` holds the frames each chunk of these 24 texts took in one CLI render (the 1.7B q8_0 model on a
desktop CPU, the default voice, first draws at the default seeds), with each chunk's text and seed. It is the held-out
check on the cost model's frame term (`crates/ggtts-core/tests/cost_model_fit.rs`): no constant was fitted to it.
Frames depend on the model, voice and seed, not the device.

`hk-sizes-fold5-live.json` holds two cold live reads of each of these 24 texts on a Galaxy Z Fold5, with the live
plan on: the chunks each read drew (all in passes, none alone), and from the engine log when each piece reached the
output, the seconds of audio it carried after the trim, and the frames the read generated. The planner's batched step
costs were refitted to these arrivals (#1022): `scripts/fit_stream_rate.py` reproduces the fit and its held-out error,
and `crates/ggtts-core/tests/cost_model_fit.rs` checks the shipped constants against it.
