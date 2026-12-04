import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:mp_audio_stream/ggtts_audio_session.dart';

void main() {
  test(
    'packaged audio library exposes the optional handoff capability',
    () {
      expect(AudioSession.handoffAvailable(), isTrue);
      final session = AudioSession.reserve();
      expect(session, isNotNull);
      try {
        expect(session!.supportsHandoff, isTrue);
        expect(session.handedOffFrames(), -1); // Not initialized yet.
      } finally {
        expect(session!.release(), 0);
      }
      expect(session.handedOffFrames(), -1);
    },
    skip: Platform.environment['GGTTS_HANDOFF_NATIVE_TEST'] == '1'
        ? false
        : 'Requires the packaged native audio library',
  );
  test(
    'older audio libraries fall back when handoff exports are absent',
    () {
      expect(AudioSession.handoffAvailable(), isFalse);
      final session = AudioSession.reserve()!;
      try {
        expect(session.supportsHandoff, isFalse);
        expect(session.handedOffFrames(), -1);
      } finally {
        expect(session.release(), 0);
      }
    },
    skip: Platform.environment['GGTTS_HANDOFF_OLD_TEST'] == '1'
        ? false
        : 'Requires an older native audio fixture',
  );
}
