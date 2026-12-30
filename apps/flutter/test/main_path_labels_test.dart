import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:ggtts_app/main.dart';
import 'package:material_ui/material_ui.dart';

/// The labels a person meets on the reader's main paths (#1457).
void main() {
  Future<void> pump(WidgetTester tester, {Locale? locale}) async {
    await tester.pumpWidget(
      MaterialApp(
        locale: locale,
        localizationsDelegates: const [
          AppLocalizations.delegate,
          ...GlobalMaterialLocalizations.delegates,
        ],
        supportedLocales: AppLocalizations.supportedLocales,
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
  }

  testWidgets('the toolbar menu holds the benchmark and listening tests', (
    tester,
  ) async {
    await pump(tester);
    expect(find.byTooltip('About ggtts'), findsOneWidget);
    expect(find.byTooltip('Settings'), findsOneWidget);
    expect(find.text('Benchmark current model'), findsNothing);
    await tester.tap(find.byKey(const Key('reader_menu')));
    await tester.pumpAndSettle();
    expect(find.text('Benchmark current model'), findsOneWidget);
    await tester.tap(find.text('Listening tests'));
    await tester.pumpAndSettle();
    expect(find.textContaining('invited you'), findsOneWidget);
  });

  testWidgets('a ready page says how Speak and Render differ', (tester) async {
    await pump(tester);
    expect(find.byKey(const Key('speak_or_render')), findsOneWidget);
  });

  testWidgets('Hong Kong labels are written Chinese', (tester) async {
    await pump(
      tester,
      locale: const Locale.fromSubtags(
        languageCode: 'zh',
        scriptCode: 'Hant',
        countryCode: 'HK',
      ),
    );
    expect(find.byTooltip('關於 ggtts'), findsOneWidget);
    expect(find.byTooltip('已儲存的朗讀'), findsOneWidget);
  });
}
