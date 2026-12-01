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
    final first = math.max(0, deliveries.length - 3);
    final recent = deliveries.sublist(first);
    var scale = 1;
    for (final item in recent) {
      scale = math.max(scale, math.max(item.waitMs, item.audioMs));
    }
    String seconds(int ms) {
      final whole = ms ~/ 1000;
      final fraction = (ms % 1000)
          .toString()
          .padLeft(3, '0')
          .replaceFirst(RegExp(r'0+$'), '');
      return fraction.isEmpty ? '${whole}s' : '$whole.${fraction}s';
    }

    return Column(
      key: const Key('playback_timeline'),
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Row(
          children: [
            const Expanded(child: Text('Audio delivery timing')),
            Semantics(
              label: 'About audio timings',
              button: true,
              child: IconButton(
                tooltip: 'About audio timings',
                visualDensity: VisualDensity.compact,
                icon: const Icon(Icons.info_outline),
                onPressed: () => showDialog<void>(
                  context: context,
                  builder: (context) => AlertDialog(
                    title: const Text('About audio timings'),
                    content: const Text(
                      'Wait is from stream start to the first callback, then from the previous callback finishing to the next callback starting. Callback processing and output backpressure are excluded. Orange shows wait; blue shows audio accepted into software output. Bars compare durations, not playback order. Device playback is not measured.',
                    ),
                    actions: [
                      TextButton(
                        onPressed: () => Navigator.pop(context),
                        child: const Text('Close'),
                      ),
                    ],
                  ),
                ),
              ),
            ),
          ],
        ),
        for (var i = 0; i < recent.length; i++) ...[
          Text(
            '${first + i + 1}: ${seconds(recent[i].waitMs)} wait · ${seconds(recent[i].audioMs)} audio',
          ),
          const SizedBox(height: 2),
          ExcludeSemantics(
            child: LayoutBuilder(
              builder: (context, constraints) => Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Container(
                    key: Key('wait_bar_${first + i + 1}'),
                    width: constraints.maxWidth * recent[i].waitMs / scale,
                    height: 5,
                    color: Colors.orange,
                  ),
                  const SizedBox(height: 2),
                  Container(
                    key: Key('audio_bar_${first + i + 1}'),
                    width: constraints.maxWidth * recent[i].audioMs / scale,
                    height: 5,
                    color: Colors.blue,
                  ),
                ],
              ),
            ),
          ),
          const SizedBox(height: 4),
        ],
        if (deliveries.length >= 128)
          const Text('Showing up to the first 128 deliveries.'),
      ],
    );
  }
}
