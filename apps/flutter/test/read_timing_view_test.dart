import 'dart:convert';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/live_benchmark.dart';
import 'package:ggtts_app/playback_timeline.dart';
import 'package:ggtts_app/read_timing.dart';
import 'package:ggtts_app/piece_explanation.dart';
import 'package:ggtts_app/read_timing_view.dart';

import 'read_timing_fixture.dart';

void main() {
  testWidgets(
    'diagnostic chart repaints for dark mode and scales its tap rows',
    (tester) async {
      final snapshot = const ReadTimingReducer().reduce(
        ReadTimingTrace.parseJsonLines(annotatedTwoPieceTrace),
      );
      Future<CustomPainter> paint(Brightness brightness, double scale) async {
        await tester.pumpWidget(
          MaterialApp(
            themeAnimationDuration: Duration.zero,
            theme: ThemeData(brightness: brightness),
            home: Scaffold(
              body: MediaQuery(
                data: MediaQueryData(
                  size: const Size(800, 600),
                  textScaler: TextScaler.linear(scale),
                ),
                child: PlaybackTimingPanel(
                  snapshot: snapshot,
                  inputText: '',
                  language: 'Unknown',
                  voice: 'Default',
                  decoder: 'Unknown',
                  audioAvailable: false,
                ),
              ),
            ),
          ),
        );
        await tester.pumpAndSettle();
        return tester
            .widget<CustomPaint>(
              find.descendant(
                of: find.byKey(const Key('read_timing_chart')),
                matching: find.byType(CustomPaint),
              ),
            )
            .painter!;
      }

      final light = await paint(Brightness.light, 1);
      final dark = await paint(Brightness.dark, 1);
      expect(dark.shouldRepaint(light), isTrue);
      final larger = await paint(Brightness.dark, 1.6);
      expect(larger.shouldRepaint(dark), isTrue);
      final chart = find.byKey(const Key('read_timing_chart'));
      expect(tester.getSize(chart).height, closeTo((28 + 2 * 82) * 1.6, 0.01));
      await tester.ensureVisible(chart);
      await tester.pumpAndSettle();
      await tester.tapAt(tester.getTopLeft(chart) + const Offset(45, 222));
      await tester.pump();
      expect(find.text('Piece 2 · 5 characters'), findsOneWidget);
    },
  );

  testWidgets(
    'artifact trace round-trips and plots the same 857 to 957 ms shift',
    (tester) async {
      LiveRead savedRead(String trace) {
        final saved = LiveRead.of(
          const LiveBenchmarkText('fixture-id', 23, 'synthetic fixture input'),
          const [DeliveryTiming(7464, 3660), DeliveryTiming(4517, 857)],
          completed: true,
          timingTraceJsonl: trace,
          attempt: 1,
        );
        return LiveRead.fromJson(jsonDecode(jsonEncode(saved.toJson())) as Map);
      }

      ReadTimingSnapshot reopened(String trace) =>
          readTimingSnapshotFromSavedRead(savedRead(trace));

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

      final base = reopened(annotatedTwoPieceTrace);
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
      expect(base.pieces.last.deadlineMs, 11124);
      expect(base.pieces.last.estimatedArrivalMs, 11981);
      expect(base.pieces.last.shortageMs, 857);

      final chart = find.byKey(const Key('read_timing_chart'));
      await tester.ensureVisible(chart);
      await tester.pumpAndSettle();
      expect(tester.getSize(chart).height, 28 + 2 * 82);

      // Selecting a table row reveals metrics reduced from the saved trace.
      final secondPiece = find.byKey(const Key('timing-piece-1'));
      await tester.ensureVisible(secondPiece);
      await tester.pumpAndSettle();
      await tester.tap(secondPiece);
      await tester.pump();
      expect(
        find.textContaining('Actual software callback 11981 ms'),
        findsOneWidget,
      );
      expect(
        find.textContaining('Estimated queue shortage 857 ms'),
        findsOneWidget,
      );
      expect(find.textContaining('Timeline axis: 0–12838 ms'), findsOneWidget);
      expect(
        find.textContaining('Duration bars use a separate zero-based scale'),
        findsOneWidget,
      );

      final details = find.byKey(const Key('piece_explanation'));
      await tester.ensureVisible(details);
      await tester.pumpAndSettle();
      await tester.tap(find.text('Piece timing and output'));
      await tester.pumpAndSettle();
      final replay = explainTimingPiece(base.toJson(), 1, verifiedSpan: false);
      for (final entry in replay.entries) {
        expect(find.widgetWithText(ListTile, entry.key), findsOneWidget);
        expect(
          find.descendant(
            of: find.widgetWithText(ListTile, entry.key),
            matching: find.text(entry.value),
          ),
          findsOneWidget,
        );
      }
      await tester.tap(find.text('Piece timing and output'));
      await tester.pumpAndSettle();

      // Selecting the first chart row moves selection back to piece 1.
      await tester.ensureVisible(chart);
      await tester.pumpAndSettle();
      final chartRect = tester.getRect(chart);
      await tester.tapAt(Offset(chartRect.center.dx, chartRect.top + 35));
      await tester.pump();
      expect(find.text('Piece 1 · 18 characters'), findsOneWidget);

      // Change only second-piece callback/delivery offsets, then save/reopen.
      final shiftedTrace = annotatedTwoPieceTrace.replaceAll('11981', '12081');
      final shiftedSaved = savedRead(shiftedTrace);
      final shifted = readTimingSnapshotFromSavedRead(shiftedSaved);
      expect((shifted.toJson()['pieces'] as List)[1]['shortage_ms'], 957);
      expect(shifted.pieces.last.deadlineMs, 11124);
      expect(shifted.pieces.last.estimatedArrivalMs, 12081);
      await tester.ensureVisible(secondPiece);
      await tester.pumpAndSettle();
      await tester.tap(secondPiece);
      await tester.pump();
      await tester.pumpWidget(
        app(readTimingSnapshotFromSavedRead(shiftedSaved)),
      );
      expect(
        find.textContaining('Estimated queue shortage 957 ms'),
        findsOneWidget,
      );
      expect(
        find.textContaining('Actual software callback 12081 ms'),
        findsOneWidget,
      );
      expect(
        find.textContaining('Callback delivery does not establish'),
        findsOneWidget,
      );
    },
  );

  testWidgets('selection highlights the corresponding source text', (
    tester,
  ) async {
    final snapshot = ReadTimingSnapshot(
      readId: 'source-selection',
      clockOrigin: 'read_start',
      completion: 'completed',
      presentation: 'unknown',
      estimatedRetainedSampleMs: null,
      pieces: [
        for (var index = 0; index < 2; index++)
          ReadTimingPiece(
            pieceId: 'p$index',
            order: index,
            characters: 1,
            sourceStartChar: index,
            sourceEndChar: index + 1,
            plannedArrival: const ReadTimingStage('unsupported'),
            stages: const {},
            ranges: const [],
            sampleRate: null,
            deliveredSamples: null,
          ),
      ],
    );
    await tester.pumpWidget(
      MaterialApp(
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
      ),
    );

    String highlightedText() {
      final text = tester.widget<Text>(
        find.byKey(const Key('selected_planned_text')),
      );
      final spans = (text.textSpan! as TextSpan).children!.cast<TextSpan>();
      final highlighted = spans
          .where(
            (span) =>
                span.style?.fontWeight == FontWeight.bold &&
                span.style?.backgroundColor != null,
          )
          .toList();
      expect(highlighted, hasLength(1));
      expect(text.textSpan!.toPlainText(), 'Context: 甲乙');
      return highlighted.single.text!;
    }

    final secondPiece = find.byKey(const Key('timing-piece-1'));
    await tester.ensureVisible(secondPiece);
    await tester.pumpAndSettle();
    await tester.tap(secondPiece);
    await tester.pump();
    expect(highlightedText(), '乙');

    final chart = find.byKey(const Key('read_timing_chart'));
    await tester.ensureVisible(chart);
    await tester.pumpAndSettle();
    final chartRect = tester.getRect(chart);
    await tester.tapAt(Offset(chartRect.center.dx, chartRect.top + 35));
    await tester.pump();
    expect(highlightedText(), '甲');
  });

  testWidgets('missing or out-of-range spans do not highlight text', (
    tester,
  ) async {
    for (final end in <int?>[null, 3]) {
      final snapshot = ReadTimingSnapshot(
        readId: 'unverified',
        clockOrigin: 'read_start',
        completion: 'completed',
        presentation: 'unknown',
        estimatedRetainedSampleMs: null,
        pieces: [
          ReadTimingPiece(
            pieceId: 'p0',
            order: 0,
            characters: 1,
            sourceStartChar: end == null ? null : 0,
            sourceEndChar: end,
            plannedArrival: const ReadTimingStage('unsupported'),
            stages: const {},
            ranges: const [],
            sampleRate: null,
            deliveredSamples: null,
          ),
        ],
      );
      await tester.pumpWidget(
        MaterialApp(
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
        ),
      );
      expect(find.byKey(const Key('selected_planned_text')), findsNothing);
      expect(
        find.text('Verified source span unavailable for the selected plan.'),
        findsOneWidget,
      );
    }
  });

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
