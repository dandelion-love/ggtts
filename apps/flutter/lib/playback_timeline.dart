import 'l10n/app_localizations.dart';
import 'app_strings.dart';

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
  AppLocalizations? labels,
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
      labels?.viewRtf(rtf(wait, audio), secs(wait), secs(audio)) ??
      'RTF ${rtf(wait, audio)}: generation time ${secs(wait)} '
          'for ${secs(audio)} of audio';
  final rest = audio - deliveries.first.audioMs;
  if (deliveries.length >= 2 && rest > 0) {
    line +=
        labels?.viewAfterFirst(rtf(wait - deliveries.first.waitMs, rest)) ??
        ' · after first audio RTF '
            '${rtf(wait - deliveries.first.waitMs, rest)}';
  }
  if (deliveries.length >= maxDeliveries) {
    line +=
        labels?.viewFirstOnly(maxDeliveries.toString()) ??
        ' · first $maxDeliveries pieces only';
  } else if (partial) {
    line += labels?.viewSoFar ?? ' · so far';
  }
  return line;
}

/// The pieces the page keeps for this panel.
const maxDeliveries = 128;

/// Callback summary and the latest sampled spectrum in engine details.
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
    final summary = realTimeSummary(
      deliveries,
      partial: partial,
      labels: appStrings(context),
    );
    final last = deliveries.length;
    final spectrum = deliveries.last.spectrum;
    return Column(
      key: const Key('playback_timeline'),
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Row(
          children: [
            Expanded(child: Text(appStrings(context).viewDelivery)),
            Semantics(
              label: appStrings(context).viewAbout,
              button: true,
              child: IconButton(
                tooltip: appStrings(context).viewAbout,
                visualDensity: VisualDensity.compact,
                icon: const Icon(Icons.info_outline),
                onPressed: () => showDialog<void>(
                  context: context,
                  builder: (context) => AlertDialog(
                    title: Text(appStrings(context).viewAbout),
                    content: SingleChildScrollView(
                      child: Text(appStrings(context).viewDeliveryHelp),
                    ),
                    actions: [
                      TextButton(
                        onPressed: () => Navigator.pop(context),
                        child: Text(appStrings(context).viewClose),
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
            appStrings(context).viewSamples((last).toString()),
            style: const TextStyle(fontSize: 11),
          ),
          Semantics(
            label: appStrings(context).viewFrequencies,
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
          Text(appStrings(context).viewLimit),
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
