import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/main.dart';

// Opt in with a built DLL and an isolated cache. The caller controls whether the
// cache contains the pinned model; this test never authorizes a download.
void main() {
  final env = Platform.environment;
  final enabled =
      Platform.isWindows &&
      [
        'GGTTS_LIB',
        'GGTTS_CACHE_DIR',
        'GGTTS_TEST_CACHE_STATE',
      ].every((key) => env[key]?.isNotEmpty ?? false);
  testWidgets(
    'real engine prepares cache offline or asks only for missing files',
    (tester) async {
      final expectMissing = env['GGTTS_TEST_CACHE_STATE'] == 'missing';
      expect(['missing', 'present'], contains(env['GGTTS_TEST_CACHE_STATE']));
      await tester.pumpWidget(
        MaterialApp(home: ReadPage(loadSettings: () async => {})),
      );
      final expected = find.text(
        expectMissing ? 'Download missing model files' : 'Model ready.',
      );
      for (var n = 0; n < 900 && expected.evaluate().isEmpty; n++) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 100)),
        );
        await tester.pump();
      }
      expect(expected, findsOneWidget);
      expect(find.textContaining(env['GGTTS_CACHE_DIR']!), findsWidgets);
      if (!expectMissing) {
        expect(find.text('Download missing model files'), findsNothing);
      }
      await tester.pumpWidget(const SizedBox());
    },
    timeout: const Timeout(Duration(minutes: 3)),
    skip: !enabled,
  );
}
