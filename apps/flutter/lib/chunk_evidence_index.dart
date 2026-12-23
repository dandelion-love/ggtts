import 'evidence_text_alignment.dart';

/// A source-text range for one generated audio chunk. Frame ranges describe
/// generated PCM, not what an output device has presented.
class MappedChunk {
  const MappedChunk({
    required this.text,
    required this.start,
    required this.speechEnd,
    required this.end,
  });
  final EvidenceTextRange text;
  final int start, speechEnd, end;
}

/// Incremental, bounded mapping from generated PCM frames to UTF-16 ranges.
/// The caller must independently establish a device-to-generated-frame mapping.
/// Any inconsistency permanently invalidates the index rather than guessing.
class ChunkEvidenceIndex {
  ChunkEvidenceIndex(String source, {this.maxRetained = 8192})
    : _aligner = EvidenceTextAligner(source) {
    if (maxRetained <= 0) throw ArgumentError.value(maxRetained, 'maxRetained');
  }
  final int maxRetained;
  final EvidenceTextAligner _aligner;
  final List<MappedChunk> _chunks = [];
  int _first = 0, _count = 0, _end = 0, _discardedThrough = 0;
  int? _rate;
  bool _valid = true;
  bool get valid => _valid;
  int get count => _count;
  int get frames => _end;
  int? get rate => _rate;
  int get retained => _chunks.length - _first;

  void _invalidate() {
    _valid = false;
    _chunks.clear();
    _first = 0;
  }

  void invalidate() => _invalidate();

  bool add({
    required int chunk,
    required String text,
    required int start,
    required int speechEnd,
    required int end,
    required int rate,
  }) {
    if (!_valid) return false;
    if (chunk != _count ||
        start != _end ||
        end <= start ||
        speechEnd < start ||
        speechEnd > end ||
        rate <= 0 ||
        (_rate != null && rate != _rate) ||
        retained >= maxRetained) {
      _invalidate();
      return false;
    }
    final range = _aligner.next(text);
    if (range == null) {
      _invalidate();
      return false;
    }
    _rate ??= rate;
    _chunks.add(
      MappedChunk(text: range, start: start, speechEnd: speechEnd, end: end),
    );
    _count++;
    _end = end;
    return true;
  }

  /// Returns a chunk only during its speech interval; trailing silence has no
  /// current text. Never interpolates character or word timing.
  MappedChunk? atFrame(int frame) {
    if (!_valid || frame < _discardedThrough || frame < 0 || frame >= _end)
      return null;
    var low = _first, high = _chunks.length;
    while (low < high) {
      final middle = (low + high) ~/ 2;
      if (_chunks[middle].start <= frame) {
        low = middle + 1;
      } else {
        high = middle;
      }
    }
    if (low == _first) return null;
    final found = _chunks[low - 1];
    return frame < found.speechEnd ? found : null;
  }

  /// The end of the oldest retained chunk; null if none is retained.
  int? get oldestEnd =>
      _valid && _first < _chunks.length ? _chunks[_first].end : null;

  /// Forget only ranges the caller has independently confirmed as presented.
  /// Backwards or future positions invalidate the mapping.
  void discardBefore(int frame) {
    if (!_valid) return;
    if (frame < _discardedThrough || frame > _end) {
      _invalidate();
      return;
    }
    _discardedThrough = frame;
    while (_first < _chunks.length && _chunks[_first].end <= frame) {
      _first++;
    }
    if (_first >= 1024 && _first * 2 >= _chunks.length) {
      _chunks.removeRange(0, _first);
      _first = 0;
    }
  }
}
