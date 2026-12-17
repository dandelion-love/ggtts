import 'dart:math' as math;

/// Bounded, text-free timing of software stages. A callback gap is elapsed time
/// between callbacks, not an estimate of audible silence or hardware playback.
class ReadTimings {
  ReadTimings({
    int Function()? nowMicros,
    void Function(String)? sink,
    this.maxPieces = 128,
    this.onPiece,
  }) : _clock = Stopwatch()..start(),
       _nowOverride = nowMicros,
       _sink = sink ?? print;

  final Stopwatch _clock;
  final int Function()? _nowOverride;
  final void Function(String) _sink;
  final int maxPieces;
  final void Function(int waitMs, int audioMs)? onPiece;
  int _pieces = 0;
  int? _lastCallbackEnd;
  int? _streamStart;
  bool _firstAudio = false;

  int _now() => _nowOverride?.call() ?? _clock.elapsedMicroseconds;
  int _ms(int us) => math.min(2147483647, math.max(0, us ~/ 1000));

  void _emit(String text) {
    try {
      _sink(text);
    } catch (_) {
      /* Diagnostics must never break reading. */
    }
  }

  T load<T>(T Function() action) {
    final start = _now();
    try {
      return action();
    } finally {
      _emit('ggtts-read event=load elapsed_ms=${_ms(_now() - start)}');
    }
  }

  void beginStream() {
    _lastCallbackEnd = _now();
    _streamStart = _lastCallbackEnd;
  }

  /// The first nonempty PCM write the software output accepted, logged once
  /// per read as the time since the stream began (after the model load, which
  /// `event=load` reports). Not audible playback.
  void firstAudio() {
    if (_firstAudio) return;
    _firstAudio = true;
    final start = _streamStart;
    _emit(
      start == null
          ? 'ggtts-read event=first_audio'
          : 'ggtts-read event=first_audio stream_ms=${_ms(_now() - start)}',
    );
  }

  void piece({
    required int samples,
    required int rate,
    required void Function() setup,
    required void Function() save,
    required void Function() handoff,
  }) {
    final entry = _now();
    final wait = entry - (_lastCallbackEnd ?? entry);
    var setupUs = 0, saveUs = 0, handoffUs = 0;
    var outcome = 'failed';
    try {
      var start = _now();
      try {
        setup();
      } finally {
        setupUs = _now() - start;
      }
      start = _now();
      try {
        save();
      } finally {
        saveUs = _now() - start;
      }
      start = _now();
      try {
        handoff();
      } finally {
        handoffUs = _now() - start;
      }
      outcome = 'ok';
    } finally {
      _pieces++;
      if (_pieces <= maxPieces) {
        final audioMs = rate > 0 ? _ms(samples * 1000000 ~/ rate) : 0;
        if (outcome == 'ok' && rate > 0 && samples > 0) {
          try {
            onPiece?.call(_ms(wait), audioMs);
          } catch (_) {
            // UI observation must never change a read's outcome.
          }
        }
        _emit(
          'ggtts-read event=piece index=$_pieces outcome=$outcome '
          'wait_ms=${_ms(wait)} setup_ms=${_ms(setupUs)} '
          'save_ms=${_ms(saveUs)} handoff_ms=${_ms(handoffUs)} audio_ms=$audioMs',
        );
      } else if (_pieces == maxPieces + 1) {
        _emit('ggtts-read event=piece_log_limit');
      }
      _lastCallbackEnd = _now();
    }
  }

  /// Record generation and file capture without software output stages.
  void capture({
    required int samples,
    required int rate,
    required void Function() save,
  }) {
    final entry = _now();
    final wait = entry - (_lastCallbackEnd ?? entry);
    var outcome = 'failed';
    try {
      save();
      outcome = 'ok';
    } finally {
      _pieces++;
      if (_pieces <= maxPieces) {
        final audioMs = rate > 0 ? _ms(samples * 1000000 ~/ rate) : 0;
        if (outcome == 'ok' && rate > 0 && samples > 0) {
          try {
            onPiece?.call(_ms(wait), audioMs);
          } catch (_) {
            // UI observation must never change a read's outcome.
          }
        }
        _emit(
          'ggtts-read event=capture index=$_pieces outcome=$outcome '
          'wait_ms=${_ms(wait)} save_ms=${_ms(_now() - entry)} audio_ms=$audioMs',
        );
      } else if (_pieces == maxPieces + 1) {
        _emit('ggtts-read event=piece_log_limit');
      }
      _lastCallbackEnd = _now();
    }
  }

  void streamEnded() => _emit(
    'ggtts-read event=stream_end pieces=${math.min(_pieces, 2147483647)}',
  );

  T drain<T>(T Function() action) {
    final start = _now();
    try {
      return action();
    } finally {
      _emit('ggtts-read event=drain elapsed_ms=${_ms(_now() - start)}');
    }
  }
}
