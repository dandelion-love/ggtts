# ggtts v1.1.5 device check exceptions

This release went out without a complete promotion gate for its final candidate. The maintainer approved each exception below, for v1.1.5 only. An exception is not a pass.

**Reference phones.** The Galaxy Z Fold5 and Tab S9 were unavailable, so there are no readings from either ([approval](https://github.com/dandelion-love/ggtts/issues/1444#issuecomment-8089819798)). This checksum-verified record replaces `benchmark-fold5.json`, `benchmark-tabs9.json`, `benchmark-screens.zip` and `timing-replay.zip`. No earlier measurements were substituted.

**Galaxy Z Fold3.** The functional and speed checks on the final candidate have no recorded finish and were waived ([approval](https://github.com/dandelion-love/ggtts/issues/1444#issuecomment-8173217996)). What was measured:

* [An earlier candidate, ba6762ae](https://github.com/dandelion-love/ggtts/issues/1444#issuecomment-8092708523), passed all 14 functional flows. It missed the speed limits at 20, 25, 30 and 60 characters.
* [Interim readings from 630570dd](https://github.com/dandelion-love/ggtts/issues/1444#issuecomment-8093757560) missed the speed limits at 15, 20 and 25 characters. The five longer sizes passed.
* The separate live-playback diagnostic missed its own limits on ba6762ae: two gaps over 0.8 s, the longest 2.112 s, and first audio as late as 16.5 s. The interim run also had two gaps over 0.8 s, the longest 1.90 s.

The ba6762ae run used a debug build of the app, not the signed release.

**GPU checks.** The CUDA and instrument checks passed on [ba6762ae](https://github.com/dandelion-love/ggtts/issues/1444#issuecomment-8092930335) and were not recorded again on the final candidate ([approval](https://github.com/dandelion-love/ggtts/issues/1444#issuecomment-8173217996)).

After ba6762ae, only release notes, release records and their checksums changed. These results cannot establish a speed change or a silence count. See the [release tracker](https://github.com/dandelion-love/ggtts/issues/1444) for the promotion evidence.
