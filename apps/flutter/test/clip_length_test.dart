import 'dart:io';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/voice_reference_store.dart';

/// A FLAC with only its marker and STREAMINFO, declaring [samples] at [rate]:
/// enough for the header reader, and a file Android's MediaPlayer refuses.
Uint8List flacHeader(int rate, int samples) {
  final b = ByteData(42);
  b.setUint32(0, 0x664c6143); // fLaC
  b.setUint32(4, 0x80000022); // last block, STREAMINFO, 34 bytes
  b.setUint16(8, 4096);
  b.setUint16(10, 4096);
  // Bytes 18..21: sample rate (20 bits), channels-1 (3), bits-1 (5), and the
  // top 4 bits of the 36-bit sample count; 22..25: its low 32 bits.
  b.setUint32(18, (rate << 12) | (0 << 9) | (15 << 4) | (samples >> 32));
  b.setUint32(22, samples & 0xffffffff);
  return b.buffer.asUint8List();
}

Uint8List wav(int rate, int dataBytes, {int? declared}) {
  final b = ByteData(44 + dataBytes);
  void tag(int at, String s) {
    for (var i = 0; i < 4; i++) {
      b.setUint8(at + i, s.codeUnitAt(i));
    }
  }

  tag(0, 'RIFF');
  b.setUint32(4, 36 + dataBytes, Endian.little);
  tag(8, 'WAVE');
  tag(12, 'fmt ');
  b.setUint32(16, 16, Endian.little);
  b.setUint16(20, 1, Endian.little);
  b.setUint16(22, 1, Endian.little);
  b.setUint32(24, rate, Endian.little);
  b.setUint32(28, rate * 2, Endian.little);
  b.setUint16(32, 2, Endian.little);
  b.setUint16(34, 16, Endian.little);
  tag(36, 'data');
  b.setUint32(40, declared ?? dataBytes, Endian.little);
  return b.buffer.asUint8List();
}

void main() {
  late Directory dir;
  setUp(() => dir = Directory.systemTemp.createTempSync('ggtts-1257-'));
  tearDown(() => dir.deleteSync(recursive: true));

  String write(String name, List<int> bytes) =>
      (File('${dir.path}/$name')..writeAsBytesSync(bytes)).path;

  Future<Duration?> refusingPlayer() async =>
      throw StateError('MEDIA_ERROR_UNKNOWN');

  test('a FLAC is measured from its header, without the player', () async {
    final path = write('clip.flac', flacHeader(24000, 24000 * 5));
    expect(await clipLength(path, refusingPlayer), const Duration(seconds: 5));
  });

  test('a WAV is measured from its header, without the player', () async {
    final path = write('clip.wav', wav(24000, 24000 * 2 * 3));
    expect(await clipLength(path, refusingPlayer), const Duration(seconds: 3));
  });

  test('a streamed WAV with an unset size counts the data present', () async {
    final path = write(
      'take.wav',
      wav(16000, 16000 * 2 * 2, declared: 0xffffffff),
    );
    expect(await clipLength(path, refusingPlayer), const Duration(seconds: 2));
  });

  test('a cut-short FLAC or WAV is refused by name', () async {
    final flac = write('cut.flac', flacHeader(24000, 1000).sublist(0, 20));
    final wave = write('cut.wav', wav(24000, 100).sublist(0, 30));
    await expectLater(
      clipLength(flac, refusingPlayer),
      throwsA(
        isA<FormatException>().having(
          (e) => e.message,
          'message',
          'invalid:flac',
        ),
      ),
    );
    await expectLater(
      clipLength(wave, refusingPlayer),
      throwsA(
        isA<FormatException>().having(
          (e) => e.message,
          'message',
          'invalid:wav',
        ),
      ),
    );
  });

  test('an M4A or MP3 is still measured by the player', () async {
    final path = write('clip.m4a', [0, 1, 2]);
    expect(
      await clipLength(path, () async => const Duration(seconds: 4)),
      const Duration(seconds: 4),
    );
    await expectLater(
      clipLength(path, () async => null),
      throwsA(isA<FormatException>()),
    );
  });
}
