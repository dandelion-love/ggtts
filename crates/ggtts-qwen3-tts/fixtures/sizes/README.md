# Clip-size test sentences (Hong Kong Cantonese)

`hk-sizes.json` holds 24 original sentences and short passages in colloquial written Hong Kong Cantonese, three at
each of eight target lengths: 15, 20, 25, 30, 60, 100, 150 and 240 characters. They exist to measure render speed
(RTF, first audio) by clip size on a phone or desktop.

- **Counting.** `chars` counts every character, punctuation included, and is within 2 of `target`.
- **Independent items.** No two items share an opening, a clause or a repeated phrase, so a run over several sizes
  cannot reuse one item's work for another, and the sizes can run in any order.
- **Natural breaks only.** Every pause is a real full-width punctuation mark (，。？！、). No item is cut at an
  arbitrary point to hit its length.
- **Content.** Everyday topics, written fresh for this set: no real people, brands, lyrics or quoted text. No English,
  and numbers are written as characters.
- **Fields.** `id` (`hk-<target>-<a|b|c>`), `target`, `chars`, `text`, and `jyutping` (one tone-numbered syllable per
  non-punctuation character).

The Jyutping and the colloquial usage have not been checked by a native reviewer.
