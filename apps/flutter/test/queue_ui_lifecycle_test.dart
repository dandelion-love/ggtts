import 'dart:async';
import 'dart:developer' show Timeline;
import 'dart:io';
import 'dart:isolate';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/playback_session.dart';
import 'package:ggtts_app/shared_engine_session.dart';

class FakeApi implements SharedModelApi {
  FakeApi(this.events);
  final SendPort events;
  @override
  int load(
    Map<String, Object?> doc,
    void Function(String) notice,
    int? token, {
    required bool withProgress,
  }) => 1;
  @override
  Map<String, Object?> schema() => {};
  @override
  Map<String, Object?> capabilities(int handle) => {'cancellable': true};
  @override
  void render(
    int handle,
    String text,
    Map<String, Object?> options,
    bool Function(Pcm) onPiece,
    int? token,
  ) {
    onPiece(Pcm(Float32List(2400), 24000));
    sleep(const Duration(seconds: 1));
  }

  @override
  void free(int handle) => events.send('model_freed');
}

class FakeAudio implements ReadPlayback {
  FakeAudio(this.events, this.releasePath);
  final SendPort events;
  final String releasePath;
  int pushes = 0;
  @override
  bool get usesPresentationTracking => false;
  @override
  int init({required int sampleRate}) => 0;
  @override
  int state() => 1;
  @override
  int release() {
    events.send('audio_released');
    return 0;
  }

  @override
  int queuedFrames() => 0;
  @override
  int submitted() => 0;
  @override
  int head() => 0;
  @override
  int push(Float32List samples) {
    events.send('push_started');
    if (++pushes == 1) {
      sleep(const Duration(milliseconds: 300));
    } else {
      final deadline = Stopwatch()..start();
      while (!File(releasePath).existsSync() &&
          deadline.elapsed < const Duration(seconds: 5)) {
        sleep(const Duration(milliseconds: 10));
      }
    }
    events.send('push_finished');
    return 0;
  }
}

void Function(Map<String, Object?>) actualRenderer(
  SendPort events,
  String releasePath,
) => (request) async {
  final session = SharedEngineSession(FakeApi(events));
  await renderWithSession(
    request,
    session,
    closeSession: true,
    attachAudio: (_) => FakeAudio(events, releasePath),
  );
};
void Function(SendPort) fakeControl(SendPort events) => (startup) {
  final commands = ReceivePort();
  events.send({'kind': 'control', 'port': commands.sendPort});
  startup.send({'port': commands.sendPort, 'audio': 1, 'token': 1});
  commands.listen((dynamic raw) {
    final command = raw as Map;
    final reply = command['reply'] as SendPort;
    if (command['op'] == 'close') {
      events.send('control_closed');
      reply.send(null);
      commands.close();
      return;
    }
    reply.send(null);
  });
};
void Function(Map<String, Object?>) fakeMonitor(
  SendPort events,
  bool stuck,
  String releasePath,
) => (request) {
  final reply = request['port'] as SendPort;
  events.send('monitor_started');
  if (stuck) {
    final deadline = Stopwatch()..start();
    while (!File(releasePath).existsSync() &&
        deadline.elapsed < const Duration(seconds: 25)) {
      sleep(const Duration(milliseconds: 10));
    }
    events.send('monitor_unblocked');
    return;
  }
  final keepAlive = ReceivePort();
  keepAlive.listen((_) {});
  Timer(
    const Duration(milliseconds: 20),
    () => reply.send({
      'readId': request['readId'],
      'sequence': 1,
      'observedAtUs': Timeline.now,
      'state': 'running',
      'frames': 0,
      'rate': 24000,
    }),
  );
};

void main() {
  setUp(ResidentWorkerClient.resetFenceForTesting);
  tearDown(ResidentWorkerClient.resetFenceForTesting);
  for (final stuck in [false, true]) {
    testWidgets(
      stuck
          ? 'stuck monitor retains actual audio/control and fences remount'
          : 'actual renderer releases audio after monitor exit',
      (tester) async {
        final directory = Directory.systemTemp.createTempSync(
          'ggtts-queue-ui-',
        );
        final messages = ReceivePort();
        final events = <Object?>[];
        SendPort? control;
        messages.listen((dynamic message) {
          if (message is Map && message['kind'] == 'control')
            control = message['port'] as SendPort;
          events.add(message);
        });
        var prepares = 0;
        Future<Map<String, Object?>> prepare(Map<String, Object?> _) async {
          prepares++;
          return {
            'schema': <String, Object?>{},
            'capabilities': <String, Object?>{'cancellable': true},
          };
        }

        Future<void> tick() async {
          await tester.runAsync(
            () => Future<void>.delayed(const Duration(milliseconds: 20)),
          );
          await tester.pump(const Duration(milliseconds: 20));
        }

        Future<void> waitFor(
          bool Function() condition,
          String description, {
          int limit = 800,
        }) async {
          for (var i = 0; i < limit && !condition(); i++) {
            await tick();
          }
          expect(condition(), true, reason: '$description / $events');
        }

        try {
          await tester.pumpWidget(
            MaterialApp(
              home: ReadPage(
                prepare: prepare,
                loadSettings: () async => {},
                readDirectory: () async => directory,
                controlEntry: fakeControl(messages.sendPort),
                renderEntry: actualRenderer(
                  messages.sendPort,
                  '${directory.path}/push-release',
                ),
                queueMonitorEntry: fakeMonitor(
                  messages.sendPort,
                  stuck,
                  '${directory.path}/release',
                ),
              ),
            ),
          );
          await waitFor(
            () => find.text('Model ready.').evaluate().isNotEmpty,
            'prepare',
          );
          final speak = find.text('Speak');
          await tester.ensureVisible(speak);
          await tester.tap(speak);
          await tester.pump();
          await waitFor(
            () => events.contains('push_started'),
            'first push started',
          );
          await tester.ensureVisible(find.text('Details'));
          await tester.tap(find.text('Details'));
          await tester.pump();
          expect(find.text('Buffer starting'), findsOneWidget);
          expect(find.textContaining('native model load'), findsOneWidget);
          expect(
            find.textContaining('First audio handed to output'),
            findsNothing,
          );
          expect(
            events.contains('monitor_started'),
            false,
            reason: 'no sample before successful handoff',
          );
          await waitFor(
            () => events.contains('monitor_started'),
            'monitor start',
          );
          expect(
            find.textContaining('First audio handed to output'),
            findsOneWidget,
          );
          expect(find.textContaining('native model load'), findsOneWidget);
          expect(
            events.where((event) => event == 'push_finished').length,
            1,
            reason: 'first handoff is reported while the second subwrite is still blocked',
          );
          File('${directory.path}/push-release').writeAsStringSync('release');

          if (!stuck)
            await waitFor(
              () => find.text('Buffer empty').evaluate().isNotEmpty,
              'fresh zero',
            );
          if (stuck) {
            await waitFor(
              () =>
                  find.textContaining('Restart the app').evaluate().isNotEmpty,
              'restart warning',
            );

            expect(events.contains('audio_released'), false);
            expect(events.contains('control_closed'), false);
            final before = prepares;
            await tester.pumpWidget(const SizedBox());
            await tester.pumpWidget(
              MaterialApp(
                home: ReadPage(
                  key: const Key('next'),
                  prepare: prepare,
                  loadSettings: () async => {},
                ),
              ),
            );
            await tester.pumpAndSettle();
            expect(prepares, before);
            expect(find.textContaining('Restart the app'), findsOneWidget);
          } else {
            await waitFor(
              () => events.contains('control_closed'),
              'control close',
            );
            expect(events.contains('audio_released'), true);
            expect(
              events.indexOf('audio_released'),
              lessThan(events.indexOf('control_closed')),
            );
            await waitFor(
              () => find.text('Ready to save').evaluate().isNotEmpty,
              'completed read',
            );
            expect(find.text('Buffer finishing'), findsNothing);
          }
        } finally {
          File('${directory.path}/push-release').writeAsStringSync('release');
          if (stuck && events.contains('monitor_started')) {
            File('${directory.path}/release').writeAsStringSync('release');
            await waitFor(
              () => events.contains('monitor_unblocked'),
              'cleanup releases fake monitor',
              limit: 150,
            );
          }
          if (stuck && control != null && !events.contains('control_closed')) {
            final reply = ReceivePort();
            control!.send({'op': 'close', 'reply': reply.sendPort});
            await tester.runAsync(
              () => reply.first.timeout(const Duration(seconds: 2)),
            );
            reply.close();
          }
          await tester.pumpWidget(const SizedBox());
          messages.close();
          directory.deleteSync(recursive: true);
        }
      },
      timeout: const Timeout(Duration(seconds: 35)),
    );
  }
}
