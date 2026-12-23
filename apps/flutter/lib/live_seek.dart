/// Back 10 s, forward 10 s and dragging during a live read (#1397).
///
/// The feeder isolate owns where a live read plays once a move takes the
/// output. This controller asks it where playback is ([LiveSeek.poll]),
/// shows a drag without moving anything until release, and turns skips and
/// releases into moves. Quick skips add up from where the last one lands,
/// as in the completed-read player.
library;

import 'dart:math' as math;

import 'package:flutter/foundation.dart';

import 'live_read_feeder.dart';

/// Where a live read stands, as its feeder reports it, in stream samples.
@immutable
class LiveWhere {
  const LiveWhere({
    required this.sample,
    required this.limit,
    required this.ended,
    required this.rate,
  });

  /// The sample the listener hears now.
  final int sample;

  /// The furthest a move can reach: the newest whole frame on file, or the
  /// end once generation has ended.
  final int limit;

  /// Whether generation has ended.
  final bool ended;

  /// Samples per second; 0 while the staging file has no header yet.
  final int rate;

  /// The feeder's reply to `{'where': true}`, or null if it is not one.
  static LiveWhere? fromReply(Object? reply) {
    if (reply is! Map ||
        reply['sample'] is! int ||
        reply['limit'] is! int ||
        reply['rate'] is! int) {
      return null;
    }
    return LiveWhere(
      sample: reply['sample'] as int,
      limit: reply['limit'] as int,
      ended: reply['ended'] == true,
      rate: reply['rate'] as int,
    );
  }
}

class LiveSeek extends ChangeNotifier {
  LiveSeek({
    required this.where,
    required this.move,
    this.skip = const Duration(seconds: 10),
  });

  /// Asks the feeder where playback is; null if it cannot say.
  final Future<LiveWhere?> Function() where;

  /// Moves the read to a stream sample; null if the move was refused.
  final Future<LiveMove?> Function(int sample) move;
  final Duration skip;

  LiveWhere? _at;
  int? _drag, _skipTo;
  // The slider's end when a drag began: it holds still under the finger
  // until release, though pieces keep arriving.
  int? _dragEnd;
  bool _moving = false, _polling = false, _closed = false;
  // Bumped by each move, so a position asked for before it cannot pull the
  // thumb back to where playback was.
  int _moves = 0;
  int _done = 0;
  int? _planned;

  /// Moves made, for tests: a drag makes one, on release.
  int get movesMade => _moves;

  /// Whether the read can be moved now.
  bool get ready => _at != null && _at!.rate > 0 && !_closed;

  int get rate => _at?.rate ?? 0;

  /// The furthest a move can reach.
  int get readyEnd => _at?.limit ?? 0;

  bool get ended => _at?.ended ?? false;

  /// The slider's end: the end of the read once generation has ended, else
  /// the read's planned length estimated from the pieces made so far, and
  /// the ready end where no length is planned.
  int get end {
    final held = _dragEnd;
    if (held != null) return held;
    final at = _at;
    if (at == null) return 0;
    if (at.ended) return at.limit;
    final planned = _planned;
    if (planned == null || _done <= 0 || planned <= _done) return at.limit;
    return math.max(at.limit, (at.limit * planned / _done).round());
  }

  /// The position shown: a pending skip's target, a drag, or playback.
  int get shown {
    final value = _skipTo ?? _drag ?? _at?.sample ?? 0;
    return value.clamp(0, math.max(end, 0));
  }

  /// The read's plan: pieces made so far, and pieces planned if known.
  /// Read by the next build, so it notifies nobody.
  void plan(int done, int? planned) {
    _done = done;
    _planned = planned;
  }

  Future<void> poll() async {
    if (_closed || _polling) return;
    _polling = true;
    final moves = _moves;
    try {
      final at = await where();
      if (at == null || _closed || moves != _moves || _moving) return;
      _at = at;
      notifyListeners();
    } finally {
      _polling = false;
    }
  }

  void back() => _queueSkip(-skip);
  void forward() => _queueSkip(skip);

  void _queueSkip(Duration delta) {
    final at = _at;
    if (!ready || at == null) return;
    final from = _skipTo ?? at.sample;
    final step =
        delta.inMicroseconds * at.rate ~/ Duration.microsecondsPerSecond;
    _queue((from + step).clamp(0, at.limit));
  }

  /// A drag in progress: moves the thumb only.
  void seeking(int sample) {
    if (!ready) return;
    _dragEnd ??= end;
    _drag = sample;
    notifyListeners();
  }

  /// A drag released: one move. Past the ready end it lands on the newest
  /// whole frame, where the feeder clamps it.
  void seek(int sample) {
    _drag = null;
    _dragEnd = null;
    if (!ready) {
      notifyListeners();
      return;
    }
    _queue(math.max(0, sample));
  }

  /// A drag whose slider went away before release: the thumb returns to
  /// playback, and no move is made.
  void cancelDrag() {
    if (_drag == null && _dragEnd == null) return;
    _drag = null;
    _dragEnd = null;
    if (!_closed) notifyListeners();
  }

  void _queue(int target) {
    _skipTo = target;
    notifyListeners();
    if (!_moving) _drain();
  }

  Future<void> _drain() async {
    _moving = true;
    try {
      while (_skipTo != null && !_closed) {
        final target = _skipTo!;
        _moves++;
        final moved = await move(target);
        if (_closed) return;
        if (moved == null) {
          // Refused: the thumb returns to where playback is.
          _skipTo = null;
          break;
        }
        final at = _at!;
        _at = LiveWhere(
          sample: moved.sample,
          limit: math.max(at.limit, moved.sample),
          ended: at.ended || moved.generationEnded,
          rate: at.rate,
        );
        if (_skipTo == target) _skipTo = null;
      }
    } finally {
      _moving = false;
      if (!_closed) notifyListeners();
    }
  }

  void close() {
    _closed = true;
    _skipTo = null;
    _drag = null;
    _dragEnd = null;
  }

  @override
  void dispose() {
    close();
    super.dispose();
  }
}
