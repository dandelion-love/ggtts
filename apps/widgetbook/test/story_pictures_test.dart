// The pictures of the stories that README.md shows, so that they can be seen
// without running the Widgetbook. A story that looks different from its picture
// fails. They are drawn only with HK_FONT set, which CI does. README.md says how
// to write them again. CI prints a new picture in base64, for a run whose files
// cannot be fetched.
import 'dart:convert';
import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/app_title.dart';
import 'package:ggtts_app/completed_read_player.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:ggtts_app/voice_references.dart';
import 'package:ggtts_widgetbook/books_preview.dart';
import 'package:ggtts_widgetbook/cloning_preview.dart';
import 'package:ggtts_widgetbook/export_preview.dart';
import 'package:ggtts_widgetbook/library_preview.dart';
import 'package:ggtts_widgetbook/phone_preview.dart';
import 'package:ggtts_widgetbook/preferences_preview.dart';
import 'package:ggtts_widgetbook/reader_preview.dart';
import 'package:ggtts_widgetbook/setup_preview.dart';
import 'package:material_ui/material_ui.dart';

const _hk = Locale.fromSubtags(
  languageCode: 'zh',
  scriptCode: 'Hant',
  countryCode: 'HK',
);

const _update = bool.fromEnvironment('UPDATE_STORIES');
const _folder = '../../docs/images/stories';

/// A Noto Sans HK or Noto Sans CJK HK file, for the Cantonese in the stories.
const _hkFont = String.fromEnvironment('HK_FONT');

Future<void> _loadFonts() async {
  final fonts =
      '${Platform.environment['FLUTTER_ROOT']}/bin/cache/artifacts/material_fonts';
  final files = {
    for (final file in Directory(fonts).listSync().whereType<File>())
      file.uri.pathSegments.last.toLowerCase(): file,
  };
  Future<ByteData> read(String name) async =>
      ByteData.sublistView(await files[name]!.readAsBytes());
  final text = FontLoader('Roboto');
  for (final weight in ['regular', 'medium', 'bold']) {
    text.addFont(read('roboto-$weight.ttf'));
  }
  await text.load();
  await (FontLoader(
    'HK',
  )..addFont(File(_hkFont).readAsBytes().then(ByteData.sublistView))).load();
  // The title asks for its font by both names, and a test draws boxes for a
  // name that is not loaded.
  for (final family in [
    AppTitle.fontFamily,
    'packages/ggtts_app/${AppTitle.fontFamily}',
  ]) {
    final font = File(
      '../flutter/assets/fonts/ChironGoRoundTC-700B-subset.ttf',
    );
    await (FontLoader(
      family,
    )..addFont(font.readAsBytes().then(ByteData.sublistView))).load();
  }
  await (FontLoader(
    'MaterialIcons',
  )..addFont(read('materialicons-regular.otf'))).load();
}

/// The share of pixels that differ by more than a font's rounding.
Future<double> _difference(Uint8List a, Uint8List b) async {
  Future<(int, Uint8List)> pixels(Uint8List png) async {
    final codec = await ui.instantiateImageCodec(png);
    final image = (await codec.getNextFrame()).image;
    final data = (await image.toByteData())!;
    final width = image.width;
    image.dispose();
    return (width, data.buffer.asUint8List());
  }

  final (width, first) = await pixels(a);
  final (other, second) = await pixels(b);
  if (width != other || first.length != second.length) return 1;
  var changed = 0;
  for (var i = 0; i < first.length; i += 4) {
    for (var c = 0; c < 3; c++) {
      if ((first[i + c] - second[i + c]).abs() > 32) {
        changed++;
        break;
      }
    }
  }
  return changed / (first.length / 4);
}

Future<void> _pumps(
  WidgetTester tester,
  int milliseconds, [
  int times = 1,
]) async {
  for (var i = 0; i < times; i++) {
    await tester.pump(Duration(milliseconds: milliseconds));
  }
}

/// The player reads its file outside the fake clock, and each step of that needs
/// a turn of its own.
Future<void> _files(WidgetTester tester) async {
  for (var i = 0; i < 10; i++) {
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 10)),
    );
    await tester.pump();
  }
}

/// Presses what the story is about, where it opens a step before that.
Future<void> _press(WidgetTester tester, Finder finder) async {
  await tester.tap(finder);
  await _pumps(tester, 100, 10);
}

void main() {
  if (_hkFont.isEmpty) {
    test(
      'the stories look like their pictures',
      () {},
      skip: 'Set HK_FONT to draw them.',
    );
    return;
  }
  setUpAll(_loadFonts);

  final stories = <(String, Widget, Future<void> Function(WidgetTester)?)>[
    for (final s in BooksScenario.values)
      (
        'books-${s.name}',
        BooksPreview(scenario: s),
        switch (s) {
          BooksScenario.search => (tester) async {
            await tester.tap(find.byKey(const Key('chapter')));
            await _pumps(tester, 100, 10);
          },
          BooksScenario.restart => (tester) async {
            await tester.tap(find.byTooltip('Next chapter'));
            await tester.pump();
            await tester.tap(find.byTooltip('Next chapter'));
            await _pumps(tester, 100, 10);
          },
          BooksScenario.rendering => (tester) async {
            await tester.tap(find.byTooltip('Next chapter'));
            await _pumps(tester, 100, 10);
          },
          _ => null,
        },
      ),
    for (final s in ReaderScenario.values)
      (
        'reader-${s.name}',
        ReaderPreview(scenario: s),
        switch (s) {
          ReaderScenario.playbackError => (tester) async {
            await _files(tester);
            await _pumps(tester, 100, 5);
            await _press(tester, find.byTooltip('Play completed read'));
          },
          ReaderScenario.speak || ReaderScenario.render => (tester) async {
            await _pumps(tester, 900);
            await _pumps(tester, 1500);
          },
          _ => null,
        },
      ),
    for (final s in PhoneScenario.values)
      (
        'phone-${s.name}',
        PhonePreview(scenario: s),
        switch (s) {
          PhoneScenario.running || PhoneScenario.failed => (tester) => _press(
            tester,
            find.byKey(const Key('render_queue')),
          ),
          PhoneScenario.options => (tester) => _press(
            tester,
            find.byTooltip('Read options').first,
          ),
          _ => null,
        },
      ),
    for (final s in CloningScenario.values)
      (
        'cloning-${s.name}',
        CloningPreview(scenario: s),
        switch (s) {
          CloningScenario.guided || CloningScenario.denied => (
            tester,
          ) => _press(tester, find.byTooltip('Start recording')),
          // The open menu, with the voice that is left and the model's own.
          CloningScenario.reset => (tester) => _press(
            tester,
            find.byType(ReaderVoicePicker),
          ),
          CloningScenario.saved || CloningScenario.missing => (
            tester,
          ) => _press(tester, find.text('Use')),
          _ => null,
        },
      ),
    for (final s in SetupScenario.values)
      ('setup-${s.name}', SetupPreview(scenario: s), null),
    for (final s in PreferencesScenario.values)
      ('preferences-${s.name}', PreferencesPreview(scenario: s), null),
    for (final s in ExportScenario.values)
      ('export-${s.name}', ExportPreview(scenario: s), null),
    for (final s in LibraryScenario.values)
      ('library-${s.name}', LibraryPreview(scenario: s), null),
  ];

  // One story of each journey also in Hong Kong Chinese and in dark colours.
  const both = {
    'books-audio',
    'cloning-picker',
    'export-android',
    'library-play',
    'phone-queue',
    'preferences-default',
    'reader-completedSpeak',
    'setup-download',
  };
  final drawn = [
    for (final (name, story, act) in stories) ...[
      (name, story, act, const Locale('en'), Brightness.light),
      if (both.contains(name)) ...[
        ('$name-hk', story, act, _hk, Brightness.light),
        ('$name-dark', story, act, const Locale('en'), Brightness.dark),
      ],
    ],
  ];

  test('no two stories have the same picture', () {
    final seen = <String, String>{};
    final same = <String>[];
    for (final (name, _, _, _, _) in drawn) {
      final file = File('$_folder/$name.png');
      if (!file.existsSync()) continue;
      final picture = base64Encode(file.readAsBytesSync());
      final other = seen[picture];
      if (other != null) same.add('$other and $name');
      seen[picture] = name;
    }
    expect(same, isEmpty);
  });

  for (final (name, story, act, locale, brightness) in drawn) {
    testWidgets('$name looks like its picture', (tester) async {
      tester.view.physicalSize = const Size(600, 1140);
      tester.view.devicePixelRatio = 1.5;
      addTearDown(tester.view.reset);
      debugDisableShadows = false;
      try {
        final boundary = GlobalKey();
        await tester.pumpWidget(
          RepaintBoundary(
            key: boundary,
            child: MaterialApp(
              debugShowCheckedModeBanner: false,
              locale: locale,
              theme: ThemeData(
                colorSchemeSeed: Colors.teal,
                brightness: brightness,
                fontFamilyFallback: const ['HK'],
              ),
              localizationsDelegates: [
                AppLocalizations.delegate,
                ...GlobalMaterialLocalizations.delegates,
              ],
              supportedLocales: AppLocalizations.supportedLocales,
              home: story,
            ),
          ),
        );
        await _pumps(tester, 100, 10);
        if (act != null) await act(tester);
        await _files(tester);
        // Its buttons fade in once it knows the length.
        if (find.byType(CompletedReadPlayer).evaluate().isNotEmpty) {
          await _pumps(tester, 100, 5);
        }
        final file = File('$_folder/$name.png');
        final why = await tester.runAsync(() async {
          final render =
              boundary.currentContext!.findRenderObject()!
                  as RenderRepaintBoundary;
          final image = await render.toImage(pixelRatio: 1.5);
          final data = (await image.toByteData(
            format: ui.ImageByteFormat.png,
          ))!;
          image.dispose();
          final png = data.buffer.asUint8List();
          if (_update) {
            await file.parent.create(recursive: true);
            await file.writeAsBytes(png);
            return null;
          }
          final changed = file.existsSync()
              ? await _difference(await file.readAsBytes(), png)
              : 1.0;
          // Less than one changed letter.
          if (changed <= .0001) return null;
          // ignore: avoid_print
          print('STORY $name ${base64Encode(png)}');
          return '${(changed * 100).toStringAsFixed(3)}% of $name differs from '
              '${file.path}. Update the picture if the change is meant.';
        });
        expect(why, isNull);
      } finally {
        debugDisableShadows = true;
        await tester.pumpWidget(const SizedBox.shrink());
      }
    });
  }
}
