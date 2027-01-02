import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/settings_store.dart';
import 'package:material_ui/material_ui.dart';

class _Settings extends SettingsStore {
  _Settings() : super(File('/unused'));
  @override
  Future<Map<String, Object?>> load() async => {};
}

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
          loadCatalogOverride: () async => [],
          openSettingsStore: () async => _Settings(),
          prepare: (_) async => {
            'schema': <String, Object?>{},
            'capabilities': <String, Object?>{},
          },
        ),
      ),
    );
    await tester.pumpAndSettle();
  }

  testWidgets('Settings holds About, the benchmark and listening tests', (
    tester,
  ) async {
    await pump(tester);
    final bar = tester.widget<AppBar>(find.byType(AppBar));
    expect(bar.actions, hasLength(2));
    expect(find.byTooltip('Saved reads'), findsOneWidget);
    expect(find.byTooltip('Settings'), findsOneWidget);
    expect(find.text('Benchmark current model'), findsNothing);
    await tester.tap(find.byTooltip('Settings'));
    await tester.pumpAndSettle();
    for (final tool in [
      'Playback diagnostics',
      'Benchmark current model',
      'Listening tests',
      'About ggtts',
    ]) {
      expect(find.text(tool), findsOneWidget, reason: tool);
    }
    await tester.ensureVisible(find.text('Listening tests'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Listening tests'));
    await tester.pumpAndSettle();
    expect(find.textContaining('invited you'), findsOneWidget);
    await tester.pageBack();
    await tester.pumpAndSettle();
    final trace = find.byKey(const Key('playback_diagnostics'));
    await tester.ensureVisible(trace);
    await tester.pumpAndSettle();
    await tester.tap(trace);
    await tester.pumpAndSettle();
    expect(tester.widget<SwitchListTile>(trace).value, isTrue);
    // It is kept by the reader, with nothing to save on the way out.
    await tester.pageBack();
    await tester.pumpAndSettle();
    await tester.tap(find.byTooltip('Settings'));
    await tester.pumpAndSettle();
    expect(tester.widget<SwitchListTile>(trace).value, isTrue);
    final benchmark = find.byKey(const Key('open_benchmark'));
    await tester.ensureVisible(benchmark);
    await tester.pumpAndSettle();
    await tester.tap(benchmark);
    await tester.pumpAndSettle();
    expect(find.text('Benchmark this model'), findsOneWidget);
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
    expect(find.byTooltip('已儲存的朗讀'), findsOneWidget);
  });
}
