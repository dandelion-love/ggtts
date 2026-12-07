# Rendering convergence

This document tracks the work needed before the shared adaptive listening path and offline book export can become the default Windows experience. The paths below are under development and are not release claims.

## Listening

The shared planner can consume one paragraph at a time. Its playback policy may prefer a short opening at a profile-recognized natural boundary when the output reserve is low; it uses the normal ceiling for offline work. A short preference never forces a cut inside an otherwise intact clause. Reserve is a software queue estimate, not proof of audible continuity.

The incremental renderer currently delivers complete chunks sequentially. It does not yet implement the batched scheduler or frame streaming. It can report a later invalid paragraph after earlier audio has already been delivered. The existing renderer remains the normal route.

For controlled tests only, a build can set `GGTTS_ADAPTIVE_OPENING_CEILING` to a positive text-unit ceiling and enable the existing adaptive buffer setting. This invokes the native shared planner using the buffer clock. An unset or zero build value keeps the existing route. This is an experimental switch, not a recommended setting or a decoder frame size.

A further controlled build can set `GGTTS_ADAPTIVE_BOUNDARY_PREFETCH=true`. It allows the next sentence to enter the output queue before the previous sentence has drained when queued reserve meets the controller target, or when the input has ended. The default remains the existing sentence fence.

A Windows CPU UI benchmark on 2026-12-06 used the cached 1.7B Q4 model, one fixed passage, one warm-up and three measured reads per arm. Diagnostic builds used a 2,000 ms adaptive wait and a 12-character opening ceiling. Median first software handoff was 6.339 s for the baseline, 4.378 s for adaptive without boundary prefetch, and 4.354 s with prefetch. Median render-wall RTF was 0.695, 0.874 and 0.876 respectively. Missing software output frames were `[0, 0, 0]`, `[0, 480, 720]`, and `[0, 0, 0]` at 24 kHz. These counters do not prove audible continuity, and callback boundaries can race first push and end. The arms ran sequentially, not randomized. This one-paragraph passage tests the short opening and boundary prefetch; it does not establish that paragraph-to-paragraph adaptation improves a longer read. The prefetch result is a candidate for further testing, not a default decision.

A separate exploratory three-paragraph Windows CPU UI read exposed a continuity regression. The existing default handed off first audio at 6.8 s with no missing software frames; the adaptive path with prefetch started at 3.7 s but missed 49,680 frames (2.07 s), and the existing renderer with a 12-character first-chunk ceiling started at 3.3 s but missed 46,080 frames (1.92 s). Render-wall RTF was 0.65, 0.80, and 0.66 respectively. Each arm ran once, sequentially, and these software counters are not a measurement of audible gaps. Neither quick-opening path is ready to become the default; short-passage results alone hid this risk.

A fourth single run used the existing renderer with a 20-character first-chunk ceiling: first handoff 7.1 s, RTF 0.68, and zero missing software frames. On this passage the larger ceiling retained continuity but did not improve startup over the default. These exploratory runs do not establish a general threshold.

A first-chunk-only frame-streaming trial on the same longer passage handed off PCM at 1.1 s but missed 105,360 software frames (4.39 s) and had one UI empty observation, with RTF 0.67. This is one exploratory run. The opening is untrimmed and the handoff may be silence; first audible speech and hardware playback were not measured. This path therefore cannot be selected as a continuity fix from the handoff time.

With a 12-character opening and a fixed 4,000 ms startup reserve, one longer-story run handed off PCM at 3.2 s and reported zero missing software frames, but the output gate produced 91,920 gated-silence frames (3.83 s at 24 kHz) before release. Handoff precedes the gate opening and is not time to audible speech; this result does not establish a startup improvement over the default. Render-wall RTF was 0.67.

With the short opening and explicitly sequential scheduling, one longer-story run handed off first audio at 1.8 s, but missed 81,600 software frames (3.4 s), with three UI empty observations and RTF 0.81. The existing overlapped scheduler can wait for later generation before delivering the first decoded chunk; investigate a fast-first policy without assuming that faster first delivery alone solves continuity.

An unshipped scheduler probe delivered the first chunk before overlapping later chunks. On the same short-opening story it handed off PCM at 1.7 s, had RTF 0.67, and missed 93,360 software frames (3.89 s), with one UI empty observation. It did not meet the continuity goal and the probe was removed. The result is one run and does not prove an audible gap.

A 24-character subsequent chunk ceiling with the short opening also missed 47,280 software frames (1.97 s), with one UI empty observation, 3.2 s first handoff, and RTF 0.67. It did not improve the continuity of this exploratory story compared with the normal-ceiling short-opening run.

Before defaulting the path, test real Windows hardware across passages and longer reads, measure first audible speech and actual playback gaps as well as throughput, listen for phrasing changes, and verify stop, pause, resume, error recovery and text-following behavior. Compare against the current default using the same model and inputs. Determine the opening ceiling from evidence and model capabilities; do not interpret software queue counts as hardware underruns.

## Offline books

The native API can render an EPUB into resumable chapter files without a playback buffer. Manifests pin the loaded model files and speaker. A separate export operation can publish a finished render as a new FLAC or M4B without replacing an existing file; it currently requires filesystem hard-link support. Both operations have cancellation tokens. A Windows build with `GGTTS_EXPERIMENTAL_OFFLINE_EXPORT=true` exposes an experimental export button; it keeps resumable work beside the chosen output. The flow is not enabled by default. A Windows UI integration run with the real cached model and substituted file pickers exported a short EPUB to a 24 kHz mono FLAC; the resulting file was independently inspected. A second Windows UI run cancelled after a completed chunk, verified that no final output was published, then resumed and produced a 52.6-second FLAC. Re-export of a completed work directory also reproduced the original file byte for byte. A Windows UI export of the same retained work to M4B produced 24 kHz mono ALAC with two chapter markers, independently inspected. The M4B writer uses its built-in ALAC encoder; these runs do not establish release packaging or clean-machine behavior.

Offline book rendering still plans all chapters up front and renders chunks sequentially. Bounded planning and throughput improvements remain open. The standalone book executable still exists and Windows packaging still includes it. Remove it only after the app export flow, EPUB import, cancellation, resume, model identity, combined-file export and Windows packaging have been verified together.

## Release gate

Do not promote a release on the basis of the experimental paths alone. Finish the user-facing Windows flow, run the targeted and release checks, measure the actual listening experience, review the final diff and follow the repository promotion gate. Remove experimental switches and stale fallback paths when the selected behavior has a verified default.
