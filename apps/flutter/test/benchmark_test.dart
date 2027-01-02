import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/benchmark.dart';
import 'package:ggtts_app/main.dart';
import 'package:material_ui/material_ui.dart';

import 'support/reader_menu.dart';

void main() {
  test('a complete run divides render wall by delivered audio', () {
    final run = benchmarkRun(
      index: 1,
      warmup: false,
      completed: true,
      readyMs: 400,
      firstOutputMs: 1800,
      renderWallUs: 5000000,
      audioMs: 10000,
      readWallMs: 12000,
      modelReused: true,
      truncated: false,
    );
    expect(run['render_wall_rtf'], 0.5);
    expect(run['first_software_output_ms'], 1800);
    expect(run['read_through_drain_ms'], 12000);
    expect(run['status'], 'complete');
  });
  test('an incomplete or truncated read never reports a misleading RTF', () {
    for (final args in [(false, false), (true, true)]) {
      final run = benchmarkRun(
        index: 0,
        warmup: true,
        completed: args.$1,
        readyMs: null,
        firstOutputMs: null,
        renderWallUs: 5000000,
        audioMs: 10000,
        readWallMs: 12000,
        modelReused: null,
        truncated: args.$2,
        error: 'stopped',
      );
      expect(run['render_wall_rtf'], isNull);
      expect(run['error'], 'Read did not complete; see the app error.');
      expect(run['warmup'], isTrue);
    }
  });
  test('passage has a stable identifier and digest', () {
    expect(benchmarkPassageId, 'cantonese-story-1');
    expect(
      benchmarkPassageSha256,
      '49bc92fad118e073ea6263e3c5f05789ceb41a02c2e9b598e730c4e42c337e53',
    );
  });
  test('median excludes warm-up, failures and missing metrics', () {
    final runs = <Map<String, Object?>>[
      {'warmup': true, 'status': 'complete', 'render_wall_rtf': 99.0},
      {'warmup': false, 'status': 'complete', 'render_wall_rtf': 0.8},
      {'warmup': false, 'status': 'complete', 'render_wall_rtf': 0.6},
      {'warmup': false, 'status': 'incomplete', 'render_wall_rtf': 10.0},
    ];
    expect(benchmarkMedian(runs, 'render_wall_rtf'), closeTo(0.7, 0.00001));
    expect(benchmarkMedian(runs, 'missing'), isNull);
  });
  test('shareable controls and errors exclude arbitrary user content', () {
    const secret = '/private/person/story?token=secret';
    final safe = benchmarkSafeDocument({
      'render': {
        'seed': 42,
        'scheduler': 'batched',
        'split_at_sentence_end': true,
        'instruct': secret,
        'seed_salt': secret,
        'steer': secret,
        'stream_unit': secret,
      },
      'output': {'stream': 'raw', 'path': secret},
    });
    expect(safe.toString(), isNot(contains(secret)));
    expect((safe['render'] as Map)['seed'], 42);
    expect((safe['render'] as Map)['scheduler'], 'batched');
    expect(safe['other_options_omitted'], true);
    final failed = benchmarkRun(
      index: 0,
      warmup: true,
      completed: false,
      readyMs: null,
      firstOutputMs: null,
      renderWallUs: null,
      audioMs: null,
      readWallMs: null,
      modelReused: null,
      truncated: false,
      error: secret,
    );
    expect(failed.toString(), isNot(contains(secret)));
  });
  testWidgets('benchmark is launched from the normal reader UI', (
    tester,
  ) async {
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          loadSettings: () async => {},
          openSettingsStore: () async => EmptySettings(),
          prepare: (_) async => {
            'schema': <String, Object?>{},
            'capabilities': <String, Object?>{},
          },
        ),
      ),
    );
    await tester.pumpAndSettle();
    await openBenchmark(tester);
    await tester.pumpAndSettle();
    expect(find.text('Benchmark this model'), findsOneWidget);
    expect(find.text('3 runs'), findsOneWidget);
    expect(find.text('10 runs'), findsOneWidget);
    expect(find.text('Live-read profile'), findsOneWidget);
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    expect(find.text('Benchmark this model'), findsNothing);
  });
}
