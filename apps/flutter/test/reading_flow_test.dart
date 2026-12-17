import 'dart:async';
import 'dart:convert';
import 'dart:developer' show Timeline;
import 'dart:io';
import 'dart:isolate';
import 'dart:typed_data';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/benchmark.dart';
import 'package:ggtts_app/live_benchmark.dart';
import 'package:ggtts_app/playback_timeline.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/saved_reads.dart';

import 'read_timing_fixture.dart';

Future<Map<String, Object?>> _ready(Map<String, Object?> _) async => {
  'schema': <String, Object?>{},
  'capabilities': <String, Object?>{'cancellable': true},
};

Widget _page({
  void Function(SendPort)? control,
  void Function(Map<String, Object?>)? render,
  Future<Directory> Function()? reads,
  Map<String, Object?>? settings,
  Future<void> Function()? benchmarkSetup,
  Future<void> Function(int)? benchmarkBeforeRun,
}) => MaterialApp(
  home: ReadPage(
    prepare: _ready,
    loadSettings: () async => settings ?? {},
    controlEntry: control,
    renderEntry: render ?? (_) {},
    readDirectory: reads,
    benchmarkSetupForTesting: benchmarkSetup,
    benchmarkBeforeRunForTesting: benchmarkBeforeRun,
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
      events.send({
        'kind': 'worker',
        'port': commands.sendPort,
        'text': request['text'],
        'benchmark': request['benchmark'],
      });
      commands.listen((dynamic command) {
        switch (command) {
          case 'loaded':
            parent.send({
              'loaded': true,
              'reused': true,
              if (request['benchmark'] == true) 'benchmarkStartUs': 1000000,
            });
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
          case 'plan':
            parent.send({
              'readPlan': 7,
              'generationEndMs': 12000,
              'streamStartUs': Timeline.now,
            });
          case 'missingClock':
            parent.send({'readPlan': 8, 'generationEndMs': 12000});
          case 'futureClock':
            parent.send({
              'readPlan': 9,
              'generationEndMs': 12000,
              'streamStartUs': Timeline.now + 60000000,
            });
          case 'replan':
            parent.send({'readPlan': null});
          case 'piece':
            parent.send({
              'pieceMetrics': [3000, 6000],
            });
          case 'generationEnded':
            parent.send({'generationEnded': true, 'benchmarkEndUs': 6000000});
          case 'failPrivate':
            parent.send({
              'error': 'fixture failure /private/person/story?token=secret',
            });
            commands.close();
          case 'fail':
            parent.send({'error': 'fixture failure'});
            commands.close();
          case 'stopped':
            parent.send({'stopped': true});
            commands.close();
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
      final editor = find.byKey(const Key('text'));
      final colors = Theme.of(tester.element(editor)).colorScheme;
      expect(tester.widget<TextField>(editor).enabled, isFalse);
      final editable = find.descendant(
        of: editor,
        matching: find.byType(EditableText),
      );
      expect(
        tester.widget<EditableText>(editable).style.color,
        colors.onSurface,
      );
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

  testWidgets(
    'read plan is visible without diagnostics and invalidated on replan',
    (tester) async {
      final root = Directory.systemTemp.createTempSync('ggtts-flow-rtf-');
      final inbox = ReceivePort();
      SendPort? worker;
      inbox.listen((dynamic e) {
        if (e is Map && e['kind'] == 'worker') worker = e['port'] as SendPort;
      });
      Future<void> tick() async {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 20)),
        );
        await tester.pump();
      }

      try {
        await tester.pumpWidget(
          _page(
            control: _fakeControl(),
            render: _fakeRender(inbox.sendPort),
            reads: () async => root,
          ),
        );
        await _prepare(tester);
        await _tap(tester, 'Speak');
        for (var i = 0; i < 150 && worker == null; i++) {
          await tick();
        }

        worker!.send('loaded');
        for (final (event, count) in [('missingClock', 8), ('futureClock', 9)]) {
          worker!.send(event);
          final progress = find.textContaining('Piece 0 of $count');
          for (var i = 0; i < 100 && progress.evaluate().isEmpty; i++) {
            await tick();
          }
          expect(progress, findsOneWidget);
          expect(find.textContaining('left to generate'), findsNothing);
        }
        worker!.send('plan');
        worker!.send('audio');
        worker!.send('piece');
        for (
          var i = 0;
          i < 100 && find.textContaining('Piece 1 of 7').evaluate().isEmpty;
          i++
        ) {
          await tick();
        }
        expect(find.textContaining('Piece 1 of 7'), findsOneWidget);
        expect(find.textContaining('left to generate'), findsOneWidget);
        worker!.send('replan');
        for (
          var i = 0;
          i < 100 && find.textContaining('Piece 1 of 7').evaluate().isNotEmpty;
          i++
        ) {
          await tick();
        }
        expect(find.textContaining('Piece 1 of 7'), findsNothing);
        expect(find.textContaining('left to generate'), findsNothing);
        worker!.send('stopped');
        for (
          var i = 0;
          i < 100 &&
              (find.text('Speak').evaluate().isEmpty || !_speakEnabled(tester));
          i++
        ) {
          await tick();
        }
        expect(find.text('Speak'), findsOneWidget);
        worker = null;
        await _tap(tester, 'Speak');
        for (var i = 0; i < 150 && worker == null; i++) {
          await tick();
        }
        worker!.send('loaded');
        worker!.send('plan');
        worker!.send('audio');
        worker!.send('piece');
        for (
          var i = 0;
          i < 100 && find.textContaining('Piece 1 of 7').evaluate().isEmpty;
          i++
        ) {
          await tick();
        }
        expect(find.textContaining('Piece 1 of 7'), findsOneWidget);
        worker!.send('generationEnded');
        for (
          var i = 0;
          i < 100 &&
              find.textContaining('left to generate').evaluate().isNotEmpty;
          i++
        ) {
          await tick();
        }
        expect(find.textContaining('left to generate'), findsNothing);
        await _tap(tester, 'Stop');
        worker!.send('plan');
        worker!.send('stopped');
        for (
          var i = 0;
          i < 100 &&
              (find.text('Speak').evaluate().isEmpty || !_speakEnabled(tester));
          i++
        ) {
          await tick();
        }
        expect(find.text('Speak'), findsOneWidget);
        expect(find.textContaining('Piece 1 of 7'), findsNothing);
        expect(find.textContaining('left to generate'), findsNothing);
      } finally {
        await tester.pumpWidget(const SizedBox());
        inbox.close();
        root.deleteSync(recursive: true);
      }
    },
  );

  for (final finish in ['done', 'stopped', 'fail']) {
    testWidgets('the RTF line is partial unless the read completed: $finish', (
      tester,
    ) async {
      final root = Directory.systemTemp.createTempSync('ggtts-flow-rtf-');
      final inbox = ReceivePort();
      SendPort? worker;
      inbox.listen((dynamic e) {
        if (e is Map && e['kind'] == 'worker') worker = e['port'] as SendPort;
      });
      Future<void> tick() async {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 20)),
        );
        await tester.pump();
      }

      String? line() {
        final found = find.byKey(const Key('real_time_summary')).evaluate();
        return found.isEmpty ? null : (found.single.widget as Text).data;
      }

      try {
        await tester.pumpWidget(
          _page(
            control: _fakeControl(),
            render: _fakeRender(inbox.sendPort),
            reads: () async => root,
          ),
        );
        await _prepare(tester);
        await _tap(tester, 'Speak');
        for (var i = 0; i < 150 && worker == null; i++) {
          await tick();
        }
        await _tap(tester, 'Details');
        worker!.send('loaded');
        worker!.send('audio');
        worker!.send('handoff');
        worker!.send('piece');
        for (var i = 0; i < 150 && line() == null; i++) {
          await tick();
        }
        // Running: partial.
        expect(line(), endsWith(' · so far'));
        worker!.send(finish);
        for (var i = 0; i < 100; i++) {
          await tick();
        }
        const want = 'RTF 0.50: generation time 3.0 s for 6.0 s of audio';
        expect(line(), switch (finish) {
          'done' => want,
          // Stopped by the worker: the panel stays, and says the read is
          // partial although nothing is busy any more.
          'stopped' => '$want · so far',
          // A failed read hides the details block with the error; it must
          // never read as complete.
          _ => isNot(want),
        });
      } finally {
        await tester.pumpWidget(const SizedBox());
        inbox.close();
        root.deleteSync(recursive: true);
      }
    });
  }
  testWidgets(
    'benchmark runs the fixed text through the reader and saves per-run timings',
    (tester) async {
      final root = Directory.systemTemp.createTempSync('ggtts-benchmark-');
      // More than the ordinary replay retention limit: a benchmark must not
      // prune a person's earlier pending reads while producing its own clips.
      for (var i = 1; i <= 21; i++) {
        final id = i.toRadixString(16).padLeft(32, '0');
        final stage = Directory('${root.path}/.$id.tmp')..createSync();
        File('${stage.path}/pending.json').writeAsStringSync(
          jsonEncode({
            'version': 1,
            'id': id,
            'text': 'Earlier read',
            'options': {},
          }),
        );
        File('${stage.path}/audio.flac').writeAsBytesSync([0]);
        File('${stage.path}/ready').writeAsStringSync('ready');
      }
      final inbox = ReceivePort();
      final workers = <Map>[];
      inbox.listen((dynamic event) {
        if (event is Map && event['kind'] == 'worker') workers.add(event);
      });
      Future<void> tick() async {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 20)),
        );
        await tester.pump();
      }

      try {
        await tester.pumpWidget(
          _page(
            control: _fakeControl(),
            render: _fakeRender(inbox.sendPort),
            reads: () async => root,
          ),
        );
        await _prepare(tester);
        await tester.enterText(
          find.byKey(const Key('text')),
          'Keep this draft',
        );
        await tester.tap(find.byTooltip('Benchmark current model'));
        await tester.pumpAndSettle();
        await tester.tap(find.text('3 runs'));
        await tester.pump();
        for (var run = 0; run < 4; run++) {
          for (var i = 0; i < 1000 && workers.length <= run; i++) {
            await tick();
          }
          expect(workers.length, greaterThan(run));
          expect(workers[run]['benchmark'], true);
          expect(workers[run]['text'], benchmarkPassage);
          final worker = workers[run]['port'] as SendPort;
          worker.send('loaded');
          worker.send('handoff');
          worker.send('piece');
          worker.send('generationEnded');
          worker.send('done');
        }
        for (
          var i = 0;
          i < 1000 && find.text('Benchmark report').evaluate().isEmpty;
          i++
        ) {
          await tick();
        }
        expect(find.text('Benchmark report'), findsOneWidget);
        final files = Directory('${root.path}/benchmarks')
            .listSync()
            .whereType<File>()
            .where((f) => f.path.endsWith('.json'))
            .toList();
        expect(files, hasLength(1));
        final report = jsonDecode(files.single.readAsStringSync()) as Map;
        expect(report['passage_sha256'], benchmarkPassageSha256);
        expect(report['runs'], hasLength(4));
        final runs = report['runs'] as List;
        expect(runs.first['warmup'], true);
        expect(runs.last['render_wall_rtf'], closeTo(5 / 6, 0.0001));
        expect(
          root.listSync().whereType<Directory>().where(
            (d) => d.path.endsWith('.tmp'),
          ),
          hasLength(21),
        );
        await tester.tap(find.text('Close'));
        await tester.pumpAndSettle();
        for (
          var i = 0;
          i < 200 &&
              tester
                      .widget<IconButton>(
                        find.widgetWithIcon(IconButton, Icons.speed),
                      )
                      .onPressed ==
                  null;
          i++
        ) {
          await tick();
        }
        await tester.tap(find.byTooltip('Benchmark current model'));
        await tester.pumpAndSettle();
        await tester.tap(find.text('Previous reports'));
        for (
          var i = 0;
          i < 200 && find.text('Previous benchmark reports').evaluate().isEmpty;
          i++
        ) {
          await tick();
        }
        expect(find.text('Previous benchmark reports'), findsOneWidget);
        expect(find.byIcon(Icons.copy), findsOneWidget);
        await tester.tap(find.text('Close'));
        await tester.pumpAndSettle();
        expect(
          tester
              .widget<TextField>(find.byKey(const Key('text')))
              .controller!
              .text,
          'Keep this draft',
        );
      } finally {
        await tester.pumpWidget(const SizedBox());
        inbox.close();
        await tester.runAsync(() async {
          for (var i = 0; i < 30; i++) {
            try {
              root.deleteSync(recursive: true);
              break;
            } on FileSystemException {
              await Future<void>.delayed(const Duration(milliseconds: 50));
            }
          }
        });
      }
    },
  );
  for (final stopAt in [0, 1]) {
    testWidgets(
      'Stop during ${stopAt == 0 ? 'setup' : 'between runs'} starts no further read',
      (tester) async {
        final root = Directory.systemTemp.createTempSync(
          'ggtts-benchmark-stop-',
        );
        final inbox = ReceivePort();
        final workers = <Map>[];
        inbox.listen((dynamic event) {
          if (event is Map && event['kind'] == 'worker') workers.add(event);
        });
        final reached = Completer<void>();
        final resume = Completer<void>();
        Future<void> gate() async {
          if (!reached.isCompleted) reached.complete();
          await resume.future;
        }

        Future<void> tick() async {
          await tester.runAsync(
            () => Future<void>.delayed(const Duration(milliseconds: 20)),
          );
          await tester.pump();
        }

        try {
          await tester.pumpWidget(
            _page(
              control: _fakeControl(),
              render: _fakeRender(inbox.sendPort),
              reads: () async => root,
              benchmarkSetup: stopAt == 0 ? gate : null,
              benchmarkBeforeRun: stopAt == 1
                  ? (i) async {
                      if (i == 1) await gate();
                    }
                  : null,
            ),
          );
          await _prepare(tester);
          await tester.tap(find.byTooltip('Benchmark current model'));
          await tester.pumpAndSettle();
          await tester.tap(find.text('3 runs'));
          await tester.pump();
          if (stopAt == 1) {
            for (var i = 0; i < 250 && workers.isEmpty; i++) {
              await tick();
            }
            expect(workers, hasLength(1));
            final worker = workers.first['port'] as SendPort;
            worker.send('loaded');
            worker.send('handoff');
            worker.send('piece');
            worker.send('generationEnded');
            worker.send('done');
          }
          for (var i = 0; i < 250 && !reached.isCompleted; i++) {
            await tick();
          }
          expect(reached.isCompleted, isTrue);
          await tester.tap(find.text('Stop benchmark'));
          await tester.pump();
          resume.complete();
          for (
            var i = 0;
            i < 250 && find.text('Benchmark report').evaluate().isEmpty;
            i++
          ) {
            await tick();
          }
          expect(find.text('Benchmark report'), findsOneWidget);
          expect(workers, hasLength(stopAt));
        } finally {
          if (!resume.isCompleted) resume.complete();
          await tester.pumpWidget(const SizedBox());
          inbox.close();
          await tester.runAsync(() async {
            for (var i = 0; i < 30; i++) {
              try {
                root.deleteSync(recursive: true);
                break;
              } on FileSystemException {
                await Future<void>.delayed(const Duration(milliseconds: 50));
              }
            }
          });
        }
      },
    );
  }
  testWidgets('Copy report excludes private render text and error paths', (
    tester,
  ) async {
    const secret = '/private/person/story?token=secret';
    final root = Directory.systemTemp.createTempSync(
      'ggtts-benchmark-private-',
    );
    final inbox = ReceivePort();
    SendPort? worker;
    inbox.listen((dynamic event) {
      if (event is Map && event['kind'] == 'worker')
        worker = event['port'] as SendPort;
    });
    Future<void> tick() async {
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 20)),
      );
      await tester.pump();
    }

    try {
      await tester.pumpWidget(
        _page(
          control: _fakeControl(),
          render: _fakeRender(inbox.sendPort),
          reads: () async => root,
          settings: {
            'render': {
              'instruct': secret,
              'seed_salt': secret,
              'chunk_ceiling': 45,
            },
          },
        ),
      );
      await _prepare(tester);
      await tester.tap(find.byTooltip('Benchmark current model'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('3 runs'));
      await tester.pump();
      for (var i = 0; i < 250 && worker == null; i++) {
        await tick();
      }
      expect(worker, isNotNull);
      worker!.send('loaded');
      worker!.send('failPrivate');
      for (
        var i = 0;
        i < 250 && find.text('Benchmark report').evaluate().isEmpty;
        i++
      ) {
        await tick();
      }
      expect(find.text('Benchmark report'), findsOneWidget);
      String? copied;
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(SystemChannels.platform, (call) async {
            if (call.method == 'Clipboard.setData')
              copied = (call.arguments as Map)['text'] as String?;
            return null;
          });
      await tester.tap(find.text('Copy report'));
      await tester.pumpAndSettle();
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(SystemChannels.platform, null);
      expect(copied, isNotNull);
      expect(copied, isNot(contains(secret)));
      final report = jsonDecode(copied!) as Map;
      expect((report['runs'] as List).single['status'], 'incomplete');
      expect(
        ((report['options'] as Map)['render_document']
            as Map)['other_options_omitted'],
        true,
      );
    } finally {
      await tester.pumpWidget(const SizedBox());
      inbox.close();
      await tester.runAsync(() async {
        for (var i = 0; i < 30; i++) {
          try {
            root.deleteSync(recursive: true);
            break;
          } on FileSystemException {
            await Future<void>.delayed(const Duration(milliseconds: 50));
          }
        }
      });
    }
  });

  testWidgets(
    'copy saved live diagnostics omits private input, paths, options, and audio',
    (tester) async {
      const privateInput = 'PRIVATE_READER_INPUT_早晨';
      const privatePath = 'C:/private/person/story.flac';
      const privateOption = 'PRIVATE_RENDER_OPTION_TOKEN';
      final root = Directory.systemTemp.createTempSync(
        'ggtts-live-diagnostics-private-',
      );
      final inbox = ReceivePort();
      Future<void> tick() async {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 20)),
        );
        await tester.pump();
      }

      final benchmarkDir = Directory('${root.path}/benchmarks')
        ..createSync(recursive: true);
      final audioLibrary = SavedReads(Directory('${root.path}/reads'));
      const audioSamples = [0.5, -0.5, 0.25, -0.25];
      const pcmBytes = [0x40, 0x00, 0xc0, 0x00, 0x20, 0x00, 0xe0, 0x00];
      final producedAudio = await tester.runAsync(() async {
        final pending = await audioLibrary.begin(
          text: privateInput,
          options: {
            'render': {'instruct': privateOption, 'audio_path': privatePath},
          },
        );
        pending.append(Pcm(Float32List.fromList(audioSamples), 24000));
        return audioLibrary.publish(pending.finish());
      });
      final encodedAudio = await tester.runAsync(
        () => File(producedAudio!.audioPath).readAsBytes(),
      );
      final actualProducedAudio = producedAudio!;
      bool containsBytes(List<int> haystack, List<int> needle) {
        for (var start = 0; start <= haystack.length - needle.length; start++) {
          var match = true;
          for (var offset = 0; offset < needle.length; offset++) {
            if (haystack[start + offset] != needle[offset]) {
              match = false;
              break;
            }
          }
          if (match) return true;
        }
        return false;
      }

      expect(containsBytes(encodedAudio!, pcmBytes), isTrue);
      expect(actualProducedAudio.text, privateInput);
      expect(actualProducedAudio.options['render'], contains('instruct'));
      final audioText = latin1.decode(encodedAudio!);
      final audioBase64 = base64Encode(encodedAudio);
      final savedRead = LiveRead.of(
        LiveBenchmarkText(actualProducedAudio.id, 7, privateInput),
        const [DeliveryTiming(7464, 3660), DeliveryTiming(4517, 857)],
        completed: true,
        timingTraceJsonl: annotatedTwoPieceTrace,
        attempt: 1,
      );
      final report = <String, Object?>{
        'format': liveBenchmarkReportFormat,
        'profile_id': actualProducedAudio.id,
        'profile_schema': liveBenchmarkProfileSchema,
        'texts_sha256': 'f' * 64,
        'texts_source': 'bundled public fixture',
        'created_utc': '2026-12-12T00:00:00Z',
        'app_revision': 'test',
        'platform_version': 'test',
        'device': null,
        'options': {
          'selected_model': 'public-test-model',
          'load_non_file_settings': {'speaker': 'Default'},
          'render_document': {'other_options_omitted': true},
        },
        'thermal': {'warning': false},
        'timing_trace_status': 'complete',
        'reads': [savedRead.toJson()],
      };
      File(
        '${benchmarkDir.path}/live-private.json',
      ).writeAsStringSync(const JsonEncoder.withIndent('  ').convert(report));
      final savedReportJson = File('${benchmarkDir.path}/live-private.json')
          .readAsStringSync();
      expect(savedReportJson, isNot(contains(privateInput)));
      expect(savedReportJson, isNot(contains(privatePath)));
      expect(savedReportJson, isNot(contains(privateOption)));
      expect(savedReportJson, isNot(contains(audioText)));
      expect(savedReportJson, isNot(contains(audioBase64)));
      expect(savedReportJson, isNot(contains(latin1.decode(pcmBytes))));
      expect(savedReportJson, isNot(contains(base64Encode(pcmBytes))));

      try {
        await tester.pumpWidget(
          _page(
            control: _fakeControl(),
            render: _fakeRender(inbox.sendPort),
            reads: () async => root,
            settings: {
              'render': {
                'instruct': privateOption,
                'seed_salt': privateOption,
                'audio_path': privatePath,
              },
            },
          ),
        );
        await _prepare(tester);
        await tester.enterText(find.byKey(const Key('text')), privateInput);
        await tester.tap(find.byTooltip('Benchmark current model'));
        await tester.pumpAndSettle();
        await tester.tap(find.text('Previous reports'));
        for (
          var i = 0;
          i < 200 && find.text('Previous benchmark reports').evaluate().isEmpty;
          i++
        ) {
          await tick();
        }
        expect(find.text('Previous benchmark reports'), findsOneWidget);
        expect(find.byType(ListTile), findsNWidgets(2));
        await tester.tap(find.byType(ListTile).last);
        await tester.pumpAndSettle();
        expect(
          find.text('Benchmark ${actualProducedAudio.id}'),
          findsOneWidget,
        );

        String? copied;
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
            .setMockMethodCallHandler(SystemChannels.platform, (call) async {
              if (call.method == 'Clipboard.setData') {
                copied = (call.arguments as Map)['text'] as String?;
              }
              return null;
            });
        await tester.tap(find.byTooltip('Copy report'));
        await tester.pumpAndSettle();
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
            .setMockMethodCallHandler(SystemChannels.platform, null);

        expect(copied, isNotNull);
        expect(copied, contains('ggtts-read-timing/1'));
        expect(copied, contains('timing_snapshot'));
        expect(copied, isNot(contains(privateInput)));
        expect(copied, isNot(contains(privatePath)));
        expect(copied, isNot(contains(privateOption)));
        expect(copied, isNot(contains(audioText)));
        expect(copied, isNot(contains(audioBase64)));
        expect(copied, isNot(contains(latin1.decode(pcmBytes))));
        expect(copied, isNot(contains(base64Encode(pcmBytes))));
        final copiedReport = jsonDecode(copied!) as Map;
        expect(copiedReport['timing_trace_status'], 'complete');
        final copiedReads = copiedReport['reads'] as List;
        expect(copiedReads, hasLength(1));
        for (final rawRead in copiedReads) {
          final copiedRead = rawRead as Map;
          expect(copiedRead['timing_trace_status'], 'captured');
          expect(copiedRead.containsKey('audio'), isFalse);
          expect(copiedRead.containsKey('audio_base64'), isFalse);
        }
      } finally {
        await tester.pumpWidget(const SizedBox());
        inbox.close();
        await tester.runAsync(() async {
          for (var i = 0; i < 30; i++) {
            try {
              root.deleteSync(recursive: true);
              break;
            } on FileSystemException {
              await Future<void>.delayed(const Duration(milliseconds: 50));
            }
          }
        });
      }
    },
  );
}
