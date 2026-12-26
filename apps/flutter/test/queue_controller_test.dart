import 'dart:async';
import 'dart:io';
import 'dart:isolate';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/queue_controller.dart';
import 'package:ggtts_app/queue_shutdown.dart';
import 'package:ggtts_app/queue_status.dart';

import 'read_control_integration_test.dart' show MemoryReaderSettings;

void _stuckMonitor(SendPort ready) {
  ready.send(true);
  sleep(const Duration(seconds: 2));
}

void main() {
  setUp(ResidentWorkerClient.resetFenceForTesting);
  tearDown(ResidentWorkerClient.resetFenceForTesting);
  testWidgets(
    'first handoff, read and sequence fences, transitions and expiry',
    (tester) async {
      var now = 1000000;
      final queue = QueueController(nowUs: () => now);
      Map<String, Object?> sample(int id, int seq, int at, int frames) => {
        'readId': id,
        'sequence': seq,
        'observedAtUs': at,
        'state': 'running',
        'frames': frames,
        'rate': 24000,
      };
      queue.begin(1);
      now += 1;
      queue.receive(sample(1, 1, now, 0));
      expect(
        queue.display.state,
        QueueDisplayState.starting,
        reason: 'no successful handoff yet',
      );
      queue.audioReady();
      now += 1;
      queue.receive(sample(1, 1, now, 0));
      expect(queue.display.state, QueueDisplayState.empty);
      queue.audioReady(); // Delayed duplicate relay must preserve the sample.
      expect(queue.display.state, QueueDisplayState.empty);
      now += 1;
      queue.receive(sample(99, 99, now, 24000));
      queue.receive(sample(1, 1, now, 24000));
      expect(
        queue.display.state,
        QueueDisplayState.empty,
        reason: 'wrong read and old sequence ignored',
      );
      queue.pausePending();
      now += 1;
      queue.receive(sample(1, 2, now, 0));
      expect(
        queue.display.state,
        QueueDisplayState.unknown,
        reason: 'pause is not yet acknowledged',
      );
      queue.paused(true);
      expect(queue.display.state, QueueDisplayState.paused);
      queue.pausePending();
      now += 1;
      queue.receive(sample(1, 3, now, 0));
      queue.paused(false);
      expect(queue.display.state, QueueDisplayState.unknown);
      now += 1;
      queue.receive(sample(1, 4, now, 24000));
      expect(queue.display.state, QueueDisplayState.buffered);
      now += 1200000;
      await tester.pump(const Duration(milliseconds: 250));
      expect(
        queue.display.state,
        QueueDisplayState.unknown,
        reason: 'expiry updates even when no samples arrive',
      );
      queue.stopPending();
      now += 1;
      queue.receive(sample(1, 5, now, 0));
      expect(queue.display.state, QueueDisplayState.unknown);
      queue.stopped();
      expect(queue.display.state, QueueDisplayState.stopped);
      queue.receive(sample(1, 6, now + 1, 0));
      expect(queue.display.state, QueueDisplayState.stopped);
      queue.begin(2);
      queue.audioReady();
      now += 1;
      queue.receive(sample(2, 1, now, 24000));
      queue.draining();
      queue.audioReady(); // A late relay cannot revive a draining read.
      expect(queue.display.state, QueueDisplayState.draining);
      queue.completed();
      expect(queue.visible, false);
      queue.receive(sample(2, 2, now + 1, 0));
      expect(queue.visible, false);
      queue.begin(3);
      queue.audioReady();
      now += 2;
      queue.receive(sample(2, 3, now, 0));
      expect(queue.display.state, QueueDisplayState.unknown);
      expect(queue.visible, true);
      queue.dispose();
    },
  );

  test(
    'termination deadline fences release even if exit arrives later',
    () async {
      final exited = Completer<void>();
      final deadline = Completer<void>();
      var unsafe = false;
      var released = false;
      final pending = awaitQueueMonitorTermination(
        exited: exited.future,
        deadline: deadline.future,
        onUnsafe: () => unsafe = true,
      );
      deadline.complete();
      final stopped = await pending;
      if (stopped) released = true;
      expect(stopped, false);
      expect(unsafe, true);
      expect(released, false);
      exited.complete();
      await Future<void>.delayed(Duration.zero);
      expect(released, false);
    },
  );

  test('confirmed exit permits release', () async {
    final exited = Completer<void>();
    final deadline = Completer<void>();
    var unsafe = false;
    final pending = awaitQueueMonitorTermination(
      exited: exited.future,
      deadline: deadline.future,
      onUnsafe: () => unsafe = true,
    );
    exited.complete();
    expect(await pending, true);
    expect(unsafe, false);
  });

  test('stuck monitor times out without declaring shutdown complete', () async {
    final ready = ReceivePort();
    final exited = ReceivePort();
    final monitor = await Isolate.spawn(
      _stuckMonitor,
      ready.sendPort,
      onExit: exited.sendPort,
    );
    await ready.first.timeout(const Duration(seconds: 2));
    ready.close();
    final result = await terminateQueueMonitor(
      monitor,
      exited,
      timeout: const Duration(milliseconds: 100),
      onUnsafe: ResidentWorkerClient.fenceUnsafeMonitor,
    );
    expect(result, false);
    var released = false;
    if (result) released = true;
    expect(released, false);
    expect(ResidentWorkerClient.requiresRestart, true);
    // The isolate will finish its bounded sleep and process its pending kill.
    await Future<void>.delayed(const Duration(seconds: 2));
    expect(
      released,
      false,
      reason: 'a late worker exit must not authorize release',
    );
    final later = ResidentWorkerClient();
    final reply = ReceivePort();
    await expectLater(
      later.send({'op': 'prepare'}, reply.sendPort),
      throwsStateError,
    );
    reply.close();
  });
  testWidgets(
    'unsafe monitor blocks prepare on the same and remounted reader',
    (tester) async {
      var prepares = 0;
      Future<Map<String, Object?>> prepare(Map<String, Object?> _) async {
        prepares++;
        return {
          'schema': <String, Object?>{},
          'capabilities': <String, Object?>{},
        };
      }

      await tester.pumpWidget(
        MaterialApp(
          home: ReadPage(
            prepare: prepare,
            loadSettings: () async => {},
            openReaderUi: () async => MemoryReaderSettings({}),
          ),
        ),
      );
      await tester.pumpAndSettle();
      ResidentWorkerClient.fenceUnsafeMonitor();
      final before = prepares;
      final speak = find.text('Speak');
      await tester.ensureVisible(speak);
      await tester.tap(speak);
      await tester.pumpAndSettle();
      expect(prepares, before);
      expect(find.textContaining('Restart the app'), findsOneWidget);
      await tester.pumpWidget(const SizedBox());
      await tester.pumpWidget(
        MaterialApp(
          home: ReadPage(
            key: const Key('remounted'),
            prepare: prepare,
            loadSettings: () async => {},
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(prepares, before);
      expect(find.textContaining('Restart the app'), findsOneWidget);
      await tester.pumpWidget(const SizedBox());
    },
  );
}
