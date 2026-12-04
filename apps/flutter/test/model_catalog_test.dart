import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/model_catalog.dart';

void main() {
  Map<String, Object?> row(String id, {bool isDefault = false}) => {
    'id': id,
    'title': id,
    'description': '',
    'engine': 'qwen3-tts',
    'size_bytes': 100,
    'voices': 1,
    'default': isDefault,
  };
  Map<String, Object?> catalog(List<Object> rows) => {
    'format': 'ggtts-model-catalog/1',
    'models': rows,
  };
  test('accepts unique named releases with exactly one default', () {
    final models = parseModelCatalog(
      catalog([row('one', isDefault: true), row('two')]),
    );
    expect(models.map((m) => m.id), ['one', 'two']);
  });
  test(
    'resolves model labels from the catalog and respects manual overrides',
    () {
      final models = parseModelCatalog(
        catalog([row('one', isDefault: true), row('new-release')]),
      );
      expect(selectedPublishedModel({}, models)?.id, 'one');
      expect(
        selectedPublishedModel({
          'load': {'model': 'new-release'},
        }, models)?.title,
        'new-release',
      );
      expect(
        selectedPublishedModel({
          'load': {'model': 'new-release', 'codec': '/custom'},
        }, models),
        isNull,
      );
      expect(
        selectedPublishedModel({
          'load': {'model': 'new-release', 'engine': 'fake'},
        }, models),
        isNull,
      );
      expect(
        selectedPublishedModel({
          'load': {'model': 'new-release', 'voice': '/custom'},
        }, models),
        isNull,
      );
    },
  );
  test('rejects unsafe names, duplicates and ambiguous defaults', () {
    for (final rows in [
      [row('../file', isDefault: true)],
      [row('manual', isDefault: true)],
      [row('weights.gguf', isDefault: true)],
      [row('one', isDefault: true), row('one')],
      [row('one'), row('two')],
      [row('one', isDefault: true), row('two', isDefault: true)],
    ]) {
      expect(() => parseModelCatalog(catalog(rows)), throwsFormatException);
    }
  });
  test(
    'reads optional pinned files and rejects unsafe or inconsistent metadata',
    () {
      Map<String, Object?> file() => {
        'role': 'talker',
        'filename': 'model.gguf',
        'url':
            'https://huggingface.co/example/model/resolve/revision/model.gguf',
        'size_bytes': 100,
        'sha256': 'a' * 64,
        'licence': 'Apache-2.0',
      };
      final older = parseModelCatalog(catalog([row('one', isDefault: true)]));
      expect(older.single.files, isNull);
      final entry = row('one', isDefault: true)..['files'] = [file()];
      entry['default_speaker'] = 'voice_a';
      final parsed = parseModelCatalog(catalog([entry])).single.files!;
      expect(
        parseModelCatalog(catalog([entry])).single.defaultSpeaker,
        'voice_a',
      );
      expect(parsed.single.filename, 'model.gguf');
      expect(parsed.single.sha256, 'a' * 64);
      expect(parsed.single.url.host, 'huggingface.co');
      expect(
        parsed.single.optional,
        isFalse,
        reason: 'a file is required unless marked',
      );
      expect(parsed.single.codecRuntimes, isNull);
      // An optional file (the codec's LiteRT export) is outside the release's
      // size, and carries the runtimes that use it.
      final export = file()
        ..['role'] = 'codec_litert'
        ..['filename'] = 'codec.tflite'
        ..['size_bytes'] = 50
        ..['optional'] = true
        ..['codec_runtimes'] = ['auto', 'litert-gpu'];
      final withExport = parseModelCatalog(
        catalog([
          row('one', isDefault: true)..['files'] = [file(), export],
        ]),
      ).single.files!;
      expect(withExport.last.optional, isTrue);
      expect(withExport.last.codecRuntimes, ['auto', 'litert-gpu']);
      expect(withExport.last.usedBy({'codec_runtime': 'ggml'}), isFalse);
      expect(withExport.last.usedBy({'codec_runtime': 'litert-gpu'}), isTrue);
      expect(withExport.last.usedBy({}), isTrue);
      // Counted as required, the same file breaks the release's size.
      expect(
        () => parseModelCatalog(
          catalog([
            row('one', isDefault: true)
              ..['files'] = [file(), export..['optional'] = false],
          ]),
        ),
        throwsFormatException,
      );
      for (final invalid in [
        file()..['filename'] = '../model.gguf',
        file()..['url'] = 'http://example.test/model.gguf',
        file()..['url'] = 'https://user@example.test/model.gguf',
        file()..['sha256'] = 'bad',
        file()..['size_bytes'] = 99,
        file()..['optional'] = 'yes',
        file()..['codec_runtimes'] = 'auto',
        file()..['codec_runtimes'] = [7],
      ]) {
        expect(
          () => parseModelCatalog(
            catalog([
              row('one', isDefault: true)..['files'] = [invalid],
            ]),
          ),
          throwsFormatException,
        );
      }
      expect(
        () => parseModelCatalog(
          catalog([
            row('one', isDefault: true)..['files'] = [file(), file()],
          ]),
        ),
        throwsFormatException,
      );
      expect(
        () => parseModelCatalog(
          catalog([row('one', isDefault: true)..['default_speaker'] = 7]),
        ),
        throwsFormatException,
      );
    },
  );
}
