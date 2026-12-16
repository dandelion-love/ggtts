import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/adaptive_buffer_status.dart';
import 'package:ggtts_app/adaptive_trial_output.dart';
import 'package:ggtts_app/playback_timeline.dart';

void main() {
  test('timestamp precedes a delayed metrics snapshot', () {
    var now = 100;
    final sample = timedAdaptiveMetrics(() {
      now = 2100100;
      return 42;
    }, nowForTesting: () => now);
    expect(sample.observedAtUs, 100);
    expect(sample.value, 42);
    expect(now - sample.observedAtUs, greaterThan(1000000));
  });
  Future<void> show(
    WidgetTester tester, {
    int? pending,
    int? target,
    int? rate,
    bool stale = false,
    bool fresh = true,
    bool paused = false,
    bool last = false,
  }) async {
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: AdaptiveBufferStatus(
            pending: pending,
            target: target,
            rateMillionths: rate,
            rateStale: stale,
            fresh: fresh,
            paused: paused,
            lastObserved: last,
          ),
        ),
      ),
    );
  }

  testWidgets('shows observed controller occupancy and generation speed', (
    tester,
  ) async {
    for (final row in [
      (0, Colors.red, 'empty'),
      (50, Colors.amber, '50% of target'),
      (100, Colors.green, '100% of target'),
      (150, Colors.green, '150% of target'),
    ]) {
      await show(tester, pending: row.$1, target: 100, rate: 420000);
      expect(find.textContaining(row.$3), findsOneWidget);
      expect(
        find.textContaining('Generation: RTF 2.38 (slowest of last 3 windows)'),
        findsOneWidget,
      );
      expect(tester.widget<Icon>(find.byIcon(Icons.circle)).color, row.$2);
    }
    await show(tester, pending: 995, target: 1000, rate: 420000);
    expect(find.textContaining('99% of target'), findsOneWidget);
    expect(tester.widget<Icon>(find.byIcon(Icons.circle)).color, Colors.amber);
  });
  testWidgets('recorded Tab S9 story distinguishes whole and recent RTF', (
    tester,
  ) async {
    final receipt = File(
      '../../docs/android/data/adaptive-story-2026-12-16-tabs9/read-events.txt',
    );
    final fields = RegExp(r'event=piece .*?wait_ms=(\d+).*?audio_ms=(\d+)');
    final deliveries = [
      for (final match in fields.allMatches(receipt.readAsStringSync()))
        DeliveryTiming(int.parse(match[1]!), int.parse(match[2]!)),
    ];
    expect(deliveries, hasLength(21));
    const whole =
        'RTF 0.47: generation time 41.4 s for 87.8 s of audio · '
        'after first audio RTF 0.46';
    expect(realTimeSummary(deliveries), whole);
    expect(realTimeSummary(deliveries, partial: true), '$whole · so far');
    expect(realTimeSummary(const [DeliveryTiming(5000, 0)]), isNull);

    // The native adaptive buffer test replays the same receipt and checks the
    // precise millionths delivered across the ABI.
    await show(tester, pending: 0, target: 1, rate: 1355813, last: true);
    expect(
      find.textContaining('Generation: RTF 0.74 (slowest of last 3 windows)'),
      findsOneWidget,
    );
    expect(
      tester.widget<Tooltip>(find.byType(Tooltip)).message,
      contains('highest RTF of the last three'),
    );
  });

  testWidgets('unknown, stale, paused and terminal are never current green', (
    tester,
  ) async {
    await show(tester, pending: 100, target: 100, rate: -1, fresh: false);
    expect(find.textContaining('buffer: unavailable'), findsOneWidget);
    expect(find.textContaining('Generation: unavailable'), findsOneWidget);
    expect(find.byIcon(Icons.circle), findsNothing);
    await show(tester, pending: 100, target: 100, rate: -1, stale: true);
    expect(find.textContaining('Generation: stale'), findsOneWidget);
    await show(tester, pending: 100, target: 100, rate: -1, paused: true);
    expect(find.textContaining('buffer (paused)'), findsOneWidget);
    expect(find.textContaining('Generation: measuring'), findsOneWidget);
    expect(find.byIcon(Icons.circle), findsNothing);
    await show(
      tester,
      pending: 100,
      target: 100,
      rate: 420000,
      fresh: false,
      last: true,
    );
    expect(
      find.textContaining('buffer (last observed): 100% of target'),
      findsOneWidget,
    );
    expect(
      find.textContaining('Generation: RTF 2.38 (slowest of last 3 windows)'),
      findsOneWidget,
    );
    expect(find.byIcon(Icons.circle), findsNothing);
    await show(tester, pending: 1, target: 0, rate: 0);
    expect(find.textContaining('buffer: unavailable'), findsOneWidget);
    expect(
      find.textContaining('Generation: no audio in the recent windows'),
      findsOneWidget,
    );
  });
}
