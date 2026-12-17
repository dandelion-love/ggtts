# Tab S9 batch component timing

The two CLI renders used the public Cantonese v0.0.5 q8_0 model and codec, speaker `hk_voice_343`, four threads, and the tablet's selected `android_armv8.6_1` CPU variant. The fixture is the five-chunk story in `crates/ggtts-cli/tests/batched_cli.rs`. The uploaded story's SHA-256 was `8cdd21d42e5fbd9a2bd770f516d88566b27414464bbe1f9b7ba69551a64d7431`.

Both builds used Android NDK 27.2, API 24, and ggml at `af97976c7810cdabb1863172f31c432dab767de7`. The base source was `bd00a06791fa627a3104a74a50e667f5009e125a` and the instrumented source was `3beb4c15402183876ac81734d839ebd0a6f95d48`. The build used source archives. The base executable's SHA-256 was `96eb8f111e350f151aaf7b7469c2b766e6d5eaf6e4425f4ca18c954586cb5fe0` and the instrumented executable's was `37c04a9321462c1108b985fb7a5dd0a3bf53dd170daba7542beaa9bd1d8c7730`.

The shared render arguments were `--offline --story story.txt --speaker hk_voice_343 --chunk-ceiling 6 --max-frames 40 --threads 4 --seed-salt 7 --scheduler batched`. Both FLACs contain 211,200 samples at 24 kHz and have SHA-256 `95acfe6e254f0c7105f446cff1c16f68006120358aed5076b605bed13e3f52b2`.

[Base timing report](base.timing.json) and [instrumented timing report](final.timing.json).

| Occupancy | Talker passes | Talker ns | Predictor passes | Predictor ns |
| --- | ---: | ---: | ---: | ---: |
| 1 | 10 | 1691999010 | 11 | 1009908801 |
| 2 | 0 | 0 | 0 | 0 |
| 3 | 4 | 1195488385 | 4 | 375884219 |
| 4 | 25 | 2005986407 | 25 | 1999664947 |
| Batch subtotal | 39 | 4893473802 | 40 | 3385457967 |
| Scalar first chunk | 20 | 687468178 | 20 | 747055414 |
| Render total | 59 | 5580941980 | 60 | 4132513381 |

The device run observed four, three and one live rows. The pinned tiny-model refill test covers all four occupancies and verifies that every row still produces the same codes as when generated alone in the padded batch. The single device pair checks report accounting and audio identity.
