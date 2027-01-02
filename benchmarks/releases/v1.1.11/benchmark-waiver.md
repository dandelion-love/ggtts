# ggtts v1.1.11 device check exceptions

This release went out without a complete promotion gate. The maintainer approved each exception below, for v1.1.11 only ([decision](https://github.com/dandelion-love/ggtts/issues/1558#issuecomment-8309077366)). An exception is not a pass.

**Phones and tablets.** No phone or tablet was tested. So nobody has tried the new first start, the book page or Settings on one. The Galaxy Z Fold3 functional and speed checks were waived, and there are no readings from the Galaxy Z Fold5 or Tab S9. This checksum-verified record replaces `benchmark-fold5.json`, `benchmark-tabs9.json`, `benchmark-screens.zip` and `timing-replay.zip`. No earlier measurements were substituted.

**GPU checks.** The CUDA and instrument checks were waived. They last passed on [ba6762ae](https://github.com/dandelion-love/ggtts/issues/1444#issuecomment-8092930335), a candidate of v1.1.5. The speech engine's source is the same as in v1.1.10. The [exceptions of v1.1.10](https://github.com/dandelion-love/ggtts/blob/main/benchmarks/releases/v1.1.10/benchmark-waiver.md) and the releases before it say what changed earlier.

**Macs.** The macOS files were tested only on GitHub's shared `macos-15` runner. Nobody has run them on macOS 14, or opened a browser download on a Mac.

**The Android reader.** It was checked only on emulators, which run x86_64 builds on a computer's processor with a test signing key.

* [The reader's main paths on Android 16](https://github.com/dandelion-love/ggtts/actions/runs/53305822183/job/165085938730) passed at [9c0eaac0](https://github.com/dandelion-love/ggtts/commit/9c0eaac0e59200ee4e0e2cdbd6a4e7745b5faaaa): 99 screens from the first start to a finished audiobook, in English and in parts in Hong Kong Chinese and large text, with no step missing. The release tracker records the checks of the promoted version.
* An emulator makes speech about 70 times slower than it plays. So gaps between sentences and chapters, and the effect of leaving the app on speed, say nothing about a phone.

**The Windows reader.** Its new setup card, book page and Settings were tested with widget tests and built, and were not opened on a Windows computer.

**Not tested.** Installing the published v1.1.11 over a published earlier version, an in-app update between two published versions, a changed scheduler on a real engine, recording and saving a voice after its labels changed, the new screens with a screen reader, listening in the background on a phone with its battery saver, a real headset or a phone call, and the Android sample on a phone.

This release makes no speed claim for phones or GPUs. See the [release tracker](https://github.com/dandelion-love/ggtts/issues/1578) for the promotion evidence.
