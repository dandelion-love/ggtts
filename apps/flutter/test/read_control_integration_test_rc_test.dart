import 'dart:async';
import 'dart:convert';
import 'dart:developer' as developer;
import 'dart:io';
import 'dart:isolate';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/saved_reads.dart';
import 'package:ggtts_app/settings_store.dart';

class TrackingChoiceStore extends SettingsStore {
  TrackingChoiceStore(super.file);
  int loadsStarted = 0;
  int loadsCompleted = 0;
  int started = 0;
  int completed = 0;
  Object? failure;
  final finished = Completer<void>();
  @override
  Future<Map<String, Object?>> load() async {
    loadsStarted++;
    final result = await super.load();
    loadsCompleted++;
    return result;
  }

  @override
  Future<void> save(Map<String, Object?> document) async {
    started++;
    try {
      await super.save(document);
      completed++;
    } catch (error) {
      failure = error;
      rethrow;
    } finally {
      if (!finished.isCompleted) finished.complete();
    }
  }
}

class RejectingChoiceStore extends SettingsStore {
  RejectingChoiceStore(super.file);
  @override
  Future<void> save(Map<String, Object?> document) async =>
      throw StateError('planted save failure');
}

void main() {
  testWidgets('adaptive telemetry respects read identity and terminal state', (
    tester,
  ) async {
    final harness = await Harness.start(tester, adaptiveTrial: true);
    try {
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('telemetry-green');
      for (
        var i = 0;
        i < 100 &&
            find
                .textContaining(
                  'Generation: RTF 2.38 (slowest of last 3 windows)',
                )
                .evaluate()
                .isEmpty;
        i++
      ) {
        await harness.tick();
      }
      expect(find.textContaining('100% of target'), findsOneWidget);
      harness.worker!.send('telemetry-old');
      await harness.tick();
      expect(find.textContaining('100% of target'), findsOneWidget);
      harness.worker!.send('adaptive-safe-stopped');
      await harness.waitText('Read stopped.');
      expect(
        find.textContaining('buffer (last observed): 100% of target'),
        findsOneWidget,
      );
      expect(
        find.textContaining('Generation: RTF 2.38 (slowest of last 3 windows)'),
        findsOneWidget,
      );
    } finally {
      await harness.close();
    }
  });

  testWidgets(
    'adaptive telemetry expires after handoff and ignores delayed samples',
    (tester) async {
      final harness = await Harness.start(tester, adaptiveTrial: true);
      try {
        await harness.speak();
        await harness.waitFor('worker');
        harness.worker!.send('telemetry-green');
        for (
          var i = 0;
          i < 100 &&
              find
                  .textContaining(
                    'Generation: RTF 2.38 (slowest of last 3 windows)',
                  )
                  .evaluate()
                  .isEmpty;
          i++
        ) {
          await harness.tick();
        }
        expect(find.textContaining('100% of target'), findsOneWidget);
        harness.worker!.send('telemetry-delayed');
        await harness.waitFor('delayed-telemetry-sent');
        await harness.tick();
        expect(find.textContaining('100% of target'), findsOneWidget);
        harness.worker!.send('audio');
        harness.worker!.send('direct-handoff');
        await harness.tick();
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 1200)),
        );
        await tester.pump(const Duration(milliseconds: 300));
        expect(find.textContaining('buffer: unavailable'), findsOneWidget);
        expect(find.textContaining('Generation: unavailable'), findsOneWidget);
        harness.worker!.send('adaptive-safe-stopped');
        await harness.waitText('Read stopped.');
      } finally {
        await harness.close();
      }
    },
  );

  testWidgets('adaptive telemetry stays last observed after a read error', (
    tester,
  ) async {
    final harness = await Harness.start(tester, adaptiveTrial: true);
    try {
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('telemetry-green');
      for (
        var i = 0;
        i < 100 &&
            find
                .textContaining(
                  'Generation: RTF 2.38 (slowest of last 3 windows)',
                )
                .evaluate()
                .isEmpty;
        i++
      ) {
        await harness.tick();
      }
      expect(
        find.textContaining('Generation: RTF 2.38 (slowest of last 3 windows)'),
        findsOneWidget,
      );
      harness.worker!.send('adaptive-safe-failure');
      for (
        var i = 0;
        i < 100 && find.byKey(const Key('error')).evaluate().isEmpty;
        i++
      ) {
        await harness.tick();
      }
      expect(find.byKey(const Key('error')), findsOneWidget);
      expect(
        find.textContaining('buffer (last observed): 100% of target'),
        findsOneWidget,
      );
    } finally {
      await harness.close();
    }
  });

  testWidgets(
    'adaptive direct handoff is fenced and precedes delayed renderer relay',
    (tester) async {
      final harness = await Harness.start(tester, adaptiveTrial: true);
      try {
        await harness.speak();
        await harness.waitFor('worker');
        await harness.tap('Details');
        expect(find.text('Buffer starting'), findsOneWidget);
        harness.worker!.send('direct-future');
        harness.worker!.send('direct-old');
        await tester.pump(const Duration(milliseconds: 100));
        expect(
          find.textContaining('First audio handed to output'),
          findsNothing,
        );
        expect(find.text('Buffer starting'), findsOneWidget);
        harness.worker!.send('direct-handoff');
        for (
          var i = 0;
          i < 30 &&
              find
                  .textContaining('First audio handed to output')
                  .evaluate()
                  .isEmpty;
          i++
        ) {
          await tester.pump(const Duration(milliseconds: 50));
          await harness.tick();
        }
        final found = find.textContaining('First audio handed to output');
        expect(found, findsOneWidget);
        expect(find.text('Buffer starting'), findsNothing);
        expect(find.text('Output queue unavailable'), findsOneWidget);
        final value = tester.widget<Text>(found).data;
        harness.worker!.send('delayed-relay');
        await tester.pump(const Duration(milliseconds: 50));
        expect(tester.widget<Text>(found).data, value);
        harness.worker!.send('adaptive-safe-failure');
        await harness.waitSpeakReady();
      } finally {
        await harness.close();
      }
    },
  );
  testWidgets('expected monitor shutdown before ID does not signal Stop', (
    tester,
  ) async {
    final harness = await Harness.start(tester, adaptiveTrial: true);
    try {
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('adaptive-monitor-stopping');
      await harness.waitFor('monitor-stopping-ack');
      harness.worker!.send('adaptive-monitor-exit');
      harness.worker!.send('adaptive-safe-failure');
      await harness.waitText('Read failed.');
      await harness.waitFor('close');
      expect(harness.events.where((e) => e == 'stop'), isEmpty);
      expect(ResidentWorkerClient.requiresRestart, isFalse);
    } finally {
      await harness.close();
      ResidentWorkerClient.resetFenceForTesting();
    }
  });
  testWidgets(
    'unexpected adaptive monitor exit signals Stop and remains a read error',
    (tester) async {
      final harness = await Harness.start(tester, adaptiveTrial: true);
      try {
        await harness.speak();
        await harness.waitFor('worker');
        harness.worker!.send('adaptive-monitor-exit');
        await harness.waitFor('stop');
        harness.worker!.send('adaptive-safe-failure');
        await harness.waitText('Read failed.');
        await harness.tap('Technical details');
        expect(
          find.textContaining('safe pre-allocation refusal'),
          findsOneWidget,
        );
      } finally {
        await harness.close();
      }
    },
  );
  testWidgets(
    'safe pre-allocation failure closes control without restart fence',
    (tester) async {
      ResidentWorkerClient.resetFenceForTesting();
      final harness = await Harness.start(tester, adaptiveTrial: true);
      try {
        await harness.speak();
        await harness.waitFor('worker');
        harness.worker!.send('adaptive-safe-failure');
        await harness.waitText('Read failed.');
        await harness.waitFor('close');
        expect(ResidentWorkerClient.requiresRestart, isFalse);
      } finally {
        await harness.close();
        ResidentWorkerClient.resetFenceForTesting();
      }
    },
  );
  for (final withId in [false, true]) {
    testWidgets(
      'adaptive worker death ${withId ? 'after' : 'before'} ID fences ownership',
      (tester) async {
        ResidentWorkerClient.resetFenceForTesting();
        final harness = await Harness.start(tester, adaptiveTrial: true);
        try {
          await harness.speak();
          await harness.waitFor('worker');
          if (withId) harness.worker!.send('adaptive-id');
          harness.worker!.send('adaptive-death');
          await harness.waitText('Read failed.');
          expect(ResidentWorkerClient.requiresRestart, isTrue);
          expect(harness.events.where((e) => e == 'close'), isEmpty);
        } finally {
          final reply = ReceivePort();
          harness.control?.send({'op': 'close', 'reply': reply.sendPort});
          await tester.runAsync(
            () => reply.first.timeout(const Duration(seconds: 3)),
          );
          reply.close();
          await harness.close();
          ResidentWorkerClient.resetFenceForTesting();
        }
      },
    );
  }
  testWidgets(
    'unsafe adaptive teardown fences the UI and does not close audio control',
    (tester) async {
      ResidentWorkerClient.resetFenceForTesting();
      final harness = await Harness.start(tester);
      try {
        await harness.speak();
        await harness.waitFor('worker');
        harness.worker!.send('adaptive-unsafe');
        await harness.waitText('Read failed.');
        expect(ResidentWorkerClient.requiresRestart, isTrue);
        expect(harness.events.where((e) => e == 'close'), isEmpty);
      } finally {
        final reply = ReceivePort();
        harness.control?.send({'op': 'close', 'reply': reply.sendPort});
        await tester.runAsync(
          () => reply.first.timeout(const Duration(seconds: 3)),
        );
        reply.close();
        await harness.close();
        ResidentWorkerClient.resetFenceForTesting();
      }
    },
  );
  testWidgets(
    'adaptive output failure signals independent Stop and remains an error',
    (tester) async {
      final harness = await Harness.start(tester);
      try {
        await harness.speak();
        await harness.waitFor('worker');
        harness.worker!.send('adaptive-failure');
        await harness.waitFor('stop');
        harness.worker!.send('stopped');
        await harness.waitSpeakReady();
        await harness.tap('Technical details');
        expect(
          find.textContaining('planted adaptive output failure'),
          findsOneWidget,
        );
        expect(find.text('Read stopped.'), findsNothing);
      } finally {
        await harness.close();
      }
    },
  );
  testWidgets(
    'detach acknowledgement fences late Stop from the old adaptive id',
    (tester) async {
      final harness = await Harness.start(tester);
      try {
        await harness.speak();
        await harness.waitFor('worker');
        harness.worker!.send('adaptive-id');
        harness.worker!.send('adaptive-detach');
        await harness.waitFor('adaptive-detached');
        await harness.tap('Stop');
        await harness.waitFor('stop');
        harness.worker!.send('stopped');
        await harness.waitSpeakReady();
        expect(find.text('Read stopped.'), findsOneWidget);
        expect(find.textContaining('Adaptive Stop failed'), findsNothing);
      } finally {
        await harness.close();
      }
    },
  );
  testWidgets('adaptive buffering stays off without saved opt-in', (
    tester,
  ) async {
    final harness = await Harness.start(tester);
    try {
      await harness.speak();
      await harness.waitFor('worker');
      final request = harness.events.whereType<Map>().firstWhere(
        (e) => e['kind'] == 'render_request',
      );
      expect(request['adaptiveTrial'], isFalse);
      expect(request['adaptiveWaitMs'], isNull);
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
    } finally {
      await harness.close();
    }
  });
  testWidgets(
    'saved adaptive wait reaches reader and remains outside model documents',
    (tester) async {
      final harness = await Harness.start(tester, adaptiveWait: 3000);
      try {
        await harness.speak();
        await harness.waitFor('worker');
        final request = harness.events.whereType<Map>().firstWhere(
          (e) => e['kind'] == 'render_request',
        );
        expect(request['adaptiveWaitMs'], 3000);
        expect(
          ((request['render'] as Map)['output'] as Map).containsKey(
            'adaptive_buffer_ms',
          ),
          isFalse,
        );
        expect(
          ((request['load'] as Map)['output'] as Map?)?.containsKey(
                'adaptive_buffer_ms',
              ) ??
              false,
          isFalse,
        );
        expect(
          ((request['options'] as Map)['output_policy']
              as Map)['adaptive_buffer_ms'],
          3000,
        );
        harness.worker!.send('adaptive-safe-failure');
        await harness.waitText('Read failed.');
      } finally {
        await harness.close();
      }
    },
  );

  for (final reverse in [false, true]) {
    testWidgets(
      'multiple adaptive failures remain visible after cancellation $reverse',
      (tester) async {
        final harness = await Harness.start(tester, adaptiveTrial: true);
        try {
          await harness.speak();
          await harness.waitFor('worker');
          harness.worker!.send(
            reverse ? 'adaptive-failure-second' : 'adaptive-failure',
          );
          harness.worker!.send(
            reverse ? 'adaptive-failure' : 'adaptive-failure-second',
          );
          await harness.waitFor('stop');
          harness.worker!.send('adaptive-safe-stopped');
          await harness.waitText('Read failed.');
          await harness.tap('Technical details');
          expect(
            find.textContaining('planted adaptive output failure'),
            findsOneWidget,
          );
          expect(
            find.textContaining('planted adaptive monitor failure'),
            findsOneWidget,
          );
        } finally {
          await harness.close();
        }
      },
    );
  }

  testWidgets('all-frame selection is persisted and sent as raw output', (
    tester,
  ) async {
    final harness = await Harness.start(tester, allFrameCapable: true);
    try {
      await tester.ensureVisible(find.byKey(const Key('advanced_controls')));
      await tester.tap(find.byKey(const Key('advanced_controls')));
      await tester.pumpAndSettle();
      final choice = find.byKey(const Key('stream_unit'));
      await tester.ensureVisible(choice);
      await tester.tap(choice);
      await tester.pumpAndSettle();
      await tester.tap(find.text('All chunks by frame').last);
      await tester.pumpAndSettle();
      await harness.waitStreamUnit('frame_all');
      await harness.waitSpeakReady();
      await harness.speak();
      await harness.waitFor('worker');
      final request = harness.events.whereType<Map>().firstWhere(
        (e) => e['kind'] == 'render_request',
      );
      expect((request['render'] as Map)['render']['stream_unit'], 'frame_all');
      expect((request['render'] as Map)['output']['stream'], 'raw');
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
    } finally {
      await harness.close();
    }
  });

  testWidgets(
    'unsupported saved all-frame mode refuses instead of falling back',
    (tester) async {
      final harness = await Harness.start(
        tester,
        savedAllFrame: true,
        allFrameCapable: true,
        allFrameSchema: false,
      );
      try {
        await harness.speak();
        expect(
          tester.widget<Text>(find.byKey(const Key('error'))).data,
          contains('Choose another mode'),
        );
        expect(harness.worker, isNull);
      } finally {
        await harness.close();
      }
    },
  );

  testWidgets('all-frame refuses levelled output before starting', (
    tester,
  ) async {
    final harness = await Harness.start(
      tester,
      savedAllFrame: true,
      allFrameCapable: true,
      levelledAllFrame: true,
    );
    try {
      await harness.speak();
      expect(
        tester.widget<Text>(find.byKey(const Key('error'))).data,
        contains('requires raw output'),
      );
      expect(harness.worker, isNull);
    } finally {
      await harness.close();
    }
  });
}

class Harness {
  Harness(this.tester, this.root, this.inbox, this.subscription, this.events);
  final WidgetTester tester;
  final Directory root;
  final ReceivePort inbox;
  final StreamSubscription<dynamic> subscription;
  final List<Object?> events;
  late TrackingChoiceStore choiceStore;
  Completer<Directory>? initialDirectory;
  Completer<List<PendingReadInfo>>? managerScan;
  final managerScanStarted = Completer<void>();
  SendPort? worker;
  SendPort? control;
  SendPort? pauseReply;
  SendPort? stopReply;

  static Future<Harness> start(
    WidgetTester tester, {
    bool holdClose = false,
    bool failClose = false,
    bool holdPause = false,
    bool holdStop = false,
    bool cancellable = true,
    bool realPending = false,
    bool failRecovery = false,
    bool delayInitial = false,
    bool delayManagerScan = false,
    bool frameCapable = false,
    bool allFrameCapable = false,
    bool savedAllFrame = false,
    bool allFrameSchema = true,
    bool levelledAllFrame = false,
    bool failChoiceSave = false,
    bool unsupportedSavedFrame = false,
    bool legacySchema = false,
    bool? adaptiveTrial,
    int? adaptiveWait,
  }) async {
    var readDirectoryCalls = 0;
    var pendingScanCalls = 0;
    final root = Directory.systemTemp.createTempSync('ggtts-read-test-');
    final saved = savedAllFrame
        ? <String, Object?>{
            'render': {'stream_unit': 'frame_all'},
            'output': {'stream': levelledAllFrame ? 'levelled' : 'raw'},
          }
        : allFrameCapable
        ? <String, Object?>{
            'output': {'stream': 'raw'},
          }
        : adaptiveWait != null
        ? <String, Object?>{
            'output': {'adaptive_buffer_ms': adaptiveWait},
          }
        : frameCapable
        ? <String, Object?>{
            'render': {'seed': 42},
            'output': {'stream': 'levelled', 'stream_level_seconds': 2},
          }
        : unsupportedSavedFrame
        ? <String, Object?>{
            'render': {'stream_unit': 'frame'},
          }
        : <String, Object?>{};
    final settingsFile = File('${root.path}/options.json')
      ..writeAsStringSync(jsonEncode(saved));
    final inbox = ReceivePort();
    final events = <Object?>[];
    late Harness harness;
    final sub = inbox.listen((dynamic event) {
      if (event is Map && event['kind'] == 'worker') {
        harness.worker = event['port'] as SendPort;
        events.add('worker');
      } else if (event is Map && event['kind'] == 'control') {
        harness.control = event['port'] as SendPort;
        events.add('control');
      } else if (event is Map && event['kind'] == 'pauseReply') {
        harness.pauseReply = event['port'] as SendPort;
        events.add('pauseReply');
      } else if (event is Map && event['kind'] == 'stopReply') {
        harness.stopReply = event['port'] as SendPort;
        events.add('stopReply');
      } else {
        events.add(event);
      }
    });
    harness = Harness(tester, root, inbox, sub, events);
    harness.choiceStore = TrackingChoiceStore(settingsFile);
    if (delayInitial) harness.initialDirectory = Completer<Directory>();
    final eventPort = inbox.sendPort;
    final fakeControl = makeFakeControl(
      eventPort,
      holdClose,
      failClose,
      holdPause,
      holdStop,
    );
    final fakeRender = realPending
        ? makePendingRender(eventPort)
        : makeFakeRender(eventPort);
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          openSettingsStore: () async => failChoiceSave
              ? RejectingChoiceStore(settingsFile)
              : harness.choiceStore,
          adaptiveTrialOverride: adaptiveTrial,
          allowMissingAdaptiveClockForTesting:
              adaptiveTrial == true || adaptiveWait != null,
          prepare: (_) async => {
            'schema':
                !legacySchema &&
                    (frameCapable ||
                        unsupportedSavedFrame ||
                        allFrameCapable ||
                        savedAllFrame)
                ? <String, Object?>{
                    'properties': {
                      'render': {
                        'properties': {
                          'stream_unit': {
                            'enum': [
                              'chunk',
                              'frame',
                              if (allFrameSchema) 'frame_all',
                            ],
                          },
                        },
                      },
                    },
                  }
                : <String, Object?>{},
            'capabilities': <String, Object?>{
              'cancellable': cancellable,
              'stream_units': allFrameCapable
                  ? ['chunk', 'frame', 'frame_all']
                  : frameCapable
                  ? ['chunk', 'frame']
                  : ['chunk'],
            },
          },
          loadSettings: () async => Map<String, Object?>.from(saved),
          readDirectory: () async {
            readDirectoryCalls++;
            if (delayInitial && readDirectoryCalls == 1)
              return await harness.initialDirectory!.future;
            if (failRecovery && readDirectoryCalls > 2)
              throw StateError('recovery unavailable');
            return root;
          },
          pendingScan: delayManagerScan
              ? (library) {
                  pendingScanCalls++;
                  if (pendingScanCalls == 3) {
                    harness.managerScan = Completer<List<PendingReadInfo>>();
                    harness.managerScanStarted.complete();
                    return harness.managerScan!.future;
                  }
                  return library.completedPending();
                }
              : null,
          controlEntry: fakeControl,
          renderEntry: fakeRender,
        ),
      ),
    );
    await harness.waitText('Model ready.');
    return harness;
  }

  Future<void> tick() async {
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 10)),
    );
    await tester.pump();
  }

  Future<void> waitFor(String event, {int count = 1}) async {
    for (
      var i = 0;
      i < 100 && events.where((e) => e == event).length < count;
      i++
    ) {
      await tick();
    }
    expect(
      events.where((e) => e == event).length,
      greaterThanOrEqualTo(count),
      reason:
          '$events / ${find.byKey(const Key('error')).evaluate().map((e) => (e.widget as Text).data).toList()}',
    );
  }

  Future<void> waitText(String text) async {
    for (var i = 0; i < 100 && find.text(text).evaluate().isEmpty; i++) {
      await tick();
    }
    expect(find.text(text), findsOneWidget);
  }

  Future<void> tap(String text) async {
    await tester.ensureVisible(find.text(text));
    await tester.tap(find.text(text));
    await tester.pump();
  }

  Future<void> waitButton(String text) async {
    for (var i = 0; i < 150; i++) {
      final finder = find.widgetWithText(TextButton, text);
      if (finder.evaluate().isNotEmpty &&
          tester.widget<TextButton>(finder).onPressed != null) {
        return;
      }
      await tick();
    }
    fail('$text did not become available');
  }

  Future<void> waitStreamUnit(String expected) async {
    for (var i = 0; i < 1000 && !choiceStore.finished.isCompleted; i++) {
      await tick();
    }
    expect(
      choiceStore.finished.isCompleted,
      isTrue,
      reason:
          'load=${choiceStore.loadsStarted}/${choiceStore.loadsCompleted} save=${choiceStore.started}/${choiceStore.completed} failure=${choiceStore.failure}',
    );
    await choiceStore.finished.future;
    await tester.pump();
    expect(choiceStore.started, 1);
    expect(choiceStore.completed, 1, reason: '${choiceStore.failure}');
    expect(choiceStore.failure, isNull);
    final document = await tester.runAsync(
      () => SettingsStore(File('${root.path}/options.json')).load(),
    );
    expect((document?['render'] as Map?)?['stream_unit'], expected);
  }

  Future<void> waitSpeakReady() async {
    for (var i = 0; i < 100; i++) {
      final finder = find.widgetWithText(FilledButton, 'Speak');
      if (finder.evaluate().isNotEmpty &&
          tester.widget<FilledButton>(finder).onPressed != null)
        return;
      await tick();
    }
    fail('Speak did not become available');
  }

  Future<void> speak() async {
    await tap('Speak');
  }

  Future<void> close() async {
    await tester.pumpWidget(const SizedBox());
    for (var i = 0; i < 10; i++) {
      await tick();
    }
    inbox.close();
    await tester.runAsync(() async {
      for (var i = 0; i < 50; i++) {
        try {
          await root.delete(recursive: true);
          return;
        } on FileSystemException {
          await Future<void>.delayed(const Duration(milliseconds: 20));
        }
      }
      await root.delete(recursive: true);
    });
  }
}

void Function(SendPort) makeFakeControl(
  SendPort eventPort,
  bool holdClose,
  bool failClose,
  bool holdPause,
  bool holdStop,
) {
  return (SendPort parent) {
    final commands = ReceivePort();
    SendPort? closeReply;
    eventPort.send({'kind': 'control', 'port': commands.sendPort});
    parent.send({'port': commands.sendPort, 'audio': 1, 'token': 1});
    commands.listen((dynamic raw) {
      final command = raw as Map;
      if (command['releaseClose'] == true) {
        closeReply?.send(null);
        commands.close();
        return;
      }
      final op = command['op'] as String;
      eventPort.send(op);
      final reply = command['reply'] as SendPort;
      if (op == 'stop' && holdStop) {
        eventPort.send({'kind': 'stopReply', 'port': reply});
      } else if (op == 'pause' && holdPause) {
        eventPort.send({'kind': 'pauseReply', 'port': reply});
      } else if (op == 'close' && holdClose) {
        closeReply = reply;
      } else {
        reply.send(op == 'close' && failClose ? 'planted close failure' : null);
        if (op == 'close') commands.close();
      }
    });
  };
}

void Function(Map<String, Object?>) makeFakeRender(SendPort eventPort) {
  return (Map<String, Object?> request) {
    final commands = ReceivePort();
    final parent = request['port'] as SendPort;
    eventPort.send({
      'kind': 'render_request',
      'render': request['render'],
      'load': request['load'],
      'options': request['options'],
      'adaptiveWaitMs': request['adaptiveWaitMs'],
      'adaptiveTrial': request['adaptiveTrial'],
      'cancellable': request['cancellable'],
    });
    eventPort.send({'kind': 'worker', 'port': commands.sendPort});
    commands.listen((dynamic command) {
      switch (command) {
        case 'adaptive-monitor-stopping':
          final ack = ReceivePort();
          parent.send({
            'adaptiveMonitorStopping': 42,
            'adaptiveReadId': request['adaptiveReadId'],
            'ack': ack.sendPort,
          });
          ack.first.then((_) {
            eventPort.send('monitor-stopping-ack');
            ack.close();
          });
        case 'adaptive-monitor-exit':
          parent.send({
            'adaptiveMonitorExited': true,
            'adaptiveReadId': request['adaptiveReadId'],
          });
        case 'adaptive-safe-failure':
          parent.send({'adaptiveSafe': true});
          parent.send({'error': 'safe pre-allocation refusal'});
          commands.close();
        case 'adaptive-death':
          parent.send(null);
          commands.close();
        case 'adaptive-unsafe':
          parent.send({'adaptiveUnsafe': true});
          parent.send({'error': 'unsafe adaptive cleanup'});
          commands.close();
        case 'adaptive-failure':
          parent.send({
            'adaptiveFailure': 'planted adaptive output failure',
            'adaptiveReadId': request['adaptiveReadId'],
          });
        case 'adaptive-combined-terminal':
          parent.send({'adaptiveSafe': true});
          parent.send({
            'error': 'planted adaptive output failure; additionally: planted adaptive monitor failure',
          });
          Future<void>.delayed(const Duration(milliseconds: 25), () {
            parent.send({
              'adaptiveFailure': 'planted adaptive monitor failure',
              'adaptiveReadId': request['adaptiveReadId'],
            });
            commands.close();
          });
        case 'adaptive-failure-second':
          parent.send({
            'adaptiveFailure': 'planted adaptive monitor failure',
            'adaptiveReadId': request['adaptiveReadId'],
          });
        case 'telemetry-green':
          parent.send({
            'adaptiveReadId': request['adaptiveReadId'],
            'adaptiveMetrics': {
              'observedAtUs': developer.Timeline.now,
              'rate': 420000,
              'stale': false,
              'pending': 100,
              'target': 100,
            },
          });
        case 'telemetry-delayed':
          parent.send({
            'adaptiveReadId': request['adaptiveReadId'],
            'adaptiveMetrics': {
              'observedAtUs': developer.Timeline.now - 2000000,
              'rate': 990000,
              'stale': false,
              'pending': 0,
              'target': 100,
            },
          });
          eventPort.send('delayed-telemetry-sent');
        case 'telemetry-old':
          parent.send({
            'adaptiveReadId': -1,
            'adaptiveMetrics': {
              'observedAtUs': developer.Timeline.now,
              'rate': 990000,
              'stale': false,
              'pending': 0,
              'target': 100,
            },
          });
        case 'adaptive-safe-stopped':
          parent.send({'adaptiveSafe': true});
          parent.send({'stopped': true});
          commands.close();
        case 'adaptive-id':
          parent.send({'adaptiveId': 42});
        case 'adaptive-detach':
          final ack = ReceivePort();
          parent.send({
            'adaptiveDetach': 42,
            'adaptiveReadId': request['adaptiveReadId'],
            'ack': ack.sendPort,
          });
          ack.first.then((_) {
            eventPort.send('adaptive-detached');
            ack.close();
          });
        case 'direct-future':
          parent.send({
            'adaptiveFirstHandoffDirect': true,
            'adaptiveReadId': request['adaptiveReadId'],
            'monoUs': developer.Timeline.now + 60000000,
          });
        case 'direct-old':
          parent.send({
            'adaptiveFirstHandoffDirect': true,
            'adaptiveReadId': -1,
            'monoUs': developer.Timeline.now,
          });
        case 'direct-handoff':
          parent.send({
            'adaptiveFirstHandoffDirect': true,
            'adaptiveReadId': request['adaptiveReadId'],
            'monoUs': developer.Timeline.now,
          });
        case 'delayed-relay':
          parent.send({'audioHandedOff': true});
        case 'audio':
          parent.send({'audioReady': true});
        case 'stopped':
          parent.send({'stopped': true});
          commands.close();
        case 'done':
          parent.send({
            'done': true,
            'token': '0123456789abcdef0123456789abcdef',
          });
          commands.close();
        case 'unsupported':
          parent.send({'error': 'cancellation unsupported'});
          commands.close();
      }
    });
  };
}

void Function(Map<String, Object?>) makePendingRender(SendPort eventPort) {
  return (request) {
    final commands = ReceivePort();
    final parent = request['port'] as SendPort;
    eventPort.send({'kind': 'worker', 'port': commands.sendPort});
    commands.listen((dynamic command) async {
      if (command == 'done') {
        final pending = await SavedReads(
          Directory(request['library'] as String),
        ).begin(text: request['text'] as String, options: {});
        pending.append(Pcm(Float32List.fromList([0.1, -0.1]), 24000));
        parent.send({'done': true, 'token': pending.finish()});
      } else if (command == 'unsupported') {
        parent.send({'error': 'planted failure'});
      } else {
        parent.send({'stopped': true});
      }
      commands.close();
    });
  };
}
