# ggtts v1.1.7 device check exceptions

This release went out without a complete promotion gate. The maintainer approved each exception below, for v1.1.7 only ([decision](https://github.com/dandelion-love/ggtts/issues/1480)). An exception is not a pass.

**Phones and tablets.** No phone or tablet was tested. The Galaxy Z Fold3 functional and speed checks were waived, and there are no readings from the Galaxy Z Fold5 or Tab S9. This checksum-verified record replaces `benchmark-fold5.json`, `benchmark-tabs9.json`, `benchmark-screens.zip` and `timing-replay.zip`. No earlier measurements were substituted.

**GPU checks.** The CUDA and instrument checks were waived. They last passed on [ba6762ae](https://github.com/dandelion-love/ggtts/issues/1444#issuecomment-8092930335), a candidate of v1.1.5. Since then the engine's crates changed in how the book exporter publishes its finished file and releases its work folder's lock, how `ggtts-render` compares a duration report's folder with the report folder, and the build settings for Apple computers. Two tests also changed.

**Macs.** The macOS files were tested only on GitHub's shared `macos-15` runner, at [4dd93435](https://github.com/dandelion-love/ggtts/commit/4dd934359304066d445fb0c7859e77580e3d09f7): [the test suite](https://github.com/dandelion-love/ggtts/actions/runs/52926695426/job/163879643115), [the archive, which rendered one line with the default Cantonese model](https://github.com/dandelion-love/ggtts/actions/runs/52926695426/job/163879642741), and [the Python wheel](https://github.com/dandelion-love/ggtts/actions/runs/52926695426/job/163879642614). Nobody has run them on macOS 14, or opened a browser download on a Mac.

**The Android reader.** Its app code is the same as in v1.1.6, and it was checked only on emulators, which run x86_64 builds on a computer's processor with a test signing key.

* [The reader's main paths on Android 16](https://github.com/dandelion-love/ggtts/actions/runs/52768592233/job/163335762344) were last walked for v1.1.6, and not again.
* The in-app update passed at 4dd93435 on Android [11](https://github.com/dandelion-love/ggtts/actions/runs/52926695426/job/163879703332), [14](https://github.com/dandelion-love/ggtts/actions/runs/52926695426/job/163879641455) and [16](https://github.com/dandelion-love/ggtts/actions/runs/52926695426/job/163879641247). The first attempts on 14 and 16 failed. On 16, GitHub refused the version check. On 14, the reader said that it was in use and did not start the update. The cause is not known ([#1479](https://github.com/dandelion-love/ggtts/issues/1479)).

**Not tested.** Installing the published v1.1.7 over a published earlier version, and an in-app update between two published versions.

This release makes no speed claim for phones or GPUs. See the [release tracker](https://github.com/dandelion-love/ggtts/issues/1480) for the promotion evidence.
