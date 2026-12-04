import 'dart:async';
import 'dart:ffi';
import 'dart:io';
import 'dart:isolate';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/adaptive_trial.dart';

void _pushWorker(Map<String, Object?> args) {
  final reply = args['port'] as SendPort;
  final api = AdaptiveTrialApi(DynamicLibrary.open(args['path'] as String));
  reply.send('started');
  try {
    api.push(args['id'] as int, Float32List(9), 100);
    reply.send('unexpected-success');
  } catch (_) {
    reply.send('stopped');
  }
}

void main() {
  final path = Platform.environment['GGTTS_ADAPTIVE_TEST_LIB'];
  final enabled = Platform.isLinux && path != null;
  test('real trial ABI moves bounded PCM and acknowledges output', () {
    final api = AdaptiveTrialApi(DynamicLibrary.open(path!));
    final id = api.create(
      rate: 100,
      cap: 4,
      min: 1,
      initial: 2,
      horizon: 10,
      hysteresis: 1,
      waitMs: 500,
      stallMs: 1000,
      rateWindowMs: 100,
      rateStaleMs: 600,
    );
    try {
      api.push(id, Float32List.fromList([1, 2]), 100);
      api.boundary(id, 2);
      expect(api.take(id, 4), [1, 2]);
      expect(api.metrics(id).inFlight, 2);
      api.acknowledge(id, 2);
      api.end(id);
      expect(api.take(id, 4), isNull);
    } finally {
      api.free(id);
    }
  }, skip: !enabled);
  test(
    'real trial ABI Stop wakes a producer blocked by its capacity',
    () async {
      final api = AdaptiveTrialApi(DynamicLibrary.open(path!));
      final id = api.create(
        rate: 100,
        cap: 4,
        min: 1,
        initial: 2,
        horizon: 10,
        hysteresis: 1,
        waitMs: 500,
        stallMs: 1000,
        rateWindowMs: 100,
        rateStaleMs: 600,
      );
      final port = ReceivePort();
      final exit = ReceivePort();
      final stream = StreamIterator<dynamic>(port);
      Isolate? worker;
      try {
        worker = await Isolate.spawn(_pushWorker, {
          'path': path,
          'id': id,
          'port': port.sendPort,
        }, onExit: exit.sendPort);
        expect(
          await stream.moveNext().timeout(const Duration(seconds: 5)),
          isTrue,
        );
        expect(stream.current, 'started');
        final until = Stopwatch()..start();
        while (api.metrics(id).pending < 4 &&
            until.elapsed < const Duration(seconds: 5)) {
          await Future<void>.delayed(const Duration(milliseconds: 10));
        }
        expect(api.metrics(id).pending, 4);
        api.stop(id);
        expect(
          await stream.moveNext().timeout(const Duration(seconds: 5)),
          isTrue,
        );
        expect(stream.current, 'stopped');
      } finally {
        try {
          api.stop(id);
        } catch (_) {}
        if (worker != null) {
          await exit.first.timeout(const Duration(seconds: 5));
        }
        await stream.cancel();
        port.close();
        exit.close();
        api.free(id);
      }
    },
    skip: !enabled,
  );
}
