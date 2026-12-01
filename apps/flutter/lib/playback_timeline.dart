import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

class DeliveryTiming {
  const DeliveryTiming(this.waitMs, this.audioMs);
  final int waitMs;
  final int audioMs;
}

/// Callback gaps and software output durations, not playback position.
class PlaybackTimeline extends StatelessWidget {
  const PlaybackTimeline({super.key, required this.deliveries});
  final List<DeliveryTiming> deliveries;

  @override
  Widget build(BuildContext context) {
    if (deliveries.isEmpty) return const SizedBox.shrink();
    final first = math.max(0, deliveries.length - 6);
    final recent = deliveries.sublist(first);
    var scale = 1;
    for (final item in recent) {
      scale = math.max(scale, math.max(item.waitMs, item.audioMs));
    }
    String seconds(int ms) => '${(ms / 1000).toStringAsFixed(1)} s';
    Widget bar(int value, Color color) => LayoutBuilder(
      builder: (context, constraints) => Align(
        alignment: Alignment.centerLeft,
        child: Container(
          height: 6,
          width: constraints.maxWidth * value / scale,
          color: color,
        ),
      ),
    );
    return Column(
      key: const Key('playback_timeline'),
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        const Text('Recent audio deliveries'),
        const Text(
          'Orange: time from stream start to first callback, then from the previous callback finishing to the next callback starting. Callback processing and output backpressure are excluded. Blue: audio accepted into software output. Device playback is not measured.',
        ),
        for (var i = 0; i < recent.length; i++) ...[
          const SizedBox(height: 6),
          Text(
            'Delivery ${first + i + 1}: wait ${seconds(recent[i].waitMs)} - audio ${seconds(recent[i].audioMs)}',
          ),
          bar(recent[i].waitMs, Colors.orange),
          const SizedBox(height: 2),
          bar(recent[i].audioMs, Colors.blue),
        ],
        if (deliveries.length >= 128)
          const Text('Timing display limited to the first 128 deliveries.'),
      ],
    );
  }
}
