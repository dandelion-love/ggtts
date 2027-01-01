# ggtts v1.1.8 device check exceptions

This release went out without a complete promotion gate. The maintainer approved each exception below, for v1.1.8 only ([decision](https://github.com/dandelion-love/ggtts/issues/1489)). An exception is not a pass.

**Phones and tablets.** No phone or tablet was tested. The Galaxy Z Fold3 functional and speed checks were waived, and there are no readings from the Galaxy Z Fold5 or Tab S9. This checksum-verified record replaces `benchmark-fold5.json`, `benchmark-tabs9.json`, `benchmark-screens.zip` and `timing-replay.zip`. No earlier measurements were substituted.

**GPU checks.** The CUDA and instrument checks were waived. They last passed on [ba6762ae](https://github.com/dandelion-love/ggtts/issues/1444#issuecomment-8092930335), a candidate of v1.1.5. Since then the engine's crates changed in how the book exporter publishes its finished file and releases its work folder's lock, how `ggtts-render` compares a duration report's folder with the report folder, the new `ggtts-render --benchmark`, and the build settings for Apple computers. Some tests also changed.

**Macs.** The macOS files were tested only on GitHub's shared `macos-15` runner, at da981edf: [the test suite](https://github.com/dandelion-love/ggtts/actions/runs/53067824105/job/164329489330), [the archive, which rendered one line with the default Cantonese model](https://github.com/dandelion-love/ggtts/actions/runs/53067824105/job/164329489334), and [the Python wheel](https://github.com/dandelion-love/ggtts/actions/runs/53067824105/job/164329489371). Nobody has run them on macOS 14, or opened a browser download on a Mac.

**The benchmark report.** `ggtts-render --benchmark` was run with the real default model only on a Linux computer without a GPU. On Windows and macOS, automated tests ran it with a test engine that uses no model.

**The Android reader.** It was checked only on emulators, which run x86_64 builds on a computer's processor with a test signing key.

* [The reader's main paths on Android 16](https://github.com/dandelion-love/ggtts/actions/runs/53067824105/job/164332975034) passed at [da981edf](https://github.com/dandelion-love/ggtts/commit/da981edfd53446ef6ccc91c3a13b963da4f3dbab). That includes reinstalling the app, allowing the model folder again and loading the model without a download.
* Choosing v0.0.6 while v0.0.5 is installed was tested only with small stand-in files, not with the real models.
* The repaired low-memory warning was tested only in a widget test. It did not come up in the emulator runs.
* After these emulator runs, the play area changed: the "Frequency samples" strip and the sentence about Speak and Render were removed, and a button for the reading language was added ([#1492](https://github.com/dandelion-love/ggtts/issues/1492), [#1493](https://github.com/dandelion-love/ggtts/issues/1493)). The release tracker records the checks of the promoted version.
* The in-app update passed at da981edf on Android [11](https://github.com/dandelion-love/ggtts/actions/runs/53067824105/job/164345792757), [14](https://github.com/dandelion-love/ggtts/actions/runs/53067824105/job/164345792720) and [16](https://github.com/dandelion-love/ggtts/actions/runs/53067824105/job/164332975061). The first attempts on 11 and 14 failed. On 11, GitHub refused the version check. On 14, the reader said that it was in use and did not start the update. The cause is not known ([#1479](https://github.com/dandelion-love/ggtts/issues/1479)).

**Not tested.** Installing the published v1.1.8 over a published earlier version, and an in-app update between two published versions.

This release makes no speed claim for phones or GPUs. See the [release tracker](https://github.com/dandelion-love/ggtts/issues/1489) for the promotion evidence.
