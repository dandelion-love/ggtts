import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:ggtts_widgetbook/cloning_preview.dart';
import 'package:ggtts_widgetbook/preview_files.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  usePreviewFiles();
  late WidgetTester t;
  Future<void> show(
    WidgetTester tester,
    CloningScenario scenario, {
    bool hk = false,
  }) async {
    t = tester;
    t.view.physicalSize = const Size(410, 900);
    t.view.devicePixelRatio = 1;
    addTearDown(t.view.reset);
    await t.pumpWidget(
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
        home: CloningPreview(key: ValueKey(scenario), scenario: scenario),
      ),
    );
    await t.pumpAndSettle();
  }

  Future<void> tap(String text) async {
    if (find.text(text).evaluate().isEmpty) {
      await t.scrollUntilVisible(
        find.text(text),
        160,
        scrollable: find.byType(Scrollable).first,
      );
    }
    final f = find.text(text).last;
    await t.ensureVisible(f);
    await t.pumpAndSettle();
    await t.tap(f);
    await t.pumpAndSettle();
  }

  Future<void> icon(String text) async {
    await t.tap(find.byTooltip(text));
    await t.pumpAndSettle();
  }

  Future<void> words() async {
    await t.enterText(find.byType(TextField).last, 'Morning');
    FocusManager.instance.primaryFocus?.unfocus();
    await t.pumpAndSettle();
  }

  testWidgets('Open the Voice menu', (tester) async {
    await show(tester, CloningScenario.picker);
    await tap('Model default');
    await tap('Add or manage voices…');
    expect(find.text('Voice cloning'), findsOneWidget);
  });
  testWidgets('Choose a recording method', (tester) async {
    await show(tester, CloningScenario.library);
    expect(find.text('Record a voice'), findsOneWidget);
    expect(find.text('Import a recording'), findsOneWidget);
  });
  testWidgets('Read a guided prompt', (tester) async {
    await show(tester, CloningScenario.guided);
    await icon('Start recording');
    await icon('Stop recording');
    await tap('Continue');
    expect(find.text('Review voice'), findsOneWidget);
  });
  testWidgets('Pair audio with text', (tester) async {
    await show(tester, CloningScenario.importClip);
    await tap('Choose audio file');
    await tap('Continue');
    expect(find.text('Review voice'), findsNothing);
    await words();
    await tap('Continue');
    expect(find.text('Review voice'), findsOneWidget);
  });
  testWidgets('Recover from denied access', (tester) async {
    await show(tester, CloningScenario.denied);
    await icon('Start recording');
    expect(find.textContaining('Allow microphone'), findsOneWidget);
    await t.pageBack();
    await t.pumpAndSettle();
    await tap('Import a recording');
    expect(find.text('Choose audio file'), findsOneWidget);
  });
  testWidgets('Review the words and consent', (tester) async {
    await show(tester, CloningScenario.review);
    expect(find.text('Review voice'), findsOneWidget);
    await t.enterText(find.byType(TextField).first, 'Morning');
    await t.tap(find.byType(Checkbox));
    await t.pumpAndSettle();
    await t.enterText(find.byType(TextField).last, 'Corrected');
    await t.pumpAndSettle();
    expect(t.widget<Checkbox>(find.byType(Checkbox)).value, isFalse);
    await t.tap(find.byType(Checkbox));
    await t.pumpAndSettle();
    await tap('Save reference');
    expect(find.text('Morning'), findsOneWidget);
  });
  testWidgets('Select a saved reference', (tester) async {
    await show(tester, CloningScenario.saved);
    await tap('Use');
    expect(find.text('Morning'), findsOneWidget);
    expect(find.text('Use'), findsNothing);
  });
  testWidgets('Keep a reference after failure', (tester) async {
    await show(tester, CloningScenario.missing);
    await tap('Use');
    expect(find.textContaining('Could not prepare'), findsOneWidget);
    expect(find.text('Morning'), findsOneWidget);
    await t.pageBack();
    await t.pumpAndSettle();
    expect(find.text('Model default'), findsOneWidget);
  });
  testWidgets('Return to a model voice', (tester) async {
    await show(tester, CloningScenario.reset);
    await tap('Morning');
    await tap('Model default');
    expect(find.text('Morning'), findsNothing);
    await tap('Model default');
    await tap('Add or manage voices…');
    expect(find.text('Morning'), findsOneWidget);
  });
  testWidgets('Hong Kong Chinese recovery states', (tester) async {
    await show(tester, CloningScenario.denied, hk: true);
    await icon('開始錄音');
    expect(find.textContaining('請允許'), findsOneWidget);
    await show(tester, CloningScenario.importClip, hk: true);
    await tap('選擇音訊檔案');
    await tap('繼續');
    expect(find.byType(Checkbox), findsNothing);
    await show(tester, CloningScenario.missing, hk: true);
    await tap('使用');
    expect(find.textContaining('無法準備'), findsOneWidget);
  });
}
