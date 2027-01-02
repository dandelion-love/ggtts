import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/completed_read_player.dart';
import 'package:ggtts_app/display_language.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/read_files.dart';
import 'package:ggtts_app/saved_reads.dart';
import 'package:ggtts_app/saved_reads_page.dart';

import 'recovery_page_test.dart' show FakeReads;

/// Reads whose files need no rewriting, so none is opened.
class UpgradedReads extends FakeReads {
  @override
  Future<int> upgradeAudioLayout() async => 0;
}

void main() {
  testWidgets('missing audio is marked and can be removed', (tester) async {
    final library = FakeReads();
    library.reads.add(
      SavedRead(
        id: 'missing',
        text: 'sample',
        options: {},
        audioPath: '',
        missing: true,
        savedAt: DateTime.utc(2020),
      ),
    );
    await tester.pumpWidget(
      MaterialApp(home: SavedReadsPage(library: library)),
    );
    await tester.pumpAndSettle();
    expect(find.text('Audio missing'), findsOneWidget);
    final tile = find.ancestor(
      of: find.text('sample'),
      matching: find.byType(ListTile),
    );
    final play = find.descendant(
      of: tile,
      matching: find.widgetWithIcon(IconButton, Icons.play_arrow),
    );
    expect(tester.widget<IconButton>(play).onPressed, isNull);
    await tester.tap(find.byTooltip('Remove missing read'));
    await tester.pumpAndSettle();
    expect(find.text('sample'), findsNothing);
  });

  testWidgets('a read is shared and saved to Music', (tester) async {
    const channel = MethodChannel('ggtts/read_files');
    final calls = <MethodCall>[];
    var music = true, fails = false;
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(channel, (
      call,
    ) async {
      if (call.method == 'canSaveToMusic') return music;
      calls.add(call);
      if (fails) throw PlatformException(code: 'failed');
      return call.method == 'saveToMusic' ? 'sample (1).flac' : null;
    });
    addTearDown(
      () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        channel,
        null,
      ),
    );
    final library = UpgradedReads()..pending.clear();
    library.reads.add(
      SavedRead(
        id: 'kept',
        text: 'sample',
        options: {},
        audioPath: '/reads/kept/audio.flac',
        missing: false,
        savedAt: DateTime.utc(2027),
      ),
    );
    Future<void> open() async {
      await tester.pumpWidget(
        MaterialApp(
          home: SavedReadsPage(
            key: UniqueKey(),
            library: library,
            files: const ReadFiles(),
          ),
        ),
      );
      await tester.pumpAndSettle();
    }

    Future<void> choose(String item) async {
      await tester.tap(find.byTooltip('Read options'));
      await tester.pumpAndSettle();
      await tester.tap(find.text(item));
      await tester.pumpAndSettle();
    }

    await open();
    expect(
      find.byTooltip('Read options'),
      findsOneWidget,
      reason: 'the unreadable entry has no audio to give',
    );
    await choose('Share');
    await choose('Save to Music');
    expect(calls.map((c) => c.method), ['share', 'saveToMusic']);
    for (final call in calls) {
      expect(call.arguments, {
        'path': '/reads/kept/audio.flac',
        'text': 'sample',
      });
    }
    expect(
      find.text('Saved in Music/ggtts as sample (1).flac'),
      findsOneWidget,
    );
    fails = true;
    await choose('Save to Music');
    expect(find.text('Could not save the read to Music.'), findsOneWidget);
    expect(find.textContaining('Saved in Music'), findsNothing);
    await choose('Share');
    expect(find.text('Could not share the read.'), findsOneWidget);

    // An Android that wants a storage permission: Share alone.
    music = false;
    await open();
    await tester.tap(find.byTooltip('Read options'));
    await tester.pumpAndSettle();
    expect(find.text('Share'), findsOneWidget);
    expect(find.text('Save to Music'), findsNothing);
  });

  testWidgets('a read is dated for a person, under one heading', (
    tester,
  ) async {
    final library = FakeReads()..pending.clear();
    library.reads.add(
      SavedRead(
        id: 'dated',
        text: 'sample',
        options: {},
        audioPath: '',
        missing: false,
        savedAt: DateTime(2026, 12, 30, 7, 5, 9, 123),
      ),
    );
    await tester.pumpWidget(
      MaterialApp(home: SavedReadsPage(library: library)),
    );
    await tester.pumpAndSettle();
    expect(find.textContaining('07:05'), findsOneWidget);
    expect(find.textContaining('07:05:09'), findsNothing);
    expect(find.text('Saved reads'), findsOneWidget);
  });

  testWidgets('opening the page rewrites a read in the pre-fix layout', (
    tester,
  ) async {
    final dir = Directory.systemTemp.createTempSync('ggtts-saved-page-');
    addTearDown(() => dir.deleteSync(recursive: true));
    final library = SavedReads(dir);
    final saved = await tester.runAsync(() async {
      final pending = await library.begin(text: 'old read', options: {});
      pending.append(Pcm(Float32List.fromList([0.25, -0.5, 0.125]), 24000));
      final saved = await library.publish(pending.finish());
      // Turn it into the variable-block layout of the pre-fix writer: set
      // the blocking-strategy bit and number the one frame by sample (0, so
      // unchanged), recompute both CRCs, and zero the frame-size bounds.
      final bytes = File(saved.audioPath).readAsBytesSync();
      bytes.fillRange(12, 18, 0);
      bytes[43] |= 1;
      final headerEnd = 42 + 4 + 1 + 2;
      bytes[headerEnd] = _crc(bytes.sublist(42, headerEnd), 8, 0x07);
      final end = bytes.length - 2;
      final sum = _crc(bytes.sublist(42, end), 16, 0x8005);
      bytes[end] = sum >> 8;
      bytes[end + 1] = sum & 255;
      File(saved.audioPath).writeAsBytesSync(bytes);
      return saved;
    });
    final old = File(saved!.audioPath).readAsBytesSync();
    expect(old[43] & 1, 1);
    // Dated back, so that the rewrite shows in the file's date. A look inside
    // the file can hold it open just as the page replaces it, which Windows
    // refuses, and the page tries only once.
    final dated = DateTime(2020);
    File(saved.audioPath).setLastModifiedSync(dated);
    await tester.pumpWidget(
      MaterialApp(home: SavedReadsPage(library: library)),
    );
    // The page works on real file IO, which advances only between pumps. The
    // upgrade runs in an isolate, whose start is slow on a loaded host, so
    // wait on a deadline rather than a count.
    final deadline = DateTime.now().add(const Duration(seconds: 30));
    while (DateTime.now().isBefore(deadline)) {
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 20)),
      );
      await tester.pump();
      final upgraded = await tester.runAsync(
        () async =>
            (await FileStat.stat(saved.audioPath)).modified.isAfter(dated),
      );
      if (upgraded == true && find.text('old read').evaluate().isNotEmpty) {
        break;
      }
    }
    final now = File(saved.audioPath).readAsBytesSync();
    expect(now[43] & 1, 0, reason: 'fixed-block after opening the page');
    expect(now.sublist(12, 18), isNot(everyElement(0)));
    expect(find.text('old read'), findsOneWidget);
  });

  group('cards (#1562)', () {
    late Directory dir;
    late SavedReads library;
    setUp(() {
      dir = Directory.systemTemp.createTempSync('ggtts-saved-cards-');
      library = SavedReads(dir);
      addTearDown(() => dir.deleteSync(recursive: true));
    });

    /// A saved read of [seconds] of silence.
    Future<SavedRead> save(WidgetTester tester, String text, int seconds) async =>
        (await tester.runAsync(() async {
          final pending = await library.begin(text: text, options: {});
          pending.append(Pcm(Float32List(24000 * seconds), 24000));
          return library.publish(pending.finish());
        }))!;

    Future<void> show(
      WidgetTester tester,
      SavedReads reads, {
      DisplayLanguage language = DisplayLanguage.english,
      double scale = 1,
      CompletedReadAudio Function()? audio,
    }) async {
      tester.view.physicalSize = const Size(360, 780);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        MaterialApp(
          locale: language.locale,
          localizationsDelegates: const [
            AppLocalizations.delegate,
            ...GlobalMaterialLocalizations.delegates,
          ],
          supportedLocales: DisplayLanguage.values.map((l) => l.locale),
          builder: (context, child) => MediaQuery(
            data: MediaQuery.of(context)
                .copyWith(textScaler: TextScaler.linear(scale)),
            child: child!,
          ),
          home: SavedReadsPage(library: reads, createAudio: audio),
        ),
      );
    }

    /// Lets the page's file work go on until [met].
    Future<void> until(WidgetTester tester, bool Function() met) async {
      for (var i = 0; i < 1000 && !met(); i++) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 10)),
        );
        await tester.pump(const Duration(milliseconds: 20));
      }
      expect(met(), isTrue);
    }

    Finder card(SavedRead read) => find.byKey(ValueKey('card-${read.id}'));
    Finder within(SavedRead read, Finder what) =>
        find.descendant(of: card(read), matching: what);
    bool shown(Finder finder) => finder.evaluate().isNotEmpty;

    for (final language in DisplayLanguage.values) {
      testWidgets('AC1: with nothing saved the page says how to save, '
          '${language.tag}', (tester) async {
        final none = FakeReads()
          ..reads.clear()
          ..pending.clear();
        await show(tester, none, language: language, scale: 1.5);
        await tester.pumpAndSettle();
        final strings = AppLocalizations.of(
          tester.element(find.byType(Scaffold)),
        );
        expect(find.text(strings.viewEmpty), findsOneWidget);
        expect(find.text(strings.viewEmptyHint), findsOneWidget);
        expect(strings.viewEmptyHint, contains(strings.readerSaveRead));
        final empty = find.byKey(const Key('no_reads'));
        expect(
          find.descendant(of: empty, matching: find.byType(Icon)),
          findsOneWidget,
        );
        final body = tester.getRect(find.byType(Scaffold));
        final bar = tester.getRect(find.byType(AppBar));
        expect(tester.getCenter(empty).dx, closeTo(body.center.dx, 1));
        expect(
          tester.getCenter(empty).dy,
          closeTo((bar.bottom + body.bottom) / 2, 1),
        );
        expect(tester.takeException(), isNull);
      });
    }

    testWidgets(
      'AC2: a read plays in its card, pauses, shows where it is, and stops for another',
      (tester) async {
      final first = await save(tester, 'the first read', 65);
      final second = await save(tester, 'the second read', 3);
      final made = <_Audio>[];
      await show(
        tester,
        library,
        audio: () {
          final audio = _Audio();
          made.add(audio);
          return audio;
        },
      );
      await until(tester, () => shown(find.text('Length 1:05')));
      expect(within(first, find.text('Length 1:05')), findsOneWidget);
      expect(within(second, find.text('Length 0:03')), findsOneWidget);
      expect(find.byType(CompletedReadPlayer), findsNothing);

      await tester.tap(within(first, find.byTooltip('Play')));
      await until(
        tester,
        () => made.isNotEmpty && made.last.calls.contains('resume'),
      );
      expect(made.single.calls.first, first.audioPath);
      expect(find.byType(CompletedReadPlayer), findsOneWidget);
      made.single.at.add(const Duration(seconds: 62));
      await tester.pump();
      expect(within(first, find.text('1:02 / 1:05')), findsOneWidget);

      final button = within(first, find.byKey(const Key('player_play')));
      await until(
        tester,
        () => tester.widget<IconButton>(button).onPressed != null,
      );
      await tester.tap(button);
      await until(tester, () => made.single.calls.contains('pause'));
      expect(within(first, find.text('1:02 / 1:05')), findsOneWidget);
      await until(
        tester,
        () => tester.widget<IconButton>(button).onPressed != null,
      );
      await tester.tap(button);
      await until(
        tester,
        () => made.single.calls.where((c) => c == 'resume').length == 2,
      );

      // The first is let go before the second starts.
      await tester.tap(within(second, find.byTooltip('Play')));
      await until(
        tester,
        () => made.length == 2 && made.last.calls.contains('resume'),
      );
      expect(made.first.calls.last, 'dispose');
      expect(made.last.calls.first, second.audioPath);
      expect(find.byType(CompletedReadPlayer), findsOneWidget);
      expect(
        within(second, find.byType(CompletedReadPlayer)),
        findsOneWidget,
      );
      expect(within(first, find.byTooltip('Play')), findsOneWidget);

      // Deleting the one that plays ends its sound first.
      await until(
        tester,
        () => shown(within(second, find.byTooltip('Delete'))),
      );
      await tester.tap(within(second, find.byTooltip('Delete')));
      await until(tester, () => !shown(card(second)));
      expect(made.last.calls.last, 'dispose');
      expect(Directory(second.audioPath).parent.existsSync(), isFalse);
      expect(card(first), findsOneWidget);
      await tester.pumpWidget(const SizedBox());
    },
    );

    testWidgets('AC2: a read plays on while its card is out of sight', (
      tester,
    ) async {
      final reads = [
        for (var i = 0; i < 30; i++) await save(tester, 'read $i', 2),
      ];
      // The newest is on top.
      final top = reads.last;
      final audio = _Audio();
      await show(tester, library, audio: () => audio);
      await until(tester, () => shown(within(top, find.byTooltip('Play'))));
      await tester.tap(within(top, find.byTooltip('Play')));
      await until(tester, () => shown(find.byType(CompletedReadPlayer)));
      await until(tester, () => audio.calls.contains('resume'));
      await tester.drag(find.byType(ListView), const Offset(0, -2500));
      await tester.pumpAndSettle();
      expect(find.byType(CompletedReadPlayer), findsNothing);
      expect(audio.calls, isNot(contains('dispose')));
      await tester.drag(find.byType(ListView), const Offset(0, 2500));
      await tester.pumpAndSettle();
      expect(within(top, find.byTooltip('Pause completed read')), findsOneWidget);
      await tester.pumpWidget(const SizedBox());
    });

    for (final language in DisplayLanguage.values) {
      testWidgets('AC2: a card and its player fit at text size 1.5, '
          '${language.tag}', (tester) async {
        final plain = await save(tester, '我哋今日去咗海邊行，' * 12, 65);
        final read = await save(tester, 'A long line to read. ' * 12, 65);
        await show(
          tester,
          library,
          language: language,
          scale: 1.5,
          audio: _Audio.new,
        );
        await until(
          tester,
          () => shown(find.byKey(ValueKey('length-${plain.id}'))),
        );
        final strings = AppLocalizations.of(
          tester.element(find.byType(Scaffold)),
        );
        expect(tester.takeException(), isNull);
        await tester.tap(within(read, find.byTooltip(strings.viewPlay)));
        await until(
          tester,
          () => shown(within(read, find.byTooltip(strings.playerPause))),
        );
        await tester.pumpAndSettle();
        expect(tester.takeException(), isNull);
        for (final button in find.byType(IconButton).evaluate()) {
          expect((button.widget as IconButton).tooltip, isNotEmpty);
          expect(button.size!.width, greaterThanOrEqualTo(48));
          expect(button.size!.height, greaterThanOrEqualTo(48));
        }
        final screen = tester.getRect(find.byType(Scaffold));
        for (final part in [card(plain), card(read)]) {
          expect(tester.getRect(part).left, greaterThanOrEqualTo(screen.left));
          expect(tester.getRect(part).right, lessThanOrEqualTo(screen.right));
        }
        await tester.pumpWidget(const SizedBox());
      });
    }

    for (final language in DisplayLanguage.values) {
      testWidgets('AC4: a missing, empty or damaged file is said on its card, '
          '${language.tag}', (tester) async {
        final good = await save(tester, 'good', 2);
        final missing = await save(tester, 'missing', 2);
        final empty = await save(tester, 'empty', 2);
        final damaged = await save(tester, 'damaged', 2);
        File(missing.audioPath).deleteSync();
        File(empty.audioPath).writeAsBytesSync(const []);
        File(damaged.audioPath).writeAsBytesSync(List.filled(4096, 7));
        await show(tester, library, language: language, audio: _Audio.new);
        await until(tester, () => shown(find.byKey(ValueKey('length-${good.id}'))));
        final strings = AppLocalizations.of(
          tester.element(find.byType(Scaffold)),
        );
        expect(
          within(missing, find.text(strings.viewMissingAudio)),
          findsOneWidget,
        );
        for (final read in [empty, damaged]) {
          expect(
            within(read, find.text(strings.viewDamagedAudio)),
            findsOneWidget,
          );
        }
        for (final read in [missing, empty, damaged]) {
          expect(
            tester
                .widget<IconButton>(
                  within(read, find.widgetWithIcon(IconButton, Icons.play_arrow)),
                )
                .onPressed,
            isNull,
          );
          final delete = within(read, find.byIcon(Icons.delete));
          await tester.ensureVisible(delete);
          await tester.tap(delete);
          await until(tester, () => !shown(card(read)));
        }
        await tester.tap(within(good, find.byTooltip(strings.viewPlay)));
        await until(
          tester,
          () => shown(within(good, find.byTooltip(strings.playerPause))),
        );

        // One that is damaged after the list came says so once it is played.
        final later = await save(tester, 'late', 2);
        await tester.pumpWidget(const SizedBox());
        await show(tester, library, language: language, audio: _Audio.new);
        await until(
          tester,
          () => shown(find.byKey(ValueKey('length-${later.id}'))),
        );
        File(later.audioPath).writeAsBytesSync(const []);
        await tester.tap(within(later, find.byTooltip(strings.viewPlay)));
        await until(
          tester,
          () => shown(within(later, find.text(strings.viewDamagedAudio))),
        );
        expect(within(later, find.byType(CompletedReadPlayer)), findsNothing);
        expect(tester.takeException(), isNull);
        await tester.pumpWidget(const SizedBox());
      });
    }
  });
}

/// A player that only says what it was asked.
class _Audio implements CompletedReadAudio {
  final calls = <Object>[];
  final at = StreamController<Duration>.broadcast(sync: true);
  final done = StreamController<void>.broadcast(sync: true);

  @override
  Stream<Duration> get positions => at.stream;
  @override
  Stream<void> get completions => done.stream;
  @override
  Future<Duration?> position() async => null;
  @override
  Future<Duration?> open(String path) async {
    calls.add(path);
    return null;
  }

  @override
  Future<void> resume() async => calls.add('resume');
  @override
  Future<void> pause() async => calls.add('pause');
  @override
  Future<void> seek(Duration position) async => calls.add(position);
  @override
  Future<void> dispose() async => calls.add('dispose');
}

int _crc(List<int> bytes, int bits, int polynomial) {
  final mask = (1 << bits) - 1, high = 1 << (bits - 1);
  var crc = 0;
  for (final byte in bytes) {
    crc ^= byte << (bits - 8);
    for (var i = 0; i < 8; i++) {
      crc = ((crc << 1) ^ ((crc & high) != 0 ? polynomial : 0)) & mask;
    }
  }
  return crc;
}
