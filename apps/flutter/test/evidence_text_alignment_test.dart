import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/evidence_text_alignment.dart';

void main() {
  test(
    'aligns sequential chunks across stripped whitespace and UTF-16 pairs',
    () {
      const source = '  你好， 𠀀。\n\n再見。  再見。';
      final aligner = EvidenceTextAligner(source);
      final first = aligner.next('你好，𠀀。')!;
      expect(source.substring(first.start, first.end), '你好， 𠀀。');
      final second = aligner.next('再見。')!;
      final third = aligner.next('再見。')!;
      expect(source.substring(second.start, second.end), '再見。');
      expect(source.substring(third.start, third.end), '再見。');
      expect(third.start, greaterThan(second.end));
      expect(aligner.next('再見。'), isNull);
    },
  );

  test(
    'a mismatch permanently disables alignment even if a later chunk matches',
    () {
      final aligner = EvidenceTextAligner('First! Second.');
      expect(aligner.next('First.'), isNull);
      expect(aligner.next('Second.'), isNull);
      expect(aligner.next('First!'), isNull);
      final fresh = EvidenceTextAligner('First! Second.');
      final first = fresh.next('First!')!;
      expect((first.start, first.end), (0, 6));
      final second = fresh.next('Second.')!;
      expect((second.start, second.end), (7, 14));
      final empty = EvidenceTextAligner('text');
      expect(empty.next(' '), isNull);
      expect(empty.next('text'), isNull);
    },
  );
}
