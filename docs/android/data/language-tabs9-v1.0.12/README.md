# Tab S9 display language and playback continuity

The isolated Android 16 Tab S9 build started in English with no saved display preference. The probe rendered the public hk-060-b passage and paused its completed playback. It switched to Hong Kong Traditional Chinese through Settings, returned to the reader, then switched back to English and resumed. English was restored in the saved display preference.

The input, reader and player states, completed file, replay options and saved engine options were preserved. The completed audio SHA-256 stayed unchanged. Both locale transitions left the pause position at 1,065 ms. Resume advanced to 1,636 ms in the 16,880 ms file. The app recorded one preparation and one render across the probe. The replay options check covers the completed stage's recorded voice selection. The probe did not validate acoustic onset.

The screenshots contain the Flutter app only. A debug ribbon identifies the isolated build. [Measured checks](result.json) and [capture provenance](capture-provenance.json).

## Reproduce the probe source

Start at public commit 28c1e3432238f240c7ae7451f4a2d8c1ed38ad14. Apply measured-source.patch in an isolated checkout and verify tree 855ff5e39eb377bbf38cba71d69f19c8919a8cc8. Then apply probe.patch. The test-only overlay selects the app's real display preference store and adds preparation and render counters. The display-language-probe flow uses app_flows_test.dart in a debug standalone APK with the .fold1010 suffix. [Measured source adjustment](measured-source.patch) and [probe overlay](probe.patch).
