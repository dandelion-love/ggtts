import 'dart:typed_data';

/// One read: mono float samples and their rate.
class Pcm {
  Pcm(this.samples, this.rate);
  final Float32List samples;
  final int rate;
  double get seconds => samples.length / rate;
}
