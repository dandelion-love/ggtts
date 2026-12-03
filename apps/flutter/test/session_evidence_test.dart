import 'dart:typed_data';
import 'dart:io';
import 'dart:isolate';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/shared_engine_session.dart';
import 'package:ggtts_app/main.dart' show renderWithSession;
import 'package:ggtts_app/playback_session.dart';

class PresentedPlayback implements ReadPlayback {
  int frames = 0;
  @override
  bool get usesPresentationTracking => true;
  @override
  int init({required int sampleRate}) => 0;
  @override
  int state() => 1;
  @override
  int release() => 0;
  @override
  int queuedFrames() => 0;
  @override
  int submitted() => frames;
  @override
  int head() => frames;
  @override
  int push(Float32List samples) {
    frames += samples.length;
    return 0;
  }
}

class EvidenceApi implements SharedModelApi, EvidenceModelApi {
  int normalReads = 0;
  int evidenceReads = 0;
  @override
  int load(
    Map<String, Object?> document,
    void Function(String) notice,
    int? token, {
    required bool withProgress,
  }) => 1;
  @override
  Map<String, Object?> schema() => {};
  @override
  Map<String, Object?> capabilities(int handle) => {};
  @override
  void free(int handle) {}
  @override
  void render(
    int handle,
    String text,
    Map<String, Object?> options,
    bool Function(Pcm) onPiece,
    int? token,
  ) {
    normalReads++;
    onPiece(Pcm(Float32List.fromList([1]), 24000));
  }

  @override
  void renderEvidence(
    int handle,
    String text,
    Map<String, Object?> options,
    bool Function(EvidencePiece) onPiece,
    int? token,
  ) {
    evidenceReads++;
    onPiece(
      EvidencePiece(
        chunk: 0,
        text: 'Hello',
        start: 0,
        speechEnd: 1,
        pcm: Pcm(Float32List.fromList([1]), 24000),
      ),
    );
  }
}

void main() {
  test(
    'render worker sends chunk evidence and delivers the same PCM',
    () async {
      final root = await Directory.systemTemp.createTemp('ggtts-follow-test-');
      final events = ReceivePort();
      final messages = <Map>[];
      final sub = events.listen((dynamic message) {
        if (message is Map) messages.add(message);
      });
      final output = PresentedPlayback();
      final session = SharedEngineSession(EvidenceApi());
      try {
        await renderWithSession(
          {
            'port': events.sendPort,
            'audio': 0,
            'library': root.path,
            'text': 'Hello',
            'load': {'load': {}},
            'render': <String, Object?>{},
            'options': <String, Object?>{},
            'cancellable': false,
            'followEvidence': true,
          },
          session,
          attachAudio: (_) => output,
        );
        await Future<void>.delayed(Duration.zero);
        final chunk =
            messages.singleWhere(
                  (m) => m.containsKey('followChunk'),
                )['followChunk']
                as Map;
        expect(chunk, {
          'chunk': 0,
          'text': 'Hello',
          'start': 0,
          'speechEnd': 1,
          'end': 1,
          'rate': 24000,
        });
        expect(output.frames, 1);
        expect(messages.any((m) => m['done'] == true), isTrue);
      } finally {
        await sub.cancel();
        events.close();
        await session.close();
        await root.delete(recursive: true);
      }
    },
  );
  test('evidence is opt-in and forwards each PCM piece once', () async {
    final api = EvidenceApi();
    final session = SharedEngineSession(api);
    var audio = 0;
    var evidence = 0;
    Future<void> read({bool observe = false}) => session.render(
      {'load': {}},
      'Hello',
      {},
      (piece) {
        audio++;
        return true;
      },
      cancellationToken: null,
      stopped: () => false,
      onEvidence: observe
          ? (piece) {
              evidence++;
              expect(piece.text, 'Hello');
            }
          : null,
    );
    await read();
    await read(observe: true);
    expect(api.normalReads, 1);
    expect(api.evidenceReads, 1);
    expect(audio, 2);
    expect(evidence, 1);
    await session.close();
  });
}
