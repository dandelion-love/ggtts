import 'dart:async';
import 'dart:io';
import 'dart:isolate';
import 'dart:typed_data';

import 'package:flutter/foundation.dart' show debugPrint;
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/playback_session.dart';
import 'package:ggtts_app/shared_engine_session.dart';

class FakeEngine implements SharedModelApi {
  FakeEngine({this.sampleCount = 3, this.beforePiece});
  final int sampleCount;

  /// When set, two pieces are rendered and this runs before each.
  final void Function(int piece)? beforePiece;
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
  Map<String, Object?> capabilities(int handle) => {
    'cancellable': true,
    'family': 'qwen3-tts',
  };
  @override
  void render(
    int handle,
    String text,
    Map<String, Object?> options,
    bool Function(Pcm) onPiece,
    int? token,
  ) {
    rendered = true;
    for (var piece = 0; piece < (beforePiece == null ? 1 : 2); piece++) {
      beforePiece?.call(piece);
      onPiece(Pcm(Float32List.fromList(List.filled(sampleCount, 0.1)), 24000));
    }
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
    this.interruptAtSnapshot = false,
  });
  final bool supported;
  final bool interruptAtSnapshot;
  bool interrupted = false;
  bool failRelease = false;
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
    if (interruptAtSnapshot) interrupted = true;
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
  int state() {
    // As PlaybackSession reports a coordinator status of -2 (#1082).
    if (interrupted) {
      throw StateError('Android audio was interrupted (activity-stopped).');
    }
    return stopOnEnd && ended ? 3 : 1;
  }

  @override
  int release() {
    calls.add('release');
    // The coordinator's release fails for a session that was interrupted.
    return interrupted || failRelease ? -1 : 0;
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
  bool interruptAtSnapshot = false,
  void Function(FakeAudio audio, int piece)? beforePiece,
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
    interruptAtSnapshot: interruptAtSnapshot,
  );
  final engine = FakeEngine(
    sampleCount: sampleCount,
    beforePiece: beforePiece == null
        ? null
        : (piece) => beforePiece(audio, piece),
  );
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
  test('buffered playback still reports the wait and length of each piece', () async {
    final (audio, messages) = await runReader(sampleCount: 1024);
    expect(audio.calls.first, 'buffered-init:1000');
    final metrics = messages.whereType<Map>().firstWhere(
      (m) => m.containsKey('pieceMetrics'),
    );
    expect(metrics['pieceMetrics'], hasLength(2));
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

  // #1342: the output is interrupted (the app left the screen) and the user
  // presses Stop before the read looks at the output again. Stop ends the
  // read; the interruption the release then reports is not a cleanup failure.
  test('stop after an output interruption reports stopped', () async {
    final (audio, messages) = await runReader(
      prebufferMs: 0,
      beforePiece: (audio, piece) {
        if (piece == 1) {
          audio.interrupted = true;
          throw GgttsException(-5, 'stopped');
        }
      },
    );
    expect(audio.calls.last, 'release');
    expect(
      messages.where((e) => e is Map && e['error'] != null),
      isEmpty,
      reason: '$messages',
    );
    expect(messages.any((e) => e is Map && e['stopped'] == true), isTrue);
  });

  // #1342: the model is kept after that Stop, as after any confirmed Stop.
  // The output being interrupted says nothing about the model, and reading
  // its state must not make the stop check fail.
  test('stop after an output interruption keeps the model', () async {
    final logs = <String>[];
    final print = debugPrint;
    debugPrint = (message, {wrapWidth}) => logs.add('$message');
    try {
      await runReader(
        prebufferMs: 0,
        beforePiece: (audio, piece) {
          if (piece == 1) {
            audio.interrupted = true;
            throw GgttsException(-5, 'stopped');
          }
        },
      );
    } finally {
      debugPrint = print;
    }
    expect(
      logs,
      contains('ggtts-read: retain, confirmed native stop'),
      reason: '$logs',
    );
  });

  // #1342 AC2: with no Stop, an interruption first seen at release names its
  // cause, not "Audio cleanup failed", and carries no "Bad state:" prefix.
  test('an interruption first seen at release names its cause', () async {
    final (audio, messages) = await runReader(
      diagnostics: true,
      interruptAtSnapshot: true,
    );
    expect(audio.calls.sublist(audio.calls.length - 2), [
      'snapshot',
      'release',
    ]);
    final errors = messages
        .where((e) => e is Map && e['error'] != null)
        .map((e) => (e as Map)['error'].toString())
        .toList();
    expect(errors, hasLength(1), reason: '$messages');
    expect(errors.single, 'Android audio was interrupted (activity-stopped).');
  });

  // A release that fails with no interruption is still a cleanup failure,
  // Stop or not.
  test('a release failure without an interruption still fails', () async {
    final (audio, messages) = await runReader(
      prebufferMs: 0,
      beforePiece: (audio, piece) {
        if (piece == 1) {
          audio.failRelease = true;
          throw GgttsException(-5, 'stopped');
        }
      },
    );
    expect(audio.calls.last, 'release');
    expect(
      messages.any(
        (e) =>
            e is Map &&
            e['error'] != null &&
            e['error'].toString().contains('Audio cleanup failed.'),
      ),
      isTrue,
      reason: '$messages',
    );
  });
}
