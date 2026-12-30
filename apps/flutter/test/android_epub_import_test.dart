import 'dart:async';
import 'dart:io';

import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/main.dart';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/android_book_export.dart';
import 'package:ggtts_app/android_epub_import.dart';
import 'package:ggtts_app/android_epub_inspection.dart';

import 'read_control_integration_test.dart' show MemoryReaderSettings;

const valid =
    '''{"format":"ggtts-book-chapters/1","chapters":[{"title":"One","skippable":false,"blocks":[{"text":"Hello"}],"chunks":[{"paragraph":0}]}]}''';

void main() {
  test(
    'the open book is kept, one at a time, before its snapshot goes',
    () async {
      final root = await Directory.systemTemp.createTemp('ggtts-keep-');
      addTearDown(() => root.delete(recursive: true));
      final support = Directory('${root.path}/support');
      final first = File('${root.path}/first')..writeAsStringSync('one');
      final second = File('${root.path}/second')..writeAsStringSync('two');
      final kept = await keepOpenBook(first.path, support);
      first.deleteSync();
      expect(File(kept!).readAsStringSync(), 'one');
      // A second copy leaves the first alone until its book is the open one.
      final next = await keepOpenBook(second.path, support);
      expect(File(kept).readAsStringSync(), 'one');
      await dropOpenBooks(support, open: next);
      expect(File(kept).existsSync(), isFalse);
      expect(File(next!).readAsStringSync(), 'two');
      // A copy that fails costs the export its shortcut, not the open.
      expect(await keepOpenBook('${root.path}/absent', support), isNull);
      await dropOpenBooks(support);
      expect(File(next).existsSync(), isFalse);
      // Nothing kept yet is nothing to drop.
      await dropOpenBooks(Directory('${root.path}/never'));
    },
  );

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
      await operation.cancel();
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
      await operation.cancel();
      expect(events, ['signal:5']);
      native.complete(valid);
      await expectation;
      expect(events, ['signal:5', 'free:5', 'release:owned']);
    },
  );

  test('failed cancellation retains ownership until worker returns', () async {
    final native = Completer<String>();
    final events = <String>[];
    final operation = AndroidEpubImport(
      pick: () async => {'handle': 'owned', 'path': 'snapshot'},
      release: (_) async {
        events.add('release');
        return true;
      },
      cancelPicker: () async => throw StateError('picker signal failed'),
      inspector: () => AndroidEpubInspection.forTesting(
        () => 5,
        (_) => throw StateError('native signal failed'),
        (_) => events.add('free'),
        (_, _) => native.future,
      ),
    );
    final result = operation.run();
    await Future<void>.delayed(Duration.zero);
    final resultCheck = expectLater(result, throwsStateError);
    await expectLater(
      operation.cancel(),
      throwsA(
        predicate(
          (error) =>
              error is EpubCancellationException &&
              error.toString().contains('native signal failed') &&
              error.toString().contains('picker signal failed'),
        ),
      ),
    );
    expect(events, isEmpty);
    native.complete(valid);
    await resultCheck;
    expect(events, ['free', 'release']);
  });

  test('snapshot cleanup failure is surfaced after cancellation', () async {
    final picked = Completer<Map<String, Object?>?>();
    final operation = AndroidEpubImport(
      pick: () => picked.future,
      release: (_) async => false,
      cancelPicker: () async {},
    );
    final result = operation.run();
    await operation.cancel();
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
    'failed cancellation signal is visible while worker remains active',
    (tester) async {
      final root = Directory.systemTemp.createTempSync('ggtts-epub-signal-');
      final native = Completer<String>();
      final events = <String>[];
      final operation = AndroidEpubImport(
        pick: () async => {'handle': 'owned', 'path': 'snapshot'},
        release: (_) async {
          events.add('release');
          return false;
        },
        cancelPicker: () async {},
        inspector: () => AndroidEpubInspection.forTesting(
          () => 5,
          (_) => throw StateError('signal failure'),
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
        await tester.tap(find.byTooltip('Open EPUB'));
        await tester.pump();
        await tester.pump();
        await tester.ensureVisible(find.text('Stop EPUB import'));
        await tester.tap(find.text('Stop EPUB import'));
        await tester.pump();
        await tester.pump();
        expect(find.textContaining('signal failure'), findsNothing);
        expect(
          find.text('Could not cancel the book import. Wait for it to finish.'),
          findsOneWidget,
        );
        await tester.ensureVisible(find.text('Technical details'));
        await tester.tap(find.text('Technical details'));
        await tester.pump();
        expect(find.textContaining('signal failure'), findsOneWidget);
        expect(events, isEmpty);
        native.complete(valid);
        await tester.pump();
        await tester.pump();
        expect(events, ['free', 'release']);
        expect(find.textContaining('signal failure'), findsOneWidget);
        expect(find.textContaining('temporary EPUB snapshot'), findsOneWidget);
      } finally {
        if (!native.isCompleted) native.complete(valid);
        await tester.pumpWidget(const SizedBox());
        root.deleteSync(recursive: true);
      }
    },
  );

  testWidgets('late cancellation failure preserves prior cleanup error', (
    tester,
  ) async {
    final root = Directory.systemTemp.createTempSync('ggtts-epub-signal-');
    final native = Completer<String>();
    final cancelPicker = Completer<void>();
    final events = <String>[];
    final operation = AndroidEpubImport(
      pick: () async => {'handle': 'owned', 'path': 'snapshot'},
      release: (_) async {
        events.add('release');
        return false;
      },
      cancelPicker: () => cancelPicker.future,
      inspector: () => AndroidEpubInspection.forTesting(
        () => 5,
        (_) {},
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
      await tester.tap(find.byTooltip('Open EPUB'));
      await tester.pump();
      await tester.pump();
      await tester.ensureVisible(find.text('Stop EPUB import'));
      await tester.tap(find.text('Stop EPUB import'));
      await tester.pump();
      await tester.pump();
      expect(events, isEmpty);
      native.complete(valid);
      await tester.pump();
      await tester.pump();
      expect(events, ['free', 'release']);
      expect(
        find.text('Could not finish cleaning up the book import. Try again.'),
        findsOneWidget,
      );
      await tester.ensureVisible(find.text('Technical details'));
      await tester.tap(find.text('Technical details'));
      await tester.pump();
      expect(find.textContaining('temporary EPUB snapshot'), findsOneWidget);
      cancelPicker.completeError(StateError('late signal failure'));
      await tester.pump();
      await tester.pump();
      expect(find.textContaining('late signal failure'), findsOneWidget);
      expect(find.textContaining('temporary EPUB snapshot'), findsOneWidget);
    } finally {
      if (!native.isCompleted) native.complete(valid);
      if (!cancelPicker.isCompleted) cancelPicker.complete();
      await tester.pumpWidget(const SizedBox());
      root.deleteSync(recursive: true);
    }
  });

  testWidgets('late cancellation failure cannot contaminate a new read', (
    tester,
  ) async {
    final root = Directory.systemTemp.createTempSync('ggtts-epub-signal-');
    final native = Completer<String>();
    final cancelPicker = Completer<void>();
    final events = <String>[];
    final readDirectory = Completer<Directory>();
    var blockRead = false;
    final operation = AndroidEpubImport(
      pick: () async => {'handle': 'owned', 'path': 'snapshot'},
      release: (_) async {
        events.add('release');
        return false;
      },
      cancelPicker: () => cancelPicker.future,
      inspector: () => AndroidEpubInspection.forTesting(
        () => 5,
        (_) {},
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
            openReaderUi: () async => MemoryReaderSettings({}),
            readDirectory: () =>
                blockRead ? readDirectory.future : Future.value(root),
            androidEpubImport: () => operation,
          ),
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.byTooltip('Open EPUB'));
      await tester.pump();
      await tester.pump();
      await tester.ensureVisible(find.text('Stop EPUB import'));
      await tester.tap(find.text('Stop EPUB import'));
      await tester.pump();
      await tester.pump();
      expect(events, isEmpty);
      native.complete(valid);
      await tester.pump();
      await tester.pump();
      expect(events, ['free', 'release']);
      expect(
        find.text('Could not finish cleaning up the book import. Try again.'),
        findsOneWidget,
      );
      blockRead = true;
      await tester.ensureVisible(find.widgetWithText(FilledButton, 'Speak'));
      await tester.tap(find.widgetWithText(FilledButton, 'Speak'));
      await tester.pump();
      expect(find.text('Preparing read…'), findsOneWidget);
      cancelPicker.completeError(StateError('late signal failure'));
      await tester.pump();
      await tester.pump();
      expect(find.textContaining('late signal failure'), findsNothing);
      expect(find.textContaining('temporary EPUB snapshot'), findsNothing);
    } finally {
      if (!native.isCompleted) native.complete(valid);
      if (!readDirectory.isCompleted) readDirectory.complete(root);
      if (!cancelPicker.isCompleted) cancelPicker.complete();
      await tester.pumpWidget(const SizedBox());
      root.deleteSync(recursive: true);
    }
  });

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
          find.text('Could not finish cleaning up the book import. Try again.'),
          findsOneWidget,
        );
        await tester.ensureVisible(find.text('Technical details'));
        await tester.tap(find.text('Technical details'));
        await tester.pump();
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
