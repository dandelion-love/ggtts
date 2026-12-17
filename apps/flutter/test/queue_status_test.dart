import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/queue_observation.dart';
import 'package:ggtts_app/queue_status.dart';

void main() {
  const now = Duration(seconds: 5);
  QueueDisplay show(
    QueueObservation? observation, {
    Duration? at = now,
    QueueReadPhase phase = QueueReadPhase.generating,
  }) => describeQueue(
    phase: phase,
    observation: observation,
    now: now,
    observedAt: at,
  );

  test('fresh valid zero alone is empty; positive seconds stay neutral', () {
    expect(
      show(const QueueObservation.running(0, 24000)).state,
      QueueDisplayState.empty,
    );
    final positive = show(const QueueObservation.running(12000, 24000));
    expect(positive.state, QueueDisplayState.buffered);
    expect(positive.queuedSeconds, 0.5);
  });
  test('stale or future samples cannot produce empty or buffered', () {
    expect(
      show(
        const QueueObservation.running(0, 24000),
        at: const Duration(seconds: 3),
      ).state,
      QueueDisplayState.unknown,
    );
    expect(
      show(
        const QueueObservation.running(24000, 24000),
        at: const Duration(seconds: 6),
      ).state,
      QueueDisplayState.unknown,
    );
    expect(show(null).state, QueueDisplayState.unknown);
  });
  test('pause, stop, unsupported and error remain explicit', () {
    for (final pair in {
      QueueObservationState.paused: QueueDisplayState.paused,
      QueueObservationState.stopped: QueueDisplayState.stopped,
      QueueObservationState.unavailable: QueueDisplayState.unknown,
      QueueObservationState.error: QueueDisplayState.error,
    }.entries) {
      expect(show(QueueObservation.state(pair.key)).state, pair.value);
    }
  });
  test('startup and post-stream draining never imply an underrun', () {
    const empty = QueueObservation.running(0, 24000);
    expect(
      show(empty, phase: QueueReadPhase.starting).state,
      QueueDisplayState.starting,
    );
    expect(
      show(empty, phase: QueueReadPhase.draining).state,
      QueueDisplayState.draining,
    );
    expect(
      show(empty, phase: QueueReadPhase.stopped).state,
      QueueDisplayState.stopped,
    );
  });
  testWidgets('the queue label explains the estimated quantity', (
    tester,
  ) async {
    await tester.pumpWidget(
      const MaterialApp(
        home: Scaffold(
          body: SoftwareQueueStatus(
            value: QueueDisplay(QueueDisplayState.empty),
          ),
        ),
      ),
    );
    expect(find.text('Buffer empty'), findsOneWidget);
    expect(
      find.byTooltip(
        'Estimated audio remaining in the output queue, not proof of what has been heard.',
      ),
      findsOneWidget,
    );
    expect(
      tester.widget<Icon>(find.byType(Icon)).color,
      Theme.of(tester.element(find.text('Buffer empty'))).colorScheme.error,
    );
    await tester.pumpWidget(
      const MaterialApp(
        home: Scaffold(
          body: SoftwareQueueStatus(
            value: QueueDisplay(QueueDisplayState.buffered, queuedSeconds: 1.5),
          ),
        ),
      ),
    );
    expect(find.text('Buffer 1.5 s'), findsOneWidget);
    expect(find.byIcon(Icons.layers_outlined), findsOneWidget);
    expect(find.byType(FilledButton), findsNothing);
    expect(find.text('Buffer 1.5 s'), findsOneWidget);
  });
  testWidgets('passive status stays legible at large text in both themes', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(320, 240);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final semantics = tester.ensureSemantics();
    for (final brightness in [Brightness.light, Brightness.dark]) {
      await tester.pumpWidget(
        MaterialApp(
          theme: ThemeData(brightness: brightness),
          builder: (context, child) => MediaQuery(
            data: MediaQuery.of(context)
                .copyWith(textScaler: const TextScaler.linear(2)),
            child: child!,
          ),
          home: const Scaffold(
            body: SoftwareQueueStatus(
              value: QueueDisplay(QueueDisplayState.unknown),
            ),
          ),
        ),
      );
      expect(find.text('Output queue unavailable'), findsOneWidget);
      expect(find.bySemanticsLabel('Output queue unavailable'), findsOneWidget);
      expect(find.byType(FilledButton), findsNothing);
      final icon = tester.widget<Icon>(find.byIcon(Icons.layers_outlined));
      final colors = Theme.of(
        tester.element(find.text('Output queue unavailable')),
      ).colorScheme;
      final a = icon.color!.computeLuminance();
      final b = colors.surface.computeLuminance();
      final contrast =
          (a > b ? a + .05 : b + .05) / (a > b ? b + .05 : a + .05);
      expect(contrast, greaterThanOrEqualTo(3));
      expect(tester.takeException(), isNull);
    }
    semantics.dispose();
  });
}
