import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/display_language.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/offline_book_export.dart';
import 'package:ggtts_app/read_language.dart';
import 'package:ggtts_app/reader_ui_preferences.dart';
import 'package:ggtts_app/settings_page.dart';
import 'package:ggtts_app/settings_store.dart';

import 'read_control_integration_test.dart' show Harness;
import 'support/model_languages.dart';
import 'support/roboto.dart';

// The reading language in the reader (#1391): the control beside the voice,
// what Speak, Render, Roll and Export do with a choice, and the refusals.

final _english = lookupAppLocalizations(DisplayLanguage.english.locale);
final _hongKong = lookupAppLocalizations(DisplayLanguage.hongKong.locale);

const _control = Key('read_language');

Map<String, Object?> _model(
  Map<String, Object?> capabilities, [
  Map<String, Object?>? schema,
]) => {
  'stream_evidence': false,
  'schema': schema ?? readLanguageSchema,
  'capabilities': {
    ...capabilities,
    'stream_units': ['chunk'],
  },
};

PublishedModel _release(String id, {Map<String, Object?>? languages}) =>
    PublishedModel(
      id: id,
      title: id,
      description: '',
      engine: 'qwen3-tts',
      sizeBytes: 1,
      voices: 1,
      isDefault: id == 'hk-cantonese-1.7b',
      languages: ModelLanguages.parse(languages),
    );

final _releases = [
  _release('hk-cantonese-1.7b', languages: released),
  _release('hk-cantonese-1.7b-q8', languages: released),
  _release('hk-cantonese-0.6b', languages: released),
  _release('hk-cantonese-kitten-tq1', languages: speaksOne),
  _release('voxcpm2-2b-q4k', languages: speaksOne),
];

/// A model of the person's own, so nothing in the catalogue names its Chinese.
const _own = {
  'load': {'model': '/models/own.gguf'},
};

List<Map> _reads(Harness harness) => harness.events
    .whereType<Map>()
    .where((event) => event['kind'] == 'render_request')
    .toList();

Object? _sent(Map read) =>
    ((read['render'] as Map)['render'] as Map)['read_language'];

Text? _text(WidgetTester tester, String key) {
  final found = find.byKey(Key(key));
  return found.evaluate().isEmpty ? null : tester.widget<Text>(found);
}

DropdownButton<String> _field(WidgetTester tester) => tester.widget(
  find.descendant(
    of: find.byKey(_control),
    matching: find.byType(DropdownButton<String>),
  ),
);

/// What the closed control shows.
Finder _shows(String language) =>
    find.descendant(of: find.byKey(_control), matching: find.text(language));

Future<void> _openList(WidgetTester tester) async {
  final field = find.descendant(
    of: find.byKey(_control),
    matching: find.byType(DropdownButton<String>),
  );
  await tester.ensureVisible(field);
  await tester.pump();
  await tester.tap(field);
  await tester.pumpAndSettle();
}

Future<void> _pick(WidgetTester tester, String code) async {
  final item = find
      .descendant(
        of: find.byKey(Key('reading_language_$code')),
        matching: find.byType(Text),
      )
      .last;
  await tester.ensureVisible(item);
  await tester.pump();
  await tester.tap(item);
  await tester.pumpAndSettle();
}

Future<void> _choose(WidgetTester tester, String code) async {
  await _openList(tester);
  await _pick(tester, code);
}

/// The languages of the open list, in their order.
List<String> _listed(WidgetTester tester) {
  final items = find.byWidgetPredicate(
    (widget) =>
        widget is DropdownMenuItem &&
        widget.key is ValueKey<String> &&
        (widget.key! as ValueKey<String>).value.startsWith('reading_language_'),
  );
  final codes = <String>[];
  for (final element in items.evaluate()) {
    final code = ((element.widget.key!) as ValueKey<String>).value.substring(
      'reading_language_'.length,
    );
    if (!codes.contains(code)) codes.add(code);
  }
  return codes;
}

Future<void> _press(WidgetTester tester, Finder button) async {
  await tester.ensureVisible(button);
  await tester.pump();
  await tester.tap(button);
  await tester.pump();
}

/// One read, stopped once its worker has its documents.
Future<Map> _read(Harness harness, [String button = 'Speak']) async {
  final count = _reads(harness).length + 1;
  await harness.tap(button);
  await harness.waitFor('worker', count: count);
  harness.worker!.send('stopped');
  await harness.waitText('Read stopped.');
  await harness.waitSpeakReady();
  return _reads(harness).last;
}

/// Long enough for a read that should not start to have started.
Future<void> _settle(Harness harness) async {
  for (var i = 0; i < 8; i++) {
    await harness.tick();
  }
}

Future<Map<String, Object?>> _stored(Harness harness) async => (await harness
    .tester
    .runAsync(() => SettingsStore(harness.readerUiFile).load()))!;

/// The page asks for its model again with [settings], as after a change on the
/// settings page.
Future<void> _changeSettings(
  Harness harness,
  Map<String, Object?> settings,
) async {
  final tester = harness.tester;
  final open = find.byTooltip(_english.readerSettings).first;
  await tester.ensureVisible(open);
  await tester.tap(open);
  await tester.pumpAndSettle();
  harness.settings.value = settings;
  Navigator.of(tester.element(find.byType(SettingsPage))).pop(true);
  await tester.pumpAndSettle();
  await _settle(harness);
}

void main() {
  for (final id in [
    'hk-cantonese-1.7b',
    'hk-cantonese-1.7b-q8',
    'hk-cantonese-0.6b',
  ]) {
    for (final compared in [true, false]) {
      testWidgets('$id lists its ten languages, Cantonese first'
          '${compared ? '' : ', before the engine has compared its file'}', (
        tester,
      ) async {
        final harness = await Harness.start(
          tester,
          catalog: _releases,
          savedSettings: {
            'load': {'model': id},
          },
          model: (_) =>
              _model(speaking(compared ? released : releasedUnchecked)),
        );
        try {
          expect(_shows('Cantonese'), findsOneWidget);
          expect(find.byKey(const Key('language_note')), findsNothing);
          await _openList(tester);
          expect(_listed(tester), [
            'yue', 'en', 'de', 'it', 'pt', 'es', 'ja', 'ko', 'fr', 'ru', //
          ]);
          for (final name in ['English', 'German', 'Italian', 'Portuguese']) {
            expect(find.text(name), findsWidgets);
          }
          for (final name in ['Mandarin', 'Chinese']) {
            expect(find.text(name), findsNothing);
          }
          expect(
            find.text(
              'The model file lists these languages. ggtts has not checked '
              'how well it reads each one.',
            ),
            findsWidgets,
          );
        } finally {
          await harness.close();
        }
      });
    }
  }

  testWidgets(
    'a model that takes no language has no control, and one with none '
    'chosen reads as before',
    (tester) async {
      for (final id in ['hk-cantonese-kitten-tq1', 'voxcpm2-2b-q4k']) {
        final harness = await Harness.start(
          tester,
          catalog: _releases,
          savedSettings: {
            'load': {'model': id},
          },
          model: (_) => _model(speaksOne),
        );
        try {
          expect(find.byKey(_control), findsNothing, reason: id);
          expect(find.byKey(const Key('voice')), findsOneWidget, reason: id);
          final read = await _read(harness);
          expect(_sent(read), isNull, reason: id);
          expect(find.byKey(const Key('error')), findsNothing, reason: id);
        } finally {
          await harness.close();
        }
      }
    },
  );

  testWidgets('Speak and Render send the chosen language; the default and no '
      'choice send none', (tester) async {
    final harness = await Harness.start(
      tester,
      catalog: _releases,
      model: (_) => _model(speaking(releasedUnchecked)),
    );
    try {
      final plain = await _read(harness);
      expect(_sent(plain), isNull);
      await _choose(tester, 'ja');
      expect(_shows('Japanese'), findsOneWidget);
      final japanese = await _read(harness);
      expect(_sent(japanese), 'ja');
      expect(_sent(await _read(harness, 'Render')), 'ja');
      // Only the read's document differs, by the one key.
      expect(jsonEncode(japanese['load']), jsonEncode(plain['load']));
      ((japanese['render'] as Map)['render'] as Map).remove('read_language');
      expect(jsonEncode(japanese['render']), jsonEncode(plain['render']));
      await _choose(tester, 'yue');
      final again = await _read(harness);
      expect(jsonEncode(again['render']), jsonEncode(plain['render']));
      expect(jsonEncode(again['load']), jsonEncode(plain['load']));
    } finally {
      await harness.close();
    }
  });

  testWidgets(
    'with a language in the saved settings, Cantonese is asked for by '
    "the engine's own code",
    (tester) async {
      final harness = await Harness.start(
        tester,
        catalog: _releases,
        savedSettings: {
          'load': {'model': 'hk-cantonese-1.7b', 'language': 'en'},
          'render': {'read_language': 'ja'},
        },
        model: (_) => _model(speaking(releasedUnchecked)),
      );
      try {
        // The load answers, and a saved language of a read is not one.
        expect(_shows('English'), findsOneWidget);
        expect(_sent(await _read(harness)), isNull);
        await _choose(tester, 'yue');
        final read = await _read(harness);
        // This engine has not compared the file, so it knows the row as zh.
        expect(_sent(read), 'zh');
        expect(((read['load'] as Map)['load'] as Map)['language'], 'en');
        expect(jsonEncode(read['load']), isNot(contains('read_language')));
      } finally {
        await harness.close();
      }
    },
  );

  testWidgets('a saved load.language of auto shows that none is set', (
    tester,
  ) async {
    final harness = await Harness.start(
      tester,
      catalog: _releases,
      savedSettings: {
        'load': {'model': 'hk-cantonese-1.7b', 'language': 'auto'},
      },
      model: (_) => _model(speaking(released)),
    );
    try {
      expect(_shows('No language set'), findsOneWidget);
      await _choose(tester, 'yue');
      expect(_sent(await _read(harness)), 'yue');
      await _choose(tester, 'auto');
      expect(_sent(await _read(harness)), isNull);
      expect((await _stored(harness))['read_language'], isNull);
    } finally {
      await harness.close();
    }
  });

  testWidgets('a file with Cantonese beside its Chinese is read in Cantonese '
      'when nothing is chosen', (tester) async {
    final harness = await Harness.start(
      tester,
      savedSettings: _own,
      model: (_) => _model(speaking(threeChinese)),
    );
    try {
      expect(_shows('Cantonese'), findsOneWidget);
      expect(_sent(await _read(harness)), 'yue');
    } finally {
      await harness.close();
    }
  });

  for (final language in DisplayLanguage.values) {
    final strings = lookupAppLocalizations(language.locale);
    for (final (why, model, settings, choice, english, chinese)
        in <
          (
            String,
            Map<String, Object?>,
            Map<String, Object?>?,
            String,
            String,
            String,
          )
        >[
          (
            'a language the model lacks',
            released,
            null,
            'cmn',
            'This model cannot read Mandarin. Choose another language or another model.',
            '此模型不支援普通話。請選擇其他語言或其他模型。',
          ),
          (
            'a file that does not say which Chinese it speaks',
            ownFile,
            _own,
            'yue',
            'This model file does not say which Chinese it speaks. Choose another language or another model.',
            '此模型檔案沒有說明是哪一種中文。請選擇其他語言或其他模型。',
          ),
          (
            'a file with the size of a release, not compared',
            releasedUnchecked,
            _own,
            'yue',
            'This looks like a published model, but ggtts has not checked the file, so it cannot say which Chinese it speaks. Pick the published model in Model settings to be sure.',
            '此檔案看似已發佈的模型，但 ggtts 尚未核對，所以無法確定是哪一種中文。請在模型設定選擇已發佈的模型。',
          ),
        ]) {
      testWidgets('${language.tag}: $why is refused in words, and nothing is '
          'drawn', (tester) async {
        final harness = await Harness.start(
          tester,
          locale: language.locale,
          catalog: _releases,
          savedSettings: settings,
          readerUi: () async => _MemoryUi({'read_language': choice}),
          model: (_) => _model(speaking(model)),
        );
        try {
          final words = language == DisplayLanguage.english ? english : chinese;
          await _settle(harness);
          // Said beside the control before anything is pressed.
          expect(_text(tester, 'language_stop')?.data, words);
          expect(_shows(strings.readerLanguageName(choice)), findsOneWidget);
          for (final button in [strings.readerSpeak, strings.readerRender]) {
            await _press(tester, find.text(button));
            await _settle(harness);
            expect(_text(tester, 'error')?.data, words, reason: button);
            expect(_reads(harness), isEmpty, reason: button);
          }
          expect(find.byKey(const Key('language_read_anyway')), findsNothing);
          expect(find.byKey(const Key('language_cancel')), findsNothing);
          // Another language settles it.
          await _choose(tester, 'en');
          expect(find.byKey(const Key('error')), findsNothing);
          expect(find.byKey(const Key('language_stop')), findsNothing);
          await _press(tester, find.text(strings.readerSpeak));
          await harness.waitFor('worker');
          expect(_sent(_reads(harness).single), 'en');
          harness.worker!.send('stopped');
          await harness.waitText(strings.readerReadStopped);
        } finally {
          await harness.close();
        }
      });
    }

    testWidgets('${language.tag}: a model that cannot be told a language asks '
        'before it reads', (tester) async {
      final harness = await Harness.start(
        tester,
        locale: language.locale,
        catalog: _releases,
        savedSettings: {
          'load': {'model': 'hk-cantonese-kitten-tq1'},
        },
        readerUi: () async => _MemoryUi({'read_language': 'cmn'}),
        model: (_) => _model(speaksOne),
      );
      try {
        final (words, anyway, cancel) = language == DisplayLanguage.english
            ? (
                'This model cannot be told which language to read, so it may not read in Mandarin.',
                'Read anyway',
                'Cancel',
              )
            : ('此模型不能指定語言，未必會以普通話朗讀。', '仍然朗讀', '取消');
        await _press(tester, find.text(strings.readerSpeak));
        await _settle(harness);
        expect(_text(tester, 'error')?.data, words);
        expect(_reads(harness), isEmpty);
        await _press(tester, find.text(cancel));
        expect(find.byKey(const Key('error')), findsNothing);
        expect(_reads(harness), isEmpty);
        await _press(tester, find.text(strings.readerSpeak));
        await _settle(harness);
        await _press(tester, find.text(anyway));
        await harness.waitFor('worker');
        // The read names no language: the model takes none.
        expect(_sent(_reads(harness).single), isNull);
        harness.worker!.send('stopped');
        await harness.waitText(strings.readerReadStopped);
      } finally {
        await harness.close();
      }
    });
  }

  testWidgets('Read anyway lasts until the model or the choice changes, and '
      'keeps the choice', (tester) async {
    var model = _model(speaksOne);
    final ui = _MemoryUi({'read_language': 'cmn'});
    final harness = await Harness.start(
      tester,
      catalog: _releases,
      savedSettings: {
        'load': {'model': 'hk-cantonese-kitten-tq1'},
      },
      readerUi: () async => ui,
      model: (_) => model,
    );
    final anyway = find.byKey(const Key('language_read_anyway'));
    try {
      await harness.tap('Speak');
      await _settle(harness);
      await _press(tester, anyway);
      await harness.waitFor('worker');
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
      await harness.waitSpeakReady();
      // The same model and choice are not asked about again, for either button.
      expect(_sent(await _read(harness)), isNull);
      expect(_sent(await _read(harness, 'Render')), isNull);
      expect(ui.value['read_language'], 'cmn');

      await _changeSettings(harness, {
        'load': {'model': 'voxcpm2-2b-q4k'},
      });
      await harness.waitSpeakReady();
      await harness.tap('Speak');
      await _settle(harness);
      expect(anyway, findsOneWidget);
      expect(_reads(harness), hasLength(3));

      // The choice is still there for a model that takes one.
      model = _model(speaking(withMandarin));
      await _changeSettings(harness, _own);
      await harness.waitSpeakReady();
      expect(_shows('Mandarin'), findsOneWidget);
      expect(_sent(await _read(harness)), 'cmn');
    } finally {
      await harness.close();
    }
  });

  testWidgets('the choice survives a restart, beside the reader\'s other '
      'preferences', (tester) async {
    final dir = Directory.systemTemp.createTempSync('ggtts-language-');
    final file = File('${dir.path}${Platform.pathSeparator}reader-ui.json')
      ..writeAsStringSync(jsonEncode({'display_language': 'en'}));
    Future<Harness> open() async {
      final harness = await Harness.start(
        tester,
        catalog: _releases,
        readerUi: () async => SettingsStore(file),
        model: (_) => _model(speaking(released)),
      );
      for (var i = 0; i < 100 && _field(tester).onChanged == null; i++) {
        await harness.tick();
      }
      return harness;
    }

    var harness = await open();
    try {
      await _choose(tester, 'en');
      await _settle(harness);
    } finally {
      await harness.close();
    }
    final stored = jsonDecode(file.readAsStringSync()) as Map;
    expect(stored['read_language'], 'en');
    expect(stored['display_language'], 'en');
    harness = await open();
    try {
      expect(_shows('English'), findsOneWidget);
      expect(_sent(await _read(harness)), 'en');
      // The engine's settings never hold it.
      expect(jsonEncode(harness.settings.value), isNot(contains('language')));
    } finally {
      await harness.close();
      dir.deleteSync(recursive: true);
    }
  });

  testWidgets('no load is asked for with the choice, so none reaches the voice '
      "prepared for Android's text-to-speech", (tester) async {
    final loads = <String>[];
    final harness = await Harness.start(
      tester,
      catalog: _releases,
      readerUi: () async => _MemoryUi({'read_language': 'ko'}),
      model: (document) {
        loads.add(jsonEncode(document));
        return _model(speaking(released));
      },
    );
    try {
      await _settle(harness);
      expect(_sent(await _read(harness)), 'ko');
      await _changeSettings(harness, {
        'load': {'model': 'hk-cantonese-0.6b'},
      });
      await harness.waitSpeakReady();
      expect(_sent(await _read(harness)), 'ko');
      expect(loads, hasLength(greaterThanOrEqualTo(2)));
      for (final load in loads) {
        expect(load, isNot(contains('language')));
      }
    } finally {
      await harness.close();
    }
  });

  testWidgets(
    'a read asked for before the stored choice is known waits for it',
    (tester) async {
      final gate = Completer<void>();
      final harness = await Harness.start(
        tester,
        catalog: _releases,
        readerUi: () async {
          await gate.future;
          return _MemoryUi({'read_language': 'ko'});
        },
        model: (_) => _model(speaking(released)),
      );
      try {
        expect(_field(tester).onChanged, isNull);
        await harness.tap('Speak');
        await _settle(harness);
        expect(_reads(harness), isEmpty);
        gate.complete();
        await harness.waitFor('worker');
        expect(_sent(_reads(harness).single), 'ko');
        harness.worker!.send('stopped');
        await harness.waitText('Read stopped.');
      } finally {
        await harness.close();
      }
    },
  );

  testWidgets('unreadable preferences choose nothing', (tester) async {
    for (final readerUi in <Future<SettingsStore> Function()>[
      () async => throw const FileSystemException('planted'),
      () async => _MemoryUi({'read_language': 7}),
      () async => _MemoryUi({'read_language': 'Mandarin, please'}),
    ]) {
      final harness = await Harness.start(
        tester,
        catalog: _releases,
        readerUi: readerUi,
        model: (_) => _model(speaking(released)),
      );
      try {
        expect(_shows('Cantonese'), findsOneWidget);
        expect(_field(tester).onChanged, isNotNull);
        expect(_sent(await _read(harness)), isNull);
      } finally {
        await harness.close();
      }
    }
  });

  testWidgets('a refusal opens the folded panel, and leaves focus mode', (
    tester,
  ) async {
    final harness = await Harness.start(
      tester,
      catalog: _releases,
      collapseModelWhenReady: true,
      readerUi: () async => _MemoryUi({'read_language': 'cmn'}),
      model: (_) => _model(speaking(released)),
    );
    try {
      await _settle(harness);
      // Folded, the line still says which language is chosen.
      expect(find.byKey(_control), findsNothing);
      expect(_text(tester, 'folded_language')?.data, 'Mandarin');
      await harness.tap('Speak');
      await _settle(harness);
      expect(find.byKey(_control), findsOneWidget);
      expect(_shows('Mandarin'), findsOneWidget);

      await _press(tester, find.byKey(const Key('model_collapse')));
      await tester.pumpAndSettle();
      expect(find.byKey(_control), findsNothing);
      await _press(tester, find.byTooltip(_english.readerFocus).first);
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('focus_mode')), findsOneWidget);
      await tester.tap(find.byKey(const Key('focus_speak')));
      await _settle(harness);
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('focus_mode')), findsNothing);
      expect(find.byKey(_control), findsOneWidget);
      expect(_reads(harness), isEmpty);
    } finally {
      await harness.close();
    }
  });

  testWidgets('a model that cannot be told a language says so in the folded '
      'play area and in focus mode', (tester) async {
    final harness = await Harness.start(
      tester,
      catalog: _releases,
      collapseModelWhenReady: true,
      savedSettings: {
        'load': {'model': 'hk-cantonese-kitten-tq1'},
      },
      readerUi: () async => _MemoryUi({'read_language': 'cmn'}),
      model: (_) => _model(speaksOne),
    );
    const words =
        'This model cannot be told which language to read, so it may not read in Mandarin.';
    try {
      await _press(tester, find.byTooltip(_english.readerFocus).first);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('focus_speak')));
      await _settle(harness);
      expect(find.byKey(const Key('focus_mode')), findsOneWidget);
      expect(_text(tester, 'focus_error')?.data, words);
      expect(_text(tester, 'focus_error')?.maxLines, isNull);
      await tester.tap(find.byKey(const Key('language_cancel')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('focus_error')), findsNothing);
      await tester.tap(find.byTooltip(_english.readerLeaveFocus).first);
      await tester.pumpAndSettle();

      await _press(tester, find.byKey(const Key('player_collapse')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('player_play')).hitTestable());
      await _settle(harness);
      expect(_text(tester, 'collapsed_error')?.data, words);
      expect(_text(tester, 'collapsed_error')?.maxLines, isNull);
      await _press(tester, find.byKey(const Key('language_read_anyway')));
      await harness.waitFor('worker');
      expect(_sent(_reads(harness).single), isNull);
      harness.worker!.send('stopped');
      await _settle(harness);
    } finally {
      await harness.close();
    }
  });

  testWidgets(
    'Roll reads its preview in the chosen language, and rolls without '
    'one where it has no sentence',
    (tester) async {
      final harness = await Harness.start(
        tester,
        seedSalt: false,
        savedSettings: _own,
        model: (_) => _model(
          speaking(withMandarin),
          optionsSchema(['read_language', 'max_read_s', 'seed_salt']),
        ),
      );
      Future<Map> roll() async {
        final count = _reads(harness).length + 1;
        await _press(tester, find.byKey(const Key('roll_seed')));
        await harness.waitFor('worker', count: count);
        harness.worker!.send('stopped');
        await harness.waitText('Read stopped.');
        await harness.waitSpeakReady();
        return _reads(harness).last;
      }

      try {
        final plain = await roll();
        expect(plain['text'], _english.readerPreviewSentence);
        expect(_sent(plain), isNull);
        await _choose(tester, 'cmn');
        final mandarin = await roll();
        expect(mandarin['text'], '你剛換的聲音，聽起來就是這樣。');
        expect(_sent(mandarin), 'cmn');
        await _choose(tester, 'en');
        expect(
          (await roll())['text'],
          'This is how the voice you rolled sounds.',
        );
      } finally {
        await harness.close();
      }
    },
  );

  testWidgets('Roll in a language with no sentence changes the voice and reads '
      'nothing; in one the model lacks it says so', (tester) async {
    final harness = await Harness.start(
      tester,
      catalog: _releases,
      model: (_) => _model(
        speaking(released),
        optionsSchema(['read_language', 'max_read_s', 'seed_salt']),
      ),
    );
    try {
      await _choose(tester, 'ja');
      final before = _text(tester, 'read_seed')?.data;
      await _press(tester, find.byKey(const Key('roll_seed')));
      await _settle(harness);
      expect(_text(tester, 'read_seed')?.data, isNot(before));
      expect(_reads(harness), isEmpty);
      expect(find.byKey(const Key('error')), findsNothing);
    } finally {
      await harness.close();
    }
    final refused = await Harness.start(
      tester,
      catalog: _releases,
      readerUi: () async => _MemoryUi({'read_language': 'cmn'}),
      model: (_) => _model(
        speaking(released),
        optionsSchema(['read_language', 'max_read_s', 'seed_salt']),
      ),
    );
    try {
      await _press(tester, find.byKey(const Key('roll_seed')));
      await _settle(refused);
      expect(
        _text(tester, 'error')?.data,
        _english.readerLanguageMissing('Mandarin'),
      );
      expect(_reads(refused), isEmpty);
    } finally {
      await refused.close();
    }
  });

  testWidgets(
    'Render again names the language it renders in when that changed',
    (tester) async {
      final harness = await Harness.start(
        tester,
        realPending: true,
        replayTesting: true,
        replayPlay: (_) async {},
        // A replay key needs model files that exist, so this names none.
        savedSettings: const {},
        catalog: const [],
        model: (_) => _model(speaking(withMandarin)),
      );
      try {
        await harness.speak();
        await harness.waitFor('worker');
        harness.worker!.send('done');
        await harness.waitSpeakReady();
        await harness.speak();
        await harness.waitText('Playing the saved read…');
        await harness.tap('Stop');
        await harness.waitText('Replay stopped.');
        await harness.waitSpeakReady();
        expect(find.text('Render again'), findsOneWidget);
        await _choose(tester, 'cmn');
        expect(find.text('Render again'), findsNothing);
        await harness.tap('Render again in Mandarin');
        await harness.waitFor('worker', count: 2);
        expect(_sent(_reads(harness).last), 'cmn');
        harness.worker!.send('stopped');
        await harness.waitText('Read stopped.');
      } finally {
        await harness.close();
      }
    },
  );

  for (final language in DisplayLanguage.values) {
    testWidgets(
      '${language.tag}: an export does not start in a language of the '
      "reader's own, and does in the model's",
      (tester) async {
        final strings = lookupAppLocalizations(language.locale);
        var picks = 0, exports = 0;
        final harness = await Harness.start(
          tester,
          locale: language.locale,
          catalog: _releases,
          offlineExportEnabled: true,
          offlineBookPicker: () async {
            picks++;
            return null;
          },
          offlineExportFactory: () {
            exports++;
            return _neverExports();
          },
          model: (_) => _model(speaking(released)),
        );
        try {
          final export = find.byKey(const Key('export_book'));
          await _press(tester, export);
          await _settle(harness);
          expect(picks, 1);
          await _choose(tester, 'en');
          await _press(tester, export);
          await _settle(harness);
          expect(
            _text(tester, 'error')?.data,
            language == DisplayLanguage.english
                ? 'Exporting in a chosen language is not available yet.'
                : '暫時未能以所選語言匯出。',
          );
          expect((picks, exports), (1, 0));
          await _choose(tester, 'yue');
          expect(find.byKey(const Key('error')), findsNothing);
          await _press(tester, export);
          await _settle(harness);
          expect(picks, 2);
          expect(find.text(strings.readerReadAnyway), findsNothing);
        } finally {
          await harness.close();
        }
      },
    );
  }

  testWidgets('an export with a model that cannot be told a language asks '
      'first', (tester) async {
    var picks = 0;
    final harness = await Harness.start(
      tester,
      catalog: _releases,
      savedSettings: {
        'load': {'model': 'hk-cantonese-kitten-tq1'},
      },
      readerUi: () async => _MemoryUi({'read_language': 'cmn'}),
      offlineExportEnabled: true,
      offlineBookPicker: () async {
        picks++;
        return null;
      },
      offlineExportFactory: _neverExports,
      model: (_) => _model(speaksOne),
    );
    try {
      await _press(tester, find.byKey(const Key('export_book')));
      await _settle(harness);
      expect(picks, 0);
      await _press(tester, find.byKey(const Key('language_read_anyway')));
      await _settle(harness);
      expect(picks, 1);
      expect(_reads(harness), isEmpty);
    } finally {
      await harness.close();
    }
  });

  testWidgets('the control is off while a read runs', (tester) async {
    final harness = await Harness.start(
      tester,
      catalog: _releases,
      model: (_) => _model(speaking(released)),
    );
    try {
      expect(_field(tester).onChanged, isNotNull);
      await harness.speak();
      await harness.waitFor('worker');
      expect(_field(tester).onChanged, isNull);
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
      await harness.waitSpeakReady();
      expect(_field(tester).onChanged, isNotNull);
    } finally {
      await harness.close();
    }
  });

  testWidgets('a benchmark reads in the language of the load, with the control '
      'off, whatever is chosen', (tester) async {
    final harness = await Harness.start(
      tester,
      catalog: _releases,
      // Speak would be refused.
      readerUi: () async => _MemoryUi({'read_language': 'cmn'}),
      model: (_) => _model(speaking(released)),
    );
    try {
      await _settle(harness);
      await _press(tester, find.byTooltip(_english.readerBenchmarkTooltip));
      await tester.pumpAndSettle();
      await tester.tap(find.text(_english.readerThreeRuns));
      await tester.pump();
      await harness.waitFor('worker');
      expect(_sent(_reads(harness).single), isNull);
      expect(_field(tester).onChanged, isNull);
      expect(find.byKey(const Key('error')), findsNothing);
      await tester.tap(find.text(_english.readerStopBenchmark));
      await tester.pump();
      harness.worker!.send('stopped');
      await harness.waitText(_english.readerBenchmarkReport);
    } finally {
      await harness.close();
    }
  });

  testWidgets(
    'a Chinese the file does not name is shown as Chinese, with why',
    (tester) async {
      for (final (file, note) in [
        (ownFile, 'This model file does not say which Chinese it speaks.'),
        (releasedUnchecked, _english.readerLanguageUnchecked),
      ]) {
        final harness = await Harness.start(
          tester,
          catalog: _releases,
          savedSettings: _own,
          model: (_) => _model(speaking(file)),
        );
        try {
          expect(_shows('Chinese'), findsOneWidget);
          expect(_text(tester, 'language_note')?.data, note);
          expect(_sent(await _read(harness)), isNull);
        } finally {
          await harness.close();
        }
      }
    },
  );

  group('layout', () {
    setUpAll(loadRoboto);

    Future<Harness> show(
      WidgetTester tester,
      Size size, {
      double textScale = 1,
      Locale? locale,
      bool folded = false,
      String choice = 'cmn',
      Map<String, Object?>? file,
    }) async {
      final harness = await Harness.start(
        tester,
        viewSize: size,
        textScale: textScale,
        locale: locale,
        catalog: _releases,
        collapseModelWhenReady: folded,
        readerUi: () async => _MemoryUi({'read_language': choice}),
        model: (_) => _model(speaking(file ?? released)),
      );
      await _settle(harness);
      return harness;
    }

    // Galaxy Z Fold3, folded and unfolded, at its default density.
    const narrow = Size(317, 864), wide = Size(960, 900);

    testWidgets('a narrow reader has the language under the voice', (
      tester,
    ) async {
      final harness = await show(tester, narrow);
      try {
        final voice = tester.getRect(find.byKey(const Key('voice')));
        final language = tester.getRect(find.byKey(_control));
        expect(language.top, greaterThanOrEqualTo(voice.bottom));
        expect(language.left, voice.left);
        expect(language.right, voice.right);
        expect(tester.takeException(), isNull);
      } finally {
        await harness.close();
      }
    });

    testWidgets('a wide reader has it beside the voice', (tester) async {
      final harness = await show(tester, wide);
      try {
        final voice = tester.getRect(find.byKey(const Key('voice')));
        final language = tester.getRect(find.byKey(_control));
        expect(language.left, greaterThan(voice.right));
        expect(language.top, lessThan(voice.bottom));
        expect(tester.takeException(), isNull);
      } finally {
        await harness.close();
      }
    });

    for (final language in DisplayLanguage.values) {
      for (final size in [narrow, wide]) {
        testWidgets('${language.tag}: large text fits a ${size.width.round()} '
            'wide reader, its list and its refusal', (tester) async {
          final harness = await show(
            tester,
            size,
            textScale: 2,
            locale: language.locale,
          );
          final strings = lookupAppLocalizations(language.locale);
          try {
            expect(tester.takeException(), isNull);
            await _press(tester, find.text(strings.readerSpeak));
            await _settle(harness);
            expect(tester.takeException(), isNull);
            expect(
              _text(tester, 'error')?.data,
              strings.readerLanguageMissing(strings.readerLanguageName('cmn')),
            );
            await _openList(tester);
            expect(tester.takeException(), isNull);
            await _pick(tester, 'pt');
            expect(_shows(strings.readerLanguageName('pt')), findsOneWidget);
            expect(tester.takeException(), isNull);
          } finally {
            await harness.close();
          }
        });
      }
    }

    for (final language in DisplayLanguage.values) {
      for (final place in ['card', 'folded play area', 'focus mode']) {
        testWidgets('${language.tag}: with large text in a narrow reader, the '
            '$place can be answered', (tester) async {
          final harness = await show(
            tester,
            narrow,
            textScale: 2,
            locale: language.locale,
            file: speaksOne,
          );
          try {
            switch (place) {
              case 'card':
                await _press(
                  tester,
                  find.text(
                    lookupAppLocalizations(language.locale).readerSpeak,
                  ),
                );
              case 'folded play area':
                await _press(tester, find.byKey(const Key('player_collapse')));
                await tester.pumpAndSettle();
                await tester.tap(
                  find.byKey(const Key('player_play')).hitTestable(),
                );
              case 'focus mode':
                await _press(tester, find.byKey(const Key('enter_focus')));
                await tester.pumpAndSettle();
                await tester.tap(find.byKey(const Key('focus_speak')));
            }
            await _settle(harness);
            await tester.pumpAndSettle();
            expect(tester.takeException(), isNull);
            // Both buttons are on screen, without a scroll.
            final cancel = find.byKey(const Key('language_cancel'));
            expect(cancel.hitTestable(), findsOneWidget);
            expect(
              find.byKey(const Key('language_read_anyway')).hitTestable(),
              findsOneWidget,
            );
            await tester.tap(cancel);
            await tester.pumpAndSettle();
            expect(cancel, findsNothing);
            expect(_reads(harness), isEmpty);
          } finally {
            await harness.close();
          }
        });
      }
    }

    for (final (size, scale) in [(narrow, 1.0), (narrow, 2.0), (wide, 1.0)]) {
      testWidgets('the folded line shows a chosen language whole, at '
          '${size.width.round()} wide and text scale $scale', (tester) async {
        // Portuguese is the longest name.
        final harness = await show(
          tester,
          size,
          textScale: scale,
          folded: true,
          choice: 'pt',
        );
        try {
          final name = find.byKey(const Key('folded_language'));
          expect(_text(tester, 'folded_language')?.data, 'Portuguese');
          expect(_text(tester, 'folded_language')?.overflow, isNull);
          final box = tester.getRect(name);
          final line = tester.getRect(find.byKey(const Key('model_line')));
          expect(line.left <= box.left && box.right <= line.right, isTrue);
          final painter = TextPainter(
            text: TextSpan(
              text: 'Portuguese',
              style: DefaultTextStyle.of(tester.element(name)).style
                  .merge(_text(tester, 'folded_language')?.style),
            ),
            textDirection: TextDirection.ltr,
            textScaler: TextScaler.linear(scale),
          )..layout();
          expect(box.width, greaterThanOrEqualTo(painter.width - 1));
          painter.dispose();
          expect(tester.takeException(), isNull);
        } finally {
          await harness.close();
        }
      });
    }

    testWidgets('the folded line names no language nobody changed', (
      tester,
    ) async {
      final harness = await show(tester, narrow, folded: true, choice: 'yue');
      try {
        expect(find.byKey(const Key('model_line')), findsOneWidget);
        expect(find.byKey(const Key('folded_language')), findsNothing);
      } finally {
        await harness.close();
      }
    });
  });

  test('every string of the reading language is written in both languages', () {
    expect(_hongKong.readerReadingLanguage, '朗讀語言');
    expect(
      [
        for (final code in [
          'yue', 'cmn', 'zh', 'en', 'ja', 'ko', //
          'de', 'fr', 'ru', 'pt', 'es', 'it', 'auto',
        ])
          _hongKong.readerLanguageName(code),
      ],
      [
        '廣東話', '普通話', '中文', '英文', '日文', '韓文', //
        '德文', '法文', '俄文', '葡萄牙文', '西班牙文', '意大利文', '沒有指定語言',
      ],
    );
    expect(_hongKong.readerRenderAgainIn('普通話'), '以普通話重新生成');
    expect(
      _hongKong.readerLanguagesListed,
      '以下是模型檔案列出的語言。ggtts 未有核實每種語言的朗讀效果。',
    );
    // A code from a later version is shown as it is.
    expect(_english.readerLanguageName('th'), 'th');
  });

  test('a failed save leaves the preferences usable', () async {
    final ui = ReaderUiPreferences(
      () async => throw const FileSystemException('planted'),
    );
    await expectLater(
      ui.update({readLanguagePreference: 'en'}),
      throwsA(isA<FileSystemException>()),
    );
    await ui.settled;
  });
}

class _MemoryUi extends SettingsStore {
  _MemoryUi(this.value) : super(File('unused'));
  Map<String, Object?> value;
  @override
  Future<Map<String, Object?>> load() async => Map.of(value);
  @override
  Future<void> save(Map<String, Object?> document) async =>
      value = Map.of(document);
}

OfflineBookExport _neverExports() => OfflineBookExport.forTesting(
  () => 1,
  (_) {},
  (_) {},
  (_, _, _, _, _, _) => Future.error(GgttsException(-5, 'not expected')),
);
