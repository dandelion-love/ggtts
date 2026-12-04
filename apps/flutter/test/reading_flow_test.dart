import 'dart:async';
import 'dart:io';
import 'dart:isolate';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/main.dart';

Future<Map<String, Object?>> _ready(Map<String, Object?> _) async => {
  'schema': <String, Object?>{},
  'capabilities': <String, Object?>{'cancellable': true},
};

Widget _page({
  void Function(SendPort)? control,
  void Function(Map<String, Object?>)? render,
  Future<Directory> Function()? reads,
}) => MaterialApp(
  home: ReadPage(
    prepare: _ready,
    loadSettings: () async => {},
    controlEntry: control,
    renderEntry: render ?? (_) {},
    readDirectory: reads,
  ),
);

String _count(WidgetTester tester) =>
    tester.widget<Text>(find.byKey(const Key('char_count'))).data!;

bool _speakEnabled(WidgetTester tester) =>
    tester
        .widget<FilledButton>(find.widgetWithText(FilledButton, 'Speak'))
        .onPressed !=
    null;

Future<void> _prepare(WidgetTester tester) async {
  await tester.pumpAndSettle();
  expect(find.text('Model ready.'), findsOneWidget);
}

Future<void> _tap(WidgetTester tester, String label) async {
  await tester.ensureVisible(find.text(label));
  await tester.tap(find.text(label));
  await tester.pump();
}

/// Control worker that accepts every command. Built here, outside a test body,
/// so the closure sent to the isolate captures nothing unsendable.
void Function(SendPort) _fakeControl() => (SendPort parent) {
  final commands = ReceivePort();
  parent.send({'port': commands.sendPort, 'audio': 1, 'token': 1});
  commands.listen((dynamic raw) {
    final command = raw as Map;
    (command['reply'] as SendPort).send(null);
    if (command['op'] == 'close') commands.close();
  });
};

/// Render worker driven step by step from the test: `loaded`, `audio`, `done`.
void Function(Map<String, Object?>) _fakeRender(SendPort events) =>
    (Map<String, Object?> request) {
      final commands = ReceivePort();
      final parent = request['port'] as SendPort;
      events.send({'kind': 'worker', 'port': commands.sendPort});
      commands.listen((dynamic command) {
        switch (command) {
          case 'loaded':
            parent.send({'loaded': true, 'reused': true});
          case 'loadedNative':
            parent.send({
              'loaded': true,
              'reused': false,
              'nativeLoadUs': 250000,
            });
          case 'audio':
            parent.send({'audioReady': true});
          case 'handoff':
            parent.send({'audioHandedOff': true});
          case 'done':
            parent.send({
              'done': true,
              'token': '0123456789abcdef0123456789abcdef',
            });
            commands.close();
        }
      });
    };

void main() {
  testWidgets('character count follows the text, counting code points', (
    tester,
  ) async {
    await tester.pumpWidget(_page());
    await tester.enterText(find.byKey(const Key('text')), '');
    await tester.pump();
    expect(_count(tester), '0 characters');
    await tester.enterText(find.byKey(const Key('text')), '我');
    await tester.pump();
    expect(_count(tester), '1 character');
    // A supplementary-plane character is one character, not two UTF-16 units.
    await tester.enterText(find.byKey(const Key('text')), '𠝹嘢 ok');
    await tester.pump();
    expect(_count(tester), '5 characters');
  });

  testWidgets('Clear empties the text, disables Speak, and Undo restores it', (
    tester,
  ) async {
    await tester.pumpWidget(_page());
    await _prepare(tester);
    await tester.enterText(find.byKey(const Key('text')), '早晨');
    await tester.pump();
    expect(_speakEnabled(tester), isTrue);

    await _tap(tester, 'Clear');
    expect(_count(tester), '0 characters');
    expect(_speakEnabled(tester), isFalse);
    expect(
      tester
          .widget<TextButton>(find.widgetWithText(TextButton, 'Clear'))
          .onPressed,
      isNull,
    );
    await tester.pump(const Duration(milliseconds: 500));
    await tester.tap(find.text('Undo'));
    await tester.pump();
    expect(_count(tester), '2 characters');
    expect(_speakEnabled(tester), isTrue);
  });

  testWidgets('whitespace-only text cannot be spoken', (tester) async {
    await tester.pumpWidget(_page());
    await _prepare(tester);
    await tester.enterText(find.byKey(const Key('text')), '  \n ');
    await tester.pump();
    expect(_speakEnabled(tester), isFalse);
  });

  testWidgets('Paste replaces the text with the clipboard, and reports empty', (
    tester,
  ) async {
    String? clipboard = '今日去邊度？';
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        if (call.method == 'Clipboard.getData') {
          return clipboard == null ? null : {'text': clipboard};
        }
        return null;
      },
    );
    addTearDown(
      () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        null,
      ),
    );
    await tester.pumpWidget(_page());
    await _tap(tester, 'Paste');
    await tester.pump();
    expect(find.text('今日去邊度？'), findsOneWidget);
    expect(_count(tester), '6 characters');

    clipboard = null;
    await _tap(tester, 'Paste');
    await tester.pump();
    expect(find.text('Clipboard has no text.'), findsOneWidget);
    expect(find.text('今日去邊度？'), findsOneWidget, reason: 'text kept');
  });

  testWidgets('a late clipboard result does not replace newer edits', (
    tester,
  ) async {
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
    await tester.pumpWidget(_page());
    await _prepare(tester);
    await tester.enterText(find.byKey(const Key('text')), 'first draft');
    await tester.tap(find.text('Paste'));
    await tester.pump();
    await tester.enterText(find.byKey(const Key('text')), 'newer draft');
    clipboard.complete({'text': 'late clipboard'});
    await tester.pump();
    await tester.pump();
    expect(find.text('newer draft'), findsOneWidget);
    expect(find.text('late clipboard'), findsNothing);
  });

  testWidgets('clipboard errors do not expose system details', (tester) async {
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        if (call.method == 'Clipboard.getData') {
          throw PlatformException(
            code: 'clipboard',
            message: 'private system detail',
          );
        }
        return null;
      },
    );
    addTearDown(
      () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        null,
      ),
    );
    await tester.pumpWidget(_page());
    await _prepare(tester);
    await tester.tap(find.text('Paste'));
    await tester.pump();
    expect(find.text('Could not paste text. Try again.'), findsOneWidget);
    expect(find.textContaining('private system detail'), findsNothing);
  });

  testWidgets('read shows reuse and waits for the first output handoff', (
    tester,
  ) async {
    final root = Directory.systemTemp.createTempSync('ggtts-flow-test-');
    final inbox = ReceivePort();
    SendPort? worker;
    inbox.listen((dynamic e) {
      if (e is Map && e['kind'] == 'worker') worker = e['port'] as SendPort;
    });
    final control = _fakeControl();
    final render = _fakeRender(inbox.sendPort);

    Future<void> tick() async {
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 20)),
      );
      await tester.pump();
    }

    Future<String> timingWhen(bool Function(String) ok) async {
      for (var i = 0; i < 150; i++) {
        final found = find.byKey(const Key('read_timing')).evaluate();
        if (found.isNotEmpty) {
          final text = (found.single.widget as Text).data!;
          if (ok(text)) return text;
        }
        await tick();
      }
      fail('timing text did not reach the expected phase');
    }

    try {
      await tester.pumpWidget(
        _page(control: control, render: render, reads: () async => root),
      );
      await _prepare(tester);
      expect(find.byKey(const Key('read_timing')), findsNothing);
      await _tap(tester, 'Speak');
      for (var i = 0; i < 150 && worker == null; i++) {
        await tick();
      }
      expect(worker, isNotNull);
      expect(find.byKey(const Key('read_timing')), findsNothing);
      await _tap(tester, 'Details');
      expect(
        await timingWhen((t) => t.startsWith('Preparing read… ')),
        matches(RegExp(r'^Preparing read… \d+\.\d s$')),
      );
      expect(find.text('Preparing read…'), findsOneWidget);

      worker!.send('loaded');
      final generating = await timingWhen(
        (t) => t.contains('waiting for first output handoff'),
      );
      expect(
        generating,
        matches(
          RegExp(
            r'^model reused · ready after \d+\.\d s · waiting for first output handoff… \d+\.\d s$',
          ),
        ),
      );
      expect(find.text('Generating first audio…'), findsOneWidget);

      worker!.send('audio');
      await tick();
      expect(find.textContaining('First audio handed to output'), findsNothing);
      worker!.send('handoff');
      final first = await timingWhen((t) => t.startsWith('First audio'));
      expect(
        first,
        matches(
          RegExp(
            r'^First audio handed to output after \d+\.\d s \(model reused; ready after \d+\.\d s, '
            r'handoff after ready \d+\.\d s\)$',
          ),
        ),
      );
      expect(find.text('Reading...'), findsOneWidget);

      worker!.send('done');
      for (
        var i = 0;
        i < 150 && find.text('Ready to save').evaluate().isEmpty;
        i++
      ) {
        await tick();
      }
      expect(find.text('Ready to save'), findsOneWidget);
      // The expanded measurement remains available after the read, unchanged.
      expect(
        (tester.widget<Text>(find.byKey(const Key('read_timing')))).data,
        first,
      );
    } finally {
      await tester.pumpWidget(const SizedBox());
      inbox.close();
      root.deleteSync(recursive: true);
    }
  });
}
