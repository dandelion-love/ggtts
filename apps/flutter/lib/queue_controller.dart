import 'dart:async';
import 'dart:developer' show Timeline;

import 'package:flutter/foundation.dart';

import 'queue_observation.dart';
import 'queue_status.dart';

/// Reader queue controller; owns no native output resources.
class QueueController extends ChangeNotifier {
  QueueController({int Function()? nowUs})
    : _nowUs = nowUs ?? (() => Timeline.now);
  final int Function() _nowUs;
  int? _readId;
  int _sequence = 0;
  int _notBeforeUs = 0;
  QueueReadPhase _phase = QueueReadPhase.starting;
  QueueObservation? _observation;
  Duration? _observedAt;
  bool _paused = false;
  bool _suspended = false;
  bool _monitorFailed = false;
  bool visible = false;
  bool _disposed = false;
  Timer? _ticker;

  QueueDisplay get display {
    if (_monitorFailed && _phase == QueueReadPhase.generating) {
      return const QueueDisplay(QueueDisplayState.error);
    }
    if (_paused && _phase == QueueReadPhase.generating) {
      return const QueueDisplay(QueueDisplayState.paused);
    }
    return describeQueue(
      phase: _phase,
      observation: _observation,
      now: Duration(microseconds: _nowUs()),
      observedAt: _observedAt,
    );
  }

  /// A read is under way: begun, and not yet completed, stopped or failed.
  bool get running =>
      visible &&
      (_phase == QueueReadPhase.starting ||
          _phase == QueueReadPhase.generating ||
          _phase == QueueReadPhase.draining);

  void begin(int readId) {
    if (_disposed) return;
    _readId = readId;
    _sequence = 0;
    _paused = false;
    _suspended = false;
    _monitorFailed = false;
    visible = true;
    _phase = QueueReadPhase.starting;
    _clear();
    _ticker?.cancel();
    _ticker = Timer.periodic(
      const Duration(milliseconds: 250),
      (_) => notifyListeners(),
    );
    notifyListeners();
  }

  void audioReady() {
    // The adaptive direct notification may precede a later duplicate relay.
    // Never clear a newer sample or revive a terminal queue on that relay.
    if (_disposed || !visible || _phase != QueueReadPhase.starting) return;
    _phase = QueueReadPhase.generating;
    _clear();
    notifyListeners();
  }

  void pausePending() {
    if (_disposed) return;
    _suspended = true;
    _clear();
    notifyListeners();
  }

  void paused(bool value) {
    if (_disposed) return;
    _paused = value;
    _suspended = false;
    _clear();
    notifyListeners();
  }

  void draining() {
    if (_disposed) return;
    _paused = false;
    _phase = QueueReadPhase.draining;
    _clear();
    _endTicker();
    notifyListeners();
  }

  void completed() {
    if (_disposed) return;
    visible = false;
    _clear();
    _endTicker();
    notifyListeners();
  }

  void stopped() {
    if (_disposed) return;
    _paused = false;
    _phase = QueueReadPhase.stopped;
    _clear();
    _endTicker();
    notifyListeners();
  }

  void failed() {
    if (_disposed) return;
    _paused = false;
    _phase = QueueReadPhase.error;
    _clear();
    _endTicker();
    notifyListeners();
  }

  void monitorFailed() {
    if (_disposed) return;
    _monitorFailed = true;
    _clear();
    notifyListeners();
  }

  void stopPending() {
    if (_disposed) return;
    _suspended = true;
    _clear();
    notifyListeners();
  }

  void unavailable() {
    if (_disposed) return;
    _clear();
    notifyListeners();
  }

  void _clear() {
    _observation = null;
    _observedAt = null;
    _notBeforeUs = _nowUs();
  }

  void _endTicker() {
    _ticker?.cancel();
    _ticker = null;
  }

  void receive(Map message) {
    if (_disposed) return;
    if (message['readId'] != _readId ||
        _phase != QueueReadPhase.generating ||
        _paused ||
        _suspended)
      return;
    if (message['monitorEnded'] == true) {
      if (!_monitorFailed) unavailable();
      return;
    }
    if (message['state'] == QueueObservationState.error.name &&
        message['sequence'] == null) {
      _monitorFailed = true;
      _clear();
      notifyListeners();
      return;
    }
    final seq = message['sequence'];
    final timestamp = message['observedAtUs'];
    if (seq is! int ||
        seq <= _sequence ||
        timestamp is! int ||
        timestamp <= _notBeforeUs)
      return;
    _sequence = seq;
    final state = message['state'];
    final kind = QueueObservationState.values
        .where((value) => value.name == state)
        .firstOrNull;
    if (kind == null) {
      unavailable();
      return;
    }
    final frames = message['frames'];
    final rate = message['rate'];
    if (kind == QueueObservationState.running) {
      if (frames is! int || frames < 0 || rate is! int || rate <= 0) {
        _observation = const QueueObservation.state(
          QueueObservationState.unavailable,
        );
      } else {
        _observation = QueueObservation.running(frames, rate);
      }
    } else {
      _observation = QueueObservation.state(kind);
    }
    _observedAt = Duration(microseconds: timestamp);
    notifyListeners();
  }

  @override
  void dispose() {
    _disposed = true;
    _endTicker();
    super.dispose();
  }
}
