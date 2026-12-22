import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/playback_session.dart';

class _Output implements ReadPlayback {
  _Output({this.status = 1, this.interrupted = false});
  final int status;
  final bool interrupted;
  @override
  bool get usesPresentationTracking => false;
  @override
  int init({required int sampleRate}) => 0;
  @override
  int state() {
    if (interrupted) {
      throw StateError('Android audio was interrupted (activity-stopped).');
    }
    return status;
  }

  @override
  int release() => 0;
  @override
  int queuedFrames() => 0;
  @override
  int submitted() => 0;
  @override
  int head() => 0;
  @override
  int push(Float32List data) => 0;
}

void main() {
  test('a stop that succeeded is confirmed', () {
    expect(confirmOutputStop(_Output(), 0), isTrue);
  });

  // #1342: Stop pressed after Android interrupted the output and before the
  // read noticed. The coordinator refuses to stop a failed session, but there
  // is no output left to stop: Stop is confirmed, with no error.
  test('a stop after an interruption is confirmed', () {
    expect(confirmOutputStop(_Output(interrupted: true), -1), isTrue);
  });

  test('a stop that failed on a live output is an error', () {
    expect(
      () => confirmOutputStop(_Output(), -1),
      throwsA(
        isA<StateError>().having(
          (e) => e.message,
          'message',
          'Could not stop audio.',
        ),
      ),
    );
  });

  test('a stop on a session already released is not confirmed', () {
    expect(confirmOutputStop(_Output(status: -1), -1), isFalse);
  });
}
