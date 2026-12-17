# Tab S9 reader playback and matched generation probe

On an SM-X710 running Android 16 on USB power, the isolated standalone debug
APK at app commit `e31621c4359885a1580cbf0f9304713c65a5a2d0` completed six
reads of three public `live-read-1` fixtures using `hk_voice_343` and observed
LiteRT GPU FP16. [Machine receipt](s9-results.json)

| Fixture | Unicode scalars | Speak RTF | Render RTF |
| --- | ---: | ---: | ---: |
| hk-025-c | 25 | 0.758 | 0.725 |
| hk-060-b | 59 | 0.690 | 0.649 |
| hk-100-c | 98 | 0.513 | 0.452 |

Generation elapsed starts at renderer stream start and ends when the renderer
returns after its last callback. It includes PCM capture and any live callback
backpressure. Model load, output drain and FLAC finalization fall outside this
interval. RTF divides elapsed by captured PCM duration. The probe sampled one
pair per size after a warm-up. Battery changed from 26.0 to 26.1 C and the
current thermal HAL AP sensor changed from 28.1 to 44.8 C. Conditions varied
by read. The official live profile separately measures live delivery and
estimates gaps. This probe measures no audible gaps or speaker presentation.

The native player advanced after explicit Play on each path. Pause held at
1,166 ms for Speak and 1,196 ms for Render. Seek reached 8,440 ms, restart reset
to zero, and resumed playback reached the 16,880 ms file duration on both paths.
Playback added no renderer invocation. Stop during a separate Render left no
playable or finalized stage. The player discovers total duration on first
explicit Play, so the idle screenshot displays Unavailable for total time.

| Path | Idle | Playing | Paused after seek | Ended |
| --- | --- | --- | --- | --- |
| Speak | [Idle](completed-speak-idle.png) | [Playing](completed-speak-playing.png) | [Paused](completed-speak-paused-seek.png) | [Ended](completed-speak-ended.png) |
| Render | [Idle](completed-render-idle.png) | [Playing](completed-render-playing.png) | [Paused](completed-render-paused-seek.png) | [Ended](completed-render-ended.png) |

The first probe completed one pair, then stopped on a harness assertion that
incorrectly required the total duration before first Play. Those timings are
excluded. A replacement build was prepared but never installed. The final
receipt uses the corrected assertion on a fresh standalone launch. It captures
the success and Stop paths before the later player stream-error cleanup and
silent-progress integration fixes. It does not establish physical verification
of those later fixes or of the final release build.

## Reproduce

From a clean disposable checkout of the pinned app revision, apply
[probe.patch](probe.patch) at the repository root. Use the pinned public model,
codec and LiteRT codec files from the machine receipt. Stage the Android arm64
native bundle in `apps/flutter/android/app/src/main/jniLibs/arm64-v8a/` and check
the FFI digest against the receipt. The stock native sources match the v1.0.11
baseline for this probe. The APK may have a different signature on another
host. Use a separate isolated application ID and an exact model folder grant.

```sh
git apply --check /path/to/probe.patch
git apply /path/to/probe.patch
cd apps/flutter
GGTTS_APPLICATION_ID_SUFFIX=.fold1010 flutter build apk --debug --target-platform android-arm64 --target integration_test/app_flows_test.dart --dart-define=FLOW_ONLY=render-speak-probe --dart-define=FLOW_RUN_ID=local-s9-probe --dart-define=GGTTS_GIT_REV=e31621c4359885a1580cbf0f9304713c65a5a2d0
```

On Windows, set `GGTTS_APPLICATION_ID_SUFFIX` in PowerShell before calling
Flutter. Verify the APK package, signer and native digest before installing
it on a test device. Launch its `MainActivity` as a standalone app with the
verified public model already prepared. Use a unique run ID and fresh fixture
stages so saved replay cannot satisfy the Speak measurements. The overlay
rejects replay when a new renderer invocation is missing. Read the report
and screenshots using `adb exec-out run-as <isolated-package> cat
files/ui-flows/report.json` and the screenshot paths listed there. Sample
battery temperature and the current thermal HAL AP sensor before and after
the reads. Verify the evidence hashes in [SHA256SUMS.txt](SHA256SUMS.txt).
