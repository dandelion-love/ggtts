# ggtts v1.1.9 device check exceptions

This release went out without a complete promotion gate. The maintainer approved each exception below, for v1.1.9 only ([decision](https://github.com/dandelion-love/ggtts/issues/1499#issuecomment-8275114107)). An exception is not a pass.

**Phones and tablets.** No phone or tablet was tested. The Galaxy Z Fold3 functional and speed checks were waived, and there are no readings from the Galaxy Z Fold5 or Tab S9. This checksum-verified record replaces `benchmark-fold5.json`, `benchmark-tabs9.json`, `benchmark-screens.zip` and `timing-replay.zip`. No earlier measurements were substituted.

**GPU checks.** The CUDA and instrument checks were waived. They last passed on [ba6762ae](https://github.com/dandelion-love/ggtts/issues/1444#issuecomment-8092930335), a candidate of v1.1.5. The speech engine, the command line tools and the language bindings have the same source as in v1.1.8, whose [exceptions](https://github.com/dandelion-love/ggtts/blob/main/benchmarks/releases/v1.1.8/benchmark-waiver.md) say what changed before it.

**Macs.** The macOS files were tested only on GitHub's shared `macos-15` runner. Nobody has run them on macOS 14, or opened a browser download on a Mac.

**The Android reader.** It was checked only on emulators, which run x86_64 builds on a computer's processor with a test signing key.

* [The reader's main paths on Android 16](https://github.com/dandelion-love/ggtts/actions/runs/53097804440/job/164427515296) passed at [b85cdac0](https://github.com/dandelion-love/ggtts/commit/b85cdac0b961beb5e4c7f13caef9f4e511c8fce2). All the new screens were seen in English. In Chinese, only the main page with a loaded model, Settings and the benchmark question were seen, the first two also with large text.
* After that, three changes were made: the page no longer moves when text is shared during a read, the device log names what holds an app update back, and an app update downloads in the background. The release tracker records the checks of the promoted version.
* The in-app update can stop and say that ggtts is in use when it is not. That happened again on Android 14 when b85cdac0 was tested. The same test passed on Android [11](https://github.com/dandelion-love/ggtts/actions/runs/53097804440/job/164427515287) and [16](https://github.com/dandelion-love/ggtts/actions/runs/53097804440/job/164427515527). The cause is not known ([#1479](https://github.com/dandelion-love/ggtts/issues/1479)).

**Not tested.** Installing the published v1.1.9 over a published earlier version, an in-app update between two published versions, the new screens with a screen reader, and an update download with the screen off. On the emulators, ggtts was only sent to the background.

This release makes no speed claim for phones or GPUs. See the [release tracker](https://github.com/dandelion-love/ggtts/issues/1499) for the promotion evidence.
