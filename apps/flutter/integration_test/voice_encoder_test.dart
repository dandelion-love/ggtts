import 'dart:convert';
import 'dart:io';
import 'dart:math';
import 'dart:typed_data';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:path_provider/path_provider.dart';

// Synthetic signal checks packaging, decode, JNI and layout, not speech quality.
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  testWidgets(
    'Android prepares and reuses a private Qwen voice',
    (tester) async {
      final root = await (await getApplicationSupportDirectory()).createTemp(
        'encoder',
      );
      addTearDown(() => root.delete(recursive: true));
      const count = 48000;
      final data = ByteData(44 + count * 2);
      final bytes = data.buffer.asUint8List();
      void tag(int i, String value) => bytes.setAll(i, ascii.encode(value));
      tag(0, 'RIFF');
      data.setUint32(4, bytes.length - 8, Endian.little);
      tag(8, 'WAVEfmt ');
      data.setUint32(16, 16, Endian.little);
      data.setUint16(20, 1, Endian.little);
      data.setUint16(22, 1, Endian.little);
      data.setUint32(24, 24000, Endian.little);
      data.setUint32(28, 48000, Endian.little);
      data.setUint16(32, 2, Endian.little);
      data.setUint16(34, 16, Endian.little);
      tag(36, 'data');
      data.setUint32(40, count * 2, Endian.little);
      for (var i = 0; i < count; i++) {
        data.setInt16(
          44 + 2 * i,
          (12000 * sin(i * 0.07)).round(),
          Endian.little,
        );
      }
      final wav = await File('${root.path}/tone.wav').writeAsBytes(bytes);
      Future<String?> prepare() => const MethodChannel('ggtts/voice')
          .invokeMethod<String>('prepare', {
            'path': wav.path,
            'transcript': 'Test signal',
          });
      final output = (await prepare())!;
      final doc = jsonDecode(await File(output).readAsString());
      expect(doc['format'], 'ggtts-qwen-icl-v1');
      expect(doc['speakers']['1024'], hasLength(1024));
      expect(doc['speakers']['2048'], hasLength(2048));
      expect(doc['codes'], hasLength(25));
      for (final row in doc['codes']) {
        expect(row, hasLength(16));
        expect(row, everyElement(inInclusiveRange(0, 2047)));
      }
      expect(await prepare(), output);
    },
    skip: !Platform.isAndroid || !const bool.fromEnvironment('GGTTS_TEST_ICL'),
  );
}
