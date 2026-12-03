/// A verified UTF-16 range in the original reader text, end exclusive.
class EvidenceTextRange {
  const EvidenceTextRange(this.start, this.end);
  final int start;
  final int end;
}

/// Maps kept chunk text in order. A mismatch permanently disables this aligner.
///
/// The engine strips whitespace at paragraph and split boundaries. We ignore
/// only whitespace while matching; non-whitespace characters must match in
/// order from the previous chunk's end. This is a chunk range, not word or
/// character timing, and says nothing about device presentation.
class EvidenceTextAligner {
  EvidenceTextAligner(this.source);
  final String source;
  int _cursor = 0;
  bool _failed = false;

  EvidenceTextRange? next(String chunk) {
    if (_failed) return null;
    var sourceAt = _cursor;
    var chunkAt = 0;
    int? start;
    var end = sourceAt;
    while (chunkAt < chunk.length) {
      final expected = _rune(chunk, chunkAt);
      chunkAt += expected.$2;
      if (_space(expected.$1)) continue;
      while (sourceAt < source.length) {
        final actual = _rune(source, sourceAt);
        if (!_space(actual.$1)) break;
        sourceAt += actual.$2;
      }
      if (sourceAt >= source.length) {
        _failed = true;
        return null;
      }
      final actual = _rune(source, sourceAt);
      if (actual.$1 != expected.$1) {
        _failed = true;
        return null;
      }
      start ??= sourceAt;
      sourceAt += actual.$2;
      end = sourceAt;
    }
    if (start == null) {
      _failed = true;
      return null;
    }
    _cursor = end;
    return EvidenceTextRange(start, end);
  }
}

// UTF-16 code unit offset and width, matching Dart's text-selection indices.
(int, int) _rune(String text, int index) {
  final first = text.codeUnitAt(index);
  if (first >= 0xd800 && first <= 0xdbff && index + 1 < text.length) {
    final second = text.codeUnitAt(index + 1);
    if (second >= 0xdc00 && second <= 0xdfff) {
      return (0x10000 + ((first - 0xd800) << 10) + second - 0xdc00, 2);
    }
  }
  return (first, 1);
}

// Rust's Unicode White_Space plus the four ASCII separators used by ggtts.
bool _space(int rune) =>
    (rune >= 0x09 && rune <= 0x0d) ||
    (rune >= 0x1c && rune <= 0x20) ||
    rune == 0x85 ||
    rune == 0xa0 ||
    rune == 0x1680 ||
    (rune >= 0x2000 && rune <= 0x200a) ||
    rune == 0x2028 ||
    rune == 0x2029 ||
    rune == 0x202f ||
    rune == 0x205f ||
    rune == 0x3000;
