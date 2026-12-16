// These observations describe software output, not sound.
import 'dart:async';
import 'dart:typed_data';

import 'ggtts.dart';

enum AdaptiveFailureStage { read, drain, consumer, monitor }

/// Log a bounded failure record. Exception messages and option keys can
/// include user text or paths and belong only in Technical details.
String adaptiveFailureLog(AdaptiveFailureStage stage, Object error) {
  final (cause, code) = switch (error) {
    TimeoutException() => ('timeout', '${stage.name}_timeout'),
    GgttsException(:final code) when code >= -20 && code < 0 => (
      'native',
      'ggtts_$code',
    ),
    GgttsException() => ('native', 'native_unknown'),
    UnsupportedError() => ('unsupported', 'unsupported_operation'),
    ArgumentError() => ('invalid_argument', 'invalid_argument'),
    StateError() => ('invalid_state', 'invalid_state'),
    _ => ('unexpected', 'unknown'),
  };
  return 'ggtts-read event=adaptive_failure stage=${stage.name} cause=$cause code=$code';
}

abstract interface class AdaptiveProducerPort {
  void generationStart();
  void generationEnd(int frames);
  void push(Float32List samples);
  void sentenceEnd(int end);
}

/// Called on the render isolate. Native push can block: separate output and
/// control contexts must continue to run and wake the producer on Stop.
class AdaptiveTrialProducer {
  AdaptiveTrialProducer(this.port, {required this.expectedRate});
  final AdaptiveProducerPort port;
  final int expectedRate;
  bool _clockActive = false;

  void generationStart() {
    if (_clockActive) throw StateError('Generation clock already active.');
    port.generationStart();
    _clockActive = true;
  }

  void _generationEnd(int frames) {
    if (!_clockActive) throw StateError('Generation clock is not active.');
    port.generationEnd(frames);
    _clockActive = false;
  }

  void beginPiece(Pcm piece) {
    if (piece.rate != expectedRate) {
      throw UnsupportedError(
        'Adaptive buffering output rate differs from the configured rate.',
      );
    }
  }

  void eventEntry(int frames, [int? rate]) => _generationEnd(frames);
  void eventExit() => generationStart();

  void pushPiece(Pcm piece) {
    port.push(piece.samples);
  }

  void boundary(PlannedAudioBoundary marker) {
    if (marker.sentenceEnd) port.sentenceEnd(marker.end);
    // Paragraph/end flags alone are not classified as a sentence.
  }

  /// Close the final generation interval on either success or failure.
  void renderReturned() {
    if (_clockActive) _generationEnd(0);
  }
}

/// Converts an independently queried software queue depth into a conservative
/// absolute acknowledgement. It never claims hardware presentation.
class SoftwareProgress {
  int _submitted = 0, _acknowledged = 0;
  int get submitted => _submitted;
  int get acknowledged => _acknowledged;
  void submittedThrough(int value) {
    if (value < _submitted) {
      throw StateError('Output submission moved backwards.');
    }
    _submitted = value;
  }

  int? _trackRevision, _trackHead, _trackSubmitted;

  /// ACK only a valid snapshot's head, bounded by complete consumer writes.
  /// A later route invalidation does not retroactively validate future progress.
  int? observeTrack({
    required int head,
    required int submitted,
    required int revision,
  }) {
    if (head < 0 ||
        submitted < 0 ||
        head > submitted ||
        revision < 0 ||
        (_trackRevision != null && revision != _trackRevision) ||
        (_trackHead != null && head < _trackHead!) ||
        (_trackSubmitted != null && submitted < _trackSubmitted!)) {
      throw StateError('AudioTrack progress is invalid.');
    }
    _trackRevision = revision;
    _trackHead = head;
    _trackSubmitted = submitted;
    final complete = head < _submitted ? head : _submitted;
    if (complete <= _acknowledged) return null;
    _acknowledged = complete;
    return complete;
  }

  int? observeQueued(int frames) {
    if (frames < 0) throw StateError('Software queue progress unavailable.');
    // A poll may race a not-yet-delivered submission notification.
    if (frames > _submitted) return null;
    final completed = _submitted - frames;
    if (completed < _acknowledged) return null;
    if (completed == _acknowledged) return null;
    _acknowledged = completed;
    return completed;
  }
}

/// Staleness is distinct from insufficient measurements; neither means zero.
String adaptiveRateLabel(int? millionths, bool stale) {
  if (stale) return 'stale (no recent PCM)';
  if (millionths == null || millionths < 0) return 'unknown';
  return '${(millionths / 1000000).toStringAsFixed(2)}×';
}

/// The adaptive estimate as RTF (generation time over audio length, lower is
/// faster), the same direction and name as the read's timing line. The engine
/// reports the slowest of its last three generation windows, so this is a
/// conservative recent figure, not the read's overall RTF.
String adaptiveRtfLabel(int millionths) {
  if (millionths <= 0) return 'no audio in the recent windows';
  return 'RTF ${(1000000 / millionths).toStringAsFixed(2)} (slowest of last 3 windows)';
}

/// What the producer allows past the audio still to play when it waits for the
/// consumer to drain at the end of a read: output latency and scheduling. A
/// consumer that makes no progress times out this long after the audio it held
/// should have played.
const adaptiveDrainMargin = Duration(seconds: 35);

/// How long the end of a read may wait for the consumer to drain (#907).
///
/// The consumer is paced by playback, so it finishes no sooner than the audio
/// still queued ([framesLeft] at [rate]) plays out. A render that finishes well
/// ahead of playback (batched draws hand out pieces in bursts) can leave up to
/// the buffer's capacity queued, four times the adaptive wait, so a fixed bound
/// failed reads that were only still playing. Unknown or empty: [margin] alone.
Duration adaptiveDrainLimit({
  required int framesLeft,
  required int? rate,
  Duration margin = adaptiveDrainMargin,
}) {
  if (rate == null || rate <= 0 || framesLeft <= 0) return margin;
  return margin + Duration(microseconds: framesLeft * 1000000 ~/ rate);
}

/// Derive explicit, bounded software policy from an opt-in wait and the actual
/// first PCM sample rate. These provisional proportions are not calibration or
/// a guarantee of uninterrupted or audible playback.
Map<String, int> adaptiveConfigFor(int rate, int waitMs) {
  if (rate <= 0 || rate > 768000 || waitMs <= 0 || waitMs > 20000) {
    throw UnsupportedError('Unsupported adaptive sample rate or wait.');
  }
  int frames(int numerator, int denominator) =>
      ((rate * waitMs * numerator + denominator - 1) ~/ denominator).clamp(
        1,
        10000001,
      );
  final capacity = frames(4, 1000);
  if (capacity > 10000000) {
    throw UnsupportedError('Adaptive software buffer capacity is too large.');
  }
  return {
    'rate': rate,
    'capacity': capacity,
    'min': frames(1, 4000),
    'initial': frames(1, 2000),
    'horizon': frames(1, 1000),
    'hysteresis': frames(1, 8000),
    'waitMs': waitMs,
    'stallMs': (waitMs * 4).clamp(30000, 3600000),
    'rateWindowMs': (waitMs ~/ 2).clamp(250, 3600000),
    'rateStaleMs': (waitMs * 2).clamp(1000, 3600000),
  };
}
