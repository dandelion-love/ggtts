# Rendering convergence

This document tracks the work needed before the shared adaptive listening path and offline book export can become the default Windows experience. The paths below are under development and are not release claims.

## Listening

The shared planner can consume one paragraph at a time. Its playback policy may prefer a short opening at a profile-recognized natural boundary when the output reserve is low; it uses the normal ceiling for offline work. A short preference never forces a cut inside an otherwise intact clause. Reserve is a software queue estimate, not proof of audible continuity.

The incremental renderer currently delivers complete chunks sequentially. It does not yet implement the batched scheduler or frame streaming. It can report a later invalid paragraph after earlier audio has already been delivered. The existing renderer remains the normal route.

For controlled tests only, a build can set `GGTTS_ADAPTIVE_OPENING_CEILING` to a positive text-unit ceiling and enable the existing adaptive buffer setting. This invokes the native shared planner using the buffer clock. An unset or zero build value keeps the existing route. This is an experimental switch, not a recommended setting or a decoder frame size.

Before defaulting the path, test real Windows hardware across passages and longer reads, measure first audible speech and actual playback gaps as well as throughput, listen for phrasing changes, and verify stop, pause, resume, error recovery and text-following behavior. Compare against the current default using the same model and inputs. Determine the opening ceiling from evidence and model capabilities; do not interpret software queue counts as hardware underruns.

## Offline books

The native API can render an EPUB into resumable chapter files without a playback buffer. Manifests pin the loaded model files and speaker. A separate export operation can publish a finished render as a new FLAC or M4B without replacing an existing file; it currently requires filesystem hard-link support. Both operations have cancellation tokens. A Windows build with `GGTTS_EXPERIMENTAL_OFFLINE_EXPORT=true` exposes an experimental export button; it keeps resumable work beside the chosen output. The flow is not enabled by default and has not yet been verified end to end with a real model.

Offline book rendering still plans all chapters up front and renders chunks sequentially. Bounded planning and throughput improvements remain open. The standalone book executable still exists and Windows packaging still includes it. Remove it only after the app export flow, EPUB import, cancellation, resume, model identity, combined-file export and Windows packaging have been verified together.

## Release gate

Do not promote a release on the basis of the experimental paths alone. Finish the user-facing Windows flow, run the targeted and release checks, measure the actual listening experience, review the final diff and follow the repository promotion gate. Remove experimental switches and stale fallback paths when the selected behavior has a verified default.
