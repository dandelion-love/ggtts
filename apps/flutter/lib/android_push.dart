import 'dart:io';

/// Hands [length] samples to an Android output, from the sample [write] is
/// given, waiting while the output is full or paused (#1407).
///
/// Only time spent playing while the output accepts nothing counts toward
/// [stallAfter]. A pause, however long, does not: the listener resumes when
/// they choose. [write] returns the samples accepted, 0 for none, or a
/// negative code, which is returned as it is.
///
/// Returns 0 once every sample is accepted, -5 when the output is stopped, or
/// -3 when it has failed. An interruption is reported by [state] throwing.
int pushUntilAccepted({
  required int length,
  required int Function() state,
  required int Function(int offset) write,
  Duration Function()? now,
  void Function(Duration) wait = sleep,
  Duration stallAfter = const Duration(seconds: 30),
}) {
  const tick = Duration(milliseconds: 10);
  final clock = Stopwatch()..start();
  final readTime = now ?? () => clock.elapsed;
  var lastProgress = readTime();
  var offset = 0;
  while (offset < length) {
    final status = state();
    if (status == 3) return -5;
    if (status < 0) return -3;
    if (status == 2) {
      wait(tick);
      // Paused: the wait for the listener is not a stall.
      lastProgress = readTime();
      continue;
    }
    if (readTime() - lastProgress > stallAfter) {
      throw StateError('Android audio output stalled.');
    }
    final written = write(offset);
    if (written < 0) return written;
    if (written == 0) {
      wait(tick);
      continue;
    }
    offset += written;
    lastProgress = readTime();
  }
  return 0;
}
