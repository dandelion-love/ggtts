// Widgetbook 3 uses Flutter's legacy Material dropdown for the catalog chrome.
// ignore: deprecated_member_use
import 'package:flutter/material.dart' as widgetbook_material;
import 'package:flutter/foundation.dart' show kIsWeb;
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/completed_read_player.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:ggtts_widgetbook/main.dart';
import 'package:ggtts_widgetbook/reader_preview.dart';
import 'package:ggtts_widgetbook/preview_files.dart';
import 'package:material_ui/material_ui.dart';

const _hk = Locale.fromSubtags(
  languageCode: 'zh',
  scriptCode: 'Hant',
  countryCode: 'HK',
);

Future<void> _open(
  WidgetTester tester,
  ReaderScenario scenario, {
  Locale locale = const Locale('en'),
}) async {
  await tester.pumpWidget(
    MaterialApp(
      locale: locale,
      supportedLocales: AppLocalizations.supportedLocales,
      localizationsDelegates: [
        AppLocalizations.delegate,
        ...GlobalMaterialLocalizations.delegates,
      ],
      home: ReaderPreview(scenario: scenario),
    ),
  );
  await tester.pump();
}

Future<void> _waitFor(WidgetTester tester, Finder finder) async {
  final end = DateTime.now().add(const Duration(seconds: 3));
  while (DateTime.now().isBefore(end)) {
    await Future<void>.delayed(const Duration(milliseconds: 10));
    await tester.pump();
    if (finder.evaluate().isNotEmpty) return;
  }
  fail('Timed out waiting for $finder');
}

Future<void> _seek(WidgetTester tester, double milliseconds) async {
  final slider = tester.widget<Slider>(find.byType(Slider));
  slider.onChanged!(milliseconds);
  slider.onChangeEnd!(milliseconds);
  await tester.pumpAndSettle();
}

void main() {
  usePreviewFiles();
  testWidgets('Paused language switch keeps the passage and position', (
    tester,
  ) async {
    await tester.runAsync(() async {
      const scene = ReaderScenario.completedRender;
      await _open(tester, scene);
      String passage() =>
          tester.widget<TextField>(find.byType(TextField)).controller!.text;
      final initial = passage();
      expect(initial, isNotEmpty);
      await tester.tap(find.byTooltip('Play completed read'));
      final pause = find.byTooltip('Pause completed read');
      await _waitFor(tester, pause);
      await _waitFor(tester, find.text('0:01 / 0:20'));
      await tester.tap(pause);
      await _waitFor(tester, find.byTooltip('Resume completed read'));
      await _seek(tester, 9500);
      await _waitFor(tester, find.text('0:09 / 0:20'));
      await _open(tester, scene, locale: _hk);
      await _waitFor(tester, find.byTooltip('繼續播放已完成的朗讀'));
      expect(passage(), initial);
      expect(find.text('0:09 / 0:20'), findsOneWidget);
      await _open(tester, scene);
      await _waitFor(tester, find.byTooltip('Resume completed read'));
      expect(passage(), initial);
      expect(find.text('0:09 / 0:20'), findsOneWidget);
      await tester.pumpWidget(const SizedBox.shrink());
    });
  });

  testWidgets('Readable text enables both Speak and Render', (tester) async {
    await _open(tester, ReaderScenario.input);
    final speak = find.byType(FilledButton);
    final render = find.byType(OutlinedButton);
    expect(tester.widget<FilledButton>(speak).onPressed, isNull);
    expect(tester.widget<OutlinedButton>(render).onPressed, isNull);
    await tester.enterText(find.byType(TextField), '渡輪駛過維港。');
    await tester.pump();
    expect(tester.widget<FilledButton>(speak).onPressed, isNotNull);
    expect(tester.widget<OutlinedButton>(render).onPressed, isNotNull);
  });

  testWidgets('opens the Reader component from the Widgetbook sidebar', (
    tester,
  ) async {
    // Tall enough for the whole sidebar.
    tester.view.physicalSize = const Size(1280, 1400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    await tester.pumpWidget(const ReaderCatalog());
    await tester.pumpAndSettle();

    for (final (parent, child) in [
      ('Journeys', 'Reader'),
      ('Reader', 'Enter text'),
    ]) {
      if (find.text(child).hitTestable().evaluate().isEmpty) {
        await tester.tap(find.text(parent).hitTestable());
        await tester.pumpAndSettle();
      }
    }
    await tester.tap(find.text('Enter text').hitTestable());
    await tester.pumpAndSettle();

    expect(find.byType(ReaderPreview), findsOneWidget);
    expect(find.text('Use sample text'), findsOneWidget);
    await tester.tap(find.text('Addons').hitTestable());
    await tester.pumpAndSettle();
    final localeMenu = find.byType(widgetbook_material.DropdownMenu<Locale>);
    await tester.tap(
      find.descendant(
        of: localeMenu,
        matching: find.byIcon(
          widgetbook_material.Icons.keyboard_arrow_down_rounded,
        ),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('zh-Hant-HK').hitTestable());
    await tester.pumpAndSettle();
    expect(find.text('使用示例文字'), findsOneWidget);
    // The catalog reads the page's address, which a test page in a browser sets
    // to something of its own.
  }, skip: kIsWeb);

  testWidgets('Speak pauses and resumes live delivery before Play appears', (
    tester,
  ) async {
    await _open(tester, ReaderScenario.input);
    expect(
      tester.widget<FilledButton>(find.byType(FilledButton)).onPressed,
      isNull,
    );
    await tester.enterText(
      find.byType(TextField),
      'A ferry crossed the harbour.',
    );
    await tester.pump();
    await tester.tap(find.text('Speak'));
    await tester.pump();
    expect(find.text('Generating first audio…'), findsOneWidget);
    expect(find.byType(CompletedReadPlayer), findsNothing);
    await tester.pump(const Duration(milliseconds: 900));
    expect(find.text('Reading...'), findsOneWidget);
    await tester.tap(find.text('Pause'));
    await tester.pump();
    expect(find.text('Paused.'), findsOneWidget);
    await tester.pump(const Duration(seconds: 10));
    expect(find.byType(CompletedReadPlayer), findsNothing);
    await tester.tap(find.text('Resume'));
    await tester.pump();
    await tester.pump(const Duration(seconds: 6));
    expect(find.text('Ready to save'), findsOneWidget);
    expect(find.byTooltip('Play completed read'), findsOneWidget);
  });

  testWidgets(
    'Render stays silent and exposes the localized completed player',
    (tester) async {
      await _open(tester, ReaderScenario.input, locale: _hk);
      expect(
        tester.widget<TextField>(find.byType(TextField)).decoration?.labelText,
        '文字',
      );
      await tester.tap(find.text('使用示例文字'));
      await tester.pump();
      await tester.tap(find.text('生成錄音'));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 900));
      expect(find.text('停止'), findsOneWidget);
      expect(find.byIcon(Icons.pause), findsNothing);
      expect(find.byType(CompletedReadPlayer), findsNothing);
      await tester.pump(const Duration(seconds: 6));
      expect(find.text('音訊已生成'), findsOneWidget);
      expect(find.byTooltip('播放已完成的朗讀'), findsOneWidget);
    },
  );

  testWidgets('Stop keeps the passage and allows a fresh Render', (
    tester,
  ) async {
    await _open(tester, ReaderScenario.stop);
    final text = tester.widget<TextField>(find.byType(TextField)).controller!;
    final passage = text.text;
    await tester.tap(find.text('Stop'));
    await tester.pump();
    expect(find.text('Stopping...'), findsOneWidget);
    expect(find.byType(CompletedReadPlayer), findsNothing);
    await tester.pump(const Duration(milliseconds: 600));
    expect(find.text('Read stopped.'), findsOneWidget);
    expect(text.text, passage);
    await tester.tap(find.text('Render'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 900));
    await tester.pump(const Duration(seconds: 6));
    expect(find.text('Render complete'), findsOneWidget);
    expect(find.byTooltip('Play completed read'), findsOneWidget);
  });

  for (final scenario in [
    ReaderScenario.completedSpeak,
    ReaderScenario.completedRender,
  ]) {
    testWidgets(
      '${scenario.title} uses Play, pause, seek, skip back and replay',
      (tester) async {
        await tester.runAsync(() async {
          await _open(tester, scenario);
          final play = find.byTooltip('Play completed read');
          final pause = find.byTooltip('Pause completed read');
          final resume = find.byTooltip('Resume completed read');
          await tester.tap(play);
          await _waitFor(tester, pause);
          await _waitFor(tester, find.text('0:01 / 0:20'));
          await tester.tap(pause);
          await _waitFor(tester, resume);
          await _seek(tester, 9500);
          await _waitFor(tester, find.text('0:09 / 0:20'));
          await tester.tap(find.byTooltip('Back 10 seconds'));
          await _waitFor(tester, find.text('0:00 / 0:20'));
          await _seek(tester, 19750);
          await _waitFor(tester, find.text('0:19 / 0:20'));
          await tester.tap(resume);
          await _waitFor(tester, find.text('0:20 / 0:20'));
          await tester.tap(play);
          await _waitFor(tester, find.text('0:00 / 0:20'));
          await tester.pumpWidget(const SizedBox.shrink());
        });
      },
    );
  }

  testWidgets('failed completed playback can retry in the same player', (
    tester,
  ) async {
    await tester.runAsync(() async {
      await _open(tester, ReaderScenario.playbackError, locale: _hk);
      final play = find.byTooltip('播放已完成的朗讀');
      final error = find.text('無法播放已完成的音訊。');
      await tester.tap(play);
      await _waitFor(tester, error);
      await tester.tap(play);
      await _waitFor(tester, find.byTooltip('暫停已完成的朗讀'));
      expect(error, findsNothing);
      await tester.pumpWidget(const SizedBox.shrink());
    });
  });
}
