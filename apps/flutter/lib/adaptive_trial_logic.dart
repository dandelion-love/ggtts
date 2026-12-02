// Local experiment: observations below describe software output, not sound.
import 'dart:typed_data';

import 'ggtts.dart';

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
        'Adaptive trial output rate differs from the configured rate.',
      );
    }
  }

  void eventEntry(int frames) => _generationEnd(frames);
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
