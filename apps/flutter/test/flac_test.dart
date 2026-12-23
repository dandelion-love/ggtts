import 'dart:io';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';

import 'package:ggtts_app/flac.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/saved_reads.dart';

class _Decoded {
  const _Decoded(this.sampleStart, this.samples);
  final int sampleStart;
  final List<int> samples;
}

int _crc(List<int> bytes, int width, int polynomial) {
  final mask = (1 << width) - 1;
  final high = 1 << (width - 1);
  var crc = 0;
  for (final byte in bytes) {
    crc ^= byte << (width - 8);
    for (var i = 0; i < 8; i++) {
      crc = ((crc << 1) ^ ((crc & high) != 0 ? polynomial : 0)) & mask;
    }
  }
  return crc;
}

(int, int) _utf8Number(Uint8List bytes, int start) {
  final lead = bytes[start];
  if (lead < 0x80) return (lead, 1);
  var width = 0;
  while ((lead & (0x80 >> width)) != 0) {
    width++;
  }
  var value = lead & (0x7f >> width);
  for (var i = 1; i < width; i++) {
    value = (value << 6) | (bytes[start + i] & 0x3f);
  }
  return (value, width);
}

List<_Decoded> _decodeVerbatimFrames(Uint8List bytes) {
  expect(bytes.sublist(0, 8), [0x66, 0x4c, 0x61, 0x43, 0x80, 0, 0, 0x22]);
  final info = ByteData.sublistView(bytes, 8);
  final minBlock = info.getUint16(0, Endian.big);
  final maxBlock = info.getUint16(2, Endian.big);
  final packed = info.getUint64(10, Endian.big);
  final total = packed & ((1 << 36) - 1);
  final block = total >= 4096 ? 4096 : (total < 16 ? 16 : total);
  expect(maxBlock, block, reason: 'fixed-block streams state their block size');
  expect(minBlock, block);
  // Android's MediaPlayer needs the frame-size bounds (#862).
  final minFrame = (info.getUint32(4, Endian.big) >> 8);
  final maxFrame = (info.getUint32(7, Endian.big) >> 8);
  final frameSizes = <int>[];

  final frames = <_Decoded>[];
  var offset = 42;
  var samplesBefore = 0;
  while (samplesBefore < total) {
    final frameStart = offset;
    expect(bytes[offset], 0xff);
    expect((bytes[offset + 1] & 1), 0, reason: 'fixed-block strategy bit');
    final blockCode = (bytes[offset + 2] >> 4) & 0x0f;
    final (frameNumber, numberBytes) = _utf8Number(bytes, offset + 4);
    final sampleStart = frameNumber * 4096;
    offset += 4 + numberBytes;
    final count = switch (blockCode) {
      12 => 4096,
      7 => (() {
        final size = (bytes[offset] << 8) | bytes[offset + 1];
        offset += 2;
        return size + 1;
      })(),
      _ => fail('unexpected FLAC block size code $blockCode'),
    };
    expect(
      sampleStart,
      samplesBefore,
      reason: 'frame must name first sample position',
    );
    expect(count, total - samplesBefore < 4096 ? total - samplesBefore : 4096);
    final headerCrc = bytes[offset];
    expect(headerCrc, _crc(bytes.sublist(frameStart, offset), 8, 0x07));
    offset++;
    expect(bytes[offset], 2, reason: 'verbatim subframe header');
    offset++;
    final samples = <int>[];
    for (var i = 0; i < count; i++) {
      samples.add(
        ByteData.sublistView(bytes, offset, offset + 2).getInt16(0, Endian.big),
      );
      offset += 2;
    }
    final recordedCrc = (bytes[offset] << 8) | bytes[offset + 1];
    expect(recordedCrc, _crc(bytes.sublist(frameStart, offset), 16, 0x8005));
    offset += 2;
    frames.add(_Decoded(sampleStart, samples));
    frameSizes.add(offset - frameStart);
    samplesBefore += count;
  }
  expect(offset, bytes.length, reason: 'no trailing or missing frame data');
  expect(minFrame, frameSizes.reduce((a, b) => a < b ? a : b));
  expect(maxFrame, frameSizes.reduce((a, b) => a > b ? a : b));
  return frames;
}

/// The layouts earlier FlacWriter versions wrote, before the fix for
/// Android's MediaPlayer:
/// * `fixedNoSizes`: fixed blocks numbered by index, block bounds 4096/4096,
///   frame-size bounds 0 (the first writer);
/// * `variableLast`: variable blocks numbered by sample, block bounds
///   last-block/4096, frame-size bounds 0;
/// * `variable16`: variable blocks numbered by sample, block bounds 16/4096,
///   frame-size bounds 0 (the layout just before the fix).
enum _Old { fixedNoSizes, variableLast, variable16 }

List<int> _utf8Encode(int number) {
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

Uint8List _oldStream(List<int> samples, int rate, _Old layout) {
  final variable = layout != _Old.fixedNoSizes;
  final total = samples.length;
  final minBlock = switch (layout) {
    _Old.fixedNoSizes => 4096,
    _Old.variableLast => total % 4096 == 0 ? 4096 : total % 4096,
    _Old.variable16 => 16,
  };
  final out = BytesBuilder()..add([0x66, 0x4c, 0x61, 0x43, 0x80, 0, 0, 0x22]);
  final info = ByteData(34)
    ..setUint16(0, minBlock)
    ..setUint16(2, 4096);
  // Frame sizes (bytes 4..9) stay 0. Rate, mono, 16-bit, sample count.
  info.setUint32(10, (rate << 12) | (0 << 9) | (15 << 4) | (total >> 32));
  info.setUint32(14, total & 0xffffffff);
  out.add(info.buffer.asUint8List());
  for (var start = 0, index = 0; start < total; start += 4096, index++) {
    final count = total - start < 4096 ? total - start : 4096;
    final frame = BytesBuilder()
      ..add([
        0xff,
        variable ? 0xf9 : 0xf8,
        ((count == 4096 ? 12 : 7) << 4),
        0x08,
      ])
      ..add(_utf8Encode(variable ? start : index));
    if (count != 4096) frame.add([(count - 1) >> 8, (count - 1) & 255]);
    frame.add([_crc(frame.toBytes(), 8, 0x07), 2]);
    for (var i = 0; i < count; i++) {
      final v = samples[start + i];
      frame.add([(v >> 8) & 255, v & 255]);
    }
    final sum = _crc(frame.toBytes(), 16, 0x8005);
    frame.add([sum >> 8, sum & 255]);
    out.add(frame.toBytes());
  }
  return out.toBytes();
}

List<int> _pcm(int count) => List<int>.generate(
  count,
  (i) => i == 3 ? -32768 : ((i * 7919) % 65535) - 32767,
);

void main() {
  test(
    'reads finalized STREAMINFO duration and rejects unknown lengths',
    () async {
      final root = await Directory.systemTemp.createTemp(
        'ggtts-flac-duration-',
      );
      addTearDown(() => root.delete(recursive: true));
      final file = File('${root.path}/audio.flac');
      final writer = FlacWriter(file);
      writer.append(Pcm(Float32List(8016), 8000));
      writer.finish();
      expect(await readFlacDuration(file), const Duration(milliseconds: 1002));

      final bytes = await file.readAsBytes();
      await file.writeAsBytes(bytes.sublist(0, 41));
      expect(await readFlacDuration(file), isNull);

      final unknown = Uint8List.fromList(bytes);
      unknown[21] &= 0xf0;
      unknown.fillRange(22, 26, 0);
      await file.writeAsBytes(unknown);
      expect(await readFlacDuration(file), isNull);
    },
  );

  test(
    'short final frames use valid fixed-block bounds and preserve PCM',
    () async {
      final directory = await Directory.systemTemp.createTemp(
        'ggtts-flac-writer-',
      );
      addTearDown(() => directory.delete(recursive: true));
      for (final count in [1, 15, 16, 17, 4097, 4111, 23760]) {
        final file = File('${directory.path}/$count.flac');
        final pcm = Float32List.fromList(
          List<double>.generate(
            count,
            (i) => ((i * 37) % 20001 - 10000) / 12000.0,
          ),
        );
        final expected = pcm
            .map((sample) => (sample.clamp(-1.0, 1.0) * 32767).round())
            .toList();

        final writer = FlacWriter(file);
        final first = count ~/ 3;
        final second = (count * 2) ~/ 3;
        if (first > 0) {
          writer.append(
            Pcm(Float32List.fromList(pcm.sublist(0, first)), 24000),
          );
        }
        if (second > first) {
          writer.append(
            Pcm(Float32List.fromList(pcm.sublist(first, second)), 24000),
          );
        }
        if (count > second) {
          writer.append(Pcm(Float32List.fromList(pcm.sublist(second)), 24000));
        }
        writer.finish();

        final bytes = await file.readAsBytes();
        final frames = _decodeVerbatimFrames(bytes);
        expect(
          frames.map((frame) => frame.sampleStart).toList(),
          List<int>.generate((count + 4095) ~/ 4096, (i) => i * 4096),
          reason: 'frame-number headers for $count samples',
        );
        expect(
          frames.expand((frame) => frame.samples).toList(),
          expected,
          reason: 'PCM for $count samples',
        );
      }
    },
  );

  group('upgradeFlacLayout', () {
    late Directory dir;
    setUp(() => dir = Directory.systemTemp.createTempSync('ggtts-flac-up-'));
    tearDown(() => dir.deleteSync(recursive: true));

    test('rewrites every pre-fix layout with identical samples', () async {
      for (final layout in _Old.values) {
        for (final count in [1, 15, 16, 4096, 4097, 23760]) {
          final pcm = _pcm(count);
          final file = File('${dir.path}/${layout.name}-$count.flac')
            ..writeAsBytesSync(_oldStream(pcm, 24000, layout));
          expect(await flacLayoutMayNeedUpgrade(file), isTrue);
          expect(
            await upgradeFlacLayout(file),
            FlacUpgrade.upgraded,
            reason: '${layout.name} $count',
          );
          expect(await flacLayoutMayNeedUpgrade(file), isFalse);
          // The decoder asserts the new layout: fixed blocks, frame sizes.
          final frames = _decodeVerbatimFrames(file.readAsBytesSync());
          expect(
            frames.expand((f) => f.samples).toList(),
            pcm,
            reason: '${layout.name} $count samples',
          );
          expect(await readFlacDuration(file), isNotNull);
          expect(File('${file.path}.upgrade').existsSync(), isFalse);
          // A second pass finds it current and leaves the bytes alone.
          final after = file.readAsBytesSync();
          expect(await upgradeFlacLayout(file), FlacUpgrade.current);
          expect(file.readAsBytesSync(), after);
        }
      }
    });

    test('a file the current writer made is left alone', () async {
      final file = File('${dir.path}/new.flac');
      final writer = FlacWriter(file)
        ..append(Pcm(Float32List.fromList([0.1, -0.2, 0.3]), 24000))
        ..finish();
      expect(writer, isNotNull);
      final before = file.readAsBytesSync();
      expect(await upgradeFlacLayout(file), FlacUpgrade.current);
      expect(file.readAsBytesSync(), before);
    });

    test('a stream that is not this writer\'s is left alone', () async {
      final old = _oldStream(_pcm(5000), 24000, _Old.variable16);
      final cases = <String, Uint8List>{
        'not flac': Uint8List.fromList(List.filled(100, 7)),
        'bad crc': Uint8List.fromList(old)..[old.length - 1] ^= 1,
        'truncated': old.sublist(0, old.length - 10),
        'trailing bytes': Uint8List.fromList([...old, 0]),
        'stereo': Uint8List.fromList(old)..[20] |= 0x02,
      };
      for (final entry in cases.entries) {
        final file = File('${dir.path}/${entry.key}.flac')
          ..writeAsBytesSync(entry.value);
        expect(
          await upgradeFlacLayout(file),
          FlacUpgrade.foreign,
          reason: entry.key,
        );
        expect(file.readAsBytesSync(), entry.value, reason: entry.key);
      }
      expect(
        await upgradeFlacLayout(File('${dir.path}/absent.flac')),
        FlacUpgrade.foreign,
      );
    });

    test('an interrupted rewrite keeps the original and retries', () async {
      final pcm = _pcm(9000);
      final old = _oldStream(pcm, 24000, _Old.variableLast);
      final file = File('${dir.path}/audio.flac')..writeAsBytesSync(old);
      // The temporary path cannot be written: the rewrite fails part way.
      final blocker = Directory('${file.path}.upgrade')..createSync();
      expect(await upgradeFlacLayout(file), isNot(FlacUpgrade.upgraded));
      expect(file.readAsBytesSync(), old);
      blocker.deleteSync();
      // A stale temporary from an earlier attempt is simply overwritten.
      File('${file.path}.upgrade').writeAsBytesSync([1, 2, 3]);
      expect(await upgradeFlacLayout(file), FlacUpgrade.upgraded);
      expect(
        _decodeVerbatimFrames(file.readAsBytesSync())
            .expand((f) => f.samples)
            .toList(),
        pcm,
      );
    });

    test('the saved-reads store upgrades old reads once', () async {
      final library = SavedReads(dir);
      final pending = await library.begin(text: 'old', options: {});
      pending.append(Pcm(Float32List.fromList([0.25, -0.5]), 24000));
      final saved = await library.publish(pending.finish());
      final pcm = _pcm(5000);
      File(saved.audioPath)
          .writeAsBytesSync(_oldStream(pcm, 24000, _Old.variable16));
      expect(await library.upgradeAudioLayout(), 1);
      expect(
        _decodeVerbatimFrames(File(saved.audioPath).readAsBytesSync())
            .expand((f) => f.samples)
            .toList(),
        pcm,
      );
      expect(await library.upgradeAudioLayout(), 0);
    });
  });

  group('GrowingFlacReader (#1396)', () {
    late Directory dir;
    setUp(() => dir = Directory.systemTemp.createTempSync('ggtts-grow-'));
    tearDown(() => dir.deleteSync(recursive: true));

    Int16List ramp(int n, [int start = 0]) => Int16List.fromList([
      for (var i = 0; i < n; i++) (start + i) * 7 % 65536 - 32768,
    ]);

    test('reads a growing file up to its last whole frame, never past it', () {
      final file = File('${dir.path}/read.flac');
      final writer = FlacWriter(file);
      final reader = GrowingFlacReader(file);
      try {
        expect(reader.available, 0);
        final all = ramp(3 * 4096 + 1000);
        writer.appendPcm16(Int16List.sublistView(all, 0, 4000), 24000);
        expect(reader.rate, 24000);
        expect(reader.available, 0, reason: 'no whole frame yet');
        writer.appendPcm16(
          Int16List.sublistView(all, 4000, 3 * 4096 + 1000),
          24000,
        );
        expect(reader.available, 3 * 4096);
        expect(reader.finished, isFalse);
        expect(
          reader.read(0, 1 << 20),
          Int16List.sublistView(all, 0, 3 * 4096),
        );
        expect(reader.read(4090, 20), Int16List.sublistView(all, 4090, 4110));
        expect(
          reader.read(3 * 4096, 10),
          isEmpty,
          reason: 'still in the writer',
        );
        writer.finish();
        expect(reader.available, all.length);
        expect(reader.finished, isTrue);
        expect(
          reader.read(3 * 4096 - 5, 1 << 20),
          Int16List.sublistView(all, 3 * 4096 - 5),
        );
      } finally {
        reader.close();
        writer.close();
      }
    });

    test(
      'a file cut in the middle of a frame reads up to the frame before',
      () {
        final whole = File('${dir.path}/whole.flac');
        final writer = FlacWriter(whole);
        final all = ramp(5 * 4096);
        writer.appendPcm16(all, 16000);
        writer.close();
        final bytes = whole.readAsBytesSync();
        final frame = 8201;
        for (final cut in [
          42 + 2 * frame + 1,
          42 + 2 * frame + 4000,
          42 + 3 * frame - 1,
        ]) {
          final file = File('${dir.path}/cut$cut.flac')
            ..writeAsBytesSync(bytes.sublist(0, cut));
          final reader = GrowingFlacReader(file);
          try {
            expect(reader.available, 2 * 4096, reason: 'cut at $cut');
            expect(
              reader.read(0, 1 << 20),
              Int16List.sublistView(all, 0, 2 * 4096),
            );
          } finally {
            reader.close();
          }
        }
      },
    );

    test('a frame whose bytes are not the writer\'s is refused', () {
      final file = File('${dir.path}/bad.flac');
      final writer = FlacWriter(file);
      writer.appendPcm16(ramp(2 * 4096), 16000);
      writer.close();
      final bytes = file.readAsBytesSync();
      bytes[42 + 8201 + 100] ^= 1;
      file.writeAsBytesSync(bytes);
      final reader = GrowingFlacReader(file);
      try {
        expect(reader.read(0, 4096), hasLength(4096));
        expect(() => reader.read(4096, 1), throwsFormatException);
      } finally {
        reader.close();
      }
    });

    test('frame offsets hold past the one- and two-byte frame numbers', () {
      final file = File('${dir.path}/long.flac');
      final writer = FlacWriter(file);
      final reader = GrowingFlacReader(file);
      try {
        const frames = 2060; // numbers 0x80 and 0x800 need 2 and 3 bytes
        for (var f = 0; f < frames; f++) {
          writer.appendPcm16(ramp(4096, f * 4096), 24000);
        }
        expect(reader.available, frames * 4096);
        for (final f in [0, 127, 128, 2047, 2048, frames - 1]) {
          expect(
            reader.read(f * 4096, 3),
            ramp(3, f * 4096),
            reason: 'frame $f',
          );
        }
        writer.finish();
        expect(reader.available, frames * 4096);
        expect(reader.finished, isTrue);
      } finally {
        reader.close();
        writer.close();
      }
    });
  });
}
