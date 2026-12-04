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
  bool get valid => _index.valid;
  bool get suspended => _suspended && valid;
  int get indexedFrames => _index.frames;

  /// Null means no verified speech is currently identified, including a gap
  /// or a device observation that arrived before its corresponding evidence.
  EvidenceTextRange? get current {
    if (_suspended || !_observed || !_index.valid || _head == 0) return null;
    final chunk = _index.atFrame(_head - 1);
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
    if (head < 0 ||
        submitted < 0 ||
        head > submitted ||
        rate <= 0 ||
        (_presentationRate != null && rate != _presentationRate) ||
        (_index.rate != null && rate != _index.rate) ||
        (_observed && (head < _head || submitted < _submitted))) {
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

  void _discardPresented() {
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
