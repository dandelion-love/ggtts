import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/android_push.dart';
import 'package:ggtts_app/pcm_queue.dart' show producerReplaced;

/// An output on a fake clock: [script] gives its state at each time, and
/// [accept] how much one write takes.
class FakeAndroidOutput {
  FakeAndroidOutput(this.script, {this.accept = 100});
  final int Function(Duration now) script;
  final int accept;
  Duration now = Duration.zero;
  final played = <int>[];
  var writes = 0;

  int state() => script(now);

  int write(int offset, int length) {
    writes++;
    final n = accept < length - offset ? accept : length - offset;
    for (var i = 0; i < n; i++) {
      played.add(offset + i);
    }
    return n;
  }

  int push(int length, {int Function(int offset)? write}) => pushUntilAccepted(
    length: length,
    state: state,
    write: write ?? (offset) => this.write(offset, length),
    now: () => now,
    wait: (d) => now += d,
  );
}

void main() {
  test('AC1: a pause longer than the stall limit, then a resume, plays every '
      'sample once', () {
    // Paused from 1 s to 5 minutes, and the output is full before the pause.
    var full = true;
    final output = FakeAndroidOutput(
      (now) =>
          now >= const Duration(seconds: 1) && now < const Duration(minutes: 5)
          ? 2
          : 1,
    );
    final result = output.push(
      1000,
      write: (offset) {
        if (full && output.now < const Duration(seconds: 1)) return 0;
        full = false;
        return output.write(offset, 1000);
      },
    );
    expect(result, 0);
    expect(output.played, List.generate(1000, (i) => i));
    expect(output.now, greaterThanOrEqualTo(const Duration(minutes: 5)));
  });

  test('AC2: an output that accepts nothing while playing is reported after '
      '30 s', () {
    final output = FakeAndroidOutput((_) => 1);
    expect(
      () => output.push(1000, write: (_) => 0),
      throwsA(
        isA<StateError>().having(
          (e) => e.message,
          'message',
          'Android audio output stalled.',
        ),
      ),
    );
    expect(output.now, greaterThan(const Duration(seconds: 30)));
    expect(output.now, lessThan(const Duration(seconds: 31)));
  });

  test('AC2: a pause does not reset a stall that began while playing', () {
    // 20 s accepting nothing, a 10 s pause, then nothing again: the stall
    // counts from the resume, so it is reported 30 s after it.
    final output = FakeAndroidOutput(
      (now) =>
          now >= const Duration(seconds: 20) &&
              now < const Duration(seconds: 30)
          ? 2
          : 1,
    );
    expect(() => output.push(10, write: (_) => 0), throwsStateError);
    expect(output.now, greaterThan(const Duration(seconds: 60)));
    expect(output.now, lessThan(const Duration(seconds: 61)));
  });

  test('an output that accepts a little every 20 s never stalls', () {
    final output = FakeAndroidOutput((_) => 1);
    var lastWrite = Duration.zero;
    expect(
      output.push(
        500,
        write: (offset) {
          if (output.now - lastWrite < const Duration(seconds: 20)) return 0;
          lastWrite = output.now;
          return output.write(offset, 500);
        },
      ),
      0,
    );
    expect(output.played, List.generate(500, (i) => i));
    expect(output.now, greaterThan(const Duration(seconds: 90)));
  });

  test('AC3: Stop ends a paused push at once', () {
    final output = FakeAndroidOutput(
      (now) => now < const Duration(minutes: 2) ? 2 : 3,
    );
    expect(output.push(1000), -5);
    expect(output.writes, 0);
    expect(output.now, lessThan(const Duration(minutes: 2, milliseconds: 20)));
  });

  test('AC3: an interruption ends a paused push at once', () {
    final output = FakeAndroidOutput((now) {
      if (now >= const Duration(minutes: 2)) {
        throw StateError('Android audio was interrupted (test).');
      }
      return 2;
    });
    expect(() => output.push(1000), throwsStateError);
    expect(output.writes, 0);
    expect(output.now, lessThan(const Duration(minutes: 2, milliseconds: 20)));
  });

  test('a failed output and a write code are returned as they are', () {
    expect(FakeAndroidOutput((_) => -1).push(10), -3);
    expect(FakeAndroidOutput((_) => 1).push(10, write: (_) => -5), -5);
    // A move took the output: the read's own push hands it over.
    expect(
      FakeAndroidOutput((_) => 1).push(10, write: (_) => producerReplaced),
      producerReplaced,
    );
  });
}
