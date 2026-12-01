import 'dart:async';
import 'dart:io';
import 'dart:isolate';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/shared_engine_session.dart';

class CountingApi implements SharedModelApi {
  CountingApi(this.delegate);
  final SharedModelApi delegate;
  int loads = 0;
  int frees = 0;
  int renders = 0;
  final loadModes = <bool>[];
  @override
  int load(
    Map<String, Object?> doc,
    void Function(String) notice,
    int? token, {
    required bool withProgress,
  }) {
    loads++;
    loadModes.add(withProgress);
    return delegate.load(doc, notice, token, withProgress: withProgress);
  }

  @override
  Map<String, Object?> schema() => delegate.schema();
  @override
  Map<String, Object?> capabilities(int handle) =>
      delegate.capabilities(handle);
  @override
  void render(
    int handle,
    String text,
    Map<String, Object?> options,
    bool Function(Pcm) onPiece,
    int? token,
  ) {
    renders++;
    delegate.render(handle, text, options, onPiece, token);
  }

  @override
  void free(int handle) {
    frees++;
    delegate.free(handle);
  }
}

void _cancelWhenNotified(SendPort reply) {
  final commands = ReceivePort();
  reply.send(commands.sendPort);
  commands.listen((dynamic token) {
    CancellationApi(openGgtts()).signal(token as int);
    reply.send('signalled');
    commands.close();
  });
}

void main() {
  final enabled =
      Platform.environment['GGTTS_SESSION_FIXTURE'] == '1' &&
      Platform.environment['GGTTS_LIB'] != null;
  test(
    'prepare and reads reuse one native handle, changed options reopen',
    () async {
      final api = CountingApi(GgttsModelApi(Ggtts(openGgtts())));
      final session = SharedEngineSession(api);
      final doc = <String, Object?>{
        'load': {'model': 'fixture'},
      };
      final prep = await session.prepare(
        doc,
        onProgress: (_) {},
        cancellationToken: null,
        stopped: () => false,
      );
      expect((prep['capabilities'] as Map)['speaker_names'], ['fixture']);
      var pieces = 0;
      for (var i = 0; i < 2; i++) {
        await session.render(
          doc,
          'text',
          {},
          (_) {
            pieces++;
            return true;
          },
          cancellationToken: null,
          stopped: () => false,
        );
      }
      expect(pieces, 4);
      expect(api.loads, 1);
      expect(api.loadModes, [true]);
      expect(api.renders, 2);
      expect(api.frees, 0);
      final changed = <String, Object?>{
        'load': {'model': 'fixture', 'speaker': 'other'},
      };
      await session.render(
        changed,
        'text',
        {},
        (_) => true,
        cancellationToken: null,
        stopped: () => false,
      );
      expect(api.loads, 2);
      expect(api.loadModes, [true, false]);
      expect(api.frees, 1);
      await expectLater(
        session.render(
          changed,
          'text',
          {'bad_rate': true},
          (_) => true,
          cancellationToken: null,
          stopped: () => false,
        ),
        throwsStateError,
      );
      expect(api.frees, 2);
      await session.render(
        changed,
        'text',
        {},
        (_) => true,
        cancellationToken: null,
        stopped: () => false,
      );
      expect(api.loads, 3);
      await session.close();
      expect(api.frees, 3);
    },
    skip: enabled ? false : 'Requires the compiled native session fixture',
  );

  test('independent isolate signals stop while native load blocks, then retry works', () async {
    final api = CountingApi(GgttsModelApi(Ggtts(openGgtts())));
    final session = SharedEngineSession(api);
    final cancellation = CancellationApi(openGgtts());
    final token = cancellation.create();
    final events = ReceivePort();
    final iterator = StreamIterator<dynamic>(events);
    await Isolate.spawn(_cancelWhenNotified, events.sendPort);
    expect(await iterator.moveNext(), isTrue);
    final stopPort = iterator.current as SendPort;
    try {
      await expectLater(
        session.prepare(
          {'load': {}},
          onProgress: (_) => stopPort.send(token),
          cancellationToken: token,
          stopped: () => false,
        ),
        throwsA(isA<GgttsException>().having((e) => e.code, 'code', -5)),
      );
      expect(await iterator.moveNext(), isTrue);
      expect(iterator.current, 'signalled');
      cancellation.free(token);
      final next = cancellation.create();
      try {
        await session.prepare(
          {'load': {}},
          onProgress: (_) {},
          cancellationToken: next,
          stopped: () => false,
        );
      } finally {
        cancellation.free(next);
      }
      expect(api.loads, 2);
      expect(api.loadModes, [true, true]);
      await session.close();
      expect(api.frees, 1);
    } finally {
      await iterator.cancel();
      events.close();
    }
  }, skip: enabled ? false : 'Requires the compiled native session fixture');
}
