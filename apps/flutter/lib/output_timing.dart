/// Read-local Android output accounting shared by Flutter and offline replay.
library;

import 'dart:convert';

const outputTimingClock = 'first_pcm_callback';
const outputTimingFields = {
  'output_session',
  'clock_origin',
  'order',
  'piece_id',
  'callback_start_ms',
  'elapsed_ms',
  'sample_rate',
  'piece_samples',
  'piece_accepted_start_frame',
  'epoch',
  'accepted_frames',
  'written_frames',
  'fifo_pending_frames',
  'cursor_frames',
  'cursor_source',
  'track_pending_frames',
  'paused',
};

/// One coherent sample of the Android FIFO and AudioTrack under the sink lock.
class PlaybackOutputSnapshot {
  const PlaybackOutputSnapshot({
    required this.epoch,
    required this.acceptedFrames,
    required this.writtenFrames,
    required this.fifoPendingFrames,
    required this.cursorFrames,
    required this.paused,
  });

  final int epoch, acceptedFrames, writtenFrames, fifoPendingFrames;
  final int? cursorFrames;
  final bool paused;

  int? get trackPendingFrames =>
      cursorFrames == null ? null : writtenFrames - cursorFrames!;

  static PlaybackOutputSnapshot? fromPacked(List<int> values) {
    if (values.length != 6) return null;
    final [epoch, accepted, written, queued, cursor, paused] = values;
    if (epoch < 0 ||
        epoch == 0x7fffffffffffffff ||
        accepted < 0 ||
        written < 0 ||
        queued < 0 ||
        written + queued != accepted ||
        cursor < -1 ||
        cursor > written ||
        (paused != 0 && paused != 1)) {
      return null;
    }
    return PlaybackOutputSnapshot(
      epoch: epoch,
      acceptedFrames: accepted,
      writtenFrames: written,
      fifoPendingFrames: queued,
      cursorFrames: cursor == -1 ? null : cursor,
      paused: paused == 1,
    );
  }
}

/// Output evidence at one PCM callback's return, or at the end of the read.
/// An unavailable observation has no counters. A valid FIFO observation can
/// still lack a verified AudioTrack head.
class OutputTimingObservation {
  const OutputTimingObservation({
    required this.order,
    required this.callbackStartMs,
    required this.elapsedMs,
    required this.sampleRate,
    required this.pieceSamples,
    required this.pieceAcceptedStartFrame,
    required this.snapshot,
  });

  final int? order, callbackStartMs, pieceSamples, pieceAcceptedStartFrame;
  final int elapsedMs, sampleRate;
  final PlaybackOutputSnapshot? snapshot;

  String? get pieceId => order?.toString();
  int? get pieceAcceptedFrames =>
      pieceAcceptedStartFrame == null || snapshot == null
      ? null
      : snapshot!.acceptedFrames - pieceAcceptedStartFrame!;

  Map<String, Object?> toJson() => {
    'output_session': '0',
    'clock_origin': outputTimingClock,
    'order': order,
    'piece_id': pieceId,
    'callback_start_ms': callbackStartMs,
    'elapsed_ms': elapsedMs,
    'sample_rate': sampleRate,
    'piece_samples': pieceSamples,
    'piece_accepted_start_frame': pieceAcceptedStartFrame,
    'epoch': snapshot?.epoch,
    'accepted_frames': snapshot?.acceptedFrames,
    'written_frames': snapshot?.writtenFrames,
    'fifo_pending_frames': snapshot?.fifoPendingFrames,
    'cursor_frames': snapshot?.cursorFrames,
    'cursor_source': snapshot?.cursorFrames == null ? null : 'audio_track_head',
    'track_pending_frames': snapshot?.trackPendingFrames,
    'paused': snapshot?.paused,
  };

  static OutputTimingObservation fromJson(Map<String, Object?> json) {
    int? number(String key) {
      final value = json[key];
      if (value == null) return null;
      if (value is! int || value < 0) throw FormatException('invalid $key');
      return value;
    }

    final order = number('order');
    final entry = number('callback_start_ms');
    final elapsed = number('elapsed_ms');
    final rate = number('sample_rate');
    final samples = number('piece_samples');
    final startFrame = number('piece_accepted_start_frame');
    final epoch = number('epoch');
    final accepted = number('accepted_frames');
    final written = number('written_frames');
    final fifo = number('fifo_pending_frames');
    final cursor = number('cursor_frames');
    final trackPending = number('track_pending_frames');
    final source = json['cursor_source'];
    final paused = json['paused'];
    if (json['output_session'] != '0' ||
        json['clock_origin'] != outputTimingClock ||
        json['piece_id'] != order?.toString() ||
        elapsed == null ||
        rate == null ||
        rate < 1 ||
        rate > 192000 ||
        (order == null &&
            (entry != null || samples != null || startFrame != null)) ||
        (order != null &&
            (entry == null || entry > elapsed || samples == null))) {
      throw const FormatException('invalid output observation');
    }
    PlaybackOutputSnapshot? snapshot;
    if (epoch == null) {
      if ([
        accepted,
        written,
        fifo,
        cursor,
        trackPending,
        source,
        paused,
        startFrame,
      ].any((value) => value != null)) {
        throw const FormatException(
          'unavailable output observation has counters',
        );
      }
    } else {
      if (accepted == null ||
          written == null ||
          fifo == null ||
          paused is! bool ||
          (cursor == null
              ? source != null || trackPending != null
              : source != 'audio_track_head' ||
                    trackPending != written - cursor) ||
          (startFrame != null &&
              (startFrame > accepted || accepted - startFrame > samples!))) {
        throw const FormatException('inconsistent output counters');
      }
      snapshot = PlaybackOutputSnapshot.fromPacked([
        epoch,
        accepted,
        written,
        fifo,
        cursor ?? -1,
        paused ? 1 : 0,
      ]);
      if (snapshot == null)
        throw const FormatException('invalid output snapshot');
    }
    return OutputTimingObservation(
      order: order,
      callbackStartMs: entry,
      elapsedMs: elapsed,
      sampleRate: rate,
      pieceSamples: samples,
      pieceAcceptedStartFrame: startFrame,
      snapshot: snapshot,
    );
  }
}

/// Captures, then joins by the native callback ordinal once the read ID arrives.
/// Only the existing diagnostics path creates a recorder.
class OutputTimingRecorder {
  OutputTimingRecorder(this._observe, {this.maxPieces = 128});

  final PlaybackOutputSnapshot? Function() _observe;
  final int maxPieces;
  final Stopwatch _clock = Stopwatch();
  final List<OutputTimingObservation> _pieces = [];
  int _index = 0;
  int? _sampleRate, _previousAccepted = 0;
  String? _readId, _readEnd;

  T piece<T>(int rate, int samples, T Function() deliver) {
    final order = _index++;
    if (order >= maxPieces) return deliver();
    if (!_clock.isRunning) _clock.start();
    _sampleRate ??= rate;
    final entry = _clock.elapsedMilliseconds;
    try {
      return deliver();
    } finally {
      final snapshot = _safeObserve();
      final start = _previousAccepted;
      final end = snapshot?.acceptedFrames;
      _previousAccepted = end;
      _pieces.add(
        OutputTimingObservation(
          order: order,
          callbackStartMs: entry,
          elapsedMs: _clock.elapsedMilliseconds,
          sampleRate: rate,
          pieceSamples: samples,
          pieceAcceptedStartFrame:
              start != null &&
                  end != null &&
                  end >= start &&
                  end - start <= samples
              ? start
              : null,
          snapshot: snapshot,
        ),
      );
    }
  }

  PlaybackOutputSnapshot? _safeObserve() {
    try {
      return _observe();
    } catch (_) {
      return null;
    }
  }

  void nativeEvent(String line, void Function(String) emit) {
    final Object? event;
    try {
      event = jsonDecode(line);
    } on FormatException {
      emit(line);
      return;
    }
    if (event is Map &&
        event['ev'] == 'read_start' &&
        event['read_id'] is String) {
      _readId = event['read_id'] as String;
    }
    if (event is Map && event['ev'] == 'read_end' && _readId != null) {
      _readEnd = line;
    } else {
      emit(line);
    }
  }

  void finish(String format, void Function(String) emit) {
    final end = _readEnd;
    if (end == null) return;
    _readEnd = null;
    final rate = _sampleRate;
    if (rate != null) {
      final snapshot = _safeObserve();
      final terminal = OutputTimingObservation(
        order: null,
        callbackStartMs: null,
        elapsedMs: _clock.elapsedMilliseconds,
        sampleRate: rate,
        pieceSamples: null,
        pieceAcceptedStartFrame: null,
        snapshot: snapshot,
      );
      for (final output in [..._pieces, terminal]) {
        emit(
          jsonEncode({
            'format': format,
            'ev': 'output_observation',
            'read_id': _readId,
            ...output.toJson(),
          }),
        );
      }
    }
    emit(end);
  }
}
