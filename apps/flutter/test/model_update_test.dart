import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:ggtts_app/main.dart' show cachedModelNeeds;
import 'package:ggtts_app/pinned_voices.dart';
import 'package:ggtts_app/read_timing_view.dart';
import 'package:ggtts_app/saved_reads_page.dart';
import 'package:ggtts_app/settings_page.dart';

import 'read_control_integration_test.dart' show Harness;
import 'support/model_update.dart';
import 'support/played_files.dart';
import 'support/reader_language.dart'
    show languageControl, openLanguages, press, settle, textOf;
import 'support/reader_menu.dart';

// The app after an update whose catalogue gives the name `hk-cantonese-1.7b` to
// a newer release (#1428), on what the app before the update left.

final _offer = find.byKey(const Key('model_update'));
final _update = find.byKey(const Key('model_update_button'));
final _download = find.byKey(const Key('confirm_model_download_button'));

/// The question before the chosen model is downloaded.
Future<void> _asked(Harness harness) async {
  await _until(
    harness,
    () => _download.evaluate().isNotEmpty,
    'the download is not asked about',
  );
  await harness.tester.pumpAndSettle();
}

Future<void> _openSettings(Harness harness) async {
  final open = find.byTooltip('Settings').first;
  await harness.tester.ensureVisible(open);
  await harness.tester.tap(open);
  await harness.tester.pumpAndSettle();
  expect(find.byType(SettingsPage), findsOneWidget);
}

Future<void> _choose(Harness harness, String card) async {
  await _openSettings(harness);
  final tester = harness.tester;
  // The 1.7B is one card. Another version of it is under that card.
  final version = switch (card) {
    older => 'v0.0.5',
    'published' when _selected(tester) == older => 'v0.0.6',
    _ => null,
  };
  if (version == null || ![older, 'published'].contains(_selected(tester))) {
    await press(
      tester,
      find.byKey(Key('model_source_${card == older ? 'published' : card}')),
    );
    await tester.pumpAndSettle();
  }
  if (version != null) {
    await press(tester, find.text('Version and size'));
    await tester.pumpAndSettle();
    await press(tester, find.byKey(Key('model_version_$version')));
    await tester.pumpAndSettle();
  }
  await applySettings(harness.tester);
  await _settingsClosed(harness);
}

Future<void> _pressUpdate(Harness harness) async {
  await press(harness.tester, _update);
  await _settingsClosed(harness);
}

/// The status line turns while a model loads, so nothing settles.
Future<void> _settingsClosed(Harness harness) async {
  await _until(
    harness,
    () => find.byType(SettingsPage).evaluate().isEmpty,
    'Settings stays open',
  );
}

String? _selected(WidgetTester tester) {
  for (final widget in tester.widgetList<Semantics>(find.byType(Semantics))) {
    final key = widget.key;
    if (key is ValueKey<String> &&
        key.value.startsWith('model_source_') &&
        widget.properties.selected == true) {
      final card = key.value.substring('model_source_'.length);
      // The row that changes the version names the one in use.
      final old = find.descendant(
        of: find.byKey(const Key('model_versions')),
        matching: find.textContaining('v0.0.5 · '),
      );
      return card == 'published' && old.evaluate().isNotEmpty ? older : card;
    }
  }
  return null;
}

Future<void> _until(Harness harness, bool Function() done, String what) async {
  for (var i = 0; i < 1500 && !done(); i++) {
    await harness.tick();
    await harness.tester.pump(const Duration(milliseconds: 20));
  }
  expect(
    done(),
    isTrue,
    reason:
        '$what; error: ${textOf(harness.tester, 'error')?.data}; '
        'state: ${textOf(harness.tester, 'model_state')?.data}',
  );
}

Future<void> _ready(Harness harness, StandIn talker, List<StandIn> loaded) =>
    _until(
      harness,
      () =>
          loaded.isNotEmpty &&
          identical(loaded.last, talker) &&
          find.text('Model ready.').evaluate().isNotEmpty,
      '${talker.filename} is not loaded',
    );

Future<List<String>> _languages(Harness harness) async {
  final tester = harness.tester;
  await openLanguages(tester);
  final codes = <String>[];
  for (final item in tester.widgetList<DropdownMenuItem<String>>(
    find.byType(DropdownMenuItem<String>),
  )) {
    final value = item.value;
    if (item.enabled && value != null && !codes.contains(value)) {
      codes.add(value);
    }
  }
  Navigator.of(tester.element(find.byKey(languageControl))).pop();
  await tester.pumpAndSettle();
  return codes;
}

/// Whether the reader's voice menu has [name].
Future<bool> _hasVoice(Harness harness, String name) async {
  final tester = harness.tester;
  await settle(harness);
  await press(tester, find.byKey(const Key('voice')));
  await tester.pumpAndSettle();
  final found = find.text(name).evaluate().isNotEmpty;
  await tester.tapAt(Offset.zero);
  await tester.pumpAndSettle();
  return found;
}

/// Completed after [time] of the clock on the wall.
Completer<void> _heldFor(Duration time) {
  final held = Completer<void>();
  Zone.root.run(() => Timer(time, held.complete));
  return held;
}

void main() {
  test('the size of a download is that of the files the engine misses', () {
    const from = 'and offline mode does not download it from';
    String missing(StandIn file) =>
        '${file.role} ${file.filename} is not in the cache (/c) $from '
        'https://example.com/${file.filename}';
    final models = updatedCatalog();
    // The codec is there already, so it is not counted.
    expect(
      cachedModelNeeds(
        StateError(
          'ggtts error -3: $older is in the cache and can be loaded now; '
          '$plain needs a download: ${missing(talker6)} (downloading is off: '
          'set load.offline to false to allow it)',
        ),
        models,
      ),
      (talker6.bytes.length, true),
    );
    expect(
      cachedModelNeeds(
        StateError('${missing(talker6)}; ${missing(codec)}'),
        models,
      ),
      (talker6.bytes.length + codec.bytes.length, false),
    );
    // A file the catalogue does not have has no size, so none is claimed.
    expect(
      cachedModelNeeds(
        StateError(missing(StandIn('talker', 'other.gguf'))),
        models,
      ),
      (null, false),
    );
  });

  testWidgets('the phone in these tests is one the app before the update '
      'reads on', (tester) async {
    final phone = Phone()
      ..earlier = true
      ..install(talker5);
    final harness = await phone.start(tester);
    expect(phone.at((await readOnce(harness))['model']), talker5);
    expect(phone.looked, isEmpty);
    expect(phone.fetched, isEmpty);
    await phone.close();
  });

  group('an updated phone', () {
    for (final (what, stored, talker, id) in [
      ('nothing stored', <String, Object?>{}, talker5, plain),
      ('the name stored', {'model': plain}, talker5, plain),
      ('the 8-bit name stored', {'model': '$plain-q8'}, talker5q8, '$plain-q8'),
    ]) {
      testWidgets('with only the older files and $what reads without a '
          'network, also after a restart', (tester) async {
        final phone = Phone()..install(talker, id: id);
        phone.settings = {
          'load': {...phone.settings['load'] as Map, ...stored},
        };
        final before = jsonEncode(phone.settings);
        var harness = await phone.start(tester);
        for (var start = 0; start < 2; start++) {
          expect(phone.loaded, [for (var i = 0; i <= start; i++) talker]);
          final load = await readOnce(harness);
          expect(phone.at(load['model']), talker);
          expect(phone.at(load['codec_litert']), export);
          expect(find.textContaining('v0.0.5'), findsOneWidget);
          expect(await _languages(harness), hasLength(10));
          expect(await _languages(harness), isNot(contains('cmn')));
          if (start == 0) harness = await phone.restart(tester);
        }
        expect(phone.fetched, isEmpty);
        expect(phone.looked, isEmpty, reason: 'no need to search the folder');
        expect(phone.configured.every((load) => load['offline'] == true), true);
        // What the person stored is theirs.
        expect(jsonEncode(harness.settings.value), before);
        await phone.close();
      });
    }

    testWidgets("keeps the voice of Android's text-to-speech", (tester) async {
      final phone = Phone()..install(talker5);
      await phone.start(tester);
      expect(phone.voices, hasLength(1));
      final load = phone.voices.single['load'] as Map;
      expect(load['model'], '${phone.uri(talker5)}');
      expect(load['codec'], '${phone.uri(codec)}');
      await phone.close();
    });

    testWidgets('is offered the update once in Settings, with its size, and '
        'nothing is downloaded unasked', (tester) async {
      final phone = Phone()..install(talker5);
      final harness = await phone.start(tester);
      expect(_offer, findsNothing);
      await _openSettings(harness);
      expect(_offer, findsOneWidget);
      expect(find.text('v0.0.6 adds Mandarin. 0.00 GB.'), findsOneWidget);
      expect(_selected(tester), older);
      // Saving without a choice changes nothing.
      await applySettings(tester);
      await tester.pumpAndSettle();
      await settle(harness);
      expect(phone.loaded, [talker5]);
      expect(phone.fetched, isEmpty);
      await phone.close();
    });

    testWidgets(
      'takes the update: only the talker is fetched, and the old file stays',
      (tester) async {
        final phone = Phone()
          ..install(talker5)
          ..serve([talker6]);
        var harness = await phone.start(tester);
        await _openSettings(harness);
        await _pressUpdate(harness);
        await _ready(harness, talker6, phone.loaded);
        expect(phone.fetched, [talker6.filename]);
        expect(phone.has(talker5), isTrue);
        expect(
          find.textContaining('v0.0.6\n4-bit · Multilingual'),
          findsOneWidget,
        );
        expect(await _languages(harness), contains('cmn'));
        expect(
          (phone.voices.last['load'] as Map)['model'],
          '${phone.uri(talker6)}',
        );
        final load = await readOnce(harness);
        expect(phone.at(load['model']), talker6);
        expect(phone.at(load['codec_litert']), export);
        harness = await phone.restart(tester);
        expect(phone.loaded.last, talker6);
        await _openSettings(harness);
        expect(_offer, findsNothing);
        expect(_selected(tester), 'published');
        expect(phone.fetched, [talker6.filename]);
        await phone.close();
      },
    );

    for (final (what, begin, end)
        in <
          (
            String,
            void Function(Phone phone),
            Future<void> Function(Harness harness, Phone phone)?,
          )
        >[
          ('fails', (_) {}, null),
          (
            'runs out of space',
            (phone) => phone
              ..serve([talker6])
              ..freeBytes = 3,
            null,
          ),
          (
            'cannot be loaded',
            (phone) => phone
              ..serve([talker6])
              ..broken.add(talker6),
            null,
          ),
          (
            'is stopped',
            (phone) => phone
              ..serve([talker6])
              ..holdDownload = Completer<void>(),
            (harness, phone) async {
              await _until(
                harness,
                () => phone.fetched.isNotEmpty,
                'nothing is fetched',
              );
              await press(
                harness.tester,
                find.byKey(const Key('stop_preparation')),
              );
              phone.holdDownload!.complete();
            },
          ),
        ]) {
      testWidgets('an update that $what leaves the old model in use, also '
          'after a restart', (tester) async {
        final phone = Phone()..install(talker5);
        begin(phone);
        var harness = await phone.start(tester);
        await _openSettings(harness);
        await _pressUpdate(harness);
        await end?.call(harness, phone);
        await _until(
          harness,
          () => phone.loaded.length == 2,
          'the old model is not loaded again',
        );
        await harness.waitSpeakReady();
        expect(phone.loaded.last, talker5);
        expect(
          find.text(
            'The model was not updated. Your current model is still in use.',
          ),
          findsOneWidget,
        );
        if (end == null) {
          expect(textOf(tester, 'error')?.data, isNotNull);
        } else {
          expect(find.byKey(const Key('error')), findsNothing);
        }
        expect(phone.at((await readOnce(harness))['model']), talker5);
        expect(find.textContaining('v0.0.5\n4-bit'), findsOneWidget);
        expect(find.textContaining('v0.0.6'), findsNothing);
        for (final voice in phone.voices) {
          expect((voice['load'] as Map)['model'], '${phone.uri(talker5)}');
        }
        harness = await phone.restart(tester);
        expect(phone.loaded.last, talker5);
        expect(phone.at((await readOnce(harness))['model']), talker5);
        await _openSettings(harness);
        expect(_offer, findsOneWidget);
        await phone.close();
      });
    }

    testWidgets('an update that is already in the folder downloads nothing', (
      tester,
    ) async {
      final phone = Phone()
        ..install(talker5)
        ..put([talker6]);
      final harness = await phone.start(tester);
      // It is not swapped in because it is there.
      expect(phone.loaded, [talker5]);
      await _openSettings(harness);
      await _pressUpdate(harness);
      await _ready(harness, talker6, phone.loaded);
      expect(phone.fetched, isEmpty);
      await phone.close();
    });

    testWidgets('chooses between the two, and either can be removed', (
      tester,
    ) async {
      final phone = Phone()
        ..install(talker5)
        ..put([talker6]);
      var harness = await phone.start(tester);
      await _openSettings(harness);
      await _pressUpdate(harness);
      await _ready(harness, talker6, phone.loaded);
      // Back to the older one, by its own name.
      await _choose(harness, older);
      await _ready(harness, talker5, phone.loaded);
      harness = await phone.restart(tester);
      expect(phone.loaded.last, talker5);
      await _openSettings(harness);
      expect(_selected(tester), older);
      expect(_offer, findsNothing, reason: 'the newer one is installed');
      Navigator.of(tester.element(find.byType(SettingsPage))).pop();
      await tester.pumpAndSettle();
      // And to the newer one again.
      await _choose(harness, 'published');
      await _ready(harness, talker6, phone.loaded);
      // Without the older file nothing changes.
      phone.delete(talker5);
      harness = await phone.restart(tester);
      expect(phone.loaded.last, talker6);
      // Without the newer one the older reads.
      phone
        ..put([talker5])
        ..delete(talker6);
      harness = await phone.restart(tester);
      expect(phone.loaded.last, talker5);
      expect(phone.fetched, isEmpty);
      await phone.close();
    });

    testWidgets('choosing the newer model without its file asks before the '
        'download, and stopping keeps the old one', (tester) async {
      final phone = Phone()
        ..install(talker5)
        ..serve([talker6])
        ..holdDownload = Completer<void>();
      var harness = await phone.start(tester);
      await _choose(harness, 'published');
      await _asked(harness);
      expect(phone.fetched, isEmpty);
      await press(tester, _download);
      await _until(harness, () => phone.fetched.isNotEmpty, 'not fetched');
      await press(tester, find.byKey(const Key('stop_preparation')));
      phone.holdDownload!.complete();
      phone.holdDownload = null;
      await harness.waitText(
        'The model was not updated. Your current model is still in use.',
      );
      expect(phone.loaded, [talker5, talker5]);
      // Not now goes on with the old one, and so does the next start.
      await _choose(harness, 'published');
      await _asked(harness);
      await press(tester, find.text('Not now'));
      await _until(harness, () => phone.loaded.length == 3, 'not reloaded');
      await harness.waitSpeakReady();
      expect(phone.loaded.last, talker5);
      expect(phone.fetched, hasLength(1));
      harness = await phone.restart(tester);
      expect(phone.loaded.last, talker5);
      await phone.close();
    });

    testWidgets('an update fetches no faster decoder where the phone has '
        'none, so it is the size the offer states', (tester) async {
      final phone = Phone()
        ..install(talker5, decoder: false)
        ..serve([talker6, export]);
      final harness = await phone.start(tester);
      await _openSettings(harness);
      await _pressUpdate(harness);
      await _ready(harness, talker6, phone.loaded);
      expect(phone.fetched, [talker6.filename]);
      await phone.close();
    });

    testWidgets('that read with another model is asked before the newer one '
        'is downloaded, never given the older silently', (tester) async {
      final phone = Phone()
        ..install(talker5)
        ..serve([talker6])
        ..install(talkerSmall, id: 'hk-cantonese-0.6b', decoder: false);
      var harness = await phone.start(tester);
      expect(phone.loaded.last, talker5);
      await _choose(harness, 'compact');
      await _ready(harness, talkerSmall, phone.loaded);
      final loads = phone.loaded.length;
      await _choose(harness, 'published');
      await _asked(harness);
      expect(phone.loaded, hasLength(loads));
      expect(phone.fetched, isEmpty);
      // A no keeps the model that was in use (#1563), also for the next start.
      await press(tester, find.text('Not now'));
      await _ready(harness, talkerSmall, phone.loaded);
      expect(phone.fetched, isEmpty);
      harness = await phone.restart(tester);
      expect(phone.loaded.last, talkerSmall);
      // And with a yes, it is downloaded and stays.
      await _choose(harness, 'published');
      await _asked(harness);
      await press(tester, _download);
      await _ready(harness, talker6, phone.loaded);
      expect(phone.fetched, [talker6.filename]);
      harness = await phone.restart(tester);
      expect(phone.loaded.last, talker6);
      await phone.close();
    });

    testWidgets('with the older files in the folder but not noted keeps the '
        'model in use after Not now', (tester) async {
      final phone = Phone()
        ..put([talker5])
        ..install(talkerSmall, id: 'hk-cantonese-0.6b', decoder: false);
      phone.settings = {
        'load': {
          ...phone.settings['load'] as Map,
          'model': 'hk-cantonese-0.6b',
        },
      };
      final harness = await phone.start(tester);
      expect(phone.loaded, [talkerSmall]);
      await _choose(harness, 'published');
      await _asked(harness);
      await press(tester, find.text('Not now'));
      await _ready(harness, talkerSmall, phone.loaded);
      expect(phone.loaded, isNot(contains(talker5)));
      expect(phone.fetched, isEmpty);
      await phone.close();
    });

    testWidgets('with an older one it never loaded goes back to that when the '
        'chosen download fails', (tester) async {
      // No record of the older one: only its files say that it is there.
      final phone = Phone()
        ..install(talker5)
        ..install(talkerSmall, id: 'hk-cantonese-0.6b', decoder: false);
      phone.settings = {
        'load': {
          ...phone.settings['load'] as Map,
          'model': 'hk-cantonese-0.6b',
        },
      };
      final harness = await phone.start(tester);
      expect(phone.loaded, [talkerSmall]);
      await _choose(harness, 'published');
      await _asked(harness);
      await press(tester, _download);
      await harness.waitText(
        'The model was not updated. Your current model is still in use.',
      );
      expect(phone.loaded, [talkerSmall, talker5]);
      await _openSettings(harness);
      expect(_offer, findsOneWidget);
      await phone.close();
    });

    testWidgets("with a codec of the person's own goes on with the older "
        "talker in the app's cache", (tester) async {
      final phone = Phone()..engineCache.add(talker5);
      phone.settings = {
        'load': {
          ...phone.settings['load'] as Map,
          'codec': phone.own('mine.gguf'),
        },
      };
      final before = jsonEncode(phone.settings);
      var harness = await phone.start(tester);
      for (var start = 0; start < 2; start++) {
        final load = await readOnce(harness);
        expect(load['model'], older);
        expect(phone.isOwn(load['codec']), isTrue);
        if (start == 0) harness = await phone.restart(tester);
      }
      expect(phone.loaded, [talker5, talker5]);
      expect(jsonEncode(harness.settings.value), before);
      await phone.close();
    });

    testWidgets('that took the update keeps it after a try with a codec of '
        "the person's own", (tester) async {
      final phone = Phone()
        ..install(talker5)
        ..put([talker6])
        ..engineCache.add(talker5);
      var harness = await phone.start(tester);
      await _openSettings(harness);
      await _pressUpdate(harness);
      await _ready(harness, talker6, phone.loaded);
      await phone.close();
      final without = jsonDecode(jsonEncode(phone.settings)) as Map;
      phone.settings = {
        ...phone.settings,
        'load': {
          ...phone.settings['load'] as Map,
          'codec': phone.own('mine.gguf'),
        },
      };
      harness = await phone.start(tester);
      expect(phone.loaded.last, talker5, reason: "all the app's cache has");
      await phone.close();
      phone.settings = without.cast();
      harness = await phone.start(tester);
      expect(phone.loaded.last, talker6);
      expect(phone.fetched, isEmpty);
      await phone.close();
    });

    testWidgets('Optimize and the faster decoder do not fetch the newer '
        'talker', (tester) async {
      final phone = Phone()
        ..install(talker5, decoder: false)
        ..serve([export, talker6]);
      final harness = await phone.start(tester);
      await press(tester, find.text('Optimize for this device'));
      await _until(
        harness,
        () => phone.fetched.isNotEmpty && phone.loaded.length == 2,
        'the decoder is not fetched',
      );
      await harness.waitSpeakReady();
      expect(phone.fetched, [export.filename]);
      expect(phone.loaded.last, talker5);
      await phone.close();
    });

    testWidgets('a phone set up again reads with the older files it finds, '
        'and one with neither gets the newer', (tester) async {
      final found = Phone()..put([talker5, codec, export]);
      var harness = await found.start(tester, until: 'Use existing folder');
      await press(tester, find.text('Use existing folder'));
      await _ready(harness, talker5, found.loaded);
      expect(found.fetched, isEmpty);
      await found.close();

      final empty = Phone()..serve([talker6, codec, export]);
      harness = await empty.start(tester, until: 'Download model');
      await press(tester, find.text('Download model'));
      await _ready(harness, talker6, empty.loaded);
      expect(empty.fetched, [
        talker6.filename,
        codec.filename,
        export.filename,
      ]);
      await empty.close();
    });

    testWidgets('Android’s folder without the older file says so, and a new '
        'download is the newer release', (tester) async {
      final phone = Phone()
        ..install(talker5)
        ..serve([talker6]);
      var harness = await phone.start(tester);
      await phone.close();
      phone.delete(talker5);
      harness = await phone.start(tester, until: 'Download model again');
      expect(phone.fetched, isEmpty);
      await press(tester, find.text('Download model again'));
      await _ready(harness, talker6, phone.loaded);
      expect(phone.fetched, [talker6.filename]);
      await phone.close();
    });
  });

  group('an updated phone, further', () {
    testWidgets('waits for what it knows of the older model before it '
        'chooses', (tester) async {
      for (final late in ['nothing', 'the catalogue', "the reader's choices"]) {
        final phone = Phone()..install(talker5);
        await phone.start(tester);
        phone.put([talker6]);
        await phone.close();
        // Both are in the folder, and which one goes on is a stored choice.
        final hold = _heldFor(const Duration(milliseconds: 200));
        if (late == 'the catalogue') phone.holdCatalog = hold;
        if (late == "the reader's choices") phone.holdUi = hold;
        await phone.start(tester);
        expect(phone.loaded, [talker5, talker5], reason: 'late: $late');
        await phone.close();
      }
    });

    testWidgets('an installation with the older talker but no codec yet goes '
        'on with it', (tester) async {
      final phone = Phone()
        ..install(talker5)
        ..serve([codec, talker6]);
      phone.delete(codec);
      final stored = phone.inventory;
      for (final row in stored['installs'] as List) {
        ((row as Map)['files'] as List).removeWhere(
          (file) => (file as Map)['role'] == 'codec',
        );
      }
      phone.store.file.writeAsStringSync(jsonEncode(stored));
      final harness = await phone.start(
        tester,
        until: 'Download missing model files',
      );
      expect(find.textContaining('v0.0.5'), findsOneWidget);
      await press(tester, find.text('Download missing model files'));
      await _ready(harness, talker5, phone.loaded);
      expect(phone.fetched, [codec.filename]);
      await phone.close();
    });

    testWidgets('with neither model, choosing the newer one downloads all its '
        'files', (tester) async {
      final phone = Phone()..serve([talker6, codec, export]);
      phone.install(talkerSmall, id: 'hk-cantonese-0.6b', decoder: false);
      phone.settings = {
        'load': {
          ...phone.settings['load'] as Map,
          'model': 'hk-cantonese-0.6b',
        },
      };
      phone.delete(codec);
      final harness = await phone.start(tester, until: 'Download model again');
      await _choose(harness, 'published');
      await _asked(harness);
      await press(tester, _download);
      await _ready(harness, talker6, phone.loaded);
      expect(phone.fetched, [
        talker6.filename,
        codec.filename,
        export.filename,
      ]);
      await phone.close();
    });

    testWidgets('with both files gone downloads the newer one again', (
      tester,
    ) async {
      final phone = Phone()
        ..install(talker5)
        ..put([talker6]);
      var harness = await phone.start(tester);
      await _openSettings(harness);
      await _pressUpdate(harness);
      await _ready(harness, talker6, phone.loaded);
      phone
        ..delete(talker5)
        ..delete(talker6)
        ..serve([talker6]);
      harness = await phone.restart(tester, until: 'Download model again');
      expect(phone.fetched, isEmpty);
      await press(tester, find.text('Download model again'));
      await _ready(harness, talker6, phone.loaded);
      expect(phone.fetched, [talker6.filename]);
      await phone.close();
    });

    for (final (locale, language, message, offer) in [
      (
        null,
        'Mandarin',
        'This model cannot read Mandarin, but its newer version can. Choose '
            'that version in Settings, or choose another language.',
        'v0.0.6 adds Mandarin. 0.00 GB.',
      ),
      (
        const Locale.fromSubtags(
          languageCode: 'zh',
          scriptCode: 'Hant',
          countryCode: 'HK',
        ),
        '普通話',
        '此模型不支援普通話，但較新版本支援。請在「設定」選擇該版本，'
            '或選擇其他語言。',
        'v0.0.6 新增普通話。0.00 GB。',
      ),
    ]) {
      testWidgets('asked for $language points to the update, which reads it', (
        tester,
      ) async {
        final phone = Phone()
          ..install(talker5)
          ..locale = locale
          ..serve([talker6]);
        phone.ui.writeAsStringSync(jsonEncode({'read_language': 'cmn'}));
        final strings = lookupAppLocalizations(locale ?? const Locale('en'));
        final harness = await phone.start(tester, until: strings.readerReady);
        await press(tester, find.text(strings.readerSpeak));
        await settle(harness);
        expect(textOf(tester, 'error')?.data, message);
        expect(readLoads(harness), isEmpty);
        await tester.tap(find.byTooltip(strings.readerSettings).first);
        await tester.pumpAndSettle();
        expect(find.text(offer), findsOneWidget);
        expect(find.text(strings.settingsUpdateModel), findsOneWidget);
        await _pressUpdate(harness);
        await _until(
          harness,
          () =>
              phone.loaded.last == talker6 &&
              find.text(strings.readerReady).evaluate().isNotEmpty,
          'not updated',
        );
        expect(textOf(tester, 'error'), isNull);
        await press(tester, find.text(strings.readerSpeak));
        await harness.waitFor('worker');
        final read = harness.events.whereType<Map>().firstWhere(
          (event) => event['kind'] == 'render_request',
        );
        expect(
          ((read['render'] as Map)['render'] as Map)['read_language'],
          'cmn',
        );
        harness.worker!.send('stopped');
        await harness.waitText(strings.readerReadStopped);
        await phone.close();
      });
    }

    testWidgets('keeps the pinned voices, before and after the update', (
      tester,
    ) async {
      final phone = Phone()
        ..install(talker5)
        ..put([talker6])
        ..pins = MemoryPinnedVoiceStore([
          const PinnedVoice(name: 'Bright', model: plain, seed: 51),
        ]);
      final harness = await phone.start(tester);
      expect(await _hasVoice(harness, 'Kept · Bright'), isTrue);
      await _openSettings(harness);
      await _pressUpdate(harness);
      await _ready(harness, talker6, phone.loaded);
      expect(await _hasVoice(harness, 'Kept · Bright'), isTrue);
      await phone.close();
    });

    testWidgets('opens and plays a read saved with the older model, before '
        'and after the update', (tester) async {
      final played = playedFiles();
      final phone = Phone()
        ..install(talker5)
        ..put([talker6]);
      final harness = await phone.start(tester);
      // As the app before the update saved it.
      const id = '0123456789abcdef0123456789abcdef';
      final audio = await tester.runAsync(() async {
        final folder = Directory(
          '${harness.root.path}${Platform.pathSeparator}$id',
        );
        await folder.create();
        await File('${folder.path}/read.json').writeAsString(
          jsonEncode({
            'version': 1,
            'id': id,
            'text': '今日天氣好好。',
            'options': {
              'load_document': {
                'load': {'model': '/proc/self/fd/71', 'offline': true},
              },
              'reader_label': plain,
            },
            'saved_at': '2026-12-01T02:03:04.000Z',
          }),
        );
        await File('${folder.path}/ready').writeAsString('');
        final path = '${folder.path}${Platform.pathSeparator}audio.flac';
        await File(path).writeAsBytes(utf8.encode('fLaC'));
        return path;
      });
      for (var time = 1; time <= 2; time++) {
        final open = find.byTooltip('Saved reads').first;
        await tester.ensureVisible(open);
        await tester.tap(open);
        final read = find.widgetWithText(ListTile, '今日天氣好好。');
        await _until(harness, () => read.evaluate().isNotEmpty, 'not listed');
        await tester.tap(
          find.descendant(of: read, matching: find.byIcon(Icons.play_arrow)),
        );
        await _until(harness, () => played.length == time, 'not played');
        expect(played.last, audio);
        await tester.pageBack();
        await _until(
          harness,
          () => find.byType(SavedReadsPage).evaluate().isEmpty,
          'the page stays',
        );
        if (time == 2) break;
        await _openSettings(harness);
        await _pressUpdate(harness);
        await _ready(harness, talker6, phone.loaded);
      }
      await phone.close();
    });
  });

  group('an audiobook begun with the older model', () {
    void leave(
      Phone phone,
      StandIn talker, {
      String? language,
      String? readIn,
    }) {
      final place = Directory('${phone.home.path}/audiobook_exports/one')
        ..createSync(recursive: true);
      File('${place.path}/book.epub').writeAsStringSync('epub');
      File('${place.path}/pending.json').writeAsStringSync(
        jsonEncode({
          'tree': 'content://test/tree',
          'title': 'Outing',
          'format': 'm4b',
          'language': ?language,
          'read_in': ?readIn,
        }),
      );
      beginBook('${place.path}/work', talker);
    }

    Future<void> goOn(Harness harness, Phone phone) async {
      final again = find.byKey(const Key('continue_export'));
      await _until(harness, () => again.evaluate().isNotEmpty, 'no export');
      await press(harness.tester, again);
      await harness.waitText('Audiobook saved as Outing.m4b.');
      await harness.waitSpeakReady();
    }

    testWidgets('goes on with it on an updated phone', (tester) async {
      final phone = Phone()..install(talker5);
      leave(phone, talker5);
      final harness = await phone.start(tester);
      await goOn(harness, phone);
      expect(phone.exports.single.$1, talker5);
      expect(phone.at((await readOnce(harness))['model']), talker5);
      await phone.close();
    });

    testWidgets(
      'goes on with it after the update is taken, and the reader keeps the newer',
      (tester) async {
        final phone = Phone()
          ..install(talker5)
          ..put([talker6]);
        leave(phone, talker5);
        final harness = await phone.start(tester);
        await _openSettings(harness);
        await _pressUpdate(harness);
        await _ready(harness, talker6, phone.loaded);
        await goOn(harness, phone);
        expect(phone.exports.single.$1, talker5);
        expect(phone.at((await readOnce(harness))['model']), talker6);
        expect(phone.fetched, isEmpty);
        await phone.close();
      },
    );

    for (final (what, kept, talker) in [
      ('goes on with the older talker', true, talker5),
      ('goes on with the newer one where the older is gone', false, talker6),
    ]) {
      testWidgets("beside a codec of the person's own $what", (tester) async {
        final phone = Phone()..engineCache.addAll([talker6, if (kept) talker5]);
        phone.settings = {
          'load': {
            ...phone.settings['load'] as Map,
            'codec': phone.own('mine.gguf'),
          },
        };
        leave(phone, talker5);
        final harness = await phone.start(tester);
        expect(phone.loaded, [talker6]);
        await goOn(harness, phone);
        expect(phone.exports.last.$1, talker);
        final load = await readOnce(harness);
        expect(load['model'], isNull);
        expect(phone.isOwn(load['codec']), isTrue);
        await phone.close();
      });
    }

    for (final kept in [true, false]) {
      testWidgets('continues with a typed codec (older kept: $kept)', (
        tester,
      ) async {
        final phone = Phone()..engineCache.add(talker5);
        phone.settings = {
          'load': {
            ...phone.settings['load'] as Map,
            'codec': phone.typedCodec(),
          },
        };
        leave(phone, talker5);
        final harness = await phone.start(tester);
        try {
          expect(phone.loaded, [talker5]);
          phone.engineCache.add(talker6);
          await _openSettings(harness);
          await _pressUpdate(harness);
          await _ready(harness, talker6, phone.loaded);
          if (!kept) phone.engineCache.remove(talker5);
          await goOn(harness, phone);
          final (talker, load) = phone.exports.single;
          expect(talker?.filename, (kept ? talker5 : talker6).filename);
          expect(phone.isOwn(load['codec']), isTrue);
          final read = await readOnce(harness);
          expect(phone.isOwn(read['codec']), isTrue);
          expect(phone.exported(read.cast<String, Object?>()), talker6);
          expect(phone.fetched, isEmpty);
        } finally {
          await phone.close();
        }
      });
    }

    testWidgets('disables Continue export while the typed codec model is not '
        'ready', (tester) async {
      final phone = Phone();
      phone.settings = {
        'load': {...phone.settings['load'] as Map, 'codec': phone.typedCodec()},
      };
      leave(phone, talker5);
      final harness = await phone.start(
        tester,
        until: 'Model not downloaded yet.',
      );
      try {
        final again = find.byKey(const Key('continue_export'));
        await _until(harness, () => again.evaluate().isNotEmpty, 'no export');
        expect(tester.widget<OutlinedButton>(again).onPressed, isNull);
        expect(phone.loaded, isEmpty);
        expect(phone.exports, isEmpty);
        expect(phone.fetched, isEmpty);
      } finally {
        await phone.close();
      }
    });

    for (final (begun, saved, expected) in [
      ('en', 'zh', 'en'),
      ('yue', 'en', 'yue'),
      ('yue', null, null),
      ('yue', 'zh', 'zh'),
    ]) {
      testWidgets('resumes the older release in $begun with $saved saved now', (
        tester,
      ) async {
        final phone = Phone()
          ..install(talker5, id: older)
          ..install(talker6);
        phone.settings = {
          'load': {...phone.settings['load'] as Map, 'language': ?saved},
        };
        // Nothing was sent explicitly. The export inherited its language.
        leave(phone, talker5, readIn: begun);
        final harness = await phone.start(tester);
        try {
          expect(phone.loaded.last, talker6);
          await goOn(harness, phone);
          final (talker, load) = phone.exports.single;
          expect(talker, talker5);
          expect(load['language'], expected);
          expect(phone.at((await readOnce(harness))['model']), talker6);
          expect(phone.fetched, isEmpty);
        } finally {
          await phone.close();
        }
      });
    }

    testWidgets('goes on with the newer one where the older is gone', (
      tester,
    ) async {
      final phone = Phone()
        ..install(talker5)
        ..put([talker6]);
      leave(phone, talker5);
      final harness = await phone.start(tester);
      await _openSettings(harness);
      await _pressUpdate(harness);
      await _ready(harness, talker6, phone.loaded);
      phone.delete(talker5);
      await goOn(harness, phone);
      expect(phone.exports.single.$1, talker6);
      expect(phone.at((await readOnce(harness))['model']), talker6);
      await phone.close();
    });
  });

  group('an audiobook on an updated phone', () {
    // Releasing the reader's model closes the files it reads from.
    testWidgets('has its model files open, and so has the next read', (
      tester,
    ) async {
      final phone = Phone()..install(talker5);
      final place = Directory('${phone.home.path}/audiobook_exports/one')
        ..createSync(recursive: true);
      File('${place.path}/book.epub').writeAsStringSync('epub');
      File('${place.path}/pending.json').writeAsStringSync(
        jsonEncode({
          'tree': 'content://test/tree',
          'title': 'Outing',
          'format': 'm4b',
        }),
      );
      final harness = await phone.start(tester);
      await press(tester, find.byKey(const Key('continue_export')));
      await harness.waitText('Audiobook saved as Outing.m4b.');
      await harness.waitSpeakReady();
      final (talker, load) = phone.exports.single;
      expect(talker, talker5);
      expect(phone.at(load['codec']), codec);
      expect(phone.at(load['codec_litert']), export);
      expect(phone.at((await readOnce(harness))['model']), talker5);
      await phone.close();
    });

    testWidgets('begun in Mandarin with the newer model stays in it when the '
        'reader is back on the older', (tester) async {
      final phone = Phone()
        ..install(talker5)
        ..put([talker6]);
      final place = Directory('${phone.home.path}/audiobook_exports/one')
        ..createSync(recursive: true);
      File('${place.path}/book.epub').writeAsStringSync('epub');
      File('${place.path}/pending.json').writeAsStringSync(
        jsonEncode({
          'tree': 'content://test/tree',
          'title': 'Outing',
          'format': 'm4b',
          'language': 'cmn',
          'read_in': 'cmn',
        }),
      );
      beginBook('${place.path}/work', talker6);
      final harness = await phone.start(tester);
      await _openSettings(harness);
      await _pressUpdate(harness);
      await _ready(harness, talker6, phone.loaded);
      await _choose(harness, older);
      await _ready(harness, talker5, phone.loaded);
      await press(tester, find.byKey(const Key('continue_export')));
      await harness.waitText('Audiobook saved as Outing.m4b.');
      await harness.waitSpeakReady();
      expect(phone.exports.single.$1, talker6);
      expect(phone.exports.single.$2['language'], 'cmn');
      expect(phone.at((await readOnce(harness))['model']), talker5);
      await phone.close();
    });

    testWidgets('says so when the reader’s own files are gone after it, and '
        'they can be prepared again', (tester) async {
      final phone = Phone()
        ..install(talker5)
        ..put([talker6]);
      final place = Directory('${phone.home.path}/audiobook_exports/one')
        ..createSync(recursive: true);
      File('${place.path}/book.epub').writeAsStringSync('epub');
      File('${place.path}/pending.json').writeAsStringSync(
        jsonEncode({
          'tree': 'content://test/tree',
          'title': 'Outing',
          'format': 'm4b',
        }),
      );
      beginBook('${place.path}/work', talker5);
      final harness = await phone.start(tester);
      await _openSettings(harness);
      await _pressUpdate(harness);
      await _ready(harness, talker6, phone.loaded);
      phone.whileExporting = () => phone.delete(talker6);
      await press(tester, find.byKey(const Key('continue_export')));
      await harness.waitText('Audiobook saved as Outing.m4b.');
      await _until(
        harness,
        () => textOf(tester, 'error') != null,
        'no word about the missing files',
      );
      expect(phone.exports.single.$1, talker5);
      await press(tester, find.text('Retry preparation'));
      await _ready(harness, talker5, phone.loaded);
      await phone.close();
    });
  });

  group('an updated desktop', () {
    testWidgets('with only the older files in its cache reads without a '
        'network, also after a restart', (tester) async {
      final desktop = Desktop()..cache.addAll([talker5, codec]);
      var harness = await desktop.start(tester);
      for (var start = 0; start < 2; start++) {
        expect(desktop.loaded.last, talker5);
        expect((await readOnce(harness))['model'], older);
        expect(find.textContaining('v0.0.5'), findsOneWidget);
        expect(await _languages(harness), isNot(contains('cmn')));
        if (start == 0) harness = await desktop.restart(tester);
      }
      expect(desktop.fetched, isEmpty);
      expect(harness.settings.value, isEmpty);
      await desktop.close();
    });

    for (final (what, own, stored) in [
      ('a codec', 'codec', null),
      ('a codec and the name stored', 'codec', plain),
      ('a codec and the 8-bit name stored', 'codec', '$plain-q8'),
      ('a prepared voice', 'voice', null),
      ('a prepared voice and the name stored', 'voice', plain),
    ]) {
      testWidgets("with $what of the person's own goes on with the older "
          'talker, and takes the update with it', (tester) async {
        final eight = stored == '$plain-q8';
        final (before, after) = eight
            ? (talker5q8, talker6q8)
            : (talker5, talker6);
        final desktop = Desktop()
          ..cache.addAll([before, if (own != 'codec') codec]);
        final path = desktop.own('mine');
        desktop
          ..settings = {
            'load': {own: path, 'model': ?stored},
          }
          ..book = '${desktop.home.path}/book.epub'
          ..output = '${desktop.home.path}/book.m4b';
        final saved = jsonEncode(desktop.settings);
        var harness = await desktop.start(tester);
        for (var start = 0; start < 2; start++) {
          expect(desktop.loaded.last, before);
          expect(desktop.loads.last[own], path);
          final load = await readOnce(harness);
          expect(load['model'], eight ? '$older-q8' : older);
          expect(load[own], path);
          if (start == 0) harness = await desktop.restart(tester);
        }
        await tapExport(tester);
        await harness.waitText('Audiobook exported.');
        final (made, load) = desktop.exports.single;
        expect(made, before);
        expect(load[own], path);
        expect(desktop.fetched, isEmpty);
        expect(jsonEncode(harness.settings.value), saved);

        await _openSettings(harness);
        expect(_selected(tester), 'manual');
        expect(_offer, findsOneWidget);
        // Saving without a choice changes nothing.
        await applySettings(tester);
        await _settingsClosed(harness);
        await settle(harness);
        expect(desktop.fetched, isEmpty);
        // An update that fails keeps both files in use.
        desktop.unreachable = true;
        await _openSettings(harness);
        await _pressUpdate(harness);
        await harness.waitText(
          'The model was not updated. Your current model is still in use.',
        );
        expect(desktop.loaded.last, before);
        expect(jsonEncode(harness.settings.value), saved);
        desktop.unreachable = false;
        await _openSettings(harness);
        await _pressUpdate(harness);
        await _ready(harness, after, desktop.loaded);
        expect(desktop.fetched, [after]);
        expect(desktop.loads.last[own], path);
        expect(jsonEncode(harness.settings.value), saved);
        harness = await desktop.restart(tester);
        expect(desktop.loaded.last, after);
        expect((await readOnce(harness))[own], path);
        await _openSettings(harness);
        expect(_offer, findsNothing);
        await desktop.close();
      });
    }

    testWidgets("with a codec of the person's own keeps its pinned voices, "
        'and is pointed to the update for Mandarin', (tester) async {
      final desktop = Desktop()
        ..cache.add(talker5)
        ..pins = MemoryPinnedVoiceStore([
          const PinnedVoice(name: 'Bright', model: plain, seed: 51),
        ]);
      desktop.settings = {
        'load': {'model': plain, 'codec': desktop.own('mine')},
      };
      final harness = await desktop.start(tester);
      expect(await _hasVoice(harness, 'Kept · Bright'), isTrue);
      await desktop.close();
      desktop.ui.writeAsStringSync(jsonEncode({'read_language': 'cmn'}));
      final again = await desktop.start(tester);
      await press(tester, find.text('Speak'));
      await settle(again);
      expect(
        textOf(tester, 'error')?.data,
        contains('but its newer version can'),
      );
      await desktop.close();
    });

    testWidgets("with a codec of the person's own asks before the download "
        'where the newer model is chosen by its card', (tester) async {
      final desktop = Desktop()..cache.addAll([talker5, codec]);
      desktop.settings = {
        'load': {'codec': desktop.own('mine')},
      };
      final harness = await desktop.start(tester);
      expect(desktop.loaded, [talker5]);
      await _choose(harness, 'published');
      // The button is there for a moment before any load, so wait for the end.
      await _until(
        harness,
        () => find.text('Model not downloaded yet.').evaluate().isNotEmpty,
        'the newer model is not asked for',
      );
      expect(find.text('Download missing model files'), findsOneWidget);
      expect(desktop.loaded, [talker5]);
      expect(desktop.fetched, isEmpty);
      await desktop.close();
    });

    testWidgets("with a codec of the person's own and no talker gets the "
        'newer', (tester) async {
      final desktop = Desktop();
      desktop.settings = {
        'load': {'codec': desktop.own('mine')},
      };
      final harness = await desktop.start(
        tester,
        until: 'Download missing model files',
      );
      expect(desktop.fetched, isEmpty);
      await press(tester, find.text('Download missing model files'));
      await _ready(harness, talker6, desktop.loaded);
      expect(desktop.fetched, [talker6]);
      await desktop.close();
    });

    testWidgets('that read with another model is asked before the newer one is '
        'downloaded, and Not now keeps the one in use', (tester) async {
      final desktop = Desktop()
        ..cache.addAll([talker5, talkerSmall, codec])
        ..settings = {
          'load': {'model': 'hk-cantonese-0.6b'},
        };
      var harness = await desktop.start(tester);
      expect(desktop.loaded.last, talkerSmall);
      await _choose(harness, 'published');
      await _asked(harness);
      expect(desktop.loaded, [talkerSmall]);
      await press(tester, find.text('Not now'));
      await _ready(harness, talkerSmall, desktop.loaded);
      harness = await desktop.restart(tester);
      expect(desktop.loaded.last, talkerSmall);
      expect(desktop.fetched, isEmpty);
      await desktop.close();
    });

    testWidgets('leaving Settings asks once for the reload and the download '
        '(#1563)', (tester) async {
      final desktop = Desktop()
        ..cache.addAll([talkerSmall, codec])
        ..settings = {
          'load': {'model': 'hk-cantonese-0.6b'},
        };
      final harness = await desktop.start(tester);
      await _openSettings(harness);
      await press(tester, find.byKey(const Key('model_source_published')));
      await tester.pumpAndSettle();
      await tester.pageBack();
      await tester.pumpAndSettle();
      final asked = find.byKey(const Key('unsaved_settings'));
      expect(
        find.descendant(of: asked, matching: find.textContaining('GB')),
        findsOneWidget,
      );
      await tester.tap(
        find.descendant(of: asked, matching: find.text('Apply and reload')),
      );
      await _settingsClosed(harness);
      await _ready(harness, talker6, desktop.loaded);
      expect(find.byKey(const Key('confirm_model_download')), findsNothing);
      expect(desktop.fetched, contains(talker6));
      await desktop.close();
    });

    testWidgets('a yes that could not be stored is not kept for later (#1563)', (tester) async {
      final desktop = Desktop()
        ..cache.addAll([talkerSmall, codec])
        ..settings = {
          'load': {'model': 'hk-cantonese-0.6b'},
        };
      final harness = await desktop.start(tester);
      await _openSettings(harness);
      await press(tester, find.byKey(const Key('model_source_published')));
      await tester.pumpAndSettle();
      // What keeps the yes from being stored.
      await openAdvancedSettings(tester);
      final threads = find.widgetWithText(
        TextField,
        'Threads (blank for default)',
      );
      await tester.ensureVisible(threads);
      await tester.enterText(threads, 'many');
      await tester.pumpAndSettle();
      await tester.pageBack();
      await tester.pumpAndSettle();
      await tester.tap(
        find.descendant(
          of: find.byKey(const Key('unsaved_settings')),
          matching: find.text('Apply and reload'),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.byType(SettingsPage), findsOneWidget);
      expect(desktop.fetched, isEmpty);
      // The page's own button asks about the download, as if nothing was said.
      await tester.ensureVisible(threads);
      await tester.enterText(threads, '');
      await tester.pumpAndSettle();
      await applySettings(tester);
      await _settingsClosed(harness);
      await _asked(harness);
      expect(desktop.fetched, isEmpty);
      await press(tester, find.text('Not now'));
      await _ready(harness, talkerSmall, desktop.loaded);
      await desktop.close();
    });

    testWidgets('a no to the download keeps the model and its settings where '
        'no older release is here (#1563)', (tester) async {
      final desktop = Desktop()
        ..cache.addAll([talkerSmall, codec])
        ..settings = {
          'load': {'model': 'hk-cantonese-0.6b', 'threads': 3},
          'output': {'adaptive_buffer_ms': 500},
        };
      final harness = await desktop.start(tester);
      expect(desktop.loaded, [talkerSmall]);
      await _choose(harness, 'published');
      await _asked(harness);
      await press(tester, find.text('Not now'));
      await _until(
        harness,
        () => desktop.loaded.length == 2,
        'the model in use is not loaded again',
      );
      await harness.waitSpeakReady();
      expect(desktop.loaded.last, talkerSmall);
      expect(desktop.fetched, isEmpty);
      expect(harness.settings.value, {
        'load': {'model': 'hk-cantonese-0.6b', 'threads': 3},
        'output': {'adaptive_buffer_ms': 500},
      });
      await desktop.close();
    });

    testWidgets('keeps the older model when the newer one appears in the '
        'cache, until it is chosen', (tester) async {
      final desktop = Desktop()..cache.addAll([talker5, codec]);
      var harness = await desktop.start(tester);
      desktop.cache.add(talker6);
      harness = await desktop.restart(tester);
      expect(desktop.loaded.last, talker5);
      await _choose(harness, 'published');
      await _ready(harness, talker6, desktop.loaded);
      harness = await desktop.restart(tester);
      expect(desktop.loaded.last, talker6);
      expect(desktop.fetched, isEmpty);
      await desktop.close();
    });

    testWidgets('takes the update from Settings, and keeps the old model when '
        'it fails', (tester) async {
      final desktop = Desktop()
        ..cache.addAll([talker5, codec])
        ..unreachable = true;
      final harness = await desktop.start(tester);
      await _openSettings(harness);
      await _pressUpdate(harness);
      await _until(harness, () => desktop.loaded.length == 2, 'not reloaded');
      await harness.waitSpeakReady();
      expect(desktop.loaded.last, talker5);
      expect(textOf(tester, 'error')?.data, isNotNull);
      desktop.unreachable = false;
      await _openSettings(harness);
      await _pressUpdate(harness);
      await _ready(harness, talker6, desktop.loaded);
      expect(desktop.fetched, [talker6]);
      expect((await readOnce(harness))['model'], isNull);
      await desktop.close();
    });

    testWidgets('Optimize does not fetch the newer talker', (tester) async {
      final desktop = Desktop()..cache.addAll([talker5, codec]);
      final harness = await desktop.start(tester);
      await press(tester, find.text('Optimize for this device'));
      await _until(harness, () => desktop.loaded.length == 2, 'not reloaded');
      await harness.waitSpeakReady();
      expect(desktop.configured, hasLength(1));
      expect(desktop.fetched, isEmpty);
      expect(desktop.loaded.last, talker5);
      await desktop.close();
    });

    testWidgets('either file can be removed, and one with neither is offered '
        'the newer', (tester) async {
      final desktop = Desktop()..cache.addAll([talker5, codec]);
      var harness = await desktop.start(tester);
      desktop.cache
        ..add(talker6)
        ..remove(talker5);
      harness = await desktop.restart(tester);
      expect(desktop.loaded.last, talker6);
      desktop.cache
        ..add(talker5)
        ..remove(talker6);
      harness = await desktop.restart(tester);
      expect(desktop.loaded.last, talker5);
      await desktop.close();
      desktop.cache.clear();
      // A model has loaded here before, so this is no first launch (#1560).
      harness = await desktop.start(
        tester,
        until: 'Download missing model files',
      );
      expect(find.textContaining('v0.0.5'), findsNothing);
      await press(tester, find.text('Download missing model files'));
      await _ready(harness, talker6, desktop.loaded);
      expect(desktop.fetched, [talker6, codec]);
      await desktop.close();
    });

    testWidgets('goes on with an update whose download was dropped', (
      tester,
    ) async {
      final desktop = Desktop()
        ..cache.addAll([talker5, codec])
        ..dropped = true;
      final harness = await desktop.start(tester);
      await _openSettings(harness);
      await _pressUpdate(harness);
      final resume = find.byKey(const Key('resume_download'));
      await _until(
        harness,
        () => desktop.loaded.length == 2 && resume.evaluate().isNotEmpty,
        'the download cannot be resumed',
      );
      await harness.waitSpeakReady();
      expect(desktop.loaded.last, talker5);
      expect((await readOnce(harness))['model'], older);
      desktop.dropped = false;
      await press(tester, resume);
      await _ready(harness, talker6, desktop.loaded);
      expect(desktop.fetched, [talker6]);
      expect(resume, findsNothing);
      await desktop.close();
    });

    testWidgets('names the older model where it is in use, and offers its '
        'emotion presets', (tester) async {
      final desktop = Desktop()..cache.addAll([talker5, codec]);
      final harness = await desktop.start(tester);
      expect(
        tester
            .widgetList<Tooltip>(find.byType(Tooltip))
            .where((tip) => tip.message?.contains('Model: $older') ?? false),
        hasLength(1),
      );
      await press(tester, find.byKey(const Key('advanced_controls')));
      await tester.pumpAndSettle();
      expect(find.text('Emotion preset'), findsOneWidget);
      await toggleDiagnostics(tester);
      await tester.pumpAndSettle();
      // A benchmark is of the model that reads, not of the one it was made for.
      await openBenchmark(tester);
      await tester.pumpAndSettle();
      await press(tester, find.text('Live-read profile'));
      await harness.waitFor('worker');
      expect(readLoads(harness).single['model'], older);
      harness.worker!.send({
        'pieceMetrics': [100, 1000],
      });
      final panel = find.byType(PlaybackTimingPanel);
      await _until(harness, () => panel.evaluate().isNotEmpty, 'no panel');
      expect(tester.widget<PlaybackTimingPanel>(panel).model, older);
      final stop = find.text('Stop benchmark');
      await press(tester, stop);
      harness.worker!.send('stopped');
      await _until(harness, () => stop.evaluate().isEmpty, 'not stopped');
      await desktop.close();
    });

    testWidgets('waits for what it knows of the older model before it '
        'chooses', (tester) async {
      for (final own in [false, true]) {
        final desktop = Desktop()..cache.addAll([talker5, codec]);
        if (own) {
          desktop.settings = {
            'load': {'codec': desktop.own('mine')},
          };
        }
        await desktop.start(tester);
        await desktop.close();
        desktop.cache.add(talker6);
        for (final ui in [true, false]) {
          final hold = _heldFor(const Duration(milliseconds: 200));
          desktop
            ..holdUi = ui ? hold : null
            ..holdCatalog = ui ? null : hold;
          await desktop.start(tester);
          expect(desktop.loaded.toSet(), {
            talker5,
          }, reason: 'own codec: $own, ui late: $ui');
          await desktop.close();
        }
      }
    });

    for (final (what, language, keeps, talker) in [
      ('goes on with the older model', null, true, talker5),
      (
        'goes on with the newer one where the older is gone',
        null,
        false,
        talker6,
      ),
      ('in Mandarin is made with the newer one', 'cmn', true, talker6),
    ]) {
      testWidgets('an audiobook begun with the older model $what', (
        tester,
      ) async {
        final desktop = Desktop()..cache.addAll([talker5, talker6, codec]);
        desktop
          ..book = '${desktop.home.path}/book.epub'
          ..output = '${desktop.home.path}/book.m4b';
        if (language != null) {
          desktop.ui.writeAsStringSync(jsonEncode({'read_language': language}));
        }
        beginBook('${desktop.output}.ggtts-work', talker5);
        final harness = await desktop.start(tester);
        expect(desktop.loaded, [talker6]);
        if (!keeps) desktop.cache.remove(talker5);
        await tapExport(tester);
        await harness.waitText('Audiobook exported.');
        final (made, load) = desktop.exports.single;
        expect(made, talker);
        expect(load['offline'], isTrue);
        expect((await readOnce(harness))['model'], isNull);
        expect(desktop.fetched, isEmpty);
        await desktop.close();
      });
    }
  });
}
