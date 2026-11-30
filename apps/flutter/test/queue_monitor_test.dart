import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/queue_monitor.dart';
import 'package:ggtts_app/queue_observation.dart';

void main() {
  testWidgets('poller observes at a bounded rate and stops at its limit', (
    tester,
  ) async {
    final values = <int>[];
    final seconds = <double?>[];
    var finished = 0;
    final poller = QueuePoller(
      interval: const Duration(milliseconds: 20),
      maxSamples: 3,
      onFinished: () => finished++,
      observe: () => const QueueObservation.running(12000, 24000),
      emit: (sequence, elapsed, queryTime, observation) {
        values.add(sequence);
        seconds.add(observation.queuedSeconds);
      },
    );
    poller.start();
    for (var i = 0; i < 5; i++) {
      await tester.pump(const Duration(milliseconds: 20));
    }
    expect(values, [1, 2, 3]);
    expect(seconds, [0.5, 0.5, 0.5]);
    expect(finished, 1);
    poller.stop();
    expect(finished, 1);
    expect(poller.start, throwsStateError);
  });

  testWidgets('stop suppresses future observations', (tester) async {
    var count = 0;
    final poller = QueuePoller(
      interval: const Duration(milliseconds: 20),
      observe: () => const QueueObservation.state(QueueObservationState.paused),
      emit: (_, _, _, _) => count++,
    );
    poller.start();
    await tester.pump(const Duration(milliseconds: 20));
    expect(count, 1);
    poller.stop();
    await tester.pump(const Duration(seconds: 1));
    expect(count, 1);
  });
}
