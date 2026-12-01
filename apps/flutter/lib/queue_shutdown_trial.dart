import 'dart:async';
import 'dart:isolate';

/// Await actual termination; a late exit after the deadline cannot reverse a
/// false result or permit the caller to release the shared audio session.
Future<bool> awaitQueueMonitorTermination({
  required Future<void> exited,
  required void Function() onUnsafe,
  Duration timeout = const Duration(seconds: 3),
  Future<void>? deadline,
}) async {
  try {
    if (deadline == null) {
      await exited.timeout(timeout);
      return true;
    }
    final stopped = await Future.any<bool>([
      exited.then((_) => true),
      deadline.then((_) => false),
    ]);
    if (stopped) return true;
  } catch (_) {
    // An error or timeout cannot establish that the monitor has exited.
  }
  onUnsafe();
  return false;
}

/// Stop the monitor before allowing its owner to release the shared session.
Future<bool> stopQueueMonitorTrial(
  Isolate monitor,
  ReceivePort exited, {
  Duration timeout = const Duration(seconds: 3),
  void Function()? onUnsafe,
}) async {
  try {
    monitor.kill(priority: Isolate.beforeNextEvent);
    return await awaitQueueMonitorTermination(
      exited: exited.first.then((_) {}),
      onUnsafe: onUnsafe ?? () {},
      timeout: timeout,
    );
  } finally {
    exited.close();
  }
}
