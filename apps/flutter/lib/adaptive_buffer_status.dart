import 'app_strings.dart';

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
      amount = appStrings(context).viewUnavailable;
    } else {
      final percent = (pending! * 100) ~/ target!;
      if (pending == 0) {
        amount = appStrings(context).viewEmptyAmount;
        color = Colors.red;
      } else if (pending! < target!) {
        amount = appStrings(context).viewPercent((percent).toString());
        color = Colors.amber;
      } else {
        amount = appStrings(context).viewPercent((percent).toString());
        color = Colors.green;
      }
    }
    if (paused || lastObserved || rateStale) color = null;
    final String speed;
    if (!fresh && !lastObserved) {
      speed = appStrings(context).viewUnavailable;
    } else if (rateStale) {
      speed = appStrings(context).viewStale;
    } else if (rateMillionths == null || rateMillionths! < 0) {
      speed = appStrings(context).viewMeasuring;
    } else {
      speed = adaptiveRtfLabel(rateMillionths!);
    }
    final qualifier = lastObserved
        ? appStrings(context).viewLast
        : paused
        ? appStrings(context).viewPaused
        : '';
    return Tooltip(
      message: appStrings(context).viewBufferHint,
      child: Semantics(
        key: const Key('adaptive_buffer_status'),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            if (color != null) Icon(Icons.circle, color: color, size: 12),
            if (color != null) const SizedBox(width: 6),
            Flexible(
              child: Text(
                appStrings(context).viewRenderBuffer(
                  (qualifier.isEmpty ? '' : ' ($qualifier)').toString(),
                  (amount).toString(),
                  (speed).toString(),
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}
