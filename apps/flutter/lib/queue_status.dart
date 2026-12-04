import 'package:material_ui/material_ui.dart';

import 'queue_observation.dart';

enum QueueReadPhase { starting, generating, draining, stopped, error }

enum QueueDisplayState {
  starting,
  buffered,
  empty,
  unknown,
  paused,
  stopped,
  draining,
  error,
}

class QueueDisplay {
  const QueueDisplay(this.state, {this.queuedSeconds});
  final QueueDisplayState state;
  final double? queuedSeconds;
}

/// A stale poll is unknown. The limit bounds telemetry freshness; it is not a
/// prediction or a red/amber/green threshold.
QueueDisplay describeQueue({
  required QueueReadPhase phase,
  required QueueObservation? observation,
  required Duration now,
  required Duration? observedAt,
  Duration maxAge = const Duration(seconds: 1),
}) {
  switch (phase) {
    case QueueReadPhase.starting:
      return const QueueDisplay(QueueDisplayState.starting);
    case QueueReadPhase.draining:
      return const QueueDisplay(QueueDisplayState.draining);
    case QueueReadPhase.stopped:
      return const QueueDisplay(QueueDisplayState.stopped);
    case QueueReadPhase.error:
      return const QueueDisplay(QueueDisplayState.error);
    case QueueReadPhase.generating:
      break;
  }
  if (observation == null ||
      observedAt == null ||
      observedAt > now ||
      now - observedAt > maxAge) {
    return const QueueDisplay(QueueDisplayState.unknown);
  }
  switch (observation.state) {
    case QueueObservationState.starting:
      return const QueueDisplay(QueueDisplayState.starting);
    case QueueObservationState.paused:
      return const QueueDisplay(QueueDisplayState.paused);
    case QueueObservationState.stopped:
      return const QueueDisplay(QueueDisplayState.stopped);
    case QueueObservationState.unavailable:
      return const QueueDisplay(QueueDisplayState.unknown);
    case QueueObservationState.error:
      return const QueueDisplay(QueueDisplayState.error);
    case QueueObservationState.running:
      final seconds = observation.queuedSeconds;
      if (seconds == null || !seconds.isFinite || seconds < 0) {
        return const QueueDisplay(QueueDisplayState.unknown);
      }
      if (seconds == 0) return const QueueDisplay(QueueDisplayState.empty);
      return QueueDisplay(QueueDisplayState.buffered, queuedSeconds: seconds);
  }
}

/// Reports an output queue estimate; it does not establish audible playback.
class SoftwareQueueStatus extends StatelessWidget {
  const SoftwareQueueStatus({super.key, required this.value});
  final QueueDisplay value;
  @override
  Widget build(BuildContext context) {
    final label = switch (value.state) {
      QueueDisplayState.starting => 'Buffer starting',
      QueueDisplayState.buffered =>
        value.queuedSeconds! < 0.1
            ? 'Buffer <0.1 s'
            : 'Buffer ${value.queuedSeconds!.toStringAsFixed(1)} s',
      QueueDisplayState.empty => 'Buffer empty',
      QueueDisplayState.unknown => 'Buffer unavailable',
      QueueDisplayState.paused => 'Buffer paused',
      QueueDisplayState.stopped => 'Buffer stopped',
      QueueDisplayState.draining => 'Buffer finishing',
      QueueDisplayState.error => 'Buffer error',
    };
    return Tooltip(
      message: 'Estimated audio remaining in the output queue, not proof of what has been heard.',
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 5),
        decoration: BoxDecoration(
          color: Theme.of(context).colorScheme.secondaryContainer,
          borderRadius: BorderRadius.circular(20),
        ),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            if (value.state == QueueDisplayState.empty)
              const Icon(Icons.circle, color: Colors.red, size: 12),
            if (value.state == QueueDisplayState.empty)
              const SizedBox(width: 6),
            Flexible(child: Text(label)),
          ],
        ),
      ),
    );
  }
}
