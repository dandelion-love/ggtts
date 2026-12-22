# ggtts v1.1.2 Android benchmark exception

The Fold8 comparison is deferred. No Fold5 or Tab S9 benchmark bundle is supplied for this release. No results from a previous version count as a pass on this build.

## Measured speed

The [Fold3 development benchmark](https://github.com/dandelion-love/ggtts/issues/1375#issuecomment-7945968245) measured an opt-in CLI setting. Across eight paired runs, persistent CPU workers reduced total render time by 17.3% and produced matching stream hashes in all eight pairs. One text took 238 ms longer to produce its first PCM and had a 60 ms longer maximum gap. These results do not establish a speedup in the Android reader. Its default remains unchanged.

Track matched Android playback, gap and speed results in [#1295](https://github.com/dandelion-love/ggtts/issues/1295) and the release in [#1349](https://github.com/dandelion-love/ggtts/issues/1349).
