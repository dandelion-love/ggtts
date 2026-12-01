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
    expect(sampleSpectrum(Float32List(519), 24000), everyElement(0));
    expect(sampleSpectrum(Float32List(518), 24000), isNull);
    expect(sampleSpectrum(Float32List(519), 8000), isNull);
    final invalid = Float32List(519)..[0] = double.nan;
    expect(sampleSpectrum(invalid, 24000), isNull);
  });
  test('fixed log scale shows soft and loud tones without normalizing', () {
    int level(double amplitude) {
      final pcm = Float32List.fromList(
        List.generate(
          519,
          (i) => amplitude * math.sin(2 * math.pi * 500 * i / 24000),
        ),
      );
      return sampleSpectrum(pcm, 24000)![1];
    }

    expect(level(0), 0);
    expect(level(0.000001), 0);
    expect(level(0.001), inInclusiveRange(60, 68));
    expect(level(0.01), inInclusiveRange(124, 132));
    expect(level(0.1), inInclusiveRange(187, 195));
    expect(level(1), inInclusiveRange(252, 255));
    expect(level(2), 255);
  });
  test('low frequencies remain separated across phases', () {
    for (final frequency in [125, 500]) {
      for (final phase in [0.0, 0.9, 2.1]) {
        final pcm = Float32List.fromList(
          List.generate(
            519,
            (i) => 0.5 * math.sin(2 * math.pi * frequency * i / 24000 + phase),
          ),
        );
        final spectrum = sampleSpectrum(pcm, 24000)!;
        final expected = frequency == 125 ? 0 : 1;
        final other = frequency == 125 ? 1 : 0;
        expect(spectrum[expected], greaterThan(spectrum[other] + 35));
      }
    }
    final amplitudes = <int>[];
    for (final phase in [0.0, 0.9, 2.1, 3.0, 4.0, 5.0]) {
      final pcm = Float32List.fromList(
        List.generate(
          519,
          (i) => 0.5 * math.sin(2 * math.pi * 125 * i / 24000 + phase),
        ),
      );
      amplitudes.add(sampleSpectrum(pcm, 24000)![0]);
    }
    expect(
      amplitudes.reduce(math.max) - amplitudes.reduce(math.min),
      lessThan(15),
    );
    expect(sampleSpectrum(Float32List(519), 48000), isNull);
  });
  test('malformed spectra are refused', () {
    expect(validateSpectrum(List.filled(32, 0)), hasLength(32));
    expect(validateSpectrum(List.filled(31, 0)), isNull);
    expect(validateSpectrum(List.filled(32, 256)), isNull);
  });
}
