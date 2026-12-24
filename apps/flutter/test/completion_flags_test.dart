import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/ggtts.dart';

void main() {
  test('an ABI 22 library may flag a chunk not spoken, an older one may not', () {
    expect(16 & ~knownCompletionFlags(22), 0);
    expect(16 & ~knownCompletionFlags(21), 16);
    expect(30 & ~knownCompletionFlags(22), 0);
    expect(14 & ~knownCompletionFlags(21), 0);
    expect(1 & ~knownCompletionFlags(22), 1, reason: 'provisional is not a completion flag');
  });

  test('flag 16 alone says not spoken', () {
    expect(completionNotSpoken(16), isTrue);
    expect(completionNotSpoken(2 | 4 | 8 | 16), isTrue);
    expect(completionNotSpoken(2 | 4 | 8), isFalse);
  });
}
