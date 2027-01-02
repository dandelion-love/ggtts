import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/display_language.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:ggtts_app/main.dart' show ReadPage;
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/read_language.dart';
import 'package:ggtts_app/reader_ui_preferences.dart';
import 'package:ggtts_app/settings_store.dart';

import 'read_control_integration_test.dart' show Harness;
import 'support/model_languages.dart';
import 'support/reader_language.dart';
import 'support/roboto.dart';
import 'support/reader_menu.dart';

// The reading language in the reader (#1391): the control beside the voice,
// what Speak, Render, Roll and Export do with a choice, and the refusals.

final _english = lookupAppLocalizations(DisplayLanguage.english.locale);
final _hongKong = lookupAppLocalizations(DisplayLanguage.hongKong.locale);

List<Map> _reads(Harness harness) => harness.events
    .whereType<Map>()
    .where((event) => event['kind'] == 'render_request')
    .toList();

Object? _sent(Map read) =>
    ((read['render'] as Map)['render'] as Map)['read_language'];

DropdownButton<String> _field(WidgetTester tester) => tester.widget(
  find.descendant(
    of: find.byKey(languageControl),
    matching: find.byType(DropdownButton<String>),
  ),
);

/// What the closed control shows.
Finder _shows(String language) => find.descendant(
  of: find.byKey(languageControl),
  matching: find.text(language),
);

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

Future<Map<String, Object?>> _stored(Harness harness) async => (await harness
    .tester
    .runAsync(() => SettingsStore(harness.readerUiFile).load()))!;

void main() {
  for (final (id, mandarin) in [
    ('hk-cantonese-1.7b', true),
    ('hk-cantonese-1.7b-q8', true),
    ('hk-cantonese-1.7b-v0.0.5', false),
    ('hk-cantonese-1.7b-v0.0.5-q8', false),
    ('hk-cantonese-0.6b', false),
  ]) {
    for (final compared in [true, false]) {
      testWidgets('$id lists its ${mandarin ? 'eleven' : 'ten'} languages, '
          'Cantonese first'
          '${compared ? '' : ', before the engine has compared its file'}', (
        tester,
      ) async {
        final harness = await Harness.start(
          tester,
          catalog: releases,
          savedSettings: {
            'load': {'model': id},
          },
          model: (_) => modelStatement(
            speaking(switch ((mandarin, compared)) {
              (true, true) => releasedWithMandarin,
              (true, false) => withMandarinUnchecked,
              (false, true) => released,
              (false, false) => releasedUnchecked,
            }),
          ),
        );
        try {
          expect(_shows('Cantonese'), findsOneWidget);
          expect(find.byKey(const Key('language_note')), findsNothing);
          await openLanguages(tester);
          expect(_listed(tester), [
            'yue', if (mandarin) 'cmn', //
            'en', 'de', 'it', 'pt', 'es', 'ja', 'ko', 'fr', 'ru', //
          ]);
          for (final name in ['English', 'German', 'Italian', 'Portuguese']) {
            expect(find.text(name), findsWidgets);
          }
          expect(find.text('Mandarin'), mandarin ? findsWidgets : findsNothing);
          expect(find.text('Chinese'), findsNothing);
          // The longer list is scrolled to its end.
          await tester.drag(
            find.byKey(const Key('reading_language_de')).last,
            const Offset(0, -400),
          );
          await tester.pumpAndSettle();
          expect(
            find.text(
              'ggtts has not checked how well this model reads each language.',
            ),
            findsWidgets,
          );
        } finally {
          await harness.close();
        }
      });
    }
  }

  for (final (language, note) in [
    (
      DisplayLanguage.english,
      'ggtts has not checked how well this model reads each language.',
    ),
    (DisplayLanguage.hongKong, 'ggtts 未有核實此模型朗讀各種語言的效果。'),
  ]) {
    testWidgets('${language.tag}: the line under the list is true of a file '
        'that lists no language', (tester) async {
      final harness = await Harness.start(
        tester,
        locale: language.locale,
        catalog: releases,
        savedSettings: ownModel,
        model: (_) => modelStatement(speaking(noTable)),
      );
      try {
        await openLanguages(tester);
        expect(_listed(tester), ['zh']);
        // It is not said to be the file that lists Chinese.
        final under = find.descendant(
          of: find.byKey(const Key('reading_languages_listed')),
          matching: find.byType(Text),
        );
        expect(tester.widget<Text>(under.last).data, note);
      } finally {
        await harness.close();
      }
    });
  }

  testWidgets('a read asked for before the catalogue is known waits for it', (
    tester,
  ) async {
    final catalog = Completer<List<PublishedModel>>();
    final harness = await Harness.start(
      tester,
      catalog: catalog.future,
      savedSettings: {
        'load': {'model': 'hk-cantonese-1.7b'},
      },
      readerUi: () async => MemoryUi({'read_language': 'yue'}),
      // Only the catalogue knows that its Chinese is Cantonese.
      model: (_) => modelStatement(speaking(releasedUnchecked)),
    );
    try {
      await harness.tap('Speak');
      await settle(harness);
      expect(find.byKey(const Key('error')), findsNothing);
      expect(_reads(harness), isEmpty);
      catalog.complete(releases);
      await harness.waitFor('worker');
      expect(_shows('Cantonese'), findsOneWidget);
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
    } finally {
      await harness.close();
    }
  });

  testWidgets('a Roll before the catalogue is known waits for it', (
    tester,
  ) async {
    final catalog = Completer<List<PublishedModel>>();
    final harness = await Harness.start(
      tester,
      catalog: catalog.future,
      savedSettings: {
        'load': {'model': 'hk-cantonese-1.7b'},
      },
      readerUi: () async => MemoryUi({'read_language': 'yue'}),
      model: (_) => modelStatement(
        speaking(releasedUnchecked),
        optionsSchema(['read_language', 'max_read_s', 'seed_salt']),
      ),
    );
    try {
      await press(tester, find.byKey(const Key('roll_seed')));
      await settle(harness);
      expect(_reads(harness), isEmpty);
      catalog.complete(releases);
      await harness.waitFor('worker');
      // The sentence for Cantonese, not the one for no language.
      expect(_reads(harness).single['text'], '你啱啱換嘅聲，聽落就係咁。');
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
    } finally {
      await harness.close();
    }
  });

  testWidgets(
    'a model that takes no language has no control, and one with none '
    'chosen reads as before',
    (tester) async {
      for (final id in ['hk-cantonese-kitten-tq1', 'voxcpm2-2b-q4k']) {
        final harness = await Harness.start(
          tester,
          catalog: releases,
          savedSettings: {
            'load': {'model': id},
          },
          model: (_) => modelStatement(speaksOne),
        );
        try {
          expect(find.byKey(languageControl), findsNothing, reason: id);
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

  testWidgets('Speak and Render send only a chosen language', (tester) async {
    final harness = await Harness.start(
      tester,
      catalog: releases,
      model: (_) => modelStatement(speaking(releasedUnchecked)),
    );
    try {
      final plain = await _read(harness);
      expect(_sent(plain), isNull);
      await chooseLanguage(tester, 'ja');
      expect(_shows('Japanese'), findsOneWidget);
      final japanese = await _read(harness);
      expect(_sent(japanese), 'ja');
      expect(_sent(await _read(harness, 'Render')), 'ja');
      // Only the read's document differs, by the one key.
      expect(jsonEncode(japanese['load']), jsonEncode(plain['load']));
      ((japanese['render'] as Map)['render'] as Map).remove('read_language');
      expect(jsonEncode(japanese['render']), jsonEncode(plain['render']));
      await chooseLanguage(tester, 'yue');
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
        catalog: releases,
        savedSettings: {
          'load': {'model': 'hk-cantonese-1.7b', 'language': 'en'},
          'render': {'read_language': 'ja'},
        },
        model: (_) => modelStatement(speaking(releasedUnchecked)),
      );
      try {
        // The load answers, and a saved language of a read is not one.
        expect(_shows('English'), findsOneWidget);
        expect(_sent(await _read(harness)), isNull);
        await chooseLanguage(tester, 'yue');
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
      catalog: releases,
      savedSettings: {
        'load': {'model': 'hk-cantonese-1.7b', 'language': 'auto'},
      },
      model: (_) => modelStatement(speaking(released)),
    );
    try {
      expect(_shows('No language set'), findsOneWidget);
      await chooseLanguage(tester, 'yue');
      expect(_sent(await _read(harness)), 'yue');
      await chooseLanguage(tester, 'auto');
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
      savedSettings: ownModel,
      model: (_) => modelStatement(speaking(threeChinese)),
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
            ownModel,
            'yue',
            'This model file does not say which Chinese it speaks. Choose another language or another model.',
            '此模型檔案沒有說明是哪一種中文。請選擇其他語言或其他模型。',
          ),
          (
            'a file with the size of a release, not compared',
            releasedUnchecked,
            ownModel,
            'yue',
            'This looks like a published model, but ggtts has not checked the file, so it cannot say which Chinese it speaks. Pick the published model in Model settings to be sure.',
            '此檔案看似已發佈的模型，但 ggtts 尚未核對，所以無法確定是哪一種中文。請在模型設定選擇已發佈的模型。',
          ),
          // Its Chinese may be the chosen one, so it is not said to lack it.
          (
            'Mandarin on a file with Cantonese beside a Chinese it does not name',
            besideCantonese,
            ownModel,
            'cmn',
            'This model file does not say which Chinese it speaks. Choose another language or another model.',
            '此模型檔案沒有說明是哪一種中文。請選擇其他語言或其他模型。',
          ),
          (
            'Cantonese on a file with Mandarin beside a Chinese it does not name',
            besideMandarin,
            ownModel,
            'yue',
            'This model file does not say which Chinese it speaks. Choose another language or another model.',
            '此模型檔案沒有說明是哪一種中文。請選擇其他語言或其他模型。',
          ),
        ]) {
      testWidgets('${language.tag}: $why is refused in words, and nothing is '
          'drawn', (tester) async {
        final harness = await Harness.start(
          tester,
          locale: language.locale,
          catalog: releases,
          savedSettings: settings,
          readerUi: () async => MemoryUi({'read_language': choice}),
          model: (_) => modelStatement(speaking(model)),
        );
        try {
          final words = language == DisplayLanguage.english ? english : chinese;
          await settle(harness);
          // Said beside the control before anything is pressed.
          expect(textOf(tester, 'language_stop')?.data, words);
          expect(_shows(strings.readerLanguageName(choice)), findsOneWidget);
          for (final button in [strings.readerSpeak, strings.readerRender]) {
            await press(tester, find.text(button));
            await settle(harness);
            expect(textOf(tester, 'error')?.data, words, reason: button);
            expect(_reads(harness), isEmpty, reason: button);
          }
          expect(find.byKey(const Key('language_read_anyway')), findsNothing);
          expect(find.byKey(const Key('language_cancel')), findsNothing);
          // Another language settles it.
          await chooseLanguage(tester, 'en');
          expect(find.byKey(const Key('error')), findsNothing);
          expect(find.byKey(const Key('language_stop')), findsNothing);
          await press(tester, find.text(strings.readerSpeak));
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
        catalog: releases,
        savedSettings: {
          'load': {'model': 'hk-cantonese-kitten-tq1'},
        },
        readerUi: () async => MemoryUi({'read_language': 'cmn'}),
        model: (_) => modelStatement(speaksOne),
      );
      try {
        final (words, anyway, cancel) = language == DisplayLanguage.english
            ? (
                'This model cannot be told which language to read, so it may not read in Mandarin.',
                'Read anyway',
                'Cancel',
              )
            : ('此模型不能指定語言，未必會以普通話朗讀。', '仍然朗讀', '取消');
        await press(tester, find.text(strings.readerSpeak));
        await settle(harness);
        expect(textOf(tester, 'error')?.data, words);
        expect(_reads(harness), isEmpty);
        await press(tester, find.text(cancel));
        expect(find.byKey(const Key('error')), findsNothing);
        expect(_reads(harness), isEmpty);
        await press(tester, find.text(strings.readerSpeak));
        await settle(harness);
        await press(tester, find.text(anyway));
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

  testWidgets('Read anyway lasts until the model or the choice changes', (
    tester,
  ) async {
    var model = modelStatement(speaksOne);
    final ui = MemoryUi({'read_language': 'cmn'});
    final harness = await Harness.start(
      tester,
      catalog: releases,
      savedSettings: {
        'load': {'model': 'hk-cantonese-kitten-tq1'},
      },
      readerUi: () async => ui,
      model: (_) => model,
    );
    final anyway = find.byKey(const Key('language_read_anyway'));
    try {
      await harness.tap('Speak');
      await settle(harness);
      await press(tester, anyway);
      await harness.waitFor('worker');
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
      await harness.waitSpeakReady();
      // The same model and choice are not asked about again, for either button.
      expect(_sent(await _read(harness)), isNull);
      expect(_sent(await _read(harness, 'Render')), isNull);
      expect(ui.value['read_language'], 'cmn');

      await changeSettings(harness, {
        'load': {'model': 'voxcpm2-2b-q4k'},
      });
      await harness.waitSpeakReady();
      await harness.tap('Speak');
      await settle(harness);
      expect(anyway, findsOneWidget);
      expect(_reads(harness), hasLength(3));

      // The choice is still there for a model that takes one.
      model = modelStatement(speaking(withMandarin));
      await changeSettings(harness, ownModel);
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
        catalog: releases,
        readerUi: () async => SettingsStore(file),
        model: (_) => modelStatement(speaking(released)),
      );
      for (var i = 0; i < 100 && _field(tester).onChanged == null; i++) {
        await harness.tick();
      }
      return harness;
    }

    var harness = await open();
    try {
      await chooseLanguage(tester, 'en');
      // The write is a real one, so wait for the page to say that it is done.
      final page = tester.state(find.byType(ReadPage)) as dynamic;
      var settled = false;
      (page.readerUiSettled as Future<void>).whenComplete(() => settled = true);
      for (var i = 0; i < 300 && !settled; i++) {
        await harness.tick();
      }
      expect(settled, isTrue, reason: 'the preference writes settled');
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
      catalog: releases,
      readerUi: () async => MemoryUi({'read_language': 'ko'}),
      model: (document) {
        loads.add(jsonEncode(document));
        return modelStatement(speaking(released));
      },
    );
    try {
      await settle(harness);
      expect(_sent(await _read(harness)), 'ko');
      await changeSettings(harness, {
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
        catalog: releases,
        readerUi: () async {
          await gate.future;
          return MemoryUi({'read_language': 'ko'});
        },
        model: (_) => modelStatement(speaking(released)),
      );
      try {
        expect(_field(tester).onChanged, isNull);
        await harness.tap('Speak');
        await settle(harness);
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
      () async => MemoryUi({'read_language': 7}),
      () async => MemoryUi({'read_language': 'Mandarin, please'}),
    ]) {
      final harness = await Harness.start(
        tester,
        catalog: releases,
        readerUi: readerUi,
        model: (_) => modelStatement(speaking(released)),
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
      catalog: releases,
      collapseModelWhenReady: true,
      readerUi: () async => MemoryUi({'read_language': 'cmn'}),
      model: (_) => modelStatement(speaking(released)),
    );
    try {
      await settle(harness);
      // Folded, the line still says which language is chosen.
      expect(find.byKey(languageControl), findsNothing);
      expect(textOf(tester, 'folded_language')?.data, 'Mandarin');
      await harness.tap('Speak');
      await settle(harness);
      expect(find.byKey(languageControl), findsOneWidget);
      expect(_shows('Mandarin'), findsOneWidget);

      await press(tester, find.byKey(const Key('model_collapse')));
      await tester.pumpAndSettle();
      expect(find.byKey(languageControl), findsNothing);
      await press(tester, find.byTooltip(_english.readerFocus).first);
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('focus_mode')), findsOneWidget);
      await tester.tap(find.byKey(const Key('focus_speak')));
      await settle(harness);
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('focus_mode')), findsNothing);
      expect(find.byKey(languageControl), findsOneWidget);
      expect(_reads(harness), isEmpty);
    } finally {
      await harness.close();
    }
  });

  testWidgets('a model that cannot be told a language says so in the folded '
      'play area and in focus mode', (tester) async {
    final harness = await Harness.start(
      tester,
      catalog: releases,
      collapseModelWhenReady: true,
      savedSettings: {
        'load': {'model': 'hk-cantonese-kitten-tq1'},
      },
      readerUi: () async => MemoryUi({'read_language': 'cmn'}),
      model: (_) => modelStatement(speaksOne),
    );
    const words =
        'This model cannot be told which language to read, so it may not read in Mandarin.';
    try {
      await press(tester, find.byTooltip(_english.readerFocus).first);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('focus_speak')));
      await settle(harness);
      expect(find.byKey(const Key('focus_mode')), findsOneWidget);
      expect(textOf(tester, 'focus_error')?.data, words);
      expect(textOf(tester, 'focus_error')?.maxLines, isNull);
      await tester.tap(find.byKey(const Key('language_cancel')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('focus_error')), findsNothing);
      await tester.tap(find.byTooltip(_english.readerLeaveFocus).first);
      await tester.pumpAndSettle();

      await foldControls(tester);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('player_play')).hitTestable());
      await settle(harness);
      expect(textOf(tester, 'collapsed_error')?.data, words);
      expect(textOf(tester, 'collapsed_error')?.maxLines, isNull);
      await press(tester, find.byKey(const Key('language_read_anyway')));
      await harness.waitFor('worker');
      expect(_sent(_reads(harness).single), isNull);
      harness.worker!.send('stopped');
      await settle(harness);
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
        savedSettings: ownModel,
        model: (_) => modelStatement(
          speaking(withMandarin),
          optionsSchema(['read_language', 'max_read_s', 'seed_salt']),
        ),
      );
      Future<Map> roll() async {
        final count = _reads(harness).length + 1;
        await press(tester, find.byKey(const Key('roll_seed')));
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
        await chooseLanguage(tester, 'cmn');
        final mandarin = await roll();
        expect(mandarin['text'], '你剛換的聲音，聽起來就是這樣。');
        expect(_sent(mandarin), 'cmn');
        await chooseLanguage(tester, 'en');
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
      catalog: releases,
      model: (_) => modelStatement(
        speaking(released),
        optionsSchema(['read_language', 'max_read_s', 'seed_salt']),
      ),
    );
    try {
      await chooseLanguage(tester, 'ja');
      final before = textOf(tester, 'read_seed')?.data;
      await press(tester, find.byKey(const Key('roll_seed')));
      await settle(harness);
      expect(textOf(tester, 'read_seed')?.data, isNot(before));
      expect(_reads(harness), isEmpty);
      expect(find.byKey(const Key('error')), findsNothing);
    } finally {
      await harness.close();
    }
    final refused = await Harness.start(
      tester,
      catalog: releases,
      readerUi: () async => MemoryUi({'read_language': 'cmn'}),
      model: (_) => modelStatement(
        speaking(released),
        optionsSchema(['read_language', 'max_read_s', 'seed_salt']),
      ),
    );
    try {
      await press(tester, find.byKey(const Key('roll_seed')));
      await settle(refused);
      expect(
        textOf(tester, 'error')?.data,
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
        model: (_) => modelStatement(speaking(withMandarin)),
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
        await chooseLanguage(tester, 'cmn');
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

  testWidgets('the control is off while a read runs', (tester) async {
    final harness = await Harness.start(
      tester,
      catalog: releases,
      model: (_) => modelStatement(speaking(released)),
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
      catalog: releases,
      // Speak would be refused.
      readerUi: () async => MemoryUi({'read_language': 'cmn'}),
      model: (_) => modelStatement(speaking(released)),
    );
    try {
      await settle(harness);
      await openBenchmark(tester);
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
          catalog: releases,
          savedSettings: ownModel,
          model: (_) => modelStatement(speaking(file)),
        );
        try {
          expect(_shows('Chinese'), findsOneWidget);
          expect(textOf(tester, 'language_note')?.data, note);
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
        catalog: releases,
        collapseModelWhenReady: folded,
        readerUi: () async => MemoryUi({'read_language': choice}),
        model: (_) => modelStatement(speaking(file ?? released)),
      );
      await settle(harness);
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
        final language = tester.getRect(find.byKey(languageControl));
        expect(language.top, greaterThanOrEqualTo(voice.bottom));
        expect(language.left, voice.left);
        expect(language.right, voice.right);
        expect(tester.takeException(), isNull);
      } finally {
        await harness.close();
      }
    });

    for (final (locale, name, mandarin) in [
      (DisplayLanguage.english, 'Reading language: Cantonese', 'Mandarin'),
      (DisplayLanguage.hongKong, '朗讀語言：廣東話', '普通話'),
    ]) {
      testWidgets('${locale.tag}: the language code is on the line of Speak '
          'and chooses like the full control', (tester) async {
        final semantics = tester.ensureSemantics();
        final harness = await show(
          tester,
          const Size(360, 800),
          locale: locale.locale,
          choice: 'yue',
          folded: true,
          file: releasedWithMandarin,
        );
        try {
          final code = find.byKey(const Key('read_language_code'));
          expect(
            find.descendant(of: code, matching: find.text('YUE')),
            findsOneWidget,
          );
          expect(find.bySemanticsLabel(name), findsOneWidget);
          // The model panel, with the full control, is folded.
          expect(find.byKey(languageControl), findsNothing);
          final speak = tester.getRect(find.byIcon(Icons.volume_up_outlined));
          expect(
            tester.getRect(code).center.dy,
            moreOrLessEquals(speak.center.dy, epsilon: 1),
          );
          expect(tester.getSize(code).width, greaterThanOrEqualTo(48));
          // Speak and Render share the rest of the bar, all one height, and
          // with nothing read the page has no arrow to fold or unfold (#1514).
          Rect button(IconData icon) => tester.getRect(
            find
                .ancestor(
                  of: find.byIcon(icon),
                  matching: find.byWidgetPredicate(
                    (w) => w is ButtonStyleButton,
                  ),
                )
                .first,
          );
          final buttons = [
            button(Icons.volume_up_outlined),
            button(Icons.multitrack_audio),
          ];
          expect(buttons.first.width, closeTo(buttons.last.width, 1));
          expect(buttons.first.left, lessThanOrEqualTo(16));
          expect(tester.getRect(code).right, greaterThanOrEqualTo(343));
          for (final rect in [...buttons, tester.getRect(code)]) {
            expect(rect.height, 48);
          }
          for (final arrow in [Icons.expand_more, Icons.expand_less]) {
            expect(find.byIcon(arrow), findsNothing);
          }
          await tester.tap(code);
          await tester.pumpAndSettle();
          expect(
            find.descendant(
              of: find.byKey(const Key('language_code_cmn')),
              matching: find.text(mandarin),
            ),
            findsOneWidget,
          );
          await tester.tap(find.byKey(const Key('language_code_cmn')));
          await tester.pumpAndSettle();
          expect(
            find.descendant(of: code, matching: find.text('CMN')),
            findsOneWidget,
          );
          expect(tester.takeException(), isNull);
        } finally {
          semantics.dispose();
          await harness.close();
        }
      });
    }

    testWidgets('a wide reader has it beside the voice', (tester) async {
      final harness = await show(tester, wide);
      try {
        final voice = tester.getRect(find.byKey(const Key('voice')));
        final language = tester.getRect(find.byKey(languageControl));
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
            await press(tester, find.text(strings.readerSpeak));
            await settle(harness);
            expect(tester.takeException(), isNull);
            expect(
              textOf(tester, 'error')?.data,
              strings.readerLanguageMissing(strings.readerLanguageName('cmn')),
            );
            // The whole reason is on screen, and so is what answers it.
            expect(
              tester.getRect(find.byKey(const Key('error'))).bottom,
              lessThanOrEqualTo(size.height),
            );
            expect(
              find
                  .descendant(
                    of: find.byKey(languageControl),
                    matching: find.byType(DropdownButton<String>),
                  )
                  .hitTestable(),
              findsOneWidget,
            );
            await openLanguages(tester);
            expect(tester.takeException(), isNull);
            await pickLanguage(tester, 'pt');
            expect(_shows(strings.readerLanguageName('pt')), findsOneWidget);
            expect(tester.takeException(), isNull);
          } finally {
            await harness.close();
          }
        });
      }
    }

    // Half a phone's screen, and a phone on its side.
    for (final size in const [Size(317, 600), Size(700, 500)]) {
      for (final language in DisplayLanguage.values) {
        for (final folded in [false, true]) {
          testWidgets('${language.tag}: large text in a window '
              '${size.width.round()} by ${size.height.round()}: a refusal '
              'brings the list on screen${folded ? ', unfolded' : ''}', (
            tester,
          ) async {
            final harness = await show(
              tester,
              size,
              textScale: 2,
              locale: language.locale,
              folded: folded,
            );
            try {
              final list = find.descendant(
                of: find.byKey(languageControl),
                matching: find.byType(DropdownButton<String>),
              );
              await press(
                tester,
                find.text(lookupAppLocalizations(language.locale).readerSpeak),
              );
              await settle(harness);
              await tester.pumpAndSettle();
              expect(list.hitTestable(), findsOneWidget);
              expect(_reads(harness), isEmpty);
            } finally {
              await harness.close();
            }
          });
        }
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
                await press(
                  tester,
                  find.text(
                    lookupAppLocalizations(language.locale).readerSpeak,
                  ),
                );
              case 'folded play area':
                await foldControls(tester);
                await tester.pumpAndSettle();
                await tester.tap(
                  find.byKey(const Key('player_play')).hitTestable(),
                );
              case 'focus mode':
                await press(tester, find.byKey(const Key('enter_focus')));
                await tester.pumpAndSettle();
                await tester.tap(find.byKey(const Key('focus_speak')));
            }
            await settle(harness);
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
          expect(textOf(tester, 'folded_language')?.data, 'Portuguese');
          expect(textOf(tester, 'folded_language')?.overflow, isNull);
          final box = tester.getRect(name);
          final line = tester.getRect(find.byKey(const Key('model_line')));
          expect(line.left <= box.left && box.right <= line.right, isTrue);
          final painter = TextPainter(
            text: TextSpan(
              text: 'Portuguese',
              style: DefaultTextStyle.of(tester.element(name)).style
                  .merge(textOf(tester, 'folded_language')?.style),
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
