import 'dart:io';

import 'package:crypto/crypto.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/model_picker.dart';

class FakeFile extends PickedFile {
  FakeFile(this.name, this.size, this.content);
  final String? name;
  final int? size;
  final String content;
  var read = 0;
  @override
  Future<({String? name, int? size})> describe(String selected) async =>
      (name: name, size: size);
  @override
  Future<String> digest(String selected) async {
    read++;
    return content;
  }
}

void main() {
  final one = 'a' * 64, other = 'b' * 64, damaged = 'c' * 64;
  PublishedModel release(String id, String sha) => PublishedModel(
    id: id,
    title: id,
    description: '',
    engine: 'qwen3-tts',
    sizeBytes: 10,
    voices: 1,
    isDefault: false,
    files: [
      PublishedModelFile(
        role: 'model',
        filename: 'talker.gguf',
        url: Uri.parse('https://example.com/$id'),
        sizeBytes: 10,
        sha256: sha,
        licence: 'CC0',
      ),
    ],
  );
  final models = [
    release('hk-cantonese-1.7b', one),
    release('hk-cantonese-0.6b', other),
  ];
  Matcher refused = throwsA(
    isA<ModelFileMismatch>().having((e) => e.name, 'name', 'talker.gguf'),
  );

  test('a published file is compared with its published checksum', () async {
    await checkPickedModelFile('x', models, FakeFile('talker.gguf', 10, one));
    await checkPickedModelFile(
      'x',
      models,
      FakeFile('talker.gguf', null, other),
    );
    final bad = FakeFile('talker.gguf', 10, damaged);
    await expectLater(checkPickedModelFile('x', models, bad), refused);
  });

  test('a wrong size is refused without reading the file', () async {
    final short = FakeFile('talker.gguf', 9, one);
    await expectLater(checkPickedModelFile('x', models, short), refused);
    expect(short.read, 0);
  });

  test('a converted file with another model\'s file name is taken', () async {
    final own = FakeFile('talker.gguf', 9, damaged);
    await checkPickedModelFile('x', [release('kitten-tts-2', one)], own);
    expect(own.read, 0);
  });

  test('a file of one\'s own, or without a name, is not read', () async {
    for (final file in [
      FakeFile('mine.gguf', 3, damaged),
      FakeFile(null, null, damaged),
    ]) {
      await checkPickedModelFile('x', models, file);
      expect(file.read, 0);
    }
  });

  test('a file on disk is read', () async {
    final dir = Directory.systemTemp.createTempSync('ggtts-picked-');
    addTearDown(() => dir.deleteSync(recursive: true));
    final file = File('${dir.path}${Platform.pathSeparator}talker.gguf')
      ..writeAsStringSync('GGUF');
    final good = release('hk-cantonese-1.7b', '${sha256.convert('GGUF'.codeUnits)}');
    await checkPickedModelFile(file.path, [good]);
    await expectLater(checkPickedModelFile(file.path, models), refused);
  });
}
