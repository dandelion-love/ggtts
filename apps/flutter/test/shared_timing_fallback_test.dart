import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/shared_engine_session.dart';

class TimingRouteApi
    implements
        SharedModelApi,
        TimingModelApi,
        EvidenceModelApi,
        SharedBoundaryModelApi {
  TimingRouteApi({this.timing = true, this.boundaries = true});
  final bool timing, boundaries;
  int legacyCalls = 0, timingCalls = 0, evidenceCalls = 0, boundaryCalls = 0;

  @override
  int load(
    Map<String, Object?> document,
    void Function(String) notice,
    int? token, {
    required bool withProgress,
  }) => 1;
  @override
  Map<String, Object?> schema() => const {};
  @override
  Map<String, Object?> capabilities(int handle) => const {};
  @override
  void free(int handle) {}
  @override
  bool get supportsReadTiming => timing;
  @override
  bool get supportsBoundaryEvents => boundaries;
  @override
  bool get supportsAdaptivePlanning => boundaries;
  @override
  void render(
    int handle,
    String text,
    Map<String, Object?> options,
    bool Function(Pcm) onPiece,
    int? token,
  ) {
    legacyCalls++;
  }

  @override
  void renderWithTiming(
    int handle,
    String text,
    Map<String, Object?> options,
    bool Function(Pcm) onPiece,
    int? token,
    void Function(String) onTiming,
  ) {
    timingCalls++;
    onTiming('{"ev":"fixture"}');
  }

  @override
  void renderEvidence(
    int handle,
    String text,
    Map<String, Object?> options,
    bool Function(EvidencePiece) onPiece,
    int? token,
  ) {
    evidenceCalls++;
  }

  @override
  void renderBoundaries(
    int handle,
    String text,
    Map<String, Object?> options,
    bool Function(Pcm, bool) onPiece,
    bool Function(PlannedAudioBoundary) onBoundary,
    int token, {
    int? adaptiveClock,
    int? openingCeiling,
    void Function(int, int?)? onEventEntry,
    void Function()? onEventExit,
  }) {
    boundaryCalls++;
  }
}

class ProgressRouteApi extends TimingRouteApi implements ProgressModelApi {
  @override
  bool get supportsReadProgress => true;
  final calls = <bool>[];
  @override
  void renderWithProgress(
    int handle,
    String text,
    Map<String, Object?> options,
    bool Function(Pcm) onPiece,
    int token,
    ReadProgressCallback onProgress,
    void Function(String)? onTiming,
  ) {
    calls.add(onTiming != null);
    onProgress(0, 4, 1200, 0);
    onTiming?.call('{}');
  }
}

Future<List<String>> _render(
  TimingRouteApi api, {
  Map<String, Object?> render = const {},
  bool evidence = false,
  bool boundary = false,
  int? cancellationToken = 7,
  bool captureTiming = true,
  ReadProgressCallback? progress,
}) async {
  final session = SharedEngineSession(api);
  final unavailable = <String>[];
  await session.render(
    const {
      'load': {'model': 'fixture'},
    },
    'fixture text',
    render,
    (_) => true,
    cancellationToken: cancellationToken,
    stopped: () => false,
    onProgress: progress,
    onTiming: captureTiming ? (_) {} : null,
    onTimingUnavailable: captureTiming ? unavailable.add : null,
    onEvidence: evidence ? (_) {} : null,
    onBoundary: boundary ? (_) => true : null,
  );
  await session.close();
  return unavailable;
}

void main() {
  test('full chunk plans arrive independently of tracing and never replace windows', () async {
    final api = ProgressRouteApi();
    const raw = {
      'output': {'stream': 'raw'},
    };
    final plans = <int>[];
    void progress(int kind, int n, int ms, int hz) {
      expect((kind, ms, hz), (0, 1200, 0));
      plans.add(n);
    }

    for (final traced in [false, true]) {
      await _render(
        api,
        render: raw,
        captureTiming: traced,
        progress: progress,
      );
    }
    await _render(api, render: raw, boundary: true, progress: progress);
    await _render(api, render: raw, evidence: true, progress: progress);
    await _render(
      api,
      render: {
        ...raw,
        'render': {'stream_unit': 'frame'},
      },
      captureTiming: false,
      progress: progress,
    );
    expect(plans, [4, 4]);
    expect(api.calls, [false, true]);
    expect((api.boundaryCalls, api.evidenceCalls, api.legacyCalls), (1, 1, 1));
    final missing = await _render(
      api,
      render: raw,
      cancellationToken: null,
      progress: progress,
    );
    expect(missing.single, contains('cancellable'));
    expect(api.calls, [false, true, false]);
    final old = TimingRouteApi();
    await _render(old, render: raw, progress: progress, captureTiming: false);
    expect(old.legacyCalls, 1);
    expect(plans, [4, 4, 4]);
  });

  test('timing is used for supported chunk mode', () async {
    final api = TimingRouteApi();
    final unavailable = await _render(api);
    expect(api.timingCalls, 1);
    expect(api.legacyCalls, 0);
    expect(unavailable, isEmpty);
  });

  test('missing timing capability preserves the legacy render', () async {
    final api = TimingRouteApi(timing: false);
    final unavailable = await _render(api);
    expect(api.legacyCalls, 1);
    expect(api.timingCalls, 0);
    expect(unavailable.single, contains('observer unavailable'));
  });

  test('frame and frame_all preserve the normal renderer', () async {
    for (final mode in ['frame', 'frame_all']) {
      final api = TimingRouteApi();
      final unavailable = await _render(
        api,
        render: {
          'render': {'stream_unit': mode},
        },
      );
      expect(api.legacyCalls, 1, reason: mode);
      expect(api.timingCalls, 0, reason: mode);
      expect(unavailable.single, contains('Frame streaming'));
    }
  });

  test(
    'diagnostics off keeps the ordinary renderer in every stream unit',
    () async {
      for (final mode in ['chunk', 'frame', 'frame_all']) {
        final api = TimingRouteApi();
        final unavailable = await _render(
          api,
          render: {
            'render': {'stream_unit': mode},
          },
          captureTiming: false,
        );
        expect(api.legacyCalls, 1, reason: mode);
        expect(api.timingCalls, 0, reason: mode);
        expect(unavailable, isEmpty, reason: mode);
      }
    },
  );

  test(
    'boundary and evidence routes keep precedence and report unavailable',
    () async {
      final boundary = TimingRouteApi();
      final boundaryUnavailable = await _render(
        boundary,
        render: {
          'output': {'stream': 'raw'},
        },
        boundary: true,
      );
      expect(boundary.boundaryCalls, 1);
      expect(boundary.timingCalls, 0);
      expect(boundaryUnavailable.single, contains('Boundary streaming'));

      final evidence = TimingRouteApi(boundaries: false);
      final evidenceUnavailable = await _render(evidence, evidence: true);
      expect(evidence.evidenceCalls, 1);
      expect(evidence.timingCalls, 0);
      expect(evidenceUnavailable.single, contains('Evidence streaming'));
    },
  );

  test(
    'non-cancellable reads preserve rendering and name unavailable timing',
    () async {
      final api = TimingRouteApi();
      final unavailable = await _render(api, cancellationToken: null);
      expect(api.legacyCalls, 1);
      expect(api.timingCalls, 0);
      expect(unavailable.single, contains('cancellable render'));
    },
  );
}
