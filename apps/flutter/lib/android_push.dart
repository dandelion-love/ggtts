import 'dart:io';

import 'pcm_queue.dart' show producerReplaced;

/// What one Android write's result means to [pushUntilAccepted] (#1415).
///
/// - 0 or more: that many samples accepted.
/// - -2, paused: nothing accepted. A pause that lands between the state check
///   and the write is not a failure; the push waits and goes on after the
///   resume. It must be 0, not -2, or the samples would be sent again.
/// - -5, stopped, and [producerReplaced]: returned as they are.
/// - -3, interrupted: throws with [interruption]'s cause.
/// - Anything else: throws "Android audio write failed.".
int androidWriteOutcome(
  int written, {
  required String Function() interruption,
}) {
  if (written >= 0) return written;
  switch (written) {
    case -2:
      return 0;
    case -5:
      return -5;
    case producerReplaced:
      return producerReplaced;
    case -3:
      throw StateError(interruption());
    default:
      throw StateError('Android audio write failed.');
  }
}

/// Hands [length] samples to an Android output, from the sample [write] is
/// given, waiting while the output is full or paused (#1407). Each write's
/// result goes through [androidWriteOutcome], so a write refused by a pause
/// counts as nothing accepted (#1415).
///
/// Only time spent playing while the output accepts nothing counts toward
/// [stallAfter]. A pause, however long, does not: the listener resumes when
/// they choose. [write] returns the output's own result: the samples
/// accepted, 0 for none, or a negative code.
///
/// Returns 0 once every sample is accepted, -5 when the output is stopped, or
/// -3 when it has failed. An interruption is reported by [state] throwing.
int pushUntilAccepted({
  required int length,
  required int Function() state,
  required int Function(int offset) write,
  required String Function() interruption,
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
    final written = androidWriteOutcome(
      write(offset),
      interruption: interruption,
    );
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
