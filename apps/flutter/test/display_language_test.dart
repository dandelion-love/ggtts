import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/app_strings.dart';
import 'package:ggtts_app/display_language.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/settings_page.dart';
import 'package:ggtts_app/settings_store.dart';
import 'package:material_ui/material_ui.dart';

Future<void> waitFor(WidgetTester tester, bool Function() found) async {
  for (var i = 0; i < 100; i++) {
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 10)),
    );
    await tester.pump();
    if (found()) return;
  }
  fail('Display-language settings did not settle');
}

void main() {
  test('only known display language tags are restored', () {
    expect(DisplayLanguage.fromStored(null), DisplayLanguage.english);
    expect(DisplayLanguage.fromStored('zh-CN'), DisplayLanguage.english);
    expect(DisplayLanguage.fromStored('zh-Hant-HK'), DisplayLanguage.hongKong);
  });

  testWidgets(
    'English defaults on a Chinese system and Hong Kong persists independently',
    (tester) async {
      final platform = tester.binding.platformDispatcher;
      platform.localesTestValue = const [
        Locale.fromSubtags(
          languageCode: 'zh',
          scriptCode: 'Hant',
          countryCode: 'HK',
        ),
      ];
      addTearDown(platform.clearLocalesTestValue);

      final directory = Directory.systemTemp.createTempSync(
        'ggtts-ui-language-',
      );
      addTearDown(() => directory.deleteSync(recursive: true));
      final preferences = SettingsStore(
        File('${directory.path}/reader-ui.json'),
      );
      final engineFile = File('${directory.path}/options.json');
      const original =
          '{"load":{"engine":"qwen3-tts","speaker":"hk_voice_343","language":"yue"}}';
      engineFile.writeAsStringSync(original);

      Widget app() => ReadApp(
        openDisplaySettings: () async => preferences,
        home: SettingsPage(
          store: SettingsStore(engineFile),
          loadModels: () async => [],
        ),
      );

      await tester.pumpWidget(app());
      final picker = find.byKey(const Key('display_language'));
      await waitFor(
        tester,
        () =>
            picker.evaluate().isNotEmpty &&
            tester.widget<DropdownButton<DisplayLanguage>>(picker).onChanged !=
                null,
      );
      expect(find.text('Settings'), findsOneWidget);
      expect(
        Localizations.localeOf(tester.element(picker)),
        const Locale('en'),
      );
      expect(find.text('Display language'), findsOneWidget);
      expect(preferences.file.existsSync(), isFalse);

      await tester.tap(picker);
      await tester.pumpAndSettle();
      await tester.tap(
        find.text('\u7e41\u9ad4\u4e2d\u6587\uff08\u9999\u6e2f\uff09').last,
      );
      await tester.pumpAndSettle();
      await waitFor(
        tester,
        () => find.text('\u8a2d\u5b9a').evaluate().isNotEmpty,
      );
      expect(
        Localizations.localeOf(tester.element(picker)),
        DisplayLanguage.hongKong.locale,
      );
      expect(find.text('\u986f\u793a\u8a9e\u8a00'), findsOneWidget);
      expect(find.text('\u5132\u5b58\u8a2d\u5b9a'), findsOneWidget);
      expect(engineFile.readAsStringSync(), original);
      expect(
        preferences.file.readAsStringSync(),
        '{"display_language":"zh-Hant-HK"}',
      );

      await tester.pumpWidget(const SizedBox());
      await tester.pumpWidget(app());
      await waitFor(
        tester,
        () =>
            find.text('\u8a2d\u5b9a').evaluate().isNotEmpty &&
            picker.evaluate().isNotEmpty,
      );
      expect(
        Localizations.localeOf(tester.element(picker)),
        DisplayLanguage.hongKong.locale,
      );
      expect(engineFile.readAsStringSync(), original);

      await tester.tap(picker);
      await tester.pumpAndSettle();
      await tester.tap(find.text('English').last);
      await tester.pumpAndSettle();
      await waitFor(tester, () => find.text('Settings').evaluate().isNotEmpty);
      expect(preferences.file.readAsStringSync(), '{"display_language":"en"}');
    },
  );

  testWidgets(
    'a corrupt UI preference keeps English and is not silently replaced',
    (tester) async {
      final platform = tester.binding.platformDispatcher;
      platform.localesTestValue = const [Locale('en', 'US')];
      addTearDown(platform.clearLocalesTestValue);
      final directory = Directory.systemTemp.createTempSync(
        'ggtts-corrupt-ui-language-',
      );
      addTearDown(() => directory.deleteSync(recursive: true));
      final preferences = File('${directory.path}/reader-ui.json')
        ..writeAsStringSync('{broken');
      await tester.pumpWidget(
        ReadApp(
          openDisplaySettings: () async => SettingsStore(preferences),
          home: SettingsPage(
            store: SettingsStore(File('${directory.path}/options.json')),
            loadModels: () async => [],
          ),
        ),
      );
      final picker = find.byKey(const Key('display_language'));
      await waitFor(
        tester,
        () =>
            picker.evaluate().isNotEmpty &&
            tester.widget<DropdownButton<DisplayLanguage>>(picker).onChanged !=
                null,
      );
      expect(
        Localizations.localeOf(tester.element(picker)),
        const Locale('en'),
      );
      expect(find.text('Settings'), findsOneWidget);
      expect(preferences.readAsStringSync(), '{broken');
    },
  );

  testWidgets('isolated views use generated English without custom delegates', (
    tester,
  ) async {
    await tester.pumpWidget(
      MaterialApp(
        home: Builder(
          builder: (context) => Text(appStrings(context).settingsTitle),
        ),
      ),
    );
    expect(find.text('Settings'), findsOneWidget);
  });
}
