import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/first_audio.dart';

void main() {
  const late = Duration(seconds: 9);

  test('first audio is the push stamp less the read start', () {
    expect(
      firstAudioAfter(
        startUs: 1000,
        monoUs: 2501000,
        nowUs: 9000000,
        fallback: late,
      ),
      const Duration(microseconds: 2500000),
    );
  });

  test('a stamp that cannot be the push falls back to the arrival clock', () {
    for (final mono in <Object?>[null, '2501000', 999, 9000001, 2.5]) {
      expect(
        firstAudioAfter(
          startUs: 1000,
          monoUs: mono,
          nowUs: 9000000,
          fallback: late,
        ),
        late,
        reason: '$mono',
      );
    }
    expect(
      firstAudioAfter(startUs: null, monoUs: 5, nowUs: 9, fallback: late),
      late,
    );
    expect(firstAudioAfter(startUs: null, monoUs: 5, nowUs: 9), isNull);
  });
}
