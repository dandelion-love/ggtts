// Clips the clip-import flow makes from its own saved read (#1259): the read's
// PCM as a WAV, and the read's FLAC with unknown frame sizes. Pure functions,
// so test/clip_fixtures_test.dart checks them on the host.
import 'dart:typed_data';

/// The 16-bit mono PCM and sample rate of a FLAC the reader saved. The
/// reader's FlacWriter writes fixed 4096-sample blocks of verbatim
/// subframes, so this reads exactly that layout and refuses anything else.
({int rate, Int16List pcm}) savedFlacPcm(Uint8List b) {
  if (b.length < 42 || String.fromCharCodes(b.sublist(0, 4)) != 'fLaC') {
    throw const FormatException('not a FLAC');
  }
  final rate = (b[18] << 12) | (b[19] << 4) | (b[20] >> 4);
  final total =
      ((b[21] & 0x0f) << 32) |
      (b[22] << 24) |
      (b[23] << 16) |
      (b[24] << 8) |
      b[25];
  final pcm = Int16List(total);
  var at = 42, n = 0;
  while (n < total) {
    if (b[at] != 0xff || (b[at + 1] & 0xfc) != 0xf8) {
      throw FormatException('no frame sync at $at');
    }
    final code = b[at + 2] >> 4;
    at += 4;
    final lead = b[at];
    final extra = lead < 0x80
        ? 0
        : lead < 0xe0
        ? 1
        : lead < 0xf0
        ? 2
        : lead < 0xf8
        ? 3
        : lead < 0xfc
        ? 4
        : 5;
    at += 1 + extra;
    final count = code == 12
        ? 4096
        : code == 7
        ? ((b[at] << 8) | b[at + 1]) + 1
        : throw FormatException('block size code $code');
    if (code == 7) at += 2;
    at += 1; // header CRC-8
    if (b[at] != 2) throw FormatException('subframe ${b[at]} is not verbatim');
    at += 1;
    for (var i = 0; i < count; i++, at += 2) {
      pcm[n++] = ((b[at] << 8) | b[at + 1]).toSigned(16);
    }
    at += 2; // frame CRC-16
  }
  return (rate: rate, pcm: pcm);
}

/// A 16-bit mono WAV of [pcm].
Uint8List wavOf(int rate, Int16List pcm) {
  final data = pcm.length * 2;
  final out = ByteData(44 + data);
  void tag(int at, String s) {
    for (var i = 0; i < 4; i++) {
      out.setUint8(at + i, s.codeUnitAt(i));
    }
  }

  tag(0, 'RIFF');
  out.setUint32(4, 36 + data, Endian.little);
  tag(8, 'WAVE');
  tag(12, 'fmt ');
  out
    ..setUint32(16, 16, Endian.little)
    ..setUint16(20, 1, Endian.little)
    ..setUint16(22, 1, Endian.little)
    ..setUint32(24, rate, Endian.little)
    ..setUint32(28, rate * 2, Endian.little)
    ..setUint16(32, 2, Endian.little)
    ..setUint16(34, 16, Endian.little);
  tag(36, 'data');
  out.setUint32(40, data, Endian.little);
  for (var i = 0; i < pcm.length; i++) {
    out.setInt16(44 + 2 * i, pcm[i], Endian.little);
  }
  return out.buffer.asUint8List();
}

/// [flac] with its STREAMINFO frame-size bounds unknown (0), as many encoders
/// write them and as Android's MediaPlayer refuses (#1257).
Uint8List unknownFrameSizes(Uint8List flac) =>
    Uint8List.fromList(flac)..fillRange(12, 18, 0);
