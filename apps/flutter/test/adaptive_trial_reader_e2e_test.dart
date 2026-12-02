import 'dart:async';
import 'dart:ffi';
import 'dart:io';
import 'dart:isolate';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/adaptive_trial.dart';
import 'package:ggtts_app/adaptive_trial_output.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/main.dart' show renderWithSession, renderWorker, controlWorkerAdaptive, controlCommand;
import 'package:ggtts_app/playback_session.dart';
import 'package:ggtts_app/pcm_queue.dart';
import 'package:ggtts_app/shared_engine_session.dart';

typedef _ModeC = Void Function(Int32);
typedef _ModeD = void Function(int);
void _waitingConsumer(Map<String, Object?> args) async {
  final commands = ReceivePort();
  (args['testControl'] as SendPort).send(commands.sendPort);
  (args['report'] as SendPort).send({'adaptiveConsumerReady': true});
  await commands.first;
  commands.close(); // intentionally die without the normal finish handshake
}

void _waitingMonitor(Map<String, Object?> args) async {
  final control = ReceivePort();
  (args['testControl'] as SendPort).send(control.sendPort);
  (args['report'] as SendPort).send({'adaptiveMonitorReady': control.sendPort});
  await control.first;
  control.close(); // hard monitor death without expected shutdown
}

void _fullProducer(Map<String, Object?> args) {
  final report = args['port'] as SendPort;
  final api = AdaptiveTrialApi(openGgtts());
  report.send('started');
  try {
    api.push(args['id'] as int, Float32List(500000), 24000);
    report.send('unexpected');
  } catch (_) {
    report.send('woken');
  }
}

void main() {
  final enabled =
      Platform.isLinux && Platform.environment['GGTTS_ADAPTIVE_E2E'] == '1';
  test('independent Stop fences pre-rate clock before PCM allocation', () async {
    final events = ReceivePort();
    final exit = ReceivePort();
    final api = AdaptiveTrialApi(openGgtts());
    final isolate = await Isolate.spawn(controlWorkerAdaptive, events.sendPort, onExit: exit.sendPort);
    try {
      final ready = await events.first.timeout(const Duration(seconds: 5)) as Map;
      expect(ready['error'], isNull, reason: '$ready');
      final port = ready['port'] as SendPort;
      final clock = ready['adaptiveClock'] as int;
      api.clockStart(clock);
      expect(await controlCommand(port, 'stop'), isNull);
      expect(() => api.clockStart(clock), throwsA(isA<ReadStopped>()));
      expect(await controlCommand(port, 'close'), isNull);
      await exit.first.timeout(const Duration(seconds: 5));
    } finally { isolate.kill(); events.close(); exit.close(); }
  }, skip: !enabled);

  test(
    'real reader sends sentence PCM through adaptive producer, consumer and monitor',
    () async {
      final lib = openGgtts();
      lib.lookupFunction<_ModeC, _ModeD>('fake_mode')(1);
      final audio = PlaybackSession.reserve()!;
      final cancel = CancellationApi(lib);
      final token = cancel.create();
      final session = SharedEngineSession(GgttsModelApi(Ggtts(lib)));
      final dir = await Directory.systemTemp.createTemp(
        'ggtts-adaptive-reader-',
      );
      final port = ReceivePort();
      final messages = <Map>[];
      final subscription = port.listen((dynamic value) {
        if (value is Map) messages.add(value);
      });
      try {
        await renderWithSession({
          'port': port.sendPort,
          'audio': audio.id,
          'token': token,
          'cancellable': true,
          'adaptiveTrial': true,
          'adaptiveConfig': const {
            'rate': 24000,
            'capacity': 480000,
            'min': 24000,
            'initial': 48000,
            'horizon': 120000,
            'hysteresis': 6000,
            'waitMs': 3000,
            'stallMs': 30000,
            'rateWindowMs': 2000,
            'rateStaleMs': 6000,
          },
          'adaptiveReadId': 1,
          'boundaryEvents': true,
          'requireBoundaries': true,
          'load': <String, Object?>{},
          'render': {
            'output': {'stream': 'raw'},
          },
          'options': <String, Object?>{},
          'text': 'Test.',
          'library': dir.path,
        }, session);
        await Future<void>.delayed(Duration.zero);
        expect(messages.any((m) => m['audioHandedOff'] == true), isTrue);
        expect(messages.any((m) => m['adaptiveClosed'] == true), isTrue);
        expect(
          messages.any((m) => m['done'] == true),
          isTrue,
          reason: '$messages',
        );
      } finally {
        await session.close();
        cancel.free(token);
        await subscription.cancel();
        port.close();
        await dir.delete(recursive: true);
      }
    },
    skip: !enabled,
    timeout: const Timeout(Duration(seconds: 25)),
  );

  test(
    'Stop during native render wakes adaptive workers and removes partial read',
    () async {
      final lib = openGgtts();
      lib.lookupFunction<_ModeC, _ModeD>('fake_mode')(1);
      lib.lookupFunction<_ModeC, _ModeD>('fake_block_after_piece')(1);
      final audio = PlaybackSession.reserve()!;
      final cancel = CancellationApi(lib);
      final token = cancel.create();
      final dir = await Directory.systemTemp.createTemp('ggtts-adaptive-stop-');
      final port = ReceivePort();
      final exit = ReceivePort();
      final stream = StreamIterator<dynamic>(port);
      int? id;
      Isolate? worker;
      var exited = false;
      try {
        worker = await Isolate.spawn(renderWorker, {
          'port': port.sendPort,
          'audio': audio.id,
          'token': token,
          'cancellable': true,
          'adaptiveTrial': true,
          'adaptiveConfig': const {
            'rate': 24000,
            'capacity': 480000,
            'min': 24000,
            'initial': 48000,
            'horizon': 120000,
            'hysteresis': 6000,
            'waitMs': 3000,
            'stallMs': 30000,
            'rateWindowMs': 2000,
            'rateStaleMs': 6000,
          },
          'adaptiveReadId': 1,
          'boundaryEvents': true,
          'requireBoundaries': true,
          'load': <String, Object?>{},
          'render': {
            'output': {'stream': 'raw'},
          },
          'options': <String, Object?>{},
          'text': 'Test.',
          'library': dir.path,
        }, onExit: exit.sendPort);
        var ready = false;
        while (!ready) {
          expect(
            await stream.moveNext().timeout(const Duration(seconds: 8)),
            isTrue,
          );
          final message = stream.current;
          if (message is Map && message['adaptiveId'] is int) {
            id = message['adaptiveId'] as int;
          }
          if (message is Map && message['audioReady'] == true) ready = true;
          if (message is Map && message['error'] != null) {
            fail('${message['error']}');
          }
        }
        expect(id, isNotNull);
        AdaptiveTrialApi(lib).stop(id!);
        audio.stop();
        cancel.signal(token);
        var stopped = false;
        while (!stopped) {
          expect(
            await stream.moveNext().timeout(const Duration(seconds: 8)),
            isTrue,
          );
          final message = stream.current;
          if (message is Map && message['error'] != null) {
            fail('${message['error']}');
          }
          if (message is Map && message['stopped'] == true) stopped = true;
        }
        await exit.first.timeout(const Duration(seconds: 8));
        exited = true;
        expect(await dir.list().toList(), isEmpty);
      } finally {
        lib.lookupFunction<_ModeC, _ModeD>('fake_block_after_piece')(0);
        try {
          if (id != null) AdaptiveTrialApi(lib).stop(id);
        } catch (_) {}
        try {
          audio.stop();
        } catch (_) {}
        try {
          cancel.signal(token);
        } catch (_) {}
        if (worker != null && !exited) {
          await exit.first.timeout(const Duration(seconds: 8));
        }
        cancel.free(token);
        await stream.cancel();
        port.close();
        exit.close();
        await dir.delete(recursive: true);
      }
    },
    skip: !enabled,
    timeout: const Timeout(Duration(seconds: 30)),
  );

  test('fixed and adaptive gates refuse before attaching output', () async {
    final session = SharedEngineSession(GgttsModelApi(Ggtts(openGgtts())));
    final dir = await Directory.systemTemp.createTemp(
      'ggtts-adaptive-conflict-',
    );
    final port = ReceivePort();
    final messages = <Map>[];
    final sub = port.listen((dynamic m) {
      if (m is Map) messages.add(m);
    });
    var attached = false;
    try {
      await renderWithSession(
        {
          'port': port.sendPort,
          'audio': 1,
          'adaptiveTrial': true,
          'adaptiveConfig': const {
            'rate': 24000,
            'capacity': 480000,
            'min': 24000,
            'initial': 48000,
            'horizon': 120000,
            'hysteresis': 6000,
            'waitMs': 3000,
            'stallMs': 30000,
            'rateWindowMs': 2000,
            'rateStaleMs': 6000,
          },
          'playbackPrebufferMs': 1000,
          'load': <String, Object?>{},
          'render': <String, Object?>{},
          'options': <String, Object?>{},
          'text': 'Test.',
          'library': dir.path,
        },
        session,
        attachAudio: (_) {
          attached = true;
          throw StateError('must not attach');
        },
      );
      await Future<void>.delayed(Duration.zero);
      expect(attached, isFalse);
      expect(messages.any((m) => m['adaptiveSafe'] == true), isTrue);
      expect(
        messages.any(
          (m) => '${m['error']}'.contains(
            'cannot be combined with fixed playback prebuffer',
          ),
        ),
        isTrue,
      );
      expect(await dir.list().toList(), isEmpty);
    } finally {
      await session.close();
      await sub.cancel();
      port.close();
      await dir.delete(recursive: true);
    }
  }, skip: !enabled);

  test(
    'unexpected consumer death wakes a producer blocked at capacity',
    () async {
      final audio = PlaybackSession.reserve()!;
      final report = ReceivePort();
      final controls = ReceivePort();
      final consumerPort = controls.first;
      final output = await AdaptiveTrialOutput.start(
        config: const {
          'rate': 24000,
          'capacity': 480000,
          'min': 24000,
          'initial': 48000,
          'horizon': 120000,
          'hysteresis': 6000,
          'waitMs': 3000,
          'stallMs': 30000,
          'rateWindowMs': 2000,
          'rateStaleMs': 6000,
        },
        audio: audio.id,
        readId: 1,
        forward: report.sendPort,
        consumerEntry: _waitingConsumer,
        consumerTestPort: controls.sendPort,
      );
      final control =
          await consumerPort.timeout(const Duration(seconds: 5)) as SendPort;
      final events = ReceivePort();
      final exit = ReceivePort();
      final stream = StreamIterator<dynamic>(events);
      Isolate? worker;
      var exited = false;
      try {
        expect(audio.init(sampleRate: 24000), 0);
        worker = await Isolate.spawn(_fullProducer, {
          'id': output.id,
          'port': events.sendPort,
        }, onExit: exit.sendPort);
        expect(
          await stream.moveNext().timeout(const Duration(seconds: 5)),
          isTrue,
        );
        expect(stream.current, 'started');
        final clock = Stopwatch()..start();
        while (output.api.metrics(output.id).pending < 480000 &&
            clock.elapsed < const Duration(seconds: 5)) {
          await Future<void>.delayed(const Duration(milliseconds: 10));
        }
        expect(output.api.metrics(output.id).pending, 480000);
        control.send(true);
        expect(
          await stream.moveNext().timeout(const Duration(seconds: 5)),
          isTrue,
        );
        expect(stream.current, 'woken');
        await exit.first.timeout(const Duration(seconds: 5));
        exited = true;
        await expectLater(
          output.close(),
          throwsA(
            predicate(
              (e) =>
                  e is AdaptiveTrialClosedFailure &&
                  e.toString().contains('consumer exited') &&
                  !e.toString().contains('timed out'),
            ),
          ),
        );
      } finally {
        try {
          output.stop();
        } catch (_) {}
        try {
          audio.stop();
        } catch (_) {}
        if (worker != null && !exited) {
          await exit.first.timeout(const Duration(seconds: 5));
        }
        await stream.cancel();
        events.close();
        exit.close();
        controls.close();
        report.close();
        audio.release();
      }
    },
    skip: !enabled,
    timeout: const Timeout(Duration(seconds: 25)),
  );

  test(
    'hard monitor death notifies UI and lets it wake a full producer',
    () async {
      final audio = PlaybackSession.reserve()!;
      final report = ReceivePort();
      final streamReport = StreamIterator<dynamic>(report);
      final controls = ReceivePort();
      final monitorControl = controls.first;
      final output = await AdaptiveTrialOutput.start(
        config: const {
          'rate': 24000,
          'capacity': 480000,
          'min': 24000,
          'initial': 48000,
          'horizon': 120000,
          'hysteresis': 6000,
          'waitMs': 3000,
          'stallMs': 30000,
          'rateWindowMs': 2000,
          'rateStaleMs': 6000,
        },
        audio: audio.id,
        readId: 77,
        forward: report.sendPort,
        monitorEntry: _waitingMonitor,
        monitorTestPort: controls.sendPort,
      );
      final killMonitor =
          await monitorControl.timeout(const Duration(seconds: 5)) as SendPort;
      final events = ReceivePort();
      final exit = ReceivePort();
      final stream = StreamIterator<dynamic>(events);
      Isolate? worker;
      var exited = false;
      var outputClosed = false;
      try {
        expect(audio.init(sampleRate: 24000), 0);
        worker = await Isolate.spawn(_fullProducer, {
          'id': output.id,
          'port': events.sendPort,
        }, onExit: exit.sendPort);
        expect(
          await stream.moveNext().timeout(const Duration(seconds: 5)),
          isTrue,
        );
        final clock = Stopwatch()..start();
        while (output.api.metrics(output.id).pending +
                    output.api.metrics(output.id).inFlight <
                480000 &&
            clock.elapsed < const Duration(seconds: 5)) {
          await Future<void>.delayed(const Duration(milliseconds: 10));
        }
        expect(
          output.api.metrics(output.id).pending +
              output.api.metrics(output.id).inFlight,
          480000,
        );
        killMonitor.send(true);
        var notified = false;
        while (!notified) {
          expect(
            await streamReport.moveNext().timeout(const Duration(seconds: 5)),
            isTrue,
          );
          final m = streamReport.current;
          if (m is Map &&
              m['adaptiveMonitorExited'] == true &&
              m['adaptiveReadId'] == 77) {
            notified = true;
            // Independent UI reaction: stop native queue and audio while render is blocked.
            output.stop();
            audio.stop();
          }
        }
        expect(
          await stream.moveNext().timeout(const Duration(seconds: 5)),
          isTrue,
        );
        expect(stream.current, 'woken');
        await exit.first.timeout(const Duration(seconds: 5));
        exited = true;
        await expectLater(
          output.close().timeout(const Duration(seconds: 8)),
          throwsA(isA<AdaptiveTrialClosedFailure>()),
        );
        outputClosed = true;
      } finally {
        try {
          output.stop();
        } catch (_) {}
        try {
          audio.stop();
        } catch (_) {}
        if (worker != null && !exited) {
          await exit.first.timeout(const Duration(seconds: 5));
        }
        if (!outputClosed) {
          try {
            await output.close();
          } catch (_) {}
        }
        await stream.cancel();
        await streamReport.cancel();
        events.close();
        exit.close();
        controls.close();
        report.close();
        audio.release();
      }
    },
    skip: !enabled,
    timeout: const Timeout(Duration(seconds: 25)),
  );

  test(
    'Stop wakes an output consumer blocked while paused before queue free',
    () async {
      final audio = PlaybackSession.reserve()!;
      final report = ReceivePort();
      final messages = <Map>[];
      final subscription = report.listen((dynamic value) {
        if (value is Map) messages.add(value);
      });
      final output = await AdaptiveTrialOutput.start(
        config: const {
          'rate': 24000,
          'capacity': 480000,
          'min': 24000,
          'initial': 48000,
          'horizon': 120000,
          'hysteresis': 6000,
          'waitMs': 3000,
          'stallMs': 30000,
          'rateWindowMs': 2000,
          'rateStaleMs': 6000,
        },
        audio: audio.id,
        readId: 1,
        forward: report.sendPort,
      );
      var closed = false;
      try {
        expect(audio.init(sampleRate: 24000), 0);
        expect(audio.pause(), 0);
        output.api.push(output.id, Float32List.fromList([1, 2, 3, 4]), 24000);
        output.api.boundary(output.id, 4);
        await Future<void>.delayed(const Duration(milliseconds: 150));
        output.stop();
        audio.stop();
        await output.close().timeout(const Duration(seconds: 8));
        closed = true;
        expect(messages.any((m) => m['audioHandedOff'] == true), isFalse);
      } finally {
        if (!closed) {
          try {
            output.stop();
            audio.stop();
            await output.close();
          } catch (_) {}
        }
        audio.release();
        await subscription.cancel();
        report.close();
      }
    },
    skip: !enabled,
    timeout: const Timeout(Duration(seconds: 20)),
  );
}
