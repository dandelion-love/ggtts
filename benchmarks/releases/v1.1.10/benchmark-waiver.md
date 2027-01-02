# ggtts v1.1.10 device check exceptions

This release went out without a complete promotion gate. The maintainer approved each exception below, for v1.1.10 only ([decision](https://github.com/dandelion-love/ggtts/issues/1551#issuecomment-8294171575)). An exception is not a pass.

**Phones and tablets.** No phone or tablet was tested. The Galaxy Z Fold3 functional and speed checks were waived, and there are no readings from the Galaxy Z Fold5 or Tab S9. This checksum-verified record replaces `benchmark-fold5.json`, `benchmark-tabs9.json`, `benchmark-screens.zip` and `timing-replay.zip`. No earlier measurements were substituted.

**GPU checks.** The CUDA and instrument checks were waived. They last passed on [ba6762ae](https://github.com/dandelion-love/ggtts/issues/1444#issuecomment-8092930335), a candidate of v1.1.5. Since v1.1.9 the speech engine splits text in other scripts than Chinese differently, and judges the length of such audio differently ([#1390](https://github.com/dandelion-love/ggtts/issues/1390)). The recorded Chinese cases give the same pieces as before, by tests on a computer's processor. The [exceptions of v1.1.9](https://github.com/dandelion-love/ggtts/blob/main/benchmarks/releases/v1.1.9/benchmark-waiver.md) and the releases before it say what changed earlier.

**Listening.** Nobody has listened to the changed splitting. On an emulator, a speech recognizer heard 100% and 92% of the words in two short English chapters. The recognizer's Cantonese was read by eye only. The limits for audio in other scripts were tested with tones of a set length, not with speech.

**Macs.** The macOS files were tested only on GitHub's shared `macos-15` runner. Nobody has run them on macOS 14, or opened a browser download on a Mac.

**The Android reader.** It was checked only on emulators, which run x86_64 builds on a computer's processor with a test signing key.

* [The reader's main paths on Android 16](https://github.com/dandelion-love/ggtts/actions/runs/53219843015/job/164812958719) passed at [ffda5e4c](https://github.com/dandelion-love/ggtts/commit/ffda5e4c5c8fa9e2776122268fa7de3e7514f836), with reading a book to its end while the app was off screen, and with the notification's buttons and a headset's commands sent by a tool. The release tracker records the checks of the promoted version.
* An emulator makes speech about 70 times slower than it plays. So gaps between sentences and chapters, and the effect of leaving the app on speed, say nothing about a phone.

**Not tested.** Installing the published v1.1.10 over a published earlier version, an in-app update between two published versions, listening in the background on a phone with its battery saver, a real headset or a phone call, the new screens with a screen reader, how long the check of a large model file takes on a phone, and the Android sample on a phone.

This release makes no speed claim for phones or GPUs. See the [release tracker](https://github.com/dandelion-love/ggtts/issues/1551) for the promotion evidence.
