import 'package:material_ui/material_ui.dart';

import 'adaptive_trial_logic.dart';

/// A snapshot of pending controller PCM relative to its own target. It does not
/// include audio already submitted to output or establish audible playback.
class AdaptiveBufferStatus extends StatelessWidget {
  const AdaptiveBufferStatus({
    super.key,
    required this.pending,
    required this.target,
    required this.rateMillionths,
    required this.rateStale,
    required this.fresh,
    required this.paused,
    required this.lastObserved,
  });

  final int? pending, target, rateMillionths;
  final bool rateStale, fresh, paused, lastObserved;

  @override
  Widget build(BuildContext context) {
    final valid =
        pending != null && pending! >= 0 && target != null && target! > 0;
    final available = valid && (fresh || lastObserved);
    final String amount;
    Color? color;
    if (!available) {
      amount = 'unavailable';
    } else {
      final percent = (pending! / target! * 100).toStringAsFixed(0);
      if (pending == 0) {
        amount = 'empty (0% of target)';
        color = Colors.red;
      } else if (pending! < target!) {
        amount = 'below target ($percent%)';
        color = Colors.amber;
      } else {
        amount = 'at or above target ($percent%)';
        color = Colors.green;
      }
    }
    if (paused || lastObserved || rateStale) color = null;
    final String speed;
    if (!fresh && !lastObserved) {
      speed = 'unavailable';
    } else if (rateStale) {
      speed = 'stale';
    } else if (rateMillionths == null || rateMillionths! < 0) {
      speed = 'measuring';
    } else {
      speed = adaptiveRateLabel(rateMillionths, false);
    }
    final qualifier = lastObserved
        ? 'last observed'
        : paused
        ? 'paused'
        : 'observed';
    return Tooltip(
      message: 'Pending software render buffer relative to the adaptive target. Audio already sent to output is not included; this does not guarantee continuous or audible playback. Generation speed is a conservative recent-window estimate and includes generated gap audio.',
      child: Semantics(
        key: const Key('adaptive_buffer_status'),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            if (color != null) Icon(Icons.circle, color: color, size: 12),
            if (color != null) const SizedBox(width: 6),
            Flexible(
              child: Text(
                'Software render buffer ($qualifier): $amount · Generation speed: $speed',
              ),
            ),
          ],
        ),
      ),
    );
  }
}
