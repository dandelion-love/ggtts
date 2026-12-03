import 'dart:async';
import 'dart:ffi';
import 'dart:io';
import 'dart:isolate';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/adaptive_trial.dart';
import 'package:ggtts_app/adaptive_trial_output.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/main.dart'
    show renderWithSession, renderWorker, controlWorkerAdaptive, controlCommand;
import 'package:ggtts_app/playback_session.dart';
import 'package:ggtts_app/pcm_queue.dart';
import 'package:ggtts_app/shared_engine_session.dart';
import 'package:ggtts_app/saved_reads.dart';

typedef _ModeC = Void Function(Int32);
typedef _ModeD = void Function(int);
typedef _CountC = Int32 Function();
typedef _CountD = int Function();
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

void _delayedActivationConsumer(Map<String, Object?> args) async {
  final report = args['report'] as SendPort;
  final monitor = args['monitor'] as SendPort;
  final activation = ReceivePort();
  final ready = ReceivePort();
  final allow = ReceivePort();
  report.send({
    'adaptiveConsumerReady': true,
    'activationPort': activation.sendPort,
    'readyAck': ready.sendPort,
  });
  await ready.first;
  await activation.first;
  (args['testControl'] as SendPort).send(allow.sendPort);
  await allow.first;
  final finishing = ReceivePort();
  monitor.send({'consumerFinishing': finishing.sendPort});
  await finishing.first;
  final done = ReceivePort();
  report.send({'adaptiveConsumerEnded': true, 'ack': done.sendPort});
  await done.first;
  activation.close();
  ready.close();
  allow.close();
  finishing.close();
  done.close();
}

void _delayedShutdownMonitor(Map<String, Object?> args) {
  final commands = ReceivePort();
  (args['report'] as SendPort).send({
    'adaptiveMonitorReady': commands.sendPort,
  });
  commands.listen((dynamic value) async {
    if (value is! Map) return;
    if (value['consumerFinishing'] is SendPort) {
      (value['consumerFinishing'] as SendPort).send(true);
    } else if (value['shutdown'] is SendPort) {
      final release = ReceivePort();
      (args['testControl'] as SendPort).send(release.sendPort);
      await release.first;
      final receipt = ReceivePort();
      (value['shutdown'] as SendPort).send(receipt.sendPort);
      await receipt.first;
      receipt.close();
      release.close();
      commands.close();
    }
  });
}

void _twoFailureConsumer(Map<String, Object?> args) async {
  final report = args['report'] as SendPort;
  final monitor = args['monitor'] as SendPort;
  final ready = ReceivePort();
  final trigger = ReceivePort();
  report.send({'adaptiveConsumerReady': true, 'readyAck': ready.sendPort});
  await ready.first;
  (args['testControl'] as SendPort).send(trigger.sendPort);
  final reverse = await trigger.first == true;
  if (reverse) {
    report.send({'adaptiveConsumerError': 'push failure'});
    report.send({'adaptiveMonitorError': 'monitor failure'});
  } else {
    report.send({'adaptiveMonitorError': 'monitor failure'});
    report.send({'adaptiveConsumerError': 'push failure'});
  }
  final finishing = ReceivePort();
  monitor.send({'consumerFinishing': finishing.sendPort});
  await finishing.first;
  final done = ReceivePort();
  report.send({'adaptiveConsumerEnded': true, 'ack': done.sendPort});
  await done.first;
  ready.close();
  trigger.close();
  finishing.close();
  done.close();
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

// Mimics the render isolate blocked in a synchronous bounded producer push.
void _blockedHandoffRenderer(Map<String, Object?> args) async {
  final ui = args['ui'] as SendPort;
  final events = ReceivePort();
  final audio = PlaybackSession.reserve()!;
  final output = await AdaptiveTrialOutput.start(
    audio: audio.id,
    readId: 921,
    forward: ui,
    config: const {
      'rate': 24000,
      'capacity': 24000,
      'min': 1,
      'initial': 100,
      'horizon': 240,
      'hysteresis': 1,
      'waitMs': 10,
      'stallMs': 30000,
      'rateWindowMs': 100,
      'rateStaleMs': 1000,
    },
  );
  try {
    if (audio.init(sampleRate: 24000) != 0) throw StateError('audio init');
    ui.send({'started': true, 'id': output.id, 'audio': audio.id});
    try {
      output.api.push(output.id, Float32List(1000000), 24000);
      ui.send({'producerReturned': true});
    } catch (_) {
      ui.send({'producerStopped': true});
    }
    await output.close();
  } finally {
    audio.release();
    events.close();
    ui.send({'closed': true});
  }
}

void main() {
  final enabled =
      Platform.isLinux && Platform.environment['GGTTS_ADAPTIVE_E2E'] == '1';
  test('ABI 11 missing first-clock symbol fails closed', () {
    expect(() => AdaptiveTrialApi(openGgtts()), throwsUnsupportedError);
  }, skip: !enabled || Platform.environment['GGTTS_MISSING_ABI11'] != '1');
  test('native clock capability follows the loaded ABI', () async {
    final api = AdaptiveTrialApi(openGgtts());
    final abi11 = Platform.environment['GGTTS_EXPECT_ABI11'] == '1';
    expect(api.hasFirstClockRecord, abi11);
    if (!abi11) return;
    final clock = api.clockNew();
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
    try {
      api.clockStart(clock);
      await Future<void>.delayed(const Duration(milliseconds: 15));
      expect(api.clockTick(clock, 0, end: true), isFalse);
      await Future<void>.delayed(const Duration(milliseconds: 30));
      api.clockBind(clock, id);
      api.clockRecordFirst(clock, 240);
      expect(() => api.clockRecordFirst(clock, 240), throwsStateError);
    } finally {
      api.clockStop(clock);
      api.clockFree(clock);
      api.free(id);
    }
  }, skip: !enabled);
  test(
    'first handoff reaches UI while native producer blocks renderer',
    () async {
      final ui = ReceivePort();
      final messages = StreamIterator<dynamic>(ui);
      final renderer = await Isolate.spawn(_blockedHandoffRenderer, {
        'ui': ui.sendPort,
      });
      int? id;
      int? audioId;
      try {
        while (id == null) {
          expect(
            await messages.moveNext().timeout(const Duration(seconds: 8)),
            isTrue,
          );
          final m = messages.current;
          if (m is Map && m['started'] == true) {
            id = m['id'] as int;
            audioId = m['audio'] as int;
          }
        }
        var direct = false;
        while (!direct) {
          expect(
            await messages.moveNext().timeout(const Duration(seconds: 8)),
            isTrue,
          );
          final m = messages.current;
          if (m is Map &&
              (m['producerStopped'] == true || m['producerReturned'] == true))
            fail('producer was not blocked');
          if (m is Map && m['adaptiveFirstHandoffDirect'] == true) {
            expect(m['adaptiveReadId'], 921);
            expect(m['monoUs'], isA<int>());
            direct = true;
          }
        }
      } finally {
        if (id != null) AdaptiveTrialApi(openGgtts()).stop(id);
        if (audioId != null) PlaybackSession.attach(audioId).stop();
        try {
          while (await messages.moveNext().timeout(
            const Duration(seconds: 8),
          )) {
            final m = messages.current;
            if (m is Map && m['closed'] == true) break;
          }
        } finally {
          renderer.kill(priority: Isolate.beforeNextEvent);
          await messages.cancel();
          ui.close();
        }
      }
    },
    skip: !enabled,
    timeout: const Timeout(Duration(seconds: 30)),
  );

  test(
    'control Pause and Resume invalidate the pre-first-PCM clock interval',
    () async {
      final events = ReceivePort();
      final exit = ReceivePort();
      final api = AdaptiveTrialApi(openGgtts());
      final isolate = await Isolate.spawn(
        controlWorkerAdaptive,
        events.sendPort,
        onExit: exit.sendPort,
      );
      try {
        final ready =
            await events.first.timeout(const Duration(seconds: 5)) as Map;
        final port = ready['port'] as SendPort;
        final clock = ready['adaptiveClock'] as int;
        api.clockStart(clock);
        expect(await controlCommand(port, 'pause'), isNull);
        expect(await controlCommand(port, 'resume'), isNull);
        final id = api.create(
          rate: 24000,
          cap: 100,
          min: 1,
          initial: 2,
          horizon: 10,
          hysteresis: 1,
          waitMs: 500,
          stallMs: 1000,
          rateWindowMs: 10,
          rateStaleMs: 100,
        );
        try {
          api.clockBind(clock, id);
          expect(api.clockTick(clock, 4, end: true), isFalse);
        } finally {
          api.free(id);
        }
        expect(await controlCommand(port, 'stop'), isNull);
        expect(await controlCommand(port, 'close'), isNull);
        await exit.first.timeout(const Duration(seconds: 5));
      } finally {
        isolate.kill();
        events.close();
        exit.close();
      }
    },
    skip: !enabled,
  );

  test(
    'independent Stop fences pre-rate clock before PCM allocation',
    () async {
      final events = ReceivePort();
      final exit = ReceivePort();
      final api = AdaptiveTrialApi(openGgtts());
      final isolate = await Isolate.spawn(
        controlWorkerAdaptive,
        events.sendPort,
        onExit: exit.sendPort,
      );
      try {
        final ready =
            await events.first.timeout(const Duration(seconds: 5)) as Map;
        expect(ready['error'], isNull, reason: '$ready');
        final port = ready['port'] as SendPort;
        final clock = ready['adaptiveClock'] as int;
        api.clockStart(clock);
        expect(await controlCommand(port, 'stop'), isNull);
        expect(() => api.clockStart(clock), throwsA(isA<ReadStopped>()));
        expect(await controlCommand(port, 'close'), isNull);
        await exit.first.timeout(const Duration(seconds: 5));
      } finally {
        isolate.kill();
        events.close();
        exit.close();
      }
    },
    skip: !enabled,
  );

  test('consumer splits writes to fit a small native output ring', () async {
    final api = AdaptiveTrialApi(openGgtts());
    final audioLib = DynamicLibrary.open('libmp_audio_stream.so');
    final limit = audioLib.lookupFunction<_ModeC, _ModeD>(
      'fake_audio_push_limit',
    );
    final largest = audioLib.lookupFunction<_CountC, _CountD>(
      'fake_audio_largest_push',
    );
    final count = audioLib.lookupFunction<_CountC, _CountD>(
      'fake_audio_push_count',
    );
    final frames = audioLib.lookupFunction<_CountC, _CountD>(
      'fake_audio_pushed_frames',
    );
    final audio = PlaybackSession.reserve()!;
    final report = ReceivePort();
    final clock = api.clockNew();
    final output = await AdaptiveTrialOutput.start(
      audio: audio.id,
      readId: 97,
      clock: clock,
      forward: report.sendPort,
    );
    try {
      expect(audio.init(sampleRate: 100), 0);
      limit(2000); // playbackBufferMs(100) configures exactly 2,000 mono frames
      api.clockStart(clock);
      final id = output.activate(100, 20000);
      api.clockTick(clock, 3000, end: true);
      api.push(id, Float32List(3000), 100);
      await output.finish().timeout(const Duration(seconds: 8));
      expect(largest(), lessThanOrEqualTo(2000));
      expect(count(), greaterThanOrEqualTo(2));
      expect(frames(), 3000);
      await output.close().timeout(const Duration(seconds: 8));
    } finally {
      limit(0);
      api.clockFree(clock);
      audio.release();
      report.close();
    }
  }, skip: !enabled);

  test(
    'first PCM activation accepts 16, 24 and 48 kHz and stops safely',
    () async {
      final api = AdaptiveTrialApi(openGgtts());
      for (final rate in [16000, 24000, 48000]) {
        final audio = PlaybackSession.reserve()!;
        final report = ReceivePort();
        final clock = api.clockNew();
        final output = await AdaptiveTrialOutput.start(
          audio: audio.id,
          readId: rate,
          clock: clock,
          forward: report.sendPort,
        );
        try {
          api.clockStart(clock);
          final id = output.activate(rate, 5000);
          expect(id, greaterThan(0));
          api.clockTick(clock, 0, end: true);
          api.clockStop(clock);
          output.stop();
          audio.stop();
          await output.close().timeout(const Duration(seconds: 8));
        } finally {
          api.clockFree(clock);
          audio.release();
          report.close();
        }
      }
    },
    skip: !enabled,
  );

  test(
    'Stop between bind and worker publication fences the new queue',
    () async {
      final api = AdaptiveTrialApi(openGgtts());
      final audio = PlaybackSession.reserve()!;
      final report = ReceivePort();
      final clock = api.clockNew();
      final output = await AdaptiveTrialOutput.start(
        audio: audio.id,
        readId: 93,
        clock: clock,
        forward: report.sendPort,
        onCreated: (_) => api.clockStop(clock),
      );
      try {
        api.clockStart(clock);
        final id = output.activate(24000, 5000);
        expect(
          () => api.push(id, Float32List.fromList([1]), 24000),
          throwsA(isA<ReadStopped>()),
        );
        output.stop();
        await output.close().timeout(const Duration(seconds: 8));
      } finally {
        api.clockFree(clock);
        audio.release();
        report.close();
      }
    },
    skip: !enabled,
  );

  test(
    'Stop before bind refuses and releases a late first PCM allocation',
    () async {
      final api = AdaptiveTrialApi(openGgtts());
      final audio = PlaybackSession.reserve()!;
      final report = ReceivePort();
      final clock = api.clockNew();
      final output = await AdaptiveTrialOutput.start(
        audio: audio.id,
        readId: 92,
        clock: clock,
        forward: report.sendPort,
      );
      try {
        api.clockStart(clock);
        api.clockStop(clock);
        expect(() => output.activate(24000, 5000), throwsA(isA<ReadStopped>()));
        output.stop();
        await output.close().timeout(const Duration(seconds: 8));
      } finally {
        api.clockFree(clock);
        audio.release();
        report.close();
      }
    },
    skip: !enabled,
  );

  test(
    'cleanup waits for delayed activated consumer before freeing ID',
    () async {
      final api = AdaptiveTrialApi(openGgtts());
      final audio = PlaybackSession.reserve()!;
      final report = ReceivePort();
      final control = ReceivePort();
      final clock = api.clockNew();
      final output = await AdaptiveTrialOutput.start(
        audio: audio.id,
        readId: 94,
        clock: clock,
        forward: report.sendPort,
        consumerEntry: _delayedActivationConsumer,
        consumerTestPort: control.sendPort,
      );
      try {
        api.clockStart(clock);
        final id = output.activate(24000, 5000);
        final release =
            await control.first.timeout(const Duration(seconds: 5)) as SendPort;
        api.clockStop(clock);
        output.stop();
        var closed = false;
        final close = output.close().whenComplete(() => closed = true);
        await Future<void>.delayed(const Duration(milliseconds: 50));
        expect(closed, isFalse);
        expect(() => api.metrics(id), returnsNormally);
        release.send(true);
        await close.timeout(const Duration(seconds: 8));
        expect(() => api.metrics(id), throwsA(anything));
      } finally {
        api.clockFree(clock);
        audio.release();
        report.close();
        control.close();
      }
    },
    skip: !enabled,
  );

  test(
    'monitor shutdown waits for its receipt before freeing the queue',
    () async {
      final api = AdaptiveTrialApi(openGgtts());
      final audio = PlaybackSession.reserve()!;
      final report = ReceivePort();
      final control = ReceivePort();
      final clock = api.clockNew();
      final output = await AdaptiveTrialOutput.start(
        audio: audio.id,
        readId: 96,
        clock: clock,
        forward: report.sendPort,
        monitorEntry: _delayedShutdownMonitor,
        monitorTestPort: control.sendPort,
      );
      try {
        api.clockStart(clock);
        final id = output.activate(24000, 5000);
        api.clockStop(clock);
        output.stop();
        var closed = false;
        final close = output.close().whenComplete(() => closed = true);
        final release =
            await control.first.timeout(const Duration(seconds: 5)) as SendPort;
        await Future<void>.delayed(const Duration(milliseconds: 50));
        expect(closed, isFalse);
        expect(() => api.metrics(id), returnsNormally);
        release.send(true);
        await close.timeout(const Duration(seconds: 8));
        expect(() => api.metrics(id), throwsA(anything));
      } finally {
        api.clockFree(clock);
        audio.release();
        report.close();
        control.close();
      }
    },
    skip: !enabled,
  );

  test(
    'monitor death before ID is reported and prestarted consumer exits',
    () async {
      final api = AdaptiveTrialApi(openGgtts());
      final audio = PlaybackSession.reserve()!;
      final report = ReceivePort();
      final messages = StreamIterator<dynamic>(report);
      final control = ReceivePort();
      final monitor = control.first;
      final clock = api.clockNew();
      final output = await AdaptiveTrialOutput.start(
        audio: audio.id,
        readId: 95,
        clock: clock,
        forward: report.sendPort,
        monitorEntry: _waitingMonitor,
        monitorTestPort: control.sendPort,
      );
      try {
        api.clockStart(clock);
        (await monitor as SendPort).send(true);
        var exited = false;
        while (!exited) {
          expect(
            await messages.moveNext().timeout(const Duration(seconds: 5)),
            isTrue,
          );
          final event = messages.current;
          exited = event is Map && event['adaptiveMonitorExited'] == true;
        }
        api.clockStop(clock);
        output.stop();
        await expectLater(
          output.close().timeout(const Duration(seconds: 8)),
          throwsA(isA<AdaptiveTrialClosedFailure>()),
        );
      } finally {
        api.clockFree(clock);
        audio.release();
        await messages.cancel();
        report.close();
        control.close();
      }
    },
    skip: !enabled,
  );

  test('prestarted workers can stop before the first PCM', () async {
    final audio = PlaybackSession.reserve()!;
    final report = ReceivePort();
    final api = AdaptiveTrialApi(openGgtts());
    final clock = api.clockNew();
    final output = await AdaptiveTrialOutput.start(
      audio: audio.id,
      readId: 91,
      clock: clock,
      forward: report.sendPort,
    );
    try {
      api.clockStart(clock);
      api.clockStop(clock);
      output.stop();
      await output.close().timeout(const Duration(seconds: 8));
      expect(() => output.activate(24000, 5000), throwsA(anything));
    } finally {
      api.clockFree(clock);
      audio.release();
      report.close();
    }
  }, skip: !enabled);

  test('boundary-only EOF safely exits without allocating output', () async {
    final lib = openGgtts();
    lib.lookupFunction<_ModeC, _ModeD>('fake_mode')(1);
    final noPcm = lib.lookupFunction<_ModeC, _ModeD>('fake_no_pcm');
    noPcm(1);
    final api = AdaptiveTrialApi(lib);
    final clock = api.clockNew();
    final audio = PlaybackSession.reserve()!;
    final cancel = CancellationApi(lib);
    final token = cancel.create();
    final session = SharedEngineSession(GgttsModelApi(Ggtts(lib)));
    final dir = await Directory.systemTemp.createTemp('ggtts-adaptive-empty-');
    final port = ReceivePort();
    final messages = <Map>[];
    final sub = port.listen((dynamic event) {
      if (event is Map) messages.add(event);
    });
    try {
      await renderWithSession({
        'port': port.sendPort,
        'audio': audio.id,
        'token': token,
        'cancellable': true,
        'adaptiveTrial': true,
        'adaptiveClock': clock,
        'adaptiveWaitMs': 3000,
        'adaptiveReadId': 3,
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
      expect(messages.any((m) => m['adaptiveId'] != null), isFalse);
      expect(
        messages.any((m) => m['adaptiveSafe'] == true),
        isTrue,
        reason: '$messages',
      );
    } finally {
      noPcm(0);
      api.clockFree(clock);
      cancel.free(token);
      await session.close();
      await sub.cancel();
      port.close();
      await dir.delete(recursive: true);
    }
  }, skip: !enabled);

  for (final reverse in [false, true]) {
    test(
      'concurrent monitor and consumer failures are both retained $reverse',
      () async {
        final api = AdaptiveTrialApi(openGgtts());
        final audio = PlaybackSession.reserve()!;
        final report = ReceivePort();
        final control = ReceivePort();
        final clock = api.clockNew();
        final output = await AdaptiveTrialOutput.start(
          audio: audio.id,
          readId: 98,
          config: const {
            'rate': 24000,
            'capacity': 100,
            'min': 1,
            'initial': 2,
            'horizon': 10,
            'hysteresis': 1,
            'waitMs': 100,
            'stallMs': 1000,
            'rateWindowMs': 10,
            'rateStaleMs': 100,
          },
          clock: clock,
          forward: report.sendPort,
          consumerEntry: _twoFailureConsumer,
          consumerTestPort: control.sendPort,
        );
        try {
          (await control.first.timeout(const Duration(seconds: 5)) as SendPort)
              .send(reverse);
          await Future<void>.delayed(const Duration(milliseconds: 100));
          Object? failure;
          try {
            await output.close().timeout(const Duration(seconds: 8));
          } catch (e) {
            failure = e;
          }
          expect(failure, isA<AdaptiveTrialClosedFailure>());
          expect(failure.toString(), contains('monitor failure'));
          expect(failure.toString(), contains('push failure'));
        } finally {
          api.clockFree(clock);
          audio.release();
          report.close();
          control.close();
        }
      },
      skip: !enabled,
    );
  }

  test('unrequested native push -3 remains an output error', () async {
    final lib = openGgtts();
    lib.lookupFunction<_ModeC, _ModeD>('fake_mode')(1);
    final audioLib = DynamicLibrary.open('libmp_audio_stream.so');
    final force = audioLib.lookupFunction<_ModeC, _ModeD>(
      'fake_audio_force_push',
    );
    final api = AdaptiveTrialApi(lib);
    final clock = api.clockNew();
    final audio = PlaybackSession.reserve()!;
    final cancel = CancellationApi(lib);
    final token = cancel.create();
    final session = SharedEngineSession(GgttsModelApi(Ggtts(lib)));
    final dir = await Directory.systemTemp.createTemp(
      'ggtts-adaptive-output-error-',
    );
    final library = SavedReads(dir);
    final previous = await library.begin(text: 'Previous.', options: {});
    previous.append(Pcm(Float32List.fromList([0.1, 0.2]), 24000));
    final previousToken = previous.finish();
    final port = ReceivePort();
    final messages = <Map>[];
    final sub = port.listen((dynamic event) {
      if (event is Map) messages.add(event);
    });
    try {
      force(-3);
      await renderWithSession({
        'port': port.sendPort,
        'audio': audio.id,
        'token': token,
        'cancellable': true,
        'adaptiveTrial': true,
        'adaptiveClock': clock,
        'adaptiveWaitMs': 3000,
        'adaptiveReadId': 4,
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
      expect(
        messages.any((m) => m['stopped'] == true),
        isFalse,
        reason: '$messages',
      );
      expect(
        messages.any(
          (m) =>
              (m['error']?.toString() ?? '').contains('output was interrupted'),
        ),
        isTrue,
        reason: '$messages',
      );
      final preserved = await library.completedPending();
      expect(preserved.map((read) => read.token), [previousToken]);
    } finally {
      force(0);
      api.clockFree(clock);
      cancel.free(token);
      await session.close();
      await sub.cancel();
      port.close();
      await dir.delete(recursive: true);
    }
  }, skip: !enabled);

  test(
    'empty PCM is accepted without activating output before real samples',
    () async {
      final lib = openGgtts();
      lib.lookupFunction<_ModeC, _ModeD>('fake_mode')(1);
      final outputSuccess = lib.lookupFunction<_ModeC, _ModeD>(
        'fake_output_success',
      );
      outputSuccess(1);
      final emptyFirst = lib.lookupFunction<_ModeC, _ModeD>('fake_empty_first');
      final stage = lib.lookupFunction<_CountC, _CountD>('fake_stage');
      emptyFirst(2);
      final audio = PlaybackSession.reserve()!;
      final cancel = CancellationApi(lib);
      final token = cancel.create();
      final api = AdaptiveTrialApi(lib);
      final clock = api.clockNew();
      final dir = await Directory.systemTemp.createTemp('ggtts-empty-first-');
      final port = ReceivePort();
      final exit = ReceivePort();
      final messages = <Map>[];
      final exited = exit.first;
      final sub = port.listen((dynamic value) {
        if (value is Map) messages.add(value);
      });
      Isolate? worker;
      try {
        worker = await Isolate.spawn(renderWorker, {
          'port': port.sendPort,
          'audio': audio.id,
          'token': token,
          'cancellable': true,
          'adaptiveTrial': true,
          'adaptiveClock': clock,
          'adaptiveWaitMs': 3000,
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
        final deadline = DateTime.now().add(const Duration(seconds: 10));
        while (stage() != 42 && DateTime.now().isBefore(deadline)) {
          await Future<void>.delayed(const Duration(milliseconds: 10));
        }
        expect(stage(), 42, reason: '$messages');
        while (!messages.any((m) => m.containsKey('boundaryPcmProvisional')) &&
            DateTime.now().isBefore(deadline)) {
          await Future<void>.delayed(const Duration(milliseconds: 10));
        }
        expect(
          messages.any((m) => m.containsKey('boundaryPcmProvisional')),
          isTrue,
        );
        while (!messages.any(
              (m) => m['boundary'] is Map && (m['boundary'] as Map)['end'] == 0,
            ) &&
            DateTime.now().isBefore(deadline)) {
          await Future<void>.delayed(const Duration(milliseconds: 10));
        }
        expect(
          messages.any(
            (m) => m['boundary'] is Map && (m['boundary'] as Map)['end'] == 0,
          ),
          isTrue,
        );
        expect(messages.any((m) => m.containsKey('adaptiveId')), isFalse);
        expect(messages.any((m) => m['audioReady'] == true), isFalse);
        api.clockPause(clock, true);
        api.clockPause(clock, false);
        emptyFirst(0);
        await exited.timeout(const Duration(seconds: 30));
        worker = null;
        await Future<void>.delayed(Duration.zero);
        expect(
          messages.any((m) => m['done'] == true),
          isTrue,
          reason: '$messages',
        );
        expect(
          messages.any((m) => m['audioHandedOff'] == true),
          isTrue,
          reason: '$messages',
        );
      } finally {
        emptyFirst(0);
        outputSuccess(0);
        if (worker != null) {
          cancel.signal(token);
          audio.stop();
          await exited.timeout(const Duration(seconds: 10));
        }
        api.clockFree(clock);
        cancel.free(token);
        await sub.cancel();
        port.close();
        exit.close();
        await dir.delete(recursive: true);
      }
    },
    skip: !enabled,
    timeout: const Timeout(Duration(seconds: 60)),
  );

  test(
    'Stop after an empty PCM prevents activation and removes partial output',
    () async {
      final lib = openGgtts();
      lib.lookupFunction<_ModeC, _ModeD>('fake_mode')(1);
      final outputSuccess = lib.lookupFunction<_ModeC, _ModeD>(
        'fake_output_success',
      );
      outputSuccess(1);
      final emptyFirst = lib.lookupFunction<_ModeC, _ModeD>('fake_empty_first');
      final stage = lib.lookupFunction<_CountC, _CountD>('fake_stage');
      emptyFirst(2);
      final audio = PlaybackSession.reserve()!;
      final cancel = CancellationApi(lib);
      final token = cancel.create();
      final api = AdaptiveTrialApi(lib);
      final clock = api.clockNew();
      final dir = await Directory.systemTemp.createTemp('ggtts-empty-first-');
      final port = ReceivePort();
      final exit = ReceivePort();
      final messages = <Map>[];
      final exited = exit.first;
      final sub = port.listen((dynamic value) {
        if (value is Map) messages.add(value);
      });
      Isolate? worker;
      try {
        worker = await Isolate.spawn(renderWorker, {
          'port': port.sendPort,
          'audio': audio.id,
          'token': token,
          'cancellable': true,
          'adaptiveTrial': true,
          'adaptiveClock': clock,
          'adaptiveWaitMs': 3000,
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
        final deadline = DateTime.now().add(const Duration(seconds: 10));
        while (stage() != 42 && DateTime.now().isBefore(deadline)) {
          await Future<void>.delayed(const Duration(milliseconds: 10));
        }
        expect(stage(), 42, reason: '$messages');
        while (!messages.any((m) => m.containsKey('boundaryPcmProvisional')) &&
            DateTime.now().isBefore(deadline)) {
          await Future<void>.delayed(const Duration(milliseconds: 10));
        }
        expect(
          messages.any((m) => m.containsKey('boundaryPcmProvisional')),
          isTrue,
        );
        while (!messages.any(
              (m) => m['boundary'] is Map && (m['boundary'] as Map)['end'] == 0,
            ) &&
            DateTime.now().isBefore(deadline)) {
          await Future<void>.delayed(const Duration(milliseconds: 10));
        }
        expect(
          messages.any(
            (m) => m['boundary'] is Map && (m['boundary'] as Map)['end'] == 0,
          ),
          isTrue,
        );
        expect(messages.any((m) => m.containsKey('adaptiveId')), isFalse);
        expect(messages.any((m) => m['audioReady'] == true), isFalse);
        api.clockStop(clock);
        audio.stop();
        cancel.signal(token);
        emptyFirst(0);
        await exited.timeout(const Duration(seconds: 10));
        worker = null;
        await Future<void>.delayed(Duration.zero);
        expect(
          messages.any((m) => m['stopped'] == true),
          isTrue,
          reason: '$messages',
        );
        expect(messages.any((m) => m.containsKey('adaptiveId')), isFalse);
        expect(await dir.list().toList(), isEmpty);
      } finally {
        emptyFirst(0);
        outputSuccess(0);
        if (worker != null) {
          cancel.signal(token);
          audio.stop();
          await exited.timeout(const Duration(seconds: 10));
        }
        api.clockFree(clock);
        cancel.free(token);
        await sub.cancel();
        port.close();
        exit.close();
        await dir.delete(recursive: true);
      }
    },
    skip: !enabled,
    timeout: const Timeout(Duration(seconds: 60)),
  );

  test(
    'empty-only read fails cleanly without activating output',
    () async {
      final lib = openGgtts();
      lib.lookupFunction<_ModeC, _ModeD>('fake_mode')(1);
      final outputSuccess = lib.lookupFunction<_ModeC, _ModeD>(
        'fake_output_success',
      );
      outputSuccess(1);
      final emptyFirst = lib.lookupFunction<_ModeC, _ModeD>('fake_empty_first');
      final stage = lib.lookupFunction<_CountC, _CountD>('fake_stage');
      emptyFirst(3);
      final audio = PlaybackSession.reserve()!;
      final cancel = CancellationApi(lib);
      final token = cancel.create();
      final api = AdaptiveTrialApi(lib);
      final clock = api.clockNew();
      final dir = await Directory.systemTemp.createTemp('ggtts-empty-first-');
      final port = ReceivePort();
      final exit = ReceivePort();
      final messages = <Map>[];
      final exited = exit.first;
      final sub = port.listen((dynamic value) {
        if (value is Map) messages.add(value);
      });
      Isolate? worker;
      try {
        worker = await Isolate.spawn(renderWorker, {
          'port': port.sendPort,
          'audio': audio.id,
          'token': token,
          'cancellable': true,
          'adaptiveTrial': true,
          'adaptiveClock': clock,
          'adaptiveWaitMs': 3000,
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
        final deadline = DateTime.now().add(const Duration(seconds: 10));
        while (stage() != 42 && DateTime.now().isBefore(deadline)) {
          await Future<void>.delayed(const Duration(milliseconds: 10));
        }
        expect(stage(), 42, reason: '$messages');
        while (!messages.any((m) => m.containsKey('boundaryPcmProvisional')) &&
            DateTime.now().isBefore(deadline)) {
          await Future<void>.delayed(const Duration(milliseconds: 10));
        }
        expect(
          messages.any((m) => m.containsKey('boundaryPcmProvisional')),
          isTrue,
        );
        expect(messages.any((m) => m.containsKey('adaptiveId')), isFalse);
        expect(messages.any((m) => m['audioReady'] == true), isFalse);
        emptyFirst(0);
        await exited.timeout(const Duration(seconds: 10));
        worker = null;
        await Future<void>.delayed(Duration.zero);
        expect(
          messages.any((m) => m['error'] != null),
          isTrue,
          reason: '$messages',
        );
        expect(messages.any((m) => m['done'] == true), isFalse);
        expect(messages.any((m) => m.containsKey('adaptiveId')), isFalse);
        expect(await dir.list().toList(), isEmpty);
      } finally {
        emptyFirst(0);
        outputSuccess(0);
        if (worker != null) {
          cancel.signal(token);
          audio.stop();
          await exited.timeout(const Duration(seconds: 10));
        }
        api.clockFree(clock);
        cancel.free(token);
        await sub.cancel();
        port.close();
        exit.close();
        await dir.delete(recursive: true);
      }
    },
    skip: !enabled,
    timeout: const Timeout(Duration(seconds: 60)),
  );

  test(
    'empty PCM followed by a rate change fails without activating output',
    () async {
      final lib = openGgtts();
      lib.lookupFunction<_ModeC, _ModeD>('fake_mode')(1);
      final outputSuccess = lib.lookupFunction<_ModeC, _ModeD>(
        'fake_output_success',
      );
      outputSuccess(1);
      final emptyFirst = lib.lookupFunction<_ModeC, _ModeD>('fake_empty_first');
      final stage = lib.lookupFunction<_CountC, _CountD>('fake_stage');
      emptyFirst(4);
      final audio = PlaybackSession.reserve()!;
      final cancel = CancellationApi(lib);
      final token = cancel.create();
      final api = AdaptiveTrialApi(lib);
      final clock = api.clockNew();
      final dir = await Directory.systemTemp.createTemp('ggtts-empty-first-');
      final port = ReceivePort();
      final exit = ReceivePort();
      final messages = <Map>[];
      final exited = exit.first;
      final sub = port.listen((dynamic value) {
        if (value is Map) messages.add(value);
      });
      Isolate? worker;
      try {
        worker = await Isolate.spawn(renderWorker, {
          'port': port.sendPort,
          'audio': audio.id,
          'token': token,
          'cancellable': true,
          'adaptiveTrial': true,
          'adaptiveClock': clock,
          'adaptiveWaitMs': 3000,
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
        final deadline = DateTime.now().add(const Duration(seconds: 10));
        while (stage() != 42 && DateTime.now().isBefore(deadline)) {
          await Future<void>.delayed(const Duration(milliseconds: 10));
        }
        expect(stage(), 42, reason: '$messages');
        while (!messages.any((m) => m.containsKey('boundaryPcmProvisional')) &&
            DateTime.now().isBefore(deadline)) {
          await Future<void>.delayed(const Duration(milliseconds: 10));
        }
        expect(
          messages.any((m) => m.containsKey('boundaryPcmProvisional')),
          isTrue,
        );
        expect(messages.any((m) => m.containsKey('adaptiveId')), isFalse);
        expect(messages.any((m) => m['audioReady'] == true), isFalse);
        emptyFirst(0);
        await exited.timeout(const Duration(seconds: 10));
        worker = null;
        await Future<void>.delayed(Duration.zero);
        expect(
          messages.any((m) => m['error'] != null),
          isTrue,
          reason: '$messages',
        );
        expect(messages.any((m) => m['done'] == true), isFalse);
        expect(messages.any((m) => m.containsKey('adaptiveId')), isFalse);
        expect(await dir.list().toList(), isEmpty);
      } finally {
        emptyFirst(0);
        outputSuccess(0);
        if (worker != null) {
          cancel.signal(token);
          audio.stop();
          await exited.timeout(const Duration(seconds: 10));
        }
        api.clockFree(clock);
        cancel.free(token);
        await sub.cancel();
        port.close();
        exit.close();
        await dir.delete(recursive: true);
      }
    },
    skip: !enabled,
    timeout: const Timeout(Duration(seconds: 60)),
  );

  test(
    'real reader sends sentence PCM through adaptive producer, consumer and monitor',
    () async {
      final lib = openGgtts();
      lib.lookupFunction<_ModeC, _ModeD>('fake_mode')(1);
      final audio = PlaybackSession.reserve()!;
      final cancel = CancellationApi(lib);
      final token = cancel.create();
      final clock = AdaptiveTrialApi(lib).clockNew();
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
          'adaptiveClock': clock,
          'adaptiveWaitMs': 3000,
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
        AdaptiveTrialApi(lib).clockFree(clock);
        cancel.free(token);
        await subscription.cancel();
        port.close();
        await dir.delete(recursive: true);
      }
    },
    skip: !enabled,
    timeout: const Timeout(Duration(seconds: 60)),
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
      final clock = AdaptiveTrialApi(lib).clockNew();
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
          'adaptiveClock': clock,
          'adaptiveWaitMs': 3000,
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
        AdaptiveTrialApi(lib).clockStop(clock);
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
        AdaptiveTrialApi(lib).clockFree(clock);
        cancel.free(token);
        await stream.cancel();
        port.close();
        exit.close();
        await dir.delete(recursive: true);
      }
    },
    skip: !enabled,
    timeout: const Timeout(Duration(seconds: 60)),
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
    timeout: const Timeout(Duration(seconds: 60)),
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
        int buffered() {
          final snapshot = output.api.metrics(output.id);
          return snapshot.pending + snapshot.inFlight;
        }

        final clock = Stopwatch()..start();
        while (buffered() < 480000 &&
            clock.elapsed < const Duration(seconds: 5)) {
          await Future<void>.delayed(const Duration(milliseconds: 10));
        }
        expect(buffered(), 480000);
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
    timeout: const Timeout(Duration(seconds: 60)),
  );

  test(
    'Stop wakes an output consumer blocked while paused before queue free',
    () async {
      final api = AdaptiveTrialApi(openGgtts());
      final clock = api.clockNew();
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
        clock: clock,
        readId: 1,
        forward: report.sendPort,
      );
      var closed = false;
      try {
        api.clockBind(clock, output.id);
        expect(audio.init(sampleRate: 24000), 0);
        expect(audio.pause(), 0);
        output.api.push(output.id, Float32List.fromList([1, 2, 3, 4]), 24000);
        output.api.boundary(output.id, 4);
        await Future<void>.delayed(const Duration(milliseconds: 150));
        api.clockStop(clock);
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
        api.clockFree(clock);
        audio.release();
        await subscription.cancel();
        report.close();
      }
    },
    skip: !enabled,
    timeout: const Timeout(Duration(seconds: 20)),
  );
}
