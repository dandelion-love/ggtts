# Tab S9 Android output timing control

The Flutter fixture sent two identical 12,000-frame mono silent PCM pieces at
24 kHz through a real controlled AudioTrack on a Galaxy Tab S9 (SM-X710).
It opened fresh output sessions with diagnostics off and on, then recorded one
second's worth of accepted frames and a head of 24,000 at drain for both.
The [device trace](synthetic-output.jsonl) preserves the diagnostics-on events.
Its SHA-256 is 0d393de5904dca8fc9c2ff12d427c7e93947b3ccd89aaf5d3f67c2de0c5f7e2e.

| Observation | FIFO accepted | Track written | FIFO pending | Verified head |
| --- | ---: | ---: | ---: | ---: |
| Piece 0 | 12,000 | 0 | 12,000 | Unavailable |
| Piece 1 | 24,000 | 0 | 24,000 | Unavailable |
| Drain | 24,000 | 24,000 | 0 | 24,000 |

The control uses synthetic PCM, so the plan and PCM delivery metadata are test
fixtures. The output snapshots come from the real Android FIFO and AudioTrack.
A partial write, backpressure, pause, Stop, failed write, route change, cursor
reset and restart are exercised by the host tests. The device capture covers
one initial route and does not establish physical audibility.

The first APK filled and drained the FIFO but never exposed the cursor. The
initial route callback had advanced the adaptive revision without advancing
the route epoch. The correction compares each counter within its own domain.
The second APK used source b62ff91c5bf478028380320c1339bce7b4397d80 and had SHA-256
5dbb2105f76c9174e846320df0a97fdcc9ebafc6980c908a63574fda9bd32d11.
The [integration fixture](../../../../apps/flutter/integration_test/android_output_timing_test.dart)
was built with the isolated .output111 application suffix and run as Android
user 0. The JSONL contains only the fixture's filtered timing events.
