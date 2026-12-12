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

## Release timings

Every release also records how long each of its stages took, as start and end times in UTC
([scripts/release_timings.py](../../scripts/release_timings.py)):

| Stage | Recorded by | Where |
|---|---|---|
| Device gate | `scripts/rc_gate.sh`, from the device report's own run (`apps/flutter/tool/device_flows.py` writes `started` and `finished`), or timed by the gate when it runs the flows itself | `rc-gate.json`, `stages.device_gate` |
| CUDA gate | `scripts/rc_gate.sh`: the GPU probes and the instrument proof | `rc-gate.json`, `stages.cuda_gate` |
| Changelog | git: from the author time of the commit that added the tag's `## <tag>` heading to the merge of its pull request into rc | `release-timings.json` |
| Promotion | git: from the author time of the promotion branch's commit to the merge of the promotion pull request (the tag's commit) | `release-timings.json` |
| Release build | the release workflow: from the tag's push to the start of its publish job (the smoke jobs included) | `release-timings.json` |
| Asset upload | the release workflow: `scripts/publish_release.sh` | `release-timings.json` |

The release workflow attaches `release-timings.json` to the release, attested and checked like the other assets. Once
the release is published, put the promotion's `rc-gate.json` beside it and print every stage and the total:

```
gh release download vX.Y.Z -p release-timings.json
python3 scripts/release_timings.py render --markdown rc-gate.json release-timings.json
```

and paste the table into `<version>/README.md` under "Release timings". The command exits 1, naming the stage, when a
stage has no start or end, a time has no timezone, or a stage ends before it starts. The total is the wall-clock time
from the first recorded start to the last recorded end, so it includes any wait between stages; the line also gives
the stages' sum.
