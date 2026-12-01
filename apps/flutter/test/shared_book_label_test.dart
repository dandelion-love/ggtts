import 'dart:collection';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/android_epub_import.dart';
import 'package:ggtts_app/android_epub_inspection.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/saved_reads.dart';
import 'package:ggtts_app/shared_text.dart';

class ShareInbox implements SharedTextInbox {
  final queue = Queue<String>();
  void Function()? listener;
  void send(String text) {
    queue.add(text);
    listener?.call();
  }

  @override
  Future<String?> take() async => queue.isEmpty ? null : queue.removeFirst();
  @override
  void onAvailable(void Function()? callback) => listener = callback;
  @override
  void close() => listener = null;
}

void main() {
  testWidgets(
    'decline keeps book; accepting share clears label and keeps pending read',
    (tester) async {
      final root = Directory.systemTemp.createTempSync('ggtts-share-book-');
      final library = SavedReads(root);
      late String token;
      late String savedId;
      await tester.runAsync(() async {
        final pending = await library.begin(
          text: 'saved original',
          options: {},
        );
        pending.append(Pcm(Float32List.fromList([0.1, 0.2]), 24000));
        token = pending.finish();
        final saved = await library.begin(
          text: 'published original',
          options: {},
        );
        saved.append(Pcm(Float32List.fromList([0.2, 0.3]), 24000));
        savedId = (await library.publish(saved.finish())).id;
      });
      final inbox = ShareInbox();
      const plan =
          '{"format":"ggtts-book-chapters/1","chapters":[{"title":"One","skippable":false,"blocks":[{"text":"Book words"}],"chunks":[{"paragraph":0}]}]}';
      try {
        await tester.pumpWidget(
          MaterialApp(
            home: ReadPage(
              sharedTextInbox: inbox,
              loadSettings: () async => {},
              prepare: (_) async => {
                'schema': <String, Object?>{},
                'capabilities': <String, Object?>{},
              },
              readDirectory: () async => root,
              androidEpubImport: () => AndroidEpubImport(
                pick: () async => {'handle': 'owned', 'path': 'snapshot'},
                release: (_) async => true,
                cancelPicker: () async {},
                inspector: () => AndroidEpubInspection.forTesting(
                  () => 1,
                  (_) {},
                  (_) {},
                  (_, _) async => plan,
                ),
              ),
            ),
          ),
        );
        await tester.pumpAndSettle();
        await tester.tap(find.byTooltip('Open EPUB'));
        await tester.pumpAndSettle();
        expect(find.text('Book: 1 chapters'), findsOneWidget);
        expect(
          tester
              .widget<TextField>(find.byKey(const Key('text')))
              .controller!
              .text,
          contains('Book words'),
        );
        inbox.send('declined words');
        await tester.pumpAndSettle();
        await tester.ensureVisible(find.text('Discard shared text'));
        await tester.tap(find.text('Discard shared text'));
        await tester.pumpAndSettle();
        expect(find.text('Book: 1 chapters'), findsOneWidget);
        expect(
          tester
              .widget<TextField>(find.byKey(const Key('text')))
              .controller!
              .text,
          contains('Book words'),
        );
        inbox.send('new shared words');
        await tester.pumpAndSettle();
        await tester.ensureVisible(find.text('Use shared text'));
        await tester.tap(find.text('Use shared text'));
        await tester.pumpAndSettle();
        expect(
          tester
              .widget<TextField>(find.byKey(const Key('text')))
              .controller!
              .text,
          'new shared words',
        );
        expect(find.text('Book: 1 chapters'), findsNothing);
        final pending = await tester.runAsync(library.completedPending);
        expect(pending!.map((e) => e.token), contains(token));
        expect(
          pending.singleWhere((e) => e.token == token).text,
          'saved original',
        );
        final saved = await tester.runAsync(library.list);
        expect(
          saved!.singleWhere((e) => e.id == savedId).text,
          'published original',
        );
      } finally {
        await tester.pumpWidget(const SizedBox());
        await tester.runAsync(() => root.delete(recursive: true));
      }
    },
  );
}
