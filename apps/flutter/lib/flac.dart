// Incremental mono 16-bit FLAC with verbatim subframes. Buffers at most one
// 4096-sample block.
//
// Android's MediaPlayer plays only part of what FLAC allows (#862, measured
// on a Galaxy Z Fold5, Android 17): it refuses a variable-block stream, and a
// fixed-block one whose STREAMINFO leaves the frame-size bounds unknown (0).
// So the stream uses the fixed-block strategy (every frame 4096 samples but
// the last, frames numbered by index) and finish() records the frame sizes.
import 'dart:io';
import 'dart:math' as math;
import 'dart:typed_data';

import 'ggtts.dart';

/// Read the declared duration of a finalized native FLAC without a decoder.
Future<Duration?> readFlacDuration(File file) async {
  try {
    if (await FileSystemEntity.type(file.path, followLinks: false) !=
        FileSystemEntityType.file) {
      return null;
    }
    final input = await file.open();
    try {
      // The marker and mandatory first metadata block (STREAMINFO).
      final bytes = await input.read(42);
      if (bytes.length != 42) return null;
      final header = ByteData.sublistView(bytes);
      if (header.getUint32(0) != 0x664c6143 ||
          header.getUint32(4) & 0x7fffffff != 34) {
        return null;
      }
      // Sample rate is the first 20 bits, sample count the last 36 bits.
      final upper = header.getUint32(18);
      final rate = upper >> 12;
      final samples = ((upper & 0xf) << 32) | header.getUint32(22);
      if (rate == 0 || samples == 0) return null;
      return Duration(
        microseconds: samples * Duration.microsecondsPerSecond ~/ rate,
      );
    } finally {
      await input.close();
    }
  } on FileSystemException {
    // The staged file may already have moved or been removed.
    return null;
  }
}

class FlacWriter {
  FlacWriter(File file) : _file = file.openSync(mode: FileMode.write);
  final RandomAccessFile _file;
  final Int16List _buffer = Int16List(4096);
  int _buffered = 0, _total = 0;
  int _minFrame = 0, _maxFrame = 0;
  int? _rate;
  bool _closed = false;

  /// Synchronous: safe to call from the synchronous native piece callback.
  void append(Pcm pcm) {
    if (_closed) throw StateError('FLAC writer is closed');
    if (pcm.rate <= 0 || pcm.rate >= (1 << 20)) {
      throw ArgumentError('invalid FLAC sample rate');
    }
    if (_rate != null && _rate != pcm.rate) {
      throw ArgumentError('sample rate changed');
    }
    if (_total + pcm.samples.length >= (1 << 36)) {
      throw ArgumentError('too many samples');
    }
    for (final x in pcm.samples) {
      if (!x.isFinite) throw ArgumentError('non-finite PCM sample');
    }
    final samples = Int16List(pcm.samples.length);
    for (var i = 0; i < samples.length; i++) {
      samples[i] = (pcm.samples[i].clamp(-1.0, 1.0) * 32767).round();
    }
    _append16(samples, pcm.rate);
  }

  /// Appends 16-bit samples as they are, with no scaling: the rewrite of an
  /// older stream ([upgradeFlacLayout]) keeps every sample identical.
  void appendPcm16(Int16List samples, int rate) {
    if (_closed) throw StateError('FLAC writer is closed');
    if (rate <= 0 || rate >= (1 << 20)) {
      throw ArgumentError('invalid FLAC sample rate');
    }
    if (_rate != null && _rate != rate) {
      throw ArgumentError('sample rate changed');
    }
    if (_total + samples.length >= (1 << 36)) {
      throw ArgumentError('too many samples');
    }
    _append16(samples, rate);
  }

  void _append16(Int16List samples, int rate) {
    if (_rate == null) {
      _rate = rate;
      _file.writeFromSync([0x66, 0x4c, 0x61, 0x43]);
      final info = _Bits()
        ..put(1, 1)
        ..put(0, 7)
        ..put(34, 24)
        ..put(4096, 16)
        ..put(4096, 16)
        ..put(0, 24)
        ..put(0, 24)
        ..put(rate, 20)
        ..put(0, 3)
        ..put(15, 5)
        ..put(0, 36)
        ..put(0, 64)
        ..put(0, 64);
      _file.writeFromSync(info.take());
    }
    var at = 0;
    while (at < samples.length) {
      final n = math.min(4096 - _buffered, samples.length - at);
      _buffer.setRange(_buffered, _buffered + n, samples, at);
      _buffered += n;
      _total += n;
      at += n;
      if (_buffered == 4096) _writeFrame();
    }
  }

  void _writeFrame() {
    final count = _buffered;
    final header = _Bits()
      ..put(0x3ffe, 14)
      ..put(0, 1)
      ..put(0, 1)
      ..put(count == 4096 ? 12 : 7, 4)
      ..put(0, 4)
      ..put(0, 4)
      ..put(4, 3)
      ..put(0, 1);
    final frame = BytesBuilder(copy: false)
      ..add(header.take())
      ..add(_utf8Number((_total - count) ~/ 4096));
    if (count != 4096) frame.add([(count - 1) >> 8, (count - 1) & 255]);
    frame.add([_crc(frame.toBytes(), 8, 0x07), 2]);
    for (var i = 0; i < count; i++) {
      final value = _buffer[i];
      frame.add([(value >> 8) & 255, value & 255]);
    }
    final sum = _crc(frame.toBytes(), 16, 0x8005);
    frame.add([sum >> 8, sum & 255]);
    final size = frame.length;
    _minFrame = _minFrame == 0 ? size : math.min(_minFrame, size);
    _maxFrame = math.max(_maxFrame, size);
    _file.writeFromSync(frame.takeBytes());
    _buffered = 0;
  }

  /// Finish stream info and close. Empty reads are not valid saved audio.
  void finish() {
    if (_closed) throw StateError('FLAC writer is closed');
    if (_rate == null || _total == 0) throw StateError('no audio was rendered');
    if (_buffered > 0) _writeFrame();
    // A fixed-block stream advertises its block size as both bounds. A read
    // shorter than one block is a single frame of that length (at least 16,
    // FLAC's smallest bound; the last block may be shorter).
    final block = _total >= 4096 ? 4096 : math.max(_total, 16);
    final blockSizes = _Bits()
      ..put(block, 16)
      ..put(block, 16)
      ..put(_minFrame, 24)
      ..put(_maxFrame, 24);
    _file.setPositionSync(8);
    _file.writeFromSync(blockSizes.take());
    final summary = _Bits()
      ..put(_rate!, 20)
      ..put(0, 3)
      ..put(15, 5)
      ..put(_total, 36);
    _file.setPositionSync(18);
    _file.writeFromSync(summary.take());
    _file.flushSync();
    _file.closeSync();
    _closed = true;
  }

  void close() {
    if (!_closed) {
      _file.closeSync();
      _closed = true;
    }
  }
}

/// Reads a [FlacWriter] stream while it is still being written (#1396),
/// through its own read-only handle; the writer keeps its own.
///
/// Only whole frames are read. The writer writes each frame in one call, so a
/// frame is whole once the file reaches its end; every frame but the last is
/// 4096 samples, so its offset follows from its index with no seek table. The
/// last frame may be shorter, and is written only by [FlacWriter.finish],
/// which also records the total in STREAMINFO: that total is what says a
/// short frame belongs to the stream. Every frame read is checked against
/// its CRC-16, so a read never returns bytes the writer has not finished.
class GrowingFlacReader {
  GrowingFlacReader(File file) : _file = file.openSync();
  final RandomAccessFile _file;
  int? _rate;
  int _frames = 0, _samples = 0;
  bool _ended = false;

  static const _infoEnd = 42, _block = 4096;

  /// Sample rate, once the writer has written its header; else null.
  int? get rate {
    if (_rate == null) available;
    return _rate;
  }

  /// Whether the writer has finished: [available] is then the whole read.
  bool get finished => _ended;

  /// Samples on file in whole frames, counted from the start of the read.
  int get available {
    if (_ended) return _samples;
    final length = _file.lengthSync();
    if (_rate == null) {
      if (length < _infoEnd) return 0;
      final info = _readAt(0, _infoEnd);
      final head = ByteData.sublistView(info);
      if (head.getUint32(0) != 0x664c6143 ||
          head.getUint32(4) & 0x7fffffff != 34) {
        throw const FormatException('not a ggtts FLAC stream');
      }
      _rate = head.getUint32(18) >> 12;
    }
    while (_frameOffset(_frames + 1) <= length) {
      _frames++;
      _samples += _block;
    }
    // STREAMINFO's total is written by finish() alone.
    final total = _total();
    if (total > 0) {
      final rest = total - _samples;
      if (rest < 0 || rest >= _block) {
        throw const FormatException('FLAC total does not match its frames');
      }
      if (rest > 0) {
        if (_frameOffset(_frames) + _frameSize(_frames, rest) > length) {
          return _samples;
        }
        _frames++;
        _samples += rest;
      }
      _ended = true;
    }
    return _samples;
  }

  /// Up to [count] samples from sample [from], never past [available].
  Int16List read(int from, int count) {
    if (from < 0 || count < 0) throw RangeError('negative read');
    final end = math.min(from + count, available);
    if (from >= end) return Int16List(0);
    final out = Int16List(end - from);
    var at = from;
    while (at < end) {
      final frame = at ~/ _block;
      final frameCount = math.min(_block, _samples - frame * _block);
      final size = _frameSize(frame, frameCount);
      final bytes = _readAt(_frameOffset(frame), size);
      final sum = _crc(Uint8List.sublistView(bytes, 0, size - 2), 16, 0x8005);
      if (sum != (bytes[size - 2] << 8 | bytes[size - 1])) {
        throw const FormatException('FLAC frame fails its CRC');
      }
      final data = ByteData.sublistView(bytes, size - 2 - 2 * frameCount);
      final first = at - frame * _block;
      final last = math.min(frameCount, end - frame * _block);
      for (var i = first; i < last; i++) {
        out[at - from + i - first] = data.getInt16(2 * i);
      }
      at = frame * _block + last;
    }
    return out;
  }

  void close() => _file.closeSync();

  int _total() {
    final info = ByteData.sublistView(_readAt(18, 8));
    return ((info.getUint32(0) & 0xf) << 32) | info.getUint32(4);
  }

  Uint8List _readAt(int position, int count) {
    _file.setPositionSync(position);
    final bytes = _file.readSync(count);
    if (bytes.length != count) throw StateError('FLAC file shrank');
    return bytes;
  }

  /// Header, frame index, block size if short, CRC-8, subframe header,
  /// samples and CRC-16, as [FlacWriter] writes them.
  static int _frameSize(int frame, int count) =>
      4 +
      _utf8Number(frame).length +
      (count == _block ? 0 : 2) +
      2 +
      2 * count +
      2;

  /// Offset of whole frame [frame]: each full frame is 8200 bytes plus its
  /// index's UTF-8 width.
  static int _frameOffset(int frame) {
    var widths = 0, low = 0;
    for (var width = 1; low < frame; width++) {
      final high = width == 1 ? 0x80 : 1 << (5 * width + 1);
      widths += (math.min(frame, high) - low) * width;
      low = high;
    }
    return _infoEnd + 8200 * frame + widths;
  }
}

/// What [upgradeFlacLayout] did with a file.
enum FlacUpgrade {
  /// Rewritten in the current layout, samples unchanged.
  upgraded,

  /// Already in the current layout; left alone.
  current,

  /// Not this writer's verbatim stream (or not a file); left alone.
  foreign,
}

/// Rewrites a FLAC written by an earlier [FlacWriter] in the layout Android's
/// MediaPlayer plays (#895): fixed 4096-sample blocks, frames numbered by
/// index, and the frame-size bounds recorded in STREAMINFO. Earlier writers
/// used a variable-block stream, or left the frame-size bounds at 0.
///
/// Only this writer's own stream is touched: mono, 16-bit, one STREAMINFO
/// block, every frame a verbatim subframe whose CRC-8 and CRC-16 check, its
/// numbering consistent and its sample count matching STREAMINFO. Anything
/// else is [FlacUpgrade.foreign] and left as it is.
///
/// The rewrite goes to a temporary file beside [file] and is renamed over it,
/// so an interrupted rewrite leaves the original intact and can run again.
Future<FlacUpgrade> upgradeFlacLayout(File file) async {
  try {
    if (await FileSystemEntity.type(file.path, followLinks: false) !=
        FileSystemEntityType.file) {
      return FlacUpgrade.foreign;
    }
    final bytes = await file.readAsBytes();
    final stream = _parseWriterStream(bytes);
    if (stream == null) return FlacUpgrade.foreign;
    if (stream.current) return FlacUpgrade.current;
    final temporary = File('${file.path}.upgrade');
    final writer = FlacWriter(temporary);
    try {
      writer.appendPcm16(stream.samples, stream.rate);
      writer.finish();
    } catch (_) {
      writer.close();
      if (await temporary.exists()) await temporary.delete();
      rethrow;
    }
    await temporary.rename(file.path);
    return FlacUpgrade.upgraded;
  } on FileSystemException {
    return FlacUpgrade.foreign;
  }
}

/// Whether [file]'s header looks like a pre-fix [FlacWriter] stream: mono
/// 16-bit with one STREAMINFO block, and either variable blocks or no
/// frame-size bounds. Reads 46 bytes; [upgradeFlacLayout] checks the rest.
Future<bool> flacLayoutMayNeedUpgrade(File file) async {
  try {
    if (await FileSystemEntity.type(file.path, followLinks: false) !=
        FileSystemEntityType.file) {
      return false;
    }
    final input = await file.open();
    final Uint8List bytes;
    try {
      bytes = await input.read(46);
    } finally {
      await input.close();
    }
    if (bytes.length != 46) return false;
    final head = ByteData.sublistView(bytes);
    if (head.getUint32(0) != 0x664c6143 || head.getUint32(4) != 0x80000022) {
      return false;
    }
    final upper = head.getUint32(18);
    if ((upper >> 9) & 7 != 0 || (upper >> 4) & 31 != 15) return false;
    if (bytes[42] != 0xff || (bytes[43] & 0xfe) != 0xf8) return false;
    final variable = bytes[43] & 1 == 1;
    final noFrameSizes =
        head.getUint32(12) >> 8 == 0 || head.getUint32(15) >> 8 == 0;
    return variable || noFrameSizes;
  } on FileSystemException {
    return false;
  }
}

typedef _WriterStream = ({int rate, Int16List samples, bool current});

/// Decodes a stream from any version of [FlacWriter], or returns null.
_WriterStream? _parseWriterStream(Uint8List bytes) {
  if (bytes.length < 42 + 8) return null;
  final head = ByteData.sublistView(bytes);
  // "fLaC", then STREAMINFO as the last (only) metadata block, 34 bytes.
  if (head.getUint32(0) != 0x664c6143 || head.getUint32(4) != 0x80000022) {
    return null;
  }
  final minFrameSize = head.getUint32(12) >> 8;
  final maxFrameSize = head.getUint32(15) >> 8;
  final upper = head.getUint32(18);
  final rate = upper >> 12;
  final channels = ((upper >> 9) & 7) + 1;
  final bits = ((upper >> 4) & 31) + 1;
  final total = ((upper & 0xf) << 32) | head.getUint32(22);
  if (rate == 0 || channels != 1 || bits != 16 || total == 0) return null;
  final samples = Int16List(total);
  var offset = 42, decoded = 0, index = 0;
  bool? variable;
  while (decoded < total) {
    if (offset + 6 > bytes.length) return null;
    final start = offset;
    // Sync, reserved 0, blocking strategy.
    if (bytes[offset] != 0xff || (bytes[offset + 1] & 0xfe) != 0xf8) {
      return null;
    }
    final isVariable = (bytes[offset + 1] & 1) == 1;
    if (variable != null && variable != isVariable) return null;
    variable = isVariable;
    final sizeCode = bytes[offset + 2] >> 4;
    // Rate from STREAMINFO (0), mono (0), 16-bit (4), reserved 0.
    if ((bytes[offset + 2] & 0xf) != 0 || bytes[offset + 3] != 0x08) {
      return null;
    }
    offset += 4;
    final number = _readUtf8Number(bytes, offset);
    if (number == null) return null;
    offset += number.$2;
    int count;
    if (sizeCode == 12) {
      count = 4096;
    } else if (sizeCode == 7) {
      if (offset + 2 > bytes.length) return null;
      count = ((bytes[offset] << 8) | bytes[offset + 1]) + 1;
      offset += 2;
    } else {
      return null;
    }
    // Only the last frame may be shorter than a full block.
    if (count != 4096 && decoded + count != total) return null;
    if (count > total - decoded) return null;
    if (number.$1 != (isVariable ? decoded : index)) return null;
    if (offset + 2 + count * 2 + 2 > bytes.length) return null;
    if (_crc(bytes.sublist(start, offset), 8, 0x07) != bytes[offset]) {
      return null;
    }
    offset++;
    // A verbatim subframe, no wasted bits.
    if (bytes[offset] != 0x02) return null;
    offset++;
    for (var i = 0; i < count; i++) {
      samples[decoded + i] = head.getInt16(offset + i * 2);
    }
    offset += count * 2;
    final sum = (bytes[offset] << 8) | bytes[offset + 1];
    if (_crc(bytes.sublist(start, offset), 16, 0x8005) != sum) return null;
    offset += 2;
    decoded += count;
    index++;
  }
  if (offset != bytes.length) return null;
  final block = total >= 4096 ? 4096 : math.max(total, 16);
  final current =
      variable == false &&
      minFrameSize != 0 &&
      maxFrameSize != 0 &&
      head.getUint16(8) == block &&
      head.getUint16(10) == block;
  return (rate: rate, samples: samples, current: current);
}

(int, int)? _readUtf8Number(Uint8List bytes, int at) {
  if (at >= bytes.length) return null;
  final lead = bytes[at];
  if (lead < 0x80) return (lead, 1);
  var width = 0;
  while (width < 8 && (lead & (0x80 >> width)) != 0) {
    width++;
  }
  if (width < 2 || width > 7 || at + width > bytes.length) return null;
  var value = lead & (0x7f >> width);
  for (var i = 1; i < width; i++) {
    final b = bytes[at + i];
    if (b & 0xc0 != 0x80) return null;
    value = (value << 6) | (b & 0x3f);
  }
  return (value, width);
}

int _crc(List<int> bytes, int bits, int polynomial) {
  final mask = (1 << bits) - 1, high = 1 << (bits - 1);
  var crc = 0;
  for (final byte in bytes) {
    crc ^= byte << (bits - 8);
    for (var i = 0; i < 8; i++) {
      crc = ((crc << 1) ^ ((crc & high) != 0 ? polynomial : 0)) & mask;
    }
  }
  return crc;
}

List<int> _utf8Number(int number) {
  if (number < 0x80) return [number];
  var n = 2;
  while (n < 7 && number >= (1 << (5 * n + 1))) {
    n++;
  }
  final out = List<int>.filled(n, 0);
  var rest = number;
  for (var i = n - 1; i > 0; i--) {
    out[i] = 0x80 | (rest & 0x3f);
    rest >>= 6;
  }
  out[0] = ((0xff00 >> n) | rest) & 255;
  return out;
}

class _Bits {
  final _out = BytesBuilder(copy: false);
  int _acc = 0, _count = 0;
  void put(int value, int bits) {
    for (var i = bits - 1; i >= 0; i--) {
      _acc = (_acc << 1) | ((value >> i) & 1);
      if (++_count == 8) {
        _out.add([_acc]);
        _acc = 0;
        _count = 0;
      }
    }
  }

  Uint8List take() {
    if (_count != 0) throw StateError('FLAC field is not byte aligned');
    return _out.takeBytes();
  }
}
