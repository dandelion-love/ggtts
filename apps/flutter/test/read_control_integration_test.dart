import 'dart:async';
import 'dart:convert';
import 'dart:developer' as developer;
import 'dart:io';
import 'dart:isolate';
import 'dart:developer' show Timeline;
import 'dart:typed_data';

import 'package:flutter/rendering.dart' show SemanticsNode;
import 'package:flutter/services.dart' show MethodCall, MethodChannel;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:ggtts_app/display_language.dart';
import 'package:ggtts_app/voice_reference_store.dart';
import 'package:ggtts_app/pinned_voices.dart';
import 'package:ggtts_app/epub_import.dart';
import 'package:ggtts_app/narrators.dart';
import 'package:ggtts_app/completed_read_player.dart';
import 'package:ggtts_app/book_chapter_view.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/offline_book_export.dart';
import 'package:ggtts_app/saved_reads.dart';
import 'package:ggtts_app/saved_reads_page.dart';
import 'package:ggtts_app/settings_store.dart';
import 'package:ggtts_app/shared_model_inventory.dart';
import 'package:ggtts_app/system_engine.dart';
import 'package:ggtts_app/android_epub_import.dart';
import 'package:ggtts_app/android_epub_inspection.dart';
import 'package:ggtts_app/android_book_export.dart';
import 'package:ggtts_app/queue_monitor.dart';
import 'package:ggtts_app/read_playback_notice.dart';

import 'package:ggtts_app/shared_engine_session.dart';

import 'replay_player_fake.dart';
import 'support/live_output.dart';
import 'support/roboto.dart';
import 'support/reader_menu.dart';

class MemoryReaderSettings extends SettingsStore {
  MemoryReaderSettings(this.value) : super(File('unused'));
  Map<String, Object?> value;
  @override
  Future<Map<String, Object?>> load() async => Map.of(value);
  @override
  Future<void> save(Map<String, Object?> document) async =>
      value = Map.of(document);
}

void main() {
  // #1308: the read's seed and pinned voices, driven through the reader's own
  // controls and read back from the document the render worker receives.
  int shownSeed(WidgetTester tester) {
    final text =
        tester.widget<Text>(find.byKey(const Key('read_seed'))).data ?? '';
    return int.parse(RegExp(r'(\d+)$').firstMatch(text)!.group(1)!);
  }

  List<Map> renderRequests(Harness harness) => harness.events
      .whereType<Map>()
      .where((e) => e['kind'] == 'render_request')
      .toList();

  Map renderOf(Map request) => (request['render'] as Map)['render'] as Map;

  Future<void> press(WidgetTester tester, String key) async {
    await tester.ensureVisible(find.byKey(Key(key)));
    await tester.tap(find.byKey(Key(key)));
    await tester.pumpAndSettle();
  }

  Future<void> chooseVoice(WidgetTester tester, String label) async {
    await tester.ensureVisible(find.byKey(const Key('voice')));
    await tester.tap(find.byKey(const Key('voice')));
    await tester.pumpAndSettle();
    await tester.tap(find.text(label).last);
    await tester.pumpAndSettle();
  }

  Future<void> nameIt(WidgetTester tester, String name) async {
    await tester.enterText(find.byKey(const Key('pin_name')), name);
    await tester.tap(find.byKey(const Key('pin_save')));
    await tester.pumpAndSettle();
  }

  Future<void> readAndStop(Harness harness, int count) async {
    await harness.speak();
    await harness.waitFor('worker', count: count);
    harness.worker!.send('stopped');
    await harness.waitText('Read stopped.');
  }

  testWidgets('Roll sends the read seed as render.seed_salt; none sends none', (
    tester,
  ) async {
    final harness = await Harness.start(tester, seedSalt: true);
    try {
      expect(find.text('Voice variation: model default'), findsOneWidget);
      await readAndStop(harness, 1);
      expect(
        renderOf(renderRequests(harness).last),
        isNot(contains('seed_salt')),
      );
      await press(tester, 'roll_seed');
      final first = shownSeed(tester);
      await readAndStop(harness, 2);
      expect(renderOf(renderRequests(harness).last)['seed_salt'], '$first');
      await press(tester, 'roll_seed');
      final second = shownSeed(tester);
      expect(second, isNot(first));
      await readAndStop(harness, 3);
      expect(renderOf(renderRequests(harness).last)['seed_salt'], '$second');
    } finally {
      await harness.close();
    }
  });

  testWidgets(
    'Roll plays a short preview of the new voice that is never kept',
    (tester) async {
      final harness = await Harness.start(
        tester,
        realPending: true,
        seedSalt: true,
        preview: true,
      );
      try {
        await press(tester, 'roll_seed');
        final rolled = shownSeed(tester);
        await harness.waitFor('worker');
        final request = renderRequests(harness).last;
        expect(renderOf(request)['max_read_s'], 5.0);
        expect(renderOf(request)['seed_salt'], '$rolled');
        expect(request['text'], 'This is how the voice you rolled sounds.');
        // Nothing else can start while the preview reads.
        expect(
          tester
              .widget<ButtonStyleButton>(
                find.ancestor(
                  of: find.text('Try another voice'),
                  matching: find.byWidgetPredicate(
                    (w) => w is ButtonStyleButton,
                  ),
                ),
              )
              .onPressed,
          isNull,
        );
        harness.worker!.send('done');
        await harness.waitText('Preview played.');
        await harness.waitSpeakReady();
        final library = SavedReads(harness.root);
        expect(await tester.runAsync(library.completedPending), isEmpty);
        // A read after it reads the text with no cap.
        await harness.speak();
        await harness.waitFor('worker', count: 2);
        expect(
          renderOf(renderRequests(harness).last),
          isNot(contains('max_read_s')),
        );
        harness.worker!.send('done');
        await harness.waitSpeakReady();
        expect(await tester.runAsync(library.completedPending), hasLength(1));
      } finally {
        await harness.close();
      }
    },
  );

  // #1372: the voice description, driven through the reader's own field and
  // read back from the document the render worker receives.
  testWidgets(
    'a voice description is sent as render.instruction; empty sends none',
    (tester) async {
      final harness = await Harness.start(tester, describing: true);
      try {
        expect(find.byKey(const Key('voice_description')), findsOneWidget);
        expect(find.byKey(const Key('voice_description_none')), findsNothing);
        expect(find.text('Voice description'), findsOneWidget);
        await readAndStop(harness, 1);
        expect(
          renderOf(renderRequests(harness).last),
          isNot(contains('instruction')),
        );
        await tester.enterText(
          find.byKey(const Key('voice_description')),
          '  a calm, slow-speaking man  ',
        );
        await readAndStop(harness, 2);
        expect(
          renderOf(renderRequests(harness).last)['instruction'],
          'a calm, slow-speaking man',
        );
        // The load carries none: the description is each read's.
        expect(
          jsonEncode(renderRequests(harness).last['load']),
          isNot(contains('instruction')),
        );
        await tester.enterText(find.byKey(const Key('voice_description')), '');
        await readAndStop(harness, 3);
        expect(
          renderOf(renderRequests(harness).last),
          isNot(contains('instruction')),
        );
      } finally {
        await harness.close();
      }
    },
  );

  testWidgets(
    'a saved read keeps its description; Speak replays it only while it '
    'matches, and Render again reads with it',
    (tester) async {
      final plays = <String>[];
      final harness = await Harness.start(
        tester,
        describing: true,
        realPending: true,
        replayTesting: true,
        replayPlay: (path) async {
          plays.add(path);
        },
      );
      try {
        await tester.enterText(
          find.byKey(const Key('voice_description')),
          'a calm, slow-speaking man',
        );
        await harness.speak();
        await harness.waitFor('worker');
        harness.worker!.send('done');
        await harness.waitSpeakReady();
        await harness.tap('Save read');
        await harness.waitText('Read saved.');
        await harness.waitSpeakReady();
        final library = SavedReads(harness.root);
        final saved = (await tester.runAsync(library.list))!.single;
        expect(
          ((saved.options['render_document'] as Map)['render']
              as Map)['instruction'],
          'a calm, slow-speaking man',
        );

        // The same description replays the saved read.
        await harness.speak();
        await harness.waitText('Playing the saved read…');
        await tester.pump();
        expect(plays, [saved.audioPath]);
        await harness.tap('Stop');
        await harness.waitText('Replay stopped.');
        await harness.waitSpeakReady();

        // Render again reads afresh, with the description.
        await harness.tap('Render again');
        await harness.waitFor('worker', count: 2);
        expect(
          renderOf(renderRequests(harness).last)['instruction'],
          'a calm, slow-speaking man',
        );
        harness.worker!.send('done');
        await harness.waitSpeakReady();

        // Another description is another read: Speak renders, never replays.
        await tester.enterText(
          find.byKey(const Key('voice_description')),
          'a bright young woman',
        );
        await harness.speak();
        await harness.waitFor('worker', count: 3);
        expect(plays, [saved.audioPath]);
        expect(
          renderOf(renderRequests(harness).last)['instruction'],
          'a bright young woman',
        );
        harness.worker!.send('done');
        await harness.waitSpeakReady();
      } finally {
        await harness.close();
      }
    },
  );

  testWidgets(
    'a model that takes no description shows no field and sends none',
    (tester) async {
      for (final caps in [false, null]) {
        final harness = await Harness.start(tester, describing: caps);
        try {
          expect(find.byKey(const Key('voice_description')), findsNothing);
          // With no description set there is nothing to explain.
          expect(find.byKey(const Key('voice_description_none')), findsNothing);
          await readAndStop(harness, 1);
          expect(
            renderOf(renderRequests(harness).last),
            isNot(contains('instruction')),
          );
        } finally {
          await harness.close();
        }
      }
    },
  );

  testWidgets('a pin\'s description on a model that takes none is not sent, '
      'and the reader says so', (tester) async {
    final store = MemoryPinnedVoiceStore([
      const PinnedVoice(
        name: 'Bright',
        model: '/models/fixture',
        seed: 51,
        description: 'a bright young woman',
      ),
    ]);
    final harness = await Harness.start(
      tester,
      seedSalt: true,
      describing: false,
      pinnedVoices: store,
    );
    try {
      await chooseVoice(tester, 'Kept · Bright');
      expect(find.byKey(const Key('voice_description')), findsNothing);
      expect(
        find.text(
          'This model does not take a voice description, so it is not used.',
        ),
        findsOneWidget,
      );
      await readAndStop(harness, 1);
      final request = renderOf(renderRequests(harness).last);
      expect(request, isNot(contains('instruction')));
      expect(request['seed_salt'], '51');
    } finally {
      await harness.close();
    }
  });

  testWidgets('a pinned voice keeps its description and editing it unpins', (
    tester,
  ) async {
    final store = MemoryPinnedVoiceStore();
    final harness = await Harness.start(
      tester,
      seedSalt: true,
      describing: true,
      pinnedVoices: store,
    );
    try {
      await press(tester, 'roll_seed');
      final kept = shownSeed(tester);
      await tester.enterText(
        find.byKey(const Key('voice_description')),
        'a bright young woman',
      );
      await press(tester, 'pin_voice');
      await nameIt(tester, 'Bright');
      expect(store.voices.single.description, 'a bright young woman');
      expect(
        store.voices.single.toJson()['description'],
        'a bright young woman',
      );
      expect(
        PinnedVoice.fromJson(store.voices.single.toJson()),
        store.voices.single,
      );

      // Editing the description is another voice: the pin lets go.
      await tester.enterText(
        find.byKey(const Key('voice_description')),
        'an old man',
      );
      await tester.pumpAndSettle();
      expect(find.text('Bright · variation $kept'), findsNothing);
      expect(find.byKey(const Key('pin_voice')), findsOneWidget);

      // The selector brings the description back with the seed.
      await chooseVoice(tester, 'Kept · Bright');
      expect(find.text('Bright · variation $kept'), findsOneWidget);
      expect(
        tester
            .widget<TextField>(find.byKey(const Key('voice_description')))
            .controller!
            .text,
        'a bright young woman',
      );
      await readAndStop(harness, 1);
      final request = renderOf(renderRequests(harness).last);
      expect(request['instruction'], 'a bright young woman');
      expect(request['seed_salt'], '$kept');
    } finally {
      await harness.close();
    }
  });

  testWidgets(
    'Pin keeps a voice that the selector restores, renames and deletes',
    (tester) async {
      final store = MemoryPinnedVoiceStore();
      final harness = await Harness.start(
        tester,
        seedSalt: true,
        pinnedVoices: store,
      );
      try {
        await chooseVoice(tester, 'hk_voice_777');
        await press(tester, 'roll_seed');
        final kept = shownSeed(tester);
        await press(tester, 'pin_voice');
        await nameIt(tester, 'Calm 777');
        expect(store.voices.single.toJson(), {
          'name': 'Calm 777',
          'model': '/models/fixture',
          'seed': kept,
          'speaker': 'hk_voice_777',
          'story_id': 'ggtts-binding',
        });
        expect(find.text('Calm 777 · variation $kept'), findsOneWidget);

        // Move away: another speaker and another seed.
        await chooseVoice(tester, 'hk_voice_343');
        await press(tester, 'roll_seed');
        expect(shownSeed(tester), isNot(kept));

        // The selector brings the pinned voice back, speaker and seed.
        await chooseVoice(tester, 'Kept · Calm 777');
        expect(find.text('Calm 777 · variation $kept'), findsOneWidget);
        await readAndStop(harness, 1);
        final request = renderRequests(harness).last;
        expect((request['load'] as Map)['load']['speaker'], 'hk_voice_777');
        expect(renderOf(request)['seed_salt'], '$kept');

        await press(tester, 'rename_pin');
        await nameIt(tester, 'Warm 777');
        expect(store.voices.single.name, 'Warm 777');
        expect(store.voices.single.seed, kept);
        expect(find.text('Warm 777 · variation $kept'), findsOneWidget);

        await press(tester, 'delete_pin');
        expect(store.voices, isEmpty);
        expect(find.byKey(const Key('pin_voice')), findsOneWidget);
        await tester.ensureVisible(find.byKey(const Key('voice')));
        await tester.tap(find.byKey(const Key('voice')));
        await tester.pumpAndSettle();
        expect(find.text('Kept · Warm 777'), findsNothing);
      } finally {
        await harness.close();
      }
    },
  );

  // #1328: on a model that anchors a read with no voice, the narrator a read
  // sets is kept beside its audio, and Render again, a pin and a book's other
  // chapters read with it.
  Future<String> narratorOf(WidgetTester tester, String audioPath) async =>
      File((await tester.runAsync<String?>(() => anchorBeside(audioPath)))!)
          .readAsStringSync();

  Future<void> finishRead(Harness harness, int count, String done) async {
    await harness.waitFor('worker', count: count);
    harness.worker!.send(done);
    await harness.waitSpeakReady();
  }

  testWidgets('Render again reads with the narrator its saved read set', (
    tester,
  ) async {
    final harness = await Harness.start(
      tester,
      realPending: true,
      replayTesting: true,
      anchoring: true,
      replayPlay: (_) async {},
    );
    try {
      await harness.speak();
      await finishRead(harness, 1, 'done:narrator-1');
      final library = SavedReads(harness.root);
      final first = (await tester.runAsync(library.completedPending))!.single;
      final set = (await tester.runAsync<String?>(
        () => anchorBeside(first.audioPath),
      ))!;
      final firstRequest = renderRequests(harness).last;
      expect(firstRequest['anchorClip'], isNull);
      expect(renderOf(firstRequest)['anchor_out'], set);
      expect(await narratorOf(tester, first.audioPath), 'narrator-1');
      // The read is keyed and kept without the narrator's paths.
      final kept = first.options['render_document'] as Map;
      expect(jsonEncode(kept), isNot(contains('anchor')));

      await harness.speak();
      await harness.waitText('Playing the saved read…');
      await harness.tap('Stop');
      await harness.waitText('Replay stopped.');
      await harness.waitSpeakReady();
      await harness.tap('Render again');
      await finishRead(harness, 2, 'done:narrator-2');
      final again = renderRequests(harness).last;
      expect(again['anchorClip'], set);
      expect(renderOf(again)['anchor_clip'], set);
      expect(renderOf(again), isNot(contains('anchor_out')));
      final reads = (await tester.runAsync(library.completedPending))!;
      final second = reads.firstWhere((r) => r.token != first.token);
      expect(await narratorOf(tester, second.audioPath), 'narrator-1');
    } finally {
      await harness.close();
    }
  });

  testWidgets('a pin keeps the narrator its read set and reads with it', (
    tester,
  ) async {
    final store = MemoryPinnedVoiceStore();
    final harness = await Harness.start(
      tester,
      realPending: true,
      anchoring: true,
      pinnedVoices: store,
    );
    try {
      await press(tester, 'roll_seed');
      final seed = shownSeed(tester);
      await harness.tap('Render');
      await finishRead(harness, 1, 'done:narrator-1');
      await press(tester, 'pin_voice');
      await nameIt(tester, 'Narrator 1');
      // The pin's narrator is copied with real file I/O before it is saved.
      for (var i = 0; i < 50 && store.voices.isEmpty; i++) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 20)),
        );
        await tester.pumpAndSettle();
      }
      final pin = store.voices.single;
      expect(pin.seed, seed);
      expect(pin.anchorPath, isNotNull);
      expect(File(pin.anchorPath!).readAsStringSync(), 'narrator-1');
      expect(pin.anchorPath, startsWith(harness.root.path));
      expect(PinnedVoice.fromJson(pin.toJson()), pin);

      // Away from the pin, a read sets a narrator of its own.
      await press(tester, 'roll_seed');
      await harness.tap('Render');
      await finishRead(harness, 2, 'done:narrator-2');
      expect(renderOf(renderRequests(harness).last), contains('anchor_out'));

      // Choosing the pin gives its narrator back.
      await chooseVoice(tester, 'Kept · Narrator 1');
      expect(shownSeed(tester), seed);
      await harness.tap('Render');
      await finishRead(harness, 3, 'done');
      final request = renderRequests(harness).last;
      expect(request['anchorClip'], pin.anchorPath);
      expect(renderOf(request)['anchor_clip'], pin.anchorPath);
      expect(renderOf(request)['seed_salt'], '$seed');

      // Deleting the pin deletes its narrator, and not a book's beside it.
      final book = File(
        '${File(pin.anchorPath!).parent.path}${Platform.pathSeparator}book-x.wav',
      )..writeAsStringSync('book');
      final others = [book];
      await press(tester, 'delete_pin');
      for (var i = 0; i < 50 && File(pin.anchorPath!).existsSync(); i++) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 20)),
        );
        await tester.pumpAndSettle();
      }
      expect(store.voices, isEmpty);
      expect(File(pin.anchorPath!).existsSync(), isFalse);
      for (final other in others) {
        expect(other.existsSync(), isTrue, reason: other.path);
      }
    } finally {
      await harness.close();
    }
  });

  testWidgets('every chapter of a book reads with the first narrator set', (
    tester,
  ) async {
    final harness = await Harness.start(
      tester,
      realPending: true,
      anchoring: true,
      book: true,
    );
    try {
      await tester.ensureVisible(find.byTooltip('Open EPUB'));
      await tester.tap(find.byTooltip('Open EPUB'));
      await tester.pumpAndSettle();
      // Chapter 2 first: it sets the book's narrator.
      await tester.ensureVisible(find.byTooltip('Next chapter'));
      await tester.tap(find.byTooltip('Next chapter'));
      await tester.pumpAndSettle();
      await harness.tap('Render');
      await finishRead(harness, 1, 'done:narrator-ch2');
      final first = renderRequests(harness).last;
      expect(first['text'], 'Second words');
      expect(first['anchorClip'], isNull);
      final narrators = Directory(
        '${harness.root.path}${Platform.pathSeparator}narrators',
      );
      // The book keeps it once the read is kept, with real file I/O.
      for (var i = 0; i < 100 && !narrators.existsSync(); i++) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 20)),
        );
      }
      final stored = narrators.listSync().whereType<File>().single;
      expect(stored.readAsStringSync(), 'narrator-ch2');

      // Then chapter 1, read after it, takes chapter 2's narrator.
      await tester.ensureVisible(find.byTooltip('Previous chapter'));
      await tester.tap(find.byTooltip('Previous chapter'));
      await tester.pumpAndSettle();
      await harness.tap('Render');
      await finishRead(harness, 2, 'done');
      final second = renderRequests(harness).last;
      expect(second['text'], 'First words');
      expect(second['anchorClip'], stored.path);
      expect(renderOf(second)['anchor_clip'], stored.path);
      expect(renderOf(second), isNot(contains('anchor_out')));
      // And chapter 2 again keeps it, never a second narrator.
      await tester.ensureVisible(find.byTooltip('Next chapter'));
      await tester.tap(find.byTooltip('Next chapter'));
      await tester.pumpAndSettle();
      await harness.tap('Render');
      await finishRead(harness, 3, 'done');
      expect(renderRequests(harness).last['anchorClip'], stored.path);
      expect(narrators.listSync(), hasLength(1));
    } finally {
      await harness.close();
    }
  });

  testWidgets('the selector lists only the loaded model\'s pinned voices', (
    tester,
  ) async {
    final store = MemoryPinnedVoiceStore(const [
      PinnedVoice(
        name: 'Kept',
        model: '/models/fixture',
        seed: 51,
        speaker: 'hk_voice_343',
      ),
      PinnedVoice(name: 'Elsewhere', model: '/models/other', seed: 908),
    ]);
    final harness = await Harness.start(
      tester,
      seedSalt: true,
      pinnedVoices: store,
    );
    try {
      for (var i = 0; i < 20; i++) {
        await harness.tick();
      }
      await tester.ensureVisible(find.byKey(const Key('voice')));
      await tester.tap(find.byKey(const Key('voice')));
      await tester.pumpAndSettle();
      expect(find.text('Kept · Kept'), findsWidgets);
      expect(find.text('Kept · Elsewhere'), findsNothing);
      await tester.tap(find.text('Kept · Kept').last);
      await tester.pumpAndSettle();
      await readAndStop(harness, 1);
      expect(renderOf(renderRequests(harness).last)['seed_salt'], '51');
    } finally {
      await harness.close();
    }
  });

  testWidgets('a chosen pin survives a re-prepare: rename still finds it', (
    tester,
  ) async {
    final store = CountingPinnedVoiceStore(const [
      PinnedVoice(
        name: 'Kept',
        model: '/models/fixture',
        seed: 51,
        speaker: 'hk_voice_343',
      ),
    ]);
    final harness = await Harness.start(
      tester,
      seedSalt: true,
      pinnedVoices: store,
    );
    try {
      for (var i = 0; i < 20 && store.lists < 1; i++) {
        await harness.tick();
      }
      await chooseVoice(tester, 'Kept · Kept');
      expect(find.text('Kept · variation 51'), findsOneWidget);

      // The same model prepared again reloads the pins as new instances.
      final page =
          tester.state(find.byType(ReadPage)) as ReplayHandoffObservation;
      unawaited(page.prepareForTesting());
      for (var i = 0; i < 100 && store.lists < 2; i++) {
        await harness.tick();
      }
      expect(store.lists, 2);
      for (var i = 0; i < 10; i++) {
        await harness.tick();
      }
      expect(find.text('Kept · variation 51'), findsOneWidget);

      await press(tester, 'rename_pin');
      await nameIt(tester, 'Renamed');
      expect(store.voices.single.name, 'Renamed');
      expect(find.text('Renamed · variation 51'), findsOneWidget);
      await tester.ensureVisible(find.byKey(const Key('voice')));
      await tester.tap(find.byKey(const Key('voice')));
      await tester.pumpAndSettle();
      expect(find.text('Kept · Renamed'), findsWidgets);
      expect(find.text('Kept · Kept'), findsNothing);
      await tester.tap(find.text('Kept · Renamed').last);
      await tester.pumpAndSettle();

      await press(tester, 'delete_pin');
      expect(store.voices, isEmpty);
    } finally {
      await harness.close();
    }
  });

  testWidgets('an engine without render.seed_salt shows no seed row', (
    tester,
  ) async {
    final harness = await Harness.start(tester);
    try {
      expect(find.byKey(const Key('seed_row')), findsNothing);
      expect(find.byKey(const Key('roll_seed')), findsNothing);
    } finally {
      await harness.close();
    }
  });

  testWidgets('an audiobook export takes the read seed as its book seed root', (
    tester,
  ) async {
    final temp = Directory.systemTemp.createTempSync('ggtts-export-seed-');
    final finished = Completer<void>();
    Map<String, Object?>? capturedRender;
    final job = OfflineBookExport.forTesting(
      () => 7,
      (token) => finished.completeError(GgttsException(-5, 'stopped')),
      (_) {},
      (_, render, input, work, output, token) {
        capturedRender = render;
        return finished.future;
      },
    );
    final harness = await Harness.start(
      tester,
      seedSalt: true,
      offlineExportEnabled: true,
      offlineBookPicker: () async =>
          '${temp.path}${Platform.pathSeparator}book.epub',
      offlineSavePicker: () async =>
          '${temp.path}${Platform.pathSeparator}book.flac',
      offlineExportFactory: () => job,
    );
    try {
      await press(tester, 'roll_seed');
      final rolled = '${shownSeed(tester)}';
      expect(
        find.text('An exported audiobook uses this voice.'),
        findsOneWidget,
      );
      await tapExport(tester);
      for (var i = 0; i < 100 && capturedRender == null; i++) {
        await harness.tick();
      }
      expect(capturedRender, isNotNull);
      expect(capturedRender!['render'] as Map, isNot(contains('seed_salt')));
      // The rolled seed reaches the book as its seed root (#1350).
      expect((capturedRender!['book'] as Map)['seed_root'], rolled);
      await harness.tap('Stop export');
      await harness.waitText('Export stopped. Progress is kept for resuming.');
    } finally {
      await harness.close();
      temp.deleteSync(recursive: true);
    }
  });
  testWidgets('the open EPUB is exported without asking for its file, also '
      'after another was picked and stopped', (tester) async {
    final temp = Directory.systemTemp.createTempSync('ggtts-export-open-');
    final first = File('${temp.path}${Platform.pathSeparator}first.epub')
      ..writeAsStringSync('first');
    final second = File('${temp.path}${Platform.pathSeparator}second.epub')
      ..writeAsStringSync('second');
    final finished = Completer<void>();
    String? exported;
    final job = OfflineBookExport.forTesting(
      () => 7,
      (token) => finished.completeError(GgttsException(-5, 'stopped')),
      (_) {},
      (_, render, input, work, output, token) {
        exported = input;
        return finished.future;
      },
    );
    final keeping = Completer<String?>();
    var opened = 0;
    final harness = await Harness.start(
      tester,
      book: true,
      offlineExportEnabled: true,
      keepOpenBook: (_) async => opened++ == 0 ? first.path : keeping.future,
      offlineBookPicker: () async => fail('the open book was asked for'),
      offlineSavePicker: () async =>
          '${temp.path}${Platform.pathSeparator}book.flac',
      offlineExportFactory: () => job,
    );
    try {
      final open = find.byTooltip('Open EPUB');
      await tester.ensureVisible(open);
      await tester.tap(open);
      await tester.pumpAndSettle();
      expect(open, findsNothing);
      // Another book, stopped while its copy is being made.
      await changeBook(tester);
      await harness.tap('Stop EPUB import');
      keeping.complete(second.path);
      await tester.pumpAndSettle();
      expect(opened, 2);
      await tapExport(tester);
      for (var i = 0; i < 100 && exported == null; i++) {
        await harness.tick();
      }
      expect(exported, first.path);
      await harness.tap('Stop export');
      await harness.waitText('Export stopped. Progress is kept for resuming.');
    } finally {
      await harness.close();
      temp.deleteSync(recursive: true);
    }
  });
  testWidgets('an audiobook export starts from the narrator the reader kept '
      'for the book', (tester) async {
    final temp = Directory.systemTemp.createTempSync('ggtts-export-narrator-');
    final finished = Completer<void>();
    Map<String, Object?>? capturedRender;
    final job = OfflineBookExport.forTesting(
      () => 7,
      (token) => finished.completeError(GgttsException(-5, 'stopped')),
      (_) {},
      (_, render, input, work, output, token) {
        capturedRender = render;
        return finished.future;
      },
    );
    final epub = '${temp.path}${Platform.pathSeparator}book.epub';
    String? inspected;
    final harness = await Harness.start(
      tester,
      realPending: true,
      anchoring: true,
      book: true,
      offlineExportEnabled: true,
      offlineBookPicker: () async => epub,
      offlineSavePicker: () async =>
          '${temp.path}${Platform.pathSeparator}book.flac',
      offlineExportFactory: () => job,
      offlineBookInspector: (path) async {
        inspected = path;
        return ImportedBook.fromJson(
          '{"format":"ggtts-book-chapters/1","title":"Test book","chapters":[{"title":"One","skippable":false,"blocks":[{"text":"First words"}],"chunks":[{"paragraph":0}]},{"title":"Two","skippable":false,"blocks":[{"text":"Second words"}],"chunks":[{"paragraph":0}]}]}',
        );
      },
    );
    try {
      await tester.ensureVisible(find.byTooltip('Open EPUB'));
      await tester.tap(find.byTooltip('Open EPUB'));
      await tester.pumpAndSettle();
      await harness.tap('Render');
      await finishRead(harness, 1, 'done:narrator-ch1');
      final narrators = Directory(
        '${harness.root.path}${Platform.pathSeparator}narrators',
      );
      for (var i = 0; i < 100 && !narrators.existsSync(); i++) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 20)),
        );
      }
      final stored = narrators.listSync().whereType<File>().single;

      await tapExport(tester);
      for (var i = 0; i < 100 && capturedRender == null; i++) {
        await harness.tick();
      }
      expect(inspected, epub);
      expect(capturedRender, isNotNull);
      // The book is drawn from the reader's narrator for it (#1354).
      expect((capturedRender!['render'] as Map)['anchor_clip'], stored.path);
      expect(capturedRender!['render'] as Map, isNot(contains('anchor_out')));
      await harness.tap('Stop export');
      await harness.waitText('Export stopped. Progress is kept for resuming.');
    } finally {
      await harness.close();
      temp.deleteSync(recursive: true);
    }
  });

  testWidgets(
    'an audiobook export of a book with no kept narrator names none',
    (tester) async {
      final temp = Directory.systemTemp.createTempSync('ggtts-export-none-');
      final finished = Completer<void>();
      Map<String, Object?>? capturedRender;
      final job = OfflineBookExport.forTesting(
        () => 7,
        (token) => finished.completeError(GgttsException(-5, 'stopped')),
        (_) {},
        (_, render, input, work, output, token) {
          capturedRender = render;
          return finished.future;
        },
      );
      final harness = await Harness.start(
        tester,
        anchoring: true,
        offlineExportEnabled: true,
        offlineBookPicker: () async =>
            '${temp.path}${Platform.pathSeparator}book.epub',
        offlineSavePicker: () async =>
            '${temp.path}${Platform.pathSeparator}book.flac',
        offlineExportFactory: () => job,
        offlineBookInspector: (_) async => ImportedBook.fromJson(
          '{"format":"ggtts-book-chapters/1","title":"Other","chapters":[{"title":"One","skippable":false,"blocks":[{"text":"Never read"}],"chunks":[{"paragraph":0}]}]}',
        ),
      );
      try {
        await tapExport(tester);
        for (var i = 0; i < 100 && capturedRender == null; i++) {
          await harness.tick();
        }
        expect(capturedRender, isNotNull);
        expect(
          capturedRender!['render'] as Map,
          isNot(contains('anchor_clip')),
        );
        await harness.tap('Stop export');
        await harness.waitText(
          'Export stopped. Progress is kept for resuming.',
        );
      } finally {
        await harness.close();
        temp.deleteSync(recursive: true);
      }
    },
  );
  testWidgets('offline export can be stopped and keeps resumable work', (
    tester,
  ) async {
    final temp = Directory.systemTemp.createTempSync('ggtts-export-ui-');
    final finished = Completer<void>();
    final calls = <String>[];
    Map<String, Object?>? capturedRender;
    final job = OfflineBookExport.forTesting(
      () => 7,
      (token) {
        calls.add('stop:$token');
        finished.completeError(GgttsException(-5, 'stopped'));
      },
      (token) => calls.add('free:$token'),
      (_, render, input, work, output, token) {
        capturedRender = render;
        calls.add('run:$input:$work:$output:$token');
        return finished.future;
      },
    );
    final target = '${temp.path}${Platform.pathSeparator}book.flac';
    final harness = await Harness.start(
      tester,
      offlineExportEnabled: true,
      offlineBookPicker: () async =>
          '${temp.path}${Platform.pathSeparator}book.epub',
      offlineSavePicker: () async => target,
      offlineExportFactory: () => job,
    );
    try {
      await tapExport(tester);
      for (var i = 0; i < 100 && calls.isEmpty; i++) {
        await harness.tick();
      }
      expect(
        calls,
        isNotEmpty,
        reason: find
            .byKey(const Key('error'))
            .evaluate()
            .map((e) => (e.widget as Text).data)
            .toList()
            .toString(),
      );
      await harness.waitText(
        'Exporting audiobook. Progress is kept beside the output.',
      );
      expect(capturedRender!['output'], isNull);
      expect((capturedRender!['render'] as Map)['first_chunk_ceiling'], 0);
      expect(calls.single, contains('$target.ggtts-work'));
      await harness.tap('Stop export');
      await harness.waitText('Export stopped. Progress is kept for resuming.');
      expect(calls, contains('stop:7'));
      expect(calls, contains('free:7'));
    } finally {
      await harness.close();
      temp.deleteSync(recursive: true);
    }
  });
  testWidgets(
    'offline export refuses an existing destination before starting',
    (tester) async {
      final temp = Directory.systemTemp.createTempSync(
        'ggtts-export-existing-',
      );
      final target = File('${temp.path}${Platform.pathSeparator}book.flac');
      target.writeAsStringSync('existing');
      var started = false;
      final harness = await Harness.start(
        tester,
        offlineExportEnabled: true,
        offlineBookPicker: () async =>
            '${temp.path}${Platform.pathSeparator}book.epub',
        offlineSavePicker: () async => target.path,
        offlineExportFactory: () {
          started = true;
          throw StateError('should not start');
        },
      );
      try {
        await tapExport(tester);
        for (
          var i = 0;
          i < 100 && find.byKey(const Key('error')).evaluate().isEmpty;
          i++
        ) {
          await harness.tick();
        }
        expect(
          find.textContaining('existing files are not replaced'),
          findsOneWidget,
        );
        expect(started, isFalse);
        expect(target.readAsStringSync(), 'existing');
      } finally {
        await harness.close();
        temp.deleteSync(recursive: true);
      }
    },
  );

  // The engine is prepared online (the cache lacked a file, so the person chose
  // to download). A plain read must send that same offline value, or the
  // resident engine sees a changed document and reloads (a LiteRT GPU decoder
  // then compiles again).
  testWidgets('after an online prepare a plain read sends offline=false', (
    tester,
  ) async {
    final harness = await Harness.start(tester, downloadFirst: true);
    try {
      await harness.speak();
      await harness.waitFor('worker');
      final request = harness.events.whereType<Map>().firstWhere(
        (event) => event['kind'] == 'render_request',
      );
      expect(((request['load'] as Map)['load'] as Map)['offline'], false);
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
    } finally {
      await harness.close();
    }
  });

  for (final supported in [true, false]) {
    testWidgets(
      'preset prefetch $supported preserves the correct load policy',
      (tester) async {
        String? requested;
        final harness = await Harness.start(
          tester,
          steering: true,
          prefetchSteering: (url, _) async {
            requested = url;
            return supported;
          },
        );
        try {
          await tester.ensureVisible(
            find.byKey(const Key('advanced_controls')),
          );
          await tester.tap(find.byKey(const Key('advanced_controls')));
          await tester.pumpAndSettle();
          await tester.ensureVisible(find.byKey(const Key('steering_preset')));
          await tester.tap(find.byKey(const Key('steering_preset')));
          await tester.pumpAndSettle();
          await tester.tap(find.text('Sad').last);
          await tester.pumpAndSettle();
          await harness.speak();
          await harness.waitFor('worker');
          expect(requested, contains('/sad.safetensors'));
          final request = harness.events.whereType<Map>().firstWhere(
            (event) => event['kind'] == 'render_request',
          );
          expect(
            ((request['load'] as Map)['load'] as Map)['offline'],
            supported,
          );
          harness.worker!.send('stopped');
          await harness.waitText('Read stopped.');
        } finally {
          await harness.close();
        }
      },
    );
  }

  testWidgets('stopping while prefetch waits never starts rendering', (
    tester,
  ) async {
    final prefetch = Completer<bool>();
    final began = Completer<void>();
    final harness = await Harness.start(
      tester,
      steering: true,
      prefetchSteering: (_, _) {
        began.complete();
        return prefetch.future;
      },
    );
    try {
      await tester.ensureVisible(find.byKey(const Key('advanced_controls')));
      await tester.tap(find.byKey(const Key('advanced_controls')));
      await tester.pumpAndSettle();
      await tester.ensureVisible(find.byKey(const Key('steering_preset')));
      await tester.tap(find.byKey(const Key('steering_preset')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Sad').last);
      await tester.pumpAndSettle();
      await harness.speak();
      for (var i = 0; i < 100 && !began.isCompleted; i++) {
        await harness.tick();
      }
      expect(began.isCompleted, isTrue);
      await harness.tap('Stop');
      prefetch.complete(true);
      await harness.waitText('Read stopped.');
      expect(harness.worker, isNull);
    } finally {
      if (!prefetch.isCompleted) prefetch.complete(true);
      await harness.close();
    }
  });
  testWidgets('playback controls and activity share a row on a wide screen', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(1100, 800);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final harness = await Harness.start(tester);
    try {
      await harness.speak();
      await harness.waitFor('worker');
      await tester.pump();
      final stop = tester.getCenter(find.text('Stop'));
      final status = tester.getCenter(find.byKey(const Key('status')));
      expect((stop.dy - status.dy).abs(), lessThan(2));
      expect(tester.takeException(), isNull);
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
    } finally {
      await harness.close();
    }
  });
  for (final size in [const Size(320, 640), const Size(640, 360)]) {
    testWidgets(
      'active Stop stays reachable while diagnostics scroll at $size',
      (tester) async {
        tester.view.physicalSize = size;
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        final harness = await Harness.start(tester, enlargedText: true);
        try {
          await toggleDiagnostics(tester);
          await harness.speak();
          await harness.waitFor('worker');
          await tester.drag(
            find.byKey(const Key('activity_scroll')),
            const Offset(0, -300),
          );
          await tester.pump();
          final pinned = find.byKey(const Key('pinned_stop'));
          expect(pinned.hitTestable(), findsOneWidget);
          expect(
            tester.getBottomRight(pinned).dy,
            lessThanOrEqualTo(size.height),
          );
          await tester.tap(pinned);
          await harness.waitFor('stop');
          harness.worker!.send('stopped');
          await harness.waitText('Read stopped.');
          expect(tester.takeException(), isNull);
        } finally {
          await harness.close();
        }
      },
    );
  }
  for (final action in ['Speak', 'Render']) {
    testWidgets('$action submits only the selected EPUB chapter by default', (
      tester,
    ) async {
      final harness = await Harness.start(tester, book: true, largeBook: true);
      try {
        await tester.ensureVisible(find.byTooltip('Open EPUB'));
        await tester.tap(find.byTooltip('Open EPUB'));
        await tester.pumpAndSettle();
        expect(
          find.byTooltip('Speak and Render use only this chapter.'),
          findsOneWidget,
        );
        await harness.tap(action);
        await harness.waitFor('worker');
        final request = harness.events.whereType<Map>().firstWhere(
          (event) => event['kind'] == 'render_request',
        );
        final text = request['text'] as String;
        expect(text.length, 'First words'.length);
        expect(text, 'First words');
        expect(find.text('11 characters in this chapter'), findsOneWidget);
        harness.worker!.send('stopped');
        await harness.waitText('Read stopped.');
      } finally {
        await harness.close();
      }
    });
  }

  testWidgets('continuous reading opts in and resets for a replacement EPUB', (
    tester,
  ) async {
    final harness = await Harness.start(tester, book: true);
    try {
      await harness.openContinuousBook();
      expect(
        find.text('Goes on by itself. Keeps up to 1 GB of unsaved chapters.'),
        findsOneWidget,
      );
      await harness.speak();
      await harness.waitFor('worker');
      final request = harness.events.whereType<Map>().firstWhere(
        (event) => event['kind'] == 'render_request',
      );
      expect(request['text'], 'First words');
      final scope = find.byKey(const Key('read_to_end'));
      expect(tester.widget<FilterChip>(scope).onSelected, isNull);
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
      await harness.waitSpeakReady();
      await changeBook(tester);
      await tester.pumpAndSettle();
      expect(find.text('11 characters in this chapter'), findsOneWidget);
      expect(tester.widget<FilterChip>(scope).selected, isFalse);
    } finally {
      await harness.close();
    }
  });

  testWidgets('book playback and chapter navigation fit enlarged text', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(320, 640);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final harness = await Harness.start(
      tester,
      book: true,
      followGeneration: true,
      enlargedText: true,
      offlineExportEnabled: true,
    );
    try {
      expect(find.text('Open book'), findsOneWidget);
      await tester.ensureVisible(find.byTooltip('Open EPUB'));
      expect(find.byTooltip('Open EPUB').hitTestable(), findsOneWidget);
      await tester.tap(find.byTooltip('Open EPUB'));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('page_menu')), findsOneWidget);
      expect(tester.takeException(), isNull);
      await tester.ensureVisible(find.byTooltip('Next chapter'));
      await tester.tap(find.byTooltip('Next chapter'));
      await tester.pump();
      expect(find.text('2 / 2 · Two'), findsOneWidget);
      expect(tester.takeException(), isNull);
      await harness.speak();
      await harness.waitFor('worker');
      await tester.ensureVisible(find.byKey(const Key('page_menu')));
      await tester.tap(find.byKey(const Key('page_menu')));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 400));
      expect(
        tester
            .widget<PopupMenuItem<VoidCallback>>(
              find.byKey(const Key('change_book')),
            )
            .enabled,
        isFalse,
      );
      expect(
        find.text('Wait until the current work ends.'),
        findsOneWidget,
      );
      await tester.tapAt(const Offset(4, 4));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 400));
      expect(find.widgetWithText(FilledButton, 'Speak'), findsNothing);
      expect(find.text('Stop'), findsOneWidget);
      expect(find.text('Pause'), findsOneWidget);
      harness.worker!.send('start_follow');
      await harness.waitText('Following generated text · audio may be behind');
      expect(tester.takeException(), isNull);
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
    } finally {
      await harness.close();
    }
  });
  testWidgets('experimental recovery resumes only after a fenced position', (
    tester,
  ) async {
    final harness = await Harness.start(
      tester,
      book: true,
      twoLines: true,
      follow: true,
      recovery: true,
      // A read that cannot be stopped stays where it is, so the reader can
      // look at another chapter meanwhile.
      cancellable: false,
    );
    try {
      await harness.openTwoLineChapter();
      expect(find.text('Test book'), findsOneWidget);
      final chapterText = tester
          .widget<BookChapterView>(find.byType(BookChapterView))
          .text;
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('start_follow');
      await harness.waitFor('followMonitor');
      harness.followMonitor!.send(1);
      await harness.waitText('1 / 2 · One');
      expect(
        identical(
          tester.widget<BookChapterView>(find.byType(BookChapterView)).text,
          chapterText,
        ),
        isTrue,
      );
      await tester.tap(find.byTooltip('Next chapter'));
      await tester.pump();
      await tester.tap(find.byTooltip('Previous chapter'));
      await tester.pump();
      expect(find.byKey(const Key('resume_following')), findsOneWidget);
      harness.followMonitor!.send('invalid');
      await harness.waitText('Following unavailable');
      expect(find.byKey(const Key('active_spoken_text')), findsNothing);
      expect(find.byKey(const Key('resume_following')), findsNothing);
      harness.followMonitor!.send({
        'head': 5,
        'submitted': 10,
        'rate': 10,
        'fence': 5,
      });
      for (var i = 0; i < 5; i++) {
        await harness.tick();
      }
      expect(find.text('Following unavailable'), findsOneWidget);
      expect(find.text('1 / 2 · One'), findsOneWidget);
      harness.followMonitor!.send({
        'head': 6,
        'submitted': 10,
        'rate': 10,
        'fence': 5,
      });
      for (var i = 0; i < 5; i++) {
        await harness.tick();
      }
      expect(find.text('1 / 2 · One'), findsOneWidget);
      expect(find.byKey(const Key('resume_following')), findsOneWidget);
      await tester.ensureVisible(find.byKey(const Key('resume_following')));
      expect(
        find.byKey(const Key('resume_following')).hitTestable(),
        findsOneWidget,
      );
      await tester.tap(find.byKey(const Key('resume_following')));
      await tester.pump();
      await harness.waitSpoken('Second words');
      expect(find.byKey(const Key('active_spoken_text')), findsOneWidget);
      expect(find.text('Following unavailable'), findsNothing);
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
    } finally {
      await harness.close();
    }
  });

  testWidgets('follows a verified playback head and lets the reader browse', (
    tester,
  ) async {
    final harness = await Harness.start(
      tester,
      book: true,
      twoLines: true,
      follow: true,
      cancellable: false,
    );
    try {
      await harness.openTwoLineChapter();
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('start_follow');
      await harness.waitFor('followMonitor');
      harness.followMonitor!.send(1);
      await harness.waitText('1 / 2 · One');
      for (
        var i = 0;
        i < 30 &&
            find.byKey(const Key('active_spoken_text')).evaluate().isEmpty;
        i++
      ) {
        await harness.tick();
      }
      expect(find.byKey(const Key('active_spoken_text')), findsOneWidget);
      await tester.pump(const Duration(seconds: 3));
      expect(find.byKey(const Key('active_spoken_text')), findsNothing);
      harness.followMonitor!.send(6);
      await harness.waitSpoken('Second words');
      expect(find.byKey(const Key('active_spoken_text')), findsOneWidget);
      await tester.ensureVisible(find.byTooltip('Next chapter'));
      await tester.tap(find.byTooltip('Next chapter'));
      await tester.pump();
      expect(find.byKey(const Key('resume_following')), findsOneWidget);
      harness.followMonitor!.send(7);
      await harness.tick();
      expect(find.text('2 / 2 · Two'), findsOneWidget);
      await tester.ensureVisible(find.byKey(const Key('resume_following')));
      expect(
        find.byKey(const Key('resume_following')).hitTestable(),
        findsOneWidget,
      );
      await tester.tap(find.byKey(const Key('resume_following')));
      await tester.pump();
      expect(find.text('1 / 2 · One'), findsOneWidget);
      harness.followMonitor!.send('invalid');
      for (var i = 0; i < 20; i++) {
        await harness.tick();
      }
      expect(find.byKey(const Key('active_spoken_text')), findsNothing);
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
    } finally {
      await harness.close();
    }
  });
  testWidgets('#1397 AC3: after a move back in a live read, the highlight '
      'follows the new position', (tester) async {
    final harness = await Harness.start(
      tester,
      book: true,
      twoLines: true,
      follow: true,
    );
    final feeder = _FakeLiveFeeder(10)..limit = 10;
    try {
      await harness.openTwoLineChapter();
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('start_follow');
      harness.worker!.send({'liveFeeder': feeder.port.sendPort});
      await harness.waitFor('followMonitor');
      // Playing the second chunk (stream samples 5 to 8).
      harness.followMonitor!.send(7);
      await harness.waitSpoken('Second words');
      // Back to stream sample 1, which the output plays from its frame 7.
      feeder.outputFrames = 7;
      final page = tester.state(find.byType(ReadPage)) as LiveReadMoves;
      final moved = (await tester.runAsync(() => page.moveLiveRead(1)))!;
      expect(moved.sample, 1);
      await harness.waitSpoken('First words');
      expect(find.byKey(const Key('active_spoken_text')), findsOneWidget);
      // Playing on from there, still in the first chunk.
      harness.followMonitor!.send(9);
      for (var i = 0; i < 10; i++) {
        await harness.tick();
      }
      expect(harness.spoken, 'First words');
      expect(find.byKey(const Key('active_spoken_text')), findsOneWidget);
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
    } finally {
      feeder.port.close();
      await harness.close();
    }
  });
  testWidgets('adaptive EPUB following respects speech gaps and stale output', (
    tester,
  ) async {
    final harness = await Harness.start(
      tester,
      book: true,
      twoLines: true,
      follow: true,
      adaptive: true,
    );
    try {
      await harness.openTwoLineChapter();
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('start_follow');
      harness.worker!.send('adaptive-first');
      await harness.waitText('1 / 2 · One');
      for (
        var i = 0;
        i < 30 &&
            find.byKey(const Key('active_spoken_text')).evaluate().isEmpty;
        i++
      ) {
        await harness.tick();
      }
      expect(find.byKey(const Key('active_spoken_text')), findsOneWidget);
      harness.worker!.send('adaptive-gap');
      for (var i = 0; i < 10; i++) {
        await harness.tick();
      }
      expect(find.byKey(const Key('active_spoken_text')), findsNothing);
      harness.worker!.send('adaptive-stale-second');
      for (var i = 0; i < 10; i++) {
        await harness.tick();
      }
      expect(find.byKey(const Key('active_spoken_text')), findsNothing);
      expect(find.text('1 / 2 · One'), findsOneWidget);
      harness.worker!.send('adaptive-second');
      await harness.waitSpoken('Second words');
      expect(find.byKey(const Key('active_spoken_text')), findsOneWidget);
      await harness.tap('Pause');
      await harness.waitText('Resume');
      expect(harness.spoken, 'Second words');
      await harness.tap('Resume');
      await harness.waitText('Pause');
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
      expect(find.byKey(const Key('active_spoken_text')), findsNothing);
    } finally {
      await harness.close();
    }
  });

  testWidgets('desktop follows generated text with an explicit timing label', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(1100, 800);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final harness = await Harness.start(
      tester,
      book: true,
      twoLines: true,
      followGeneration: true,
      cancellable: false,
    );
    try {
      await harness.openTwoLineChapter();
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('start_follow');
      await harness.waitSpoken('Second words');
      expect(find.byKey(const Key('generation_follow_label')), findsOneWidget);
      expect(
        find.text('Following generated text · audio may be behind'),
        findsOneWidget,
      );
      final controls = find.byKey(const Key('chapter_follow_controls'));
      expect(
        find.descendant(
          of: controls,
          matching: find.byKey(const Key('generation_follow_label')),
        ),
        findsOneWidget,
      );
      expect(find.byKey(const Key('active_spoken_text')), findsOneWidget);
      await tester.tap(find.byTooltip('Next chapter'));
      await tester.pump();
      expect(find.byKey(const Key('resume_following')), findsOneWidget);
      expect(find.byKey(const Key('generation_follow_label')), findsNothing);
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
    } finally {
      await harness.close();
    }
  });
  testWidgets('desktop follows output handoff and stops on invalid evidence', (
    tester,
  ) async {
    final harness = await Harness.start(
      tester,
      book: true,
      twoLines: true,
      followHandoff: true,
      cancellable: false,
    );
    try {
      await harness.openTwoLineChapter();
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('start_follow');
      await harness.waitFor('followMonitor');
      expect(find.byKey(const Key('handoff_follow_label')), findsOneWidget);
      expect(find.byKey(const Key('active_spoken_text')), findsNothing);
      harness.followMonitor!.send(1);
      for (
        var i = 0;
        i < 100 &&
            find.byKey(const Key('active_spoken_text')).evaluate().isEmpty;
        i++
      ) {
        await harness.tick();
      }
      expect(find.byKey(const Key('active_spoken_text')), findsOneWidget);
      harness.followMonitor!.send(6);
      await harness.waitSpoken('Second words');
      await tester.tap(find.byTooltip('Next chapter'));
      await tester.pump();
      expect(find.byKey(const Key('resume_following')), findsOneWidget);
      await tester.ensureVisible(find.byKey(const Key('resume_following')));
      expect(
        find.byKey(const Key('resume_following')).hitTestable(),
        findsOneWidget,
      );
      await tester.tap(find.byKey(const Key('resume_following')));
      await tester.pump();
      expect(find.text('1 / 2 · One'), findsOneWidget);
      harness.followMonitor!.send('invalid');
      await harness.waitText('Following unavailable');
      expect(find.byKey(const Key('active_spoken_text')), findsNothing);
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
    } finally {
      await harness.close();
    }
  });
  testWidgets('chapter restart does not begin if audio cleanup fails', (
    tester,
  ) async {
    final harness = await Harness.start(tester, book: true, failClose: true);
    try {
      await tester.tap(find.byTooltip('Open EPUB'));
      await tester.pumpAndSettle();
      await harness.speak();
      await harness.waitFor('worker');
      await tester.tap(find.byTooltip('Next chapter'));
      await tester.pump();
      await harness.waitFor('stop');
      harness.worker!.send('stopped');
      await harness.waitFor('close');
      for (var i = 0; i < 20; i++) {
        await harness.tick();
      }
      expect(harness.events.where((e) => e == 'worker'), hasLength(1));
      await harness.tap('Technical details');
      expect(find.textContaining('planted close failure'), findsOneWidget);
    } finally {
      await harness.close();
    }
  });
  testWidgets(
    '#1520 AC1: choosing a chapter of an EPUB moves the read there, closed first',
    (tester) async {
      final harness = await Harness.start(tester, book: true);
      try {
        await tester.tap(find.byTooltip('Open EPUB'));
        await tester.pumpAndSettle();
        await harness.speak();
        await harness.waitFor('worker');
        await tester.tap(find.byTooltip('Next chapter'));
        await tester.pump();
        expect(find.byKey(const Key('read_selected_chapter')), findsNothing);
        await harness.waitFor('stop');
        expect(harness.events.where((e) => e == 'worker'), hasLength(1));
        harness.worker!.send('stopped');
        await harness.waitFor('close');
        await harness.waitFor('worker', count: 2);
        final requests = harness.events
            .whereType<Map>()
            .where((e) => e['kind'] == 'render_request')
            .toList();
        expect(requests.first['text'], 'First words');
        expect(requests.last['text'], 'Second words');
        expect(
          harness.events.indexOf('close'),
          lessThan(harness.events.lastIndexOf('worker')),
        );
        harness.worker!.send('stopped');
        await harness.waitText('Read stopped.');
      } finally {
        await harness.close();
      }
    },
  );
  group('#1520 EPUB chapters', () {
    Future<void> openBook(Harness harness) async {
      await harness.tester.tap(find.byTooltip('Open EPUB'));
      await harness.tester.pumpAndSettle();
      await harness.tester.ensureVisible(find.byKey(const Key('chapter')));
      await harness.tester.pumpAndSettle();
    }

    final player = find.byKey(const Key('completed_player'));
    List<Object?> texts(Harness harness) => [
      for (final event in harness.events)
        if (event is Map && event['kind'] == 'render_request') event['text'],
    ];
    Future<void> until(
      Harness harness,
      bool Function() done,
      String what,
    ) async {
      for (var i = 0; i < 500 && !done(); i++) {
        await harness.tick();
      }
      expect(done(), isTrue, reason: what);
    }

    Future<void> step(Harness harness, String tooltip) async {
      final button = find.byTooltip(tooltip);
      await harness.tester.ensureVisible(button);
      await harness.tester.tap(button);
      await harness.tester.pump();
    }

    Future<void> finish(Harness harness, {int count = 1}) async {
      await harness.waitFor('worker', count: count);
      harness.worker!.send('done');
      await until(
        harness,
        () =>
            player.evaluate().isNotEmpty &&
            harness.tester
                    .widget<IconButton>(find.byKey(const Key('player_play')))
                    .onPressed !=
                null,
        'the finished chapter has no player',
      );
    }

    testWidgets('AC1: the last of two quick choices is read', (tester) async {
      final harness = await Harness.start(tester, book: true);
      try {
        await openBook(harness);
        await harness.speak();
        await harness.waitFor('worker');
        await step(harness, 'Next chapter');
        await step(harness, 'Previous chapter');
        await harness.waitFor('stop');
        harness.worker!.send('stopped');
        await harness.waitFor('worker', count: 2);
        expect(texts(harness), ['First words', 'First words']);
        harness.worker!.send('stopped');
        await harness.waitText('Read stopped.');
      } finally {
        await harness.close();
      }
    });

    testWidgets('AC2, AC5: each chapter has and plays its own audio', (
      tester,
    ) async {
      final made = <_PlayerAudio>[];
      final harness = await Harness.start(
        tester,
        book: true,
        realPending: true,
        completedAudio: () {
          final audio = _PlayerAudio();
          made.add(audio);
          return audio;
        },
      );
      try {
        await openBook(harness);
        await harness.speak();
        await finish(harness);
        expect(find.text('1 of 2 chapters have audio'), findsOneWidget);
        // Nothing plays: the choice only shows the chapter, with no player.
        await step(harness, 'Next chapter');
        for (var i = 0; i < 10; i++) {
          await harness.tick();
        }
        expect(player, findsNothing);
        expect(texts(harness), hasLength(1));
        await step(harness, 'Previous chapter');
        expect(player, findsOneWidget);

        // It plays: the next chapter has no audio, so it is read.
        await tester.ensureVisible(find.byKey(const Key('player_play')));
        await tester.tap(find.byKey(const Key('player_play')));
        await until(
          harness,
          () => made.isNotEmpty && made.last.calls.contains('resume'),
          'the recording does not play',
        );
        await step(harness, 'Next chapter');
        await harness.waitFor('worker', count: 2);
        expect(texts(harness).last, 'Second words');
        expect(made.last.calls, contains('dispose'));
        await finish(harness, count: 2);
        expect(find.text('2 of 2 chapters have audio'), findsOneWidget);

        // Both have audio: the choice plays the other, and makes nothing.
        final before = made.length;
        await tester.ensureVisible(find.byKey(const Key('player_play')));
        await tester.tap(find.byKey(const Key('player_play')));
        await until(
          harness,
          () => made.length > before && made.last.calls.contains('resume'),
          'the second recording does not play',
        );
        await step(harness, 'Previous chapter');
        await until(
          harness,
          () => made.length > before + 1 && made.last.calls.contains('resume'),
          'the first recording does not take over',
        );
        expect(made.last.calls.first, isNot(made[before].calls.first));
        expect(texts(harness), hasLength(2));

        // The list says which chapters have audio.
        await tester.ensureVisible(find.byKey(const Key('chapter')));
        await tester.tap(find.byKey(const Key('chapter')));
        await tester.pumpAndSettle();
        expect(find.text('Has audio'), findsNWidgets(2));
        await tester.tap(find.byTooltip('Close'));
        await tester.pumpAndSettle();
      } finally {
        await harness.close();
      }
    });

    testWidgets('AC2: quick choices while a recording plays end at the last '
        'one, which plays', (tester) async {
      final made = <_PlayerAudio>[];
      final harness = await Harness.start(
        tester,
        book: true,
        realPending: true,
        completedAudio: () {
          final audio = _PlayerAudio();
          made.add(audio);
          return audio;
        },
      );
      try {
        await openBook(harness);
        await harness.speak();
        await finish(harness);
        await tester.ensureVisible(find.byKey(const Key('player_play')));
        await tester.tap(find.byKey(const Key('player_play')));
        await until(
          harness,
          () => made.isNotEmpty && made.last.calls.contains('resume'),
          'the recording does not play',
        );
        final before = made.length;
        await step(harness, 'Next chapter');
        await step(harness, 'Previous chapter');
        await until(
          harness,
          () => made.length > before && made.last.calls.contains('resume'),
          'the last choice does not play',
        );
        expect(texts(harness), hasLength(1));
        expect(find.text('1 / 2 · One'), findsOneWidget);
      } finally {
        await harness.close();
      }
    });

    testWidgets('AC3: a choice ends a paused read and starts nothing', (
      tester,
    ) async {
      final harness = await Harness.start(tester, book: true);
      try {
        await openBook(harness);
        await harness.speak();
        await harness.waitFor('worker');
        harness.worker!.send('audio');
        await harness.waitButton('Pause');
        await harness.tap('Pause');
        await harness.waitButton('Resume');
        await step(harness, 'Next chapter');
        await harness.waitFor('stop');
        harness.worker!.send('stopped');
        await harness.waitSpeakReady();
        for (var i = 0; i < 10; i++) {
          await harness.tick();
        }
        expect(texts(harness), hasLength(1));
        expect(find.text('2 / 2 · Two'), findsOneWidget);
      } finally {
        await harness.close();
      }
    });

    for (final stopped in [false, true]) {
      testWidgets('a chapter chosen during a voice preview keeps its unsaved '
          'recording, preview ${stopped ? 'stopped' : 'played'}', (
        tester,
      ) async {
        final harness = await Harness.start(
          tester,
          book: true,
          realPending: true,
          seedSalt: true,
          preview: true,
        );
        try {
          await openBook(harness);
          await harness.speak();
          await finish(harness);
          await step(harness, 'Next chapter');
          final roll = find.byKey(const Key('roll_seed'));
          if (roll.evaluate().isEmpty) {
            await press(tester, 'model_line');
            await tester.pumpAndSettle();
          }
          await press(tester, 'roll_seed');
          await harness.waitFor('worker', count: 2);
          await step(harness, 'Previous chapter');
          harness.worker!.send(stopped ? 'stopped' : 'done');
          await harness.waitSpeakReady();
          for (var i = 0; i < 10; i++) {
            await harness.tick();
          }
          final kept = await tester.runAsync(
            SavedReads(harness.root).completedPending,
          );
          expect(kept, hasLength(1));
          expect(kept!.single.text, 'First words');
          expect(find.text('Save read'), findsOneWidget);
        } finally {
          await harness.close();
        }
      });
    }

    testWidgets('AC5: a chapter deleted in Saved reads has no audio', (
      tester,
    ) async {
      final harness = await Harness.start(
        tester,
        book: true,
        realPending: true,
      );
      try {
        await openBook(harness);
        await harness.speak();
        await finish(harness);
        await tester.tap(find.byTooltip('Saved reads'));
        await until(
          harness,
          () => find.byType(SavedReadsPage).evaluate().isNotEmpty,
          'Saved reads does not open',
        );
        // It spins while it lists the reads, so nothing settles.
        for (var i = 0; i < 50; i++) {
          await harness.tick();
        }
        await tester.runAsync(() async {
          final library = SavedReads(harness.root);
          for (final read in await library.completedPending()) {
            await library.discardPending(read.token);
          }
        });
        await tester.pageBack();
        await until(
          harness,
          () =>
              find.byType(SavedReadsPage).evaluate().isEmpty &&
              find.byKey(const Key('chapters_audio')).evaluate().isEmpty,
          'the chapter still has audio',
        );
        expect(player, findsNothing);
      } finally {
        await harness.close();
      }
    });

    testWidgets('an unsaved text read keeps Save when a book is opened', (
      tester,
    ) async {
      final harness = await Harness.start(
        tester,
        book: true,
        realPending: true,
      );
      try {
        await harness.speak();
        await finish(harness);
        await openBook(harness);
        for (var i = 0; i < 10; i++) {
          await harness.tick();
        }
        expect(find.text('Save read'), findsOneWidget);
        await step(harness, 'Next chapter');
        expect(player, findsNothing);
      } finally {
        await harness.close();
      }
    });

    testWidgets('AC3: a render stays at its chapter', (tester) async {
      final harness = await Harness.start(
        tester,
        book: true,
        realPending: true,
      );
      try {
        await openBook(harness);
        await harness.tap('Render');
        await harness.waitFor('worker');
        await step(harness, 'Next chapter');
        for (var i = 0; i < 10; i++) {
          await harness.tick();
        }
        expect(harness.events, isNot(contains('stop')));
        expect(find.text('2 / 2 · Two'), findsOneWidget);
        harness.worker!.send('done');
        await harness.waitSpeakReady();
        // The audio made is the first chapter's.
        expect(player, findsNothing);
        await step(harness, 'Previous chapter');
        expect(player, findsOneWidget);
      } finally {
        await harness.close();
      }
    });

    testWidgets('AC4: full screen has the chapters, and a player in place of '
        'Speak', (tester) async {
      final harness = await Harness.start(
        tester,
        book: true,
        realPending: true,
        completedAudio: _PlayerAudio.new,
      );
      try {
        await openBook(harness);
        final enter = find.byKey(const Key('enter_focus'));
        await tester.ensureVisible(enter);
        await tester.tap(enter);
        await tester.pumpAndSettle();
        final speak = find.byKey(const Key('focus_speak'));
        expect(speak, findsOneWidget);
        await tester.tap(speak);
        await tester.pump();
        await finish(harness);
        expect(speak, findsNothing);
        expect(find.byKey(const Key('focus_render')), findsNothing);
        await tester.tap(find.byKey(const Key('focus_chapter')));
        await tester.pumpAndSettle();
        expect(find.byKey(const ValueKey('chapter_audio_0')), findsOneWidget);
        expect(find.byKey(const ValueKey('chapter_audio_1')), findsNothing);
        await tester.tap(find.byKey(const ValueKey('chapter_option_1')));
        await tester.pumpAndSettle();
        expect(find.text('2 / 2 · Two'), findsOneWidget);
        expect(player, findsNothing);
        expect(speak, findsOneWidget);
        await tester.tap(find.byTooltip('Previous chapter'));
        await tester.pump();
        expect(player, findsOneWidget);
        expect(tester.takeException(), isNull);
      } finally {
        await harness.close();
      }
    });

    /// What Android is told of the read, and a press of its Stop.
    (List<String>, Future<void> Function()) watchNotice(WidgetTester tester) {
      const channel = MethodChannel('ggtts/read_playback');
      final said = <String>[];
      final messenger = tester.binding.defaultBinaryMessenger;
      messenger.setMockMethodCallHandler(channel, (call) async {
        said.add(call.method);
        return null;
      });
      addTearDown(() => messenger.setMockMethodCallHandler(channel, null));
      return (
        said,
        () => messenger.handlePlatformMessage(
          channel.name,
          channel.codec.encodeMethodCall(const MethodCall('stop')),
          (_) {},
        ),
      );
    }

    int workers(Harness harness) =>
        harness.events.where((e) => e == 'worker').length;

    Future<void> idle(Harness harness) async {
      await harness.waitSpeakReady();
      for (var i = 0; i < 20; i++) {
        await harness.tick();
      }
    }

    testWidgets('#1521 AC1: the next chapter starts by itself', (tester) async {
      final (said, _) = watchNotice(tester);
      final harness = await Harness.start(
        tester,
        book: true,
        realPending: true,
        playbackNotice: ReadPlaybackNotice(enabled: true),
      );
      try {
        await openBook(harness);
        await harness.tap('Read to end of book');
        await harness.speak();
        await harness.waitFor('worker');
        harness.worker!.send('done');
        await harness.waitFor('worker', count: 2);
        expect(texts(harness), ['First words', 'Second words']);
        expect(find.text('2 / 2 · Two'), findsOneWidget);
        expect(
          said,
          isNot(contains('stop')),
          reason: 'off screen, no new service could start',
        );
        await finish(harness, count: 2);
        await idle(harness);
        expect(find.text('2 of 2 chapters have audio'), findsOneWidget);
        expect(workers(harness), 2);
        expect(said.last, 'stop');
        final kept = await tester.runAsync(
          SavedReads(harness.root).completedPending,
        );
        expect(kept!.map((read) => read.text).toSet(), {
          'First words',
          'Second words',
        });
      } finally {
        await harness.close();
      }
    });

    for (final offScreen in [false, true]) {
      testWidgets('#1521 AC2: a next chapter with audio plays it, app '
          '${offScreen ? 'off' : 'on'} screen', (tester) async {
        final (said, _) = watchNotice(tester);
        final made = <_PlayerAudio>[];
        final harness = await Harness.start(
          tester,
          book: true,
          realPending: true,
          playbackNotice: ReadPlaybackNotice(enabled: true),
          completedAudio: () {
            final audio = _PlayerAudio();
            made.add(audio);
            return audio;
          },
        );
        try {
          await openBook(harness);
          await step(harness, 'Next chapter');
          await harness.speak();
          await finish(harness);
          await step(harness, 'Previous chapter');
          await harness.tap('Read to end of book');
          await harness.speak();
          await harness.waitFor('worker', count: 2);
          said.clear();
          if (offScreen) {
            for (final state in [
              AppLifecycleState.inactive,
              AppLifecycleState.hidden,
              AppLifecycleState.paused,
            ]) {
              tester.binding.handleAppLifecycleStateChanged(state);
            }
          }
          harness.worker!.send('done');
          await until(
            harness,
            () => made.isNotEmpty && made.last.calls.contains('resume'),
            'the next chapter does not play',
          );
          expect(workers(harness), 2);
          expect(said, isNot(contains('stop')));
          if (offScreen) return;
          expect(find.text('2 / 2 · Two'), findsOneWidget);

          // Nothing follows the last chapter.
          final before = made.length;
          made.last.completionEvents.add(null);
          await idle(harness);
          expect(made, hasLength(before));
          expect(said.last, 'stop');

          // A recording that plays to its end goes on as a read does.
          await step(harness, 'Previous chapter');
          await tester.ensureVisible(find.byKey(const Key('player_play')));
          await tester.tap(find.byKey(const Key('player_play')));
          await until(
            harness,
            () => made.length > before && made.last.calls.contains('resume'),
            'the first chapter does not play',
          );
          said.clear();
          made.last.completionEvents.add(null);
          await until(
            harness,
            () =>
                made.length > before + 1 && made.last.calls.contains('resume'),
            'the second chapter does not follow',
          );
          expect(find.text('2 / 2 · Two'), findsOneWidget);
          expect(said, isNot(contains('stop')));
          expect(workers(harness), 2);
        } finally {
          if (offScreen) {
            for (final state in [
              AppLifecycleState.hidden,
              AppLifecycleState.inactive,
              AppLifecycleState.resumed,
            ]) {
              tester.binding.handleAppLifecycleStateChanged(state);
            }
          }
          await harness.close();
        }
      });
    }

    for (final stopped in [false, true]) {
      testWidgets('#1521, #1545: a reading goes on to the next chapter while the '
          'queue ${stopped ? 'is stopped' : 'works'}', (tester) async {
        final (said, _) = watchNotice(tester);
        final made = <_PlayerAudio>[];
        final harness = await Harness.start(
          tester,
          book: true,
          realPending: true,
          seedSalt: true,
          playbackNotice: ReadPlaybackNotice(enabled: true),
          completedAudio: () {
            final audio = _PlayerAudio();
            made.add(audio);
            return audio;
          },
        );
        try {
          final add = find.byKey(const Key('render_later'));
          await until(
            harness,
            () => add.evaluate().isNotEmpty,
            'the queue was not read',
          );
          await tester.enterText(find.byKey(const Key('text')), 'for later');
          await tester.pump();
          await tester.ensureVisible(add);
          await tester.tap(add);
          await harness.waitButton('Start');
          await openBook(harness);
          await harness.speak();
          await finish(harness);
          await harness.tap('Read to end of book');
          await tester.ensureVisible(find.byKey(const Key('player_play')));
          await tester.tap(find.byKey(const Key('player_play')));
          await until(
            harness,
            () => made.isNotEmpty && made.last.calls.contains('resume'),
            'the first chapter does not play',
          );
          await harness.tap('Start');
          await harness.waitFor('worker', count: 2);
          said.clear();
          made.last.completionEvents.add(null);
          await harness.waitFor('stop');
          if (stopped) {
            final stop = find.descendant(
              of: find.byKey(const Key('render_queue')),
              matching: find.text('Stop'),
            );
            await tester.ensureVisible(stop);
            await tester.tap(stop);
            await tester.pump();
          }
          harness.worker!.send('stopped');
          await harness.waitFor('worker', count: 3);
          expect(texts(harness), ['First words', 'for later', 'Second words']);
          expect(find.text('2 / 2 · Two'), findsOneWidget);
          expect(said, isNot(contains('stop')));
          if (stopped) {
            // The chapter is read, the queue is not waiting for it, and its
            // passage is kept.
            await harness.waitButton('Start');
            harness.worker!.send('done');
            await idle(harness);
            expect(workers(harness), 3);
            expect(said.last, 'stop');
            expect(find.text('1 passage to render'), findsOneWidget);
            return;
          }
          harness.worker!.send('done');
          await harness.waitFor('worker', count: 4);
          expect(texts(harness).last, 'for later');
          expect(said.last, 'stop');
          harness.worker!.send('done');
          await harness.waitText('1 passage is in Saved reads.');
        } finally {
          await harness.close();
        }
      });
    }

    testWidgets('#1521 AC3: Stop ends the whole reading, also as a chapter '
        'ends', (tester) async {
      final (_, pressStop) = watchNotice(tester);
      final harness = await Harness.start(
        tester,
        book: true,
        realPending: true,
        holdClose: true,
        playbackNotice: ReadPlaybackNotice(enabled: true),
      );
      try {
        await openBook(harness);
        await harness.tap('Read to end of book');
        await harness.speak();
        await harness.waitFor('worker');
        harness.worker!.send('done');
        // The chapter is made, and its output closes.
        await harness.waitFor('close');
        await pressStop();
        harness.control!.send({'releaseClose': true});
        await idle(harness);
        expect(workers(harness), 1);
        expect(find.text('1 / 2 · One'), findsOneWidget);
      } finally {
        await harness.close();
      }
    });

    testWidgets('#1521 AC3: Stop as a replayed chapter ends starts nothing', (
      tester,
    ) async {
      final (_, pressStop) = watchNotice(tester);
      final ends = StreamController<void>.broadcast();
      final closing = Completer<void>();
      var disposing = false;
      final harness = await Harness.start(
        tester,
        book: true,
        realPending: true,
        replayTesting: true,
        replayEnds: ends.stream,
        replayDispose: () {
          disposing = true;
          return closing.future;
        },
        playbackNotice: ReadPlaybackNotice(enabled: true),
      );
      try {
        await openBook(harness);
        await harness.speak();
        await finish(harness);
        await harness.waitSpeakReady();
        await harness.tap('Read to end of book');
        await harness.speak();
        await harness.waitText('Playing the saved read…');
        ends.add(null);
        await until(harness, () => disposing, 'the replay does not end');
        await pressStop();
        closing.complete();
        await idle(harness);
        expect(workers(harness), 1);
        expect(find.text('1 / 2 · One'), findsOneWidget);
      } finally {
        if (!closing.isCompleted) closing.complete();
        await harness.close();
        await ends.close();
      }
    });

    testWidgets('#1521: a chapter with nothing to say is passed over', (
      tester,
    ) async {
      final harness = await Harness.start(
        tester,
        book: true,
        starsBetween: true,
        realPending: true,
      );
      try {
        await openBook(harness);
        await harness.tap('Read to end of book');
        await harness.speak();
        await harness.waitFor('worker');
        harness.worker!.send('done');
        await harness.waitFor('worker', count: 2);
        expect(texts(harness), ['First words', 'Last words']);
        expect(find.text('3 / 3 · Three'), findsOneWidget);
        harness.worker!.send('stopped');
        await harness.waitSpeakReady();
      } finally {
        await harness.close();
      }
    });

    testWidgets('#1521: Render goes on past chapters that have audio, and '
        'leaves the chapter on screen', (tester) async {
      final harness = await Harness.start(
        tester,
        book: true,
        realPending: true,
      );
      try {
        await openBook(harness);
        await harness.tap('Read to end of book');
        await harness.tap('Render');
        await harness.waitFor('worker');
        harness.worker!.send('done');
        await harness.waitFor('worker', count: 2);
        expect(texts(harness).last, 'Second words');
        await step(harness, 'Previous chapter');
        harness.worker!.send('done');
        await idle(harness);
        expect(find.text('1 / 2 · One'), findsOneWidget);
        expect(find.text('2 of 2 chapters have audio'), findsOneWidget);
        expect(player, findsOneWidget);
        expect(workers(harness), 2);
      } finally {
        await harness.close();
      }
    });

    for (final way in ['notification', 'button']) {
      testWidgets('#1535: Stop from the $way while a live read changes '
          'chapter starts nothing', (tester) async {
        final (_, pressStop) = watchNotice(tester);
        final harness = await Harness.start(
          tester,
          book: true,
          playbackNotice: ReadPlaybackNotice(enabled: true),
        );
        try {
          await openBook(harness);
          await harness.speak();
          await harness.waitFor('worker');
          await step(harness, 'Next chapter');
          await harness.waitFor('stop');
          if (way == 'button') {
            await harness.tap('Stop');
          } else {
            await pressStop();
          }
          harness.worker!.send('stopped');
          await idle(harness);
          expect(workers(harness), 1);
        } finally {
          await harness.close();
        }
      });
    }

    testWidgets('#1535: Stop from the notification while a replay changes '
        'chapter starts nothing', (tester) async {
      final (_, pressStop) = watchNotice(tester);
      final closing = Completer<void>();
      final harness = await Harness.start(
        tester,
        book: true,
        realPending: true,
        replayTesting: true,
        replayDispose: () => closing.future,
        playbackNotice: ReadPlaybackNotice(enabled: true),
      );
      try {
        await openBook(harness);
        await harness.speak();
        await finish(harness);
        await harness.waitSpeakReady();
        await harness.speak();
        await harness.waitText('Playing the saved read…');
        await step(harness, 'Next chapter');
        await harness.tick();
        await pressStop();
        closing.complete();
        await idle(harness);
        expect(workers(harness), 1);
      } finally {
        if (!closing.isCompleted) closing.complete();
        await harness.close();
      }
    });

    testWidgets('Play, then another chapter at once, reads that chapter', (
      tester,
    ) async {
      final harness = await Harness.start(
        tester,
        book: true,
        realPending: true,
        completedAudio: _PlayerAudio.new,
      );
      try {
        await openBook(harness);
        await harness.speak();
        await finish(harness);
        await tester.ensureVisible(find.byKey(const Key('player_play')));
        await tester.tap(find.byKey(const Key('player_play')));
        await step(harness, 'Next chapter');
        await harness.waitFor('worker', count: 2);
        expect(texts(harness).last, 'Second words');
        harness.worker!.send('stopped');
        await harness.waitSpeakReady();
      } finally {
        await harness.close();
      }
    });

    testWidgets('a recording that could not stop has nothing started on top '
        'of it', (tester) async {
      final made = <_PlayerAudio>[];
      final harness = await Harness.start(
        tester,
        book: true,
        realPending: true,
        completedAudio: () {
          final audio = _PlayerAudio()..failDispose = true;
          made.add(audio);
          return audio;
        },
      );
      try {
        await openBook(harness);
        await harness.speak();
        await finish(harness);
        await tester.ensureVisible(find.byKey(const Key('player_play')));
        await tester.tap(find.byKey(const Key('player_play')));
        await until(
          harness,
          () => made.isNotEmpty && made.last.calls.contains('resume'),
          'the recording does not play',
        );
        await step(harness, 'Next chapter');
        await until(
          harness,
          () => find
              .textContaining('could not stop. Restart the app')
              .evaluate()
              .isNotEmpty,
          'nothing says why the chapter does not start',
        );
        expect(workers(harness), 1);
      } finally {
        await harness.close();
      }
    });

    testWidgets('a chapter chosen during a save leaves the save to its own '
        'chapter', (tester) async {
      final harness = await Harness.start(
        tester,
        book: true,
        realPending: true,
      );
      try {
        await openBook(harness);
        await harness.speak();
        await finish(harness);
        await harness.waitSpeakReady();
        await harness.tap('Save read');
        await step(harness, 'Next chapter');
        await idle(harness);
        expect(player, findsNothing);
        final library = SavedReads(harness.root);
        expect(
          (await tester.runAsync(library.list))!.single.text,
          'First words',
        );
        await step(harness, 'Previous chapter');
        expect(player, findsOneWidget);
        expect(find.text('Save read'), findsNothing);
      } finally {
        await harness.close();
      }
    });

    testWidgets('another book does not show the unsaved chapter of the one '
        'before it', (tester) async {
      final harness = await Harness.start(
        tester,
        book: true,
        otherBook: true,
        realPending: true,
      );
      try {
        await openBook(harness);
        await harness.speak();
        await finish(harness);
        await harness.waitSpeakReady();
        await changeBook(tester);
        await tester.pumpAndSettle();
        await idle(harness);
        expect(player, findsNothing);
        expect(find.text('Save read'), findsNothing);
        // It opens where the book says its text starts.
        expect(find.text('2 / 2 · Begin'), findsOneWidget);
        final kept = await tester.runAsync(
          SavedReads(harness.root).completedPending,
        );
        expect(kept!.single.text, 'First words');
      } finally {
        await harness.close();
      }
    });
  });
  testWidgets('a voice preview leaves the text read before it to be saved', (
    tester,
  ) async {
    final harness = await Harness.start(
      tester,
      realPending: true,
      seedSalt: true,
      preview: true,
    );
    try {
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('done');
      await harness.waitSpeakReady();
      expect(find.text('Save read'), findsOneWidget);
      final roll = find.byKey(const Key('roll_seed'));
      if (roll.evaluate().isEmpty) {
        await press(tester, 'model_line');
        await tester.pumpAndSettle();
      }
      await press(tester, 'roll_seed');
      await harness.waitFor('worker', count: 2);
      harness.worker!.send('done');
      await harness.waitSpeakReady();
      expect(find.text('Save read'), findsOneWidget);
    } finally {
      await harness.close();
    }
  });
  testWidgets('trial override matches saved-read metadata and sink request', (
    tester,
  ) async {
    final harness = await Harness.start(tester);
    try {
      await harness.speak();
      await harness.waitFor('worker');
      final request = harness.events.whereType<Map>().firstWhere(
        (e) => e['kind'] == 'render_request',
      );
      expect(request['playbackPrebufferMs'], 1000);
      expect((request['options'] as Map)['playback_prebuffer_ms'], 1000);
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
    } finally {
      await harness.close();
    }
  }, skip: const int.fromEnvironment('GGTTS_TRIAL_PREBUFFER_MS') != 1000);
  testWidgets('buffered output uses neutral reading status', (tester) async {
    final harness = await Harness.start(tester, playbackPrebufferMs: 1200);
    try {
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('bufferedAudio');
      await harness.waitText('Reading...');
      expect(find.text('Generating buffered audio…'), findsNothing);
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
    } finally {
      await harness.close();
    }
  });
  testWidgets(
    'saved playback policy reaches the sink request, not the engine document',
    (tester) async {
      final harness = await Harness.start(tester, playbackPrebufferMs: 1200);
      try {
        await harness.speak();
        await harness.waitFor('worker');
        final request = harness.events.whereType<Map>().firstWhere(
          (e) => e['kind'] == 'render_request',
        );
        expect(request['playbackPrebufferMs'], 1200);
        expect((request['options'] as Map)['playback_prebuffer_ms'], 1200);
        expect((request['render'] as Map)['output'], {'stream': 'raw'});
        harness.worker!.send('done');
        await harness.waitSpeakReady();
      } finally {
        await harness.close();
      }
    },
  );
  testWidgets('read and recovery-list errors are both visible', (tester) async {
    final harness = await Harness.start(
      tester,
      failRecovery: true,
      delayInitial: true,
    );
    try {
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('unsupported');
      await harness.waitSpeakReady();
      harness.initialDirectory!.complete(harness.root);
      for (var i = 0; i < 10; i++) {
        await harness.tick();
      }
      await harness.tap('Technical details');
      expect(find.textContaining('cancellation unsupported'), findsOneWidget);
      expect(
        find.textContaining('Could not check unsaved reads'),
        findsOneWidget,
      );
    } finally {
      await harness.close();
    }
  });
  testWidgets('stale initial failure cannot replace a later successful scan', (
    tester,
  ) async {
    final harness = await Harness.start(tester, delayInitial: true);
    try {
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('unsupported');
      await harness.waitSpeakReady();
      harness.initialDirectory!.completeError(StateError('old scan failure'));
      for (var i = 0; i < 10; i++) {
        await harness.tick();
      }
      await harness.tap('Technical details');
      expect(find.textContaining('cancellation unsupported'), findsOneWidget);
      expect(
        find.textContaining('Could not check unsaved reads'),
        findsNothing,
      );
    } finally {
      await harness.close();
    }
  });

  testWidgets('stale manager scan cannot erase newer pending read or count', (
    tester,
  ) async {
    final harness = await Harness.start(
      tester,
      realPending: true,
      delayManagerScan: true,
    );
    try {
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('done');
      await harness.waitSpeakReady();
      await harness.waitText('1 unsaved read on this device — manage');
      await harness.tap('1 unsaved read on this device — manage');
      await harness.waitText('Completed reads to recover');
      await tester.pageBack();
      await tester.pump();
      for (var i = 0; i < 100 && !harness.managerScanStarted.isCompleted; i++) {
        await harness.tick();
      }
      expect(harness.managerScanStarted.isCompleted, isTrue);
      await harness.speak();
      await harness.waitFor('worker', count: 2);
      harness.worker!.send('done');
      await harness.waitSpeakReady();
      await harness.waitText('2 unsaved reads on this device — manage');
      harness.managerScan!.complete([]);
      for (var i = 0; i < 10; i++) {
        await harness.tick();
      }
      expect(
        find.text('2 unsaved reads on this device — manage'),
        findsOneWidget,
      );
      expect(find.text('Save read'), findsOneWidget);
      expect(find.text('Discard read'), findsOneWidget);
    } finally {
      if (harness.managerScan != null && !harness.managerScan!.isCompleted)
        harness.managerScan!.complete([]);
      await harness.close();
    }
  });

  testWidgets(
    'replay handoff observation belongs to the current successful play',
    (tester) async {
      final play = Completer<void>();
      final harness = await Harness.start(
        tester,
        realPending: true,
        replayTesting: true,
        replayPlay: (_) => play.future,
      );
      ReplayHandoffObservation observation() =>
          tester.state(find.byType(ReadPage)) as ReplayHandoffObservation;
      try {
        await harness.speak();
        await harness.waitFor('worker');
        harness.worker!.send('done');
        await harness.waitSpeakReady();
        final firstId = observation().readIdForTesting;
        expect(observation().replayHandoffForTesting, isNull);
        await harness.speak();
        await harness.waitText('Playing the saved read…');
        expect(observation().readIdForTesting, greaterThan(firstId));
        expect(observation().replayHandoffForTesting, isNull);
        play.complete();
        await tester.pump();
        expect(
          observation().replayHandoffForTesting?.$1,
          observation().readIdForTesting,
        );
        await harness.tap('Stop');
        await harness.waitText('Replay stopped.');
      } finally {
        if (!play.isCompleted) play.complete();
        await harness.close();
      }
    },
  );

  testWidgets(
    'failed replay falls back to render without a handoff observation',
    (tester) async {
      final harness = await Harness.start(
        tester,
        realPending: true,
        replayTesting: true,
        replayPlay: (_) async => throw StateError('play failed'),
        replayDispose: () async => throw StateError('release failed'),
      );
      try {
        await harness.speak();
        await harness.waitFor('worker');
        harness.worker!.send('done');
        await harness.waitSpeakReady();
        await harness.speak();
        await harness.waitFor('worker', count: 2);
        final observation =
            tester.state(find.byType(ReadPage)) as ReplayHandoffObservation;
        expect(observation.replayHandoffForTesting, isNull);
        harness.worker!.send('done');
        await harness.waitSpeakReady();
        expect(observation.replayHandoffForTesting, isNull);
      } finally {
        await harness.close();
      }
    },
  );

  testWidgets('Speak reuses a pending match and Render starts a new worker', (
    tester,
  ) async {
    final plays = <String>[];
    final harness = await Harness.start(
      tester,
      realPending: true,
      replayTesting: true,
      replayPlay: (path) async {
        plays.add(path);
      },
    );
    try {
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('done');
      await harness.waitSpeakReady();
      final library = SavedReads(harness.root);
      final saved = (await tester.runAsync(library.completedPending))!.single;
      await harness.speak();
      await harness.waitText('Playing the saved read…');
      await tester.pump();
      expect(plays, [saved.audioPath]);
      expect(harness.events.where((e) => e == 'worker'), hasLength(1));
      await harness.tap('Stop');
      await harness.waitText('Replay stopped.');
      await harness.waitSpeakReady();
      await harness.tap('Render');
      await harness.waitFor('worker', count: 2);
      harness.worker!.send('done');
      await harness.waitSpeakReady();
      expect(plays, [saved.audioPath]);
      expect((await tester.runAsync(library.completedPending))!, hasLength(2));
    } finally {
      await harness.close();
    }
  });
  testWidgets('Speak replays a saved match without offering Save or Discard', (
    tester,
  ) async {
    final plays = <String>[];
    final harness = await Harness.start(
      tester,
      realPending: true,
      replayTesting: true,
      replayPlay: (path) async {
        plays.add(path);
      },
    );
    try {
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('done');
      await harness.waitSpeakReady();
      await harness.tap('Save read');
      await harness.waitText('Read saved.');
      await harness.waitSpeakReady();
      final library = SavedReads(harness.root);
      final saved = (await tester.runAsync(library.list))!.single;
      expect((await tester.runAsync(library.completedPending))!, isEmpty);
      await harness.speak();
      await harness.waitText('Playing the saved read…');
      await tester.pump();
      expect(plays, [saved.audioPath]);
      expect(harness.events.where((e) => e == 'worker'), hasLength(1));
      await harness.tap('Stop');
      await harness.waitText('Replay stopped.');
      await harness.waitSpeakReady();
      expect(find.text('Save read'), findsNothing);
      expect(find.text('Discard read'), findsNothing);
      expect(find.text('Render again'), findsOneWidget);
      await harness.tap('Render');
      await harness.waitFor('worker', count: 2);
      harness.worker!.send('done');
      await harness.waitSpeakReady();
      expect(plays, [saved.audioPath]);
      expect(
        (await tester.runAsync(library.list))!.single.audioPath,
        saved.audioPath,
      );
      expect((await tester.runAsync(library.completedPending))!, hasLength(1));
    } finally {
      await harness.close();
    }
  });
  testWidgets(
    'a saved replay completes in the player and a later failure renders safely',
    (tester) async {
      final ends = StreamController<void>.broadcast();
      final harness = await Harness.start(
        tester,
        realPending: true,
        replayTesting: true,
        replayEnds: ends.stream,
      );
      try {
        await harness.speak();
        await harness.waitFor('worker');
        harness.worker!.send('done');
        await harness.waitSpeakReady();
        await harness.tap('Save read');
        await harness.waitText('Read saved.');
        await harness.waitSpeakReady();
        final library = SavedReads(harness.root);
        final saved = (await tester.runAsync(library.list))!.single;
        await harness.speak();
        await harness.waitText('Playing the saved read…');
        ends.add(null);
        await harness.waitText('Replay complete.');
        await harness.waitSpeakReady();
        expect(find.text('Save read'), findsNothing);
        expect(find.text('Discard read'), findsNothing);
        final player = tester.widget<CompletedReadPlayer>(
          find.byType(CompletedReadPlayer),
        );
        expect(player.path, saved.audioPath);
        expect(harness.events.where((e) => e == 'worker'), hasLength(1));

        await harness.speak();
        await harness.waitText('Playing the saved read…');
        ends.addError(StateError('decoder failed'));
        await harness.waitFor('worker', count: 2);
        harness.worker!.send('done');
        await harness.waitSpeakReady();
        expect(
          (await tester.runAsync(library.list))!.single.audioPath,
          saved.audioPath,
        );
        expect(
          (await tester.runAsync(library.completedPending))!,
          hasLength(1),
        );
        final observation =
            tester.state(find.byType(ReadPage)) as ReplayHandoffObservation;
        expect(observation.replayHandoffForTesting, isNull);
      } finally {
        await harness.close();
        await ends.close();
      }
    },
  );

  testWidgets('Stop interrupts a saved file still opening', (tester) async {
    final opening = Completer<void>();
    var disposed = false;
    final harness = await Harness.start(
      tester,
      realPending: true,
      replayTesting: true,
      replayPlay: (_) => opening.future,
      replayDispose: () async {
        disposed = true;
      },
    );
    try {
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('done');
      await harness.waitSpeakReady();
      await harness.tap('Save read');
      await harness.waitText('Read saved.');
      await harness.waitSpeakReady();
      await harness.speak();
      await harness.waitText('Playing the saved read…');
      await harness.tap('Stop');
      await harness.waitText('Replay stopped.');
      expect(disposed, isTrue);
      opening.completeError(StateError('cancelled open'));
      await tester.pump();
      expect(tester.takeException(), isNull);
      expect(harness.events.where((e) => e == 'worker'), hasLength(1));
    } finally {
      if (!opening.isCompleted) opening.complete();
      await harness.close();
    }
  });

  testWidgets('saved replay hides live diagnostics and stops cleanly', (
    tester,
  ) async {
    final harness = await Harness.start(
      tester,
      realPending: true,
      adaptive: true,
      replayTesting: true,
    );
    try {
      await toggleDiagnostics(tester);
      await tester.pumpAndSettle();
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('done');
      await harness.waitSpeakReady();
      await harness.speak();
      await harness.waitText('Playing the saved read…');
      expect(find.widgetWithText(FilledButton, 'Stop'), findsOneWidget);
      expect(find.text('Speak'), findsNothing);
      expect(find.text('Save read'), findsNothing);
      expect(find.text('Discard read'), findsNothing);
      expect(find.text('Buffer starting'), findsNothing);
      expect(find.text('Output queue unavailable'), findsNothing);
      expect(find.textContaining('Render buffer:'), findsNothing);
      expect(find.textContaining('Waiting for first audio'), findsNothing);
      expect(find.text('Details'), findsNothing);
      expect(
        find.byKey(const Key('read_timing_provisional_unavailable')),
        findsNothing,
      );
      expect(find.byKey(const Key('read_timing_unavailable')), findsNothing);
      await harness.tap('Stop');
      await harness.waitText('Replay stopped.');
      expect(find.text('Render again'), findsOneWidget);
      expect(find.text('Save read'), findsOneWidget);
      expect(find.text('Discard read'), findsOneWidget);
      expect(tester.takeException(), isNull);
    } finally {
      await harness.close();
    }
  });
  testWidgets(
    'recovering the current read moves its transport to the saved file',
    (tester) async {
      final harness = await Harness.start(tester, realPending: true);
      try {
        await harness.speak();
        await harness.waitFor('worker');
        harness.worker!.send('done');
        await harness.waitSpeakReady();
        await harness.waitText('1 unsaved read on this device — manage');
        final player = find.byType(CompletedReadPlayer);
        final stagePath = tester.widget<CompletedReadPlayer>(player).path;

        await harness.tap('1 unsaved read on this device — manage');
        await harness.waitText('Completed reads to recover');
        await tester.tap(find.byTooltip('Recover'));
        final library = SavedReads(harness.root);
        List<SavedRead> saved = [];
        for (var i = 0; i < 100 && saved.isEmpty; i++) {
          await harness.tick();
          saved = (await tester.runAsync(library.list))!;
        }
        final published = saved.single.audioPath;
        expect(published, isNot(stagePath));
        await tester.pageBack();
        await tester.pump();
        for (var i = 0; i < 100; i++) {
          await harness.tick();
          if (player.evaluate().isNotEmpty &&
              tester.widget<CompletedReadPlayer>(player).path == published) {
            break;
          }
        }
        expect(tester.widget<CompletedReadPlayer>(player).path, published);
        expect(
          harness.events.where((event) => event == 'worker'),
          hasLength(1),
        );
      } finally {
        await harness.close();
      }
    },
  );

  testWidgets('an audio-focus loss explains itself and offers Continue', (
    tester,
  ) async {
    final harness = await Harness.start(tester, realPending: true);
    Future<List<PendingReadInfo>> pendingReads() async => (await tester
        .runAsync(() => SavedReads(harness.root).completedPending()))!;
    final continueReading = find.byKey(const Key('continue_reading'));
    try {
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('done');
      await harness.waitSpeakReady();
      expect(await pendingReads(), hasLength(1));

      // Each focus cause has its own message and the Continue action.
      const messages = {
        'focus-transient': 'Another app took the audio for a moment, such as a call or a notification, so the read stopped. Continue reading starts it again.',
        'focus': 'Another app started playing audio, so the read stopped. Continue reading starts it again.',
        'activity-stopped': 'The read stopped when the app left the screen. Continue reading starts it again.',
      };
      var workers = 1;
      for (final entry in messages.entries) {
        await harness.speak();
        await harness.waitFor('worker', count: ++workers);
        harness.worker!.send('interrupt:${entry.key}');
        await harness.waitText('Read failed.');
        await harness.waitText(entry.value);
        await harness.waitSpeakReady();
        expect(continueReading, findsOneWidget, reason: entry.key);
        // Nothing resumes on its own.
        for (var i = 0; i < 20; i++) {
          await harness.tick();
        }
        expect(
          harness.events.where((e) => e == 'worker'),
          hasLength(workers),
          reason: entry.key,
        );
        // The earlier completed read is kept.
        expect(await pendingReads(), hasLength(1), reason: entry.key);
      }

      // Continue starts a new read on tap, and its button goes away.
      await tester.ensureVisible(continueReading);
      await tester.tap(continueReading);
      await tester.pump();
      await harness.waitFor('worker', count: ++workers);
      expect(continueReading, findsNothing);
      harness.worker!.send('done');
      await harness.waitSpeakReady();
      expect(continueReading, findsNothing);

      // An output failure keeps the generic message, still with Continue.
      await harness.speak();
      await harness.waitFor('worker', count: ++workers);
      harness.worker!.send('interrupt:output');
      await harness.waitText('Playback was interrupted. Start the read again.');
      await harness.waitSpeakReady();
      expect(continueReading, findsOneWidget);

      // Another failure, and Stop, offer no Continue.
      await harness.speak();
      await harness.waitFor('worker', count: ++workers);
      harness.worker!.send('unsupported');
      await harness.waitText('Read failed.');
      await harness.waitSpeakReady();
      expect(continueReading, findsNothing);
      await harness.speak();
      await harness.waitFor('worker', count: ++workers);
      await harness.tap('Stop');
      await harness.waitFor('stop');
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
      await harness.waitSpeakReady();
      expect(continueReading, findsNothing);
    } finally {
      await harness.close();
    }
  });

  testWidgets('multiple completed reads survive another failure and restart', (
    tester,
  ) async {
    final harness = await Harness.start(tester, realPending: true);
    Future<List<PendingReadInfo>> pendingReads() async => (await tester
        .runAsync(() => SavedReads(harness.root).completedPending()))!;
    Future<List<SavedRead>> savedReads() async =>
        (await tester.runAsync(() => SavedReads(harness.root).list()))!;
    try {
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('done');
      await harness.waitSpeakReady();
      await harness.waitText('1 unsaved read on this device — manage');
      final player = find.byType(CompletedReadPlayer);
      final firstFile = tester.widget<CompletedReadPlayer>(player).path;
      await harness.speak();
      await harness.waitFor('worker', count: 2);
      harness.worker!.send('done');
      await harness.waitSpeakReady();
      await harness.waitText('2 unsaved reads on this device — manage');
      final completedFile = tester.widget<CompletedReadPlayer>(player).path;
      expect(completedFile, isNot(firstFile));
      await harness.speak();
      await harness.waitFor('worker', count: 3);
      harness.worker!.send('unsupported');
      await harness.waitText('Read failed.');
      await harness.waitSpeakReady();
      expect(tester.widget<CompletedReadPlayer>(player).path, completedFile);
      await harness.speak();
      await harness.waitFor('worker', count: 4);
      await harness.tap('Stop');
      await harness.waitFor('stop');
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
      await harness.waitSpeakReady();
      expect(tester.widget<CompletedReadPlayer>(player).path, completedFile);
      expect(await pendingReads(), hasLength(2));
      expect(await savedReads(), isEmpty);
      await tester.pumpWidget(const SizedBox());
      await tester.pumpWidget(
        MaterialApp(
          home: ReadPage(
            collapseModelWhenReady: false,
            prepare: (_) async => {
              'schema': <String, Object?>{},
              'capabilities': <String, Object?>{},
            },
            loadSettings: () async => {},
            readDirectory: () async => harness.root,
          ),
        ),
      );
      await harness.waitText('2 unsaved reads on this device — manage');
      await harness.tap('2 unsaved reads on this device — manage');
      await harness.waitText('Completed reads to recover');
      await tester.pump(const Duration(seconds: 1));
      final pending = await pendingReads();
      expect(pending, hasLength(2));
      final first = find.byKey(ValueKey('pending-${pending[0].token}'));
      await tester.tap(
        find.descendant(of: first, matching: find.byTooltip('Recover')),
      );
      await harness.tick();
      for (var i = 0; i < 100 && (await savedReads()).isEmpty; i++) {
        await harness.tick();
      }
      expect(await savedReads(), hasLength(1));
      final second = find.byKey(ValueKey('pending-${pending[1].token}'));
      final discard = find
          .descendant(of: second, matching: find.byType(IconButton))
          .last;
      for (
        var i = 0;
        i < 100 && tester.widget<IconButton>(discard).onPressed == null;
        i++
      ) {
        await harness.tick();
      }
      await tester.tap(discard);
      for (var i = 0; i < 100 && (await pendingReads()).isNotEmpty; i++) {
        await harness.tick();
      }
      expect(await pendingReads(), isEmpty);
      expect(await savedReads(), hasLength(1));
    } finally {
      await harness.close();
    }
  });
  testWidgets('completed read remains recoverable when control close fails', (
    tester,
  ) async {
    final harness = await Harness.start(
      tester,
      realPending: true,
      failClose: true,
    );
    try {
      await harness.speak();
      await harness.waitFor('worker');
      harness.worker!.send('done');
      await harness.waitText('Read failed.');
      await harness.waitText('1 unsaved read on this device — manage');
      await harness.tap('Technical details');
      expect(find.textContaining('planted close failure'), findsOneWidget);
      expect(find.text('Buffer error'), findsNothing);
      final pending = await tester.runAsync(
        () => SavedReads(harness.root).completedPending(),
      );
      expect(pending, hasLength(1));
      await tester.pumpWidget(const SizedBox());
      final afterUnmount = await tester.runAsync(
        () => SavedReads(harness.root).completedPending(),
      );
      expect(afterUnmount, hasLength(1));
      expect(afterUnmount!.single.token, pending!.single.token);
    } finally {
      await harness.close();
    }
  });

  testWidgets('frame choice reaches the render worker with saved options', (
    tester,
  ) async {
    final harness = await Harness.start(tester, frameCapable: true);
    try {
      await tester.ensureVisible(find.byKey(const Key('advanced_controls')));
      await tester.tap(find.byKey(const Key('advanced_controls')));
      await tester.pumpAndSettle();
      final choice = find.byKey(const Key('frame_streaming'));
      await tester.ensureVisible(choice);
      expect(find.text('Start audio sooner'), findsOneWidget);
      expect(
        find.textContaining('Text following is unavailable'),
        findsOneWidget,
      );
      await tester.tap(choice);
      await tester.pump();
      await harness.speak();
      await harness.waitFor('worker');
      final request = harness.events.whereType<Map>().firstWhere(
        (e) => e['kind'] == 'render_request',
      );
      expect(request['cancellable'], isTrue);
      expect((request['render'] as Map)['render'], {
        'seed': 42,
        'stream_unit': 'frame',
      });
      expect((request['render'] as Map)['output'], {
        'stream': 'levelled',
        'stream_level_seconds': 2,
      });
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
    } finally {
      await harness.close();
    }
  });
  testWidgets('older schema accepts explicit return to default chunk mode', (
    tester,
  ) async {
    final harness = await Harness.start(
      tester,
      unsupportedSavedFrame: true,
      legacySchema: true,
    );
    try {
      await tester.ensureVisible(find.byKey(const Key('advanced_controls')));
      await tester.tap(find.byKey(const Key('advanced_controls')));
      await tester.pumpAndSettle();
      final choice = find.byKey(const Key('frame_streaming'));
      expect(tester.widget<SwitchListTile>(choice).value, isTrue);
      await tester.ensureVisible(choice);
      await tester.tap(choice);
      await tester.pump();
      await harness.speak();
      await harness.waitFor('worker');
      final request = harness.events.whereType<Map>().firstWhere(
        (e) => e['kind'] == 'render_request',
      );
      expect(
        (request['render'] as Map)['render'],
        isNot(contains('stream_unit')),
      );
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
    } finally {
      await harness.close();
    }
  });

  testWidgets('unsupported saved frame is visible and may be turned off', (
    tester,
  ) async {
    final harness = await Harness.start(tester, unsupportedSavedFrame: true);
    try {
      await tester.ensureVisible(find.byKey(const Key('advanced_controls')));
      await tester.tap(find.byKey(const Key('advanced_controls')));
      await tester.pumpAndSettle();
      expect(
        find.text('Earlier playback is unavailable for this model.'),
        findsOneWidget,
      );
      final choice = find.byKey(const Key('frame_streaming'));
      expect(tester.widget<SwitchListTile>(choice).value, isTrue);
      await harness.speak();
      expect(
        find.textContaining('Choose another mode to continue'),
        findsOneWidget,
      );
      await tester.ensureVisible(choice);
      await tester.tap(choice);
      await tester.pump();
      await harness.speak();
      await harness.waitFor('worker');
      final request = harness.events.whereType<Map>().firstWhere(
        (e) => e['kind'] == 'render_request',
      );
      expect((request['render'] as Map)['render']['stream_unit'], 'chunk');
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
    } finally {
      await harness.close();
    }
  });
  testWidgets('stop before first audio and start a second read', (
    tester,
  ) async {
    final harness = await Harness.start(tester);
    await harness.speak();
    await harness.waitFor('worker');
    await harness.tap('Stop');
    await harness.waitFor('stop');
    harness.worker!.send('stopped');
    await harness.waitText('Read stopped.');
    // The output queue is for the details, and a read that made no sound has
    // none to show.
    expect(find.text('Buffer stopped'), findsNothing);
    await harness.waitSpeakReady();
    expect(harness.events.where((e) => e == 'stop'), hasLength(1));
    await harness.speak();
    await harness.waitFor('worker', count: 2);
    harness.worker!.send('done');
    await harness.waitText('Ready to save');
    await harness.close();
  });

  group('the render queue (#1545)', () {
    List<Map> requests(Harness harness) => harness.events
        .whereType<Map>()
        .where((e) => e['kind'] == 'render_request')
        .toList();

    Future<void> until(Harness harness, bool Function() met, String why) async {
      for (var i = 0; i < 1500 && !met(); i++) {
        await harness.tick();
      }
      expect(met(), isTrue, reason: why);
    }

    Future<void> later(Harness harness, String text) async {
      final add = find.byKey(const Key('render_later'));
      await until(
        harness,
        () => add.evaluate().isNotEmpty,
        'the queue was not read',
      );
      await harness.tester.enterText(find.byKey(const Key('text')), text);
      await harness.tester.pump();
      await harness.tester.ensureVisible(add);
      await harness.tester.tap(add);
      await harness.tick();
    }

    testWidgets('gives way to a read, and saves each passage once', (
      tester,
    ) async {
      final harness = await Harness.start(
        tester,
        realPending: true,
        seedSalt: true,
      );
      try {
        await later(harness, 'the first passage');
        await later(harness, 'the second passage');
        await harness.waitText('2 passages to render');
        expect(harness.events, isNot(contains('worker')));
        await harness.tap('Start');
        await harness.waitFor('worker');
        expect(requests(harness).last['text'], 'the first passage');
        expect(requests(harness).last['silent'], isTrue);

        // The person's own read, with the page's text, comes first.
        await harness.waitSpeakReady();
        await harness.speak();
        await harness.waitFor('stop');
        harness.worker!.send('stopped');
        await harness.waitFor('worker', count: 2);
        expect(requests(harness).last['text'], 'the second passage');
        expect(requests(harness).last['silent'], isNot(isTrue));
        harness.worker!.send('done');

        await harness.waitFor('worker', count: 3);
        expect(requests(harness).last['text'], 'the first passage');
        // Meanwhile the finished read can be kept and the next text written.
        await harness.waitSpeakReady();
        expect(
          tester
              .widget<TextField>(find.byKey(const Key('text')))
              .enabled,
          isTrue,
        );
        await harness.tap('Save read');
        await harness.waitText('Read saved.');
        await tester.enterText(find.byKey(const Key('text')), 'being written');
        expect(
          tester
              .widget<IconButton>(
                find.widgetWithIcon(IconButton, Icons.settings),
              )
              .onPressed,
          isNull,
          reason: 'the model must not change under the queue',
        );
        // Undo still works after the next passage has begun.
        await harness.tap('Clear');
        await tester.pump(const Duration(seconds: 1));
        harness.worker!.send('done');
        await harness.waitFor('worker', count: 4);
        await tester.tap(find.text('Undo'));
        await tester.pump();
        expect(requests(harness).last['text'], 'the second passage');
        harness.worker!.send('done');
        await harness.waitText('2 passages are in Saved reads.');
        expect(find.byKey(const Key('render_queue')), findsNothing);

        final library = SavedReads(harness.root);
        final saved = await tester.runAsync(library.list);
        // Each passage once, and the read of their own, of the second text.
        expect(saved!.map((r) => r.text).toList()..sort(), [
          'the first passage',
          'the second passage',
          'the second passage',
        ]);
        expect(await tester.runAsync(library.completedPending), isEmpty);
        expect(
          tester
              .widget<TextField>(find.byKey(const Key('text')))
              .controller!
              .text,
          'being written',
        );
      } finally {
        await harness.close();
      }
    });

    testWidgets('a passage that fails waits while the queue goes on, and '
        'Start tries it again', (tester) async {
      final harness = await Harness.start(
        tester,
        realPending: true,
        seedSalt: true,
      );
      try {
        await later(harness, 'the first passage');
        await later(harness, 'the second passage');
        await harness.waitButton('Start');
        await harness.tap('Start');
        await harness.waitFor('worker');
        harness.worker!.send('unsupported');
        await harness.waitFor('worker', count: 2);
        expect(requests(harness).last['text'], 'the second passage');
        harness.worker!.send('done');
        await harness.waitButton('Start');
        expect(find.text('1 passage to render'), findsOneWidget);
        expect(find.text('1 could not be rendered.'), findsOneWidget);

        await harness.tap('1 passage to render');
        await tester.pump(const Duration(seconds: 1));
        final failed = find.descendant(
          of: find.byType(AlertDialog),
          matching: find.byType(ListTile),
        );
        expect(
          find.descendant(
            of: failed,
            matching: find.text('the first passage'),
          ),
          findsOneWidget,
        );
        final why = tester.widget<ListTile>(failed).subtitle as Text?;
        expect(why?.data, isNotEmpty);
        await harness.tap('Close');
        await tester.pump(const Duration(seconds: 1));

        await harness.tap('Start');
        await harness.waitFor('worker', count: 3);
        expect(requests(harness).last['text'], 'the first passage');
        harness.worker!.send('done');
        await until(
          harness,
          () => find.byKey(const Key('render_queue')).evaluate().isEmpty,
          'the queue is not empty',
        );
        final saved = await tester.runAsync(SavedReads(harness.root).list);
        expect(saved!.map((r) => r.text).toList()..sort(), [
          'the first passage',
          'the second passage',
        ]);
      } finally {
        await harness.close();
      }
    });

    testWidgets('Stop keeps the passage in hand', (tester) async {
      final harness = await Harness.start(
        tester,
        realPending: true,
        seedSalt: true,
      );
      try {
        await later(harness, 'a passage');
        await harness.waitButton('Start');
        await harness.tap('Start');
        await harness.waitFor('worker');
        await harness.waitSpeakReady();
        final stop = find.descendant(
          of: find.byKey(const Key('render_queue')),
          matching: find.text('Stop'),
        );
        await tester.ensureVisible(stop);
        await tester.tap(stop);
        await harness.waitFor('stop');
        harness.worker!.send('stopped');
        await harness.waitButton('Start');
        expect(find.text('1 passage to render'), findsOneWidget);
        final library = SavedReads(harness.root);
        expect(await tester.runAsync(library.list), isEmpty);
        expect(await tester.runAsync(library.completedPending), isEmpty);
        await harness.tap('1 passage to render');
        await tester.pump(const Duration(seconds: 1));
        await tester.tap(find.byTooltip('Remove from the queue'));
        await harness.tick();
        await harness.tap('Close');
        await until(
          harness,
          () => find.byKey(const Key('render_queue')).evaluate().isEmpty,
          'the queue is not empty',
        );
      } finally {
        await harness.close();
      }
    });
  });

  testWidgets('a live read is paused, resumed and stopped outside the app', (
    tester,
  ) async {
    const channel = MethodChannel('ggtts/read_playback');
    final said = <String>[];
    final messenger = tester.binding.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(channel, (call) async {
      final phase = (call.arguments as Map?)?['phase'];
      said.add(phase == null ? call.method : '${call.method} $phase');
      return null;
    });
    addTearDown(() => messenger.setMockMethodCallHandler(channel, null));
    Future<void> press(String method) => messenger.handlePlatformMessage(
      channel.name,
      channel.codec.encodeMethodCall(MethodCall(method)),
      (_) {},
    );
    final harness = await Harness.start(
      tester,
      playbackNotice: ReadPlaybackNotice(enabled: true),
    );
    try {
      await harness.speak();
      await harness.waitFor('worker');
      expect(said, ['start preparing']);
      await press('pause');
      await harness.tick();
      expect(
        harness.events,
        isNot(contains('pause')),
        reason: 'nothing sounds yet',
      );
      harness.worker!.send('audio');
      await harness.waitButton('Pause');
      expect(said.last, 'phase playing');
      await press('pause');
      await harness.waitFor('pause');
      await harness.waitText('Resume');
      expect(said.last, 'phase paused');
      await press('play');
      await harness.waitButton('Pause');
      expect(said.last, 'phase playing');
      await press('stop');
      await harness.waitFor('stop');
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
      await harness.waitSpeakReady();
      expect(said.last, 'stop');
      expect(said.where((s) => s == 'stop'), hasLength(1));

      // A Stop before there is a read to stop is kept: nothing is made.
      said.clear();
      await harness.speak();
      expect(said, ['start preparing']);
      await press('stop');
      await harness.waitText('Read stopped.');
      await harness.waitSpeakReady();
      expect(said, ['start preparing', 'stop']);
      expect(harness.events.where((e) => e == 'worker'), hasLength(1));

      // Render makes no sound, so it has no playback notice.
      said.clear();
      await harness.tap('Render');
      await harness.waitFor('worker', count: 2);
      harness.worker!.send('done');
      await harness.waitSpeakReady();
      expect(said, isEmpty);
    } finally {
      await harness.close();
    }
  });

  testWidgets('pause then stop while rendering is stalled', (tester) async {
    final harness = await Harness.start(tester);
    await harness.speak();
    await harness.waitFor('worker');
    harness.worker!.send('audio');
    await harness.waitButton('Pause');
    await harness.tap('Pause');
    await harness.waitFor('pause');
    await harness.waitText('Resume');
    await harness.tap('Stop');
    await harness.waitFor('stop');
    harness.worker!.send('stopped');
    await harness.waitText('Read stopped.');
    await harness.waitFor('close');
    await harness.waitSpeakReady();
    expect(
      harness.events.indexOf('pause'),
      lessThan(harness.events.indexOf('stop')),
    );
    await harness.close();
  });

  testWidgets('terminal done closes control before delayed close reply', (
    tester,
  ) async {
    final harness = await Harness.start(tester, holdClose: true);
    await harness.speak();
    await harness.waitFor('worker');
    harness.worker!.send('done');
    await harness.waitFor('close');
    await harness.waitText('Finishing read...');
    expect(find.text('Ready to save'), findsNothing);
    expect(find.text('Stop'), findsNothing);
    harness.control!.send({'releaseClose': true});
    await harness.waitText('Ready to save');
    expect(harness.events.where((e) => e == 'stop'), isEmpty);
    await harness.waitButton('Discard read');
    await harness.tap('Discard read');
    await harness.waitText('Read discarded.');
    await harness.waitSpeakReady();
    await harness.speak();
    await harness.waitFor('worker', count: 2);
    harness.worker!.send('stopped');
    await harness.waitFor('close', count: 2);
    harness.control!.send({'releaseClose': true});
    await harness.close();
  });

  testWidgets('legacy or unsupported engine hides stop and can render', (
    tester,
  ) async {
    final harness = await Harness.start(tester, cancellable: false);
    await harness.speak();
    await harness.waitFor('worker');
    expect(find.text('Stop'), findsNothing);
    expect(find.text('Stop unavailable'), findsOneWidget);
    expect(
      find.byTooltip('Stop is unavailable for this engine.'),
      findsOneWidget,
    );
    harness.worker!.send('done');
    await harness.waitFor('close');
    await harness.waitButton('Discard read');
    expect(find.text('Ready to save'), findsOneWidget);
    await harness.close();
  });

  testWidgets('unsupported cancellable backend is shown and releases control', (
    tester,
  ) async {
    final harness = await Harness.start(tester);
    await harness.speak();
    await harness.waitFor('worker');
    harness.worker!.send('unsupported');
    await harness.waitFor('close');
    await harness.waitText('Read failed.');
    await harness.tap('Technical details');
    expect(find.textContaining('cancellation unsupported'), findsOneWidget);
    await harness.close();
  });
  for (final scenario in ['finished', 'next read', 'stopped']) {
    for (final reply in [null, 'late pause error']) {
      testWidgets(
        'late pause ${reply == null ? 'success' : 'error'} is ignored after $scenario',
        (tester) async {
          final harness = await Harness.start(tester, holdPause: true);
          await harness.speak();
          await harness.waitFor('worker');
          harness.worker!.send('audio');
          await harness.waitButton('Pause');
          await harness.tap('Pause');
          await harness.waitFor('pauseReply');
          final lateReply = harness.pauseReply!;
          if (scenario == 'stopped') {
            await harness.tap('Stop');
            harness.worker!.send('stopped');
            await harness.waitText('Read stopped.');
          } else {
            harness.worker!.send('done');
            await harness.waitText('Ready to save');
            if (scenario == 'next read') {
              await harness.waitButton('Discard read');
              await harness.tap('Discard read');
              await harness.waitText('Read discarded.');
              await harness.waitSpeakReady();
              await harness.speak();
              await harness.waitFor('worker', count: 2);
              harness.worker!.send('audio');
              await harness.waitButton('Pause');
            }
          }
          lateReply.send(reply);
          await harness.tick();
          expect(find.textContaining('late pause error'), findsNothing);
          if (scenario == 'finished') {
            expect(find.text('Ready to save'), findsOneWidget);
          } else if (scenario == 'stopped') {
            expect(find.text('Read stopped.'), findsOneWidget);
          } else {
            expect(find.text('Reading...'), findsOneWidget);
            expect(find.text('Pause'), findsOneWidget);
            harness.worker!.send('stopped');
            await harness.waitText('Read stopped.');
          }
          await harness.close();
        },
      );
    }
  }
  for (final nextRead in [false, true]) {
    testWidgets(
      'late Stop error is ignored after ${nextRead ? 'next read' : 'terminal'}',
      (tester) async {
        final harness = await Harness.start(tester, holdStop: true);
        await harness.speak();
        await harness.waitFor('worker');
        await harness.tap('Stop');
        await harness.waitFor('stopReply');
        final lateReply = harness.stopReply!;
        harness.worker!.send('stopped');
        await harness.waitText('Read stopped.');
        if (nextRead) {
          await harness.waitSpeakReady();
          await harness.speak();
          await harness.waitFor('worker', count: 2);
          harness.worker!.send('audio');
          await harness.waitButton('Pause');
        }
        lateReply.send('late stop error');
        await harness.tick();
        expect(find.textContaining('late stop error'), findsNothing);
        if (nextRead) {
          expect(find.text('Reading...'), findsOneWidget);
          harness.worker!.send('stopped');
          await harness.waitText('Read stopped.');
        } else {
          expect(find.text('Read stopped.'), findsOneWidget);
        }
        await harness.close();
      },
    );
  }

  // Last in the file: it loads Roboto, which stays loaded for any test after.
  group('compact player (#1388)', () {
    // Real text metrics, as on a phone: the shape of the row depends on them.
    setUpAll(loadRoboto);

    Finder inPlayer(Finder f) => find.descendant(
      of: find.byKey(const Key('completed_player')),
      matching: f,
    );
    final collapsed = find.byKey(const Key('collapsed_play_area'));
    Finder inRow(Finder f) => find.descendant(of: collapsed, matching: f);

    Future<void> waitFound(Harness harness, Finder finder) async {
      for (var i = 0; i < 300 && finder.evaluate().isEmpty; i++) {
        await harness.tick();
      }
      expect(finder, findsOneWidget);
    }

    Future<void> waitUntil(
      Harness harness,
      bool Function() ready, [
      Object? Function()? why,
    ]) async {
      for (var i = 0; i < 300 && !ready(); i++) {
        await harness.tick();
      }
      expect(ready(), isTrue, reason: '${why?.call()}');
    }

    Future<void> finishRead(Harness harness, {int count = 1}) async {
      await harness.waitFor('worker', count: count);
      harness.worker!.send('done');
      await waitFound(harness, find.byKey(const Key('completed_player')));
      await waitUntil(
        harness,
        () =>
            harness.tester
                .widget<IconButton>(
                  inPlayer(find.byKey(const Key('player_play'))),
                )
                .onPressed !=
            null,
      );
    }

    Future<void> tapKey(Harness harness, String key) async {
      if (key == 'player_collapse') return foldControls(harness.tester);
      final finder = find.byKey(Key(key));
      await harness.tester.ensureVisible(finder);
      await harness.tester.tap(finder);
      await harness.tester.pump();
    }

    IconButton rowButton(WidgetTester tester, String key) =>
        tester.widget<IconButton>(inRow(find.byKey(Key(key))));

    /// The stored preferences, once every write the page asked for is done.
    /// The writes run in the test's zone, so the wait pumps until they settle.
    Future<Map<String, Object?>> savedUi(
      Harness harness, [
      SettingsStore? store,
    ]) async {
      final page = harness.tester.state(find.byType(ReadPage)) as dynamic;
      var settled = false;
      (page.readerUiSettled as Future<void>).whenComplete(() => settled = true);
      for (var i = 0; i < 300 && !settled; i++) {
        await harness.tick();
      }
      expect(settled, isTrue, reason: 'the preference writes settled');
      return (await harness.tester.runAsync(() async {
        if (store != null) return store.load();
        final file = harness.readerUiFile;
        return file.existsSync()
            ? (jsonDecode(file.readAsStringSync()) as Map)
                  .cast<String, Object?>()
            : <String, Object?>{};
      }))!;
    }

    /// The live row's count, bar and label show that no read is being made.
    void expectNoReadCount(WidgetTester tester) {
      final slider = tester.widget<Slider>(
        inRow(find.byKey(const Key('player_position'))),
      );
      // The bar is empty (a zero max reaches the slider as 1).
      expect(slider.value, 0);
      expect(
        tester.widget<Text>(inRow(find.byKey(const Key('player_time')))).data,
        '',
      );
      expect(
        tester
            .getSemantics(inRow(find.byKey(const Key('player_position'))))
            .label,
        contains(
          lookupAppLocalizations(
            Localizations.maybeLocaleOf(tester.element(collapsed)) ??
                const Locale('en'),
          ).playerNothingPlaying,
        ),
      );
    }

    testWidgets(
      'AC1/AC5: the play area collapses to one row and expands again; the '
      'choice is kept, and the unsaved read is saved or discarded from the row',
      (tester) async {
        final audio = _PlayerAudio();
        final harness = await Harness.start(
          tester,
          realPending: true,
          completedAudio: () => audio,
        );
        try {
          await harness.speak();
          await finishRead(harness);
          await harness.waitSpeakReady();
          expect(collapsed, findsNothing);

          await tapKey(harness, 'player_collapse');
          expect(collapsed, findsOneWidget);
          expect(find.byKey(const Key('activity_controls')), findsNothing);
          expect(
            inRow(find.byKey(const Key('completed_player'))),
            findsOneWidget,
          );
          // The unsaved read is visible: Save read, badged as not saved, and
          // Discard read are in the row.
          expect(
            inRow(find.byKey(const Key('collapsed_unsaved'))),
            findsOneWidget,
          );
          expect(inRow(find.bySemanticsLabel('Not saved')), findsOneWidget);
          expect(inRow(find.byTooltip('Save read')), findsOneWidget);
          expect(inRow(find.byTooltip('Discard read')), findsOneWidget);
          expect((await savedUi(harness))['player_collapsed'], true);

          await tapKey(harness, 'collapsed_save');
          final library = SavedReads(harness.root);
          for (var i = 0; i < 300; i++) {
            if ((await tester.runAsync(library.list))!.isNotEmpty) break;
            await harness.tick();
          }
          expect((await tester.runAsync(library.list))!, hasLength(1));
          await waitUntil(
            harness,
            () => find.byKey(const Key('collapsed_unsaved')).evaluate().isEmpty,
          );

          // A new read keeps the one-row play area. With the saved read's
          // player in the row, Speak is in focus mode or behind expand.
          await tester.enterText(
            find.byKey(const Key('text')),
            'Another line.',
          );
          await tester.pump();
          await tapKey(harness, 'enter_focus');
          final focusSpeak = find.byKey(const Key('focus_speak'));
          await waitUntil(
            harness,
            () => tester.widget<FilledButton>(focusSpeak).onPressed != null,
          );
          await tester.tap(focusSpeak);
          await tester.pump();
          await finishRead(harness, count: 2);
          await tapKey(harness, 'leave_focus');
          expect(collapsed, findsOneWidget);

          // Discard on the row drops the new unsaved read and keeps the saved.
          await waitFound(
            harness,
            inRow(find.byKey(const Key('collapsed_unsaved'))),
          );
          await waitUntil(
            harness,
            () => rowButton(tester, 'collapsed_discard').onPressed != null,
          );
          await tapKey(harness, 'collapsed_discard');
          await waitUntil(
            harness,
            () => find.byKey(const Key('collapsed_unsaved')).evaluate().isEmpty,
          );
          expect((await tester.runAsync(library.list))!, hasLength(1));
          expect((await tester.runAsync(library.completedPending))!, isEmpty);

          await tapKey(harness, 'player_expand');
          expect(collapsed, findsNothing);
          expect(find.byKey(const Key('activity_controls')), findsOneWidget);
          await harness.waitSpeakReady();
          expect((await savedUi(harness))['player_collapsed'], false);
        } finally {
          await harness.close();
        }
      },
    );

    testWidgets('AC1: the reader starts collapsed when that was the choice', (
      tester,
    ) async {
      final dir = Directory.systemTemp.createTempSync('ggtts-ui-');
      addTearDown(() => dir.deleteSync(recursive: true));
      final store = SettingsStore(File('${dir.path}/reader-ui.json'));
      await tester.runAsync(
        () => store.save({'display_language': 'en', 'player_collapsed': true}),
      );
      final harness = await Harness.start(tester, readerUi: () async => store);
      try {
        await waitFound(harness, collapsed);
        // Idle and collapsed, the row's play button speaks, and the position
        // says nothing is playing.
        expect(inRow(find.byTooltip('Speak')), findsOneWidget);
        expect(
          tester
              .getSemantics(inRow(find.byKey(const Key('player_position'))))
              .label,
          contains('No read is playing'),
        );
        await tapKey(harness, 'player_expand');
        // The display language is kept beside the choice.
        expect(await savedUi(harness, store), {
          'display_language': 'en',
          'player_collapsed': false,
          'model_loaded': true,
        });
      } finally {
        await harness.close();
      }
    });

    testWidgets(
      'AC2/AC4: the same player, with skips and a position, in the collapsed '
      'row and in focus mode; moving between them never stops or moves '
      'playback',
      (tester) async {
        final audio = _PlayerAudio();
        final harness = await Harness.start(
          tester,
          realPending: true,
          completedAudio: () => audio,
        );
        try {
          await harness.speak();
          await finishRead(harness);
          await harness.waitSpeakReady();
          await tester.ensureVisible(
            inPlayer(find.byTooltip('Play completed read')),
          );
          await tester.tap(inPlayer(find.byTooltip('Play completed read')));
          await waitUntil(harness, () => audio.calls.contains('resume'));
          audio.positionEvents.add(const Duration(seconds: 2));
          await tester.pump();

          var expected = const Duration(seconds: 2);
          Future<void> checkPlace(String place) async {
            expect(
              inPlayer(find.byTooltip('Pause completed read')),
              findsOneWidget,
              reason: '$place: still playing',
            );
            expect(
              inPlayer(
                find.text(
                  '0:${expected.inSeconds.toString().padLeft(2, '0')} / 1:00',
                ),
              ),
              findsOneWidget,
              reason: '$place: same position',
            );
            for (final key in [
              'player_back',
              'player_play',
              'player_forward',
              'player_position',
              'player_time',
            ]) {
              expect(
                inPlayer(find.byKey(Key(key))),
                findsOneWidget,
                reason: place,
              );
            }
            expect(audio.calls.where((c) => c == 'pause'), isEmpty);
            expect(audio.calls.where((c) => c == 'dispose'), isEmpty);
            expect(
              audio.calls.whereType<String>().where(
                (c) => !const {'resume', 'pause', 'dispose'}.contains(c),
              ),
              hasLength(1),
              reason: '$place: opened once',
            );
            // Forward 10 s works here, and playback goes on.
            await tester.tap(inPlayer(find.byKey(const Key('player_forward'))));
            expected += const Duration(seconds: 10);
            await waitUntil(
              harness,
              () => audio.calls.last == expected,
              () => '$place: ${audio.calls}',
            );
            await waitUntil(
              harness,
              () =>
                  tester
                      .widget<IconButton>(
                        inPlayer(find.byKey(const Key('player_play'))),
                      )
                      .onPressed !=
                  null,
            );
          }

          await tapKey(harness, 'player_collapse');
          await checkPlace('collapsed');
          await tapKey(harness, 'player_expand');
          await checkPlace('expanded');
          await tapKey(harness, 'enter_focus');
          expect(find.byKey(const Key('focus_mode')), findsOneWidget);
          await checkPlace('focus mode');
          await tapKey(harness, 'leave_focus');
          expect(find.byKey(const Key('focus_mode')), findsNothing);
          await tapKey(harness, 'player_collapse');
          expect(
            inPlayer(find.byTooltip('Pause completed read')),
            findsOneWidget,
          );
          expect(audio.calls.where((c) => c == 'pause'), isEmpty);
          await tapKey(harness, 'player_expand');
        } finally {
          await harness.close();
        }
      },
    );

    testWidgets('AC5: an error stays visible under the collapsed row', (
      tester,
    ) async {
      final harness = await Harness.start(tester);
      try {
        await harness.waitSpeakReady();
        await tapKey(harness, 'player_collapse');
        await tester.tap(inRow(find.byTooltip('Speak')));
        await tester.pump();
        await harness.waitFor('worker');
        harness.worker!.send('unsupported');
        await waitFound(
          harness,
          inRow(find.byKey(const Key('collapsed_error'))),
        );
        expect(
          tester
              .widget<Text>(inRow(find.byKey(const Key('collapsed_error'))))
              .data,
          isNotEmpty,
        );
        await tapKey(harness, 'player_expand');
      } finally {
        await harness.close();
      }
    });

    for (final width in [800.0, 317.0]) {
      testWidgets(
        'AC5: at $width dp an export after an unsaved read shows its progress '
        'and Stop on the collapsed row, and no read count',
        (tester) async {
          final temp = Directory.systemTemp.createTempSync(
            'ggtts-export-1388-',
          );
          final finished = Completer<void>();
          var started = false;
          final job = OfflineBookExport.forTesting(
            () => 7,
            (token) => finished.completeError(GgttsException(-5, 'stopped')),
            (_) {},
            (_, render, input, work, output, token) {
              started = true;
              return finished.future;
            },
          );
          final audio = _PlayerAudio();
          final harness = await Harness.start(
            tester,
            seedSalt: true,
            realPending: true,
            completedAudio: () => audio,
            viewSize: Size(width, 700),
            offlineExportEnabled: true,
            offlineBookPicker: () async =>
                '${temp.path}${Platform.pathSeparator}book.epub',
            offlineSavePicker: () async =>
                '${temp.path}${Platform.pathSeparator}book.flac',
            offlineExportFactory: () => job,
          );
          try {
            await harness.speak();
            await finishRead(harness);
            await harness.waitSpeakReady();
            await tapKey(harness, 'player_collapse');
            await tapExport(tester);
            await waitUntil(harness, () => started);
            await waitFound(
              harness,
              inRow(find.byKey(const Key('collapsed_status'))),
            );
            await waitUntil(
              harness,
              () => rowButton(tester, 'player_stop').onPressed != null,
            );
            expect(tester.takeException(), isNull);
            expectNoReadCount(tester);
            // Save, Discard, Stop and expand all show, each whole on screen;
            // too narrow for one line, Save and Discard take their own.
            for (final key in [
              'collapsed_save',
              'collapsed_discard',
              'player_stop',
              'player_expand',
            ]) {
              final rect = tester.getRect(inRow(find.byKey(Key(key))));
              expect(rect.left, greaterThanOrEqualTo(0), reason: key);
              expect(rect.right, lessThanOrEqualTo(width), reason: key);
            }
            expect(
              inRow(find.byKey(const Key('collapsed_unsaved_line'))),
              width < 344 ? findsOneWidget : findsNothing,
            );
            expect(rowButton(tester, 'player_stop').tooltip, 'Stop export');
            await tapKey(harness, 'player_stop');
            await waitFound(
              harness,
              inRow(
                find.textContaining(
                  'Export stopped. Progress is kept for resuming.',
                ),
              ),
            );
            await tapKey(harness, 'player_expand');
          } finally {
            await harness.close();
            temp.deleteSync(recursive: true);
          }
        },
      );
    }

    testWidgets(
      'AC5: a model download shows its progress and Stop on the collapsed row',
      (tester) async {
        final dir = Directory.systemTemp.createTempSync('ggtts-ui-');
        addTearDown(() => dir.deleteSync(recursive: true));
        final store = SettingsStore(File('${dir.path}/reader-ui.json'));
        await tester.runAsync(() => store.save({'player_collapsed': true}));
        var seen = false;
        final harness = await Harness.start(
          tester,
          readerUi: () async => store,
          downloadFirst: true,
          whilePreparing: (harness) async {
            await waitFound(
              harness,
              inRow(find.byKey(const Key('collapsed_status'))),
            );
            final stop = rowButton(tester, 'player_stop');
            expect(stop.tooltip, 'Stop preparation');
            expect(stop.onPressed, isNotNull);
            expectNoReadCount(tester);
            seen = true;
            return true;
          },
        );
        try {
          expect(seen, isTrue);
          await waitUntil(
            harness,
            () =>
                inRow(find.byKey(const Key('collapsed_status')))
                    .evaluate()
                    .isEmpty,
          );
          await tapKey(harness, 'player_expand');
        } finally {
          await harness.close();
        }
      },
    );

    testWidgets(
      'AC5: Stop on the collapsed row stops a model download, which shows its '
      'percent until then',
      (tester) async {
        final dir = Directory.systemTemp.createTempSync('ggtts-ui-');
        addTearDown(() => dir.deleteSync(recursive: true));
        final store = SettingsStore(File('${dir.path}/reader-ui.json'));
        await tester.runAsync(() => store.save({'player_collapsed': true}));
        final harness = await Harness.start(
          tester,
          readerUi: () async => store,
          downloadFirst: true,
          whilePreparing: (harness) async {
            final status = inRow(find.byKey(const Key('collapsed_status')));
            await waitFound(harness, inRow(find.textContaining('50%')));
            expect(status, findsOneWidget);
            await waitUntil(
              harness,
              () => rowButton(tester, 'player_stop').onPressed != null,
            );
            await tapKey(harness, 'player_stop');
            return false;
          },
        );
        try {
          await waitFound(
            harness,
            inRow(find.textContaining('Model preparation stopped.')),
          );
          expectNoReadCount(tester);
          await tapKey(harness, 'player_expand');
        } finally {
          await harness.close();
        }
      },
    );

    testWidgets(
      'AC1: inside ReadApp the collapse is kept in the app\'s preferences',
      (tester) async {
        final harness = await Harness.start(tester, throughReadApp: true);
        try {
          await tapKey(harness, 'player_collapse');
          expect(collapsed, findsOneWidget);
          expect((await savedUi(harness))['player_collapsed'], true);
          await tapKey(harness, 'player_expand');
          expect((await savedUi(harness))['player_collapsed'], false);
        } finally {
          await harness.close();
        }
      },
    );

    testWidgets(
      'AC6: a saved read replaying in the collapsed row shows Pause, labelled '
      'Pause, no read count, and Stop',
      (tester) async {
        final harness = await Harness.start(
          tester,
          realPending: true,
          replayTesting: true,
          replayPlay: (path) async {},
        );
        try {
          await harness.speak();
          await harness.waitFor('worker');
          harness.worker!.send('done');
          await harness.waitSpeakReady();
          await harness.tap('Save read');
          await harness.waitText('Read saved.');
          await harness.waitSpeakReady();
          await tapKey(harness, 'player_collapse');
          // The saved read's player fills the row; Speak is behind expand.
          await tapKey(harness, 'player_expand');
          await harness.speak();
          await harness.waitText('Playing the saved read…');
          await tapKey(harness, 'player_collapse');
          await waitFound(harness, inRow(find.byKey(const Key('player_stop'))));
          final play = rowButton(tester, 'player_play');
          expect(play.tooltip, 'Pause');
          expect((play.icon as Icon).icon, Icons.pause);
          expectNoReadCount(tester);
          expect(rowButton(tester, 'player_stop').onPressed, isNotNull);
          await tapKey(harness, 'player_stop');
          // Stopped, the saved read's player is back in the row.
          await waitUntil(
            harness,
            () =>
                inRow(find.byKey(const Key('player_stop'))).evaluate().isEmpty,
          );
          await tapKey(harness, 'player_expand');
          await harness.waitText('Replay stopped.');
        } finally {
          await harness.close();
        }
      },
    );

    testWidgets('AC7: with the keyboard up the text block fits above it', (
      tester,
    ) async {
      tester.view.padding = const FakeViewPadding(top: 24);
      tester.view.viewPadding = const FakeViewPadding(top: 24);
      final harness = await Harness.start(
        tester,
        viewSize: const Size(360, 780),
      );
      try {
        await tapKey(harness, 'player_collapse');
        tester.view.viewInsets = const FakeViewPadding(bottom: 300);
        addTearDown(tester.view.resetViewInsets);
        await tester.pump();
        await tester.pump();
        expect(tester.takeException(), isNull);
        final text = tester.getSize(find.byKey(const Key('text_block'))).height;
        final appBar = tester.getRect(find.byType(AppBar)).bottom;
        // The page between the app bar and the keyboard holds the text block
        // and 48 dp more.
        expect(text + 48, lessThanOrEqualTo(780 - 300 - appBar));
        tester.view.resetViewInsets();
        await tester.pump();
        await tapKey(harness, 'player_expand');
      } finally {
        await harness.close();
      }
    });

    testWidgets('AC7: a window 220 dp high keeps a usable text block', (
      tester,
    ) async {
      final harness = await Harness.start(
        tester,
        viewSize: const Size(700, 220),
      );
      try {
        await tapKey(harness, 'player_collapse');
        await tester.pump();
        expect(tester.takeException(), isNull);
        expect(
          tester.getSize(find.byKey(const Key('text_block'))).height,
          inInclusiveRange(96, 160),
        );
        await tapKey(harness, 'player_expand');
      } finally {
        await harness.close();
      }
    });

    for (final locale in [null, DisplayLanguage.hongKong.locale]) {
      for (final (name, size) in [
        ('a narrow phone', const Size(360, 780)),
        ('an unfolded screen', const Size(674, 841)),
      ]) {
        for (final scale in [1.0, 1.3]) {
          final language = locale == null ? 'English' : 'Hong Kong Chinese';
          testWidgets(
            'AC6/AC7: a read being made in the collapsed row on $name at text '
            'scale $scale in $language: Stop is always there, the row keeps '
            'its shape, and progress counts past 128 pieces',
            (tester) async {
              final harness = await Harness.start(
                tester,
                viewSize: size,
                textScale: scale,
                locale: locale,
              );
              try {
                await tapKey(harness, 'player_collapse');
                await waitUntil(
                  harness,
                  () => rowButton(tester, 'player_play').onPressed != null,
                );
                final height = tester.getSize(collapsed).height;
                await tester.tap(inRow(find.byKey(const Key('player_play'))));
                await tester.pump();
                // Before the worker is up, Stop is in place (if disabled).
                expect(inRow(find.byKey(const Key('player_stop'))), findsOne);
                expect(tester.getSize(collapsed).height, height);
                await harness.waitFor('worker');
                harness.worker!.send('audio');
                harness.worker!.send({'readPlan': 340});
                await waitUntil(
                  harness,
                  () => rowButton(tester, 'player_play').onPressed != null,
                );
                expect(rowButton(tester, 'player_back').onPressed, isNull);
                expect(rowButton(tester, 'player_forward').onPressed, isNull);
                expect(rowButton(tester, 'player_stop').onPressed, isNotNull);
                expect(
                  tester
                      .widget<Slider>(
                        inRow(find.byKey(const Key('player_position'))),
                      )
                      .onChanged,
                  isNull,
                );
                final progress = locale == null ? ' of ' : ' / ';
                var delivered = 0;
                Future<void> deliver(int upTo) async {
                  for (; delivered < upTo; delivered++) {
                    harness.worker!.send({
                      'pieceMetrics': [100, 1000],
                    });
                  }
                  await waitFound(
                    harness,
                    inRow(find.text('$upTo${progress}340')),
                  );
                }

                await deliver(9);
                final atNine = tester.getSize(collapsed).height;
                expect(atNine, height);
                await deliver(10);
                expect(tester.getSize(collapsed).height, atNine);
                await deliver(130);
                expect(
                  tester
                      .widget<Slider>(
                        inRow(find.byKey(const Key('player_position'))),
                      )
                      .value,
                  closeTo(130, .5),
                );
                expect(tester.takeException(), isNull);
                for (final button in inRow(
                  find.byType(IconButton),
                ).evaluate()) {
                  final box = button.renderObject! as RenderBox;
                  expect(box.size.width, greaterThanOrEqualTo(48));
                  expect(box.size.height, greaterThanOrEqualTo(48));
                  expect((button.widget as IconButton).tooltip, isNotEmpty);
                }
                await tapKey(harness, 'player_stop');
                await harness.waitFor('stop');
                harness.worker!.send('stopped');
                await harness.waitFor('close');
                // Idle again: no count, and "Read stopped." takes the place of
                // the position, so that it does not move the row.
                await waitUntil(
                  harness,
                  () => rowButton(tester, 'player_play').onPressed != null,
                );
                expectNoReadCount(tester);
                expect(
                  inRow(find.byKey(const Key('player_message'))),
                  findsOneWidget,
                );
                expect(
                  inRow(find.byKey(const Key('collapsed_status'))),
                  findsNothing,
                );
                expect(tester.getSize(collapsed).height, height);
                await tapKey(harness, 'player_expand');
              } finally {
                await harness.close();
              }
            },
          );
        }
      }
    }

    for (final locale in [null, DisplayLanguage.hongKong.locale]) {
      final language = locale == null ? 'English' : 'Hong Kong Chinese';
      final english = locale == null;
      testWidgets('#1397: in $language, the page shows a live read kept with '
          'a notice, and a live playback failure, in their own words', (
        tester,
      ) async {
        final harness = await Harness.start(
          tester,
          locale: locale,
          realPending: true,
        );
        // The status line is on the full reader, under its Speak button.
        final speak = find.widgetWithText(
          FilledButton,
          english ? 'Speak' : '朗讀',
        );
        Future<void> read(int count) async {
          await waitUntil(
            harness,
            () =>
                speak.evaluate().isNotEmpty &&
                tester.widget<FilledButton>(speak).onPressed != null,
          );
          await tester.ensureVisible(speak);
          await tester.tap(speak);
          await tester.pump();
          await harness.waitFor('worker', count: count);
        }

        try {
          await read(1);
          harness.worker!.send('kept-notice');
          await harness.waitText(
            english
                ? 'Playback stopped before the end. The read is ready to save.'
                : '播放在朗讀完結前停止。朗讀已可儲存。',
          );
          await read(2);
          harness.worker!.send('live-failed');
          await harness.waitText(
            english
                ? 'Playback stopped working, so the read ended. Start it again.'
                : '播放出現問題，朗讀已結束。請重新開始朗讀。',
          );
          // The read's cleanup finishes before the page closes.
          await waitUntil(
            harness,
            () => tester.widget<FilledButton>(speak).onPressed != null,
          );
        } finally {
          await harness.close();
        }
      });

      testWidgets('#1397 AC1, AC2, AC4: during a live read in $language, back, '
          'forward and dragging move within the part made, and the slider '
          'shows and names the ready range', (tester) async {
        const rate = 24000;
        int at(num s) => (s * rate).round();
        final feeder = _FakeLiveFeeder(rate);
        final harness = await Harness.start(tester, locale: locale);
        try {
          await tapKey(harness, 'player_collapse');
          await waitUntil(
            harness,
            () => rowButton(tester, 'player_play').onPressed != null,
          );
          await tester.tap(inRow(find.byKey(const Key('player_play'))));
          await tester.pump();
          await harness.waitFor('worker');
          harness.worker!.send('audio');
          // First audio handed over, as a real read does: the page's read
          // ticker stops here, and the controls must not stop with it.
          harness.worker!.send({'audioHandedOff': true, 'rate': rate});
          harness.worker!.send({'readPlan': 10});
          for (var i = 0; i < 4; i++) {
            harness.worker!.send({
              'pieceMetrics': [100, 1000],
            });
          }
          // Before the feeder is up the controls stay off, as before #1397.
          await waitUntil(
            harness,
            () => rowButton(tester, 'player_play').onPressed != null,
          );
          expect(rowButton(tester, 'player_forward').onPressed, isNull);
          feeder
            ..sample = at(1)
            ..limit = at(15);
          harness.worker!.send({'liveFeeder': feeder.port.sendPort});
          Slider slider() => tester.widget<Slider>(
            inRow(find.byKey(const Key('player_position'))),
          );
          Future<void> poll() async {
            await tester.pump(const Duration(milliseconds: 300));
            await harness.tick();
            await harness.tick();
          }

          Future<void> until(bool Function() ready) async {
            for (var i = 0; i < 60 && !ready(); i++) {
              await poll();
            }
            expect(ready(), isTrue);
          }

          await until(
            () => rowButton(tester, 'player_forward').onPressed != null,
          );
          // AC2: the ready part is the secondary track; the rest of the
          // planned length (4 of 10 pieces made) is not ready.
          expect(slider().secondaryTrackValue, at(15));
          expect(slider().max, closeTo(at(15) * 10 / 4, 1));
          expect(slider().value, at(1));
          // AC4: the label names the control and the value the ready range.
          final strings = await AppLocalizations.delegate.load(
            locale ?? const Locale('en'),
          );
          final semanticsHandle = tester.ensureSemantics();
          await tester.pump();
          final said = <String>[];
          void visit(SemanticsNode node) {
            final data = node.getSemanticsData();
            said.add('${data.label} ${data.value}');
            node.visitChildren((child) {
              visit(child);
              return true;
            });
          }

          visit(
            tester.getSemantics(
              inRow(find.byKey(const Key('player_position'))),
            ),
          );
          // The time says where playback is in the ready part, spoken too.
          expect(
            find.bySemanticsLabel(
              strings.playerLiveTimeSemantics('0:01', '0:15'),
            ),
            findsOneWidget,
          );
          semanticsHandle.dispose();
          expect(
            said.join(' | '),
            allOf(
              contains(strings.playerLiveSeek),
              contains(strings.playerLiveSeekValue('0:01', '0:15')),
            ),
          );
          // AC1: forward 10 s; a second forward stops at the ready end.
          await tapKey(harness, 'player_forward');
          await until(() => feeder.moves.isNotEmpty);
          expect(feeder.moves.last, at(11));
          await tapKey(harness, 'player_forward');
          await until(() => feeder.moves.length == 2);
          expect(feeder.moves.last, at(15));
          await tapKey(harness, 'player_back');
          await until(() => feeder.moves.length == 3);
          expect(feeder.moves.last, at(5));
          await tapKey(harness, 'player_back');
          await until(() => feeder.moves.length == 4);
          expect(feeder.moves.last, 0, reason: 'back stops at 0:00');
          // A drag is one move, on release.
          final before = feeder.moves.length;
          final track = inRow(find.byKey(const Key('player_position')));
          final gesture = await tester.startGesture(tester.getCenter(track));
          for (var i = 0; i < 6; i++) {
            await gesture.moveBy(const Offset(4, 0));
            await tester.pump();
          }
          expect(feeder.moves.length, before);
          // Pieces arrive while the finger is held still: the slider's end
          // holds, so the release lands where the thumb shows.
          final held = slider().value;
          final heldMax = slider().max;
          feeder.limit = at(17);
          for (var i = 0; i < 2; i++) {
            harness.worker!.send({
              'pieceMetrics': [100, 1000],
            });
          }
          await poll();
          await poll();
          expect(slider().max, heldMax);
          expect(slider().value, held);
          await gesture.up();
          await until(() => feeder.moves.length == before + 1);
          await poll();
          expect(feeder.moves.length, before + 1);
          expect(feeder.moves.last, closeTo(held, 1));
          // A refused move returns the thumb to where playback is.
          feeder.refuse = true;
          final playing = feeder.sample;
          await tapKey(harness, 'player_forward');
          await until(() => feeder.moves.length == before + 2);
          await poll();
          expect(slider().value, playing);
          // AC2: the ready track grows, and reaches the end once generation
          // has ended.
          feeder
            ..limit = at(19)
            ..ended = true;
          await until(() => slider().secondaryTrackValue == at(19));
          expect(slider().max, at(19));
          await tapKey(harness, 'player_stop');
          await harness.waitFor('stop');
          // Stop turns the controls off at once.
          await tester.pump();
          expect(rowButton(tester, 'player_forward').onPressed, isNull);
          expect(rowButton(tester, 'player_back').onPressed, isNull);
          harness.worker!.send('stopped');
          await harness.waitFor('close');
          await tapKey(harness, 'player_expand');
        } finally {
          feeder.port.close();
          await harness.close();
        }
      });
    }

    testWidgets('#1397: a drag still held when the read ends sends no move, '
        'and the controls go off', (tester) async {
      const rate = 24000;
      int at(num s) => (s * rate).round();
      final feeder = _FakeLiveFeeder(rate);
      final harness = await Harness.start(tester);
      try {
        await tapKey(harness, 'player_collapse');
        await waitUntil(
          harness,
          () => rowButton(tester, 'player_play').onPressed != null,
        );
        await tester.tap(inRow(find.byKey(const Key('player_play'))));
        await tester.pump();
        await harness.waitFor('worker');
        harness.worker!.send('audio');
        harness.worker!.send({'audioHandedOff': true, 'rate': rate});
        harness.worker!.send({'readPlan': 4});
        for (var i = 0; i < 4; i++) {
          harness.worker!.send({
            'pieceMetrics': [100, 1000],
          });
        }
        feeder
          ..sample = at(1)
          ..limit = at(15);
        harness.worker!.send({'liveFeeder': feeder.port.sendPort});
        Future<void> poll() async {
          await tester.pump(const Duration(milliseconds: 300));
          await harness.tick();
          await harness.tick();
        }

        for (
          var i = 0;
          i < 60 && rowButton(tester, 'player_forward').onPressed == null;
          i++
        ) {
          await poll();
        }
        expect(rowButton(tester, 'player_forward').onPressed, isNotNull);
        final track = inRow(find.byKey(const Key('player_position')));
        final gesture = await tester.startGesture(tester.getCenter(track));
        for (var i = 0; i < 6; i++) {
          await gesture.moveBy(const Offset(4, 0));
          await tester.pump();
        }
        Slider slider() => tester.widget<Slider>(track);
        final dragged = slider().value;
        expect(dragged, isNot(at(1)), reason: 'the drag did not move');
        // Generation ends and the feeder finishes while the finger is down.
        feeder
          ..limit = at(19)
          ..ended = true;
        await poll();
        feeder.port.close();
        harness.worker!.send({'liveFeederClosed': true});
        await poll();
        expect(rowButton(tester, 'player_forward').onPressed, isNull);
        expect(rowButton(tester, 'player_back').onPressed, isNull);
        await gesture.up();
        await poll();
        await poll();
        expect(feeder.moves, isEmpty, reason: 'the release sent a move');
        // The slider shows the read, not where the finger let go.
        expect(slider().value, isNot(dragged));
        expect(slider().onChanged, isNull);
        expect(tester.takeException(), isNull);
        await tapKey(harness, 'player_expand');
        harness.worker!.send('done');
        await harness.waitSpeakReady();
      } finally {
        feeder.port.close();
        await harness.close();
      }
    });

    for (final change in ['turn', 'expand']) {
      testWidgets(
        '#1397: a drag held while the phone '
        '${change == 'turn' ? 'turns, keeps going and moves once' : 'expands the play area, leaves the slider on playback and moves nothing'}',
        (tester) async {
          const rate = 24000;
          final feeder = _FakeLiveFeeder(rate)
            ..sample = rate
            ..limit = 15 * rate;
          final harness = await Harness.start(
            tester,
            viewSize: const Size(1100, 800),
          );
          try {
            await harness.speak();
            await harness.waitFor('worker');
            harness.worker!.send('audio');
            harness.worker!.send({'audioHandedOff': true, 'rate': rate});
            harness.worker!.send({'liveFeeder': feeder.port.sendPort});
            await tapKey(harness, 'player_collapse');
            Future<void> poll() async {
              await tester.pump(const Duration(milliseconds: 300));
              await harness.tick();
            }

            for (
              var i = 0;
              i < 60 && rowButton(tester, 'player_forward').onPressed == null;
              i++
            ) {
              await poll();
            }
            expect(rowButton(tester, 'player_forward').onPressed, isNotNull);
            final track = inRow(find.byKey(const Key('player_position')));
            Slider slider() => tester.widget<Slider>(track);
            final gesture = await tester.startGesture(tester.getCenter(track));
            for (var i = 0; i < 6; i++) {
              await gesture.moveBy(const Offset(10, 0));
              await tester.pump();
            }
            final dragged = slider().value;
            expect(dragged, greaterThan(rate * 2.0), reason: 'no drag');
            if (change == 'turn') {
              final wide = tester
                  .getSize(find.byKey(const Key('compact_player')))
                  .height;
              tester.view.physicalSize = const Size(360, 800);
              await tester.pump();
              expect(
                tester.getSize(find.byKey(const Key('compact_player'))).height,
                greaterThan(wide),
                reason: 'the row did not change shape',
              );
              await gesture.moveBy(const Offset(-4, 0));
              await tester.pump();
              expect(slider().value, isNot(feeder.sample.toDouble()));
              await gesture.up();
              await poll();
              await poll();
              expect(feeder.moves, hasLength(1), reason: 'the drag was lost');
            } else {
              await tapKey(harness, 'player_expand');
              await tapKey(harness, 'player_collapse');
              await poll();
              await poll();
              expect(slider().value, feeder.sample.toDouble());
              await gesture.up();
              await poll();
              expect(feeder.moves, isEmpty);
            }
            expect(tester.takeException(), isNull);
            await tapKey(harness, 'player_expand');
            harness.worker!.send('stopped');
            await harness.waitText('Read stopped.');
          } finally {
            feeder.port.close();
            await harness.close();
          }
        },
      );
    }

    for (final stop in [false, true]) {
      testWidgets('#1397: a read that ${stop ? 'is stopped' : 'ends'} with a '
          'position question open ${stop ? 'stops cleanly' : 'keeps its '
                    'player and Save'}', (tester) async {
        const rate = 24000;
        final feeder = _FakeLiveFeeder(rate)
          ..sample = rate
          ..limit = 15 * rate;
        final harness = await Harness.start(tester);
        try {
          await harness.speak();
          await harness.waitFor('worker');
          harness.worker!.send('audio');
          harness.worker!.send({'audioHandedOff': true, 'rate': rate});
          harness.worker!.send({'liveFeeder': feeder.port.sendPort});
          await tapKey(harness, 'player_collapse');
          for (
            var i = 0;
            i < 60 && rowButton(tester, 'player_forward').onPressed == null;
            i++
          ) {
            await tester.pump(const Duration(milliseconds: 300));
            await harness.tick();
          }
          expect(rowButton(tester, 'player_forward').onPressed, isNotNull);
          // The next question goes unanswered and is still open when the
          // feeder finishes.
          feeder.silent = true;
          await tester.pump(const Duration(milliseconds: 300));
          await harness.tick();
          harness.worker!.send({'liveFeederClosed': true});
          await harness.tick();
          await harness.tick();
          expect(tester.takeException(), isNull);
          await tapKey(harness, 'player_expand');
          if (stop) {
            harness.worker!.send('stopped');
            await harness.waitText('Read stopped.');
          } else {
            harness.worker!.send('done');
            await harness.waitSpeakReady();
            await harness.waitText('Save read');
          }
          expect(find.textContaining('could not be completed'), findsNothing);
          expect(tester.takeException(), isNull);
        } finally {
          feeder.port.close();
          await harness.close();
        }
      });
    }

    testWidgets('#1397: with the real read worker, the controls turn on and '
        'stay on after first audio is handed over, and Forward moves the '
        'read', (tester) async {
      final address = SharedOutput.allocate(android: false, speed: 0);
      final output = SharedOutput(address)..set(slotStarted, 1);
      final harness = await Harness.start(
        tester,
        renderEntry: realLiveRender(address, pieces: 60, pieceMs: 40),
        // The stand-in engine cannot be cancelled.
        cancellable: false,
      );
      // Real time for the worker and feeder isolates, the device playing
      // 40 ms of audio, then the page's own timers.
      Future<void> poll() async {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 40)),
        );
        output.play(960);
        await tester.pump(const Duration(milliseconds: 300));
      }

      bool on(String key) => rowButton(tester, key).onPressed != null;
      String shown() {
        final slider = tester.widget<Slider>(
          inRow(find.byKey(const Key('player_position'))),
        );
        return '${slider.value} of ${slider.secondaryTrackValue}';
      }

      try {
        await tapKey(harness, 'player_collapse');
        await waitUntil(harness, () => on('player_play'));
        await tester.tap(inRow(find.byKey(const Key('player_play'))));
        await tester.pump();
        for (var i = 0; i < 150 && !on('player_forward'); i++) {
          await poll();
        }
        expect(on('player_forward'), isTrue, reason: 'never turned on');
        expect(output.get(slotPlayed), greaterThan(0));
        final shownAtOn = shown();
        for (var i = 0; i < 10; i++) {
          await poll();
        }
        expect(on('player_forward'), isTrue, reason: 'went off again');
        // The controls keep asking where playback is: the thumb and the
        // ready track move.
        expect(shown(), isNot(shownAtOn), reason: 'the slider froze');
        final producer = output.get(slotProducer);
        await tapKey(harness, 'player_forward');
        for (var i = 0; i < 60 && output.get(slotProducer) == producer; i++) {
          await poll();
        }
        expect(
          output.get(slotProducer),
          greaterThan(producer),
          reason: 'Forward never moved the read',
        );
        bool ended() => rowButton(tester, 'player_play').tooltip == 'Speak';
        // The read plays to its end, and the controls go off with it.
        for (var i = 0; i < 400 && !ended(); i++) {
          await poll();
        }
        expect(ended(), isTrue, reason: 'the read did not end');
        expect(on('player_forward'), isFalse);
        await tester.pumpWidget(const SizedBox());
        // The unsaved read's player lets go of its file once unmounted.
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(seconds: 2)),
        );
      } finally {
        await harness.close();
      }
    });

    testWidgets(
      'AC6: with no plan, progress counts pieces and the bar stays empty',
      (tester) async {
        final harness = await Harness.start(tester);
        try {
          await harness.waitSpeakReady();
          await tapKey(harness, 'player_collapse');
          await tester.tap(inRow(find.byTooltip('Speak')));
          await tester.pump();
          await harness.waitFor('worker');
          harness.worker!.send('audio');
          for (var i = 0; i < 3; i++) {
            harness.worker!.send({
              'pieceMetrics': [100, 1000],
            });
          }
          await waitFound(harness, inRow(find.text('3 of ?')));
          final slider = tester.widget<Slider>(
            inRow(find.byKey(const Key('player_position'))),
          );
          expect(slider.value, 0);
          await waitFound(harness, inRow(find.byTooltip('Pause')));
          await tester.tap(inRow(find.byKey(const Key('player_play'))));
          await tester.pump();
          await harness.waitFor('pause');
          await waitFound(harness, inRow(find.byTooltip('Resume')));
          await tapKey(harness, 'player_stop');
          await harness.waitFor('stop');
          harness.worker!.send('stopped');
          await harness.waitFor('close');
          await tapKey(harness, 'player_expand');
        } finally {
          await harness.close();
        }
      },
    );

    for (final (name, size) in [
      ('a narrow phone', const Size(360, 780)),
      ('an unfolded screen', const Size(674, 841)),
    ]) {
      for (final scale in [1.0, 1.3]) {
        testWidgets(
          'AC7/AC8: on $name at text scale $scale the collapsed row fits, its '
          'buttons are 48 dp and labelled, and the text block takes the room',
          (tester) async {
            // System bars, as on a phone.
            tester.view.padding = const FakeViewPadding(top: 24, bottom: 48);
            tester.view.viewPadding = const FakeViewPadding(
              top: 24,
              bottom: 48,
            );
            final audio = _PlayerAudio();
            final harness = await Harness.start(
              tester,
              realPending: true,
              completedAudio: () => audio,
              viewSize: size,
              textScale: scale,
            );
            try {
              await harness.speak();
              await finishRead(harness);
              final expandedText = tester
                  .getSize(find.byKey(const Key('text_block')))
                  .height;
              await tapKey(harness, 'player_collapse');
              await tester.pump();
              expect(tester.takeException(), isNull);
              final buttons = inRow(find.byType(IconButton));
              expect(buttons, findsAtLeastNWidgets(4));
              for (final element in buttons.evaluate()) {
                final box = element.renderObject! as RenderBox;
                expect(box.size.width, greaterThanOrEqualTo(48));
                expect(box.size.height, greaterThanOrEqualTo(48));
              }
              // A phone always gets two lines and an unfolded screen one.
              final player = tester.getSize(
                inRow(find.byKey(const Key('compact_player'))),
              );
              expect(
                player.height,
                size.width < 600 ? greaterThan(90) : lessThan(60),
              );
              final handle = tester.ensureSemantics();
              // Icon buttons are announced by their tooltip, the position by
              // its label.
              for (final (key, tooltip) in [
                ('player_back', 'Back 10 seconds'),
                ('player_play', 'Play completed read'),
                ('player_forward', 'Forward 10 seconds'),
                ('player_expand', 'Show all reading controls'),
              ]) {
                expect(
                  tester.getSemantics(inRow(find.byKey(Key(key)))).tooltip,
                  tooltip,
                );
              }
              expect(
                inRow(find.bySemanticsLabel(RegExp('Seek completed read'))),
                findsWidgets,
              );
              handle.dispose();
              final text = tester
                  .getSize(find.byKey(const Key('text_block')))
                  .height;
              // A short text takes no more room than before (#1514)...
              expect(text, lessThanOrEqualTo(expandedText));
              // ...and a long one what the page shows with the title and the
              // character count around it.
              await tester.enterText(
                find.byKey(const Key('text')),
                List.filled(60, 'A line of a long text.').join('\n'),
              );
              await tester.pump();
              await tester.pump();
              expect(tester.takeException(), isNull);
              final long = tester
                  .getSize(find.byKey(const Key('text_block')))
                  .height;
              expect(long, greaterThan(text));
              if (scale == 1.0) {
                final top = tester.getRect(find.byType(AppBar)).bottom;
                final bottom = tester.getRect(collapsed).top;
                expect(bottom - top - long, closeTo(176, 1));
              }
              await tapKey(harness, 'player_expand');
            } finally {
              await harness.close();
            }
          },
        );
      }
    }

    // The collapsed row's status line (#1402).
    Future<SettingsStore> collapsedStore(WidgetTester tester) async {
      final dir = Directory.systemTemp.createTempSync('ggtts-ui-');
      addTearDown(() => dir.deleteSync(recursive: true));
      final store = SettingsStore(File('${dir.path}/reader-ui.json'));
      await tester.runAsync(() => store.save({'player_collapsed': true}));
      return store;
    }

    OfflineBookExport failingExport() => OfflineBookExport.forTesting(
      () => 7,
      (_) {},
      (_) {},
      (_, render, input, work, output, token) async =>
          throw StateError('the disk is full'),
    );

    /// After a failed export and a cleared error, nothing says it exports.
    Future<void> expectNoExportingLine(Harness harness) async {
      await waitFound(harness, find.textContaining('the disk is full'));
      // The error does not sit under an "Exporting" heading.
      expect(find.textContaining('Exporting audiobook'), findsNothing);
      // Opening a book clears the error, and the status stays as it was.
      await harness.tester.ensureVisible(find.byTooltip('Open EPUB'));
      await harness.tester.tap(find.byTooltip('Open EPUB'));
      await waitUntil(
        harness,
        () => find.textContaining('the disk is full').evaluate().isEmpty,
      );
      for (var i = 0; i < 20; i++) {
        await harness.tick();
      }
      expect(find.textContaining('Exporting audiobook'), findsNothing);
      expect(inRow(find.byKey(const Key('collapsed_status'))), findsNothing);
      // Nor does the full play area.
      await tapKey(harness, 'player_expand');
      await harness.tick();
      expect(find.textContaining('Exporting audiobook'), findsNothing);
    }

    testWidgets(
      'AC2 (#1402): after a desktop export fails and the error is cleared, '
      'no line says it is exporting',
      (tester) async {
        final temp = Directory.systemTemp.createTempSync('ggtts-1402-');
        addTearDown(() => temp.deleteSync(recursive: true));
        final store = await collapsedStore(tester);
        final harness = await Harness.start(
          tester,
          book: true,
          readerUi: () async => store,
          offlineExportEnabled: true,
          offlineBookPicker: () async =>
              '${temp.path}${Platform.pathSeparator}book.epub',
          offlineSavePicker: () async =>
              '${temp.path}${Platform.pathSeparator}book.flac',
          offlineExportFactory: failingExport,
        );
        try {
          await tapExport(tester);
          await expectNoExportingLine(harness);
        } finally {
          await harness.close();
        }
      },
    );

    testWidgets(
      'AC2 (#1402): after an Android export fails and the error is cleared, '
      'no line says it is exporting',
      (tester) async {
        final temp = Directory.systemTemp.createTempSync('ggtts-1402-');
        addTearDown(() => temp.deleteSync(recursive: true));
        final store = await collapsedStore(tester);
        final harness = await Harness.start(
          tester,
          book: true,
          readerUi: () async => store,
          offlineExportEnabled: true,
          offlineExportFactory: failingExport,
          pendingExport: PendingBookExport(
            // The picker's step made the folder; the export keeps its record there.
            place: AndroidBookExportPlace(
              Directory('${temp.path}/place')..createSync(),
            ),
            tree: Uri.parse('content://test/tree'),
            title: 'Test book',
            format: 'flac',
            language: null,
            readIn: null,
          ),
        );
        try {
          await tapKey(harness, 'continue_export');
          await expectNoExportingLine(harness);
        } finally {
          await harness.close();
        }
      },
    );

    testWidgets(
      'AC3 (#1402): a cancelled export picker leaves the row at its idle '
      'height, with no prompt',
      (tester) async {
        final store = await collapsedStore(tester);
        final harness = await Harness.start(
          tester,
          readerUi: () async => store,
          offlineExportEnabled: true,
          offlineBookPicker: () async => null,
        );
        try {
          await waitFound(harness, collapsed);
          final idle = tester.getSize(collapsed).height;
          await tapExport(tester);
          for (var i = 0; i < 20; i++) {
            await harness.tick();
          }
          expect(find.textContaining('Choose an EPUB to export'), findsNothing);
          expect(
            inRow(find.byKey(const Key('collapsed_status'))),
            findsNothing,
          );
          expect(tester.getSize(collapsed).height, idle);
          // Nor does the full play area show the prompt.
          await tapKey(harness, 'player_expand');
          await harness.tick();
          expect(find.textContaining('Choose an EPUB to export'), findsNothing);
        } finally {
          await harness.close();
        }
      },
    );

    /// The buttons that are filled with the theme's own colour: what leads.
    Finder leading(WidgetTester tester) {
      final primary = Theme.of(
        tester.element(find.byType(Scaffold).first),
      ).colorScheme.primary;
      return find.byWidgetPredicate(
        (w) =>
            w is Material &&
            w.type == MaterialType.button &&
            w.color == primary,
        description: 'a filled primary button',
      );
    }

    /// Only [button] leads, and it can be pressed.
    void expectLeads(WidgetTester tester, Finder button, String where) {
      expect(leading(tester), findsOneWidget, reason: where);
      expect(
        find.ancestor(of: leading(tester), matching: button),
        findsOneWidget,
        reason: where,
      );
    }

    /// Each button in [area] has a name and room for a finger.
    void expectReachable(WidgetTester tester, Finder area, String where) {
      final buttons = find.descendant(
        of: area,
        matching: find.byWidgetPredicate(
          (w) => w is ButtonStyleButton || w is IconButton,
        ),
      );
      expect(buttons, findsWidgets, reason: where);
      for (final element in buttons.evaluate()) {
        final widget = element.widget;
        // An IconButton draws a button of its own inside the 48 dp.
        if (widget is! IconButton &&
            element.findAncestorWidgetOfExactType<IconButton>() != null) {
          continue;
        }
        final size = element.size!;
        expect(size.height, greaterThanOrEqualTo(48), reason: '$where $widget');
        expect(size.width, greaterThanOrEqualTo(48), reason: '$where $widget');
        final named = widget is IconButton
            ? widget.tooltip?.isNotEmpty ?? false
            : find
                  .descendant(
                    of: find.byElementPredicate((e) => e == element),
                    matching: find.byType(Text),
                  )
                  .evaluate()
                  .isNotEmpty;
        expect(named, isTrue, reason: '$where: no name on $widget');
      }
    }

    final play = find.byKey(const Key('player_play'));
    final area = find.byKey(const Key('activity_controls'));

    for (final locale in DisplayLanguage.values.map((l) => l.locale)) {
      for (final scale in [1.0, 1.6]) {
        testWidgets('#1559: one button leads, ${locale.toLanguageTag()}, text '
            '$scale', (tester) async {
          final harness = await Harness.start(
            tester,
            realPending: true,
            replayTesting: true,
            replayPlay: (_) async {},
            viewSize: const Size(360, 780),
            textScale: scale,
            locale: locale,
            completedAudio: _PlayerAudio.new,
          );
          try {
            final s = AppLocalizations.of(
              tester.element(find.byType(Scaffold).first),
            )!;
            final speak = find.widgetWithText(FilledButton, s.readerSpeak);
            Future<void> ready() => waitUntil(
              harness,
              () =>
                  speak.evaluate().isNotEmpty &&
                  tester.widget<FilledButton>(speak).onPressed != null,
            );

            /// Unfolded, folded and in full screen.
            Future<void> everywhere(String when) async {
              expectLeads(tester, play, when);
              expect(
                find.widgetWithText(OutlinedButton, s.readerRender),
                findsOneWidget,
              );
              expectReachable(tester, area, when);
              await tapKey(harness, 'player_collapse');
              await tester.pumpAndSettle();
              expectLeads(tester, play, '$when, folded');
              expectReachable(tester, collapsed, '$when, folded');
              await tapKey(harness, 'player_expand');
              await tester.pumpAndSettle();
              await tapKey(harness, 'enter_focus');
              await tester.pumpAndSettle();
              expectLeads(tester, play, '$when, full screen');
              expectReachable(
                tester,
                find.byKey(const Key('focus_mode')),
                '$when, full screen',
              );
              await tapKey(harness, 'leave_focus');
              await tester.pumpAndSettle();
            }

            await ready();
            await tester.pumpAndSettle();
            expectLeads(tester, speak, 'nothing read yet');
            expectReachable(tester, area, 'nothing read yet');

            await harness.tap(s.readerSpeak);
            await finishRead(harness);
            await ready();
            await tester.pumpAndSettle();
            await everywhere('unsaved');

            await harness.tap(s.readerSaveRead);
            await waitUntil(
              harness,
              () => find.text(s.readerSaveRead).evaluate().isEmpty,
            );
            await ready();
            await tester.pumpAndSettle();
            await everywhere('saved');

            await harness.tap(s.readerSpeak);
            await harness.waitText(s.readerPlayingSaved);
            await harness.tap(s.readerStop);
            await ready();
            await tester.pumpAndSettle();
            await everywhere('replayed');
          } finally {
            await harness.close();
          }
        });
      }
    }

    for (final locale in DisplayLanguage.values.map((l) => l.locale)) {
      final tag = locale.toLanguageTag();
      Future<(Harness, AppLocalizations, Finder, Future<void> Function())>
      begin(WidgetTester tester) async {
        final harness = await Harness.start(
          tester,
          realPending: true,
          viewSize: const Size(360, 780),
          locale: locale,
          completedAudio: _PlayerAudio.new,
        );
        final s = AppLocalizations.of(
          tester.element(find.byType(Scaffold).first),
        )!;
        final speak = find.widgetWithText(FilledButton, s.readerSpeak);
        Future<void> ready() async {
          await waitUntil(
            harness,
            () =>
                speak.evaluate().isNotEmpty &&
                tester.widget<FilledButton>(speak).onPressed != null,
          );
          await tester.pumpAndSettle();
        }

        await ready();
        return (harness, s, speak, ready);
      }

      testWidgets('#1559: a recording that is gone gives the lead to Speak, '
          '$tag', (tester) async {
        final (harness, s, speak, ready) = await begin(tester);
        try {
          await harness.tap(s.readerSpeak);
          await finishRead(harness);
          await ready();
          final library = SavedReads(harness.root);
          final read =
              (await tester.runAsync(library.completedPending))!.single;
          await tester.runAsync(() => File(read.audioPath).delete());
          await tester.ensureVisible(play);
          await tester.tap(play);
          final lost = find.byKey(const Key('player_lost'));
          await waitFound(harness, lost);
          await tester.pumpAndSettle();
          expect(tester.widget<Text>(lost).data, s.playerLost);
          expect(play, findsNothing);
          expectLeads(tester, speak, 'lost');
          // There is nothing to save.
          expect(find.text(s.readerSaveRead), findsNothing);
          expect(find.text(s.readerDiscardRead), findsOneWidget);

          await tapKey(harness, 'player_collapse');
          await tester.pumpAndSettle();
          expect(inRow(lost), findsOneWidget);
          expectLeads(tester, inRow(play), 'lost, folded');
          expect(rowButton(tester, 'player_play').tooltip, s.readerSpeak);
          expect(find.byKey(const Key('collapsed_save')), findsNothing);
          expect(find.byKey(const Key('collapsed_discard')), findsOneWidget);
          await tapKey(harness, 'player_expand');
          await tapKey(harness, 'enter_focus');
          await tester.pumpAndSettle();
          expect(lost, findsOneWidget);
          expectLeads(
            tester,
            find.byKey(const Key('focus_speak')),
            'lost, full screen',
          );
          await tapKey(harness, 'leave_focus');

          // It is made again, and plays.
          await harness.tap(s.readerSpeak);
          await finishRead(harness, count: 2);
          await tester.pumpAndSettle();
          expect(lost, findsNothing);
          expectLeads(tester, play, 'made again');
        } finally {
          await harness.close();
        }
      });

      testWidgets('#1559: for another text Speak leads, also where its read is '
          'stopped, $tag', (tester) async {
        final (harness, s, speak, ready) = await begin(tester);
        final folded = find.byKey(const Key('collapsed_speak'));

        /// Speak leads beside the player of the earlier text.
        Future<void> everywhere(String when) async {
          expect(play, findsOneWidget, reason: when);
          expectLeads(tester, speak, when);
          await tapKey(harness, 'player_collapse');
          await tester.pumpAndSettle();
          expectLeads(tester, folded, '$when, folded');
          expectReachable(tester, collapsed, '$when, folded');
          expect(tester.takeException(), isNull);
          await tapKey(harness, 'player_expand');
          await tapKey(harness, 'enter_focus');
          await tester.pumpAndSettle();
          expectLeads(
            tester,
            find.byKey(const Key('focus_speak')),
            '$when, full screen',
          );
          await tapKey(harness, 'leave_focus');
          await tester.pumpAndSettle();
        }

        try {
          final text = find.byKey(const Key('text'));
          final first = tester.widget<TextField>(text).controller!.text;
          await harness.tap(s.readerSpeak);
          await finishRead(harness);
          await ready();
          expectLeads(tester, play, 'the text that was read');

          await tester.enterText(text, 'Another line.');
          await tester.pumpAndSettle();
          await everywhere('another text, unsaved read');
          await harness.tap(s.readerSaveRead);
          await waitUntil(
            harness,
            () => find.text(s.readerSaveRead).evaluate().isEmpty,
          );
          await ready();
          await everywhere('another text, saved read');

          // Its read is stopped part way: the page says so, folded too.
          await tapKey(harness, 'player_collapse');
          await tester.tap(folded);
          await harness.waitFor('worker', count: 2);
          await harness.tick();
          await tapKey(harness, 'player_stop');
          await harness.waitFor('stop');
          harness.worker!.send('stopped');
          await waitFound(harness, folded);
          await waitUntil(
            harness,
            () => tester.widget<IconButton>(folded).onPressed != null,
          );
          await tester.pumpAndSettle();
          expect(inRow(find.text(s.readerReadStopped)), findsOneWidget);
          expectLeads(tester, folded, 'stopped, folded');
          await tapKey(harness, 'player_expand');
          await ready();
          expect(find.text(s.readerReadStopped), findsOneWidget);
          expectLeads(tester, speak, 'stopped');

          // Back to the text that has the recording.
          await tester.enterText(text, first);
          await tester.pumpAndSettle();
          expectLeads(tester, play, 'the first text again');
        } finally {
          await harness.close();
        }
      });

      testWidgets('#1559: a read stopped part way says so, and Speak leads, '
          '$tag', (tester) async {
        final (harness, s, speak, _) = await begin(tester);
        try {
          for (final folded in [false, true]) {
            if (folded) await tapKey(harness, 'player_collapse');
            await (folded
                ? tester.tap(inRow(find.byTooltip(s.readerSpeak)))
                : harness.tap(s.readerSpeak));
            await harness.waitFor('worker', count: folded ? 2 : 1);
            await harness.tick();
            await (folded
                ? tester.tap(inRow(find.byKey(const Key('player_stop'))))
                : harness.tap(s.readerStop));
            await harness.waitFor('stop', count: folded ? 2 : 1);
            harness.worker!.send('stopped');
            await waitUntil(
              harness,
              () => leading(tester).evaluate().length == 1,
            );
            await tester.pumpAndSettle();
            expect(find.text(s.readerReadStopped), findsOneWidget);
            expectLeads(
              tester,
              folded ? inRow(play) : speak,
              'stopped, folded: $folded',
            );
          }
        } finally {
          await harness.close();
        }
      });
    }
  });
}

class CountingPinnedVoiceStore extends MemoryPinnedVoiceStore {
  CountingPinnedVoiceStore(super.voices);
  int lists = 0;

  @override
  Future<List<PinnedVoice>> list() async {
    lists++;
    // Each read of the store gives new instances, as the file store does.
    return [
      for (final voice in voices)
        PinnedVoice.fromJson(jsonDecode(jsonEncode(voice.toJson())))!,
    ];
  }
}

class Harness {
  Harness(this.tester, this.root, this.inbox, this.subscription, this.events);
  final WidgetTester tester;
  final Directory root;
  late File readerUiFile;

  /// The engine settings the page loads and saves.
  late MemoryReaderSettings settings;

  /// Holds an online prepare until completed (see `whilePreparing`).
  Completer<void>? prepareGate;
  final ReceivePort inbox;
  final StreamSubscription<dynamic> subscription;
  final List<Object?> events;
  Completer<Directory>? initialDirectory;
  Completer<List<PendingReadInfo>>? managerScan;
  final managerScanStarted = Completer<void>();
  SendPort? worker;
  SendPort? control;
  SendPort? pauseReply;
  SendPort? stopReply;
  SendPort? followMonitor;

  static Future<Harness> start(
    WidgetTester tester, {
    ResidentWorkerClient? resident,
    Future<VoiceStore> Function() openVoiceStore = VoiceStore.open,
    Future<Map<String, Object?>> Function(Map<String, Object?>, bool)?
    sharedDocument,
    bool holdClose = false,
    bool failClose = false,
    bool holdPause = false,
    bool holdStop = false,
    bool cancellable = true,
    bool realPending = false,

    /// The read worker the page starts, in place of the stand-in.
    void Function(Map<String, Object?>)? renderEntry,
    bool replayTesting = false,
    Future<void> Function(String)? replayPlay,
    Stream<void>? replayEnds,
    Future<void> Function()? replayDispose,
    bool failRecovery = false,
    bool delayInitial = false,
    bool delayManagerScan = false,
    bool frameCapable = false,
    bool unsupportedSavedFrame = false,
    bool legacySchema = false,
    int? playbackPrebufferMs,
    bool book = false,
    bool largeBook = false,
    bool follow = false,
    bool adaptive = false,
    bool followGeneration = false,
    bool followHandoff = false,
    bool recovery = false,
    bool enlargedText = false,
    bool steering = false,
    Future<bool> Function(String, String?)? prefetchSteering,
    bool downloadFirst = false,

    /// Runs while an online prepare is held; false: the test stopped it, so
    /// the model never becomes ready.
    Future<bool> Function(Harness harness)? whilePreparing,
    Locale? locale,
    bool? offlineExportEnabled,
    Future<String?> Function()? offlineBookPicker,
    Future<String?> Function(String snapshot)? keepOpenBook,
    PendingBookExport? pendingExport,

    /// Exports as on Android; the test answers the platform's channels.
    bool androidExport = false,
    Future<Uri?> Function()? sharedFolderPicker,
    Future<String?> Function()? offlineSavePicker,
    OfflineBookExport Function()? offlineExportFactory,
    Future<ImportedBook> Function(String path)? offlineBookInspector,
    bool seedSalt = false,
    bool anchoring = false,
    bool preview = false,
    PinnedVoiceStore? pinnedVoices,
    bool? describing,
    CompletedReadAudio Function()? completedAudio,
    bool twoLines = false,

    /// A second book opened is another one.
    bool otherBook = false,

    /// Its second of three chapters is only stars.
    bool starsBetween = false,
    ReadPlaybackNotice? playbackNotice,
    Future<SettingsStore> Function()? readerUi,
    bool throughReadApp = false,
    Size? viewSize,
    double textScale = 1,

    /// What a prepare of a load document states, in place of the stand-in's:
    /// a `schema` and `capabilities`.
    Map<String, Object?> Function(Map<String, Object?> document)? model,
    Map<String, Object?>? savedSettings,
    FutureOr<List<PublishedModel>>? catalog,
    bool collapseModelWhenReady = false,

    /// Keeps the models in a shared folder as on Android, with what the app
    /// has recorded of it; the test answers the platform's channels.
    SharedModelInventoryStore? sharedInstall,
    SystemEngine? systemEngine,
    Future<Map<String, Object?>> Function(Map<String, Object?>)? configure,
    File? deviceProfile,

    /// The text that shows the reader has started.
    String? until,
  }) async {
    var readDirectoryCalls = 0;
    var pendingScanCalls = 0;
    var booksOpened = 0;
    final root = Directory.systemTemp.createTempSync('ggtts-read-test-');
    final inbox = ReceivePort();
    final events = <Object?>[];
    late Harness harness;
    final sub = inbox.listen((dynamic event) {
      if (event is Map && event['kind'] == 'worker') {
        harness.worker = event['port'] as SendPort;
        events.add('worker');
      } else if (event is Map && event['kind'] == 'control') {
        harness.control = event['port'] as SendPort;
        events.add('control');
      } else if (event is Map && event['kind'] == 'pauseReply') {
        harness.pauseReply = event['port'] as SendPort;
        events.add('pauseReply');
      } else if (event is Map && event['kind'] == 'stopReply') {
        harness.stopReply = event['port'] as SendPort;
        events.add('stopReply');
      } else if (event is Map && event['kind'] == 'followMonitor') {
        harness.followMonitor = event['port'] as SendPort;
        events.add('followMonitor');
      } else {
        events.add(event);
      }
    });
    harness = Harness(tester, root, inbox, sub, events);
    // The reader's UI preferences live apart from the read folder: a save
    // still in flight must not hold the read folder open when it is deleted.
    final uiDir = Directory.systemTemp.createTempSync('ggtts-reader-ui-');
    harness.readerUiFile = File('${uiDir.path}/reader-ui.json');
    addTearDown(() async {
      try {
        await uiDir.delete(recursive: true);
      } on FileSystemException {
        // Best effort: a temp folder left behind is harmless.
      }
    });
    if (delayInitial) harness.initialDirectory = Completer<Directory>();
    final eventPort = inbox.sendPort;
    final fakeControl = makeFakeControl(
      eventPort,
      holdClose,
      failClose,
      holdPause,
      holdStop,
    );
    final fakeRender =
        renderEntry ??
        (realPending
            ? makePendingRender(
                eventPort,
                replayTesting: replayTesting,
                anchoring: anchoring,
              )
            : makeFakeRender(eventPort));
    final choiceStore = harness.settings = MemoryReaderSettings(
      savedSettings ??
          // A pin needs a model to belong to; a replay key needs model files
          // that exist, so a read that replays names none.
          (seedSalt || pinnedVoices != null
              ? {
                  'load': {'model': '/models/fixture'},
                }
              : playbackPrebufferMs != null
              ? {
                  'output': {'playback_prebuffer_ms': playbackPrebufferMs},
                }
              : frameCapable
              ? {
                  'render': {'seed': 42},
                  'output': {'stream': 'levelled', 'stream_level_seconds': 2},
                }
              : unsupportedSavedFrame
              ? {
                  'render': {'stream_unit': 'frame'},
                }
              // With a file of the person's own this is no first launch, which
              // has a page of its own (#1560).
              : downloadFirst
              ? {
                  'load': {'codec': '/mine/codec.gguf'},
                }
              : {}),
    );
    if (viewSize != null) {
      tester.view.physicalSize = viewSize;
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
    }
    final scale = enlargedText ? 2.0 : textScale;
    Future<Map<String, Object?>> fakePrepare(
      Map<String, Object?> doc,
    ) async => (
      (doc['load'] as Map)['offline'] == true
          ? null
          : await (harness.prepareGate?.future.then((_) => 0) ??
                Future.value(0)),
      downloadFirst && (doc['load'] as Map)['offline'] == true
          ? throw StateError(
              'ggtts error -3: talker test.gguf is not in the cache (/cache/test.gguf) and offline mode does not download it from https://example.test/test.gguf',
            )
          : model != null
          ? model(doc)
          : {
              'stream_evidence': follow || followGeneration || followHandoff,
              'schema':
                  !legacySchema &&
                      (frameCapable ||
                          unsupportedSavedFrame ||
                          steering ||
                          seedSalt ||
                          anchoring ||
                          describing != null)
                  ? <String, Object?>{
                      'properties': {
                        if (seedSalt)
                          'load': {
                            'properties': {'speaker': {}},
                          },
                        'render': {
                          'properties': {
                            if (seedSalt || anchoring) 'seed_salt': {},
                            if (preview) 'max_read_s': {},
                            if (describing != null) 'instruction': {},
                            if (frameCapable || unsupportedSavedFrame)
                              'stream_unit': {},
                            if (steering) ...{
                              'steer': {},
                              'steer_scale': {},
                              'steer_layers': {},
                            },
                          },
                        },
                      },
                    }
                  : <String, Object?>{},
              'capabilities': <String, Object?>{
                'cancellable': cancellable,
                if (steering) 'steering': true,
                if (anchoring) 'chunk_reference': true,
                if (describing != null) 'instruction': describing,
                if (describing == false)
                  'no_instruction_why':
                      'the fixture engine takes no voice description',
                if (seedSalt) 'speaker_names': ['hk_voice_343', 'hk_voice_777'],
                'stream_units': frameCapable ? ['chunk', 'frame'] : ['chunk'],
              },
            },
    ).$2;
    final page = ReadPage(
      collapseModelWhenReady: collapseModelWhenReady,
      loadCatalogOverride: catalog == null ? null : () async => catalog,
      completedAudioForTesting: completedAudio,
      readPlaybackNotice: playbackNotice,
      // Through ReadApp the page finds the app's preferences itself.
      openReaderUi: throughReadApp
          ? null
          : readerUi ?? () async => SettingsStore(harness.readerUiFile),
      residentForTesting: resident,
      openVoiceStore: openVoiceStore,
      openPinnedVoices: () async => pinnedVoices ?? MemoryPinnedVoiceStore(),
      sharedDocumentOverride: sharedDocument,
      sharedInstallForTesting: sharedInstall != null,
      sharedInventoryStore: sharedInstall == null
          ? null
          : () async => sharedInstall,
      systemEngine: systemEngine,
      configureOverride: configure,
      deviceProfileFile: deviceProfile == null
          ? null
          : () async => deviceProfile,
      libraryBuildOverride: () => '0.0.0-test abc1234',
      replayPlayerForTesting: replayTesting || replayPlay != null
          ? () => ReplayPlayerFake(
              playFile: replayPlay,
              ends: replayEnds,
              releasePlayer: replayDispose,
            )
          : null,
      offlineExportEnabledOverride: offlineExportEnabled,
      offlineBookPicker: offlineBookPicker,
      keepOpenBookForTesting: keepOpenBook,
      pendingExportForTesting: pendingExport,
      androidExportForTesting: androidExport,
      sharedFolderPicker: sharedFolderPicker,
      offlineSavePicker: offlineSavePicker,
      offlineExportFactory: offlineExportFactory,
      offlineBookInspector: offlineBookInspector,
      // An online prepare waits for `prepareGate` when a test holds it, and
      // reports one download notice first.
      prepare: whilePreparing == null ? fakePrepare : null,
      prepareWithProgress: whilePreparing == null
          ? null
          : (doc, progress) {
              if ((doc['load'] as Map)['offline'] != true) {
                progress('test.gguf: 5.0 of 10.0 MB (50%), 2.0 MB/s');
              }
              return fakePrepare(doc);
            },
      loadSettings: choiceStore.load,
      openSettingsStore: () async => choiceStore,
      readDirectory: () async {
        readDirectoryCalls++;
        if (delayInitial && readDirectoryCalls == 1)
          return await harness.initialDirectory!.future;
        // The first scan, the render queue, then the read's own.
        if (failRecovery && readDirectoryCalls > 3)
          throw StateError('recovery unavailable');
        return root;
      },
      pendingScan: delayManagerScan
          ? (library) {
              pendingScanCalls++;
              if (pendingScanCalls == 3) {
                harness.managerScan = Completer<List<PendingReadInfo>>();
                harness.managerScanStarted.complete();
                return harness.managerScan!.future;
              }
              return library.completedPending();
            }
          : null,
      controlEntry: fakeControl,
      renderEntry: fakeRender,
      adaptiveTrialOverride: adaptive ? true : null,
      adaptiveConfig: adaptive ? const {'waitMs': 7000} : null,
      allowMissingAdaptiveClockForTesting: adaptive,
      followPlaybackOverride: follow,
      followHandoffOverride: followHandoff,
      followRecoveryOverride: recovery,
      prefetchSteeringOverride: prefetchSteering,
      queueMonitorEntry: follow || followHandoff
          ? makeFollowMonitor(eventPort, handoff: followHandoff)
          : queueMonitorWorker,
      androidEpubImport: book
          ? () => AndroidEpubImport(
              pick: () async => {'handle': 'owned', 'path': 'snapshot'},
              release: (_) async => true,
              cancelPicker: () async {},
              inspector: () => AndroidEpubInspection.forTesting(
                () => 1,
                (_) {},
                (_) {},
                (_, _) async => otherBook && booksOpened++ > 0
                    ? '{"format":"ggtts-book-chapters/1","title":"Other","start":2,"chapters":[{"title":"Contents","skippable":false,"blocks":[{"text":"Begin"}],"chunks":[{"paragraph":0}]},{"title":"Cover","skippable":true,"blocks":[],"chunks":[]},{"title":"Begin","skippable":false,"blocks":[{"text":"Other words"}],"chunks":[{"paragraph":0}]}]}'
                    : starsBetween
                    ? '{"format":"ggtts-book-chapters/1","title":"Test book","chapters":[{"title":"One","skippable":false,"blocks":[{"text":"First words"}],"chunks":[{"paragraph":0}]},{"title":"Two","skippable":false,"blocks":[{"text":"* * *"}],"chunks":[{"paragraph":0}]},{"title":"Three","skippable":false,"blocks":[{"text":"Last words"}],"chunks":[{"paragraph":0}]}]}'
                    : twoLines
                    ? '{"format":"ggtts-book-chapters/1","title":"Test book","chapters":[{"title":"One","skippable":false,"blocks":[{"text":"First words"},{"text":"Second words"}],"chunks":[{"paragraph":0},{"paragraph":1}]},{"title":"Two","skippable":false,"blocks":[{"text":"Last words"}],"chunks":[{"paragraph":0}]}]}'
                    : '{"format":"ggtts-book-chapters/1","title":"Test book","chapters":[{"title":"One","skippable":false,"blocks":[{"text":"First words"}],"chunks":[{"paragraph":0}]},{"title":"Two","skippable":false,"blocks":[{"text":"${largeBook ? "後" * 200000 : "Second words"}"}],"chunks":[{"paragraph":0}]}]}',
              ),
            )
          : null,
    );
    await tester.pumpWidget(
      throughReadApp
          ? ReadApp(
              openDisplaySettings: () async =>
                  SettingsStore(harness.readerUiFile),
              home: page,
            )
          : MaterialApp(
              locale: locale,
              localizationsDelegates: locale == null
                  ? null
                  : [
                      AppLocalizations.delegate,
                      ...GlobalMaterialLocalizations.delegates,
                    ],
              supportedLocales: DisplayLanguage.values.map((l) => l.locale),
              builder: scale != 1
                  ? (context, child) => MediaQuery(
                      data: MediaQuery.of(context)
                          .copyWith(textScaler: TextScaler.linear(scale)),
                      child: child!,
                    )
                  : null,
              home: page,
            ),
    );
    if (downloadFirst) {
      await harness.waitText('Download missing model files');
      if (whilePreparing != null) harness.prepareGate = Completer<void>();
      await tester.tap(find.text('Download missing model files'));
      if (whilePreparing != null) {
        final ready = await whilePreparing(harness);
        harness.prepareGate!.complete();
        if (!ready) return harness;
      }
    }
    await harness.waitText(
      until ??
          (locale == null
              ? 'Model ready.'
              : lookupAppLocalizations(locale).readerReady),
    );
    return harness;
  }

  Future<void> tick() async {
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 10)),
    );
    await tester.pump();
  }

  // A wait ends as soon as it is met. A busy host may need far longer than a
  // free one for the files and isolates of a read or of a model's preparation.
  static const _waitTicks = 1500;

  Future<void> waitFor(String event, {int count = 1}) async {
    for (
      var i = 0;
      i < _waitTicks && events.where((e) => e == event).length < count;
      i++
    ) {
      await tick();
    }
    expect(
      events.where((e) => e == event).length,
      greaterThanOrEqualTo(count),
      reason:
          '$events / ${find.byKey(const Key('error')).evaluate().map((e) => (e.widget as Text).data).toList()}',
    );
  }

  Future<void> waitText(String text) async {
    for (var i = 0; i < _waitTicks && find.text(text).evaluate().isEmpty; i++) {
      await tick();
    }
    expect(find.text(text), findsOneWidget);
  }

  Future<void> tap(String text) async {
    await tester.ensureVisible(find.text(text));
    await tester.tap(find.text(text));
    await tester.pump();
  }

  Future<void> waitButton(String text) async {
    for (var i = 0; i < 150; i++) {
      final finder = find.widgetWithText(TextButton, text);
      if (finder.evaluate().isNotEmpty &&
          tester.widget<TextButton>(finder).onPressed != null) {
        return;
      }
      await tick();
    }
    fail('$text did not become available');
  }

  Future<void> waitSpeakReady() async {
    // Completing a read includes real temporary-file and isolate cleanup;
    // allow a busy host time to finish it while still requiring readiness.
    for (var i = 0; i < 500; i++) {
      final button = find.widgetWithText(FilledButton, 'Speak');
      if (button.evaluate().isNotEmpty &&
          tester.widget<FilledButton>(button).onPressed != null)
        return;
      await tick();
    }
    fail('Speak did not become available');
  }

  /// The line marked as spoken now, or null.
  String? get spoken {
    final marked = find.byKey(const Key('active_spoken_text'));
    if (marked.evaluate().isEmpty) return null;
    final span = tester.widget<SelectableText>(marked).textSpan!;
    return (span.children![1] as TextSpan).text!.trim();
  }

  Future<void> waitSpoken(String line) async {
    for (var i = 0; i < _waitTicks && spoken != line; i++) {
      await tick();
    }
    expect(spoken, line);
  }

  /// A book whose first chapter has two lines, which one read speaks.
  Future<void> openTwoLineChapter() async {
    await tester.tap(find.byTooltip('Open EPUB'));
    await tester.pumpAndSettle();
    expect(find.text('24 characters in this chapter'), findsOneWidget);
    await tester.ensureVisible(find.byKey(const Key('chapter')));
    await tester.pumpAndSettle();
  }

  Future<void> openContinuousBook() async {
    await tester.tap(find.byTooltip('Open EPUB'));
    await tester.pumpAndSettle();
    await tap('Read to end of book');
    await tester.pumpAndSettle();
    expect(find.text('24 characters from this chapter'), findsOneWidget);
    await tester.ensureVisible(find.byKey(const Key('chapter')));
    await tester.pumpAndSettle();
  }

  Future<void> speak() async {
    await tap('Speak');
  }

  Future<void> close() async {
    await tester.pumpWidget(const SizedBox());
    for (var i = 0; i < 10; i++) {
      await tick();
    }
    inbox.close();
    await tester.runAsync(() async {
      for (var i = 0; i < 50; i++) {
        try {
          await root.delete(recursive: true);
          return;
        } on FileSystemException {
          await Future<void>.delayed(const Duration(milliseconds: 20));
        }
      }
      await root.delete(recursive: true);
    });
  }
}

void Function(SendPort) makeFakeControl(
  SendPort eventPort,
  bool holdClose,
  bool failClose,
  bool holdPause,
  bool holdStop,
) {
  return (SendPort parent) {
    final commands = ReceivePort();
    SendPort? closeReply;
    eventPort.send({'kind': 'control', 'port': commands.sendPort});
    parent.send({'port': commands.sendPort, 'audio': 1, 'token': 1});
    commands.listen((dynamic raw) {
      final command = raw as Map;
      if (command['releaseClose'] == true) {
        closeReply?.send(null);
        commands.close();
        return;
      }
      final op = command['op'] as String;
      eventPort.send(op);
      final reply = command['reply'] as SendPort;
      if (op == 'stop' && holdStop) {
        eventPort.send({'kind': 'stopReply', 'port': reply});
      } else if (op == 'pause' && holdPause) {
        eventPort.send({'kind': 'pauseReply', 'port': reply});
      } else if (op == 'close' && holdClose) {
        closeReply = reply;
      } else {
        reply.send(op == 'close' && failClose ? 'planted close failure' : null);
        if (op == 'close') commands.close();
      }
    });
  };
}

void Function(Map<String, Object?>) makeFakeRender(SendPort eventPort) {
  return (Map<String, Object?> request) {
    final commands = ReceivePort();
    final parent = request['port'] as SendPort;
    eventPort.send({
      'kind': 'render_request',
      'load': request['load'],
      'render': request['render'],
      'options': request['options'],
      'text': request['text'],
      'cancellable': request['cancellable'],
      'followEvidence': request['followEvidence'],
      'playbackPrebufferMs': request['playbackPrebufferMs'],
    });
    eventPort.send({'kind': 'worker', 'port': commands.sendPort});
    commands.listen((dynamic command) {
      // A map is a worker message the test composed: forward it as it is.
      if (command is Map) {
        parent.send(command);
        return;
      }
      switch (command) {
        case 'start_follow':
          parent.send({
            'followChunk': {
              'chunk': 0,
              'text': 'First words',
              'start': 0,
              'speechEnd': 4,
              'end': 5,
              'rate': 10,
            },
          });
          parent.send({
            'followChunk': {
              'chunk': 1,
              'text': 'Second words',
              'start': 5,
              'speechEnd': 9,
              'end': 10,
              'rate': 10,
            },
          });
          parent.send({'audioReady': true, 'rate': 10});
          parent.send({'audioHandedOff': true, 'rate': 10});
        case 'adaptive-first':
        case 'adaptive-gap':
        case 'adaptive-stale-second':
        case 'adaptive-second':
          final head = command == 'adaptive-first'
              ? 2
              : (command == 'adaptive-gap' ? 5 : 6);
          parent.send({
            'adaptiveReadId': request['adaptiveReadId'],
            'adaptivePresentation': {
              'observedAtUs':
                  developer.Timeline.now -
                  (command == 'adaptive-stale-second' ? 2000000 : 0),
              'head': head,
              'submitted': 10,
              'rate': 10,
            },
          });
        case 'adaptive-safe-failure':
          parent.send({'adaptiveSafe': true});
          parent.send({'error': 'safe pre-allocation refusal'});
          commands.close();
        case 'adaptive-death':
          parent.send(null);
          commands.close();
        case 'adaptive-unsafe':
          parent.send({'adaptiveUnsafe': true});
          parent.send({'error': 'unsafe adaptive cleanup'});
          commands.close();
        case 'adaptive-failure':
          parent.send({
            'adaptiveFailure': 'planted adaptive output failure',
            'adaptiveReadId': request['adaptiveReadId'],
          });
        case 'adaptive-combined-terminal':
          parent.send({'adaptiveSafe': true});
          parent.send({
            'error': 'planted adaptive output failure; additionally: planted adaptive monitor failure',
          });
          Future<void>.delayed(const Duration(milliseconds: 25), () {
            parent.send({
              'adaptiveFailure': 'planted adaptive monitor failure',
              'adaptiveReadId': request['adaptiveReadId'],
            });
            commands.close();
          });
        case 'adaptive-failure-second':
          parent.send({
            'adaptiveFailure': 'planted adaptive monitor failure',
            'adaptiveReadId': request['adaptiveReadId'],
          });
        case 'adaptive-safe-done':
          parent.send({'adaptiveSafe': true});
          parent.send({
            'done': true,
            'token': '0123456789abcdef0123456789abcdef',
          });
          commands.close();
        case 'adaptive-safe-stopped':
          parent.send({'adaptiveSafe': true});
          parent.send({'stopped': true});
          commands.close();
        case 'adaptive-metrics':
          parent.send({
            'adaptiveMetrics': {
              'rate': 420000,
              'stale': false,
              'pending': 23040,
            },
            'adaptiveReadId': request['adaptiveReadId'],
          });
        case 'adaptive-id':
          parent.send({'adaptiveId': 42});
        case 'adaptive-detach':
          final ack = ReceivePort();
          parent.send({
            'adaptiveDetach': 42,
            'adaptiveReadId': request['adaptiveReadId'],
            'ack': ack.sendPort,
          });
          ack.first.then((_) {
            eventPort.send('adaptive-detached');
            ack.close();
          });
        case 'direct-future':
          parent.send({
            'adaptiveFirstHandoffDirect': true,
            'adaptiveReadId': request['adaptiveReadId'],
            'monoUs': developer.Timeline.now + 60000000,
          });
        case 'direct-old':
          parent.send({
            'adaptiveFirstHandoffDirect': true,
            'adaptiveReadId': -1,
            'monoUs': developer.Timeline.now,
          });
        case 'direct-handoff':
          parent.send({
            'adaptiveFirstHandoffDirect': true,
            'adaptiveReadId': request['adaptiveReadId'],
            'monoUs': developer.Timeline.now,
          });
        case 'delayed-relay':
          parent.send({'audioHandedOff': true});
        case 'audio':
          parent.send({'audioReady': true});
        case 'bufferedAudio':
          parent.send({'audioReady': true, 'buffered': true});
        case 'stopped':
          if (request['adaptiveTrial'] == true)
            parent.send({'adaptiveSafe': true});
          parent.send({'stopped': true});
          commands.close();
        case 'done':
          parent.send({
            'done': true,
            'token': '0123456789abcdef0123456789abcdef',
          });
          commands.close();
        case 'unsupported':
          parent.send({'error': 'cancellation unsupported'});
          commands.close();
      }
    });
  };
}

void Function(Map<String, Object?>) makeFollowMonitor(
  SendPort eventPort, {
  bool handoff = false,
}) {
  return (request) {
    final commands = ReceivePort();
    var sequence = 0;
    eventPort.send({'kind': 'followMonitor', 'port': commands.sendPort});
    commands.listen((dynamic head) {
      (request['port'] as SendPort).send({
        'readId': request['readId'],
        'sequence': ++sequence,
        'observedAtUs': Timeline.now,
        if (handoff) ...{
          'handoffRate': 10,
          'handoffValid': head is int,
          if (head is int) 'handedOff': head,
        } else ...{
          'presentationRate': 10,
          if (head is! Map) 'presentationValid': head is int,
          if (head is int) 'presented': head,
          if (head is int) 'submitted': head <= 5 ? 5 : 10,
          if (head is Map) 'presentationRecovery': head,
        },
      });
    });
  };
}

void Function(Map<String, Object?>) makePendingRender(
  SendPort eventPort, {
  bool replayTesting = false,
  bool anchoring = false,
}) {
  return (request) {
    final commands = ReceivePort();
    final parent = request['port'] as SendPort;
    // An anchoring read sends its request once it is narrated, below.
    if (!anchoring) {
      eventPort.send({
        'kind': 'render_request',
        'render': request['render'],
        'text': request['text'],
        'silent': request['silent'],
      });
    }
    eventPort.send({'kind': 'worker', 'port': commands.sendPort});
    commands.listen((dynamic command) async {
      if (command is String && command.startsWith('done')) {
        final pending =
            await SavedReads(Directory(request['library'] as String)).begin(
              text: request['text'] as String,
              options: replayTesting || anchoring
                  ? Map<String, Object?>.from(request['options'] as Map)
                  : {},
            );
        if (anchoring) {
          // The worker's own step, then the engine's part: a read with no
          // narrator given writes the one it sets (`done:<narrator>`).
          final render = await narratedRender(request, pending);
          final out = (render['render'] as Map)['anchor_out'];
          if (out is String && command.length > 5) {
            await File(out).writeAsString(command.substring(5));
          }
          eventPort.send({
            'kind': 'render_request',
            'render': render,
            'options': request['options'],
            'text': request['text'],
            'anchorClip': request['anchorClip'],
          });
        }
        pending.append(Pcm(Float32List.fromList([0.1, -0.1]), 24000));
        if (replayTesting) parent.send({'adaptiveSafe': true});
        parent.send({'done': true, 'token': pending.finish()});
      } else if (command == 'kept-notice') {
        // Playback stopped short after a move; the read is kept (#1397).
        final pending = await SavedReads(
          Directory(request['library'] as String),
        ).begin(text: request['text'] as String, options: {});
        pending.append(Pcm(Float32List.fromList([0.1, -0.1]), 24000));
        parent.send({
          'done': true,
          'token': pending.finish(),
          'notice': readEndedShortNotice,
        });
      } else if (command == 'live-failed') {
        // As the worker reports a feeder failure after a move (#1397).
        parent.send({
          'error': '${const LivePlaybackFailed('Audio output stalled.')}',
        });
      } else if (command == 'unsupported') {
        parent.send({'error': 'planted failure'});
      } else if (command is String && command.startsWith('interrupt:')) {
        // As PlaybackSession reports a coordinator interruption (#1082).
        parent.send({
          'error':
              'Bad state: Android audio was interrupted (${command.substring(10)}).',
        });
      } else {
        parent.send({'stopped': true});
      }
      commands.close();
    });
  };
}

class _PlayerAudio implements CompletedReadAudio {
  final positionEvents = StreamController<Duration>.broadcast(sync: true);
  final completionEvents = StreamController<void>.broadcast(sync: true);
  final calls = <Object>[];
  bool failDispose = false;

  @override
  Stream<Duration> get positions => positionEvents.stream;
  @override
  Stream<void> get completions => completionEvents.stream;
  @override
  Future<Duration?> position() async => null;
  @override
  Future<Duration?> open(String path) async {
    calls.add(path);
    return const Duration(seconds: 60);
  }

  @override
  Future<void> resume() async => calls.add('resume');
  @override
  Future<void> pause() async => calls.add('pause');
  @override
  Future<void> seek(Duration position) async => calls.add(position);
  @override
  Future<void> dispose() async {
    calls.add('dispose');
    if (failDispose) throw StateError('planted');
  }
}

/// The feeder isolate's side of a live read (#1397): answers where playback
/// is, and takes moves, clamped to what is ready.
class _FakeLiveFeeder {
  _FakeLiveFeeder(this.rate) {
    port.listen((message) {
      if (message is! Map) return;
      if (message['where'] case final SendPort reply) {
        if (silent) return;
        reply.send({
          'sample': sample,
          'limit': limit,
          'ended': ended,
          'rate': rate,
        });
      } else if (message['move'] case final int target) {
        final reply = message['reply'] as SendPort;
        moves.add(target);
        if (refuse) {
          reply.send({'refused': true});
          return;
        }
        sample = target.clamp(0, limit);
        reply.send({
          'sample': sample,
          'outputFrames': outputFrames,
          'ended': ended,
          'generated': limit,
        });
      }
    });
  }

  final int rate;
  final port = ReceivePort();
  final moves = <int>[];
  int sample = 0, limit = 0, outputFrames = 0;
  bool ended = false, refuse = false;

  /// Leaves position questions unanswered, so one is open when the read
  /// ends.
  bool silent = false;
}

/// A read worker that runs the app's own read code against the shared
/// stand-in output at [address] and a slow engine (#1397).
void Function(Map<String, Object?>) realLiveRender(
  int address, {
  required int pieces,
  required int pieceMs,
}) => (request) async {
  final session = SharedEngineSession(SlowApi(address, pieces, pieceMs));
  try {
    await renderWithSession(
      request,
      session,
      attachAudio: attachShared(address),
    );
  } finally {
    await session.close();
  }
};
