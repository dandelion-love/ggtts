# Paired native hold fixture

This fixture runs the native #1069 core producer at commit `afbe2b852c034e490ff66501225d45161ba5ad73`. It uses two synthetic planned pieces, a joined fake engine, a virtual monotonic clock and a raw PCM sink at 24 kHz. The real `render_plan` path computes the hold and emits progress immediately before each PCM callback. No device or model is required.

Both arms plant the same 1,500 ms generation delay before piece 1. The expected callback offsets are 1,200 and 4,800 ms. Both observed offsets are 1,200 and 6,300 ms. The first callback includes normal punctuation silence of 11,520 samples (480 ms) in both arms. Only the hold-on arm also contains 12,000 trailing hold samples (500 ms). Piece 1 has zero trailing hold in both arms. The speech hashes agree across arms. The hashes use SHA-256 over little-endian f32 PCM. All sample bounds are read-local and end-exclusive.

| Arm | Piece 0 audio | Hold already in the PCM | Wait before piece 1 |
| --- | ---: | ---: | ---: |
| Zero hold | 3,820 ms | 0 ms | 1,280 ms |
| Planned hold | 4,320 ms | 500 ms | 780 ms |

To replay, check out the producer commit in an isolated workspace and copy `paired_raw_native_hold_trace.rs` to `crates/ggtts-core/tests/`. Run `cargo test --locked -p ggtts-core --test paired_raw_native_hold_trace -- --nocapture`. The line beginning `PAIRED_HOLD_TRACE ` contains the output JSON. Compare the parsed value with `paired-native-hold.json`. The harness was run from a source archive with no edits to producer code.

The Flutter paired test reads this producer output, constructs `DeliveryTiming`
values and a synthetic `ggtts-read-timing/1` envelope from its recorded sample
boundaries, and checks that the app and replay reducers yield the same residual
wait in both arms. The envelope is reconstructed for the test; it is not a
native timing trace. Run `flutter test test/paired_native_hold_test.dart` from
`apps/flutter`.
