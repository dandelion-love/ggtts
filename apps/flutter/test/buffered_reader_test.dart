import 'dart:async';
import 'dart:io';
import 'dart:isolate';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/playback_session.dart';
import 'package:ggtts_app/shared_engine_session.dart';

class FakeEngine implements SharedModelApi {
  FakeEngine({this.sampleCount = 3});
  final int sampleCount;
  bool rendered = false;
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
    rendered = true;
    onPiece(Pcm(Float32List.fromList(List.filled(sampleCount, 0.1)), 24000));
  }

  @override
  void free(int handle) {}
}

class FakeAudio implements ReadPlayback, BufferedReadPlayback {
  FakeAudio({
    this.supported = true,
    this.endResult = 0,
    this.stopOnEnd = false,
    this.failSnapshot = false,
  });
  final bool supported;
  final int endResult;
  final bool stopOnEnd;
  final bool failSnapshot;
  bool ended = false;
  final calls = <String>[];
  @override
  bool get supportsBufferedStart => supported;
  @override
  bool get supportsBufferDiagnostics => supported;
  @override
  List<int>? bufferDiagnostics() {
    calls.add('snapshot');
    if (failSnapshot) throw StateError('snapshot failed');
    return [1, 2, 3, 4, 0];
  }

  @override
  bool get usesPresentationTracking => false;
  @override
  int init({required int sampleRate}) {
    calls.add('ordinary-init');
    return 0;
  }

  @override
  int initBuffered({required int sampleRate, required int prebufferMs}) {
    calls.add('buffered-init:$prebufferMs');
    return 0;
  }

  @override
  int endInput() {
    calls.add('end');
    ended = true;
    return endResult;
  }

  @override
  int state() => stopOnEnd && ended ? 3 : 1;
  @override
  int release() {
    calls.add('release');
    return 0;
  }

  @override
  int queuedFrames() {
    calls.add('drain');
    return 0;
  }

  @override
  int submitted() => 0;
  @override
  int head() => 0;
  @override
  int push(Float32List data) {
    calls.add('push');
    return 0;
  }
}

Future<(FakeAudio, List<dynamic>)> runReader({
  bool supported = true,
  int endResult = 0,
  bool stopOnEnd = false,
  bool diagnostics = false,
  bool failSnapshot = false,
  int prebufferMs = 1000,
  int? playbackPrebufferMs,
  bool expectNoRender = false,
  int sampleCount = 3,
}) async {
  final root = await Directory.systemTemp.createTemp('ggtts-buffer-test-');
  final port = ReceivePort();
  final messages = <dynamic>[];
  final subscription = port.listen(messages.add);
  final audio = FakeAudio(
    supported: supported,
    endResult: endResult,
    stopOnEnd: stopOnEnd,
    failSnapshot: failSnapshot,
  );
  final engine = FakeEngine(sampleCount: sampleCount);
  try {
    await renderWithSession(
      {
        'port': port.sendPort,
        'audio': 1,
        'library': root.path,
        'text': 'test',
        'load': <String, Object?>{},
        'render': <String, Object?>{},
        'options': <String, Object?>{},
        'cancellable': true,
        'token': 1,
        'trialPrebufferMs': prebufferMs,
        if (playbackPrebufferMs != null)
          'playbackPrebufferMs': playbackPrebufferMs,
        'trialBufferDiagnostics': diagnostics,
      },
      SharedEngineSession(engine),
      closeSession: true,
      attachAudio: (_) => audio,
    );
    await Future<void>.delayed(Duration.zero);
    if (expectNoRender) expect(engine.rendered, isFalse);
    return (audio, messages);
  } finally {
    await subscription.cancel();
    port.close();
    await root.delete(recursive: true);
  }
}

void main() {
  test('buffered playback still emits the delivered PCM spectrum', () async {
    final (audio, messages) = await runReader(sampleCount: 1024);
    expect(audio.calls.first, 'buffered-init:1000');
    final metrics = messages.whereType<Map>().firstWhere(
      (m) => m.containsKey('pieceMetrics'),
    );
    expect(metrics['spectrum'], hasLength(32));
  });
  test(
    'shared sink policy overrides trial value, including explicit off',
    () async {
      final (audio, _) = await runReader(
        prebufferMs: 1000,
        playbackPrebufferMs: 0,
      );
      expect(audio.calls.first, 'ordinary-init');
      expect(audio.calls, isNot(contains('end')));
    },
  );
  test('shared sink policy requests buffered init', () async {
    final (audio, _) = await runReader(
      prebufferMs: 0,
      playbackPrebufferMs: 900,
    );
    expect(audio.calls.first, 'buffered-init:900');
    expect(audio.calls, contains('end'));
  });
  test('buffered reader signals end after handoff and before drain', () async {
    final (audio, messages) = await runReader();
    expect(audio.calls.take(4), ['buffered-init:1000', 'push', 'end', 'drain']);
    expect(audio.calls.last, 'release');
    expect(audio.calls.where((call) => call == 'end').length, 1);
    expect(messages.any((e) => e is Map && e['done'] == true), isTrue);
  });
  test('unsupported backend refuses buffered output and cleans up', () async {
    final (audio, messages) = await runReader(
      supported: false,
      expectNoRender: true,
      prebufferMs: 0,
      playbackPrebufferMs: 1000,
    );
    expect(audio.calls, ['release']);
    expect(
      messages.any(
        (e) =>
            e is Map &&
            e['error'].toString().contains('Buffered output is unavailable'),
      ),
      isTrue,
    );
  });
  test('end-input failure reports error and does not drain', () async {
    final (audio, messages) = await runReader(endResult: -1);
    expect(audio.calls, ['buffered-init:1000', 'push', 'end', 'release']);
    expect(
      messages.any(
        (e) =>
            e is Map &&
            e['error'].toString().contains('finish buffered audio input'),
      ),
      isTrue,
    );
  });
  test('stop racing end-input reports stopped and cleans up', () async {
    final (audio, messages) = await runReader(endResult: -1, stopOnEnd: true);
    expect(audio.calls, ['buffered-init:1000', 'push', 'end', 'release']);
    expect(messages.any((e) => e is Map && e['stopped'] == true), isTrue);
  });
  test('zero threshold diagnostic snapshots before release', () async {
    final (audio, messages) = await runReader(
      diagnostics: true,
      prebufferMs: 0,
    );
    expect(audio.calls.take(4), ['buffered-init:0', 'push', 'end', 'drain']);
    expect(audio.calls.sublist(audio.calls.length - 2), [
      'snapshot',
      'release',
    ]);
    expect(
      messages.any(
        (e) =>
            e is Map &&
            e['finalBufferCounters'] is List &&
            (e['finalBufferCounters'] as List).join(',') == '1,2,3,4,0',
      ),
      isTrue,
    );
  });
  test('snapshot error cannot block release or hide stop', () async {
    final (audio, messages) = await runReader(
      diagnostics: true,
      failSnapshot: true,
      endResult: -1,
      stopOnEnd: true,
    );
    expect(audio.calls, [
      'buffered-init:1000',
      'push',
      'end',
      'snapshot',
      'release',
    ]);
    expect(messages.any((e) => e is Map && e['stopped'] == true), isTrue);
  });
}
