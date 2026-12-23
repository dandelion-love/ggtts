import 'dart:math' as math;

import 'chunk_evidence_index.dart';
import 'evidence_text_alignment.dart';

/// Maps a verified generated-stream playback head to source text. This does
/// not obtain or infer a device head: its caller must supply one that refers
/// to the same PCM stream, and invalidate on a route or session change.
class ReadingFollower {
  ReadingFollower(
    String text, {
    this.sourceOffset = 0,
    int maxRetained = 8192,
    this.followGeneration = false,
  }) : _index = ChunkEvidenceIndex(text, maxRetained: maxRetained) {
    if (sourceOffset < 0) {
      throw ArgumentError.value(sourceOffset, 'sourceOffset');
    }
  }
  final int sourceOffset;

  /// Tracks produced chunks rather than presentation; callers must label it.
  final bool followGeneration;
  final ChunkEvidenceIndex _index;
  int _head = 0;
  int _submitted = 0;
  int? _presentationRate;
  bool _observed = false;
  bool _suspended = false;
  bool _keepPresented = false;

  // The last move of a live read (#1397 AC3): the output plays stream
  // sample [sample] at its frame [outputFrames], so a later head maps to
  // `sample + (head - outputFrames)`. Null before any move.
  ({int sample, int outputFrames})? _move;
  bool get valid => _index.valid;
  bool get suspended => _suspended && valid;
  int get indexedFrames => _index.frames;

  /// Null means no verified speech is currently identified, including a gap
  /// or a device observation that arrived before its corresponding evidence.
  EvidenceTextRange? get current {
    if (_suspended || !_observed || !_index.valid) return null;
    final move = _move;
    final int frame;
    if (move == null) {
      if (_head == 0) return null;
      frame = _head - 1;
    } else {
      // Nothing played since the move yet: the sentence moved to.
      frame = move.sample + math.max(0, _head - move.outputFrames - 1);
    }
    final chunk = _index.atFrame(frame);
    return chunk == null
        ? null
        : EvidenceTextRange(
            sourceOffset + chunk.text.start,
            sourceOffset + chunk.text.end,
          );
  }

  bool add({
    required int chunk,
    required String text,
    required int start,
    required int speechEnd,
    required int end,
    required int rate,
  }) {
    _dropOldestPlayed();
    final added = _index.add(
      chunk: chunk,
      text: text,
      start: start,
      speechEnd: speechEnd,
      end: end,
      rate: rate,
    );
    if (added && _presentationRate != null && _presentationRate != rate) {
      _index.invalidate();
      return false;
    }
    if (added && followGeneration) {
      _head = speechEnd;
      _submitted = end;
      _presentationRate = rate;
      _observed = true;
    }
    if (added && _observed) _discardPresented();
    return added;
  }

  /// Keeps the evidence of chunks already presented, so a move back can
  /// show them (#1397 AC3). For a read that can move, before any move.
  void keepPresented() => _keepPresented = true;

  /// Playback moved to stream sample [sample], which the output plays from
  /// its frame [outputFrames] (#1397 AC3). Later heads are counted from
  /// there. A head from before the move, still in flight from the monitor,
  /// is below [outputFrames] and is dropped rather than read as going
  /// backwards; the submitted count fell at the move's flush, so it is no
  /// longer checked to grow.
  void moveTo({required int sample, required int outputFrames}) {
    if (followGeneration || !_index.valid) return;
    if (sample < 0 || outputFrames < 0) {
      _index.invalidate();
      return;
    }
    _keepPresented = true;
    _move = (sample: sample, outputFrames: outputFrames);
    _head = outputFrames;
    _submitted = outputFrames;
  }

  /// `head` is a count of presented frames, not queued or generated frames.
  /// `submitted` is the number accepted by that same fresh output session.
  void observe({required int head, required int submitted, required int rate}) {
    if (_suspended) return;
    _observe(head: head, submitted: submitted, rate: rate);
  }

  void _observe({
    required int head,
    required int submitted,
    required int rate,
  }) {
    if (!_index.valid) return;
    final move = _move;
    // From before the last move: stale, not backwards.
    if (move != null && head < move.outputFrames) return;
    if (head < 0 ||
        submitted < 0 ||
        head > submitted ||
        rate <= 0 ||
        (_presentationRate != null && rate != _presentationRate) ||
        (_index.rate != null && rate != _index.rate) ||
        (_observed &&
            (head < _head || (move == null && submitted < _submitted)))) {
      _index.invalidate();
      return;
    }
    _head = head;
    _submitted = submitted;
    _presentationRate = rate;
    _observed = true;
    _discardPresented();
  }

  /// Withhold the displayed position while retaining independently validated
  /// chunk evidence. This alone does not establish that recovery is possible.
  void suspend() {
    if (valid) _suspended = true;
  }

  /// Resume only from a caller-verified position strictly after the caller's
  /// route fence. The caller must fence route changes and establish that this
  /// position belongs to the same submitted PCM stream.
  bool recover({
    required int head,
    required int submitted,
    required int rate,
    required int fence,
  }) {
    if (!suspended) return false;
    if (fence < 0 || (_observed && fence < _submitted)) {
      _index.invalidate();
      return false;
    }
    if (head <= fence) return false;
    _observe(head: head, submitted: submitted, rate: rate);
    if (!valid) return false;
    _suspended = false;
    return true;
  }

  /// A read that keeps what it has played (to show it after a move back)
  /// still drops its oldest played chunk when the index is full, rather
  /// than lose the highlight for good (#1397).
  void _dropOldestPlayed() {
    if (!_keepPresented || _index.retained < _index.maxRetained) return;
    final oldest = _index.oldestEnd;
    if (oldest == null) return;
    final move = _move;
    final playing = move == null
        ? _head
        : move.sample + math.max(0, _head - move.outputFrames);
    if (oldest <= playing) _index.discardBefore(oldest);
  }

  void _discardPresented() {
    if (_keepPresented) return;
    // The monitor and renderer use separate isolates, so a verified head can
    // arrive before its evidence. Retain only what is already indexed.
    final lastPresented = _head == 0 ? 0 : _head - 1;
    final through = lastPresented < _index.frames
        ? lastPresented
        : _index.frames;
    _index.discardBefore(through);
  }

  void invalidate() => _index.invalidate();
}
