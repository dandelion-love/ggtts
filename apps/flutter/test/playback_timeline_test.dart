import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/playback_timeline.dart';

void main() {
  testWidgets(
    'shows measured waits and software audio without claiming playback',
    (tester) async {
      final data = List.generate(7, (i) => DeliveryTiming((i + 1) * 1000, 500));
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(body: PlaybackTimeline(deliveries: data)),
        ),
      );
      expect(find.text('Delivery 1: wait 1.0 s - audio 0.5 s'), findsNothing);
      expect(find.text('Delivery 2: wait 2.0 s - audio 0.5 s'), findsOneWidget);
      expect(find.text('Delivery 7: wait 7.0 s - audio 0.5 s'), findsOneWidget);
      expect(
        find.textContaining('Device playback is not measured.'),
        findsOneWidget,
      );
    },
  );

  testWidgets('empty observations do not invent a timeline', (tester) async {
    await tester.pumpWidget(
      const MaterialApp(home: PlaybackTimeline(deliveries: [])),
    );
    expect(find.byKey(const Key('playback_timeline')), findsNothing);
  });
}
