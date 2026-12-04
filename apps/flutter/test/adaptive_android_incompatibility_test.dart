import 'dart:isolate';
import 'dart:async';
import 'dart:typed_data';

import 'package:ggtts_app/adaptive_trial.dart';
import 'package:ggtts_app/ggtts.dart';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/adaptive_trial_output.dart';
import 'package:ggtts_app/playback_session.dart';
import 'package:ggtts_app/pcm_queue.dart';

class AndroidTrackedSession implements PlaybackSession {
  AndroidTrackedSession({this.reportStopped = false, this.snapshotStatus = -2});
  final bool reportStopped;
  final int snapshotStatus;
  @override
  int state() => reportStopped ? 3 : 1;
  @override
  List<int> adaptiveTrackProgress() => [snapshotStatus, 0, 0, 0, 0];
  @override
  int stop() => 0;
  @override
  bool get usesPresentationTracking => true;
  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

void blockedProducer(Map<String, Object?> args) {
  final report = args['port'] as SendPort;
  final api = AdaptiveTrialApi(openGgtts());
  report.send('started');
  try {
    api.push(args['id'] as int, Float32List(500000), 24000);
    report.send('unexpected');
  } catch (error) {
    report.send(error is ReadStopped ? 'stopped' : 'other error');
  }
}

void main() {
  test('invalid Android progress wakes a blocked producer', () async {
    final api = AdaptiveTrialApi(openGgtts());
    final id = api.create(
      rate: 24000,
      cap: 24000,
      min: 100,
      initial: 1000,
      horizon: 2400,
      hysteresis: 100,
      waitMs: 1000,
      stallMs: 30000,
      rateWindowMs: 10,
      rateStaleMs: 1000,
    );
    final producer = ReceivePort();
    final reports = ReceivePort();
    final status = ReceivePort();
    final producerEvents = StreamIterator<dynamic>(producer);
    final monitorEvents = StreamIterator<dynamic>(reports);
    try {
      final isolate = await Isolate.spawn(blockedProducer, {
        'port': producer.sendPort,
        'id': id,
      });
      expect(
        await producerEvents.moveNext().timeout(const Duration(seconds: 5)),
        true,
      );
      expect(producerEvents.current, 'started');
      final next = producerEvents.moveNext();
      expect(
        await next.timeout(
          const Duration(milliseconds: 100),
          onTimeout: () => false,
        ),
        false,
      );
      adaptiveTrialMonitor({
        'report': reports.sendPort,
        'status': status.sendPort,
        'audio': 1,
        'id': id,
        'readId': 1,
      }, attachForTesting: (_) => AndroidTrackedSession(snapshotStatus: -1));
      expect(
        await monitorEvents.moveNext().timeout(const Duration(seconds: 5)),
        true,
      );
      expect(
        await monitorEvents.moveNext().timeout(const Duration(seconds: 5)),
        true,
      );
      final failure = monitorEvents.current as Map;
      expect(failure['adaptiveMonitorError'], isNotNull);
      (failure['monitorFailureAck'] as SendPort).send(true);
      expect(await next.timeout(const Duration(seconds: 5)), true);
      expect(producerEvents.current, 'stopped');
      isolate.kill();
    } finally {
      api.stop(id);
      await producerEvents.cancel();
      await monitorEvents.cancel();
      producer.close();
      reports.close();
      status.close();
      api.free(id);
    }
  });
  test(
    'invalid route snapshot stops the adaptive controller and reports failure',
    () async {
      final api = AdaptiveTrialApi(openGgtts());
      final id = api.create(
        rate: 24000,
        cap: 24000,
        min: 100,
        initial: 1000,
        horizon: 2400,
        hysteresis: 100,
        waitMs: 1000,
        stallMs: 30000,
        rateWindowMs: 10,
        rateStaleMs: 1000,
      );
      final reports = ReceivePort();
      final status = ReceivePort();
      final iterator = StreamIterator<dynamic>(reports);
      try {
        adaptiveTrialMonitor({
          'report': reports.sendPort,
          'status': status.sendPort,
          'audio': 1,
          'id': id,
          'readId': 1,
        }, attachForTesting: (_) => AndroidTrackedSession(snapshotStatus: -1));
        expect(
          await iterator.moveNext().timeout(const Duration(seconds: 5)),
          true,
        );
        expect(iterator.current['adaptiveMonitorReady'], isA<SendPort>());
        expect(
          await iterator.moveNext().timeout(const Duration(seconds: 5)),
          true,
        );
        final result = iterator.current as Map;
        expect(
          result['adaptiveMonitorError'].toString(),
          contains('AudioTrack progress is unavailable'),
        );
        expect(() => api.take(id, 100), throwsA(isA<ReadStopped>()));
        (result['monitorFailureAck'] as SendPort).send(true);
      } finally {
        await iterator.cancel();
        reports.close();
        status.close();
        api.free(id);
      }
    },
  );
  for (final stoppedBeforeSnapshot in [true, false]) {
    test(
      'unrequested Android stop is a monitor failure: $stoppedBeforeSnapshot',
      () async {
        final api = AdaptiveTrialApi(openGgtts());
        final id = api.create(
          rate: 24000,
          cap: 24000,
          min: 100,
          initial: 1000,
          horizon: 2400,
          hysteresis: 100,
          waitMs: 1000,
          stallMs: 30000,
          rateWindowMs: 10,
          rateStaleMs: 1000,
        );
        final reports = ReceivePort();
        final status = ReceivePort();
        final iterator = StreamIterator<dynamic>(reports);
        try {
          adaptiveTrialMonitor(
            {
              'report': reports.sendPort,
              'status': status.sendPort,
              'audio': 1,
              'id': id,
              'readId': 1,
            },
            attachForTesting: (_) =>
                AndroidTrackedSession(reportStopped: stoppedBeforeSnapshot),
          );
          expect(
            await iterator.moveNext().timeout(const Duration(seconds: 5)),
            true,
          );
          expect(iterator.current['adaptiveMonitorReady'], isA<SendPort>());
          expect(
            await iterator.moveNext().timeout(const Duration(seconds: 5)),
            true,
          );
          final result = iterator.current as Map;
          expect(
            result['adaptiveMonitorError'].toString(),
            contains('stopped unexpectedly'),
          );
          (result['monitorFailureAck'] as SendPort).send(true);
        } finally {
          await iterator.cancel();
          reports.close();
          status.close();
          api.free(id);
        }
      },
    );
  }
  test(
    'adaptive monitor accepts Android output and shuts down before first PCM',
    () async {
      expect(useAndroidPlaybackBridge(isAndroid: true), true);
      final reports = ReceivePort();
      final status = ReceivePort();
      final shutdown = ReceivePort();
      try {
        adaptiveTrialMonitor({
          'report': reports.sendPort,
          'status': status.sendPort,
          'audio': 1,
          'readId': 1,
        }, attachForTesting: (_) => AndroidTrackedSession());
        final result = await reports.first.timeout(const Duration(seconds: 5));
        expect(result, isA<Map>());
        expect(result['adaptiveMonitorReady'], isA<SendPort>());
        (result['adaptiveMonitorReady'] as SendPort).send({
          'shutdown': shutdown.sendPort,
        });
        final receipt = await shutdown.first.timeout(
          const Duration(seconds: 5),
        );
        expect(receipt, isA<SendPort>());
        (receipt as SendPort).send(true);
      } finally {
        reports.close();
        status.close();
        shutdown.close();
      }
    },
  );
}
