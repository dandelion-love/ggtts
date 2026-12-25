import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/completed_read_player.dart';
import 'package:ggtts_app/display_language.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:ggtts_app/read_language.dart';
import 'package:ggtts_app/saved_reads.dart';
import 'package:ggtts_app/saved_reads_page.dart';

import 'read_control_integration_test.dart' show Harness;
import 'support/model_languages.dart';
import 'support/reader_language.dart';
import 'support/roboto.dart';

// The language a read was made in (#1391): recorded with the read, and named at
// its player and in the saved reads.

final _label = find.byKey(const Key('read_in_language'));

/// The language the player on screen names, or null.
String? _named(WidgetTester tester) {
  final text = find.descendant(
    of: _label.hitTestable(),
    matching: find.byType(Text),
  );
  return text.evaluate().isEmpty ? null : tester.widget<Text>(text).data;
}

class _Audio implements CompletedReadAudio {
  @override
  Stream<Duration> get positions => const Stream.empty();
  @override
  Stream<void> get completions => const Stream.empty();
  @override
  Future<Duration?> open(String path) async => const Duration(seconds: 60);
  @override
  Future<void> resume() async {}
  @override
  Future<void> pause() async {}
  @override
  Future<void> seek(Duration position) async {}
  @override
  Future<void> dispose() async {}
}

Future<Harness> _reader(
  WidgetTester tester, {
  Map<String, Object?>? statement,
  Map<String, Object?> settings = const {},
  String? choice,
  Locale? locale,
  Size? size,
  double textScale = 1,
  bool folded = false,
  Future<void> Function(String)? replayPlay,
  Stream<void>? replayEnds,
}) => Harness.start(
  tester,
  realPending: true,
  // So a read keeps its options.
  replayTesting: true,
  replayPlay: replayPlay ?? (_) async {},
  replayEnds: replayEnds,
  completedAudio: _Audio.new,
  // A read replays only with model files that exist, so this names none.
  catalog: const [],
  savedSettings: settings,
  locale: locale,
  viewSize: size,
  textScale: textScale,
  readerUi: () async => MemoryUi({
    'read_language': ?choice,
    if (folded) 'player_collapsed': true,
  }),
  model: (_) => modelStatement(statement ?? speaking(withMandarin)),
);

Future<void> _wait(Harness harness, bool Function() done) async {
  for (var i = 0; i < 300 && !done(); i++) {
    await harness.tick();
  }
  expect(done(), isTrue, reason: '${textOf(harness.tester, 'error')?.data}');
}

/// Waits until no read runs, whatever the display language.
Future<void> _idle(Harness harness) => _wait(harness, () {
  final speak = [
    for (final language in DisplayLanguage.values)
      find.widgetWithText(
        FilledButton,
        lookupAppLocalizations(language.locale).readerSpeak,
      ),
  ].expand((button) => button.evaluate());
  return speak.isNotEmpty &&
      (speak.first.widget as FilledButton).onPressed != null;
});

/// Lets the running read end, and waits for its player.
Future<void> _finish(Harness harness, int count) async {
  await harness.waitFor('worker', count: count);
  harness.worker!.send('done');
  await _wait(
    harness,
    () => find.byKey(const Key('completed_player')).evaluate().isNotEmpty,
  );
  await _idle(harness);
}

/// What the unsaved read's record names, or null.
Future<Object?> _recorded(Harness harness) async =>
    (await harness.tester.runAsync(
      () => SavedReads(harness.root).completedPending(),
    ))!.single.options[readLanguageOption];

void main() {
  for (final (why, statement, settings, choice, language, words)
      in <
        (
          String,
          Map<String, Object?>,
          Map<String, Object?>,
          String?,
          String?,
          String?,
        )
      >[
        (
          'the default',
          speaking(released),
          {},
          null,
          'yue',
          'Read in Cantonese',
        ),
        (
          'a chosen language',
          speaking(released),
          {},
          'en',
          'en',
          'Read in English',
        ),
        (
          'a saved load.language',
          speaking(released),
          {
            'load': {'language': 'en'},
          },
          null,
          'en',
          'Read in English',
        ),
        (
          'Cantonese over a saved load.language',
          speaking(withMandarin),
          {
            'load': {'language': 'cmn'},
          },
          'yue',
          'yue',
          'Read in Cantonese',
        ),
        (
          'no language set',
          speaking(released),
          {
            'load': {'language': 'auto'},
          },
          null,
          'auto',
          'No language set',
        ),
        (
          'a Chinese the file does not name',
          speaking(ownFile),
          {},
          null,
          'zh',
          'Read in Chinese',
        ),
        ('a model that takes none', speaksOne, {}, null, null, null),
        ('Read anyway', speaksOne, {}, 'cmn', null, null),
      ]) {
    testWidgets('a read is recorded and labelled with its language: $why', (
      tester,
    ) async {
      final harness = await _reader(
        tester,
        statement: statement,
        settings: settings,
        choice: choice,
      );
      try {
        await harness.speak();
        if (choice != null && language == null) {
          final anyway = find.byKey(const Key('language_read_anyway'));
          await _wait(harness, () => anyway.evaluate().isNotEmpty);
          await press(tester, anyway);
        }
        await _finish(harness, 1);
        expect(await _recorded(harness), language);
        await tester.ensureVisible(find.byKey(const Key('completed_player')));
        await tester.pump();
        expect(_named(tester), words);
      } finally {
        await harness.close();
      }
    });
  }

  for (final language in DisplayLanguage.values) {
    final words = language == DisplayLanguage.english
        ? 'Read in Mandarin'
        : '以普通話朗讀';
    testWidgets('${language.tag}: the full play area, the folded row and focus '
        'mode name the language of the finished read, not of the next one', (
      tester,
    ) async {
      final harness = await _reader(
        tester,
        choice: 'cmn',
        locale: language.locale,
      );
      final strings = lookupAppLocalizations(language.locale);
      Future<void> everywhere() async {
        await tester.pumpAndSettle();
        await tester.ensureVisible(find.byKey(const Key('completed_player')));
        await tester.pump();
        expect(_named(tester), words, reason: 'the full play area');
        await press(tester, find.byKey(const Key('player_collapse')));
        await tester.pumpAndSettle();
        expect(
          find.descendant(
            of: find.byKey(const Key('collapsed_play_area')),
            matching: _label,
          ),
          findsOneWidget,
        );
        expect(_named(tester), words, reason: 'the folded row');
        await press(tester, find.byKey(const Key('enter_focus')));
        await tester.pumpAndSettle();
        expect(
          find.descendant(
            of: find.byKey(const Key('focus_mode')),
            matching: _label,
          ),
          findsOneWidget,
        );
        expect(_named(tester), words, reason: 'focus mode');
        await tester.tap(find.byKey(const Key('leave_focus')));
        await tester.pumpAndSettle();
        await press(tester, find.byKey(const Key('player_expand')));
        await tester.pumpAndSettle();
      }

      try {
        await press(tester, find.text(strings.readerSpeak));
        await _finish(harness, 1);
        await everywhere();
        // A choice for the next read does not change it.
        await chooseLanguage(tester, 'en');
        await everywhere();
        // Nor does saving it.
        await press(tester, find.text(strings.readerSaveRead));
        final library = SavedReads(harness.root);
        for (var i = 0; i < 300; i++) {
          if ((await tester.runAsync(library.list))!.isNotEmpty) break;
          await harness.tick();
        }
        await _wait(
          harness,
          () => find.text(strings.readerSaveRead).evaluate().isEmpty,
        );
        await _idle(harness);
        await everywhere();
        final saved = (await tester.runAsync(library.list))!.single;
        expect(saved.options[readLanguageOption], 'cmn');
        // Nor does a next read, which is stopped.
        await press(tester, find.text(strings.readerSpeak));
        await harness.waitFor('worker', count: 2);
        harness.worker!.send('stopped');
        await _idle(harness);
        await everywhere();
      } finally {
        await harness.close();
      }
    });
  }

  testWidgets('Render again records and names the language chosen now', (
    tester,
  ) async {
    final played = <String>[];
    final harness = await _reader(
      tester,
      replayPlay: (path) async => played.add(path),
    );
    try {
      await harness.speak();
      await _finish(harness, 1);
      expect(_named(tester), 'Read in Cantonese');
      await harness.speak();
      await harness.waitText('Playing the saved read…');
      await harness.tap('Stop');
      await harness.waitText('Replay stopped.');
      await harness.waitSpeakReady();
      expect(played, hasLength(1));
      expect(_named(tester), 'Read in Cantonese');
      await chooseLanguage(tester, 'cmn');
      expect(_named(tester), 'Read in Cantonese');
      await harness.tap('Render again in Mandarin');
      await _finish(harness, 2);
      await _wait(harness, () => _named(tester) == 'Read in Mandarin');
      final reads = (await tester.runAsync(
        () => SavedReads(harness.root).completedPending(),
      ))!;
      expect([
        for (final read in reads) read.options[readLanguageOption],
      ], unorderedEquals(['yue', 'cmn']));
      // Speak in it now plays the read just made, and names it.
      await harness.speak();
      await harness.waitText('Playing the saved read…');
      await harness.tap('Stop');
      await harness.waitText('Replay stopped.');
      expect(played, hasLength(2));
      expect(played.last, isNot(played.first));
      expect(_named(tester), 'Read in Mandarin');
    } finally {
      await harness.close();
    }
  });

  testWidgets('a read that Speak plays again is named in its own language', (
    tester,
  ) async {
    final ends = StreamController<void>.broadcast();
    final harness = await _reader(tester, replayEnds: ends.stream);
    try {
      await harness.speak();
      await _finish(harness, 1);
      await chooseLanguage(tester, 'cmn');
      await harness.speak();
      await _finish(harness, 2);
      await _wait(harness, () => _named(tester) == 'Read in Mandarin');
      // Back in Cantonese, the first read is played to its end.
      await chooseLanguage(tester, 'yue');
      await harness.speak();
      await harness.waitText('Playing the saved read…');
      ends.add(null);
      await harness.waitText('Ready to save');
      await harness.waitSpeakReady();
      expect(harness.events.where((event) => event == 'worker'), hasLength(2));
      expect(_named(tester), 'Read in Cantonese');
    } finally {
      await harness.close();
      await ends.close();
    }
  });

  testWidgets('a read kept from the list of unsaved reads is named there in '
      'its language, and still has it', (tester) async {
    final harness = await _reader(tester, choice: 'cmn');
    try {
      await harness.speak();
      await _finish(harness, 1);
      final player = find.byType(CompletedReadPlayer);
      final before = tester.widget<CompletedReadPlayer>(player).path;
      await harness.waitText('1 unsaved read on this device — manage');
      await harness.tap('1 unsaved read on this device — manage');
      await harness.waitText('Completed reads to recover');
      expect(
        find.descendant(
          of: find.ancestor(
            of: find.byTooltip('Recover'),
            matching: find.byType(ListTile),
          ),
          matching: find.text('Mandarin'),
        ),
        findsOneWidget,
      );
      await tester.tap(find.byTooltip('Recover'));
      final library = SavedReads(harness.root);
      for (var i = 0; i < 300; i++) {
        if ((await tester.runAsync(library.list))!.isNotEmpty) break;
        await harness.tick();
      }
      await tester.pageBack();
      await tester.pump();
      await _wait(
        harness,
        () =>
            player.evaluate().isNotEmpty &&
            tester.widget<CompletedReadPlayer>(player).path != before,
      );
      expect(tester.widget<CompletedReadPlayer>(player).language, 'cmn');
    } finally {
      await harness.close();
    }
  });

  group('layout', () {
    setUpAll(loadRoboto);

    testWidgets('the folded row names the language while it reads, and does '
        'not change its height when the read ends', (tester) async {
      final harness = await _reader(tester, choice: 'cmn', folded: true);
      try {
        final row = find.byKey(const Key('collapsed_play_area'));
        await _wait(harness, () => row.evaluate().isNotEmpty);
        expect(_named(tester), isNull);
        await tester.tap(find.byKey(const Key('player_play')).hitTestable());
        await harness.waitFor('worker');
        await harness.tick();
        expect(_named(tester), 'Read in Mandarin');
        final reading = tester.getSize(row).height;
        harness.worker!.send('done');
        await _wait(
          harness,
          () => find
              .byKey(const Key('completed_player'))
              .hitTestable()
              .evaluate()
              .isNotEmpty,
        );
        expect(_named(tester), 'Read in Mandarin');
        expect(tester.getSize(row).height, reading);
      } finally {
        await harness.close();
      }
    });

    testWidgets('the folded row names no language once a read is stopped', (
      tester,
    ) async {
      final harness = await _reader(tester, choice: 'cmn', folded: true);
      try {
        await _wait(
          harness,
          () => find
              .byKey(const Key('player_play'))
              .hitTestable()
              .evaluate()
              .isNotEmpty,
        );
        await tester.tap(find.byKey(const Key('player_play')).hitTestable());
        await harness.waitFor('worker');
        await harness.tick();
        expect(_named(tester), 'Read in Mandarin');
        harness.worker!.send('stopped');
        await _wait(harness, () => _named(tester) == null);
        // It is the row that names none, not a row that is gone.
        expect(
          find.byKey(const Key('collapsed_play_area')).hitTestable(),
          findsOneWidget,
        );
      } finally {
        await harness.close();
      }
    });

    for (final language in DisplayLanguage.values) {
      testWidgets('${language.tag}: with large text the language is whole at '
          'each player of a narrow reader', (tester) async {
        // Portuguese is the longest name.
        final harness = await _reader(
          tester,
          statement: speaking(released),
          choice: 'pt',
          locale: language.locale,
          size: const Size(317, 864),
          textScale: 2,
        );
        final strings = lookupAppLocalizations(language.locale);
        void whole(String where) {
          expect(tester.takeException(), isNull, reason: where);
          final at = tester.getRect(_label.hitTestable());
          expect(at.left, greaterThanOrEqualTo(0), reason: where);
          expect(at.right, lessThanOrEqualTo(317), reason: where);
          final text = find.descendant(
            of: _label.hitTestable(),
            matching: find.byType(RichText),
          );
          final shown = tester.renderObject(text) as dynamic;
          expect(shown.didExceedMaxLines, isFalse, reason: where);
        }

        try {
          await press(tester, find.text(strings.readerSpeak));
          await _finish(harness, 1);
          await tester.pumpAndSettle();
          await tester.ensureVisible(_label);
          await tester.pump();
          whole('the full play area');
          await press(tester, find.byKey(const Key('player_collapse')));
          await tester.pumpAndSettle();
          whole('the folded row');
          await press(tester, find.byKey(const Key('enter_focus')));
          await tester.pumpAndSettle();
          whole('focus mode');
        } finally {
          await harness.close();
        }
      });
    }
  });

  group('saved reads', () {
    Future<void> show(
      WidgetTester tester,
      SavedReads library,
      DisplayLanguage language,
    ) async {
      await tester.pumpWidget(
        MaterialApp(
          locale: language.locale,
          localizationsDelegates: const [
            AppLocalizations.delegate,
            ...GlobalMaterialLocalizations.delegates,
          ],
          supportedLocales: DisplayLanguage.values.map((l) => l.locale),
          home: SavedReadsPage(library: library),
        ),
      );
      final deadline = DateTime.now().add(const Duration(seconds: 30));
      while (find.byType(ListTile).evaluate().length < 2 &&
          DateTime.now().isBefore(deadline)) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 20)),
        );
        await tester.pump();
      }
    }

    Future<SavedRead> save(
      WidgetTester tester,
      SavedReads library,
      String text,
      Map<String, Object?> options,
    ) async => (await tester.runAsync(() async {
      final pending = await library.begin(text: text, options: options);
      pending.append(Pcm(Float32List.fromList([0.25, -0.5]), 24000));
      return library.publish(pending.finish());
    }))!;

    for (final language in DisplayLanguage.values) {
      testWidgets('${language.tag}: a saved read shows its language and its '
          'date; one from before this shows only its date', (tester) async {
        final dir = Directory.systemTemp.createTempSync('ggtts-saved-');
        addTearDown(() => dir.deleteSync(recursive: true));
        final library = SavedReads(dir);
        // What a read recorded before: its documents, and no language of it.
        final old = await save(tester, library, 'old read', {
          'load_document': {
            'load': {'language': 'en'},
          },
          'render_document': <String, Object?>{},
        });
        final read = await save(tester, library, 'new read', {
          readLanguageOption: 'cmn',
        });
        final unset = await save(tester, library, 'unset read', {
          readLanguageOption: 'auto',
        });
        await show(tester, library, language);
        Text subtitle(SavedRead read) =>
            tester
                    .widget<ListTile>(find.byKey(ValueKey('saved-${read.id}')))
                    .subtitle!
                as Text;
        String date(SavedRead read) => read.savedAt.toLocal().toString();
        final english = language == DisplayLanguage.english;
        expect(subtitle(old).data, date(old));
        expect(
          subtitle(read).data,
          '${english ? 'Mandarin' : '普通話'} · ${date(read)}',
        );
        expect(
          subtitle(unset).data,
          '${english ? 'No language set' : '沒有指定語言'} · ${date(unset)}',
        );
      });
    }

    testWidgets('a saved read from before this plays', (tester) async {
      final dir = Directory.systemTemp.createTempSync('ggtts-saved-');
      addTearDown(() => dir.deleteSync(recursive: true));
      final library = SavedReads(dir);
      final old = await save(tester, library, 'old read', {});
      final played = _playedFiles();
      await show(tester, library, DisplayLanguage.english);
      await tester.tap(
        find.descendant(
          of: find.byKey(ValueKey('saved-${old.id}')),
          matching: find.byIcon(Icons.play_arrow),
        ),
      );
      // The page first looks through the files in an isolate.
      final deadline = DateTime.now().add(const Duration(seconds: 30));
      while (played.isEmpty && DateTime.now().isBefore(deadline)) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 10)),
        );
        await tester.pump();
      }
      expect(played, [old.audioPath]);
      expect(find.textContaining('Exception'), findsNothing);
    });
  });
}

/// The files the platform's audio player is given.
List<String> _playedFiles() {
  final files = <String>[];
  final messenger =
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
  const calls = MethodChannel('xyz.luan/audioplayers');
  const global = MethodChannel('xyz.luan/audioplayers.global');
  final events = <String, MockStreamHandlerEventSink>{};
  messenger.setMockMethodCallHandler(global, (_) async => null);
  messenger.setMockMethodCallHandler(calls, (call) async {
    final id = (call.arguments as Map)['playerId'] as String;
    switch (call.method) {
      case 'create':
        messenger.setMockStreamHandler(
          EventChannel('xyz.luan/audioplayers/events/$id'),
          MockStreamHandler.inline(
            onListen: (_, sink) {
              events[id] = sink;
            },
          ),
        );
      case 'setSourceUrl':
        files.add((call.arguments as Map)['url'] as String);
        events[id]?.success({'event': 'audio.onPrepared', 'value': true});
    }
    return null;
  });
  addTearDown(() {
    messenger.setMockMethodCallHandler(calls, null);
    messenger.setMockMethodCallHandler(global, null);
  });
  return files;
}
