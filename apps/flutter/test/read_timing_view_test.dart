import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/read_timing.dart';
import 'package:ggtts_app/read_timing_view.dart';

void main() {
  testWidgets(
    'renders every aligned track and synchronizes chart/table selection',
    (tester) async {
      ReadTimingSnapshot snapshotFor(int shortageMs) => ReadTimingSnapshot(
        readId: 'r1',
        clockOrigin: 'read_start',
        completion: 'completed',
        presentation: 'unknown',
        estimatedRetainedSampleMs: 7000,
        pieces: [
          const ReadTimingPiece(
            pieceId: 'p1',
            order: 0,
            characters: 1,
            sourceStartChar: 0,
            sourceEndChar: 1,
            plannedArrival: ReadTimingStage('unsupported'),
            stages: {
              'generate': ReadTimingStage('observed', durationMs: 350),
              'decode': ReadTimingStage('observed', durationMs: 30),
              'delivery': ReadTimingStage('observed', offsetMs: 4000),
            },
            ranges: [
              {'kind': 'lead', 'start': 0, 'end': 3000},
              {'kind': 'retained', 'start': 3000, 'end': 7000},
            ],
            sampleRate: 1000,
            deliveredSamples: 7000,
            deliveredAudioMs: 7000,
            estimatedArrivalMs: 4000,
          ),
          ReadTimingPiece(
            pieceId: 'p2',
            order: 1,
            characters: 1,
            sourceStartChar: 1,
            sourceEndChar: 2,
            plannedArrival: const ReadTimingStage('estimated', offsetMs: 10000),
            stages: const {
              'generate': ReadTimingStage('observed', durationMs: 700),
              'decode': ReadTimingStage('observed', durationMs: 30),
              'delivery': ReadTimingStage('observed', offsetMs: 11000 + 0),
            },
            ranges: const [
              {'kind': 'retained', 'start': 0, 'end': 1000},
            ],
            sampleRate: 1000,
            deliveredSamples: 1000,
            deliveredAudioMs: 1000,
            estimatedArrivalMs: 11000 + shortageMs,
            deadlineMs: 11000,
            shortageMs: shortageMs,
          ),
        ],
      );

      Widget app(ReadTimingSnapshot snapshot) => MaterialApp(
        home: Scaffold(
          body: PlaybackTimingPanel(
            snapshot: snapshot,
            inputText: '甲乙',
            language: 'Cantonese',
            voice: 'Default',
            decoder: 'Unknown',
            audioAvailable: false,
          ),
        ),
      );

      final base = snapshotFor(857);
      await tester.pumpWidget(app(base));
      expect(find.text('Playback diagnostics'), findsOneWidget);
      expect(
        find.textContaining('Estimated first retained sample'),
        findsOneWidget,
      );
      expect(
        find.textContaining('Largest estimated queue shortage'),
        findsOneWidget,
      );
      expect(base.toJson()['pieces'], hasLength(2));
      expect((base.toJson()['pieces'] as List)[1]['shortage_ms'], 857);

      final chart = find.byKey(const Key('read_timing_chart'));
      await tester.ensureVisible(chart);
      await tester.pumpAndSettle();
      expect(tester.getSize(chart).height, 28 + 2 * 82);

      // Selecting a table row moves source highlighting and the chart selection.
      final secondPiece = find.byKey(const Key('timing-piece-1'));
      await tester.ensureVisible(secondPiece);
      await tester.pumpAndSettle();
      await tester.tap(secondPiece);
      await tester.pump();
      var context = tester.widget<Text>(
        find.byKey(const Key('selected_planned_text')),
      );
      expect(context.textSpan!.toPlainText(), contains('乙'));
      expect(
        find.textContaining('Estimated queue shortage 857 ms'),
        findsOneWidget,
      );
      expect(find.textContaining('Timeline axis: 0–12857 ms'), findsOneWidget);
      expect(
        find.textContaining('Duration bars use a separate zero-based scale'),
        findsOneWidget,
      );

      // Selecting the first chart row moves the selected source back to piece 1.
      await tester.ensureVisible(chart);
      await tester.pumpAndSettle();
      final chartRect = tester.getRect(chart);
      await tester.tapAt(Offset(chartRect.center.dx, chartRect.top + 35));
      await tester.pump();
      context = tester.widget<Text>(
        find.byKey(const Key('selected_planned_text')),
      );
      expect(context.textSpan!.toPlainText(), contains('甲'));

      // The exported and rendered shortage follows the same +100 ms movement.
      final shifted = snapshotFor(957);
      expect((shifted.toJson()['pieces'] as List)[1]['shortage_ms'], 957);
      await tester.ensureVisible(secondPiece);
      await tester.pumpAndSettle();
      await tester.tap(secondPiece);
      await tester.pump();
      await tester.pumpWidget(app(shifted));
      expect(
        find.textContaining('Estimated queue shortage 957 ms'),
        findsOneWidget,
      );
      expect(
        find.textContaining('Callback delivery does not establish'),
        findsOneWidget,
      );
    },
  );

  testWidgets('provisional app intervals use the same chart and table', (
    tester,
  ) async {
    ReadTimingSnapshot snapshot(List<ReadTimingAppCallback> callbacks) =>
        const ReadTimingReducer().reduceAppCallbacks(
          format: readTimingAppCallbackFormat,
          readId: 'app-live-1',
          callbacks: callbacks,
          appClockMs: {'tap': 0, 'model_ready': 400},
        );
    Widget app(ReadTimingSnapshot value) => MaterialApp(
      home: Scaffold(
        body: PlaybackTimingPanel(
          snapshot: value,
          inputText: '甲乙',
          language: 'Cantonese',
          voice: 'Default',
          decoder: 'Unknown',
          audioAvailable: false,
          provisional: true,
          sourceLabel: 'App UI receive timestamp · read-tap stopwatch',
        ),
      ),
    );

    await tester.pumpWidget(
      app(
        snapshot(const [
          ReadTimingAppCallback(receivedAtMs: 700, audioMs: 900),
        ]),
      ),
    );
    expect(find.text('Live provisional timing'), findsOneWidget);
    expect(find.byKey(const Key('provisional_timing_caption')), findsOneWidget);
    expect(
      find.textContaining('Clock origin: app read-tap stopwatch'),
      findsOneWidget,
    );
    expect(find.textContaining('App received 700 ms'), findsOneWidget);
    expect(
      find.textContaining(
        'Generate Unknown · Decode Unknown · Output duration 900 ms',
      ),
      findsOneWidget,
    );
    expect(find.byKey(const Key('timing-piece-0')), findsOneWidget);

    final updated = snapshot(const [
      ReadTimingAppCallback(receivedAtMs: 700, audioMs: 900),
      ReadTimingAppCallback(receivedAtMs: 1600, audioMs: 500),
    ]);
    await tester.pumpWidget(app(updated));
    await tester.pump();
    expect(find.byKey(const Key('timing-piece-1')), findsOneWidget);
    final second = find.byKey(const Key('timing-piece-1'));
    await tester.ensureVisible(second);
    await tester.pumpAndSettle();
    await tester.tap(second);
    await tester.pump();
    expect(find.textContaining('App received 1600 ms'), findsOneWidget);
    expect(updated.pieces.last.deadlineMs, 1600);
  });

  test('chart coordinates require known arrival and predecessor cursor', () {
    const known = ReadTimingPiece(
      pieceId: 'later',
      order: 1,
      plannedArrival: ReadTimingStage('unsupported'),
      stages: {},
      sampleRate: null,
      deliveredSamples: null,
      ranges: [],
      estimatedArrivalMs: 500,
      deadlineMs: 400,
      deliveredAudioMs: 1000,
    );
    expect(readTimingOutputStartMs(known, index: 1), 500);
    expect(readTimingMaxTimelineMs([known]), 1500);

    const missingArrival = ReadTimingPiece(
      pieceId: 'unknown-arrival',
      order: 0,
      plannedArrival: ReadTimingStage('unsupported'),
      stages: const {},
      sampleRate: null,
      deliveredSamples: null,
      ranges: const [],
      deadlineMs: 300,
      deliveredAudioMs: 900,
    );
    expect(readTimingOutputStartMs(missingArrival, index: 0), isNull);
    expect(readTimingOutputStartMs(missingArrival, index: 1), isNull);
    expect(readTimingMaxTimelineMs([missingArrival]), 300);

    final missingDeadline = ReadTimingPiece(
      pieceId: 'unknown-predecessor',
      order: 1,
      plannedArrival: const ReadTimingStage('unsupported'),
      stages: const {},
      sampleRate: null,
      deliveredSamples: null,
      ranges: const [],
      estimatedArrivalMs: 700,
      deliveredAudioMs: 900,
    );
    expect(readTimingOutputStartMs(missingDeadline, index: 1), isNull);
    expect(readTimingMaxTimelineMs([missingArrival, missingDeadline]), 700);
  });
}
