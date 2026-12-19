# Tokenizer parity fixture

`texts.txt` holds 37 texts, one a line: the 24 of `crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json`, then 13
written for this check (English, mixed scripts, digits, repeated and leading spaces, accents, emoji, rare
ideographs, punctuation runs, a one-letter text and an empty one).

`reference-ids.jsonl` holds the ids the reference implementation reads each as: `voxcpm` 2.0.3's
`mask_multichar_chinese_tokens(LlamaTokenizerFast.from_pretrained(...))` on `openbmb/VoxCPM2` at revision
`7936080b41163874f38610f46f438e2c0757f9fd`. `openbmb/VoxCPM1.5` at `cdaae72f8ca2d51971c93f0a02430c4209016f6b` gives
the same ids for these lines. `make_reference.py` wrote it (it also writes a 38th text that spells control tokens,
which this engine reads differently on purpose and which is left out here).

`tests/tokens.rs` compares the engine's tokenizer with it. The vocabulary is in the model file, so the test needs
one: set `GGTTS_VOXCPM_MODEL` to a VoxCPM GGUF. Without it the test says it was skipped and passes.
