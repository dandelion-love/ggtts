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
      final percent = (pending! * 100) ~/ target!;
      if (pending == 0) {
        amount = 'empty';
        color = Colors.red;
      } else if (pending! < target!) {
        amount = '$percent% of target';
        color = Colors.amber;
      } else {
        amount = '$percent% of target';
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
      speed = adaptiveRtfLabel(rateMillionths!);
    }
    final qualifier = lastObserved
        ? 'last observed'
        : paused
        ? 'paused'
        : '';
    return Tooltip(
      message: 'Pending software render buffer relative to the adaptive target, rounded down to a whole percent. Audio already sent to output is not included; this does not guarantee continuous or audible playback. Generation RTF is active generation time divided by audio length, including generated gaps. Lower is faster. This shows the highest RTF of the last three completed generation windows. A window gathers PCM until an arrival reaches the minimum active time, which is half the configured adaptive wait, with a minimum of 250 ms. The read timing panel divides total generation wait by total delivered audio, so the figures can differ.',
      child: Semantics(
        key: const Key('adaptive_buffer_status'),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            if (color != null) Icon(Icons.circle, color: color, size: 12),
            if (color != null) const SizedBox(width: 6),
            Flexible(
              child: Text(
                'Render buffer${qualifier.isEmpty ? '' : ' ($qualifier)'}: $amount · Generation: $speed',
              ),
            ),
          ],
        ),
      ),
    );
  }
}
