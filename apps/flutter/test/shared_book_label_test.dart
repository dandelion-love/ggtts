import 'dart:async';
import 'dart:collection';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/services.dart';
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
  testWidgets('late paste does not replace a newly selected chapter', (
    tester,
  ) async {
    final root = Directory.systemTemp.createTempSync('ggtts-paste-book-');
    final clipboard = Completer<Object?>();
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async =>
          call.method == 'Clipboard.getData' ? clipboard.future : null,
    );
    addTearDown(
      () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        null,
      ),
    );
    const plan =
        '{"format":"ggtts-book-chapters/1","chapters":[{"title":"One","skippable":false,"blocks":[{"text":"First"}],"chunks":[{"paragraph":0}]},{"title":"Two","skippable":false,"blocks":[{"text":"Second"}],"chunks":[{"paragraph":0}]}]}';
    try {
      await tester.pumpWidget(
        MaterialApp(
          home: ReadPage(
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
      // The clipboard answers only after a book has been opened.
      await tester.ensureVisible(find.text('Paste'));
      await tester.tap(find.text('Paste'));
      await tester.pump();
      await tester.ensureVisible(find.byTooltip('Open EPUB'));
      await tester.tap(find.byTooltip('Open EPUB'));
      await tester.pumpAndSettle();
      await tester.ensureVisible(find.byTooltip('Next chapter'));
      await tester.tap(find.byTooltip('Next chapter'));
      await tester.pump();
      clipboard.complete({'text': 'late clipboard'});
      await tester.pump();
      await tester.pump();
      expect(find.text('2 / 2 · Two'), findsOneWidget);
      expect(find.text('Second'), findsOneWidget);
      expect(find.text('late clipboard'), findsNothing);
    } finally {
      if (!clipboard.isCompleted) clipboard.complete(null);
      await tester.pumpWidget(const SizedBox());
      await tester.runAsync(() => root.delete(recursive: true));
    }
  });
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
          '{"format":"ggtts-book-chapters/1","chapters":[{"title":"One","skippable":false,"blocks":[{"text":"Book words"}],"chunks":[{"paragraph":0}]},{"title":"Two","skippable":false,"blocks":[{"text":"Next chapter"}],"chunks":[{"paragraph":0}]}]}';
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
        expect(find.byKey(const Key('chapter')), findsOneWidget);
        expect(find.text('Book words'), findsOneWidget);
        await tester.tap(find.byKey(const Key('chapter')));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const ValueKey('chapter_option_1')));
        await tester.pumpAndSettle();
        expect(find.text('Next chapter'), findsOneWidget);
        expect(
          tester
              .widget<IconButton>(
                find.byWidgetPredicate(
                  (w) => w is IconButton && w.tooltip == 'Previous chapter',
                ),
              )
              .onPressed,
          isNotNull,
        );
        expect(
          tester
              .widget<IconButton>(
                find.byWidgetPredicate(
                  (w) => w is IconButton && w.tooltip == 'Next chapter',
                ),
              )
              .onPressed,
          isNull,
        );
        await tester.tap(find.byTooltip('Previous chapter'));
        await tester.pumpAndSettle();
        expect(find.text('Book words'), findsOneWidget);
        expect(find.text('1 / 2 · One'), findsOneWidget);
        await tester.tap(find.byTooltip('Next chapter'));
        await tester.pumpAndSettle();
        expect(find.text('Next chapter'), findsOneWidget);
        tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
          SystemChannels.platform,
          (call) async => call.method == 'Clipboard.getData'
              ? {'text': 'replacement text'}
              : null,
        );
        addTearDown(
          () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
            SystemChannels.platform,
            null,
          ),
        );
        // A chapter is not edited: no Paste or Clear, and one way out.
        expect(find.text('Paste'), findsNothing);
        expect(find.text('Clear'), findsNothing);
        await tester.ensureVisible(find.byKey(const Key('close_book')));
        await tester.tap(find.byKey(const Key('close_book')));
        await tester.pump();
        expect(find.text('Paste'), findsOneWidget);
        expect(find.byKey(const Key('chapter')), findsNothing);
        await tester.pump(const Duration(milliseconds: 500));
        await tester.tap(find.text('Undo'));
        await tester.pump();
        expect(find.text('2 / 2 · Two'), findsOneWidget);
        expect(find.text('Next chapter'), findsOneWidget);
        final speak = find.widgetWithText(FilledButton, 'Speak');
        final dockPosition = tester.getTopLeft(speak);
        await tester.drag(
          find.byKey(const Key('reader_content')),
          const Offset(0, -300),
        );
        await tester.pumpAndSettle();
        expect(tester.getTopLeft(speak), dockPosition);
        inbox.send('declined words');
        await tester.pumpAndSettle();
        await tester.ensureVisible(find.text('Discard shared text'));
        await tester.tap(find.text('Discard shared text'));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('chapter')), findsOneWidget);
        expect(find.text('Next chapter'), findsOneWidget);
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
        expect(find.byKey(const Key('chapter')), findsNothing);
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
