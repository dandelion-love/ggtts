import 'dart:io';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/app_build.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:ggtts_app/licence_page.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/settings_page.dart';
import 'package:ggtts_app/settings_store.dart';

class _Settings extends SettingsStore {
  _Settings() : super(File('/unused'));
  @override
  Future<Map<String, Object?>> load() async => {};
}

void main() {
  test('bundled notices match the repository texts', () {
    for (final path in [
      'LICENSE',
      'licenses/Apache-2.0.txt',
      'licenses/chiron-go-round-tc-OFL-1.1.txt',
      'THIRD_PARTY.md',
    ]) {
      expect(
        File('assets/licences/${path.split('/').last}').readAsLinesSync(),
        File('../../$path').readAsLinesSync(),
      );
    }
  });

  testWidgets('the information page starts with the version and build', (
    tester,
  ) async {
    Future<void> show(AppBuild app) async {
      await tester.pumpWidget(
        MaterialApp(
          home: LicencePage(
            key: UniqueKey(),
            models: const [],
            loadBuild: () async => app,
          ),
        ),
      );
      await tester.pumpAndSettle();
    }

    await show((version: '1.1.6', build: '100100699'));
    expect(find.text('ggtts 1.1.6'), findsOneWidget);
    expect(find.text('Build 100100699'), findsOneWidget);
    expect(
      tester.getTopLeft(find.text('ggtts 1.1.6')).dy,
      lessThan(tester.getTopLeft(find.text('ggtts · MIT')).dy),
    );
    await show((version: null, build: null));
    expect(find.text('Development build'), findsOneWidget);
  });

  testWidgets('Android names its installed version and build', (tester) async {
    const channel = MethodChannel('ggtts/app_update');
    final messenger = tester.binding.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(
      channel,
      (call) async => {'version': '1.1.6', 'build': '100100699'},
    );
    addTearDown(() => messenger.setMockMethodCallHandler(channel, null));
    expect(await loadAppBuild(android: true), (
      version: '1.1.6',
      build: '100100699',
    ));
    messenger.setMockMethodCallHandler(
      channel,
      (call) => throw MissingPluginException(),
    );
    expect(await loadAppBuild(android: true), (version: null, build: null));
  });

  testWidgets('Reader opens offline licences and model sources', (
    tester,
  ) async {
    final root = Directory.systemTemp.createTempSync('licences-');
    addTearDown(() => root.deleteSync(recursive: true));
    final model = PublishedModel(
      id: 'test',
      title: 'Test model',
      description: '',
      engine: 'test',
      sizeBytes: 1,
      voices: 1,
      isDefault: true,
      files: [
        PublishedModelFile(
          role: 'model',
          filename: 'test.gguf',
          url: Uri.parse('https://example.org/test.gguf'),
          sizeBytes: 1,
          sha256: '0' * 64,
          licence: 'Test terms',
        ),
      ],
    );
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          loadCatalogOverride: () async => [model],
          prepare: (_) async => {
            'schema': <String, Object?>{},
            'capabilities': <String, Object?>{},
          },
          loadSettings: () async => {},
          openSettingsStore: () async => _Settings(),
          readDirectory: () async => root,
        ),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.byTooltip('Settings'));
    await tester.pumpAndSettle();
    await tester.ensureVisible(find.text('About ggtts'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('About ggtts'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('ggtts · MIT'));
    await tester.pumpAndSettle();
    expect(
      find.textContaining('Copyright (c) 2026 dandelion-love'),
      findsOneWidget,
    );
    await tester.pageBack();
    await tester.pumpAndSettle();
    expect(find.text('Test terms'), findsOneWidget);
    await tester.tap(find.text('Test model'));
    await tester.pumpAndSettle();
    expect(find.text('test.gguf'), findsOneWidget);
    expect(
      find.textContaining('https://example.org/test.gguf'),
      findsOneWidget,
    );
    await tester.tap(find.text('Flutter and package licences'));
    await tester.pumpAndSettle();
    expect(find.byType(LicensePage), findsOneWidget);
    await tester.pumpWidget(const SizedBox());
  });

  testWidgets('Hong Kong Settings opens licences without model metadata', (
    tester,
  ) async {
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
    for (var i = 0; i < 100 && find.text('關於 ggtts').evaluate().isEmpty; i++) {
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 10)),
      );
      await tester.pump();
    }
    await tester.ensureVisible(find.text('關於 ggtts'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('關於 ggtts'));
    await tester.pumpAndSettle();
    expect(find.byType(LicencePage), findsOneWidget);
    expect(find.text('此模型沒有提供檔案授權資料。'), findsOneWidget);
    expect(find.text('第三方聲明'), findsOneWidget);
    expect(find.text('ggtts · MIT'), findsOneWidget);
  });
}
