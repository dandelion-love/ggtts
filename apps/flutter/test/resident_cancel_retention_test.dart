import 'dart:typed_data';
import 'dart:io';
import 'dart:isolate';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/main.dart' show renderWithSession;
import 'package:ggtts_app/resident_model.dart';
import 'package:ggtts_app/shared_engine_session.dart';

import 'real_shared_engine_session_test.dart' show SilentReadPlayback;

class TestAudio extends SilentReadPlayback {
  bool stopped = false;
  bool released = false;
  bool failInit = false;
  @override
  int init({required int sampleRate}) {
    if (failInit) throw GgttsException(-5, 'planted audio callback failure');
    return super.init(sampleRate: sampleRate);
  }

  @override
  int state() => stopped ? 3 : 0;
  @override
  int release() {
    released = true;
    return 0;
  }
}

class Api implements SharedModelApi {
  int loads = 0, frees = 0, renders = 0;
  String family = 'qwen3-tts';
  void Function(bool Function(Pcm))? action;
  @override
  int load(
    Map<String, Object?> d,
    void Function(String) notice,
    int? token, {
    required bool withProgress,
  }) => ++loads;
  @override
  void free(int h) {
    frees++;
  }

  @override
  Map<String, Object?> capabilities(int h) => {
    'family': family,
    'cancellable': true,
  };
  @override
  Map<String, Object?> schema() => {};
  @override
  void render(
    int h,
    String text,
    Map<String, Object?> opts,
    bool Function(Pcm) cb,
    int? token,
  ) {
    renders++;
    action?.call(cb);
  }
}

void main() {
  test(
    'callback error with native stop code is a read error and evicts',
    () async {
      final root = await Directory.systemTemp.createTemp(
        'resident-callback-test-',
      );
      final api = Api();
      final session = SharedEngineSession(api);
      final port = ReceivePort();
      final events = <Map>[];
      final sub = port.listen((dynamic e) {
        if (e is Map) events.add(e);
      });
      final audio = TestAudio()..failInit = true;
      api.action = (callback) => callback(Pcm(Float32List(128), 24000));
      try {
        await renderWithSession(
          {
            'port': port.sendPort,
            'audio': 0,
            'library': root.path,
            'text': 'first',
            'options': <String, Object?>{},
            'load': <String, Object?>{},
            'render': <String, Object?>{},
            'cancellable': true,
            'token': 1,
          },
          session,
          attachAudio: (_) => audio,
        );
        await Future<void>.delayed(Duration.zero);
        expect(
          events.any(
            (e) => (e['error'] ?? '').toString().contains(
              'planted audio callback failure',
            ),
          ),
          isTrue,
        );
        expect(events.any((e) => e['stopped'] == true), isFalse);
        expect(root.listSync(), isEmpty);
        expect(api.frees, 1);
      } finally {
        await session.close();
        await sub.cancel();
        port.close();
        await root.delete(recursive: true);
      }
    },
  );
  test('stopped partial read is discarded before same-handle retry', () async {
    final root = await Directory.systemTemp.createTemp('resident-stop-test-');
    final api = Api();
    final session = SharedEngineSession(api);
    final port = ReceivePort();
    final events = <Map>[];
    final subscription = port.listen((dynamic event) {
      if (event is Map) events.add(event);
    });
    final firstAudio = TestAudio();
    // Native cancellation wins the race. Audio only becomes stopped once
    // the controller finishes handling the same command.
    final control = ReceivePort()
      ..listen((dynamic message) {
        expect(message['op'], 'confirmStop');
        firstAudio.stopped = true;
        (message['reply'] as SendPort).send(true);
      });
    addTearDown(control.close);
    final secondAudio = TestAudio();
    Map<String, Object?> request(int token) => {
      'port': port.sendPort,
      'audio': 0,
      'library': root.path,
      'text': 'first',
      'options': <String, Object?>{},
      'load': <String, Object?>{},
      'render': <String, Object?>{},
      'cancellable': true,
      'token': token,
      'stopController': control.sendPort,
    };
    try {
      api.action = (callback) {
        callback(Pcm(Float32List(128), 24000));
        throw GgttsException(-5, 'stopped');
      };
      await renderWithSession(
        request(1),
        session,
        attachAudio: (_) => firstAudio,
      );
      await Future<void>.delayed(Duration.zero);
      expect(events.any((event) => event['stopped'] == true), isTrue);
      expect(firstAudio.released, isTrue);
      expect(root.listSync(), isEmpty);
      expect(api.loads, 1);
      expect(api.frees, 0);
      events.clear();
      api.action = (callback) {
        callback(Pcm(Float32List(128), 24000));
      };
      await renderWithSession(
        request(2),
        session,
        attachAudio: (_) => secondAudio,
      );
      await Future<void>.delayed(Duration.zero);
      expect(events.any((event) => event['done'] == true), isTrue);
      expect(secondAudio.released, isTrue);
      expect(api.loads, 1);
    } finally {
      await session.close();
      await subscription.cancel();
      port.close();
      await root.delete(recursive: true);
    }
  });
  test('clean native stop retains Qwen handle for the next read', () async {
    final api = Api();
    final session = SharedEngineSession(api);
    var stopped = false;
    api.action = (_) {
      stopped = true;
      throw GgttsException(-5, 'stopped');
    };
    await expectLater(
      session.render(
        {},
        'first',
        {},
        (_) => true,
        cancellationToken: 1,
        stopped: () => stopped,
      ),
      throwsA(isA<GgttsException>()),
    );
    expect(api.loads, 1);
    expect(api.frees, 0);
    stopped = false;
    api.action = null;
    await session.render(
      {},
      'next',
      {},
      (_) => true,
      cancellationToken: 2,
      stopped: () => stopped,
    );
    expect(api.loads, 1);
    await session.close();
    expect(api.frees, 1);
  });

  test('late stop after a successful render still evicts', () async {
    final api = Api();
    final session = SharedEngineSession(api);
    addTearDown(session.close);
    var stopped = false;
    api.action = (_) {
      stopped = true;
    };
    await expectLater(
      session.render(
        {},
        'first',
        {},
        (_) => true,
        cancellationToken: 1,
        stopped: () => stopped,
      ),
      throwsA(isA<ResidentStopped>()),
    );
    expect(api.frees, 1);
  });

  for (final kind in [
    'callback throws',
    'callback refuses',
    'other error',
    'non-Qwen',
    'not stopped',
    'cuda',
    'no token',
    'stop check fails',
    'controller refused',
    'controller unavailable',
  ]) {
    test('$kind conservatively evicts', () async {
      final api = Api();
      final session = SharedEngineSession(api);
      var stopped = false;
      if (kind == 'non-Qwen') api.family = 'kitten-tts-2';
      api.action = (callback) {
        stopped = kind != 'not stopped';
        if (kind == 'callback throws' || kind == 'callback refuses') {
          callback(Pcm(Float32List(1), 24000));
        }
        throw GgttsException(kind == 'other error' ? -3 : -5, 'failure');
      };
      final doc = kind == 'cuda'
          ? <String, Object?>{
              'load': {'device': 'cuda'},
            }
          : <String, Object?>{};
      await expectLater(
        session.render(
          doc,
          'first',
          {},
          (_) {
            if (kind == 'callback throws') {
              throw GgttsException(-5, 'callback failure');
            }
            return false;
          },
          cancellationToken: kind == 'no token' ? null : 1,
          confirmCancellation: () async {
            if (kind == 'controller unavailable') throw StateError('gone');
            return kind != 'controller refused';
          },
          stopped: () {
            if (kind == 'stop check fails' && stopped) {
              throw StateError('cannot confirm stop');
            }
            return stopped;
          },
        ),
        throwsA(
          kind == 'callback throws' || kind == 'callback refuses'
              ? isA<PcmCallbackFailure>()
              : isA<GgttsException>(),
        ),
      );
      expect(api.frees, 1);
      stopped = false;
      api.action = null;
      await session.render(
        doc,
        'next',
        {},
        (_) => true,
        cancellationToken: 2,
        stopped: () => false,
      );
      expect(api.loads, 2);
      await session.close();
      expect(api.frees, 2);
    });
  }
}
