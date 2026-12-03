import 'dart:ffi';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/main.dart';

typedef _SetC = Void Function(Int32);
typedef _SetD = void Function(int);
typedef _GetC = Int32 Function();
typedef _GetD = int Function();

void main() {
  testWidgets(
    'callback failure is visible, discards partial output, and next read works',
    (tester) async {
      final lib = DynamicLibrary.open(Platform.environment['GGTTS_LIB']!);
      final mode = lib.lookupFunction<_SetC, _SetD>('fake_mode');
      final pushes = lib.lookupFunction<_GetC, _GetD>('fake_pushes');
      final root = Directory.systemTemp.createTempSync('ggtts-callback-ui-');
      Future<void> waitFor(Finder finder) async {
        for (var i = 0; i < 500 && finder.evaluate().isEmpty; i++) {
          await tester.runAsync(
            () => Future<void>.delayed(const Duration(milliseconds: 10)),
          );
          await tester.pump();
        }
        expect(finder, findsOneWidget);
      }

      Future<void> tap(String label) async {
        await tester.ensureVisible(find.text(label));
        await tester.tap(find.text(label));
        await tester.pump();
      }

      try {
        mode(4);
        await tester.pumpWidget(
          MaterialApp(
            home: ReadPage(
              prepare: (_) async => {
                'schema': <String, Object?>{},
                'capabilities': <String, Object?>{},
              },
              loadSettings: () async => {},
              readDirectory: () async => root,
            ),
          ),
        );
        await waitFor(find.text('Model ready.'));
        await tap('Speak');
        await waitFor(find.text('Read failed.'));
        await tap('Technical details');
        expect(
          find.textContaining('Audio sample rate changed during the read.'),
          findsOneWidget,
        );
        expect(find.text('Save read'), findsNothing);
        expect(
          pushes(),
          greaterThan(0),
          reason: 'first callback reached audio',
        );
        expect(root.listSync(), isEmpty);
        // The failure message can appear before the recovery scan and control
        // cleanup finish. Retry only once the button can accept the tap.
        final speak = find.widgetWithText(FilledButton, 'Speak');
        await waitFor(speak);
        for (
          var i = 0;
          i < 500 && tester.widget<FilledButton>(speak).onPressed == null;
          i++
        ) {
          await tester.runAsync(
            () => Future<void>.delayed(const Duration(milliseconds: 10)),
          );
          await tester.pump();
        }
        expect(tester.widget<FilledButton>(speak).onPressed, isNotNull);
        mode(2);
        await tap('Speak');
        await waitFor(find.text('Ready to save'));
        // The real fixture callback hands off 2048 PCM frames; the same read's
        // UI receives its sampled spectrum, including silent-but-valid PCM.
        await tap('Details');
        await waitFor(find.byKey(const Key('spectrum_1')));
        expect(find.textContaining('Frequency samples:'), findsOneWidget);
        final discard = find.widgetWithText(TextButton, 'Discard read');
        await waitFor(discard);
        // Completion is displayed before the control isolate has closed. Wait
        // until cleanup makes the action usable, not merely visible.
        for (
          var i = 0;
          i < 500 && tester.widget<TextButton>(discard).onPressed == null;
          i++
        ) {
          await tester.runAsync(
            () => Future<void>.delayed(const Duration(milliseconds: 10)),
          );
          await tester.pump();
        }
        expect(tester.widget<TextButton>(discard).onPressed, isNotNull);
        await tap('Discard read');
        await waitFor(find.text('Read discarded.'));
      } finally {
        await tester.pumpWidget(const SizedBox());
        root.deleteSync(recursive: true);
      }
    },
    skip:
        !(Platform.isLinux &&
            Platform.environment["GGTTS_READ_NATIVE_FIXTURE"] == "1"),
  );
}
