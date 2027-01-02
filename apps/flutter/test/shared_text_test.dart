import 'dart:async';
import 'dart:collection';

import 'package:flutter_test/flutter_test.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/shared_text.dart';

class FakeSharedTextInbox implements SharedTextInbox {
  final queue = Queue<String>();

  /// Why the next text is refused, before any in the queue.
  String? refusal;
  void Function()? listener;
  bool closed = false;
  void send(String text) {
    queue.add(text);
    listener?.call();
  }

  @override
  Future<String?> take() async {
    if (refusal case final reason?) {
      refusal = null;
      throw SharedTextRefused(reason);
    }
    return queue.isEmpty ? null : queue.removeFirst();
  }

  @override
  void onAvailable(void Function()? callback) {
    listener = callback;
  }

  @override
  void close() {
    listener = null;
    closed = true;
  }
}

class RacingInbox implements SharedTextInbox {
  final first = Completer<String?>();
  void Function()? listener;
  var takes = 0;
  @override
  Future<String?> take() async => ++takes == 1 ? first.future : 'late share';
  @override
  void onAvailable(void Function()? callback) {
    listener = callback;
  }

  @override
  void close() {
    listener = null;
  }
}

void main() {
  testWidgets('shared text actions fit a narrow screen with enlarged text', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(320, 640);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final inbox = FakeSharedTextInbox()..send('A shared passage');
    await tester.pumpWidget(
      MaterialApp(
        builder: (context, child) => MediaQuery(
          data: MediaQuery.of(context)
              .copyWith(textScaler: const TextScaler.linear(2)),
          child: child!,
        ),
        home: ReadPage(
          sharedTextInbox: inbox,
          loadSettings: () async => {},
          prepare: (_) async => {},
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    await tester.ensureVisible(find.text('Use shared text'));
    await tester.tap(find.text('Use shared text'));
    await tester.pumpAndSettle();
    expect(
      tester.widget<TextField>(find.byKey(const Key('text'))).controller!.text,
      'A shared passage',
    );
    expect(tester.takeException(), isNull);
  });
  testWidgets('a refused text says why, and the next one is offered', (
    tester,
  ) async {
    final inbox = FakeSharedTextInbox()
      ..refusal = 'not_text'
      ..send('the next passage');
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          sharedTextInbox: inbox,
          loadSettings: () async => {},
          prepare: (_) async => {},
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.textContaining('not plain text in UTF-8'), findsOneWidget);
    expect(find.textContaining('the next passage'), findsOneWidget);
    for (final (reason, words) in [
      ('too_long', 'too long'),
      ('empty', 'no text in that'),
      ('unavailable', 'Could not receive shared text'),
    ]) {
      await tester.tap(find.text('Discard shared text'));
      await tester.pumpAndSettle();
      inbox.refusal = reason;
      inbox.send('another');
      await tester.pumpAndSettle();
      expect(find.textContaining(words), findsOneWidget, reason: reason);
      expect(find.textContaining('another'), findsOneWidget);
    }
    await tester.tap(find.text('OK'));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('shared_text_refused')), findsNothing);
    expect(find.textContaining('another'), findsOneWidget);
  });
  testWidgets('the page moves to shared text and to its offer', (tester) async {
    tester.view.physicalSize = const Size(360, 640);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final inbox = FakeSharedTextInbox()..send('first passage');
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          sharedTextInbox: inbox,
          loadSettings: () async => {},
          prepare: (_) async => {},
        ),
      ),
    );
    await tester.pumpAndSettle();
    void onScreen(Finder finder) {
      final page = tester.getRect(find.byKey(const Key('reader_content')));
      final top = tester.getRect(finder).top;
      expect(top, greaterThanOrEqualTo(page.top));
      expect(top, lessThan(page.bottom));
    }

    await tester.ensureVisible(find.text('Use shared text'));
    await tester.tap(find.text('Use shared text'));
    await tester.pumpAndSettle();
    onScreen(find.byKey(const Key('text')));
    // Another share arrives while the page shows its end.
    await tester.ensureVisible(find.byKey(const Key('char_count')));
    await tester.pumpAndSettle();
    inbox.send('second passage');
    await tester.pumpAndSettle();
    onScreen(find.text('Shared text: second passage'));
  });
  testWidgets('notification during initial empty poll is not lost', (
    tester,
  ) async {
    final inbox = RacingInbox();
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          sharedTextInbox: inbox,
          loadSettings: () async => {},
          prepare: (_) async => {},
        ),
      ),
    );
    await tester.pump();
    inbox.listener!();
    inbox.first.complete(null);
    await tester.pumpAndSettle();
    expect(inbox.takes, 2);
    expect(find.text('Shared text: late share'), findsOneWidget);
  });

  testWidgets('method channel delivers notification and pulls Unicode text', (
    tester,
  ) async {
    const channel = MethodChannel('ggtts/shared_text');
    final text = String.fromCharCodes([0x4eca, 0x65e5, 0x20000]);
    final messenger =
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(channel, (call) async {
      expect(call.method, 'take');
      return text;
    });
    final inbox = AndroidSharedTextInbox();
    var notified = 0;
    inbox.onAvailable(() => notified++);
    expect(await inbox.take(), text);
    final completed = Completer<void>();
    messenger.handlePlatformMessage(
      'ggtts/shared_text',
      const StandardMethodCodec().encodeMethodCall(
        const MethodCall('available'),
      ),
      (_) => completed.complete(),
    );
    await completed.future;
    expect(notified, 1);
    inbox.close();
    messenger.setMockMethodCallHandler(channel, null);
  });

  testWidgets('queued warm shares are shown in order', (tester) async {
    final inbox = FakeSharedTextInbox();
    inbox.send('first');
    inbox.send('second');
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          sharedTextInbox: inbox,
          loadSettings: () async => {},
          prepare: (_) async => {},
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('Shared text: first'), findsOneWidget);
    await tester.tap(find.text('Discard shared text'));
    await tester.pumpAndSettle();
    expect(find.text('Shared text: second'), findsOneWidget);
    await tester.tap(find.text('Use shared text'));
    await tester.pumpAndSettle();
    expect(
      tester.widget<TextField>(find.byType(TextField).first).controller!.text,
      'second',
    );
  });

  testWidgets('cold and warm shares preserve draft until chosen', (
    tester,
  ) async {
    final inbox = FakeSharedTextInbox();
    final first = String.fromCharCodes([0x4eca, 0x65e5, 0x20000]);
    final second = String.fromCharCodes([0x9999, 0x6e2f, 0x1f600]);
    inbox.send(first);
    var preparations = 0;
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          sharedTextInbox: inbox,
          loadSettings: () async => {},
          prepare: (_) async {
            preparations++;
            return {};
          },
        ),
      ),
    );
    await tester.pumpAndSettle();
    TextField field() => tester.widget<TextField>(find.byType(TextField).first);
    final original = field().controller!.text;
    expect(original, isNot(first));
    expect(find.textContaining(first), findsOneWidget);
    await tester.tap(find.text('Discard shared text'));
    await tester.pumpAndSettle();
    expect(field().controller!.text, original);

    inbox.send(second);
    await tester.pumpAndSettle();
    expect(field().controller!.text, original);
    await tester.tap(find.text('Use shared text'));
    await tester.pumpAndSettle();
    expect(field().controller!.text, second);
    expect(preparations, 1);
    await tester.pumpWidget(const SizedBox());
    expect(inbox.closed, isTrue);
  });

  testWidgets('shared text cannot replace a draft while preparation is busy', (
    tester,
  ) async {
    final inbox = FakeSharedTextInbox();
    final done = Completer<Map<String, Object?>>();
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          sharedTextInbox: inbox,
          loadSettings: () async => {},
          prepare: (_) => done.future,
        ),
      ),
    );
    await tester.pump();
    inbox.send('new text');
    await tester.pump();
    final use = tester.widget<TextButton>(
      find.widgetWithText(TextButton, 'Use shared text'),
    );
    expect(use.onPressed, isNull);
    done.complete({
      'schema': <String, Object?>{},
      'capabilities': <String, Object?>{},
    });
    await tester.pumpAndSettle();
    expect(
      tester
          .widget<TextButton>(
            find.widgetWithText(TextButton, 'Use shared text'),
          )
          .onPressed,
      isNotNull,
    );
  });
}
