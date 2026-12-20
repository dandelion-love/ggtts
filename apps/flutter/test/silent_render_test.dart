import 'dart:io';
import 'dart:isolate';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/completed_read_player.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:ggtts_app/main.dart' show ReadPage, renderWithSession;
import 'package:ggtts_app/saved_reads.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/shared_engine_session.dart';

import 'replay_player_fake.dart';
import 'resident_cancel_retention_test.dart' show Api, TestAudio;
import 'queue_ui_lifecycle_test.dart' show fakeControl;

void emitPcm(bool Function(Pcm) write) =>
    write(Pcm(Float32List.fromList(List.filled(4200, 0.125)), 24000));

void main() {
  late Directory root;
  late Api api;
  late SharedEngineSession session;

  setUp(() async {
    root = await Directory.systemTemp.createTemp('reader-render-test-');
    api = Api()..action = emitPcm;
    session = SharedEngineSession(api);
  });

  tearDown(() async {
    await session.close();
    await root.delete(recursive: true);
  });

  var stopRequested = false;
  Future<List<Map>> run({TestAudio? audio}) async {
    final port = ReceivePort();
    final messages = <Map>[];
    final result = port.firstWhere((dynamic event) {
      final e = event as Map;
      if (e['silentStopCheck'] case final SendPort reply) {
        reply.send(stopRequested);
        return false;
      }
      messages.add(e);
      return e['done'] == true || e['stopped'] == true || e['error'] != null;
    });
    try {
      await renderWithSession(
        {
          'port': port.sendPort,
          'timingPort': port.sendPort,
          if (audio != null)
            'audio': 1
          else ...{
            'silent': true,
            'adaptiveTrial': true,
            'adaptivePlanningOpening': 12,
            'playbackPrebufferMs': 1000,
            'queueMonitorManaged': true,
            'captureReadTiming': true,
          },
          'text': 'Public test passage.',
          'load': <String, Object?>{},
          'render': <String, Object?>{},
          'options': <String, Object?>{},
          'library': root.path,
          'cancellable': true,
          'token': 1,
        },
        session,
        attachAudio: (_) => audio ?? (throw StateError('Output must not open')),
      );
      await result.timeout(const Duration(seconds: 2));
      return messages;
    } finally {
      port.close();
    }
  }

  test('Speak and silent Render produce the same finalized FLAC', () async {
    final audio = TestAudio();
    final speak = await run(audio: audio);
    final render = await run();
    expect(speak.last['done'], true);
    expect(render.last['done'], true);
    expect(audio.pieces, greaterThan(0));
    expect(audio.released, true);
    expect(speak.any((e) => e['audioHandedOff'] == true), true);
    final keys = render.expand((e) => e.keys).toSet();
    expect(
      keys,
      containsAll([
        'pieceMetrics',
        'silentGenerationMs',
        'renderPieces',
        'capturedAudioMs',
      ]),
    );
    expect(
      keys.intersection({'audioReady', 'audioHandedOff', 'readTimingEvent'}),
      isEmpty,
    );
    final timings = render
        .map((e) => e['timing'])
        .whereType<String>()
        .join(' ');
    expect(timings, contains('event=capture'));
    for (final playbackEvent in [
      'event=drain',
      'event=first_audio',
      'handoff_ms',
    ]) {
      expect(timings, isNot(contains(playbackEvent)));
    }

    final completed = await SavedReads(root).completedPending();
    expect(completed.length, 2);
    final byToken = {for (final read in completed) read.token: read};
    final live = byToken[speak.last['token']]!;
    final silent = byToken[render.last['token']]!;
    expect(silent.text, live.text);
    expect(silent.options, live.options);
    final flac = await File(silent.audioPath).readAsBytes();
    expect(flac.length, greaterThan(42));
    expect(flac, await File(live.audioPath).readAsBytes());
  });

  testWidgets('Render action runs with Stop and does not autoplay', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(800, 1200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final messages = ReceivePort();
    addTearDown(messages.close);
    messages.listen((_) {});
    var replayCalls = 0;
    final release = '${root.path}/release-render';
    Future<void> waitFor(Finder finder) async {
      for (var i = 0; i < 250 && finder.evaluate().isEmpty; i++) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 20)),
        );
        await tester.pump(const Duration(milliseconds: 20));
      }
      expect(finder, findsOneWidget);
    }

    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          prepare: (_) async => {
            'schema': <String, Object?>{},
            'capabilities': {'cancellable': true},
          },
          loadSettings: () async => {},
          readDirectory: () async => root,
          controlEntry: fakeControl(messages.sendPort),
          renderEntry: heldRender(release),
          replayPlayerForTesting: () => ReplayPlayerFake(
            playFile: (_) async {
              replayCalls++;
            },
          ),
        ),
      ),
    );
    try {
      await waitFor(find.text('Model ready.'));
      await tester.enterText(
        find.byKey(const Key('text')),
        'Public test passage.',
      );
      await tester.pump(const Duration(milliseconds: 600));
      expect(find.text('Speak'), findsOneWidget);
      final button = find.text('Render');
      await tester.ensureVisible(button);
      await tester.tap(button);
      await tester.pump();
      await waitFor(find.text('Stop'));
      await waitFor(find.text('Rendering audio… 1 piece captured'));
      expect(find.text('Pause'), findsNothing);
      expect(replayCalls, 0);
      File(release).writeAsStringSync('finish');
      await waitFor(find.text('Render complete'));
      // Let the player finish reading and closing the FLAC header before
      // disposing the widget. Seeking should be available before first Play.
      await waitFor(
        find.descendant(
          of: find.byType(CompletedReadPlayer),
          matching: find.byWidgetPredicate(
            (w) => w is Slider && w.onChanged != null,
          ),
        ),
      );
      expect(find.text('Save read'), findsOneWidget);
      expect(replayCalls, 0);
      final completed = await tester.runAsync(
        () => SavedReads(root).completedPending(),
      );
      expect(completed, hasLength(1));
    } finally {
      if (!File(release).existsSync()) {
        File(release).writeAsStringSync('finish');
      }
      await tester.pumpWidget(const SizedBox.shrink());
      await tester.pump();
    }
  });

  testWidgets('Hong Kong Chinese reader stops a long Render without clipping', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(320, 640);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final messages = ReceivePort();
    addTearDown(messages.close);
    messages.listen((_) {});
    final release = '${root.path}/release-localized-render';

    Future<void> waitFor(Finder finder) async {
      for (var i = 0; i < 250 && finder.evaluate().isEmpty; i++) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 20)),
        );
        await tester.pump(const Duration(milliseconds: 20));
      }
      expect(finder, findsOneWidget);
    }

    await tester.pumpWidget(
      MaterialApp(
        locale: const Locale.fromSubtags(
          languageCode: 'zh',
          scriptCode: 'Hant',
          countryCode: 'HK',
        ),
        localizationsDelegates: [
          AppLocalizations.delegate,
          ...GlobalMaterialLocalizations.delegates,
        ],
        supportedLocales: AppLocalizations.supportedLocales,
        builder: (context, child) => MediaQuery(
          data: MediaQuery.of(context)
              .copyWith(textScaler: const TextScaler.linear(2)),
          child: child!,
        ),
        home: ReadPage(
          prepare: (_) async => {
            'schema': <String, Object?>{},
            'capabilities': {'cancellable': true},
          },
          loadSettings: () async => {},
          readDirectory: () async => root,
          controlEntry: fakeControl(messages.sendPort),
          renderEntry: heldRender(release),
        ),
      ),
    );
    try {
      await waitFor(find.text('模型已就緒。'));
      final box = find.byKey(const Key('text'));
      final passage = List.filled(30, '呢段係公共測試文字。').join();
      await tester.enterText(box, passage);
      await tester.pump(const Duration(milliseconds: 600));
      expect(find.text('朗讀'), findsOneWidget);
      expect(find.text('${passage.runes.length} 個字元'), findsOneWidget);
      final render = find.text('靜默生成');
      await tester.ensureVisible(render);
      await tester.tap(render);
      await tester.pump();
      final stop = find.widgetWithText(FilledButton, '停止').last;
      await waitFor(find.text('正在生成音訊… 已擷取 1 個片段'));
      await tester.ensureVisible(stop);
      await tester.tap(stop);
      await tester.pump();
      File(release).writeAsStringSync('finish');
      await waitFor(find.text('已停止朗讀。'));
      expect(tester.takeException(), isNull);
      expect(
        await tester.runAsync(() => SavedReads(root).completedPending()),
        isEmpty,
      );
    } finally {
      if (!File(release).existsSync()) {
        File(release).writeAsStringSync('finish');
      }
      await tester.pumpWidget(const SizedBox.shrink());
      await tester.pump();
    }
  });

  test('Native cancellation discards staged PCM and permits retry', () async {
    api.action = (write) {
      emitPcm(write);
      stopRequested = true;
      throw GgttsException(-5, 'stopped');
    };
    expect((await run()).last['stopped'], true);
    expect(await SavedReads(root).completedPending(), isEmpty);
    expect(root.listSync(), isEmpty);
    expect(api.frees, 0);
    stopRequested = false;
    api.action = emitPcm;
    expect((await run()).last['done'], true);
    expect(api.loads, 1);
    expect(api.frees, 0);
  });

  test('Unconfirmed native stop evicts the resident model', () async {
    api.action = (_) => throw GgttsException(-5, 'unconfirmed');
    await run();
    expect(api.frees, 1);
    api.action = emitPcm;
    expect((await run()).last['done'], true);
    expect(api.loads, 2);
  });

  test('Capture failure discards staged PCM and permits retry', () async {
    api.action = (write) {
      emitPcm(write);
      write(Pcm(Float32List(4), 16000));
    };
    expect((await run()).last['error'], contains('sample rate changed'));
    expect(await SavedReads(root).completedPending(), isEmpty);
    expect(root.listSync(), isEmpty);
    api.action = emitPcm;
    expect((await run()).last['done'], true);
  });
}

void Function(Map<String, Object?>) heldRender(String release) =>
    (request) async {
      if (request['silent'] != true) {
        throw StateError('Expected silent dispatch');
      }
      final session = SharedEngineSession(
        Api()
          ..action = (write) {
            emitPcm(write);
            final deadline = Stopwatch()..start();
            while (!File(release).existsSync() &&
                deadline.elapsed < const Duration(seconds: 5)) {
              sleep(const Duration(milliseconds: 10));
            }
          },
      );
      await renderWithSession(
        request,
        session,
        closeSession: true,
        attachAudio: (_) => throw StateError('Output must not open'),
      );
    };
