enum QueueObservationState {
  starting,
  running,
  paused,
  stopped,
  unavailable,
  error,
}

/// Software queue state, never a claim about hardware presentation or hearing.
class QueueObservation {
  const QueueObservation._(this.state, this.queuedFrames, this.sampleRate);
  const QueueObservation.state(QueueObservationState state)
    : this._(state, null, null);
  const QueueObservation.running(int frames, int rate)
    : this._(QueueObservationState.running, frames, rate);
  final QueueObservationState state;
  final int? queuedFrames;
  final int? sampleRate;
  double? get queuedSeconds => queuedFrames == null || sampleRate == null
      ? null
      : queuedFrames! / sampleRate!;
}

/// Two state reads detect, but cannot eliminate, races with session changes.
QueueObservation observeSoftwareQueue({
  required int Function() readState,
  required int Function() readQueuedFrames,
  required int? sampleRate,
  required bool supportsQueue,
}) {
  QueueObservation? nonRunning(int state) => switch (state) {
    0 => const QueueObservation.state(QueueObservationState.starting),
    1 => null,
    2 => const QueueObservation.state(QueueObservationState.paused),
    3 => const QueueObservation.state(QueueObservationState.stopped),
    -1 => const QueueObservation.state(QueueObservationState.unavailable),
    _ => const QueueObservation.state(QueueObservationState.error),
  };
  try {
    final early = nonRunning(readState());
    if (early != null) return early;
    if (!supportsQueue || sampleRate == null || sampleRate <= 0) {
      return const QueueObservation.state(QueueObservationState.unavailable);
    }
    final frames = readQueuedFrames();
    final changed = nonRunning(readState());
    if (changed != null) return changed;
    if (frames < 0) {
      return const QueueObservation.state(QueueObservationState.unavailable);
    }
    return QueueObservation.running(frames, sampleRate);
  } catch (_) {
    return const QueueObservation.state(QueueObservationState.error);
  }
}
