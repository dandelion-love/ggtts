import 'dart:io';
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/flac.dart';
import 'package:ggtts_app/ggtts.dart';

import '../integration_test/clip_fixtures.dart';

void main() {
  late Directory dir;
  setUp(() => dir = Directory.systemTemp.createTempSync('ggtts-clip-'));
  tearDown(() {
    try {
      dir.deleteSync(recursive: true);
    } catch (_) {}
  });

  // A saved read's FLAC, as the reader writes it: more than one block, and a
  // short last one.
  Future<(File, Float32List)> savedRead() async {
    final samples = Float32List(4096 * 2 + 1000);
    for (var i = 0; i < samples.length; i++) {
      samples[i] = 0.5 * math.sin(i / 7);
    }
    final file = File('${dir.path}/audio.flac');
    final w = FlacWriter(file)
      ..append(Pcm(samples.sublist(0, 5000), 24000))
      ..append(Pcm(samples.sublist(5000), 24000));
    w.finish();
    return (file, samples);
  }

  test('the saved FLAC decodes to its PCM, and the WAV holds it', () async {
    final (file, samples) = await savedRead();
    final got = savedFlacPcm(await file.readAsBytes());
    expect(got.rate, 24000);
    expect(got.pcm.length, samples.length);
    for (var i = 0; i < samples.length; i++) {
      expect(got.pcm[i], (samples[i] * 32767).round(), reason: 'sample $i');
    }
    final wav = ByteData.sublistView(wavOf(got.rate, got.pcm));
    expect(String.fromCharCodes(wav.buffer.asUint8List(0, 4)), 'RIFF');
    expect(wav.getUint32(24, Endian.little), 24000);
    expect(wav.getUint32(40, Endian.little), samples.length * 2);
    expect(wav.lengthInBytes, 44 + samples.length * 2);
    for (var i = 0; i < samples.length; i += 997) {
      expect(wav.getInt16(44 + 2 * i, Endian.little), got.pcm[i]);
    }
  });

  test(
    'the FLAC clip keeps its audio and states unknown frame sizes',
    () async {
      final (file, samples) = await savedRead();
      final bytes = await file.readAsBytes();
      expect(bytes.sublist(12, 18).any((b) => b != 0), isTrue);
      final clip = unknownFrameSizes(bytes);
      expect(clip.sublist(12, 18), everyElement(0));
      expect(savedFlacPcm(clip).pcm.length, samples.length);
      final out = File('${dir.path}/clip.flac')..writeAsBytesSync(clip);
      expect(
        (await readFlacDuration(out))!.inMilliseconds,
        (samples.length * 1000 / 24000).floor(),
      );
    },
  );

  test('anything but the reader\'s own FLAC is refused', () {
    expect(() => savedFlacPcm(Uint8List(64)), throwsFormatException);
  });
}
