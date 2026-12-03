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
  testWidgets(
    'adaptive direct handoff is fenced and precedes delayed renderer relay',
    (tester) async {
      final harness = await Harness.start(tester, adaptiveTrial: true);
      try {
        await harness.speak();
        await harness.waitFor('worker');
        harness.worker!.send('direct-future');
        harness.worker!.send('direct-old');
        await tester.pump(const Duration(milliseconds: 100));
        expect(
          find.textContaining('First audio handed to output'),
          findsNothing,
        );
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
  testWidgets('terminal adaptive metrics are labeled as last observed', (
    tester,
  ) async {
    final harness = await Harness.start(tester, adaptiveTrial: true);
    try {
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('adaptive-metrics');
      for (
        var i = 0;
        i < 100 &&
            find.textContaining('queued frames 23040').evaluate().isEmpty;
        i++
      ) {
        await harness.tick();
      }
      expect(
        find.textContaining('gate may wait while earlier audio remains'),
        findsOneWidget,
      );
      expect(find.textContaining('queued frames 23040'), findsOneWidget);
      expect(
        find.textContaining('last observed queued frames 23040'),
        findsNothing,
      );
      await harness.tap('Stop');
      expect(
        find.textContaining('last observed queued frames 23040'),
        findsOneWidget,
      );
      harness.worker!.send('adaptive-safe-stopped');
      await harness.waitText('Read stopped.');
      expect(
        find.textContaining('last observed queued frames 23040'),
        findsOneWidget,
      );
      expect(
        find.textContaining('Last observed delivered audio'),
        findsOneWidget,
      );
    } finally {
      await harness.close();
    }
  });
  testWidgets('failed adaptive read labels metrics as last observed', (
    tester,
  ) async {
    final harness = await Harness.start(tester, adaptiveTrial: true);
    try {
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('adaptive-metrics');
      for (
        var i = 0;
        i < 100 &&
            find.textContaining('queued frames 23040').evaluate().isEmpty;
        i++
      ) {
        await harness.tick();
      }
      expect(find.textContaining('queued frames 23040'), findsOneWidget);
      harness.worker!.send('adaptive-safe-failure');
      await harness.waitText('Read failed.');
      expect(
        find.textContaining('last observed queued frames 23040'),
        findsOneWidget,
      );
      expect(
        find.textContaining('Last observed delivered audio'),
        findsOneWidget,
      );
    } finally {
      await harness.close();
    }
  });
  testWidgets('completed adaptive read labels metrics as last observed', (
    tester,
  ) async {
    final harness = await Harness.start(tester, adaptiveTrial: true);
    try {
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('adaptive-metrics');
      for (
        var i = 0;
        i < 100 &&
            find.textContaining('queued frames 23040').evaluate().isEmpty;
        i++
      ) {
        await harness.tick();
      }
      expect(find.textContaining('queued frames 23040'), findsOneWidget);
      harness.worker!.send('adaptive-safe-done');
      await harness.waitText('Audio submitted. Save the read or discard it.');
      expect(
        find.textContaining('last observed queued frames 23040'),
        findsOneWidget,
      );
      expect(
        find.textContaining('Last observed delivered audio'),
        findsOneWidget,
      );
    } finally {
      await harness.close();
    }
  });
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
  testWidgets('read and recovery-list errors are both visible', (tester) async {
    final harness = await Harness.start(
      tester,
      failRecovery: true,
      delayInitial: true,
    );
    try {
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('unsupported');
      await harness.waitSpeakReady();
      harness.initialDirectory!.complete(harness.root);
      for (var i = 0; i < 10; i++) {
        await harness.tick();
      }
      expect(find.textContaining('cancellation unsupported'), findsOneWidget);
      expect(
        find.textContaining('Could not check unsaved reads'),
        findsOneWidget,
      );
    } finally {
      await harness.close();
    }
  });
  testWidgets('stale initial failure cannot replace a later successful scan', (
    tester,
  ) async {
    final harness = await Harness.start(tester, delayInitial: true);
    try {
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('unsupported');
      await harness.waitSpeakReady();
      harness.initialDirectory!.completeError(StateError('old scan failure'));
      for (var i = 0; i < 10; i++) {
        await harness.tick();
      }
      expect(find.textContaining('cancellation unsupported'), findsOneWidget);
      expect(
        find.textContaining('Could not check unsaved reads'),
        findsNothing,
      );
    } finally {
      await harness.close();
    }
  });

  testWidgets('stale manager scan cannot erase newer pending read or count', (
    tester,
  ) async {
    final harness = await Harness.start(
      tester,
      realPending: true,
      delayManagerScan: true,
    );
    try {
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('done');
      await harness.waitSpeakReady();
      await harness.waitText('1 unsaved read on this device — manage');
      await harness.tap('1 unsaved read on this device — manage');
      await harness.waitText('Completed reads to recover');
      await tester.pageBack();
      await tester.pump();
      for (var i = 0; i < 100 && !harness.managerScanStarted.isCompleted; i++) {
        await harness.tick();
      }
      expect(harness.managerScanStarted.isCompleted, isTrue);
      await harness.speak();
      await harness.waitFor('worker', count: 2);
      harness.worker!.send('done');
      await harness.waitSpeakReady();
      await harness.waitText('2 unsaved reads on this device — manage');
      harness.managerScan!.complete([]);
      for (var i = 0; i < 10; i++) {
        await harness.tick();
      }
      expect(
        find.text('2 unsaved reads on this device — manage'),
        findsOneWidget,
      );
      expect(find.text('Save read'), findsOneWidget);
      expect(find.text('Discard read'), findsOneWidget);
    } finally {
      if (harness.managerScan != null && !harness.managerScan!.isCompleted)
        harness.managerScan!.complete([]);
      await harness.close();
    }
  });

  testWidgets('multiple completed reads survive another failure and restart', (
    tester,
  ) async {
    final harness = await Harness.start(tester, realPending: true);
    Future<List<PendingReadInfo>> pendingReads() async => (await tester
        .runAsync(() => SavedReads(harness.root).completedPending()))!;
    Future<List<SavedRead>> savedReads() async =>
        (await tester.runAsync(() => SavedReads(harness.root).list()))!;
    try {
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('done');
      await harness.waitSpeakReady();
      await harness.waitText('1 unsaved read on this device — manage');
      await harness.speak();
      await harness.waitFor('worker', count: 2);
      harness.worker!.send('done');
      await harness.waitSpeakReady();
      await harness.waitText('2 unsaved reads on this device — manage');
      await harness.speak();
      await harness.waitFor('worker', count: 3);
      harness.worker!.send('unsupported');
      await harness.waitText('Read failed.');
      await harness.waitSpeakReady();
      await harness.speak();
      await harness.waitFor('worker', count: 4);
      await harness.tap('Stop');
      await harness.waitFor('stop');
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
      await harness.waitSpeakReady();
      expect(await pendingReads(), hasLength(2));
      expect(await savedReads(), isEmpty);
      await tester.pumpWidget(const SizedBox());
      await tester.pumpWidget(
        MaterialApp(
          home: ReadPage(
            prepare: (_) async => {
              'schema': <String, Object?>{},
              'capabilities': <String, Object?>{},
            },
            loadSettings: () async => {},
            readDirectory: () async => harness.root,
          ),
        ),
      );
      await harness.waitText('2 unsaved reads on this device — manage');
      await harness.tap('2 unsaved reads on this device — manage');
      await harness.waitText('Completed reads to recover');
      await tester.pump(const Duration(seconds: 1));
      final pending = await pendingReads();
      expect(pending, hasLength(2));
      final first = find.byKey(ValueKey('pending-${pending[0].token}'));
      await tester.tap(
        find.descendant(of: first, matching: find.byTooltip('Recover')),
      );
      await harness.tick();
      for (var i = 0; i < 100 && (await savedReads()).isEmpty; i++) {
        await harness.tick();
      }
      expect(await savedReads(), hasLength(1));
      final second = find.byKey(ValueKey('pending-${pending[1].token}'));
      final discard = find
          .descendant(of: second, matching: find.byType(IconButton))
          .last;
      for (
        var i = 0;
        i < 100 && tester.widget<IconButton>(discard).onPressed == null;
        i++
      ) {
        await harness.tick();
      }
      await tester.tap(discard);
      for (var i = 0; i < 100 && (await pendingReads()).isNotEmpty; i++) {
        await harness.tick();
      }
      expect(await pendingReads(), isEmpty);
      expect(await savedReads(), hasLength(1));
    } finally {
      await harness.close();
    }
  });
  testWidgets('completed read remains recoverable when control close fails', (
    tester,
  ) async {
    final harness = await Harness.start(
      tester,
      realPending: true,
      failClose: true,
    );
    try {
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('done');
      await harness.waitText('Read failed.');
      await harness.waitText('1 unsaved read on this device — manage');
      expect(find.textContaining('planted close failure'), findsOneWidget);
      expect(find.text('Software queue: error'), findsOneWidget);
      final pending = await tester.runAsync(
        () => SavedReads(harness.root).completedPending(),
      );
      expect(pending, hasLength(1));
      await tester.pumpWidget(const SizedBox());
      final afterUnmount = await tester.runAsync(
        () => SavedReads(harness.root).completedPending(),
      );
      expect(afterUnmount, hasLength(1));
      expect(afterUnmount!.single.token, pending!.single.token);
    } finally {
      await harness.close();
    }
  });

  testWidgets('combined terminal error survives a late direct failure', (
    tester,
  ) async {
    final harness = await Harness.start(tester, adaptiveTrial: true);
    try {
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('adaptive-combined-terminal');
      await harness.waitText('Read failed.');
      await harness.tick();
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
  });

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

  testWidgets('frame choice reaches the render worker with saved options', (
    tester,
  ) async {
    final harness = await Harness.start(tester, frameCapable: true);
    try {
      final choice = find.byKey(const Key('stream_unit'));
      await tester.ensureVisible(choice);
      await tester.tap(choice);
      await tester.pumpAndSettle();
      await tester.tap(find.text('First chunk by frame').last);
      await tester.pumpAndSettle();
      await harness.waitStreamUnit('frame');
      await harness.waitSpeakReady();
      await harness.speak();
      await harness.waitFor('worker');
      final request = harness.events.whereType<Map>().firstWhere(
        (e) => e['kind'] == 'render_request',
      );
      expect(request['cancellable'], isTrue);
      expect((request['render'] as Map)['render'], {
        'seed': 42,
        'stream_unit': 'frame',
      });
      expect((request['render'] as Map)['output'], {
        'stream': 'levelled',
        'stream_level_seconds': 2,
      });
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
    } finally {
      await harness.close();
    }
  });
  testWidgets('older schema accepts explicit return to default chunk mode', (
    tester,
  ) async {
    final harness = await Harness.start(
      tester,
      unsupportedSavedFrame: true,
      legacySchema: true,
    );
    try {
      final choice = find.byKey(const Key('stream_unit'));
      expect(tester.widget<DropdownButton<String>>(choice).value, 'frame');
      await tester.ensureVisible(choice);
      await tester.tap(choice);
      await tester.pumpAndSettle();
      await tester.tap(find.text('Complete chunks').last);
      await tester.pumpAndSettle();
      await harness.waitStreamUnit('chunk');
      await harness.waitSpeakReady();
      await harness.speak();
      await harness.waitFor('worker');
      final request = harness.events.whereType<Map>().firstWhere(
        (e) => e['kind'] == 'render_request',
      );
      expect(
        (request['render'] as Map)['render'],
        isNot(contains('stream_unit')),
      );
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
    } finally {
      await harness.close();
    }
  });

  testWidgets('unsupported saved frame is visible and may be turned off', (
    tester,
  ) async {
    final harness = await Harness.start(tester, unsupportedSavedFrame: true);
    try {
      expect(
        find.textContaining('streaming mode is unavailable'),
        findsOneWidget,
      );
      final choice = find.byKey(const Key('stream_unit'));
      expect(tester.widget<DropdownButton<String>>(choice).value, 'frame');
      await harness.speak();
      expect(
        tester.widget<Text>(find.byKey(const Key('error'))).data,
        contains('Choose another mode'),
      );
      await tester.ensureVisible(choice);
      await tester.tap(choice);
      await tester.pumpAndSettle();
      await tester.tap(find.text('Complete chunks').last);
      await tester.pumpAndSettle();
      await harness.waitStreamUnit('chunk');
      await harness.waitSpeakReady();
      await harness.speak();
      await harness.waitFor('worker');
      final request = harness.events.whereType<Map>().firstWhere(
        (e) => e['kind'] == 'render_request',
      );
      expect((request['render'] as Map)['render']['stream_unit'], 'chunk');
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
    } finally {
      await harness.close();
    }
  });
  testWidgets('all-frame selection is persisted and sent as raw output', (
    tester,
  ) async {
    final harness = await Harness.start(tester, allFrameCapable: true);
    try {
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
        expect(
          find.textContaining('streaming mode is unavailable'),
          findsOneWidget,
        );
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
  testWidgets('failed streaming save preserves actual render mode', (
    tester,
  ) async {
    final harness = await Harness.start(
      tester,
      frameCapable: true,
      failChoiceSave: true,
    );
    try {
      final choice = find.byKey(const Key('stream_unit'));
      await tester.ensureVisible(choice);
      await tester.tap(choice);
      await tester.pumpAndSettle();
      await tester.tap(find.text('First chunk by frame').last);
      await tester.pumpAndSettle();
      for (
        var i = 0;
        i < 100 &&
            find
                .textContaining('Could not save streaming choice')
                .evaluate()
                .isEmpty;
        i++
      ) {
        await harness.tick();
      }
      expect(tester.widget<DropdownButton<String>>(choice).value, 'chunk');
      expect(
        find.textContaining('Could not save streaming choice'),
        findsOneWidget,
      );
      await harness.speak();
      await harness.waitFor('worker');
      final request = harness.events.whereType<Map>().firstWhere(
        (e) => e['kind'] == 'render_request',
      );
      expect(
        (request['render'] as Map)['render'],
        isNot(contains('stream_unit')),
      );
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
    } finally {
      await harness.close();
    }
  });
  testWidgets('stop before first audio and start a second read', (
    tester,
  ) async {
    final harness = await Harness.start(tester);
    await harness.speak();
    await harness.waitFor('worker');
    await harness.tap('Stop');
    await harness.waitFor('stop');
    harness.worker!.send('stopped');
    await harness.waitText('Read stopped.');
    expect(find.text('Software queue: stopped'), findsOneWidget);
    await harness.waitSpeakReady();
    expect(harness.events.where((e) => e == 'stop'), hasLength(1));
    await harness.speak();
    await harness.waitFor('worker', count: 2);
    harness.worker!.send('done');
    await harness.waitText('Audio submitted. Save the read or discard it.');
    await harness.close();
  });

  testWidgets('pause then stop while rendering is stalled', (tester) async {
    final harness = await Harness.start(tester);
    await harness.speak();
    await harness.waitFor('worker');
    harness.worker!.send('audio');
    await harness.waitButton('Pause');
    await harness.tap('Pause');
    await harness.waitFor('pause');
    await harness.waitText('Resume');
    await harness.tap('Stop');
    await harness.waitFor('stop');
    harness.worker!.send('stopped');
    await harness.waitText('Read stopped.');
    await harness.waitFor('close');
    await harness.waitSpeakReady();
    expect(
      harness.events.indexOf('pause'),
      lessThan(harness.events.indexOf('stop')),
    );
    await harness.close();
  });

  testWidgets('terminal done closes control before delayed close reply', (
    tester,
  ) async {
    final harness = await Harness.start(tester, holdClose: true);
    await harness.speak();
    await harness.waitFor('worker');
    harness.worker!.send('done');
    await harness.waitFor('close');
    await harness.waitText('Finishing read...');
    expect(
      find.text('Audio submitted. Save the read or discard it.'),
      findsNothing,
    );
    expect(find.text('Stop'), findsNothing);
    harness.control!.send({'releaseClose': true});
    await harness.waitText('Audio submitted. Save the read or discard it.');
    expect(harness.events.where((e) => e == 'stop'), isEmpty);
    await harness.waitButton('Discard read');
    await harness.tap('Discard read');
    await harness.waitText('Read discarded.');
    await harness.waitSpeakReady();
    await harness.speak();
    await harness.waitFor('worker', count: 2);
    harness.worker!.send('stopped');
    await harness.waitFor('close', count: 2);
    harness.control!.send({'releaseClose': true});
    await harness.close();
  });

  testWidgets('legacy or unsupported engine hides stop and can render', (
    tester,
  ) async {
    final harness = await Harness.start(tester, cancellable: false);
    await harness.speak();
    await harness.waitFor('worker');
    expect(find.text('Stop'), findsNothing);
    expect(find.text('Stop is unavailable for this engine.'), findsOneWidget);
    harness.worker!.send('done');
    await harness.waitFor('close');
    await harness.waitButton('Discard read');
    expect(
      find.text('Audio submitted. Save the read or discard it.'),
      findsOneWidget,
    );
    await harness.close();
  });

  testWidgets('unsupported cancellable backend is shown and releases control', (
    tester,
  ) async {
    final harness = await Harness.start(tester);
    await harness.speak();
    await harness.waitFor('worker');
    harness.worker!.send('unsupported');
    await harness.waitFor('close');
    await harness.waitText('Read failed.');
    expect(find.textContaining('cancellation unsupported'), findsOneWidget);
    await harness.close();
  });
  for (final scenario in ['finished', 'next read', 'stopped']) {
    for (final reply in [null, 'late pause error']) {
      testWidgets(
        'late pause ${reply == null ? 'success' : 'error'} is ignored after $scenario',
        (tester) async {
          final harness = await Harness.start(tester, holdPause: true);
          await harness.speak();
          await harness.waitFor('worker');
          harness.worker!.send('audio');
          await harness.waitButton('Pause');
          await harness.tap('Pause');
          await harness.waitFor('pauseReply');
          final lateReply = harness.pauseReply!;
          if (scenario == 'stopped') {
            await harness.tap('Stop');
            harness.worker!.send('stopped');
            await harness.waitText('Read stopped.');
          } else {
            harness.worker!.send('done');
            await harness.waitText(
              'Audio submitted. Save the read or discard it.',
            );
            if (scenario == 'next read') {
              await harness.waitButton('Discard read');
              await harness.tap('Discard read');
              await harness.waitText('Read discarded.');
              await harness.waitSpeakReady();
              await harness.speak();
              await harness.waitFor('worker', count: 2);
              harness.worker!.send('audio');
              await harness.waitButton('Pause');
            }
          }
          lateReply.send(reply);
          await harness.tick();
          expect(find.textContaining('late pause error'), findsNothing);
          if (scenario == 'finished') {
            expect(
              find.text('Audio submitted. Save the read or discard it.'),
              findsOneWidget,
            );
          } else if (scenario == 'stopped') {
            expect(find.text('Read stopped.'), findsOneWidget);
          } else {
            expect(find.text('Reading...'), findsOneWidget);
            expect(find.text('Pause'), findsOneWidget);
            harness.worker!.send('stopped');
            await harness.waitText('Read stopped.');
          }
          await harness.close();
        },
      );
    }
  }
  for (final nextRead in [false, true]) {
    testWidgets(
      'late Stop error is ignored after ${nextRead ? 'next read' : 'terminal'}',
      (tester) async {
        final harness = await Harness.start(tester, holdStop: true);
        await harness.speak();
        await harness.waitFor('worker');
        await harness.tap('Stop');
        await harness.waitFor('stopReply');
        final lateReply = harness.stopReply!;
        harness.worker!.send('stopped');
        await harness.waitText('Read stopped.');
        if (nextRead) {
          await harness.waitSpeakReady();
          await harness.speak();
          await harness.waitFor('worker', count: 2);
          harness.worker!.send('audio');
          await harness.waitButton('Pause');
        }
        lateReply.send('late stop error');
        await harness.tick();
        expect(find.textContaining('late stop error'), findsNothing);
        if (nextRead) {
          expect(find.text('Reading...'), findsOneWidget);
          harness.worker!.send('stopped');
          await harness.waitText('Read stopped.');
        } else {
          expect(find.text('Read stopped.'), findsOneWidget);
        }
        await harness.close();
      },
    );
  }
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
      final button = tester.widget<FilledButton>(
        find.widgetWithText(FilledButton, 'Speak'),
      );
      if (button.onPressed != null) return;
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
        case 'adaptive-safe-done':
          parent.send({'adaptiveSafe': true});
          parent.send({
            'done': true,
            'token': '0123456789abcdef0123456789abcdef',
          });
          commands.close();
        case 'adaptive-safe-stopped':
          parent.send({'adaptiveSafe': true});
          parent.send({'stopped': true});
          commands.close();
        case 'adaptive-metrics':
          parent.send({
            'adaptiveMetrics': {
              'rate': 420000,
              'stale': false,
              'pending': 23040,
            },
            'adaptiveReadId': request['adaptiveReadId'],
          });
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
