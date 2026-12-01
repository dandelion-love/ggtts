import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/settings_store.dart';

// Opt in on Windows with GGTTS_SMOKE_MODEL, GGTTS_SMOKE_CODEC, GGTTS_LIB,
// and GGTTS_CACHE_DIR set to app-readable files and an isolated cache. This
// exercises Prepare only; it neither produces audio nor touches user settings.
void main() {
  final env = Platform.environment;
  final enabled =
      Platform.isWindows &&
      [
        'GGTTS_SMOKE_MODEL',
        'GGTTS_SMOKE_CODEC',
        'GGTTS_LIB',
        'GGTTS_CACHE_DIR',
      ].every((key) => env[key]?.isNotEmpty ?? false);
  testWidgets(
    'isolated saved selections drive the real engine',
    (tester) async {
      final temp = Directory.systemTemp.createTempSync('ggtts-saved-smoke-');
      final store = SettingsStore(File('${temp.path}/options.json'));
      final fakeModel = File('${temp.path}/invalid.gguf');
      fakeModel.writeAsStringSync('not a model');
      final model = Platform.environment['GGTTS_SMOKE_MODEL']!;
      final codec = Platform.environment['GGTTS_SMOKE_CODEC']!;
      final loaded = <Map<String, Object?>>[];
      Future<void> setSelection(String modelPath, String codecPath) async {
        await store.save({
          'load': {'model': modelPath, 'codec': codecPath, 'threads': 2},
        });
      }

      Future<void> waitFor(Finder finder) async {
        for (var n = 0; n < 900 && finder.evaluate().isEmpty; n++) {
          await tester.runAsync(
            () => Future<void>.delayed(const Duration(milliseconds: 100)),
          );
          await tester.pump();
        }
        expect(finder, findsOneWidget);
      }

      try {
        await tester.runAsync(() => setSelection(fakeModel.path, codec));
        await tester.pumpWidget(
          MaterialApp(
            home: ReadPage(
              loadSettings: () async {
                final document = await store.load();
                loaded.add(document);
                return document;
              },
            ),
          ),
        );
        await tester.tap(find.text('Allow downloads if needed'));
        await tester.tap(find.text('Prepare model'));
        await tester.pump();
        await waitFor(find.textContaining('Offline preparation failed.'));
        expect((loaded.last['load'] as Map)['model'], fakeModel.path);
        await tester.runAsync(() => setSelection(model, fakeModel.path));
        await tester.tap(find.text('Prepare model'));
        await tester.pump();
        await waitFor(find.textContaining('Offline preparation failed.'));
        expect((loaded.last['load'] as Map)['codec'], fakeModel.path);
        await tester.runAsync(() => setSelection(model, codec));
        await tester.tap(find.text('Prepare model'));
        await tester.pump();
        await waitFor(find.text('Model ready.'));
        expect((loaded.last['load'] as Map)['model'], model);
        expect((loaded.last['load'] as Map)['codec'], codec);
        expect(
          tester
              .widget<FilledButton>(find.widgetWithText(FilledButton, 'Speak'))
              .onPressed,
          isNotNull,
        );
      } finally {
        await tester.pumpWidget(const SizedBox());
        temp.deleteSync(recursive: true);
      }
    },
    timeout: const Timeout(Duration(minutes: 3)),
    skip: !enabled,
  );
}
