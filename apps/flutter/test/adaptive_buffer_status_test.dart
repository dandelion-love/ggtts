import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/adaptive_buffer_status.dart';
import 'package:ggtts_app/adaptive_trial_output.dart';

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
      (0, Colors.red, 'empty (0% of target)'),
      (50, Colors.amber, 'below target (50%)'),
      (100, Colors.green, 'at or above target (100%)'),
    ]) {
      await show(tester, pending: row.$1, target: 100, rate: 420000);
      expect(find.textContaining(row.$3), findsOneWidget);
      expect(find.textContaining('Generation speed: 0.42×'), findsOneWidget);
      expect(tester.widget<Icon>(find.byIcon(Icons.circle)).color, row.$2);
    }
  });
  testWidgets('unknown, stale, paused and terminal are never current green', (
    tester,
  ) async {
    await show(tester, pending: 100, target: 100, rate: -1, fresh: false);
    expect(
      find.textContaining('buffer (observed): unavailable'),
      findsOneWidget,
    );
    expect(find.textContaining('speed: unavailable'), findsOneWidget);
    expect(find.byIcon(Icons.circle), findsNothing);
    await show(tester, pending: 100, target: 100, rate: -1, stale: true);
    expect(find.textContaining('speed: stale'), findsOneWidget);
    await show(tester, pending: 100, target: 100, rate: -1, paused: true);
    expect(find.textContaining('buffer (paused)'), findsOneWidget);
    expect(find.textContaining('speed: measuring'), findsOneWidget);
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
      find.textContaining('buffer (last observed): at or above target'),
      findsOneWidget,
    );
    expect(find.textContaining('speed: 0.42×'), findsOneWidget);
    expect(find.byIcon(Icons.circle), findsNothing);
    await show(tester, pending: 1, target: 0, rate: 0);
    expect(
      find.textContaining('buffer (observed): unavailable'),
      findsOneWidget,
    );
    expect(find.textContaining('speed: 0.00×'), findsOneWidget);
  });
}
