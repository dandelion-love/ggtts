# Release benchmark results

Every release keeps the reference results of the in-app live-read benchmark profile
([docs/app-benchmark.md](../../docs/app-benchmark.md#the-live-read-profile)) under `<version>/`, so any later build
or phone can be compared with it. Each reference phone runs the profile cold (battery at 33 C or below), unlocked, at
the release commit, with the default model, voice and settings:

```
python apps/flutter/tool/device_flows.py --serial SERIAL --out OUT --flows live-benchmark --cool-to 33
```

and the release keeps, per phone:

* `benchmark-<phone>.json`: the `ggtts-live-benchmark/1` report (profile id and schema, commit, device, temperatures,
  every read);
* `benchmark-<phone>-details-N.png`: the details view, a page at a time.

The reference phones are a Galaxy Z Fold5 (`fold5`) and a Galaxy Tab S9 (`tabs9`). The promotion step attaches the
same files to the GitHub release (the JSON files, and the screenshots as `benchmark-screens.zip`, built with
`zip -j benchmark-screens.zip benchmarks/releases/<version>/benchmark-*-details-*.png`), and the release
notes' "Measured speed" section links them.
