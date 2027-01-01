import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/android_book_export.dart';
import 'package:ggtts_app/display_language.dart';
import 'package:ggtts_app/epub_import.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:ggtts_app/main.dart' show ResidentWorkerClient;
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/offline_book_export.dart';

import 'read_control_integration_test.dart' show Harness;
import 'support/model_languages.dart';
import 'support/reader_language.dart';
import 'support/roboto.dart';
import 'support/reader_menu.dart';

// An audiobook export in the reading language (#1391), on a desktop and as on
// Android, whose unfinished export goes on in the language it was begun in.

final _english = lookupAppLocalizations(DisplayLanguage.english.locale);

/// The exports the reader starts. Each writes down its documents and runs until
/// it is stopped, or, with [finish], ends at once.
class _Exports {
  final runs = <({Map load, Map render, String epub})>[];
  bool finish = false;

  OfflineBookExport start() {
    final stopped = Completer<void>();
    return OfflineBookExport.forTesting(
      () => 1,
      (_) => stopped.complete(),
      (_) {},
      (load, render, epub, work, output, token) async {
        // As sent, so a later change of the documents is not seen here.
        runs.add((
          load: jsonDecode(jsonEncode(load)) as Map,
          render: jsonDecode(jsonEncode(render)) as Map,
          epub: epub,
        ));
        if (!finish) {
          await stopped.future;
          throw GgttsException(-5, 'offline render cancelled');
        }
        File(output).writeAsStringSync('audio');
      },
    );
  }

  /// `load.language` of the last run, or '-' where it has none.
  Object? get language {
    final load = runs.last.load['load'] as Map;
    return load.containsKey('language') ? load['language'] : '-';
  }
}

/// Counts how often the reader let go of its model.
class _Resident extends ResidentWorkerClient {
  int released = 0;
  @override
  Future<void> invalidate() {
    released++;
    return super.invalidate();
  }
}

/// The app's own folder, and what Android answers an export: the picker with
/// one book, and the folder the audiobook goes to.
class _Phone {
  _Phone() : support = Directory.systemTemp.createTempSync('ggtts-export-') {
    final messenger =
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
    void answer(String channel, Object? Function(MethodCall call) reply) {
      final at = MethodChannel(channel);
      messenger.setMockMethodCallHandler(at, (call) async => reply(call));
      addTearDown(() => messenger.setMockMethodCallHandler(at, null));
    }

    final book = File('${support.path}/picked.epub')..writeAsStringSync('epub');
    answer('plugins.flutter.io/path_provider', (_) => support.path);
    answer('ggtts/epub_picker', (call) {
      if (call.method != 'pick') return true;
      picks++;
      return {'handle': 'one', 'path': book.path};
    });
    answer('ggtts/audiobook_export', (_) => 'Outing.m4b');
    addTearDown(() => support.deleteSync(recursive: true));
  }

  final Directory support;
  int picks = 0;

  File? get record {
    final root = Directory('${support.path}/audiobook_exports');
    if (!root.existsSync()) return null;
    return root
        .listSync()
        .whereType<Directory>()
        .map((place) => File('${place.path}/${PendingBookExport.file}'))
        .where((file) => file.existsSync())
        .firstOrNull;
  }

  Map get pending => jsonDecode(record!.readAsStringSync()) as Map;

  /// Leaves an export to continue, begun in [language], for which its load was
  /// asked by [code].
  void leave({String? language, String? code}) {
    final place = Directory('${support.path}/audiobook_exports/one')
      ..createSync(recursive: true);
    File('${place.path}/book.epub').writeAsStringSync('epub');
    File('${place.path}/${PendingBookExport.file}').writeAsStringSync(
      jsonEncode({
        'tree': 'content://test/tree',
        'title': 'Outing',
        'format': 'm4b',
        'language': ?code,
        'read_in': ?language,
      }),
    );
  }

  /// The books kept for an export, with their unfinished work.
  List<String> get kept {
    final root = Directory('${support.path}/audiobook_exports');
    if (!root.existsSync()) return const [];
    return [
      for (final file in root.listSync(recursive: true).whereType<File>())
        file.uri.pathSegments.last,
    ]..sort();
  }
}

final _export = find.byKey(const Key('export_book'));
final _continue = find.byKey(const Key('continue_export'));
final _format = find.byKey(const Key('export_format_m4b'));

Future<void> _until(Harness harness, bool Function() done) async {
  for (var i = 0; i < 200 && !done(); i++) {
    await harness.tick();
  }
  expect(done(), isTrue, reason: '${textOf(harness.tester, 'error')?.data}');
}

/// Answers the format an export on Android asks for. The status line turns while
/// it does, so nothing settles.
Future<void> _chooseFormat(Harness harness) async {
  await _until(harness, () => _format.evaluate().isNotEmpty);
  await harness.tester.pump(const Duration(milliseconds: 400));
  await harness.tester.tap(_format);
  await harness.tester.pump();
}

/// Closes that question without an answer, and waits for the reader.
Future<void> _chooseNoFormat(Harness harness) async {
  await _until(harness, () => _format.evaluate().isNotEmpty);
  await harness.tester.pump(const Duration(milliseconds: 400));
  Navigator.of(harness.tester.element(_format)).pop();
  await harness.tester.pump();
  await harness.tester.pump(const Duration(milliseconds: 400));
  await harness.waitSpeakReady();
}

/// The reader, exporting as on Android or, with [phone] null, as on a desktop.
Future<Harness> _reader(
  WidgetTester tester,
  _Exports exports, {
  _Phone? phone,
  Map<String, Object?> file = const {},
  Map<String, Object?> Function(Map<String, Object?> document)? model,
  Map<String, Object?>? settings = ownModel,
  String? choice,
  Future<String?> Function()? bookPicker,
  Future<String?> Function()? savePicker,
  FutureOr<List<PublishedModel>>? catalog,
  ResidentWorkerClient? resident,
  Locale? locale,
  MemoryUi? ui,
  Size? size,
  double textScale = 1,
}) => Harness.start(
  tester,
  locale: locale,
  viewSize: size,
  textScale: textScale,
  resident: resident,
  catalog: catalog ?? releases,
  savedSettings: settings,
  readerUi: () async => ui ?? MemoryUi({'read_language': ?choice}),
  model: model ?? (_) => modelStatement(speaking(file)),
  offlineExportEnabled: true,
  offlineExportFactory: exports.start,
  androidExport: phone != null,
  offlineBookPicker: phone != null ? null : bookPicker,
  offlineSavePicker: savePicker,
  sharedFolderPicker: () async => Uri.parse('content://test/tree'),
  offlineBookInspector: (_) async =>
      const ImportedBook('', [], [], title: 'Outing'),
);

/// Exports the picked book and stops it once it runs.
Future<void> _exportAndStop(
  Harness harness,
  _Exports exports, {
  required bool android,
}) async {
  final count = exports.runs.length + 1;
  await tapExport(harness.tester);
  if (android) {
    await _chooseFormat(harness);
  }
  await _until(harness, () => exports.runs.length == count);
  await _stop(harness);
}

Future<void> _continueAndStop(Harness harness, _Exports exports) async {
  final count = exports.runs.length + 1;
  await _until(harness, () => _continue.evaluate().isNotEmpty);
  await press(harness.tester, _continue);
  await _until(harness, () => exports.runs.length == count);
  await _stop(harness);
}

Future<void> _stop(Harness harness) async {
  await harness.tick();
  await harness.tap('Stop export');
  await harness.waitText('Export stopped. Progress is kept for resuming.');
  await harness.waitSpeakReady();
}

void main() {
  for (final android in [false, true]) {
    final where = android ? 'Android' : 'a desktop';
    for (final (why, file, saved, choice, language)
        in <(String, Map<String, Object?>, String?, String?, String)>[
          // The load would read the whole book in Mandarin.
          ('Cantonese over a saved cmn', withMandarin, 'cmn', 'yue', 'yue'),
          ('a saved cmn, nothing chosen', withMandarin, 'cmn', null, 'cmn'),
          ('nothing saved or chosen', withMandarin, null, null, '-'),
          ('the default chosen', withMandarin, null, 'yue', '-'),
          ('Mandarin chosen', withMandarin, null, 'cmn', 'cmn'),
          // Its load would read in its Chinese row, and the reader does not.
          ('Cantonese on its own row', threeChinese, null, null, 'yue'),
        ]) {
      testWidgets('an export on $where is in the language of a read: $why', (
        tester,
      ) async {
        final phone = android ? _Phone() : null;
        final folder = Directory.systemTemp.createTempSync('ggtts-out-');
        addTearDown(() => folder.deleteSync(recursive: true));
        final exports = _Exports();
        final harness = await _reader(
          tester,
          exports,
          phone: phone,
          file: file,
          choice: choice,
          settings: {
            'load': {'model': '/models/own.gguf', 'language': ?saved},
            // Written by hand: a book refuses it.
            'render': {'read_language': 'en'},
          },
          bookPicker: () async => 'picked.epub',
          savePicker: () async => '${folder.path}/book.flac',
        );
        try {
          await _exportAndStop(harness, exports, android: android);
          expect(exports.language, language);
          expect(
            jsonEncode(exports.runs.single.render),
            isNot(contains('read_language')),
          );
          if (android) {
            // What the export set, or nothing: a saved one is not its own.
            final set = choice == null && saved != null ? '-' : language;
            expect(phone!.pending.containsKey('language'), set != '-');
            expect(phone.pending['language'] ?? '-', set);
            // And the language it is, as the person was shown it.
            expect(
              phone.pending['read_in'],
              language == '-' ? 'yue' : language,
            );
          }
        } finally {
          await harness.close();
        }
      });
    }

    testWidgets("on $where the language is the engine's own code for the row", (
      tester,
    ) async {
      final phone = android ? _Phone() : null;
      final folder = Directory.systemTemp.createTempSync('ggtts-out-');
      addTearDown(() => folder.deleteSync(recursive: true));
      final exports = _Exports();
      // A release the engine has not compared yet: it refuses yue and has zh.
      final harness = await _reader(
        tester,
        exports,
        phone: phone,
        file: releasedUnchecked,
        choice: 'yue',
        settings: {
          'load': {'model': 'hk-cantonese-1.7b', 'language': 'en'},
        },
        bookPicker: () async => 'picked.epub',
        savePicker: () async => '${folder.path}/book.flac',
      );
      try {
        await _exportAndStop(harness, exports, android: android);
        expect(exports.language, 'zh');
        if (android) {
          expect(phone!.pending['language'], 'zh');
          expect(phone.pending['read_in'], 'yue');
        }
      } finally {
        await harness.close();
      }
    });

    testWidgets('on $where a language the model lacks stops an export once the '
        'book is picked, before anything else is asked', (tester) async {
      final phone = android ? _Phone() : null;
      final resident = _Resident();
      final exports = _Exports();
      var picks = 0, saves = 0;
      final harness = await _reader(
        tester,
        exports,
        phone: phone,
        file: released,
        choice: 'cmn',
        settings: {
          'load': {'model': 'hk-cantonese-1.7b'},
        },
        resident: resident,
        bookPicker: () async {
          picks++;
          return 'picked.epub';
        },
        savePicker: () async {
          saves++;
          return null;
        },
      );
      try {
        final before = resident.released;
        await tapExport(tester);
        await _until(harness, () => textOf(tester, 'error') != null);
        await settle(harness);
        expect(
          textOf(tester, 'error')?.data,
          _english.readerLanguageMissing('Mandarin'),
        );
        expect(android ? phone!.picks : picks, 1);
        expect(saves, 0);
        expect(_format, findsNothing);
        expect(exports.runs, isEmpty);
        expect(resident.released, before);
        // The reader is as it was: another language and it exports.
        await harness.waitSpeakReady();
        await tester.tap(find.byKey(const Key('reader_menu')));
        await tester.pump();
        await tester.pump(const Duration(milliseconds: 400));
        expect(
          tester.widget<PopupMenuItem<VoidCallback>>(_export).enabled,
          isTrue,
        );
        await tester.tapAt(const Offset(4, 4));
        await tester.pumpAndSettle();
      } finally {
        await harness.close();
      }
    });

    testWidgets('on $where Read anyway exports the book already picked, with '
        'no language', (tester) async {
      final phone = android ? _Phone() : null;
      final folder = Directory.systemTemp.createTempSync('ggtts-out-');
      addTearDown(() => folder.deleteSync(recursive: true));
      final exports = _Exports();
      var picks = 0;
      final harness = await _reader(
        tester,
        exports,
        phone: phone,
        model: (_) => modelStatement(speaksOne),
        choice: 'cmn',
        settings: {
          'load': {'model': 'hk-cantonese-kitten-tq1'},
        },
        bookPicker: () async => 'picked ${++picks}.epub',
        savePicker: () async => '${folder.path}/book.flac',
      );
      try {
        await tapExport(tester);
        final anyway = find.byKey(const Key('language_read_anyway'));
        await _until(harness, () => anyway.evaluate().isNotEmpty);
        expect(
          textOf(tester, 'error')?.data,
          _english.readerLanguageCannotTell('Mandarin'),
        );
        expect(_format, findsNothing);
        // The book it goes on with.
        if (android) expect(phone!.kept, ['book.epub']);
        await press(tester, anyway);
        if (android) {
          await _chooseFormat(harness);
        }
        await _until(harness, () => exports.runs.isNotEmpty);
        expect(android ? phone!.picks : picks, 1);
        if (!android) expect(exports.runs.single.epub, 'picked 1.epub');
        expect(exports.language, '-');
        if (android) {
          expect(phone!.pending.keys, ['tree', 'title', 'format']);
        }
        await _stop(harness);
      } finally {
        await harness.close();
      }
    });

    testWidgets('on $where an export waits for the stored choice', (
      tester,
    ) async {
      final phone = android ? _Phone() : null;
      final folder = Directory.systemTemp.createTempSync('ggtts-out-');
      addTearDown(() => folder.deleteSync(recursive: true));
      final exports = _Exports();
      final ui = _SlowUi({'read_language': 'cmn'});
      final harness = await _reader(
        tester,
        exports,
        phone: phone,
        file: withMandarin,
        ui: ui,
        bookPicker: () async => 'picked.epub',
        savePicker: () async => '${folder.path}/book.flac',
      );
      try {
        await tapExport(tester);
        await settle(harness);
        expect(_format, findsNothing);
        expect(exports.runs, isEmpty);
        ui.ready.complete();
        if (android) {
          await _chooseFormat(harness);
        }
        await _until(harness, () => exports.runs.isNotEmpty);
        expect(exports.language, 'cmn');
        await _stop(harness);
      } finally {
        await harness.close();
      }
    });

    testWidgets('on $where an export waits for the catalogue', (tester) async {
      final phone = android ? _Phone() : null;
      final folder = Directory.systemTemp.createTempSync('ggtts-out-');
      addTearDown(() => folder.deleteSync(recursive: true));
      final exports = _Exports();
      final catalog = Completer<List<PublishedModel>>();
      final harness = await _reader(
        tester,
        exports,
        phone: phone,
        catalog: catalog.future,
        // Only the catalogue knows that its Chinese is Cantonese.
        file: releasedUnchecked,
        choice: 'yue',
        settings: {
          'load': {'model': 'hk-cantonese-1.7b'},
        },
        bookPicker: () async => 'picked.epub',
        savePicker: () async => '${folder.path}/book.flac',
      );
      try {
        await tapExport(tester);
        if (android) await _until(harness, () => phone!.kept.isNotEmpty);
        await settle(harness);
        expect(_format, findsNothing);
        expect(exports.runs, isEmpty);
        expect(textOf(tester, 'error'), isNull);
        catalog.complete(releases);
        if (android) {
          await _chooseFormat(harness);
        }
        await _until(harness, () => exports.runs.isNotEmpty);
        expect(exports.language, '-');
        await _stop(harness);
      } finally {
        await harness.close();
      }
    });
  }

  for (final (why, choice, set) in [
    ('a chosen language', 'cmn', 'cmn'),
    ('nothing chosen', null, '-'),
  ]) {
    testWidgets('an export stopped and continued asks for the same: $why', (
      tester,
    ) async {
      final phone = _Phone();
      final exports = _Exports();
      final ui = MemoryUi({'read_language': ?choice});
      var harness = await _reader(
        tester,
        exports,
        phone: phone,
        file: withMandarin,
        ui: ui,
      );
      try {
        await _exportAndStop(harness, exports, android: true);
        expect(exports.language, set);
        final record = phone.record!.readAsStringSync();
        await _continueAndStop(harness, exports);
        expect(phone.record!.readAsStringSync(), record);
        // Another language chosen since is for reads, and for a new export.
        await chooseLanguage(tester, 'en');
        await _continueAndStop(harness, exports);
        expect(phone.record!.readAsStringSync(), record);
      } finally {
        await harness.close();
      }
      // After a restart of the app, still with English chosen.
      expect(ui.value['read_language'], 'en');
      harness = await _reader(
        tester,
        exports,
        phone: phone,
        file: withMandarin,
        ui: ui,
      );
      try {
        await _continueAndStop(harness, exports);
        expect(exports.runs, hasLength(4));
        for (final run in exports.runs) {
          expect(jsonEncode(run.load), jsonEncode(exports.runs.first.load));
          expect(jsonEncode(run.render), jsonEncode(exports.runs.first.render));
        }
        // A new export of the book is in the language chosen now.
        await _exportAndStop(harness, exports, android: true);
        expect(exports.language, 'en');
        expect(phone.pending['language'], 'en');
      } finally {
        await harness.close();
      }
    });
  }

  // A narrator is kept for each language a book was read in, so the export of
  // one language does not speak with the clip of another.
  for (final android in [false, true]) {
    testWidgets('an export ${android ? 'on Android' : 'on a desktop'} has the '
        "narrator of its own language${android ? ', also continued' : ''}", (
      tester,
    ) async {
      if (android) _Phone();
      final folder = Directory.systemTemp.createTempSync('ggtts-out-');
      addTearDown(() => folder.deleteSync(recursive: true));
      final exports = _Exports();
      final harness = await Harness.start(
        tester,
        realPending: true,
        anchoring: true,
        book: true,
        catalog: const [],
        readerUi: () async => MemoryUi({'read_language': 'cmn'}),
        model: (_) => modelStatement({
          ...speaking(withMandarin),
          'chunk_reference': true,
        }),
        offlineExportEnabled: true,
        offlineExportFactory: exports.start,
        androidExport: android,
        offlineBookPicker: android ? null : () async => 'picked.epub',
        offlineSavePicker: () async => '${folder.path}/book.flac',
        sharedFolderPicker: () async => Uri.parse('content://test/tree'),
        // The book the reader opens below.
        offlineBookInspector: (_) async => ImportedBook.fromJson(
          '{"format":"ggtts-book-chapters/1","title":"Test book","chapters":[{"title":"One","skippable":false,"blocks":[{"text":"First words"}],"chunks":[{"paragraph":0}]},{"title":"Two","skippable":false,"blocks":[{"text":"Second words"}],"chunks":[{"paragraph":0}]}]}',
        ),
      );
      try {
        await tester.ensureVisible(find.byTooltip('Open EPUB'));
        await tester.tap(find.byTooltip('Open EPUB'));
        await tester.pumpAndSettle();
        final narrators = Directory('${harness.root.path}/narrators');
        for (final (index, language) in ['cmn', 'yue'].indexed) {
          await chooseLanguage(tester, language);
          await harness.tap('Render');
          await harness.waitFor('worker', count: index + 1);
          harness.worker!.send('done:narrator-$language');
          await harness.waitSpeakReady();
          await _until(
            harness,
            () =>
                narrators.existsSync() &&
                narrators.listSync().whereType<File>().length == index + 1,
          );
        }
        String narrator() {
          final render = exports.runs.last.render['render'] as Map;
          return File(render['anchor_clip'] as String).readAsStringSync();
        }

        await _exportAndStop(harness, exports, android: android);
        expect(narrator(), 'narrator-yue');
        await chooseLanguage(tester, 'cmn');
        if (android) {
          await _continueAndStop(harness, exports);
          expect(narrator(), 'narrator-yue');
        }
        await _exportAndStop(harness, exports, android: android);
        expect(narrator(), 'narrator-cmn');
      } finally {
        await harness.close();
      }
    });
  }

  testWidgets('Continue export keeps the code the export was begun with', (
    tester,
  ) async {
    final phone = _Phone();
    final exports = _Exports();
    var file = releasedUnchecked;
    Future<Harness> reader() => _reader(
      tester,
      exports,
      phone: phone,
      model: (_) => modelStatement(speaking(file)),
      choice: 'yue',
      settings: {
        'load': {'model': 'hk-cantonese-1.7b', 'language': 'en'},
      },
    );
    var harness = await reader();
    try {
      await _exportAndStop(harness, exports, android: true);
    } finally {
      await harness.close();
    }
    // The engine has since compared the file, and would now be asked for yue.
    file = released;
    harness = await reader();
    try {
      await _continueAndStop(harness, exports);
      expect(exports.runs.last.load, exports.runs.first.load);
      expect(exports.language, 'zh');
    } finally {
      await harness.close();
    }
  });

  // The same code, or none, can be another language on another model or with
  // another saved one.
  for (final (why, begunOn, choice, saved, on, savedNow, goesOn)
      in <
        (
          String,
          Map<String, Object?>,
          String?,
          String?,
          Map<String, Object?>,
          String?,
          String,
        )
      >[
        (
          'Cantonese by default, then a file with a Chinese of its own',
          released, null, null, threeChinese, null, 'yue', //
        ),
        (
          'Cantonese chosen, then a file with a Chinese of its own',
          released, 'yue', null, threeChinese, null, 'yue', //
        ),
        (
          'Cantonese over a saved language, then a file with its own Chinese',
          releasedUnchecked, 'yue', 'en', threeChinese, null, 'yue', //
        ),
        (
          // The export's load compares the file, which a read does not.
          'Cantonese, then a file that may be a release',
          released, null, null, releasedUnchecked, null, 'yue', //
        ),
        (
          'a saved language, since taken out',
          released, null, 'en', released, null, 'en', //
        ),
        (
          'Cantonese by default, and another language saved since',
          released, null, null, released, 'en', 'yue', //
        ),
        (
          'no language set, and that setting taken out since',
          released, null, 'auto', released, null, 'auto', //
        ),
        (
          'a Chinese no file names',
          ownFile, null, null, ownFile, null, '-', //
        ),
      ]) {
    testWidgets('Continue export stays in the language it was begun in: $why', (
      tester,
    ) async {
      final phone = _Phone();
      final exports = _Exports();
      var statement = begunOn;
      final harness = await _reader(
        tester,
        exports,
        phone: phone,
        model: (_) => modelStatement(speaking(statement)),
        choice: choice,
        settings: {
          'load': {
            'model': identical(begunOn, ownFile)
                ? '/models/own.gguf'
                : 'hk-cantonese-1.7b',
            'language': ?saved,
          },
        },
      );
      try {
        await _exportAndStop(harness, exports, android: true);
        final readIn = phone.pending['read_in'];
        expect(readIn, isNotNull);
        statement = on;
        await changeSettings(harness, {
          'load': {
            'model': identical(on, begunOn) && !identical(on, ownFile)
                ? 'hk-cantonese-1.7b'
                : '/models/other.gguf',
            'language': ?savedNow,
          },
        });
        await _continueAndStop(harness, exports);
        expect(textOf(tester, 'error'), isNull);
        expect(exports.language, goesOn);
        expect(phone.pending['read_in'], readIn);
        expect(phone.pending['language'] ?? '-', goesOn);
        // And once more, from the record of the second run.
        await _continueAndStop(harness, exports);
        expect(exports.runs.last.load, exports.runs[1].load);
      } finally {
        await harness.close();
      }
    });
  }

  for (final (why, begunOn, settings, on, language)
      in <
        (
          String,
          Map<String, Object?>,
          Map<String, Object?>,
          Map<String, Object?>,
          String,
        )
      >[
        (
          'a file that does not say which Chinese it speaks',
          speaking(released),
          {'model': 'hk-cantonese-1.7b'},
          speaking(ownFile),
          'Cantonese',
        ),
        (
          'a model that takes no language',
          speaking(released),
          {'model': 'hk-cantonese-1.7b'},
          speaksOne,
          'Cantonese',
        ),
        (
          'a release, after a Chinese no file named',
          speaking(ownFile),
          {'model': '/models/own.gguf'},
          speaking(released),
          'Chinese',
        ),
      ]) {
    testWidgets('Continue export of a book begun with nothing chosen stops on '
        '$why', (tester) async {
      final phone = _Phone();
      final exports = _Exports();
      final resident = _Resident();
      var statement = begunOn;
      final harness = await _reader(
        tester,
        exports,
        phone: phone,
        resident: resident,
        model: (_) => modelStatement(statement),
        settings: {'load': settings},
      );
      try {
        await _exportAndStop(harness, exports, android: true);
        expect(exports.language, '-');
        final record = phone.record!.readAsStringSync();
        statement = on;
        await changeSettings(harness, {
          'load': {'model': '/models/other.gguf'},
        });
        final before = resident.released;
        await press(tester, _continue);
        await _until(harness, () => textOf(tester, 'error') != null);
        await settle(harness);
        expect(
          textOf(tester, 'error')?.data,
          'This audiobook was started in $language, and it cannot go on in '
          '$language with this model. Load the model it was started with.',
        );
        expect(exports.runs, hasLength(1));
        expect(resident.released, before);
        expect(phone.record!.readAsStringSync(), record);
      } finally {
        await harness.close();
      }
    });
  }

  testWidgets('Continue export waits for the catalogue, which names what a '
      'release speaks', (tester) async {
    final phone = _Phone()..leave(language: 'yue');
    final exports = _Exports();
    final catalog = Completer<List<PublishedModel>>();
    final harness = await _reader(
      tester,
      exports,
      phone: phone,
      catalog: catalog.future,
      settings: {
        'load': {'model': 'hk-cantonese-1.7b'},
      },
      file: releasedUnchecked,
    );
    try {
      await _until(harness, () => _continue.evaluate().isNotEmpty);
      await press(tester, _continue);
      await settle(harness);
      expect(textOf(tester, 'error'), isNull);
      expect(exports.runs, isEmpty);
      catalog.complete(releases);
      await _until(harness, () => exports.runs.isNotEmpty);
      // The load it was begun with, so its finished chapters are kept.
      expect(exports.language, '-');
      await _stop(harness);
    } finally {
      await harness.close();
    }
  });

  testWidgets('an export that does not start keeps no copy of its book', (
    tester,
  ) async {
    final phone = _Phone();
    final exports = _Exports();
    final harness = await _reader(
      tester,
      exports,
      phone: phone,
      file: released,
      choice: 'cmn',
      settings: {
        'load': {'model': 'hk-cantonese-1.7b'},
      },
    );
    try {
      await tapExport(tester);
      await _until(harness, () => textOf(tester, 'error') != null);
      await harness.waitSpeakReady();
      expect(phone.kept, isEmpty);
      // Nor one whose format is not chosen.
      await chooseLanguage(tester, 'en');
      await tapExport(tester);
      await _chooseNoFormat(harness);
      expect(phone.kept, isEmpty);
      // The copy of an unfinished export is that export's.
      await _exportAndStop(harness, exports, android: true);
      expect(phone.kept, ['book.epub', PendingBookExport.file]);
      // Its question has closed.
      await tester.pump(const Duration(milliseconds: 400));
      await tapExport(tester);
      await _chooseNoFormat(harness);
      expect(phone.kept, ['book.epub', PendingBookExport.file]);
    } finally {
      await harness.close();
    }
  });

  testWidgets('an unfinished export from before the language was kept goes on '
      'as it did, and is published', (tester) async {
    final phone = _Phone()..leave();
    final exports = _Exports();
    final harness = await _reader(
      tester,
      exports,
      phone: phone,
      file: withMandarin,
      choice: 'cmn',
    );
    try {
      await _continueAndStop(harness, exports);
      expect(exports.language, '-');
      expect(phone.pending.containsKey('language'), isFalse);
      exports.finish = true;
      await press(tester, _continue);
      await harness.waitText('Audiobook saved as Outing.m4b.');
      expect(exports.runs.last.load, exports.runs.first.load);
      expect(phone.record, isNull);
    } finally {
      await harness.close();
    }
  });

  for (final language in DisplayLanguage.values) {
    testWidgets('${language.tag}: Continue export with a model that lacks its '
        'language says so, and keeps the reader and the export', (
      tester,
    ) async {
      final phone = _Phone()..leave(language: 'cmn');
      final record = phone.record!.readAsStringSync();
      final resident = _Resident();
      final exports = _Exports();
      final harness = await _reader(
        tester,
        exports,
        phone: phone,
        locale: language.locale,
        resident: resident,
        settings: {
          'load': {'model': 'hk-cantonese-1.7b'},
        },
        file: released,
        // The model reads the language chosen now. The export needs its own.
        choice: 'yue',
      );
      try {
        await _until(harness, () => _continue.evaluate().isNotEmpty);
        final before = resident.released;
        await press(tester, _continue);
        await tester.pumpAndSettle();
        await settle(harness);
        final error = find.byKey(const Key('error'));
        expect(
          tester.widget<Text>(error).data,
          language == DisplayLanguage.english
              ? 'This audiobook was started in Mandarin, and it cannot go on '
                    'in Mandarin with this model. Load the model it was started '
                    'with.'
              : '這本有聲書以普通話開始製作，使用此模型無法以普通話繼續。請載入當初使用的模型。',
        );
        expect(find.byKey(const Key('language_read_anyway')), findsNothing);
        expect(exports.runs, isEmpty);
        expect(resident.released, before);
        expect(phone.record!.readAsStringSync(), record);
        expect(tester.widget<OutlinedButton>(_continue).onPressed, isNotNull);
      } finally {
        await harness.close();
      }
    });
  }

  group('on a narrow phone', () {
    setUpAll(loadRoboto);
    for (final language in DisplayLanguage.values) {
      for (final scale in [1.0, 2.0]) {
        for (final folded in [false, true]) {
          testWidgets('${language.tag}: why Continue export stopped is on '
              'screen, at text scale $scale'
              '${folded ? ', with the play area folded' : ''}', (tester) async {
            final phone = _Phone()..leave(language: 'cmn');
            final exports = _Exports();
            final harness = await _reader(
              tester,
              exports,
              phone: phone,
              file: released,
              locale: language.locale,
              size: const Size(317, 864),
              textScale: scale,
              ui: MemoryUi({'player_collapsed': folded}),
            );
            try {
              await _until(harness, () => _continue.evaluate().isNotEmpty);
              await press(tester, _continue);
              await tester.pumpAndSettle();
              final strings = lookupAppLocalizations(language.locale);
              final why = find.text(
                strings.readerExportStartedIn(
                  strings.readerLanguageName('cmn'),
                ),
              );
              final at = tester.getRect(why);
              expect(at.top, greaterThanOrEqualTo(0));
              // The play area is at most 45% of the height. A message longer
              // than that is shown from its start, and scrolls.
              if (at.height < 864 * .3) {
                expect(at.bottom, lessThanOrEqualTo(864));
              } else {
                expect(at.top, lessThan(864 * .7));
                expect((language, scale), (DisplayLanguage.english, 2.0));
              }
              expect(tester.takeException(), isNull);
            } finally {
              await harness.close();
            }
          });
        }
      }
    }
  });

  testWidgets('Continue export goes on once a model has its language', (
    tester,
  ) async {
    final phone = _Phone()..leave(language: 'cmn');
    final exports = _Exports();
    var file = released;
    final harness = await _reader(
      tester,
      exports,
      phone: phone,
      settings: const {
        'load': {'model': 'hk-cantonese-1.7b'},
      },
      model: (_) => modelStatement(speaking(file)),
    );
    try {
      await _until(harness, () => _continue.evaluate().isNotEmpty);
      await press(tester, _continue);
      await _until(harness, () => textOf(tester, 'error') != null);
      expect(exports.runs, isEmpty);
      file = withMandarin;
      await changeSettings(harness, ownModel);
      expect(textOf(tester, 'error'), isNull);
      await _continueAndStop(harness, exports);
      expect(exports.language, 'cmn');
    } finally {
      await harness.close();
    }
  });

  testWidgets('Continue export on a model that takes no language is refused, '
      'also after Read anyway', (tester) async {
    final phone = _Phone()..leave(language: 'cmn');
    final exports = _Exports();
    final harness = await _reader(
      tester,
      exports,
      phone: phone,
      model: (_) => modelStatement(speaksOne),
      choice: 'en',
    );
    try {
      await harness.speak();
      final anyway = find.byKey(const Key('language_read_anyway'));
      await _until(harness, () => anyway.evaluate().isNotEmpty);
      await press(tester, anyway);
      await harness.waitFor('worker');
      harness.worker!.send('stopped');
      await harness.waitText('Read stopped.');
      await harness.waitSpeakReady();
      await _until(harness, () => _continue.evaluate().isNotEmpty);
      await press(tester, _continue);
      await _until(harness, () => textOf(tester, 'error') != null);
      expect(
        textOf(tester, 'error')?.data,
        _english.readerExportStartedIn('Mandarin'),
      );
      expect(exports.runs, isEmpty);
    } finally {
      await harness.close();
    }
  });
}

/// Preferences that are read only when the test says so.
class _SlowUi extends MemoryUi {
  _SlowUi(super.value);
  final ready = Completer<void>();
  @override
  Future<Map<String, Object?>> load() async {
    await ready.future;
    return super.load();
  }
}
