import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import 'pcm_spectrum.dart';

List<int>? validateSpectrum(Object? value) {
  if (value is! List ||
      value.length != spectrumWindows * spectrumFrequencies.length ||
      value.any((v) => v is! int || v < 0 || v > 255))
    return null;
  return List<int>.unmodifiable(value.cast<int>());
}

class DeliveryTiming {
  const DeliveryTiming(this.waitMs, this.audioMs, {this.spectrum});
  final int waitMs;
  final int audioMs;
  final List<int>? spectrum;
}

/// The read's real-time factor (#850): the sum of the waits over the sum of
/// the audio, then the same without the first piece, whose wait carries the
/// model load and the first chunk. Below 1x the read keeps ahead of playback.
/// Null until there is audio to divide by.
String? realTimeSummary(List<DeliveryTiming> deliveries) {
  String rtf(int wait, int audio) => '${(wait / audio).toStringAsFixed(2)}×';
  String secs(int ms) => '${(ms / 1000).toStringAsFixed(1)} s';
  var wait = 0, audio = 0;
  for (final d in deliveries) {
    wait += d.waitMs;
    audio += d.audioMs;
  }
  if (audio <= 0) return null;
  final line =
      'Generated ${secs(audio)} of audio in ${secs(wait)} · '
      '${rtf(wait, audio)} real time';
  final rest = audio - deliveries.first.audioMs;
  if (deliveries.length < 2 || rest <= 0) return line;
  return '$line · after first audio '
      '${rtf(wait - deliveries.first.waitMs, rest)}';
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

    final summary = realTimeSummary(deliveries);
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
                      'Wait is from stream start to the first callback, then from the previous callback finishing to the next callback starting. Callback processing and output backpressure are excluded. Orange shows wait; blue shows audio accepted into software output. Bars compare durations, not playback order. The grid shows sparse fixed-frequency samples of delivered audio on a fixed -80 to 0 dB full-scale color range, not pitch or continuous sound. Device playback is not measured. The real-time factor is the total wait over the total audio: below 1× the read generates faster than it plays, and "after first audio" leaves out the first piece, whose wait includes loading the model.',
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
          if (recent[i].spectrum != null) ...[
            const Text(
              'Frequency samples: 4k · 2k · 500 · 125 Hz',
              style: TextStyle(fontSize: 11),
            ),
            Semantics(
              label: 'Sparse frequency samples of delivered audio; four fixed frequencies, eight points',
              child: ExcludeSemantics(
                child: CustomPaint(
                  key: Key('spectrum_${first + i + 1}'),
                  size: const Size(double.infinity, 24),
                  painter: _SpectrumPainter(recent[i].spectrum!),
                ),
              ),
            ),
          ],
          const SizedBox(height: 4),
        ],
        if (deliveries.length >= 128)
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
