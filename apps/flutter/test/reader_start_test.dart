import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/system_engine.dart';

import 'read_control_integration_test.dart' show Harness;

class _DelayedEngine extends SystemEngine {
  _DelayedEngine() : super(android: false);
  Completer<bool>? gate;
  int requests = 0;
  int releases = 0;

  @override
  Future<bool> readStarted({bool load = false}) async {
    requests++;
    return gate?.future ?? true;
  }

  @override
  Future<void> readEnded({bool load = false}) async {
    releases++;
  }
}

Future<_DelayedEngine> _reader(WidgetTester tester) async {
  tester.view.devicePixelRatio = 1;
  tester.view.physicalSize = const Size(360, 720);
  addTearDown(tester.view.reset);
  final engine = _DelayedEngine();
  await tester.pumpWidget(
    MaterialApp(
      home: ReadPage(
        systemEngine: engine,
        loadSettings: () async => {},
        prepare: (_) async => {
          'schema': <String, Object?>{},
          'capabilities': <String, Object?>{},
        },
      ),
    ),
  );
  await tester.pumpAndSettle();
  expect(engine.releases, 1); // Initial model preparation.
  engine.gate = Completer<bool>();
  await tester.showKeyboard(find.byKey(const Key('text')));
  await tester.pump();
  return engine;
}

void main() {
  testWidgets('Speak and Render explain playback before tapping', (
    tester,
  ) async {
    await _reader(tester);
    expect(
      find.byTooltip(
        'Listen as audio is generated, or replay a matching read.',
      ),
      findsOneWidget,
    );
    expect(
      find.byTooltip('Generate new audio silently, then press Play to listen.'),
      findsOneWidget,
    );
    expect(find.byIcon(Icons.volume_up_outlined), findsOneWidget);
  });

  for (final action in ['Speak', 'Render']) {
    testWidgets('$action takes one turn and a refusal permits retry', (
      tester,
    ) async {
      final engine = await _reader(tester);
      await tester.tap(find.text(action));
      // Two taps can arrive before the frame that disables the buttons.
      await tester.tap(find.text(action == 'Speak' ? 'Render' : 'Speak'));
      await tester.pump();
      engine.gate!.complete(false);
      await tester.pumpAndSettle();
      expect(engine.requests, 2);
      expect(engine.releases, 1);
      expect(tester.testTextInput.isVisible, isFalse);
      expect(
        find.textContaining("Android's text-to-speech is reading"),
        findsOneWidget,
      );
      engine.gate = Completer<bool>();
      await tester.tap(find.text(action));
      await tester.pump();
      expect(engine.requests, 3);
      expect(
        tester.widget<TextField>(find.byKey(const Key('text'))).enabled,
        isFalse,
      );
      engine.gate!.complete(false);
      await tester.pumpAndSettle();
    });

    testWidgets('$action wait ticks leave the reader editor alone', (
      tester,
    ) async {
      final harness = await Harness.start(tester);
      try {
        await harness.tap(action);
        await harness.waitFor('worker');
        await tester.pump();
        if (action == 'Speak') await harness.tap('Details');
        final editor = find.byKey(const Key('text'));
        final timing = find.byKey(const Key('read_timing'));
        var previous = tester.widget(editor);
        final details = action == 'Speak' ? tester.widget(timing) : null;
        var changes = 0;
        for (var i = 0; i < 4; i++) {
          await tester.pump(const Duration(milliseconds: 250));
          final current = tester.widget(editor);
          if (!identical(previous, current)) changes++;
          previous = current;
        }
        harness.worker!.send('stopped');
        expect(
          changes,
          0,
          reason: 'editor replacements during four idle ticks',
        );
        if (details != null) {
          expect(tester.widget(timing), isNot(same(details)));
        }
        await harness.waitSpeakReady();
      } finally {
        await harness.close();
      }
    });
  }

  testWidgets('a failed start is recoverable and retry reveals the controls', (
    tester,
  ) async {
    final engine = await _reader(tester);
    await tester.tap(find.text('Speak'));
    await tester.pump();
    engine.gate!.completeError(PlatformException(code: 'busy_channel'));
    await tester.pumpAndSettle();
    expect(find.textContaining('Try again'), findsOneWidget);
    expect(find.textContaining('PlatformException'), findsNothing);
    expect(engine.releases, 1);
    // An error can fill the activity area on a short screen.
    tester.view.physicalSize = const Size(360, 440);
    await tester.pumpAndSettle();
    final scroll = tester
        .widget<SingleChildScrollView>(find.byKey(const Key('activity_scroll')))
        .controller!;
    expect(scroll.position.maxScrollExtent, greaterThan(0));
    scroll.jumpTo(scroll.position.maxScrollExtent.clamp(1.0, 10.0));
    await tester.pump();
    engine.gate = Completer<bool>();
    await tester.tap(find.text('Render'));
    await tester.pump();
    expect(scroll.offset, 0);
    engine.gate!.complete(false);
    await tester.pumpAndSettle();
    expect(engine.requests, 3);
  });

  testWidgets('a turn granted after disposal is returned without rendering', (
    tester,
  ) async {
    final engine = await _reader(tester);
    await tester.tap(find.text('Speak'));
    await tester.pumpWidget(const SizedBox());
    engine.gate!.complete(true);
    await tester.pump();
    expect(engine.releases, 2);
    expect(tester.takeException(), isNull);
  });
}
