import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/completed_read_player.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:ggtts_widgetbook/books_preview.dart';
import 'package:ggtts_widgetbook/preview_files.dart';
import 'package:material_ui/material_ui.dart';

const _piece = Duration(milliseconds: 1500);

Future<void> _open(
  WidgetTester tester,
  BooksScenario scenario, {
  bool hk = false,
}) async {
  tester.view.physicalSize = const Size(410, 900);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    MaterialApp(
      locale: hk
          ? const Locale.fromSubtags(
              languageCode: 'zh',
              scriptCode: 'Hant',
              countryCode: 'HK',
            )
          : const Locale('en'),
      supportedLocales: AppLocalizations.supportedLocales,
      localizationsDelegates: [
        AppLocalizations.delegate,
        ...GlobalMaterialLocalizations.delegates,
      ],
      home: BooksPreview(key: ValueKey(scenario), scenario: scenario),
    ),
  );
  await tester.pump();
}

Future<void> _tap(WidgetTester tester, Finder finder) async {
  await tester.tap(finder);
  await tester.pump();
}

final _next = find.byTooltip('Next chapter');
final _previous = find.byTooltip('Previous chapter');
final _player = find.byType(CompletedReadPlayer);

void main() {
  usePreviewFiles();
  for (final hk in [false, true]) {
    for (final scenario in BooksScenario.values) {
      testWidgets('${scenario.title} opens, Hong Kong: $hk', (tester) async {
        await _open(tester, scenario, hk: hk);
        expect(
          find.textContaining(
            '${scenario == BooksScenario.search || scenario == BooksScenario.open || scenario == BooksScenario.restart ? 1 : 3} / 4${hk ? ' 章' : ' ·'}',
          ),
          findsOneWidget,
        );
        expect(tester.takeException(), isNull);
        await tester.pumpWidget(const SizedBox.shrink());
      });
    }
  }

  testWidgets('The reading goes along to the chapter that is chosen', (
    tester,
  ) async {
    await _open(tester, BooksScenario.restart);
    await _tap(tester, _next);
    await _tap(tester, _next);
    expect(find.text('3 / 4 · The harbour'), findsOneWidget);
    expect(find.text('Stop'), findsOneWidget);
    for (var i = 0; i < 4; i++) {
      await tester.pump(_piece);
    }
    // Only the last choice was read to its end.
    expect(find.text('1 of 4 chapters have audio'), findsOneWidget);
    expect(_player, findsOneWidget);
    await _tap(tester, _previous);
    expect(_player, findsNothing);
    expect(find.text('Speak'), findsOneWidget);
  });

  testWidgets('The list marks the chapters that have audio', (tester) async {
    await _open(tester, BooksScenario.search);
    await tester.tap(find.byKey(const Key('chapter')));
    await tester.pumpAndSettle();
    expect(find.text('Has audio'), findsNWidgets(2));
    await tester.tap(find.byKey(const ValueKey('chapter_option_3')));
    await tester.pumpAndSettle();
    expect(find.text('4 / 4 · Home'), findsOneWidget);
    expect(_player, findsOneWidget);
  });

  testWidgets('A playing recording hands over to the next chapter\'s own', (
    tester,
  ) async {
    await tester.runAsync(() async {
      Future<void> waitFor(Finder finder) async {
        final end = DateTime.now().add(const Duration(seconds: 3));
        while (finder.evaluate().isEmpty) {
          if (DateTime.now().isAfter(end)) fail('Timed out for $finder');
          await Future<void>.delayed(const Duration(milliseconds: 10));
          await tester.pump();
        }
      }

      await _open(tester, BooksScenario.audio);
      await _tap(tester, find.byTooltip('Play completed read'));
      await waitFor(find.byTooltip('Pause completed read'));
      await _tap(tester, _next);
      await waitFor(find.text('4 / 4 · Home'));
      await waitFor(find.byTooltip('Pause completed read'));
      expect(find.text('Stop'), findsNothing);
      await tester.pumpWidget(const SizedBox.shrink());
    });
  });

  testWidgets(
    'Full screen plays a chapter that has audio and reads one that has none',
    (tester) async {
      await _open(tester, BooksScenario.fullScreen);
      expect(_player, findsOneWidget);
      expect(find.text('Speak'), findsNothing);
      await _tap(tester, _next);
      expect(_player, findsNothing);
      expect(find.text('Speak'), findsOneWidget);
      await _tap(tester, _previous);
      expect(_player, findsOneWidget);
      await _tap(tester, find.byTooltip('Leave focus mode'));
      expect(find.text('The Lantern Cat'), findsOneWidget);
    },
  );

  testWidgets('A render stays at its chapter while another one is on screen', (
    tester,
  ) async {
    await _open(tester, BooksScenario.rendering);
    await _tap(tester, _next);
    expect(find.text('Stop'), findsOneWidget);
    for (var i = 0; i < 4; i++) {
      await tester.pump(_piece);
    }
    expect(find.text('4 / 4 · Home'), findsOneWidget);
    expect(_player, findsNothing);
    await _tap(tester, _previous);
    expect(_player, findsOneWidget);
  });
}
