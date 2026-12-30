import 'dart:io';

import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/settings_page.dart';
import 'package:ggtts_app/settings_store.dart';

void main() {
  testWidgets(
    'Reliability: Hong Kong Settings displays the offline MIT notice',
    (tester) async {
      final root = Directory.systemTemp.createTempSync('licences-');
      addTearDown(() => root.deleteSync(recursive: true));
      await tester.pumpWidget(
        MaterialApp(
          locale: const Locale.fromSubtags(
            languageCode: 'zh',
            scriptCode: 'Hant',
            countryCode: 'HK',
          ),
          localizationsDelegates: [
            AppLocalizations.delegate,
            ...GlobalMaterialLocalizations.delegates,
          ],
          supportedLocales: AppLocalizations.supportedLocales,
          home: SettingsPage(
            store: SettingsStore(File('${root.path}/settings.json')),
            loadModels: () async => legacyModels,
          ),
        ),
      );
      for (
        var i = 0;
        i < 100 && find.text('關於 ggtts').evaluate().isEmpty;
        i++
      ) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 10)),
        );
        await tester.pump();
      }
      expect(
        find.text('關於 ggtts'),
        findsOneWidget,
        reason: 'Settings must expose Licences',
      );
      await tester.ensureVisible(find.text('關於 ggtts'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('關於 ggtts'));
      await tester.pumpAndSettle();

      expect(find.text('此模型沒有提供檔案授權資料。'), findsOneWidget);
      expect(find.text('第三方聲明'), findsOneWidget);
      final notice = find.text('ggtts · MIT');
      expect(notice, findsOneWidget);
      await tester.tap(notice);
      await tester.pumpAndSettle();
      expect(
        find.textContaining('Copyright (c) 2026 dandelion-love'),
        findsOneWidget,
      );
    },
  );
}
