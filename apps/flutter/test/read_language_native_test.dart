import 'dart:ffi';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/read_language.dart';
import 'package:ggtts_app/read_options.dart';

import 'configure_native_test.dart' show builtLibrary;
import 'support/model_languages.dart' as stated;

// The reading language (#1391) with a real library: its own schema, statement
// and catalogue, and its latent test engine, which draws other audio for each
// language. CPU only, with no model file.

void main() {
  final library = builtLibrary();
  final skip = library == null
      ? 'no built ggtts library: run cargo build -p ggtts-ffi, or set GGTTS_TEST_LIB'
      : null;

  late Ggtts native;
  late Map<String, Object?> schema;
  setUpAll(() {
    if (library == null) return;
    native = Ggtts(DynamicLibrary.open(library));
    schema = native.optionsSchema();
  });

  const text = '今日天氣好好，我哋去海邊行下。';
  List<double> read(int handle, String? language) {
    final audio = <double>[];
    native.renderStream(handle, text, renderOptions(readLanguage: language), (
      piece,
    ) {
      audio.addAll(piece.samples);
      return true;
    });
    return audio;
  }

  test('each choice is read in its own language on one loaded model', () {
    int loaded(String? language) => native.load({
      'load': {'engine': 'fake-latent', 'language': ?language},
    });
    final handle = loaded(null);
    final capabilities = native.capabilities(handle);
    ReadLanguage chosen(String? choice) => readLanguageOf(
      schema: schema,
      capabilities: capabilities,
      choice: choice,
    );
    final list = [for (final entry in chosen(null).entries) entry.code];
    // Every value of the option but `auto`, Cantonese first.
    expect(list.take(3), ['yue', 'cmn', 'en']);
    expect(list.toSet(), {...stated.languageValues}..remove('auto'));
    final heard = <String, List<double>>{};
    for (final code in list) {
      final language = chosen(code);
      expect(language.stop, isNull, reason: code);
      expect(language.shown, code);
      heard[code] = read(handle, language.send);
      final alone = loaded(code);
      expect(heard[code], read(alone, null), reason: 'as a load in $code');
      native.free(alone);
    }
    expect({for (final audio in heard.values) audio.join(' ')}, hasLength(12));
    // With nothing chosen: Cantonese, which this file has on a row of its own.
    expect(read(handle, chosen(null).send), heard['yue']);
    // A read that names none is in the language of the load, whatever was read
    // before it.
    expect(read(handle, null), heard['zh']);
    native.free(handle);
  }, skip: skip);

  test('a language the library refuses is one the reader stops at first', () {
    final handle = native.load({
      'load': {'engine': 'fake'},
    });
    final language = readLanguageOf(
      schema: schema,
      capabilities: native.capabilities(handle),
      choice: 'yue',
    );
    expect(language.selectable, isFalse);
    expect(
      language.stop,
      const LanguageStop(LanguageStopKind.cannotTell, 'yue'),
    );
    expect(
      () => read(handle, 'yue'),
      throwsA(
        isA<GgttsException>().having(
          (error) => error.key,
          'key',
          'render.read_language',
        ),
      ),
    );
    // Read anyway sends none, and is read.
    expect(language.send, isNull);
    expect(read(handle, language.send), isNotEmpty);
    native.free(handle);
  }, skip: skip);

  test(
    "the catalogue's releases are listed as the reader's tests state them",
    () {
      final models = parseModelCatalog(native.modelCatalog());
      List<Object?> rows(ModelLanguages? languages) => [
        for (final row in languages!.spoken)
          [row.code, row.id, row.askedAs.toSet(), row.isDefault],
        languages.missing,
        languages.unchecked,
      ];
      final speaking = [
        for (final model in models)
          if (model.languages!.spoken.isNotEmpty) model,
      ];
      const mandarin = {'hk-cantonese-1.7b', 'hk-cantonese-1.7b-q8'};
      expect(speaking.map((model) => model.id).toSet(), {
        ...mandarin,
        'hk-cantonese-1.7b-v0.0.5',
        'hk-cantonese-1.7b-v0.0.5-q8',
        'hk-cantonese-0.6b',
      });
      for (final model in speaking) {
        expect(
          rows(model.languages),
          rows(
            ModelLanguages.parse(
              mandarin.contains(model.id)
                  ? stated.releasedWithMandarin
                  : stated.released,
            ),
          ),
          reason: model.id,
        );
      }
    },
    skip: skip,
  );
}
