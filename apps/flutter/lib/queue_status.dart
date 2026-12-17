import 'app_strings.dart';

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
      QueueDisplayState.starting => appStrings(context).viewStarting,
      QueueDisplayState.buffered =>
        value.queuedSeconds! < 0.1
            ? appStrings(context).viewLess
            : appStrings(context).viewBufferSecs(
                (value.queuedSeconds!.toStringAsFixed(1)).toString(),
              ),
      QueueDisplayState.empty => appStrings(context).viewEmptyBuffer,
      QueueDisplayState.unknown => appStrings(context).viewQueueMissing,
      QueueDisplayState.paused => appStrings(context).viewBufferPaused,
      QueueDisplayState.stopped => appStrings(context).viewBufferStopped,
      QueueDisplayState.draining => appStrings(context).viewFinishing,
      QueueDisplayState.error => appStrings(context).viewBufferError,
    };
    return Tooltip(
      message: appStrings(context).viewQueueHint,
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 4, vertical: 5),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            ExcludeSemantics(
              child: Icon(
                value.state == QueueDisplayState.empty
                    ? Icons.circle
                    : Icons.layers_outlined,
                color: value.state == QueueDisplayState.empty
                    ? Theme.of(context).colorScheme.error
                    : Theme.of(context).colorScheme.onSurfaceVariant,
                size: 16,
              ),
            ),
            const SizedBox(width: 6),
            Flexible(child: Text(label)),
          ],
        ),
      ),
    );
  }
}
