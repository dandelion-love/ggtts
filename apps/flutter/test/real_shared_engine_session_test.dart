import 'dart:io';
import 'dart:isolate';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/main.dart' show renderWithSession;
import 'package:ggtts_app/playback_session.dart';
import 'package:ggtts_app/shared_engine_session.dart';

import 'shared_engine_session_test.dart' show CountingApi;

class SilentReadPlayback implements ReadPlayback {
  int pieces = 0;
  @override
  bool get usesPresentationTracking => false;
  @override
  int init({required int sampleRate}) => 0;
  @override
  int state() => 0;
  @override
  int release() => 0;
  @override
  int queuedFrames() => 0;
  @override
  int submitted() => 0;
  @override
  int head() => 0;
  @override
  int push(Float32List samples) {
    pieces++;
    return 0;
  }
}

/// Set GGTTS_REAL_SESSION=1, GGTTS_LIB and an isolated populated
/// GGTTS_CACHE_DIR. Runs the shared CPU engine but does not play audio.
void main() {
  final env = Platform.environment;
  final enabled =
      env['GGTTS_REAL_SESSION'] == '1' &&
      env['GGTTS_LIB'] != null &&
      env['GGTTS_CACHE_DIR'] != null;
  test(
    'real engine keeps one prepared handle for two reads',
    () async {
      final api = CountingApi(GgttsModelApi(Ggtts(openGgtts())));
      final session = SharedEngineSession(api);
      final doc = <String, Object?>{
        'load': {
          'offline': true,
          'cache_dir': env['GGTTS_CACHE_DIR'],
          'threads': 2,
          'max_frames': 120,
        },
      };
      try {
        await session.prepare(
          doc,
          onProgress: (_) {},
          cancellationToken: null,
          stopped: () => false,
        );
        final directory = await Directory.systemTemp.createTemp(
          'ggtts-resident-read-',
        );
        var pieces = 0;
        try {
          for (var i = 0; i < 2; i++) {
            final events = ReceivePort();
            final messages = <Map>[];
            final sub = events.listen((dynamic value) {
              if (value is Map) messages.add(value);
            });
            final audio = SilentReadPlayback();
            await renderWithSession(
              {
                'port': events.sendPort,
                'audio': 0,
                'library': directory.path,
                'text': '你好。',
                'options': {'load_document': doc, 'render_document': {}},
                'load': doc,
                'render': <String, Object?>{},
                'cancellable': false,
              },
              session,
              attachAudio: (_) => audio,
            );
            await Future<void>.delayed(Duration.zero);
            expect(
              messages.any((message) => message['done'] == true),
              true,
              reason: '$messages',
            );
            pieces += audio.pieces;
            await sub.cancel();
            events.close();
          }
        } finally {
          await directory.delete(recursive: true);
        }
        expect(pieces, greaterThanOrEqualTo(2));
        expect(api.loads, 1);
        expect(api.renders, 2);
        expect(api.frees, 0);
        final changed = <String, Object?>{
          'load': {
            'offline': true,
            'cache_dir': env['GGTTS_CACHE_DIR'],
            'threads': 3,
            'max_frames': 120,
          },
        };
        await session.prepare(
          changed,
          onProgress: (_) {},
          cancellationToken: null,
          stopped: () => false,
        );
        expect(api.loads, 2);
        expect(api.frees, 1);
      } finally {
        await session.close();
      }
      expect(api.frees, 2);
    },
    timeout: const Timeout(Duration(minutes: 5)),
    skip: enabled ? false : 'Requires an isolated real-engine configuration',
  );
}
