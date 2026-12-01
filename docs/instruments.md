# Instruments

ggtts provides named hooks to measure and to experiment. For a story or a `--text` render, `--trace FILE` writes the complete event stream, and `ggtts-render --instrument NAME` runs instruments on the finished render, each in its own process with its own log, a timeout, and a crash boundary. Instruments are opt in and never change output: with tracing off nothing is computed for it, and an instrument never draws from the sampler's random stream. The hook points and the stream's schema are in [instruments/hooks.md](instruments/hooks.md).

![The render pipeline with its named hooks](images/instruments.svg)

Every instrument reading for a clip lands in one record: the audio, the text, the classifier's result, a language model's assessment of the Jyutping, and the human marks. Jyutping is the romanization that spells out Cantonese sounds, syllable by syllable. The record is keyed so a clip can be found again by its content, its model, and its seed.
