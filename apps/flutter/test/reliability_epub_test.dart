import 'dart:convert';
import 'dart:io';
import 'dart:isolate';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/android_epub_import.dart';
import 'package:ggtts_app/android_epub_inspection.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/settings_store.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  for (final action in ['Speak', 'Render']) {
    testWidgets('Reliability: $action sends only the selected EPUB chapter', (
      tester,
    ) async {
      const selected = 'The selected chapter text.';
      final book = jsonEncode({
        'format': 'ggtts-book-chapters/1',
        'title': 'Large book',
        'chapters': [
          _chapter('First chapter', 'The opening chapter text.'),
          _chapter('Selected chapter', selected),
          _chapter('Later chapter', 'Later text. ' * 17000),
        ],
      });
      final root = Directory.systemTemp.createTempSync('ggtts-epub-test-');
      final requests = ReceivePort();
      final submitted = <String>[];
      final subscription = requests.listen((request) {
        submitted.add(request as String);
      });
      try {
        await tester.pumpWidget(
          MaterialApp(
            home: ReadPage(
              prepare: (_) async => {
                'schema': <String, Object?>{},
                'capabilities': {
                  'cancellable': true,
                  'stream_units': ['chunk'],
                },
              },
              loadSettings: () async => {},
              openSettingsStore: () async =>
                  SettingsStore(File('/settings.json')),
              readDirectory: () async => root,
              controlEntry: _controlWorker,
              renderEntry: _recordRender(requests.sendPort),
              // Supply the native inspector's data at the platform boundary.
              androidEpubImport: () => AndroidEpubImport(
                pick: () async => {'handle': 'owned', 'path': 'snapshot'},
                release: (_) async => true,
                cancelPicker: () async {},
                inspector: () => AndroidEpubInspection.forTesting(
                  () => 1,
                  (_) {},
                  (_) {},
                  (_, _) async => book,
                ),
              ),
            ),
          ),
        );
        final ready = find.text('Model ready.');
        await _wait(tester, () => ready.evaluate().isNotEmpty);
        expect(ready, findsOneWidget);
        await _tap(tester, find.byTooltip('Open EPUB'));
        expect(find.text('Large book'), findsOneWidget);
        await _tap(tester, find.byTooltip('Next chapter'));
        expect(find.textContaining('Selected chapter'), findsOneWidget);
        final button = find.text(action);
        await tester.ensureVisible(button);
        await tester.tap(button);
        await tester.pump();
        await _wait(tester, () => submitted.isNotEmpty);
        expect(
          submitted,
          hasLength(1),
          reason: '$action must submit a request',
        );
        expect(
          submitted.single.length,
          selected.length,
          reason: '$action must exclude the later chapter by default',
        );
        expect(submitted.single, selected);
      } finally {
        await _wait(
          tester,
          () =>
              submitted.isEmpty ||
              find.text('Read stopped.').evaluate().isNotEmpty,
        );
        await tester.pumpWidget(const SizedBox());
        await tester.runAsync(() async {
          requests.close();
          await subscription.cancel();
          await root.delete(recursive: true);
        });
      }
    });
  }
}

Map<String, Object?> _chapter(String title, String text) => {
  'title': title,
  'skippable': false,
  'blocks': [
    {'text': text},
  ],
  'chunks': [
    {'paragraph': 0},
  ],
};

Future<void> _tap(WidgetTester tester, Finder target) async {
  await tester.ensureVisible(target);
  await tester.tap(target);
  await tester.pumpAndSettle();
}

Future<void> _wait(WidgetTester tester, bool Function() ready) async {
  for (var attempt = 0; attempt < 300 && !ready(); attempt++) {
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 10)),
    );
    await tester.pump();
  }
}

void _controlWorker(SendPort parent) {
  final commands = ReceivePort();
  parent.send({'port': commands.sendPort, 'audio': 1, 'token': 1});
  commands.listen((raw) {
    final command = raw as Map;
    (command['reply'] as SendPort).send(null);
    if (command['op'] == 'close') commands.close();
  });
}

void Function(Map<String, Object?>) _recordRender(SendPort requests) {
  return (request) {
    requests.send(request['text']);
    (request['port'] as SendPort).send({'stopped': true});
  };
}
