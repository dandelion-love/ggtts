# Inspecting piece two on Android

The unfolded Galaxy Z Fold5 completed the public Cantonese `hk-100-b` fixture
as ordinary reader input with Advanced closed, then rendered it again with
Playback diagnostics enabled. There were 98 Unicode scalars and five pieces.
The compact read took 7.6 s to hand off the first audio and reported RTF 0.59.
The diagnostic read took 6.7 s and reported RTF 0.60. These are two different
renders, insufficient to estimate a tracing cost. The Tab S9 read used the
same public text with diagnostics enabled.

[Compact reader](compact.png) · [Deadline and decode](deadline.png) ·
[Ordered wait and callback](callback.png) · [Queue and text highlight](queue.png)

## Reading the evidence

| Observed or estimated | Fold5 | Tab S9 |
| --- | ---: | ---: |
| Verified source range of piece two | [14, 31) | [14, 31) |
| Planned arrival (estimate) | 9705 ms | 9705 ms |
| Deadline (estimate) | 10066 ms | 9866 ms |
| Row completed | 9839 ms | 9295 ms |
| PCM available | 10315 ms | 9782 ms |
| Ordered wait | 62 ms | 62 ms |
| Ready and entering callback | 10377 ms | 9844 ms |
| Estimated shortage | 311 ms | 0 ms |
| Callback duration | 32 ms | 38 ms |
| Punctuation / extra hold | 480 / 0 ms | 480 / 0 ms |

On the Fold5 the row finished 227 ms before the estimated deadline.
PCM became available 249 ms after it. Ordered delivery added 62 ms before
callback entry. The decoder's span overlaps generation, so adding its entire
8255 ms to generation would count time twice. The UI recorded one transition
to empty in the diagnostic read. The track snapshot taken **after** the
second submission shows 2410 pending frames. Neither observation measures
the duration of an audible gap. On both devices the terminal playback head,
accepted frames and written frames agreed at 657600. The playback head remains
a software observation.

## Replay with the Android output parser

| Device | Events | Selected fields |
| --- | --- | --- |
| Fold5 | [Trace](fold5.jsonl) | [Replay](fold5.json) |
| Tab S9 | [Trace](tabs9.jsonl) | [Replay](tabs9.json) |

From the repository root, run
`dart apps/flutter/tool/inspect_piece.dart docs/android/data/piece-111/fold5.jsonl 2 98`.
Repeat with `tabs9.jsonl`. Piece numbers start at 1. Omitting the source length
leaves the range unverified. The raw traces contain timings and counts only.
The screenshots show the public fixture.

These are debug integration builds with the shared arm64 library
`6c08d0a30f0cab7363fbe428c6be7999a2af997ee8d6eebce4c584d393007eab`.
The reader used the default 1.7B Cantonese profile, LiteRT GPU FP16 and
complete chunks. The local test driver entered the fixture, toggled
diagnostics, selected row two and captured the app's render boundary.
The Fold5 build combined #1062 at 10091545, #1069 at d2b5eece,
#1068 at 3451a375, #1073 at 978f89d8 and #1074 at fd67fc61.
The Tab S9 build preceded the chart color and Stop fixes, using #1062 at
a0d1bb68 and #1074 at f7feec40. Neither is the published APK.

| Device | Test APK SHA-256 |
| --- | --- |
| Fold5 | `7ddf8361110adede012475d75cf26a6a7964724fb99fcfbfb38db0a3ba2f2c48` |
| Tab S9 | `ff850cf2ad939784a5924abe7938d069e9f826dc80f9d9fdef2e285b03054fe4` |
