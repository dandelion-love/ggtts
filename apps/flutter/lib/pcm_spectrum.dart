import 'dart:math' as math;
import 'dart:typed_data';

/// Eight sparse windows, four fixed-frequency projections. This is not F0,
/// a continuous spectrogram, or a measurement of device playback.
const spectrumFrequencies = <int>[125, 500, 2000, 4000];
const spectrumWindows = 8;
const spectrumWindowSamples = 512;
final _window = List<double>.generate(
  spectrumWindowSamples,
  (i) => 0.5 - 0.5 * math.cos(2 * math.pi * i / (spectrumWindowSamples - 1)),
  growable: false,
);

List<int>? sampleSpectrum(Float32List samples, int rate) {
  if (rate <= 0 ||
      samples.length < spectrumWindowSamples + spectrumWindows - 1 ||
      rate <= 8000 ||
      rate > 32000)
    return null;
  final result = <int>[];
  for (var window = 0; window < spectrumWindows; window++) {
    final start =
        (samples.length - spectrumWindowSamples) *
        window ~/
        (spectrumWindows - 1);
    for (final frequency in spectrumFrequencies) {
      final omega = 2 * math.pi * frequency / rate;
      final cosStep = math.cos(omega), sinStep = math.sin(omega);
      var cosine = 1.0, sine = 0.0;
      var real = 0.0, imaginary = 0.0;
      for (var i = 0; i < spectrumWindowSamples; i++) {
        final sample = samples[start + i];
        if (!sample.isFinite) return null;
        final value = sample * _window[i];
        real += value * cosine;
        imaginary -= value * sine;
        final nextCosine = cosine * cosStep - sine * sinStep;
        sine = sine * cosStep + cosine * sinStep;
        cosine = nextCosine;
      }
      final amplitude =
          math.sqrt(real * real + imaginary * imaginary) *
          4 /
          spectrumWindowSamples;
      // Fixed -80 to 0 dB relative to a full-scale sinusoid; silence and
      // energy below the floor are black. Never normalize per piece.
      final db = amplitude > 0 ? 20 * math.log(amplitude) / math.ln10 : -80.0;
      result.add(((db + 80) * 255 / 80).round().clamp(0, 255));
    }
  }
  return result;
}
