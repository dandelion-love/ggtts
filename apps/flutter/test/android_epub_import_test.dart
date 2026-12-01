import 'dart:async';
import 'dart:io';

import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/main.dart';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/android_epub_import.dart';
import 'package:ggtts_app/android_epub_inspection.dart';

const valid =
    '''{"format":"ggtts-book-chapters/1","chapters":[{"title":"One","skippable":false,"blocks":[{"text":"Hello"}],"chunks":[{"paragraph":0}]}]}''';

void main() {
  test(
    'cancelled picker late result is cleaned without invoking native',
    () async {
      final picked = Completer<Map<String, Object?>?>();
      final events = <String>[];
      final operation = AndroidEpubImport(
        pick: () => picked.future,
        release: (handle) async {
          events.add('release:$handle');
          return true;
        },
        cancelPicker: () async {
          events.add('cancel-picker');
        },
        inspector: () => throw StateError('must not inspect'),
      );
      final result = operation.run();
      operation.cancel();
      picked.complete({'handle': 'owned', 'path': 'snapshot'});
      expect(await result, isNull);
      expect(events, ['cancel-picker', 'release:owned']);
    },
  );

  test(
    'cancel during worker keeps snapshot and token until worker returns',
    () async {
      final native = Completer<String>();
      final events = <String>[];
      final inspection = AndroidEpubInspection.forTesting(
        () => 5,
        (id) => events.add('signal:$id'),
        (id) => events.add('free:$id'),
        (_, _) => native.future,
      );
      final operation = AndroidEpubImport(
        pick: () async => {'handle': 'owned', 'path': 'snapshot'},
        release: (handle) async {
          events.add('release:$handle');
          return true;
        },
        cancelPicker: () async {},
        inspector: () => inspection,
      );
      final result = operation.run();
      await Future<void>.delayed(Duration.zero);
      final expectation = expectLater(result, throwsStateError);
      operation.cancel();
      expect(events, ['signal:5']);
      native.complete(valid);
      await expectation;
      expect(events, ['signal:5', 'free:5', 'release:owned']);
    },
  );

  test('snapshot cleanup failure is surfaced after cancellation', () async {
    final picked = Completer<Map<String, Object?>?>();
    final operation = AndroidEpubImport(
      pick: () => picked.future,
      release: (_) async => false,
      cancelPicker: () async {},
    );
    final result = operation.run();
    operation.cancel();
    picked.complete({'handle': 'owned', 'path': 'snapshot'});
    await expectLater(result, throwsA(isA<EpubSnapshotCleanupException>()));
  });
  test(
    'native and snapshot cleanup failures remain visible together',
    () async {
      final operation = AndroidEpubImport(
        pick: () async => {'handle': 'owned', 'path': 'snapshot'},
        release: (_) async => false,
        cancelPicker: () async {},
        inspector: () => AndroidEpubInspection.forTesting(
          () => 8,
          (_) {},
          (_) {},
          (_, _) async => throw StateError('native failure'),
        ),
      );
      await expectLater(
        operation.run(),
        throwsA(
          predicate(
            (error) =>
                error is EpubSnapshotCleanupException &&
                error.toString().contains('native failure') &&
                error.toString().contains('temporary EPUB snapshot'),
          ),
        ),
      );
    },
  );

  testWidgets(
    'cancelled native import reports failed cleanup and preserves draft',
    (tester) async {
      final root = Directory.systemTemp.createTempSync('ggtts-epub-ui-');
      final native = Completer<String>();
      final events = <String>[];
      final operation = AndroidEpubImport(
        pick: () async => {'handle': 'owned', 'path': 'snapshot'},
        release: (handle) async {
          events.add('release');
          return false;
        },
        cancelPicker: () async {},
        inspector: () => AndroidEpubInspection.forTesting(
          () => 5,
          (_) => events.add('signal'),
          (_) => events.add('free'),
          (_, _) => native.future,
        ),
      );
      try {
        await tester.pumpWidget(
          MaterialApp(
            home: ReadPage(
              prepare: (_) async => {
                'schema': <String, Object?>{},
                'capabilities': <String, Object?>{},
              },
              loadSettings: () async => {},
              readDirectory: () async => root,
              androidEpubImport: () => operation,
            ),
          ),
        );
        await tester.pumpAndSettle();
        final text = tester
            .widget<TextField>(find.byKey(const Key('text')))
            .controller!
            .text;
        await tester.tap(find.byTooltip('Open EPUB'));
        await tester.pump();
        await tester.pump();
        await tester.ensureVisible(find.text('Stop EPUB import'));
        await tester.tap(find.text('Stop EPUB import'));
        await tester.pump();
        expect(events, ['signal']);
        native.complete(valid);
        await tester.pump();
        await tester.pump();
        expect(events, ['signal', 'free', 'release']);
        expect(
          find.textContaining('could not remove the temporary EPUB snapshot'),
          findsOneWidget,
        );
        expect(
          tester
              .widget<TextField>(find.byKey(const Key('text')))
              .controller!
              .text,
          text,
        );
      } finally {
        await tester.pumpWidget(const SizedBox());
        root.deleteSync(recursive: true);
      }
    },
  );
}
