import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/pcm_queue.dart';
import 'package:ggtts_app/adaptive_trial_output.dart';
import 'package:ggtts_app/playback_session.dart';

void main() {
  test('20-second bounded ring accepts the observed-size first piece without drain', () {
    const rate = 24000;
    final samples = Float32List.fromList(
      List.generate(342480, (i) => (i % 13) / 16.0),
    );
    int deliver(int capacity, {required bool expectFull}) {
      var accepted = 0;
      final output = Float32List(samples.length);
      final queue = PcmQueue(
        (piece) {
          if (accepted + piece.length > capacity) return -1;
          output.setRange(accepted, accepted + piece.length, piece);
          accepted += piece.length;
          return 0;
        },
        pause: (_) {},
        maxRetries: 2,
      );
      if (expectFull) {
        expect(() => queue.add(samples), throwsStateError);
      } else {
        queue.add(samples);
        expect(accepted, samples.length);
        expect(output, samples);
      }
      return accepted;
    }

    expect(deliver(rate * 5, expectFull: true), lessThan(samples.length));
    expect(
      deliver(rate * playbackBufferMs(rate) ~/ 1000, expectFull: false),
      samples.length,
    );
  });

  test('ring duration is capped by sample count and rejects invalid rates', () {
    expect(playbackBufferMs(24000), 20000);
    expect(playbackBufferMs(48000), 20000);
    expect(playbackBufferMs(192000), 5000);
    for (final rate in [0, -1, 192001]) {
      expect(() => playbackBufferMs(rate), throwsArgumentError);
    }
    for (final rate in [8000, 24000, 44100, 48000, 96000, 192000]) {
      expect(
        rate * playbackBufferMs(rate) ~/ 1000,
        lessThanOrEqualTo(maxPlaybackBufferSamples),
      );
    }
  });

  test('a full output retries without dropping or reordering samples', () {
    var blocked = true;
    final received = <double>[];
    final queue = PcmQueue(
      (chunk) {
        if (blocked) return -1;
        received.addAll(chunk);
        return 0;
      },
      pause: (_) {
        blocked = false;
      },
    );
    final input = Float32List.fromList(
      List.generate(5000, (i) => i.toDouble()),
    );
    queue.add(input);
    expect(received, input);
  });

  test('first handoff fires once after first accepted nonempty subwrite', () {
    final events = <String>[];
    var pushes = 0;
    final queue = PcmQueue(
      (piece) {
        pushes++;
        events.add('push $pushes');
        if (pushes == 1) return -1;
        return 0;
      },
      pause: (_) {},
      onFirstHandoff: () => events.add('first'),
    );
    queue.add(Float32List(4096));
    queue.add(Float32List(1));
    expect(events, ['push 1', 'push 2', 'first', 'push 3', 'push 4']);
  });

  test(
    'first handoff is stamped at the accepting push, not the first attempt',
    () {
      // A planted boundary: the clock moves 30 ms per full retry. Stamping at
      // the first attempt (or at output init) would read 0 ms; the accepted
      // push is at 90 ms.
      var now = 0;
      int? stamped;
      var pushes = 0;
      final queue = PcmQueue(
        (_) => ++pushes <= 3 ? -1 : 0,
        pause: (d) => now += d.inMilliseconds,
        onFirstHandoff: () => stamped = now,
      );
      queue.add(Float32List(10));
      expect(stamped, 90);
    },
  );

  test('a multi-push first piece hands off at its first accepted subwrite', () {
    final events = <String>[];
    var pushes = 0;
    final queue = PcmQueue(
      (part) {
        events.add('push ${++pushes} ${part.length}');
        return 0;
      },
      maxChunkSamples: 4,
      onFirstHandoff: () => events.add('first'),
    );
    queue.add(Float32List(10));
    expect(events, ['push 1 4', 'first', 'push 2 4', 'push 3 2']);
  });

  test('adaptive stop classification requires the stopped output result', () {
    expect(
      () => adaptivePushResult(-5, () => true),
      throwsA(isA<ReadStopped>()),
    );
    expect(() => adaptivePushResult(-5, () => false), throwsStateError);
    // Even a Stop arriving after an interruption cannot rewrite its cause.
    expect(() => adaptivePushResult(-3, () => true), throwsStateError);
    expect(() => adaptivePushResult(-3, () => false), throwsStateError);
    expect(adaptivePushResult(0, () => false), 0);
  });

  test('no first handoff for an empty read or a push that never succeeds', () {
    var fired = 0;
    PcmQueue((_) => 0, onFirstHandoff: () => fired++).add(Float32List(0));
    final stopped = PcmQueue(
      (_) => -3,
      pause: (_) {},
      onFirstHandoff: () => fired++,
    );
    expect(() => stopped.add(Float32List(4)), throwsA(isA<ReadStopped>()));
    final full = PcmQueue(
      (_) => -1,
      pause: (_) {},
      maxRetries: 2,
      onFirstHandoff: () => fired++,
    );
    expect(() => full.add(Float32List(4)), throwsStateError);
    expect(fired, 0);
  });

  test('subwrites fit a smaller ring without dropping samples', () {
    final received = <double>[];
    final queue = PcmQueue((part) {
      expect(part.length, lessThanOrEqualTo(3));
      received.addAll(part);
      return 0;
    }, maxChunkSamples: 3);
    queue.add(Float32List.fromList([1, 2, 3, 4, 5, 6, 7]));
    expect(received, [1, 2, 3, 4, 5, 6, 7]);
    expect(
      () => PcmQueue((_) => 0, maxChunkSamples: 0).add(Float32List(1)),
      throwsArgumentError,
    );
  });

  test('a permanently full output fails rather than retrying forever', () {
    var calls = 0;
    final queue = PcmQueue(
      (_) {
        calls++;
        return -1;
      },
      pause: (_) {},
      maxRetries: 3,
    );
    expect(() => queue.add(Float32List.fromList([1])), throwsStateError);
    expect(calls, 3);
  });

  test('pause does not consume retries and resume preserves samples', () {
    var calls = 0;
    final received = <double>[];
    final queue = PcmQueue(
      (chunk) {
        if (++calls <= 5) return -2;
        received.addAll(chunk);
        return 0;
      },
      pause: (_) {},
      maxRetries: 2,
    );
    final samples = Float32List.fromList([0.1, 0.2]);
    queue.add(samples);
    expect(received, samples);
  });

  test('stopped session exits immediately rather than retrying as full', () {
    var calls = 0;
    final queue = PcmQueue((_) {
      calls++;
      return -3;
    }, pause: (_) {});
    expect(
      () => queue.add(Float32List.fromList([1])),
      throwsA(isA<ReadStopped>()),
    );
    expect(calls, 1);
  });

  test('a push refused for a later producer stops the queue at once', () {
    var calls = 0;
    final queue = PcmQueue((_) {
      calls++;
      return producerReplaced;
    }, pause: (_) => fail('a taken output is not waited for'));
    expect(() => queue.add(Float32List(4096)), throwsA(isA<OutputTaken>()));
    expect(calls, 1);
  });

  test('a push held by a pause is refused once a move takes the output', () {
    // The read pauses, a move takes the output, then the listener resumes:
    // the held piece must not play after the move's flush (#1396).
    final results = [-2, -2, -2, producerReplaced];
    var calls = 0, waits = 0;
    final queue = PcmQueue((_) => results[calls++], pause: (_) => waits++);
    expect(() => queue.add(Float32List(512)), throwsA(isA<OutputTaken>()));
    expect(calls, 4);
    expect(waits, 3);
  });
}
