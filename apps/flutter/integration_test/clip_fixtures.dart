// Clips the clip-import flow makes from its own saved read (#1259): the read's
// PCM as a WAV, and as a variable-blocksize FLAC. Pure functions,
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

/// [pcm] as a variable-blocksize FLAC, the form soundfile (libsndfile) writes
/// and Android's MediaPlayer refuses on a Galaxy Z Fold3 (#1257): frame
/// headers carry sample numbers (sync FFF9), STREAMINFO declares a minimum
/// block size of 16 and leaves the frame sizes and MD5 unknown (0). Verbatim
/// subframes, 4096-sample blocks and a shorter last one.
Uint8List variableBlockFlac(int rate, Int16List pcm) {
  final out = BytesBuilder();
  out.add('fLaC'.codeUnits);
  final info = ByteData(38)
    ..setUint8(0, 0x80) // last metadata block, STREAMINFO
    ..setUint8(3, 34)
    ..setUint16(4, 16)
    ..setUint16(6, 4096);
  // frame sizes (bytes 8..13) and MD5 (22..37) stay 0
  final packed =
      (rate << 44) | (0 << 41) | (15 << 36) | (pcm.length & 0xfffffffff);
  for (var i = 0; i < 8; i++) {
    info.setUint8(14 + i, (packed >> (56 - 8 * i)) & 0xff);
  }
  out.add(info.buffer.asUint8List());
  for (var start = 0; start < pcm.length; start += 4096) {
    final count = pcm.length - start < 4096 ? pcm.length - start : 4096;
    final frame = BytesBuilder()
      ..add([0xff, 0xf9, count == 4096 ? 0xc0 : 0x70, 0x08])
      ..add(_codedNumber(start));
    if (count != 4096) frame.add([(count - 1) >> 8, (count - 1) & 0xff]);
    frame.addByte(_crc8(frame.toBytes()));
    frame.addByte(0x02); // verbatim subframe, no wasted bits
    for (var i = 0; i < count; i++) {
      final v = pcm[start + i] & 0xffff;
      frame.add([v >> 8, v & 0xff]);
    }
    final crc = _crc16(frame.toBytes());
    frame.add([crc >> 8, crc & 0xff]);
    out.add(frame.toBytes());
  }
  return out.toBytes();
}

/// FLAC's UTF-8-style coding of a frame's first sample number.
List<int> _codedNumber(int v) {
  if (v < 0x80) return [v];
  final bytes = v < 0x800
      ? 2
      : v < 0x10000
      ? 3
      : v < 0x200000
      ? 4
      : v < 0x4000000
      ? 5
      : v < 0x80000000
      ? 6
      : 7;
  final out = List<int>.filled(bytes, 0);
  for (var i = bytes - 1; i > 0; i--, v >>= 6) {
    out[i] = 0x80 | (v & 0x3f);
  }
  out[0] = bytes == 7 ? 0xfe : ((0xff00 >> bytes) & 0xff) | v;
  return out;
}

int _crc8(List<int> data) {
  var crc = 0;
  for (final b in data) {
    crc ^= b;
    for (var i = 0; i < 8; i++) {
      crc = (crc & 0x80) != 0 ? ((crc << 1) ^ 0x07) & 0xff : (crc << 1) & 0xff;
    }
  }
  return crc;
}

int _crc16(List<int> data) {
  var crc = 0;
  for (final b in data) {
    crc ^= b << 8;
    for (var i = 0; i < 8; i++) {
      crc = (crc & 0x8000) != 0
          ? ((crc << 1) ^ 0x8005) & 0xffff
          : (crc << 1) & 0xffff;
    }
  }
  return crc;
}
