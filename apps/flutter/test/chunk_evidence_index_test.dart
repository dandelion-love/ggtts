import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/chunk_evidence_index.dart';

void main() {
  test(
    'maps speech chunks to exact UTF-16 ranges and leaves gaps unmapped',
    () {
      const source = '  Hello 😀.\nNext.';
      final index = ChunkEvidenceIndex(source);
      expect(
        index.add(
          chunk: 0,
          text: 'Hello 😀.',
          start: 0,
          speechEnd: 80,
          end: 100,
          rate: 24000,
        ),
        isTrue,
      );
      expect(
        index.add(
          chunk: 1,
          text: 'Next.',
          start: 100,
          speechEnd: 160,
          end: 170,
          rate: 24000,
        ),
        isTrue,
      );
      final first = index.atFrame(79)!;
      expect(source.substring(first.text.start, first.text.end), 'Hello 😀.');
      expect(index.atFrame(80), isNull);
      expect(index.atFrame(99), isNull);
      final second = index.atFrame(100)!;
      expect(source.substring(second.text.start, second.text.end), 'Next.');
      expect(index.atFrame(170), isNull);
      index.discardBefore(100);
      expect(index.atFrame(0), isNull);
      expect(index.atFrame(100), isNotNull);
      expect(index.retained, 1);
    },
  );

  test('mismatches, invalid frames and unbounded backlog fail closed', () {
    for (final kind in ['text', 'offset', 'rate', 'capacity', 'backwards']) {
      final index = ChunkEvidenceIndex('One Two', maxRetained: 1);
      expect(
        index.add(
          chunk: 0,
          text: 'One',
          start: 0,
          speechEnd: 4,
          end: 5,
          rate: 10,
        ),
        isTrue,
      );
      if (kind == 'backwards') {
        index.discardBefore(3);
        index.discardBefore(2);
      } else {
        if (kind != 'capacity') index.discardBefore(5);
        expect(
          index.add(
            chunk: 1,
            text: kind == 'text' ? 'Wrong' : 'Two',
            start: kind == 'offset' ? 6 : 5,
            speechEnd: 9,
            end: 10,
            rate: kind == 'rate' ? 11 : 10,
          ),
          isFalse,
        );
      }
      expect(index.valid, isFalse, reason: kind);
      expect(index.atFrame(0), isNull);
      expect(
        index.add(
          chunk: 1,
          text: 'Two',
          start: 5,
          speechEnd: 9,
          end: 10,
          rate: 10,
        ),
        isFalse,
      );
    }
  });

  test(
    'long reads discard presented chunks while retaining current evidence',
    () {
      const count = 20000;
      final source = List.filled(count, '句子。').join('\n');
      final index = ChunkEvidenceIndex(source, maxRetained: 8);
      for (var i = 0; i < count; i++) {
        expect(
          index.add(
            chunk: i,
            text: '句子。',
            start: i * 10,
            speechEnd: i * 10 + 8,
            end: (i + 1) * 10,
            rate: 24000,
          ),
          isTrue,
        );
        final current = index.atFrame(i * 10 + 2);
        expect(current, isNotNull);
        expect(source.substring(current!.text.start, current.text.end), '句子。');
        index.discardBefore((i + 1) * 10);
        expect(index.retained, lessThanOrEqualTo(1));
      }
      expect(index.valid, isTrue);
      expect(index.count, count);
    },
  );
}
