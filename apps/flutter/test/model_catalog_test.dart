import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/model_catalog.dart';

import 'support/model_languages.dart';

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
  test('reads the memory a load needs, where the catalog states it', () {
    final models = parseModelCatalog(
      catalog([
        {...row('one', isDefault: true), 'memory_bytes': 250},
        row('two'),
      ]),
    );
    expect(models.map((m) => m.memoryBytes), [250, null]);
    for (final bad in [0, -1, '250', 2.5]) {
      expect(
        () => parseModelCatalog(
          catalog([
            {...row('one', isDefault: true), 'memory_bytes': bad},
          ]),
        ),
        throwsFormatException,
        reason: '$bad',
      );
    }
  });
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
      expect(selectedPublishedModel({'load': 'damaged'}, models), isNull);
      // Files beside the talker do not change which release is named.
      for (final own in ['codec', 'voice']) {
        expect(
          namedRelease({
            'load': {own: '/custom'},
          }, models)?.id,
          'one',
        );
        expect(
          namedRelease({
            'load': {'model': 'new-release', own: '/custom'},
          }, models)?.id,
          'new-release',
        );
        expect(
          namedRelease({
            'load': {'model': '/my/talker.gguf', own: '/custom'},
          }, models),
          isNull,
        );
      }
    },
  );
  test('lists a one-file release of another engine beside the default', () {
    // As the library lists VoxCPM2: one model file, no named voices, and not
    // the release a picker starts on.
    final voxcpm = <String, Object?>{
      'id': 'voxcpm2-2b-q4k',
      'title': 'Multilingual · VoxCPM2 2B',
      'description': '48 kHz · clones a voice from a clip',
      'engine': 'voxcpm',
      'size_bytes': 1517531200,
      'voices': 0,
      'default_speaker': null,
      'default': false,
      'requires_voice': false,
      'files': [
        {
          'role': 'model',
          'filename': 'voxcpm2-q4_k.gguf',
          'url': 'https://huggingface.co/bluryar/VoxCPM-GGUF/resolve/7a16c13bad65c5505e38df153d69e02f96eb3960/voxcpm2-q4_k.gguf',
          'size_bytes': 1517531200,
          'sha256': '2cadf3a26b32085366407c1bf8434268d33e78af094dc1fd0b1c25576eb4f15b',
          'licence': 'Apache-2.0',
          'optional': false,
        },
      ],
    };
    final models = parseModelCatalog(
      catalog([row('one', isDefault: true), voxcpm]),
    );
    final listed = models.last;
    expect(listed.engine, 'voxcpm');
    expect(listed.sizeBytes, 1517531200);
    expect(listed.requiresVoice, isFalse);
    expect(listed.files!.single.role, 'model');
    expect(listed.files!.single.usedBy({'engine': 'voxcpm'}), isTrue);
    // Naming it selects it; naming nothing still selects the default.
    expect(
      selectedPublishedModel({
        'load': {'engine': 'voxcpm', 'model': 'voxcpm2-2b-q4k'},
      }, models)?.id,
      'voxcpm2-2b-q4k',
    );
    expect(selectedPublishedModel({}, models)?.id, 'one');
  });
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

  test('reads the languages a release speaks, and offers it without them', () {
    final models = parseModelCatalog(
      catalog([
        {...row('one', isDefault: true), ...released},
        row('older'),
        {
          ...row('unreadable'),
          'languages': [
            {'code': 7},
          ],
        },
        {...row('one-voice'), 'languages': <Object?>[]},
      ]),
    );
    expect(models.map((m) => m.id), [
      'one',
      'older',
      'unreadable',
      'one-voice',
    ]);
    expect(models.first.languages!.spoken.first.code, 'yue');
    expect(models.first.languages!.missing, {'cmn'});
    expect(models[1].languages, isNull);
    expect(models[2].languages, isNull);
    expect(models[3].languages!.spoken, isEmpty);
  });

  test('reads which release a newer one updates, and offers it without', () {
    const update = {
      'id': 'one-v1',
      'adds': 'Mandarin',
      'files': ['talker.gguf'],
      'size_bytes': 70,
    };
    final models = parseModelCatalog(
      catalog([
        {...row('one', isDefault: true), 'updates': update},
        row('one-v1'),
        {
          ...row('gone'),
          'updates': {...update, 'id': 'not-listed'},
        },
        {
          ...row('itself'),
          'updates': {...update, 'id': 'itself'},
        },
        {...row('other-engine'), 'engine': 'kitten-tts-2', 'updates': update},
        for (final (i, bad) in [
          'one-v1',
          <String, Object?>{},
          {...update, 'id': ''},
          {...update, 'adds': null},
          {...update, 'size_bytes': 0},
          {...update, 'size_bytes': '70'},
        ].indexed)
          {...row('unreadable-$i'), 'updates': bad},
      ]),
    );
    expect(models, hasLength(11));
    final [one, older, ...others] = models;
    expect(one.updates!.id, 'one-v1');
    expect(one.updates!.adds, 'Mandarin');
    expect(one.updates!.sizeBytes, 70);
    expect(olderRelease(one, models), same(older));
    expect(newerRelease(older, models), same(one));
    expect(olderRelease(older, models), isNull);
    expect(newerRelease(one, models), isNull);
    expect(olderRelease(null, models), isNull);
    expect(newerRelease(null, models), isNull);
    // A release this app cannot pair is one like any other.
    for (final model in others) {
      expect(olderRelease(model, models), isNull, reason: model.id);
    }
    for (final model in others.skip(3)) {
      expect(model.updates, isNull, reason: model.id);
    }
  });
}
