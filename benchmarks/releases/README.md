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

The reference phones are a Galaxy Z Fold5 (`fold5`) and a Galaxy Tab S9 (`tabs9`). Commit the two JSON reports,
`benchmark-screens.zip`, `timing-replay.zip` and their entries in `SHA256SUMS.txt` under the version directory before
tagging. The tag workflow verifies each file against that inventory, copies the four public assets into `dist/`,
attests them with the release archives, and passes their recorded sums to `verify-published`. The release notes'
"Measured speed" section links the published assets. Do not attach them manually after publication.

## Device waivers

A release promoted with `scripts/rc_gate.py --device-waiver` records the waiver in its `rc-gate.json`, under
`device`: the reason (`waiver`), what it covered (`scope`), who gave it and when, and the device run it waived
(`without_waiver`). There are two scopes:

* `speed`, the default, waives only the speed bars and baseline comparisons. Every functional flow must still have
  passed on the gated commit.
* `stage` waives the whole device stage, so the release may have had no passing device run at all.

Each release's own notes say which it used. The scope of these releases:

| Release | Waiver | Functional flows | Record |
|---|---|---|---|
| v1.0.10 | speed only | 11 of 11 passed on the Fold5 | [README](v1.0.10/README.md) |
| v1.0.11 | speed only (two Fold5 comparisons) | 12 of 12 passed | [README](v1.0.11/README.md) |
| v1.0.13 | whole stage: device checks and speed | waived, none recorded | [benchmark-waiver.md](v1.0.13/benchmark-waiver.md) |
| v1.0.14 | speed only | 12 of 12 passed on the Fold3 | [benchmark-waiver.md](v1.0.14/benchmark-waiver.md) |
| v1.1.0 | speed only | 14 of 14 passed on the Fold3 | [benchmark-waiver.md](v1.1.0/benchmark-waiver.md) |
| v1.1.1 | speed only; the last gate, after the notes were added, waived the whole stage | 14 of 14 passed on the Fold3, on 74ef0bbd | [promotion](https://github.com/dandelion-love/ggtts/pull/1380), [benchmark-waiver.md](v1.1.1/benchmark-waiver.md) |
| v1.1.2 | whole stage: device checks and speed | waived, no phone run | [rc-gate.json in the promotion](https://github.com/dandelion-love/ggtts/pull/1386), [benchmark-waiver.md](v1.1.2/benchmark-waiver.md) |
| v1.1.3 | speed; the promotion's `rc-gate.json` has the final scope | 13 of 13 passed on the Fold3, on 221fa1d4, without the fresh install | [benchmark-waiver.md](v1.1.3/benchmark-waiver.md) |
| v1.1.5 | whole stage: device checks and speed; also the GPU rerun | waived on the final candidate; 14 of 14 passed on the Fold3, on ba6762ae, which missed its speed limits | [benchmark-waiver.md](v1.1.5/benchmark-waiver.md) |
| v1.1.6 | whole stage: device checks and speed; also the GPU rerun | waived, no phone run; emulator checks only | [benchmark-waiver.md](v1.1.6/benchmark-waiver.md) |
| v1.1.7 | whole stage: device checks and speed; also the GPU rerun | waived, no phone run; emulator checks and a shared Mac only | [benchmark-waiver.md](v1.1.7/benchmark-waiver.md) |
| v1.1.8 | whole stage: device checks and speed; also the GPU rerun | waived, no phone run; emulator checks and a shared Mac only | [benchmark-waiver.md](v1.1.8/benchmark-waiver.md) |
| v1.1.9 | whole stage: device checks and speed; also the GPU rerun | waived, no phone run; emulator checks and a shared Mac only | [benchmark-waiver.md](v1.1.9/benchmark-waiver.md) |
| v1.1.10 | whole stage: device checks and speed; also the GPU rerun | waived, no phone run; emulator checks and a shared Mac only | [benchmark-waiver.md](v1.1.10/benchmark-waiver.md) |
| v1.1.11 | whole stage: device checks and speed; also the GPU rerun | waived, no phone run; emulator checks and a shared Mac only | [benchmark-waiver.md](v1.1.11/benchmark-waiver.md) |

## Reference benchmarks only

The [v1.1.4 exception](v1.1.4/benchmark-waiver.md) covers only the unavailable Fold5 and Tab S9 reports, screenshots
and replay. The Fold3 functional and speed gates still apply.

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

## Timing trace replay

Take a release's replay archive and checksum inventory from the repository at the
release tag, then verify before unpacking:

```sh
git show v1.0.10:benchmarks/releases/v1.0.10/timing-replay.zip > timing-replay.zip
git show v1.0.10:benchmarks/releases/v1.0.10/SHA256SUMS.txt > SHA256SUMS.txt
sha256sum --ignore-missing -c SHA256SUMS.txt
unzip timing-replay.zip -d replay-download
cd replay-download/apps/flutter
dart run tool/replay_read_timing.dart --bundle ../../timing-replay --out ../../replayed
```

The archive contains the replay tool and its fixture alongside `timing-replay/`.
The command above uses those archived sources and needs no model or phone.

A release with timing diagnostics stores a hash-pinned, text-free bundle under
`<version>/timing-replay/`. Build it from each measured
`device_flows.py --flows live-benchmark` output directory, assigning a stable
device label and a distinct attempt label to every run:

```sh
python apps/flutter/tool/build_read_timing_bundle.py \
  --out benchmarks/releases/v1.0.10/timing-replay \
  --run fold5 gate-1 /path/to/fold5-gate-1 \
  --run tabs9 gate-1 /path/to/tabs9-gate-1
cd apps/flutter
dart run tool/replay_read_timing.dart \
  --bundle ../../benchmarks/releases/v1.0.10/timing-replay \
  --out ../../benchmarks/releases/v1.0.10/timing-replay-replayed
```

The builder copies each per-read JSONL trace, emits a separate pinned fixture
catalog without text, and records SHA-256 values for the catalog and every trace.
The manifest records settings and profile hashes, app and native revisions,
device model, decoder, model identity, seed state, clock units, thermal readings,
timeouts, run gate status and per-read completion. A missing trace remains indexed
as unavailable; the builder never fills in missing history. It refuses a
completed read without a trace.

The offline Dart command uses the same Flutter-free reducer as the app. It checks
payload digests, safe paths, fixture coverage, read IDs, clock origins, sample
ranges and equality with the app's exported snapshot. It writes one JSON, SVG and HTML detail page
per selected read, a device summary, an outlier index and an accessible HTML
overview. The adjacent replay-manifest.json pins every generated report and SVG.
The SVG includes deadline, arrival and shortage values; presentation
remains unknown when no validated cursor was recorded. Use
`--device`, `--attempt` and `--fixture` together to replay a selected read.
The command needs only Dart and the downloaded bundle; it does not load a model,
connect to a phone or use the network.

v1.0.9 predates these event traces. Its summaries remain readable as legacy
reports but are not upgraded into synthetic timing history.
