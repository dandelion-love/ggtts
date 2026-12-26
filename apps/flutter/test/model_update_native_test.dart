import 'dart:ffi';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/main.dart' show isMissingCachedModel;
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/model_update.dart';
import 'package:ggtts_app/read_options.dart' show modelEnginesOf;

import 'configure_native_test.dart' show builtLibrary;

// What the app builds an update on (#1428), from a real library: which release
// updates which, and the refusal of a load whose files are not in the cache. No
// model file and no network.

void main() {
  final library = builtLibrary();
  final skip = library == null
      ? 'no built ggtts library: run cargo build -p ggtts-ffi, or set GGTTS_TEST_LIB'
      : null;
  late Ggtts native;
  setUpAll(() {
    if (library != null) native = Ggtts(DynamicLibrary.open(library));
  });

  test('the catalogue pairs the 1.7B releases, and an update is a talker', () {
    final models = parseModelCatalog(native.modelCatalog());
    for (final id in ['hk-cantonese-1.7b', 'hk-cantonese-1.7b-q8']) {
      final newer = models.singleWhere((model) => model.id == id);
      final older = olderRelease(newer, models)!;
      expect(newerRelease(older, models), same(newer));
      expect(olderRelease(older, models), isNull);
      expect(older.id, startsWith('hk-cantonese-1.7b-v0.0.5'));
      expect(addedLanguages(newer, older), ['cmn']);
      final bits = id.endsWith('-q8') ? 8 : 4;
      expect(newer.edition!.version, 'v0.0.6');
      expect(older.edition!.version, 'v0.0.5');
      expect(newer.edition!.bits, bits);
      expect(older.edition!.bits, bits);
      expect(older.edition!.listed, isEmpty);
      expect(newer.edition!.listed, hasLength(bits == 4 ? 8 : 11));
      expect(newer.languages!.spoken, hasLength(11));
      final fetched = [
        for (final file in newer.files!)
          if (!older.files!.any((other) => other.sha256 == file.sha256)) file,
      ];
      expect(fetched.map((file) => file.role), ['talker']);
      expect(newer.updates!.sizeBytes, fetched.single.sizeBytes);
      expect(newer.updates!.adds, 'Mandarin');
    }
    expect(models.singleWhere((model) => model.isDefault).updates, isNotNull);
  }, skip: skip);

  test('a load without its files is refused as the app expects', () {
    final cache = Directory.systemTemp.createTempSync('ggtts-empty-');
    addTearDown(() => cache.deleteSync(recursive: true));
    final built = modelEnginesOf(native.optionsSchema());
    final models = [
      for (final model in parseModelCatalog(native.modelCatalog()))
        if (!model.requiresVoice && built.contains(model.engine)) model,
    ];
    if (models.isEmpty) {
      markTestSkipped('this library is built without the ggml feature');
    }
    for (final model in models) {
      expect(
        () => native.load({
          'load': {
            'model': model.id,
            'engine': model.engine,
            'offline': true,
            'cache_dir': cache.path,
          },
        }),
        throwsA(predicate(isMissingCachedModel)),
        reason: model.id,
      );
    }
  }, skip: skip);
}
