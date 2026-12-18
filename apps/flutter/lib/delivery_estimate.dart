import 'dart:math' as math;

import 'playback_timeline.dart';

/// One piece of a read on the delivery timeline, in ms since the stream began.
/// Times come from the callback timings ([DeliveryTiming]), so playback is
/// estimated from delivery, not measured at the device.
class EstimatedPiece {
  const EstimatedPiece({
    required this.arrivalMs,
    required this.audioMs,
    required this.holdMs,
    required this.waitMs,
    required this.playStartMs,
  });

  /// When the piece was handed to the output: the sum of the waits so far.
  final int arrivalMs;
  final int audioMs;

  /// A planned pause before the piece (a hold at punctuation), not a stall.
  final int holdMs;

  /// Unplanned silence before the piece: playback had run out of audio.
  final int waitMs;
  final int playStartMs;
  int get playEndMs => playStartMs + audioMs;
}

/// The legacy benchmark estimate: when each piece arrived, and when it would
/// play if playback starts with the first piece and plays every later piece as
/// soon as it has arrived and the previous one (and any planned hold) is over.
class DeliveryEstimate {
  DeliveryEstimate._(this.pieces);

  factory DeliveryEstimate.of(List<DeliveryTiming> deliveries) {
    final pieces = <EstimatedPiece>[];
    var arrival = 0, end = 0;
    for (var i = 0; i < deliveries.length; i++) {
      final d = deliveries[i];
      arrival += d.waitMs;
      final separateHold = i == 0 ? 0 : d.holdMs;
      final embeddedHold = i == 0
          ? 0
          : (deliveries[i - 1].embeddedHoldAfterMs ?? 0).clamp(
              0,
              deliveries[i - 1].audioMs,
            );
      final hold = separateHold + embeddedHold;
      // Embedded hold is already in the preceding piece's audio duration.
      final planned = i == 0 ? arrival : end + separateHold;
      final start = math.max(arrival, planned);
      pieces.add(
        EstimatedPiece(
          arrivalMs: arrival,
          audioMs: d.audioMs,
          holdMs: hold,
          waitMs: i == 0 ? 0 : math.max(0, arrival - planned),
          playStartMs: start,
        ),
      );
      end = start + d.audioMs;
    }
    return DeliveryEstimate._(List.unmodifiable(pieces));
  }

  final List<EstimatedPiece> pieces;

  int get lastArrivalMs => pieces.isEmpty ? 0 : pieces.last.arrivalMs;
  int get playEndMs => pieces.isEmpty ? 0 : pieces.last.playEndMs;
  int get audioMs => pieces.fold(0, (a, p) => a + p.audioMs);
  int get firstAudioMs => pieces.isEmpty ? 0 : pieces.first.arrivalMs;

  /// Unplanned silence after first audio, every gap counted.
  int get waitMs => pieces.fold(0, (a, p) => a + p.waitMs);
  int get holdMs => pieces.fold(0, (a, p) => a + p.holdMs);
}
