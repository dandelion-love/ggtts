import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/playback_timeline.dart';

void main() {
  testWidgets('the details panel keeps the help, the summary and the cap', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    final data = List.generate(7, (i) => DeliveryTiming((i + 1) * 1000, 500));
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(body: PlaybackTimeline(deliveries: data)),
      ),
    );
    // The pieces are on the read chart now, not listed here.
    expect(find.textContaining('wait ·'), findsNothing);
    expect(find.byKey(const Key('real_time_summary')), findsOneWidget);
    expect(find.bySemanticsLabel('About audio timings'), findsOneWidget);
    await tester.tap(find.byTooltip('About audio timings'));
    await tester.pumpAndSettle();
    expect(
      find.textContaining(
        'Callback processing and output backpressure are excluded.',
      ),
      findsOneWidget,
    );
    expect(
      find.textContaining('A marked band is a planned pause.'),
      findsOneWidget,
    );
    expect(
      find.textContaining('Device playback is not measured.'),
      findsOneWidget,
    );
    semantics.dispose();
  });

  testWidgets('bounded display and empty observations', (tester) async {
    await tester.pumpWidget(
      const MaterialApp(home: PlaybackTimeline(deliveries: [])),
    );
    expect(find.byKey(const Key('playback_timeline')), findsNothing);
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: PlaybackTimeline(
            deliveries: List.filled(128, const DeliveryTiming(0, 1)),
          ),
        ),
      ),
    );
    expect(
      find.text('Showing up to the first 128 deliveries.'),
      findsOneWidget,
    );
  });

  testWidgets('shows the latest piece sparse frequency samples', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: PlaybackTimeline(
            deliveries: [
              const DeliveryTiming(200, 100),
              DeliveryTiming(300, 1000, spectrum: List.filled(32, 100)),
            ],
          ),
        ),
      ),
    );
    expect(find.byKey(const Key('spectrum_2')), findsOneWidget);
    expect(find.byKey(const Key('spectrum_1')), findsNothing);
    expect(
      find.bySemanticsLabel(
        'Sparse frequency samples of delivered audio; four fixed frequencies, eight points',
      ),
      findsOneWidget,
    );
    expect(tester.takeException(), isNull);
    semantics.dispose();
  });

  testWidgets('the panel opens with the read\'s real-time factor', (
    tester,
  ) async {
    // A story: 8.7 s to the first piece (model load), then pieces generated
    // a little faster than they play.
    const data = [
      DeliveryTiming(8700, 7000),
      DeliveryTiming(6500, 7100),
      DeliveryTiming(6900, 7200),
      DeliveryTiming(6600, 6900),
    ];
    await tester.pumpWidget(
      const MaterialApp(
        home: Scaffold(body: PlaybackTimeline(deliveries: data)),
      ),
    );
    expect(
      find.text(
        'RTF 1.02: generation time 28.7 s for 28.2 s of audio · after first audio RTF 0.94',
      ),
      findsOneWidget,
    );
    await tester.tap(find.byTooltip('About audio timings'));
    await tester.pumpAndSettle();
    expect(
      find.textContaining('RTF is generation time over audio length'),
      findsOneWidget,
    );
    expect(
      find.textContaining('model loading is over before the first wait'),
      findsOneWidget,
    );
  });

  test('no audio, no factor, and one piece has no second figure', () {
    expect(realTimeSummary(const []), isNull);
    expect(realTimeSummary(const [DeliveryTiming(500, 0)]), isNull);
    expect(
      realTimeSummary(const [DeliveryTiming(3000, 6000)]),
      'RTF 0.50: generation time 3.0 s for 6.0 s of audio',
    );
    expect(
      realTimeSummary(const [
        DeliveryTiming(3000, 6000),
        DeliveryTiming(10, 0),
      ]),
      'RTF 0.50: generation time 3.0 s for 6.0 s of audio',
    );
  });

  test('a read still running or stopped, and one past the cap, says so', () {
    const two = [DeliveryTiming(3000, 6000), DeliveryTiming(2000, 4000)];
    expect(
      realTimeSummary(two, partial: true),
      'RTF 0.50: generation time 5.0 s for 10.0 s of audio · '
      'after first audio RTF 0.50 · so far',
    );
    final many = List.filled(maxDeliveries, const DeliveryTiming(900, 1000));
    expect(
      realTimeSummary(many, partial: true),
      endsWith(' · first $maxDeliveries pieces only'),
    );
  });
}
