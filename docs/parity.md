# How parity is tested

The tests compare outputs, not impressions. Codec tokens must be identical to the reference runtime for the same model, text, seed, and platform; decoder audio must be identical for identical tokens; the pipeline is checked case by case against recorded cases. Across platforms, or on a backend other than ggml, the bar is distributions, not identity, because compilers order floating-point sums differently. The reference runtime is [qwen3-tts.cpp](https://github.com/Danmoreng/qwen3-tts.cpp), and ggtts pins the same ggml commit.

![The parity ladder](images/parity-ladder.svg)
