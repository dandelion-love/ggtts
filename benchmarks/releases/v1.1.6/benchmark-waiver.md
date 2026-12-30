# ggtts v1.1.6 device check exceptions

This release went out without a complete promotion gate. The maintainer approved each exception below, for v1.1.6 only ([decision](https://github.com/dandelion-love/ggtts/issues/1461)). An exception is not a pass.

**Phones and tablets.** No phone or tablet was tested. The Galaxy Z Fold3 functional and speed checks were waived, and there are no readings from the Galaxy Z Fold5 or Tab S9. This checksum-verified record replaces `benchmark-fold5.json`, `benchmark-tabs9.json`, `benchmark-screens.zip` and `timing-replay.zip`. No earlier measurements were substituted.

**GPU checks.** The CUDA and instrument checks passed on [ba6762ae](https://github.com/dandelion-love/ggtts/issues/1444#issuecomment-8092930335), a candidate of v1.1.5, and were not repeated. After it, the engine's crates changed only in how the book exporter publishes its finished file and releases its work folder's lock.

**What was tested instead, on emulators,** at [9d9fab56](https://github.com/dandelion-love/ggtts/commit/9d9fab5651e758ea3c386566d128039483f54376). After that commit, only release notes, release records, their checksums and the release workflow's list of exceptions changed. The emulators run x86_64 builds on a computer's processor, with a test signing key. They show that the steps work. They say nothing about speed, sound, arm64 or a manufacturer's own screens.

* [The reader's main paths on Android 16](https://github.com/dandelion-love/ggtts/actions/runs/52768592233/job/163335762344), from a fresh install: downloading the voice, reading aloud, making a recording, opening a book and exporting a one-sentence audiobook to a folder. No step was missing. Nobody listened to the results as part of this check.
* The in-app update on Android [11](https://github.com/dandelion-love/ggtts/actions/runs/52768592233/job/163335762497), [14](https://github.com/dandelion-love/ggtts/actions/runs/52768592233/job/163335762335) and [16](https://github.com/dandelion-love/ggtts/actions/runs/52768592233/job/163335762274): the permission page, a cancelled and a repeated prompt, an altered download, and a completed update. It went between two test builds from a local server, and kept the one file and the one setting that it checked.

**Not tested.** Installing the published v1.1.6 over a published earlier version, keeping saved reads across an update, and an in-app update between two published versions.

This release makes no speed claim. See the [release tracker](https://github.com/dandelion-love/ggtts/issues/1461) for the promotion evidence.
