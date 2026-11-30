import 'dart:async';
import 'dart:developer' show Timeline;
import 'dart:io';
import 'dart:isolate';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/queue_status.dart';
import 'package:ggtts_app/queue_monitor.dart';
import 'package:ggtts_app/queue_observation.dart';

void _failedAttach(Map<String, Object?> request) => queueMonitorWorker(
  request,
  attach: (_) => throw StateError('attach failed'),
);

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
      emit: (sequence, elapsed, queryTime, observedAtUs, observation) {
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
      emit: (_, _, _, _, _) => count++,
    );
    poller.start();
    await tester.pump(const Duration(milliseconds: 20));
    expect(count, 1);
    poller.stop();
    await tester.pump(const Duration(seconds: 1));
    expect(count, 1);
  });
  test('a slow query cannot make an old zero appear fresh', () async {
    final result = Completer<QueueDisplay>();
    final poller = QueuePoller(
      interval: const Duration(milliseconds: 1),
      maxSamples: 1,
      observe: () {
        sleep(const Duration(milliseconds: 1100));
        return const QueueObservation.running(0, 24000);
      },
      emit: (_, __, ___, observedAtUs, observation) {
        result.complete(
          describeQueue(
            phase: QueueReadPhase.generating,
            observation: observation,
            now: Duration(microseconds: Timeline.now),
            observedAt: Duration(microseconds: observedAtUs),
          ),
        );
      },
    );
    poller.start();
    expect(
      (await result.future.timeout(const Duration(seconds: 4))).state,
      QueueDisplayState.unknown,
    );
  });

  test(
    'attach failure sends an error followed by terminal notification',
    () async {
      final messages = ReceivePort();
      final isolate = await Isolate.spawn(_failedAttach, {
        'port': messages.sendPort,
        'readId': 7,
        'audio': 1,
        'rate': 24000,
      });
      final events = <Map>[];
      await for (final dynamic raw in messages.timeout(
        const Duration(seconds: 3),
      )) {
        final event = raw as Map;
        events.add(event);
        if (event['monitorEnded'] == true) break;
      }
      expect(events.map((e) => e['state']), contains('error'));
      expect(events.last['monitorEnded'], true);
      messages.close();
      isolate.kill();
    },
  );
}
