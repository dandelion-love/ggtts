import 'dart:async';

import 'package:flutter/foundation.dart';

import 'ggtts.dart';
import 'resident_model.dart';

/// The existing document-based C API operations needed by a resident reader.
/// This seam allows tests to count calls; it is not another rendering surface.
abstract interface class SharedModelApi {
  int load(
    Map<String, Object?> document,
    void Function(String) notice,
    int? token, {
    required bool withProgress,
  });
  Map<String, Object?> schema();
  Map<String, Object?> capabilities(int handle);
  void render(
    int handle,
    String text,
    Map<String, Object?> options,
    bool Function(Pcm) onPiece,
    int? token,
  );
  void free(int handle);
}

abstract interface class EvidenceModelApi {
  void renderEvidence(
    int handle,
    String text,
    Map<String, Object?> options,
    bool Function(EvidencePiece) onPiece,
    int? token,
  );
}

/// Optional shared native stream; existing model APIs remain compatible.
abstract interface class SharedBoundaryModelApi {
  bool get supportsBoundaryEvents;
  bool get supportsAdaptivePlanning;
  void renderBoundaries(
    int handle,
    String text,
    Map<String, Object?> options,
    bool Function(Pcm, bool provisional) onPiece,
    bool Function(PlannedAudioBoundary) onBoundary,
    int token, {
    int? adaptiveClock,
    int? openingCeiling,
    void Function(int frames, int? rate)? onEventEntry,
    void Function()? onEventExit,
  });
}

abstract interface class ProgressModelApi {
  bool get supportsReadProgress;
  void renderWithProgress(
    int handle,
    String text,
    Map<String, Object?> options,
    bool Function(Pcm) onPiece,
    int token,
    ReadProgressCallback onProgress,
    void Function(String)? onTiming,
  );
}

abstract interface class TimingModelApi {
  bool get supportsReadTiming;
  void renderWithTiming(
    int handle,
    String text,
    Map<String, Object?> options,
    bool Function(Pcm) onPiece,
    int? token,
    void Function(String jsonLine) onTiming,
  );
}

class GgttsModelApi
    implements
        SharedModelApi,
        EvidenceModelApi,
        SharedBoundaryModelApi,
        ProgressModelApi,
        TimingModelApi {
  GgttsModelApi(this.engine);
  final Ggtts engine;

  @override
  int load(
    Map<String, Object?> document,
    void Function(String) notice,
    int? token, {
    required bool withProgress,
  }) => withProgress
      ? engine.loadWithProgress(document, notice, cancellationToken: token)
      : engine.load(document);
  @override
  Map<String, Object?> schema() => engine.optionsSchema();
  @override
  Map<String, Object?> capabilities(int handle) => engine.capabilities(handle);
  @override
  void render(
    int handle,
    String text,
    Map<String, Object?> options,
    bool Function(Pcm) onPiece,
    int? token,
  ) => engine.renderStream(
    handle,
    text,
    options,
    onPiece,
    cancellationToken: token,
  );

  @override
  bool get supportsReadProgress => engine.supportsReadProgress;

  @override
  void renderWithProgress(
    int handle,
    String text,
    Map<String, Object?> options,
    bool Function(Pcm) onPiece,
    int token,
    ReadProgressCallback onProgress,
    void Function(String)? onTiming,
  ) => engine.renderStream(
    handle,
    text,
    options,
    onPiece,
    cancellationToken: token,
    onProgress: onProgress,
    onTiming: onTiming,
  );

  @override
  bool get supportsReadTiming => engine.supportsReadTiming;

  @override
  void renderWithTiming(
    int handle,
    String text,
    Map<String, Object?> options,
    bool Function(Pcm) onPiece,
    int? token,
    void Function(String jsonLine) onTiming,
  ) => engine.renderStream(
    handle,
    text,
    options,
    onPiece,
    cancellationToken: token,
    onTiming: onTiming,
  );
  @override
  void renderEvidence(
    int handle,
    String text,
    Map<String, Object?> options,
    bool Function(EvidencePiece) onPiece,
    int? token,
  ) => engine.renderEvidence(
    handle,
    text,
    options,
    onPiece,
    cancellationToken: token,
  );
  @override
  bool get supportsBoundaryEvents => engine.supportsBoundaryEvents;
  @override
  bool get supportsAdaptivePlanning => engine.supportsAdaptivePlanning;
  @override
  void renderBoundaries(
    int handle,
    String text,
    Map<String, Object?> options,
    bool Function(Pcm, bool provisional) onPiece,
    bool Function(PlannedAudioBoundary) onBoundary,
    int token, {
    int? adaptiveClock,
    int? openingCeiling,
    void Function(int frames, int? rate)? onEventEntry,
    void Function()? onEventExit,
  }) => engine.renderBoundaryStream(
    handle,
    text,
    options,
    onPiece,
    onBoundary,
    cancellationToken: token,
    adaptiveClock: adaptiveClock,
    openingCeiling: openingCeiling,
    onEventEntry: onEventEntry,
    onEventExit: onEventExit,
  );
  @override
  void free(int handle) => engine.free(handle);
}

/// Own on one worker isolate. Each caller supplies its own cancellation token
/// and a stop check backed by an independent controller, not a local Dart flag.
/// Audio output and pending-read files remain owned by the per-read caller.
class SharedEngineSession {
  SharedEngineSession(this.api) {
    _resident = ResidentModel<int>(
      load: (document) => api.load(document, (_) {}, null, withProgress: false),
      release: api.free,
      // Why a read reloaded the engine (logcat: flutter), keys only.
      onReplace: (changed) =>
          debugPrint('ggtts-read: reload, changed ${changed.join(',')}'),
    );
  }
  final SharedModelApi api;
  late final ResidentModel<int> _resident;

  Future<Map<String, Object?>> prepare(
    Map<String, Object?> document, {
    required void Function(String) onProgress,
    required int? cancellationToken,
    required FutureOr<bool> Function() stopped,
  }) => _resident.use(
    document,
    (handle) => {
      'schema': api.schema(),
      'capabilities': api.capabilities(handle),
      'stream_evidence':
          api is GgttsModelApi &&
          (api as GgttsModelApi).engine.supportsEvidence,
    },
    open: (doc) =>
        api.load(doc, onProgress, cancellationToken, withProgress: true),
    cancelled: stopped,
  );

  Future<void> render(
    Map<String, Object?> loadDocument,
    String text,
    Map<String, Object?> renderDocument,
    bool Function(Pcm) onPiece, {
    required int? cancellationToken,
    required FutureOr<bool> Function() stopped,
    Future<bool> Function()? confirmCancellation,
    void Function(int handle)? onReady,
    int Function(int Function())? measureLoad,
    void Function(EvidencePiece)? onEvidence,
    bool Function(PlannedAudioBoundary)? onBoundary,
    void Function(bool available)? onBoundaryAvailability,
    void Function(bool provisional)? onBoundaryPcm,
    void Function(int frames, int? rate)? onBoundaryEventEntry,
    void Function()? onBoundaryEventExit,
    void Function(String jsonLine)? onTiming,
    ReadProgressCallback? onProgress,
    void Function(String reason)? onTimingUnavailable,
    bool requireBoundaries = false,
    int? adaptivePlanningClock,
    int? adaptiveOpeningCeiling,
  }) {
    var callbackFailed = false;
    var renderEntered = false;
    int? renderHandle;
    final load = loadDocument['load'];
    final device = load is Map ? load['device'] : null;
    return _resident.use(
      loadDocument,
      (handle) {
        onReady?.call(handle);
        renderHandle = handle;
        renderEntered = true;
        try {
          bool acceptPiece(Pcm piece) {
            try {
              final accepted = onPiece(piece);
              if (!accepted) callbackFailed = true;
              return accepted;
            } catch (_) {
              callbackFailed = true;
              rethrow;
            }
          }

          void timingUnavailable(String reason) {
            try {
              onTimingUnavailable?.call(reason);
            } catch (_) {
              // Diagnostic status must never interrupt audio delivery.
            }
          }

          final output = renderDocument['output'];
          final raw =
              output is Map &&
              (output['stream'] == 'raw' || output['stream_raw'] == true);
          final render = renderDocument['render'];
          final streamUnit = render is Map ? render['stream_unit'] : null;
          final frameMode = streamUnit == 'frame' || streamUnit == 'frame_all';
          final boundaryApi = api;
          final available =
              onBoundary != null &&
              cancellationToken != null &&
              raw &&
              boundaryApi is SharedBoundaryModelApi &&
              (boundaryApi as SharedBoundaryModelApi).supportsBoundaryEvents;
          onBoundaryAvailability?.call(available);
          if (adaptivePlanningClock != null &&
              (!available ||
                  !(boundaryApi as SharedBoundaryModelApi)
                      .supportsAdaptivePlanning)) {
            throw UnsupportedError('Shared adaptive planning is unavailable.');
          }
          if (requireBoundaries && !available) {
            throw UnsupportedError(
              'Natural-boundary buffering is unavailable for this library or output mode.',
            );
          }
          if (available) {
            if (onTiming != null) {
              timingUnavailable(
                'Boundary streaming owns this read; timing trace unavailable.',
              );
            }
            (boundaryApi as SharedBoundaryModelApi).renderBoundaries(
              handle,
              text,
              renderDocument,
              (piece, provisional) {
                try {
                  onBoundaryPcm?.call(provisional);
                  return acceptPiece(piece);
                } catch (_) {
                  callbackFailed = true;
                  rethrow;
                }
              },
              (boundary) {
                try {
                  final accepted = onBoundary(boundary);
                  if (!accepted) callbackFailed = true;
                  return accepted;
                } catch (_) {
                  callbackFailed = true;
                  rethrow;
                }
              },
              cancellationToken,
              adaptiveClock: adaptivePlanningClock,
              openingCeiling: adaptiveOpeningCeiling,
              onEventEntry: (frames, rate) {
                try {
                  onBoundaryEventEntry?.call(frames, rate);
                } catch (_) {
                  callbackFailed = true;
                  rethrow;
                }
              },
              onEventExit: () {
                try {
                  onBoundaryEventExit?.call();
                } catch (_) {
                  callbackFailed = true;
                  rethrow;
                }
              },
            );
          } else if (onEvidence != null) {
            if (onTiming != null) {
              timingUnavailable(
                'Evidence streaming owns this read; timing trace unavailable.',
              );
            }
            final evidenceApi = api;
            if (evidenceApi is! EvidenceModelApi) {
              throw UnsupportedError("Stream evidence is unavailable.");
            }
            (evidenceApi as EvidenceModelApi).renderEvidence(
              handle,
              text,
              renderDocument,
              (piece) {
                onEvidence(piece);
                return acceptPiece(piece.pcm);
              },
              cancellationToken,
            );
          } else if (raw &&
              !frameMode &&
              onProgress != null &&
              api is ProgressModelApi &&
              (api as ProgressModelApi).supportsReadProgress) {
            if (onTiming != null && cancellationToken == null) {
              timingUnavailable(
                'Timing capture requires a cancellable render. Plan progress remains available.',
              );
            }
            (api as ProgressModelApi).renderWithProgress(
              handle,
              text,
              renderDocument,
              acceptPiece,
              cancellationToken ?? 0,
              onProgress,
              cancellationToken == null ? null : onTiming,
            );
          } else if (onTiming != null && frameMode) {
            timingUnavailable(
              'Frame streaming is unsupported by the timing observer; using the normal frame renderer.',
            );
            api.render(
              handle,
              text,
              renderDocument,
              acceptPiece,
              cancellationToken,
            );
          } else if (onTiming != null) {
            final timingApi = api;
            if (cancellationToken != null &&
                timingApi is TimingModelApi &&
                (timingApi as TimingModelApi).supportsReadTiming) {
              (timingApi as TimingModelApi).renderWithTiming(
                handle,
                text,
                renderDocument,
                acceptPiece,
                cancellationToken,
                onTiming,
              );
            } else {
              timingUnavailable(
                cancellationToken == null
                    ? 'Timing capture requires a cancellable render; using the normal renderer.'
                    : 'Timing observer unavailable; using the normal renderer.',
              );
              api.render(
                handle,
                text,
                renderDocument,
                acceptPiece,
                cancellationToken,
              );
            }
          } else {
            api.render(
              handle,
              text,
              renderDocument,
              acceptPiece,
              cancellationToken,
            );
          }
        } catch (error, stack) {
          // Callback refusal or an exception can also surface as native -5.
          // Keep that error distinct from cooperative token cancellation.
          if (callbackFailed && error is GgttsException && error.code == -5) {
            Error.throwWithStackTrace(PcmCallbackFailure(error), stack);
          }
          rethrow;
        }
      },
      open: (doc) {
        int load() => api.load(doc, (_) {}, null, withProgress: false);
        return measureLoad == null ? load() : measureLoad(load);
      },
      cancelled: stopped,
      retainOnFailure: (error) async {
        bool evict(String reason) {
          debugPrint('ggtts-read: evict, $reason');
          return false;
        }

        if (!renderEntered) return evict('before render');
        if (callbackFailed) return evict('callback failed');
        if (error is ResidentStopped) return evict('late stop');
        if (cancellationToken == null) return evict('no token');
        if (error is! GgttsException || error.code != -5) {
          return evict('render failed');
        }
        if (device != null && device != 'cpu') return evict('non-CPU');
        try {
          if (confirmCancellation != null && !await confirmCancellation()) {
            return evict('controller did not confirm stop');
          }
          if (!await stopped()) return evict('stop not observed');
        } catch (_) {
          return evict('stop check unavailable');
        }
        try {
          final caps = api.capabilities(renderHandle!);
          if (caps['family'] != 'qwen3-tts' || caps['cancellable'] != true) {
            return evict('unsupported engine');
          }
        } catch (_) {
          return evict('capabilities unavailable');
        }
        debugPrint('ggtts-read: retain, confirmed native stop');
        return true;
      },
    );
  }

  Future<void> invalidate() => _resident.invalidate();
  Future<void> close() => _resident.close();
}

class PcmCallbackFailure implements Exception {
  const PcmCallbackFailure(this.cause);
  final Object cause;
  @override
  String toString() => 'Audio callback failed: $cause';
}
