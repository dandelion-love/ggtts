import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/app_title.dart';
import 'package:ggtts_app/display_language.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:ggtts_app/main.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  test('bundled Chiron GoRound TC subset font exists and stays compact', () {
    final font = File('assets/fonts/ChironGoRoundTC-700B-subset.ttf');
    expect(font.existsSync(), isTrue);
    expect(font.lengthSync(), greaterThan(1024));
    expect(font.lengthSync(), lessThan(10 * 1024));
  });

  testWidgets('English UI keeps plain ggtts AppBar title without pig snout', (
    tester,
  ) async {
    await tester.pumpWidget(
      MaterialApp(
        locale: DisplayLanguage.english.locale,
        localizationsDelegates: [
          AppLocalizations.delegate,
          ...GlobalMaterialLocalizations.delegates,
        ],
        supportedLocales: DisplayLanguage.values.map((l) => l.locale),
        home: const Scaffold(appBar: _TestAppBar()),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('ggtts'), findsOneWidget);
    expect(find.byKey(const Key('pig_snout_mark')), findsNothing);
    expect(find.byKey(const Key('app_title_hk')), findsNothing);
  });

  testWidgets(
    'Hong Kong UI renders 豬豬TTS lockup with ChironGoRoundTC and pig snout in light and dark themes',
    (tester) async {
      tester.view.devicePixelRatio = 1;
      tester.view.physicalSize = const Size(360, 780);
      addTearDown(tester.view.reset);

      for (final brightness in [Brightness.light, Brightness.dark]) {
        await tester.pumpWidget(
          MaterialApp(
            key: ValueKey(brightness),
            locale: DisplayLanguage.hongKong.locale,
            localizationsDelegates: [
              AppLocalizations.delegate,
              ...GlobalMaterialLocalizations.delegates,
            ],
            supportedLocales: DisplayLanguage.values.map((l) => l.locale),
            theme: ThemeData(
              colorSchemeSeed: Colors.teal,
              brightness: brightness,
              useMaterial3: true,
            ),
            builder: (context, child) => MediaQuery(
              data: MediaQuery.of(context)
                  .copyWith(textScaler: const TextScaler.linear(1.6)),
              child: child!,
            ),
            home: ReadPage(
              loadSettings: () async => {},
              prepare: (_) async => {
                'schema': <String, Object?>{},
                'capabilities': <String, Object?>{},
              },
            ),
          ),
        );
        await tester.pumpAndSettle();

        expect(find.byKey(const Key('app_title_hk')), findsOneWidget);
        expect(find.byKey(const Key('pig_snout_mark')), findsOneWidget);
        expect(find.text('ggtts'), findsNothing);

        final rich = tester.widget<Text>(
          find.descendant(
            of: find.byKey(const Key('app_title_hk')),
            matching: find.byType(Text),
          ),
        );
        expect(rich.semanticsLabel, '豬豬TTS');
        final span = rich.textSpan! as TextSpan;
        expect(span.style?.fontFamily, AppTitle.hongKongFontFamily);
        expect(span.toPlainText(), '豬豬 TTS');
        expect(tester.takeException(), isNull);
      }
    },
  );
}

class _TestAppBar extends StatelessWidget implements PreferredSizeWidget {
  const _TestAppBar();

  @override
  Size get preferredSize => const Size.fromHeight(kToolbarHeight);

  @override
  Widget build(BuildContext context) => AppBar(title: const AppTitle());
}
