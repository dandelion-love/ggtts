import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:ggtts_app/reader_app_bar.dart';
import 'package:ggtts_widgetbook/books_preview.dart';
import 'package:ggtts_widgetbook/cloning_preview.dart';
import 'package:ggtts_widgetbook/export_preview.dart';
import 'package:ggtts_widgetbook/library_preview.dart';
import 'package:ggtts_widgetbook/phone_preview.dart';
import 'package:ggtts_widgetbook/preferences_preview.dart';
import 'package:ggtts_widgetbook/preview_files.dart';
import 'package:ggtts_widgetbook/reader_preview.dart';
import 'package:ggtts_widgetbook/setup_preview.dart';
import 'package:material_ui/material_ui.dart';

const _hk = Locale.fromSubtags(
  languageCode: 'zh',
  scriptCode: 'Hant',
  countryCode: 'HK',
);

/// One or more stories of every journey, by name.
final _stories = <String, Widget>{
  for (final s in SetupScenario.values) s.title: SetupPreview(scenario: s),
  for (final s in PreferencesScenario.values)
    s.title: PreferencesPreview(scenario: s),
  for (final s in ExportScenario.values) s.title: ExportPreview(scenario: s),
  for (final s in LibraryScenario.values) s.title: LibraryPreview(scenario: s),
  for (final s in ReaderScenario.values) s.title: ReaderPreview(scenario: s),
  for (final s in BooksScenario.values) s.title: BooksPreview(scenario: s),
  for (final s in PhoneScenario.values) s.title: PhonePreview(scenario: s),
  for (final s in CloningScenario.values) s.title: CloningPreview(scenario: s),
};

Future<void> _open(
  WidgetTester tester,
  Widget story, {
  Locale locale = const Locale('en'),
  double width = 360,
}) async {
  tester.view.physicalSize = Size(width, 780);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    MaterialApp(
      locale: locale,
      supportedLocales: AppLocalizations.supportedLocales,
      localizationsDelegates: [
        AppLocalizations.delegate,
        ...GlobalMaterialLocalizations.delegates,
      ],
      home: story,
    ),
  );
  // Not until settled: a story may have its timer.
  for (var i = 0; i < 8; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

void main() {
  usePreviewFiles();
  for (final locale in const [Locale('en'), _hk]) {
    for (final width in const [360.0, 600.0]) {
      for (final MapEntry(key: title, value: story) in _stories.entries) {
        testWidgets('$title fits $width dp in $locale, under the one notice', (
          tester,
        ) async {
          await _open(tester, story, locale: locale, width: width);
          expect(find.byKey(const Key('preview_notice')), findsOneWidget);
          expect(tester.takeException(), isNull);
          await tester.pumpWidget(const SizedBox.shrink());
        });
      }
    }
  }

  // Settings, Saved reads and full screen are pages of their own.
  for (final title in [
    SetupScenario.download.title,
    ExportScenario.android.title,
    ReaderScenario.input.title,
    BooksScenario.open.title,
    PhoneScenario.queue.title,
    CloningScenario.picker.title,
  ]) {
    testWidgets('$title has the app\'s top bar', (tester) async {
      await _open(tester, _stories[title]!);
      expect(find.byType(ReaderAppBar), findsOneWidget);
      await tester.pumpWidget(const SizedBox.shrink());
    });
  }

  testWidgets('a finished download opens the reader\'s page', (tester) async {
    await _open(tester, _stories[SetupScenario.download.title]!);
    await tester.tap(find.text('Download model'));
    for (var i = 0; i < 12; i++) {
      await tester.pump(const Duration(milliseconds: 400));
    }
    expect(find.text('Download model'), findsNothing);
    expect(find.text('Speak'), findsOneWidget);
    await tester.pumpWidget(const SizedBox.shrink());
  });

  testWidgets('a finished read is kept or discarded', (tester) async {
    await _open(tester, _stories[ReaderScenario.completedSpeak.title]!);
    await tester.tap(find.text('Save read'));
    await tester.pump();
    expect(find.text('Save read'), findsNothing);
    await tester.pumpWidget(const SizedBox.shrink());
    await _open(tester, _stories[ReaderScenario.completedRender.title]!);
    await tester.tap(find.text('Discard read'));
    for (var i = 0; i < 5; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
    expect(find.text('Discard read'), findsNothing);
    await tester.pumpWidget(const SizedBox.shrink());
  });

  testWidgets('the setup card downloads, stops and says so', (tester) async {
    await _open(tester, _stories[SetupScenario.download.title]!);
    expect(find.byType(ReaderAppBar), findsOneWidget);
    await tester.tap(find.text('Download model'));
    await tester.pump(const Duration(milliseconds: 500));
    expect(find.text('10%'), findsOneWidget);
    await tester.tap(find.byKey(const Key('stop_preparation')));
    await tester.pump();
    expect(find.textContaining('The download was stopped.'), findsOneWidget);
    await tester.pumpWidget(const SizedBox.shrink());
  });

  testWidgets('the formats are the app\'s own list', (tester) async {
    await _open(tester, _stories[ExportScenario.android.title]!);
    await tester.tap(find.byKey(const Key('export_format_flac')));
    await tester.pumpAndSettle();
    expect(find.text('FLAC'), findsOneWidget);
  });
}
