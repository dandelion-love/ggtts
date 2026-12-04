import 'dart:async';
import 'dart:developer' show Timeline;
import 'dart:io';
import 'dart:isolate';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/queue_status.dart';
import 'package:ggtts_app/queue_monitor.dart';
import 'package:ggtts_app/queue_observation.dart';
import 'package:ggtts_app/playback_session.dart';

class _PresentedOutput
    implements ReadPlayback, PlaybackTrackingValidity, PlaybackRecoverySource {
  bool valid = true;
  int currentState = 1;
  int generation = -1;
  PlaybackRecoveryCandidate? candidate;
  @override
  int recoveryGeneration() => generation;
  @override
  PlaybackRecoveryCandidate? recoveryCandidate() => candidate;
  @override
  bool trackingValid() => valid;
  @override
  bool get usesPresentationTracking => true;
  @override
  int state() => currentState;
  @override
  int head() => 120;
  @override
  int submitted() => 150;
  @override
  int queuedFrames() => throw StateError('not a software queue');
  @override
  int init({required int sampleRate}) => 0;
  @override
  int release() => 0;
  @override
  int push(Float32List samples) => 0;
}

class _HandedOffOutput implements ReadPlayback, PlaybackHandoffSource {
  int currentState = 1;
  int frames = 120;
  bool supported = true;
  int? stateAfterHandoff;
  @override
  bool get supportsHandoff => supported;
  @override
  int handedOffFrames() {
    if (stateAfterHandoff != null) currentState = stateAfterHandoff!;
    return frames;
  }

  @override
  bool get usesPresentationTracking => false;
  @override
  int state() => currentState;
  @override
  int queuedFrames() => 30;
  @override
  int head() => throw StateError('not a presentation clock');
  @override
  int submitted() => throw StateError('not a presentation clock');
  @override
  int init({required int sampleRate}) => 0;
  @override
  int release() => 0;
  @override
  int push(Float32List samples) => 0;
}

void _failedAttach(Map<String, Object?> request) => queueMonitorWorker(
  request,
  attach: (_) => throw StateError('attach failed'),
);

void main() {
  test('monitor withholds handoff during a state transition', () async {
    final messages = ReceivePort();
    final iterator = StreamIterator<dynamic>(messages);
    final output = _HandedOffOutput()..stateAfterHandoff = 2;
    queueMonitorWorker({
      'port': messages.sendPort,
      'readId': 22,
      'audio': 1,
      'rate': 24000,
    }, attach: (_) => output);
    expect(await iterator.moveNext(), isTrue);
    final commands = (iterator.current as Map)['monitorPort'] as SendPort;
    expect(
      await iterator.moveNext().timeout(const Duration(seconds: 2)),
      isTrue,
    );
    expect((iterator.current as Map).containsKey('handedOff'), isFalse);
    expect((iterator.current as Map).containsKey('handoffValid'), isFalse);
    output.stateAfterHandoff = null;
    expect(
      await iterator.moveNext().timeout(const Duration(seconds: 2)),
      isTrue,
    );
    expect((iterator.current as Map)['handedOff'], 120);
    commands.send('stop');
    expect(
      await iterator.moveNext().timeout(const Duration(seconds: 2)),
      isTrue,
    );
    await iterator.cancel();
    messages.close();
  });
  test(
    'monitor reports software handoff separately from presentation',
    () async {
      final messages = ReceivePort();
      final iterator = StreamIterator<dynamic>(messages);
      final output = _HandedOffOutput();
      queueMonitorWorker({
        'port': messages.sendPort,
        'readId': 21,
        'audio': 1,
        'rate': 24000,
      }, attach: (_) => output);
      expect(await iterator.moveNext(), isTrue);
      final commands = (iterator.current as Map)['monitorPort'] as SendPort;
      expect(
        await iterator.moveNext().timeout(const Duration(seconds: 2)),
        isTrue,
      );
      final running = iterator.current as Map;
      expect(running['handoffValid'], isTrue);
      expect(running['handedOff'], 120);
      expect(running['handoffRate'], 24000);
      expect(running.containsKey('presented'), isFalse);
      output.currentState = 2;
      expect(
        await iterator.moveNext().timeout(const Duration(seconds: 2)),
        isTrue,
      );
      expect((iterator.current as Map)['handedOff'], 120);
      output.frames = -1;
      expect(
        await iterator.moveNext().timeout(const Duration(seconds: 2)),
        isTrue,
      );
      expect((iterator.current as Map)['handoffValid'], isFalse);
      expect((iterator.current as Map).containsKey('handedOff'), isFalse);
      output.supported = false;
      expect(
        await iterator.moveNext().timeout(const Duration(seconds: 2)),
        isTrue,
      );
      expect((iterator.current as Map).containsKey('handoffValid'), isFalse);
      commands.send('stop');
      expect(
        await iterator.moveNext().timeout(const Duration(seconds: 2)),
        isTrue,
      );
      await iterator.cancel();
      messages.close();
    },
  );
  test('recovery monitor suspends at each new route generation', () async {
    final messages = ReceivePort();
    final iterator = StreamIterator<dynamic>(messages);
    final output = _PresentedOutput();
    queueMonitorWorker(
      {'port': messages.sendPort, 'readId': 20, 'audio': 1, 'rate': 24000},
      attach: (_) => output,
      recoveryEnabled: true,
    );
    expect(await iterator.moveNext(), isTrue);
    final commands = (iterator.current as Map)['monitorPort'] as SendPort;
    expect(
      await iterator.moveNext().timeout(const Duration(seconds: 2)),
      isTrue,
    );
    expect((iterator.current as Map)['presentationValid'], isTrue);
    output.valid = false;
    output.generation = 1;
    output.candidate = const PlaybackRecoveryCandidate(1, 120, 130, 150);
    expect(
      await iterator.moveNext().timeout(const Duration(seconds: 2)),
      isTrue,
    );
    expect((iterator.current as Map)['presentationValid'], isFalse);
    expect(
      await iterator.moveNext().timeout(const Duration(seconds: 2)),
      isTrue,
    );
    final recovered = iterator.current as Map;
    expect(recovered['presentationValid'], isTrue);
    expect((recovered['presentationRecovery'] as Map)['fence'], 120);
    output.generation = 2;
    output.candidate = const PlaybackRecoveryCandidate(2, 135, 140, 150);
    expect(
      await iterator.moveNext().timeout(const Duration(seconds: 2)),
      isTrue,
    );
    expect((iterator.current as Map)['presentationValid'], isFalse);
    expect(
      await iterator.moveNext().timeout(const Duration(seconds: 2)),
      isTrue,
    );
    expect(
      ((iterator.current as Map)['presentationRecovery'] as Map)['fence'],
      135,
    );
    commands.send('stop');
    expect(
      await iterator.moveNext().timeout(const Duration(seconds: 2)),
      isTrue,
    );
    await iterator.cancel();
    messages.close();
  });
  test('a session starting up does not invalidate following', () async {
    final messages = ReceivePort();
    final iterator = StreamIterator<dynamic>(messages);
    final output = _PresentedOutput()
      ..valid = false
      ..currentState = 0;
    queueMonitorWorker({
      'port': messages.sendPort,
      'readId': 18,
      'audio': 1,
      'rate': 24000,
    }, attach: (_) => output);
    expect(await iterator.moveNext(), isTrue);
    final commands = (iterator.current as Map)['monitorPort'] as SendPort;
    expect(
      await iterator.moveNext().timeout(const Duration(seconds: 2)),
      isTrue,
    );
    expect((iterator.current as Map)['state'], 'starting');
    expect((iterator.current as Map).containsKey('presentationValid'), isFalse);
    output
      ..valid = true
      ..currentState = 1;
    expect(
      await iterator.moveNext().timeout(const Duration(seconds: 2)),
      isTrue,
    );
    expect((iterator.current as Map)['presentationValid'], isTrue);
    commands.send('stop');
    expect(
      await iterator.moveNext().timeout(const Duration(seconds: 2)),
      isTrue,
    );
    await iterator.cancel();
    messages.close();
  });
  test('monitor exposes a controlled session head with its read id', () async {
    final messages = ReceivePort();
    final iterator = StreamIterator<dynamic>(messages);
    final output = _PresentedOutput();
    queueMonitorWorker({
      'port': messages.sendPort,
      'readId': 19,
      'audio': 1,
      'rate': 24000,
    }, attach: (_) => output);
    expect(await iterator.moveNext(), isTrue);
    final commands = (iterator.current as Map)['monitorPort'] as SendPort;
    expect(
      await iterator.moveNext().timeout(const Duration(seconds: 2)),
      isTrue,
    );
    final sample = iterator.current as Map;
    expect(sample['readId'], 19);
    expect(sample['presentationValid'], isTrue);
    expect(sample['presented'], 120);
    expect(sample['submitted'], 150);
    expect(sample['state'], 'running');
    expect(sample['frames'], 30);
    expect(sample['rate'], 24000);
    output.valid = false;
    expect(
      await iterator.moveNext().timeout(const Duration(seconds: 2)),
      isTrue,
    );
    final invalid = iterator.current as Map;
    expect(invalid['presentationValid'], isFalse);
    expect(invalid.containsKey('presented'), isFalse);
    expect(invalid['state'], 'running');
    expect(invalid['frames'], 30);
    commands.send('stop');
    expect(
      await iterator.moveNext().timeout(const Duration(seconds: 2)),
      isTrue,
    );
    expect((iterator.current as Map)['monitorEnded'], isTrue);
    await iterator.cancel();
    messages.close();
  });
  testWidgets('default poller remains active for long reads', (tester) async {
    var count = 0;
    final poller = QueuePoller(
      interval: const Duration(milliseconds: 1),
      observe: () =>
          const QueueObservation.state(QueueObservationState.unavailable),
      emit: (_, _, _, _, _) => count++,
    );
    poller.start();
    for (var i = 0; i < 2405; i++) {
      await tester.pump(const Duration(milliseconds: 1));
    }
    expect(count, 2405);
    poller.stop();
  });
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
