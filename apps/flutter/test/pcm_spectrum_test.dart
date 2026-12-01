import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/pcm_spectrum.dart';
import 'package:ggtts_app/playback_timeline.dart';

void main() {
  test('fixed-frequency projections reflect real PCM and silence', () {
    final pcm = Float32List.fromList(
      List.generate(
        24000,
        (i) => 0.5 * math.sin(2 * math.pi * 500 * i / 24000),
      ),
    );
    final result = sampleSpectrum(pcm, 24000)!;
    expect(result.length, 32);
    for (var i = 0; i < 32; i += 4) {
      expect(result[i + 1], greaterThan(result[i]));
      expect(result[i + 1], greaterThan(result[i + 2]));
      expect(result[i + 1], greaterThan(result[i + 3]));
    }
    expect(sampleSpectrum(Float32List(128), 24000), everyElement(0));
    expect(sampleSpectrum(Float32List(127), 24000), isNull);
    expect(sampleSpectrum(Float32List(128), 8000), isNull);
    final invalid = Float32List(128)..[0] = double.nan;
    expect(sampleSpectrum(invalid, 24000), isNull);
  });
  test('malformed spectra are refused', () {
    expect(validateSpectrum(List.filled(32, 0)), hasLength(32));
    expect(validateSpectrum(List.filled(31, 0)), isNull);
    expect(validateSpectrum(List.filled(32, 256)), isNull);
  });
}
