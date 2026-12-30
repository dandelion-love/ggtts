import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:ggtts_app/read_language.dart';

import 'support/model_languages.dart';

// The reading language (#1391): the model's list, what a read sends, and why
// one does not start.

ReadLanguage _of(
  Map<String, Object?> languages, {
  Map<String, Object?>? published,
  String? saved,
  String? choice,
}) => readLanguageOf(
  schema: readLanguageSchema,
  capabilities: speaking(languages),
  published: ModelLanguages.parse(published),
  saved: saved,
  choice: choice,
);

List<String> _codes(ReadLanguage language) => [
  for (final entry in language.entries) entry.code,
];

const _nine = ['en', 'de', 'it', 'pt', 'es', 'ja', 'ko', 'fr', 'ru'];

void main() {
  test("the library's own schema takes every language the reader names", () {
    final schema = jsonDecode(
      File('../../schemas/ggtts-options-1.schema.json').readAsStringSync(),
    ) as Map<String, Object?>;
    final render =
        ((schema['properties'] as Map)['render'] as Map)['properties'] as Map;
    final values = (render['read_language'] as Map)['enum'] as List;
    expect(values, languageValues);
    expect(
      readLanguageOf(
        schema: schema,
        capabilities: speaking(released),
      ).selectable,
      isTrue,
    );
    // Each has a name for a person, in both display languages.
    for (final locale in AppLocalizations.supportedLocales) {
      final strings = lookupAppLocalizations(locale);
      for (final code in values.cast<String>()) {
        expect(
          strings.readerLanguageName(code),
          isNot(code),
          reason: '$code in $locale',
        );
      }
    }
  });

  test('reads the four keys of a statement, or says there is none', () {
    final languages = ModelLanguages.parse(released)!;
    expect(languages.spoken.first.code, 'yue');
    expect(languages.spoken.first.askedAs, ['yue', 'zh']);
    expect(languages.spoken.where((l) => l.isDefault), hasLength(1));
    expect(languages.missing, {'cmn'});
    expect(ModelLanguages.parse(releasedUnchecked)!.unchecked, {'yue'});
    for (final (why, bad) in <(String, Map<String, Object?>?)>[
      ('no statement', null),
      ('an older library', {}),
      ('not a list', {'languages': 'zh'}),
      (
        'a row of another form',
        {
          'languages': ['zh'],
        },
      ),
      (
        'no id',
        {
          'languages': [
            {
              'code': 'zh',
              'asked_as': ['zh'],
            },
          ],
        },
      ),
      (
        'an unreadable refusal',
        {
          ...released,
          'languages_missing': [7],
        },
      ),
    ]) {
      expect(ModelLanguages.parse(bad), isNull, reason: why);
    }
  });

  test('with nothing chosen: what is shown and what is sent', () {
    for (final (why, file, published, saved, shown, sent)
        in <
          (
            String,
            Map<String, Object?>,
            Map<String, Object?>?,
            String?,
            String?,
            String?,
          )
        >[
          ('a release', released, released, null, 'yue', null),
          ('compared, not in the catalogue', released, null, null, 'yue', null),
          ('not compared', releasedUnchecked, released, null, 'yue', null),
          ('its file alone', releasedUnchecked, null, null, 'zh', null),
          ('an own file', ownFile, null, null, 'zh', null),
          ('no table', noTable, null, null, 'zh', null),
          ('Mandarin beside', withMandarin, null, null, 'yue', null),
          // Its default row is a Chinese it does not name, and it has Cantonese.
          ('three Chinese rows', threeChinese, null, null, 'yue', 'yue'),
          ('English saved', released, released, 'en', 'en', null),
          ('Mandarin saved', withMandarin, null, 'cmn', 'cmn', null),
          ('Chinese saved', released, released, 'zh', 'yue', null),
          ('Chinese of three saved', threeChinese, null, 'zh', 'zh', null),
          ('no language saved', released, released, 'auto', 'auto', null),
          ('answered, not declared', noTable, null, 'en', 'en', null),
          ('a value of no row', released, released, 'xx', 'xx', null),
        ]) {
      final language = _of(file, published: published, saved: saved);
      expect(language.selectable, isTrue, reason: why);
      expect(language.shown, shown, reason: why);
      expect(language.send, sent, reason: why);
      expect(language.stop, isNull, reason: why);
      expect(language.folded, isNull, reason: why);
    }
  });

  test('with a language chosen: what is sent, in the engine\'s own code', () {
    for (final (why, file, published, saved, choice, shown, sent)
        in <
          (
            String,
            Map<String, Object?>,
            Map<String, Object?>?,
            String?,
            String,
            String,
            String?,
          )
        >[
          // The default is left out, so its document is today's.
          ('the default', released, released, null, 'yue', 'yue', null),
          ('its other name', released, released, null, 'zh', 'yue', null),
          ('another', released, released, null, 'ja', 'ja', 'ja'),
          // A saved language is what the load reads in: any choice is sent.
          (
            'the default over en',
            released,
            released,
            'en',
            'yue',
            'yue',
            'yue',
          ),
          ('en over en', released, released, 'en', 'en', 'en', 'en'),
          ('yue over auto', released, released, 'auto', 'yue', 'yue', 'yue'),
          // This engine has not compared the file: it refuses yue and has zh.
          (
            'Cantonese not compared',
            releasedUnchecked,
            released,
            'en',
            'yue',
            'yue',
            'zh',
          ),
          ('Mandarin beside', withMandarin, null, null, 'cmn', 'cmn', 'cmn'),
          ('Chinese of three', threeChinese, null, null, 'zh', 'zh', null),
          ('Cantonese of three', threeChinese, null, null, 'yue', 'yue', 'yue'),
          // Answered by its built-in row, though the file does not declare it.
          ('English with no table', noTable, null, null, 'en', 'en', 'en'),
        ]) {
      final language = _of(
        file,
        published: published,
        saved: saved,
        choice: choice,
      );
      expect(language.shown, shown, reason: why);
      expect(language.send, sent, reason: why);
      expect(language.stop, isNull, reason: why);
      expect(_codes(language), contains(shown), reason: why);
    }
  });

  test('a chosen language the model lacks is refused, never replaced', () {
    for (final (why, file, published, choice, kind)
        in <
          (
            String,
            Map<String, Object?>,
            Map<String, Object?>?,
            String,
            LanguageStopKind,
          )
        >[
          ('Mandarin', released, released, 'cmn', LanguageStopKind.missing),
          (
            'Mandarin, not compared',
            releasedUnchecked,
            released,
            'cmn',
            LanguageStopKind.missing,
          ),
          ('Japanese', threeChinese, null, 'ja', LanguageStopKind.missing),
          (
            'a later language',
            released,
            released,
            'th',
            LanguageStopKind.missing,
          ),
          // Nothing says which Chinese these speak, so none is said to lack one,
          // even with the other of the two on a row of its own.
          (
            'Mandarin, beside Cantonese and an unnamed Chinese',
            besideCantonese,
            null,
            'cmn',
            LanguageStopKind.unsaid,
          ),
          (
            'Cantonese, beside Mandarin and an unnamed Chinese',
            besideMandarin,
            null,
            'yue',
            LanguageStopKind.unsaid,
          ),
          (
            'the same with the size of a release',
            besideMandarinUnchecked,
            null,
            'yue',
            LanguageStopKind.unchecked,
          ),
          ('own, Cantonese', ownFile, null, 'yue', LanguageStopKind.unsaid),
          ('own, Mandarin', ownFile, null, 'cmn', LanguageStopKind.unsaid),
          ('no table', noTable, null, 'yue', LanguageStopKind.unsaid),
          (
            'the size of a release',
            releasedUnchecked,
            null,
            'yue',
            LanguageStopKind.unchecked,
          ),
        ]) {
      final language = _of(file, published: published, choice: choice);
      expect(language.stop, LanguageStop(kind, choice), reason: why);
      expect(language.stop!.mayGoOn, isFalse, reason: why);
      expect(language.send, isNull, reason: why);
      expect(language.shown, choice, reason: why);
      expect(language.folded, choice, reason: why);
      expect(_codes(language), isNot(contains(choice)), reason: why);
    }
  });

  test('the list: the language read with nothing chosen first', () {
    expect(_codes(_of(released, published: released)), ['yue', ..._nine]);
    // Every release speaks the same ten, compared or not.
    expect(_codes(_of(releasedUnchecked, published: released)), [
      'yue',
      ..._nine,
    ]);
    expect(_codes(_of(releasedUnchecked)), ['zh', ..._nine]);
    expect(_codes(_of(threeChinese)), ['yue', 'cmn', 'en', 'zh']);
    expect(_codes(_of(withMandarin)), ['yue', 'cmn', 'en']);
    expect(_codes(_of(withMandarin, saved: 'en')), ['en', 'yue', 'cmn']);
    // Choosing does not move it.
    expect(_codes(_of(withMandarin, choice: 'en')), ['yue', 'cmn', 'en']);
    expect(_codes(_of(noTable)), ['zh']);
    // A saved setting the list does not hold: choosing it chooses nothing.
    final none = _of(released, published: released, saved: 'auto');
    expect(_codes(none), ['auto', 'yue', ..._nine]);
    expect(none.entries.where((e) => e.clears).map((e) => e.code), ['auto']);
  });

  test('a model that cannot be told a language stops only a choice', () {
    for (final (why, schema, capabilities)
        in <(String, Map<String, Object?>, Map<String, Object?>)>[
          ('an engine of one language', readLanguageSchema, speaksOne),
          (
            'a library with none for a read',
            optionsSchema(['max_read_s']),
            speaking(released),
          ),
          ('no schema', {}, speaking(released)),
          ('an older statement', readLanguageSchema, {'cancellable': true}),
        ]) {
      ReadLanguage on(String? choice) => readLanguageOf(
        schema: schema,
        capabilities: capabilities,
        choice: choice,
      );
      expect(on(null).selectable, isFalse, reason: why);
      expect(on(null).stop, isNull, reason: why);
      final chosen = on('cmn');
      expect(chosen.selectable, isFalse, reason: why);
      expect(
        chosen.stop,
        const LanguageStop(LanguageStopKind.cannotTell, 'cmn'),
        reason: why,
      );
      expect(chosen.stop!.mayGoOn, isTrue, reason: why);
      expect(chosen.send, isNull, reason: why);
      expect(chosen.folded, isNull, reason: why);
    }
  });

  test('with no model there is no control and nothing is refused', () {
    final language = readLanguageOf(
      schema: null,
      capabilities: null,
      choice: 'cmn',
    );
    expect(language.selectable, isFalse);
    expect(language.stop, isNull);
  });

  test('an unfinished audiobook goes on in the language it was begun in', () {
    // The load's language it goes on with ('-': none), or null where it stops.
    String? goesOn(
      Map<String, Object?> capabilities,
      String? started,
      String? readIn, {
      Map<String, Object?>? published,
      String? saved,
    }) {
      final (:send, :stop) = continuedExport(
        schema: readLanguageSchema,
        capabilities: capabilities,
        published: ModelLanguages.parse(published),
        saved: saved,
        started: started,
        readIn: readIn,
      );
      if (stop == null) return send ?? '-';
      expect(stop, LanguageStop(LanguageStopKind.startedIn, readIn!));
      // Not one to read through: the export would be in another language.
      expect(stop.mayGoOn, isFalse);
      expect(send, isNull);
      return null;
    }

    for (final (why, file, published, saved, started, readIn, now)
        in <
          (
            String,
            Map<String, Object?>,
            Map<String, Object?>?,
            String?,
            String?,
            String?,
            String?,
          )
        >[
          // As it was begun: its finished chapters are kept.
          ('the default', released, released, null, null, 'yue', '-'),
          ('set over a saved one', released, null, 'en', 'yue', 'yue', 'yue'),
          ('the saved one', released, null, 'en', null, 'en', '-'),
          ('Mandarin', withMandarin, null, null, 'cmn', 'cmn', 'cmn'),
          ('not declared', noTable, null, null, 'en', 'en', 'en'),
          ('an unnamed Chinese', ownFile, null, null, null, 'zh', '-'),
          // The code of a file the engine had not yet compared, and it since.
          ('its other name', released, released, 'en', 'zh', 'yue', 'zh'),
          (
            'the release, not compared',
            releasedUnchecked,
            released,
            null,
            null,
            'yue',
            '-',
          ),
          // The same code, or none, is now another language.
          ('a Chinese row', threeChinese, null, null, null, 'yue', 'yue'),
          ('its code', threeChinese, null, null, 'zh', 'yue', 'yue'),
          ('a saved one since', released, null, 'en', null, 'yue', 'yue'),
          ('a saved one gone', released, null, null, null, 'en', 'en'),
          // By the loaded engine's own code.
          (
            'a release not compared, a saved one since',
            releasedUnchecked,
            released,
            'en',
            null,
            'yue',
            'zh',
          ),
          // The model does not have it, or does not say so.
          ('Mandarin', released, released, null, 'cmn', 'cmn', null),
          ('Japanese', threeChinese, null, null, 'ja', 'ja', null),
          ('a later language', released, null, null, 'th', 'th', null),
          ('Cantonese', ownFile, null, null, null, 'yue', null),
          ('Cantonese', besideMandarin, null, null, null, 'yue', null),
          ('an unnamed Chinese', released, null, null, null, 'zh', null),
          // The export's load compares the file, which a read does not.
          (
            'may be Cantonese',
            releasedUnchecked,
            null,
            null,
            null,
            'yue',
            'yue',
          ),
          ('may be, asked', releasedUnchecked, null, 'en', 'yue', 'yue', 'yue'),
          ('has none', releasedUnchecked, null, null, null, 'cmn', null),
          // No language set is one way of being begun, too.
          ('auto', released, null, 'auto', null, 'auto', '-'),
          ('auto, since gone', released, null, null, null, 'auto', 'auto'),
          ('auto, since en', released, null, 'en', null, 'auto', 'auto'),
          // From before it was recorded, or from a model that takes none.
          ('not known', released, null, 'en', null, null, '-'),
        ]) {
      expect(
        goesOn(
          speaking(file),
          started,
          readIn,
          published: published,
          saved: saved,
        ),
        now,
        reason: '$why: $started for $readIn',
      );
    }
    // A model that takes no language.
    expect(goesOn(speaksOne, 'cmn', 'cmn'), isNull);
    expect(goesOn(speaksOne, null, 'yue'), isNull);
    expect(goesOn(speaksOne, null, null), '-');
    expect(goesOn(speaksOne, null, 'auto'), '-');
  });

  test('the language a saved read names, or none', () {
    for (final code in ['yue', 'zh', 'th', 'auto']) {
      expect(recordedReadLanguage({readLanguageOption: code}), code);
    }
    expect(recordedReadLanguage({}), isNull);
    // A read made before it was recorded has the load's document at most.
    expect(
      recordedReadLanguage({
        'load_document': {
          'load': {'language': 'en'},
        },
      }),
      isNull,
    );
    for (final bad in [null, '', 7, 'Cantonese', '../x']) {
      expect(
        recordedReadLanguage({readLanguageOption: bad}),
        isNull,
        reason: '$bad',
      );
    }
  });

  test('a Chinese the file does not name is marked, and why', () {
    expect(_of(ownFile).unsaidChinese, isTrue);
    expect(_of(ownFile).uncheckedFile, isFalse);
    expect(_of(releasedUnchecked).unsaidChinese, isTrue);
    expect(_of(releasedUnchecked).uncheckedFile, isTrue);
    expect(_of(releasedUnchecked, published: released).unsaidChinese, isFalse);
    expect(_of(releasedUnchecked, published: released).uncheckedFile, isFalse);
    expect(_of(ownFile, choice: 'en').unsaidChinese, isFalse);
  });

  test('the folded line and Render again name a changed language', () {
    final english = _of(released, published: released, choice: 'en');
    expect(english.folded, 'en');
    expect(english.renderAgainIn('yue'), 'en');
    expect(english.renderAgainIn('en'), isNull);
    expect(english.renderAgainIn(null), isNull);
    final cantonese = _of(released, published: released, choice: 'yue');
    expect(cantonese.folded, isNull);
    expect(cantonese.renderAgainIn('en'), 'yue');
  });

  test('a stored choice is a language code, or nothing', () {
    for (final code in ['yue', 'cmn', 'en', 'th', 'zh-HK']) {
      expect(storedReadLanguage(code), code);
    }
    for (final bad in [null, '', 7, true, 'Cantonese', 'zh hk', '../x', []]) {
      expect(storedReadLanguage(bad), isNull, reason: '$bad');
    }
  });

  test('the saved load.language, or none', () {
    expect(savedLoadLanguage({}), isNull);
    expect(savedLoadLanguage({'load': 7}), isNull);
    expect(
      savedLoadLanguage({
        'load': {'language': ''},
      }),
      isNull,
    );
    expect(
      savedLoadLanguage({
        'load': {'language': 'en'},
      }),
      'en',
    );
    // A saved language of a read is not a choice, and not the load's either.
    expect(
      savedLoadLanguage({
        'render': {'read_language': 'en'},
      }),
      isNull,
    );
  });

  test('Roll reads a sentence in the chosen language, or none', () {
    String? sentence(
      Map<String, Object?> file,
      String? choice, {
      Map<String, Object?>? capabilities,
    }) => previewSentence(
      capabilities == null
          ? _of(file, choice: choice)
          : readLanguageOf(
              schema: readLanguageSchema,
              capabilities: capabilities,
              choice: choice,
            ),
      choice: choice,
      unchosen: 'today',
    );
    expect(sentence(released, null), 'today');
    expect(sentence(threeChinese, null), 'today');
    expect(sentence(withMandarin, 'yue'), '你啱啱換嘅聲，聽落就係咁。');
    expect(sentence(withMandarin, 'cmn'), '你剛換的聲音，聽起來就是這樣。');
    expect(
      sentence(released, 'en'),
      'This is how the voice you rolled sounds.',
    );
    // Nobody has listened to a sentence in these.
    for (final code in _nine.skip(1)) {
      expect(sentence(released, code), isNull, reason: code);
    }
    expect(sentence(ownFile, 'zh'), 'today');
    // Refused or passed as a read of any text is.
    expect(sentence(released, 'cmn'), 'today');
    expect(sentence(released, 'ja', capabilities: speaksOne), 'today');
  });
}
