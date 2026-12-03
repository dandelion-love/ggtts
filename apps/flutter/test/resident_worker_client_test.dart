import 'dart:isolate';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/main.dart';

void _fakeWorker(SendPort startup) async {
  final commands = ReceivePort();
  startup.send(commands.sendPort);
  await for (final dynamic raw in commands) {
    final command = Map<String, Object?>.from(raw as Map);
    final reply = command['port'] as SendPort;
    if (command['op'] == 'close') {
      final ack = ReceivePort();
      reply.send({'closed': true, 'ack': ack.sendPort});
      await ack.first;
      ack.close();
      commands.close();
      return;
    }
    if (command['op'] == 'die') throw StateError('worker died');
    if (command['op'] == 'invalidate') {
      reply.send({'invalidated': true});
      continue;
    }
    if (command['op'] == 'hold') {
      final gate = ReceivePort();
      reply.send({'gate': gate.sendPort});
      await gate.first;
      gate.close();
    }
    reply.send({'done': true});
  }
}

void _failCloseWorker(SendPort startup) async {
  final commands = ReceivePort();
  startup.send(commands.sendPort);
  await for (final dynamic raw in commands) {
    final command = raw as Map;
    final reply = command['port'] as SendPort;
    if (command['op'] == 'close') {
      final ack = ReceivePort();
      reply.send({'error': 'free failed', 'ack': ack.sendPort});
      await ack.first;
      ack.close();
      commands.close();
      return;
    }
    reply.send({'done': true});
  }
}

void _crashCloseWorker(SendPort startup) async {
  final commands = ReceivePort();
  startup.send(commands.sendPort);
  await for (final dynamic raw in commands) {
    final command = raw as Map;
    if (command['op'] == 'close') {
      throw StateError('crashed before acknowledgement');
    }
    (command['port'] as SendPort).send({'done': true});
  }
}

void _delayedClose(SendPort startup) => _delayedWorker(startup, false);
void _delayedFailure(SendPort startup) => _delayedWorker(startup, true);
void _delayedWorker(SendPort startup, bool fail) async {
  final commands = ReceivePort();
  startup.send(commands.sendPort);
  await for (final dynamic raw in commands) {
    final command = raw as Map;
    final reply = command['port'] as SendPort;
    if (command['op'] == 'close') {
      await Future<void>.delayed(const Duration(milliseconds: 150));
      final ack = ReceivePort();
      reply.send(
        fail
            ? {'error': 'free failed', 'ack': ack.sendPort}
            : {'closed': true, 'ack': ack.sendPort},
      );
      await ack.first;
      ack.close();
      commands.close();
      return;
    }
    reply.send({'done': true});
  }
}

void _badStartup(SendPort _) => throw StateError('startup failed');

void main() {
  setUp(ResidentWorkerClient.resetFenceForTesting);
  tearDown(ResidentWorkerClient.resetFenceForTesting);
  test('a model lease remains open until the worker confirms close', () async {
    final worker = ResidentWorkerClient(entry: _fakeWorker);
    var released = false;
    worker.adoptModelLease(() async {
      released = true;
    });
    final read = ReceivePort();
    await worker.send({'op': 'hold'}, read.sendPort);
    final events = read.asBroadcastStream();
    final gate = (await events.first as Map)['gate'] as SendPort;
    final closing = worker.close();
    await Future<void>.delayed(const Duration(milliseconds: 20));
    expect(released, isFalse);
    gate.send(true);
    expect((await events.first as Map)['done'], isTrue);
    worker.forget(read.sendPort);
    read.close();
    await closing;
    expect(released, isTrue);
  });

  test('failed worker cleanup retains the descriptor lease', () async {
    final worker = ResidentWorkerClient(entry: _failCloseWorker);
    var released = false;
    worker.adoptModelLease(() async {
      released = true;
    });
    final reply = ReceivePort();
    await worker.send({'op': 'ping'}, reply.sendPort);
    await reply.first;
    worker.forget(reply.sendPort);
    reply.close();
    await expectLater(worker.close(), throwsStateError);
    expect(released, isFalse);
    expect(ResidentWorkerClient.requiresRestart, isTrue);
  });

  test(
    'invalidation fences new work until the old lease is released',
    () async {
      final worker = ResidentWorkerClient(entry: _fakeWorker);
      var released = false;
      worker.adoptModelLease(() async {
        released = true;
      });
      final read = ReceivePort();
      await worker.send({'op': 'hold'}, read.sendPort);
      final events = read.asBroadcastStream();
      final gate = (await events.first as Map)['gate'] as SendPort;
      final invalidating = worker.invalidate();
      final other = ReceivePort();
      await expectLater(
        worker.send({'op': 'ping'}, other.sendPort),
        throwsStateError,
      );
      other.close();
      expect(released, isFalse);
      gate.send(true);
      expect((await events.first as Map)['done'], true);
      worker.forget(read.sendPort);
      read.close();
      await invalidating;
      expect(released, isTrue);
      var replacementReleased = false;
      worker.adoptModelLease(() async {
        replacementReleased = true;
      });
      await worker.close();
      expect(replacementReleased, isTrue);
    },
  );

  test('lease release failure fences subsequent engine loads', () async {
    final worker = ResidentWorkerClient(entry: _fakeWorker);
    worker.adoptModelLease(() async => throw StateError('lease close failed'));
    await expectLater(worker.close(), throwsStateError);
    expect(ResidentWorkerClient.requiresRestart, isTrue);
  });

  test(
    'invalidation cannot release a lease while worker startup is pending',
    () async {
      final first = ResidentWorkerClient(entry: _delayedClose);
      final firstReply = ReceivePort();
      await first.send({'op': 'ping'}, firstReply.sendPort);
      await firstReply.first;
      first.forget(firstReply.sendPort);
      firstReply.close();
      final firstClose = first.close();
      final second = ResidentWorkerClient(entry: _fakeWorker);
      var released = false;
      second.adoptModelLease(() async {
        released = true;
      });
      final reply = ReceivePort();
      final pending = second.send({'op': 'ping'}, reply.sendPort);
      await Future<void>.delayed(const Duration(milliseconds: 20));
      await expectLater(second.invalidate(), throwsStateError);
      expect(released, isFalse);
      await firstClose;
      await pending;
      expect((await reply.first as Map)['done'], isTrue);
      second.forget(reply.sendPort);
      reply.close();
      await second.close();
      expect(released, isTrue);
    },
  );

  test(
    'close waits for active worker, is idempotent, and refuses new work',
    () async {
      final worker = ResidentWorkerClient(entry: _fakeWorker);
      final read = ReceivePort();
      await worker.send({'op': 'hold'}, read.sendPort);
      final events = read.asBroadcastStream();
      final gate = (await events.first as Map)['gate'] as SendPort;
      var closed = false;
      final closing = worker.close().then((_) => closed = true);
      final closingAgain = worker.close();
      await Future<void>.delayed(const Duration(milliseconds: 20));
      expect(closed, false);
      final refused = ReceivePort();
      await expectLater(
        worker.send({'op': 'ping'}, refused.sendPort),
        throwsStateError,
      );
      refused.close();
      gate.send(true);
      expect((await events.first as Map)['done'], true);
      worker.forget(read.sendPort);
      read.close();
      await closing;
      await closingAgain;
      expect(closed, true);
    },
  );

  for (final entry in [_failCloseWorker, _crashCloseWorker]) {
    test(
      'close reports cleanup failure or crash before acknowledgement',
      () async {
        final worker = ResidentWorkerClient(entry: entry);
        final reply = ReceivePort();
        await worker.send({'op': 'ping'}, reply.sendPort);
        await reply.first;
        worker.forget(reply.sendPort);
        reply.close();
        await expectLater(worker.close(), throwsStateError);
      },
    );
  }

  for (final fail in [false, true]) {
    test(
      'new client waits for prior delayed close; failure fences reload',
      () async {
        final first = ResidentWorkerClient(
          entry: fail ? _delayedFailure : _delayedClose,
        );
        final firstReply = ReceivePort();
        await first.send({'op': 'ping'}, firstReply.sendPort);
        await firstReply.first;
        first.forget(firstReply.sendPort);
        firstReply.close();
        final closing = first.close();
        final second = ResidentWorkerClient(entry: _fakeWorker);
        final reply = ReceivePort();
        var sent = false;
        final request = second
            .send({'op': 'ping'}, reply.sendPort)
            .then((_) => sent = true);
        final closingError = fail
            ? expectLater(closing, throwsStateError)
            : null;
        final requestError = fail
            ? expectLater(
                request,
                throwsA(
                  isA<StateError>().having(
                    (e) => e.toString(),
                    'message',
                    contains('Restart the app'),
                  ),
                ),
              )
            : null;
        await Future<void>.delayed(const Duration(milliseconds: 20));
        expect(sent, false);
        if (fail) {
          await closingError;
          await requestError;
        } else {
          await closing;
          await request;
          expect((await reply.first as Map)['done'], true);
          second.forget(reply.sendPort);
          await second.close();
        }
        reply.close();
      },
    );
  }

  test(
    'close after owner claim before startup releases owner without spawning',
    () async {
      final first = ResidentWorkerClient(entry: _badStartup);
      final firstReply = ReceivePort();
      final pending = first.send({'op': 'ping'}, firstReply.sendPort);
      final failure = expectLater(pending, throwsStateError);
      await first.close();
      await failure;
      firstReply.close();
      final next = ResidentWorkerClient(entry: _fakeWorker);
      final reply = ReceivePort();
      await next.send({'op': 'ping'}, reply.sendPort);
      expect((await reply.first as Map)['done'], true);
      next.forget(reply.sendPort);
      reply.close();
      await next.close();
    },
  );

  test('worker death before startup fails rather than hanging', () async {
    final worker = ResidentWorkerClient(entry: _badStartup);
    final reply = ReceivePort();
    await expectLater(
      worker.send({'op': 'ping'}, reply.sendPort),
      throwsStateError,
    );
    reply.close();
    await expectLater(worker.close(), throwsStateError);
  });

  test(
    'worker death after startup reaches an active request and close',
    () async {
      final worker = ResidentWorkerClient(entry: _fakeWorker);
      final reply = ReceivePort();
      await worker.send({'op': 'die'}, reply.sendPort);
      expect((await reply.first as Map)['error'], contains('Restart the app'));
      worker.forget(reply.sendPort);
      reply.close();
      final next = ReceivePort();
      await expectLater(
        worker.send({'op': 'ping'}, next.sendPort),
        throwsA(
          isA<StateError>().having(
            (e) => e.toString(),
            'message',
            contains('Restart the app'),
          ),
        ),
      );
      next.close();
      await expectLater(worker.close(), throwsStateError);
    },
  );
}
