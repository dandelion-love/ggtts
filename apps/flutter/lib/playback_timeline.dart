import 'package:material_ui/material_ui.dart';

import 'pcm_spectrum.dart';

List<int>? validateSpectrum(Object? value) {
  if (value is! List ||
      value.length != spectrumWindows * spectrumFrequencies.length ||
      value.any((v) => v is! int || v < 0 || v > 255))
    return null;
  return List<int>.unmodifiable(value.cast<int>());
}

/// Unknown or invalid metadata stays unknown; the duration cannot exceed PCM.
int? embeddedHoldAfterMsFromMessage(Object? value, int audioMs) =>
    value is int && value >= 0 && value <= audioMs ? value : null;

class DeliveryTiming {
  const DeliveryTiming(
    this.waitMs,
    this.audioMs, {
    this.spectrum,
    this.holdMs = 0,
    this.embeddedHoldAfterMs,
    this.receivedAtMs,
  });
  final int waitMs;
  final int audioMs;
  final List<int>? spectrum;

  /// A planned pause before this piece (a hold at punctuation), which the read
  /// chart marks apart from waits. 0 until playback carries planned holds.
  final int holdMs;

  /// Extra hold already included at the end of this piece's PCM. Null means
  /// the source did not report it; it must never be inferred as zero.
  final int? embeddedHoldAfterMs;

  /// App UI stopwatch offset when the timing message reached the reader isolate.
  /// This uses the read-tap clock and is distinct from native render offsets.
  final int? receivedAtMs;
}

/// The read's real-time factor (#850), as the CHANGELOG defines RTF:
/// generation time over audio length, so below 1 generates faster than it
/// plays. Generation time is the sum of the waits below: from stream start to
/// the first piece, then between pieces. The model load is over before the
/// stream starts, so it is not in it, and it is not stopwatch time. "after
/// first audio" leaves out the first wait, the time to first audio. `partial`
/// marks a read still running or stopped; past [maxDeliveries] only the first
/// pieces count. Null until there is audio to divide by.
String? realTimeSummary(
  List<DeliveryTiming> deliveries, {
  bool partial = false,
}) {
  String rtf(int wait, int audio) => (wait / audio).toStringAsFixed(2);
  String secs(int ms) => '${(ms / 1000).toStringAsFixed(1)} s';
  var wait = 0, audio = 0;
  for (final d in deliveries) {
    wait += d.waitMs;
    audio += d.audioMs;
  }
  if (audio <= 0) return null;
  var line =
      'RTF ${rtf(wait, audio)}: generation time ${secs(wait)} '
      'for ${secs(audio)} of audio';
  final rest = audio - deliveries.first.audioMs;
  if (deliveries.length >= 2 && rest > 0) {
    line +=
        ' · after first audio RTF '
        '${rtf(wait - deliveries.first.waitMs, rest)}';
  }
  if (deliveries.length >= maxDeliveries) {
    line += ' · first $maxDeliveries pieces only';
  } else if (partial) {
    line += ' · so far';
  }
  return line;
}

/// The pieces the page keeps for this panel.
const maxDeliveries = 128;

/// The read's timing details under the read chart: what the timings mean, the
/// RTF summary, and the latest piece's sampled spectrum. The pieces themselves
/// are on the chart ([ReadChart]).
class PlaybackTimeline extends StatelessWidget {
  const PlaybackTimeline({
    super.key,
    required this.deliveries,
    this.partial = false,
  });
  final List<DeliveryTiming> deliveries;

  /// The read is still running, or stopped before its end.
  final bool partial;

  @override
  Widget build(BuildContext context) {
    if (deliveries.isEmpty) return const SizedBox.shrink();
    final summary = realTimeSummary(deliveries, partial: partial);
    final last = deliveries.length;
    final spectrum = deliveries.last.spectrum;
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
                    content: const SingleChildScrollView(
                      child: Text(
                        'The read chart runs from stream start (after the model load) across, with seconds of audio up. The light band is audio generated, handed to software output; the solid band is audio played, estimated by starting playback with the first piece and playing each later piece once it has arrived and the one before it has ended. The gap between them is audio ready ahead. Orange marks a wait: playback had run out of audio. A marked band is a planned pause. Each tick is a piece. Tap the chart to see it full screen with every piece listed. Wait is from stream start to the first callback, then from the previous callback finishing to the next callback starting. Callback processing and output backpressure are excluded. Device playback is not measured. The grid shows sparse fixed-frequency samples of the latest piece on a fixed -80 to 0 dB full-scale color range, not pitch or continuous sound. RTF is generation time over audio length, so below 1 the read generates faster than it plays. This figure covers all measured deliveries; adaptive generation RTF shows the slowest of the last three completed windows. Generation time is the sum of the waits: model loading is over before the first wait starts, and callback processing is left out, so it is not stopwatch time. "After first audio" leaves out the first wait, the time to first audio.',
                      ),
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
        if (summary != null)
          Text(
            summary,
            key: const Key('real_time_summary'),
            style: const TextStyle(fontWeight: FontWeight.bold),
          ),
        if (spectrum != null) ...[
          Text(
            'Frequency samples: 4k · 2k · 500 · 125 Hz (piece $last)',
            style: const TextStyle(fontSize: 11),
          ),
          Semantics(
            label: 'Sparse frequency samples of delivered audio; four fixed frequencies, eight points',
            child: ExcludeSemantics(
              child: CustomPaint(
                key: Key('spectrum_$last'),
                size: const Size(double.infinity, 24),
                painter: _SpectrumPainter(spectrum),
              ),
            ),
          ),
        ],
        if (deliveries.length >= maxDeliveries)
          const Text('Showing up to the first 128 deliveries.'),
      ],
    );
  }
}

class _SpectrumPainter extends CustomPainter {
  _SpectrumPainter(this.values);
  final List<int> values;
  @override
  void paint(Canvas canvas, Size size) {
    final paint = Paint();
    final width = size.width / spectrumWindows;
    final height = size.height / spectrumFrequencies.length;
    for (var x = 0; x < spectrumWindows; x++) {
      for (var row = 0; row < spectrumFrequencies.length; row++) {
        final intensity =
            values[x * spectrumFrequencies.length +
                spectrumFrequencies.length -
                1 -
                row];
        paint.color = Color.lerp(
          Colors.black,
          Colors.cyanAccent,
          intensity / 255,
        )!;
        canvas.drawRect(
          Rect.fromLTWH(x * width, row * height, width, height),
          paint,
        );
      }
    }
  }

  @override
  bool shouldRepaint(_SpectrumPainter oldDelegate) =>
      oldDelegate.values != values;
}
