import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/adaptive_trial_logic.dart';
import 'package:ggtts_app/adaptive_trial_output.dart';

// #907: the end of an adaptive read waits for the consumer to play out what is
// still queued. The wait was a fixed 35 s, so a batched read that finished
// rendering with more than 35 s queued failed while it was only still playing.
void main() {
  test('the drain limit is the audio still to play plus the margin', () {
    // 50 s left at 24 kHz: 85 s, past the old fixed 35 s.
    expect(
      adaptiveDrainLimit(framesLeft: 50 * 24000, rate: 24000),
      const Duration(seconds: 85),
    );
    // The buffer's capacity at a 10 s wait (40 s) is covered.
    final capacity = adaptiveConfigFor(24000, 10000)['capacity']!;
    expect(
      adaptiveDrainLimit(framesLeft: capacity, rate: 24000),
      greaterThanOrEqualTo(const Duration(seconds: 75)),
    );
    expect(
      adaptiveDrainLimit(framesLeft: 12000, rate: 24000),
      const Duration(milliseconds: 35500),
    );
  });

  test('nothing queued, or no rate, leaves the margin alone', () {
    expect(adaptiveDrainLimit(framesLeft: 0, rate: 24000), adaptiveDrainMargin);
    expect(
      adaptiveDrainLimit(framesLeft: 48000, rate: null),
      adaptiveDrainMargin,
    );
    expect(adaptiveDrainLimit(framesLeft: 48000, rate: 0), adaptiveDrainMargin);
    expect(adaptiveDrainMargin, const Duration(seconds: 35));
  });

  // Scaled down: a 100 ms margin stands for 35 s, and 1000 frames at 1 kHz for
  // a second of queued audio, so the limit is 1.1 s.
  const margin = Duration(milliseconds: 100);

  test(
    'a slow consumer with more audio left than the margin finishes',
    () async {
      // It ends after 600 ms: past the margin alone, within the audio left.
      final done = Future<void>.delayed(const Duration(milliseconds: 600));
      await adaptiveDrainWithin(
        done,
        framesLeft: 1000,
        rate: 1000,
        margin: margin,
      );
    },
  );

  test('the same slow consumer failed under the margin alone', () async {
    final done = Future<void>.delayed(const Duration(milliseconds: 600));
    await expectLater(
      adaptiveDrainWithin(done, framesLeft: 0, rate: 1000, margin: margin),
      throwsA(isA<TimeoutException>()),
    );
  });

  test(
    'a stuck consumer still times out, after the audio left plus the margin',
    () async {
      final stuck = Completer<void>().future;
      final clock = Stopwatch()..start();
      await expectLater(
        adaptiveDrainWithin(
          stuck,
          framesLeft: 1000,
          rate: 1000,
          margin: margin,
        ),
        throwsA(isA<TimeoutException>()),
      );
      expect(
        clock.elapsed,
        greaterThanOrEqualTo(const Duration(milliseconds: 1100)),
      );
      expect(clock.elapsed, lessThan(const Duration(seconds: 5)));
    },
  );
}
