# Adaptive story on Galaxy Tab S9

The 243-character public `outing.txt` story ran on an SM-X710 with Android 16 using the 1.7B Cantonese model, the LiteRT GPU FP16 decoder, automatic scheduling, chunk streaming and 10 s adaptive buffering.

| Observation | Result |
| --- | --- |
| App completion | Ready to save |
| Audio delivered | 87.8 s across 21 pieces |
| First audio handoff | 8.8 s |
| Whole-read RTF | 0.47 |
| RTF after first audio | 0.46 |
| Slowest recent generation RTF | 0.74 during and after the read |
| Time between producer stream end and the subsequent drain log | 40.023 s |

The recent value covers the slowest of the last three generation windows. The whole-read value sums generation waits and divides by the audio length across all delivered pieces. The time between the two log events includes waiting for the consumer after the producer ends. The `drain` line's own `elapsed_ms` measures the later output drain call.

The #859 replay feeds all 21 recorded piece waits and audio durations into the native controller and the Flutter timing summary. The controller uses a 5 s minimum active window for the 10 s adaptive setting. At the end of the replay the slowest of the last three completed windows is 11.447 s for 15.520 s of audio (RTF 0.74). The whole-read calculation uses all 41.444 s of generation waits and 87.819 s of audio (RTF 0.47). The replay uses delivered wait and audio figures as common inputs to both formulas.

- [Completed reader screenshot](adaptive-story-completed.png)
- [Device flow report](report.json)
- [Read event excerpt](read-events.txt)

The standalone debug APK used source `d319dd337aa83049422939034d8e51c73ece1730` and package `dev.ggtts.ggtts_app.adaptive907`. APK SHA-256 `233fe0f6b3d392c40bb3ebca73a94d76fd92a65b67eafa91d07de8f9fa516dde`. The native arm64 library came from v1.0.10 candidate `4d1701c1ec51a684c5ae379673a70ebea28b91a7`, which has identical native and Android sources to rc `bd00a06791fa627a3104a74a50e667f5009e125a`. Native SHA-256 `394b1cfb119f01198a654a99ea5d86a80f6397a9992d8158ae064f9cd7e858fb`.

## Release-mode reader capture

The [completed reader screenshot](tabs9-release859.png) shows the same public 243-character [outing story](../../../../crates/ggtts-qwen3-tts/fixtures/story/outing.txt) on a Galaxy Tab S9 (SM-X710, Android 16). The normal reader used 1.7B Hong Kong Cantonese with LiteRT GPU FP16, automatic scheduling with complete chunks, first-chunk ceiling 12, sentence-end splitting and 10,000 ms adaptive buffering. Fixed playback prebuffering was off.

| Observation | Displayed value |
| --- | --- |
| App completion | Ready to save |
| Delivered audio | 87.3 s across 21 pieces |
| Generation time | 41.3 s |
| First audio handoff | 8.4 s |
| Whole-read RTF | 0.47 |
| RTF after first audio | 0.46 |
| Adaptive generation RTF, slowest of last 3 windows | 0.75 |
| Estimated waiting | 3.9 s, from the read chart's delivery model |

The capture used a local release-mode build signed with the debug key, version and build ID `1.0.0+1`, from integration revision `4eb05619b27f9d88fe6c3e037f40c77649d499c8` containing #859 revision `d93364b2`. The local Gradle change added only the package suffix `.adaptive907`. APK SHA-256 `229bd89e7ff799ffb3e4f636f90ff66d0a540ad4d8dca1609b4809c08c4f2c3c`. App-only PNG SHA-256 `2a350b4dfb478871a52b2c81bcf5eafcd38abaed19ceadc13af6cf194f526ac9`.

This capture verifies how the two RTF scopes appear after the same completed read. The waiting figure describes estimated software timing. Release-page publication is verified during promotion.
