import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/read_timing.dart';
import 'package:ggtts_app/read_timing_view.dart';

void main() {
  testWidgets(
    'shows timing values with accessible unknowns and verified text',
    (tester) async {
      const snapshot = ReadTimingSnapshot(
        readId: 'r1',
        clockOrigin: 'render_start',
        completion: 'completed',
        presentation: 'unknown',
        estimatedRetainedSampleMs: 7000,
        pieces: [
          ReadTimingPiece(
            pieceId: 'p1',
            order: 0,
            characters: 1,
            sourceStartChar: 0,
            sourceEndChar: 1,
            plannedArrival: ReadTimingStage('unsupported'),
            stages: {'delivery': ReadTimingStage('observed', offsetMs: 4000)},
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
            plannedArrival: ReadTimingStage('estimated', offsetMs: 7000),
            stages: {'delivery': ReadTimingStage('observed', offsetMs: 8200)},
            ranges: [
              {'kind': 'retained', 'start': 0, 'end': 1000},
            ],
            sampleRate: 1000,
            deliveredSamples: 1000,
            deliveredAudioMs: 1000,
            estimatedArrivalMs: 8200,
            deadlineMs: 8000,
            shortageMs: 200,
          ),
        ],
      );
      await tester.pumpWidget(
        const MaterialApp(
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
      expect(find.text('Playback diagnostics'), findsOneWidget);
      expect(
        find.textContaining('Estimated first retained sample'),
        findsOneWidget,
      );
      final context = tester.widget<Text>(
        find.byKey(const Key('selected_planned_text')),
      );
      expect(context.textSpan!.toPlainText(), contains('甲'));
      final secondPiece = find.byKey(const Key('timing-piece-1'));
      await tester.ensureVisible(secondPiece);
      await tester.pumpAndSettle();
      await tester.tap(secondPiece);
      await tester.pump();
      final selectedSecond = tester.widget<Text>(
        find.byKey(const Key('selected_planned_text')),
      );
      expect(selectedSecond.textSpan!.toPlainText(), contains('乙'));
      expect(find.text('Unknown'), findsWidgets);
      expect(
        find.textContaining('Callback delivery does not establish'),
        findsOneWidget,
      );
    },
  );
}
