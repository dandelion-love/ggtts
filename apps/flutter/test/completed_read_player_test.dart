import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/completed_read_player.dart';
import 'package:ggtts_app/flac.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:ggtts_app/read_playback_notice.dart';
import 'package:ggtts_app/saved_reads.dart';
import 'package:material_ui/material_ui.dart';

import 'support/roboto.dart';

class TestAudio implements CompletedReadAudio {
  final positionEvents = StreamController<Duration>.broadcast(sync: true);
  final completionEvents = StreamController<void>.broadcast(sync: true);
  final calls = <Object>[];
  Completer<void>? resumeGate, pauseGate, seekGate;
  bool refuseDispose = false;
  Duration length = const Duration(seconds: 10);

  @override
  Stream<Duration> get positions => positionEvents.stream;
  @override
  Stream<void> get completions => completionEvents.stream;
  @override
  Future<Duration?> position() async => null;

  @override
  Future<Duration?> open(String path) async {
    calls.add(path);
    return length;
  }

  @override
  Future<void> resume() async {
    calls.add('resume');
    await resumeGate?.future;
  }

  @override
  Future<void> pause() async {
    calls.add('pause');
    await pauseGate?.future;
  }

  @override
  Future<void> seek(Duration position) async {
    calls.add(position);
    await seekGate?.future;
  }

  @override
  Future<void> dispose() async {
    calls.add('dispose');
    if (refuseDispose) throw StateError('planted disposal failure');
    await positionEvents.close();
    await completionEvents.close();
  }
}

Future<void> pumpUntil(WidgetTester tester, bool Function() ready) async {
  final deadline = DateTime.now().add(const Duration(seconds: 3));
  do {
    await Future<void>.delayed(const Duration(milliseconds: 5));
    await tester.pump();
    if (ready()) return;
  } while (DateTime.now().isBefore(deadline));
  fail('The expected playback state did not arrive');
}

void main() {
  late Directory dir;
  late File file;

  setUp(() async {
    dir = await Directory.systemTemp.createTemp('ggtts-file-player-');
    file = await File('${dir.path}/audio.flac').writeAsBytes([1]);
  });

  tearDown(() => dir.delete(recursive: true));

  testWidgets('seeks before Play and restores duration on the saved path', (
    tester,
  ) async {
    final writer = FlacWriter(file);
    writer.append(Pcm(Float32List(80000), 8000));
    writer.finish();
    final stagedAudio = TestAudio();
    final savedAudio = TestAudio();
    final stagedKey = GlobalKey<CompletedReadPlayerState>();
    Widget show(Key key, String path, TestAudio audio, {bool enabled = true}) =>
        MaterialApp(
          home: Scaffold(
            body: CompletedReadPlayer(
              key: key,
              path: path,
              enabled: enabled,
              createAudio: () => audio,
            ),
          ),
        );

    await tester.runAsync(() async {
      await tester.pumpWidget(show(stagedKey, file.path, stagedAudio));
      await pumpUntil(
        tester,
        () => find.text('0:00 / 0:10').evaluate().isNotEmpty,
      );
      expect(stagedAudio.calls, isEmpty);
      final slider = tester.widget<Slider>(find.byType(Slider));
      expect(slider.max, 10000);
      slider.onChanged!(4000);
      slider.onChangeEnd!(4000);
      await pumpUntil(
        tester,
        () => stagedAudio.calls.contains(const Duration(seconds: 4)),
      );
      expect(find.text('0:04 / 0:10'), findsOneWidget);
      expect(stagedAudio.calls, [file.path, const Duration(seconds: 4)]);

      await stagedKey.currentState!.interrupt();
      expect(stagedAudio.calls.last, 'dispose');
      final saved = await file.rename('${dir.path}/saved.flac');
      const savedKey = ValueKey('saved');
      await tester.pumpWidget(
        show(savedKey, saved.path, savedAudio, enabled: false),
      );
      await pumpUntil(
        tester,
        () => find.text('0:00 / 0:10').evaluate().isNotEmpty,
      );
      expect(tester.widget<Slider>(find.byType(Slider)).onChanged, isNull);
      await tester.pumpWidget(show(savedKey, saved.path, savedAudio));
      expect(tester.widget<Slider>(find.byType(Slider)).onChanged, isNotNull);
      expect(savedAudio.calls, isEmpty);
    });
  });

  testWidgets('a finished read plays on and is controlled outside the app', (
    tester,
  ) async {
    const channel = MethodChannel('ggtts/read_playback');
    final said = <String>[];
    final messenger = tester.binding.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(channel, (call) async {
      final phase = (call.arguments as Map?)?['phase'];
      said.add(phase == null ? call.method : '${call.method} $phase');
      return null;
    });
    addTearDown(() => messenger.setMockMethodCallHandler(channel, null));
    Future<void> press(String method) => messenger.handlePlatformMessage(
      channel.name,
      channel.codec.encodeMethodCall(MethodCall(method)),
      (_) {},
    );
    final audio = TestAudio();
    await tester.runAsync(() async {
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: CompletedReadPlayer(
              path: file.path,
              enabled: true,
              createAudio: () => audio,
              notice: ReadPlaybackNotice(enabled: true),
            ),
          ),
        ),
      );
      await tester.pump();
      expect(said, isEmpty, reason: 'a recording nobody plays has no notice');
      await tester.tap(find.byTooltip('Play completed read'));
      await pumpUntil(tester, () => audio.calls.contains('resume'));
      expect(said, ['start playing']);
      await press('pause');
      await pumpUntil(tester, () => audio.calls.contains('pause'));
      expect(said.last, 'phase paused');
      await press('play');
      await pumpUntil(
        tester,
        () => audio.calls.where((c) => c == 'resume').length == 2,
      );
      expect(said.last, 'phase playing');
      audio.completionEvents.add(null);
      await pumpUntil(tester, () => said.last == 'stop');
      expect(said.where((s) => s.startsWith('start')), hasLength(1));
      await tester.pumpWidget(const SizedBox());
      expect(said.where((s) => s == 'stop'), hasLength(1));
    });
  });

  testWidgets('plays the same file and exposes real position and transport', (
    tester,
  ) async {
    final audio = TestAudio();
    await tester.runAsync(() async {
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: CompletedReadPlayer(
              path: file.path,
              enabled: true,
              createAudio: () => audio,
            ),
          ),
        ),
      );
      expect(audio.calls, isEmpty);
      await tester.tap(find.byTooltip('Play completed read'));
      await pumpUntil(tester, () => audio.calls.contains('resume'));
      audio.positionEvents.add(const Duration(seconds: 2));
      await tester.pump();
      expect(find.text('0:02 / 0:10'), findsOneWidget);
      expect(
        tester.widget<Text>(find.text('0:02 / 0:10')).semanticsLabel,
        'Elapsed 0:02, total 0:10',
      );

      await tester.tap(find.byTooltip('Pause completed read'));
      await pumpUntil(tester, () => audio.calls.contains('pause'));
      audio.positionEvents.add(const Duration(seconds: 3));
      await tester.pump();
      expect(find.text('0:02 / 0:10'), findsOneWidget);
      final slider = tester.widget<Slider>(find.byType(Slider));
      slider.onChanged!(5500);
      slider.onChangeEnd!(5500);
      await pumpUntil(
        tester,
        () => find.text('0:05 / 0:10').evaluate().isNotEmpty,
      );
      expect(audio.calls.last, const Duration(milliseconds: 5500));
      await tester.tap(find.byTooltip('Resume completed read'));
      await pumpUntil(
        tester,
        () => audio.calls.where((entry) => entry == 'resume').length == 2,
      );
      // Back 10 s from 0:05.5 stops at the start: the old Restart.
      await tester.tap(find.byTooltip('Back 10 seconds'));
      await pumpUntil(tester, () => audio.calls.last == Duration.zero);
      audio.completionEvents.add(null);
      await tester.pump();
      expect(find.text('0:10 / 0:10'), findsOneWidget);
      await tester.tap(find.byTooltip('Play completed read'));
      await pumpUntil(
        tester,
        () => audio.calls.where((entry) => entry == 'resume').length == 3,
      );
      expect(audio.calls.where((entry) => entry == file.path), hasLength(1));
      expect(audio.calls.where((entry) => entry == 'resume'), hasLength(3));
      expect(audio.calls[audio.calls.length - 2], Duration.zero);
      await tester.pumpWidget(const SizedBox());
      await pumpUntil(tester, () => audio.calls.last == 'dispose');
    });
  });

  testWidgets(
    'back and forward 10 s move within the read and stop at its ends',
    (tester) async {
      final audio = TestAudio()..length = const Duration(seconds: 4);
      await tester.runAsync(() async {
        await tester.pumpWidget(
          MaterialApp(
            home: Scaffold(
              body: CompletedReadPlayer(
                path: file.path,
                enabled: true,
                createAudio: () => audio,
              ),
            ),
          ),
        );
        // Playing at 0:02, forward 10 s goes to the end of a 4 s read and pauses.
        await tester.tap(find.byTooltip('Play completed read'));
        await pumpUntil(tester, () => audio.calls.contains('resume'));
        audio.positionEvents.add(const Duration(seconds: 2));
        await tester.pump();
        await tester.tap(find.byTooltip('Forward 10 seconds'));
        await pumpUntil(tester, () => audio.calls.last == 'pause');
        await pumpUntil(
          tester,
          () => find.byTooltip('Play completed read').evaluate().isNotEmpty,
        );
        expect(find.text('0:04 / 0:04'), findsOneWidget);
        expect(find.byTooltip('Play completed read'), findsOneWidget);
        // Forward again at the end does nothing and raises no error.
        final before = List.of(audio.calls);
        await tester.tap(find.byTooltip('Forward 10 seconds'));
        await tester.pump();
        // Wait for the skip to finish: the controls are disabled while it runs.
        await pumpUntil(
          tester,
          () =>
              tester
                  .widget<IconButton>(find.byKey(const Key('player_back')))
                  .onPressed !=
              null,
        );
        expect(audio.calls, before);
        expect(find.text('0:04 / 0:04'), findsOneWidget);
        // Back 10 s from the end goes to 0:00.
        await tester.tap(find.byTooltip('Back 10 seconds'));
        await pumpUntil(tester, () => audio.calls.last == Duration.zero);
        expect(find.text('0:00 / 0:04'), findsOneWidget);
        // Back again at 0:00 stays there.
        await tester.tap(find.byTooltip('Back 10 seconds'));
        await pumpUntil(
          tester,
          () => audio.calls.where((c) => c == Duration.zero).length == 2,
        );
        expect(find.text('0:00 / 0:04'), findsOneWidget);
        expect(find.text('Completed audio could not play.'), findsNothing);
        await tester.pumpWidget(const SizedBox());
        await pumpUntil(tester, () => audio.calls.last == 'dispose');
      });
    },
  );

  testWidgets('a skip inside a longer read moves by 10 s each way', (
    tester,
  ) async {
    final audio = TestAudio()..length = const Duration(seconds: 30);
    await tester.runAsync(() async {
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: CompletedReadPlayer(
              path: file.path,
              enabled: true,
              createAudio: () => audio,
            ),
          ),
        ),
      );
      await tester.tap(find.byTooltip('Play completed read'));
      await pumpUntil(tester, () => audio.calls.contains('resume'));
      audio.positionEvents.add(const Duration(seconds: 3));
      await tester.pump();
      await tester.tap(find.byTooltip('Forward 10 seconds'));
      await pumpUntil(
        tester,
        () => audio.calls.contains(const Duration(seconds: 13)),
      );
      expect(find.byTooltip('Pause completed read'), findsOneWidget);
      await tester.tap(find.byTooltip('Back 10 seconds'));
      await pumpUntil(
        tester,
        () => audio.calls.last == const Duration(seconds: 3),
      );
      expect(find.byTooltip('Pause completed read'), findsOneWidget);
      await tester.pumpWidget(const SizedBox());
      await pumpUntil(tester, () => audio.calls.last == 'dispose');
    });
  });

  testWidgets(
    'Hong Kong Chinese labels preserve completed playback transport',
    (tester) async {
      tester.view.physicalSize = const Size(320, 640);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final audio = TestAudio();
      MaterialApp app(Locale locale) => MaterialApp(
        locale: locale,
        localizationsDelegates: [
          AppLocalizations.delegate,
          ...GlobalMaterialLocalizations.delegates,
        ],
        supportedLocales: AppLocalizations.supportedLocales,
        home: Scaffold(
          body: MediaQuery(
            data: const MediaQueryData(textScaler: TextScaler.linear(2)),
            child: CompletedReadPlayer(
              path: file.path,
              enabled: true,
              createAudio: () => audio,
            ),
          ),
        ),
      );

      await tester.runAsync(() async {
        const hk = Locale.fromSubtags(
          languageCode: 'zh',
          scriptCode: 'Hant',
          countryCode: 'HK',
        );
        final en = app(const Locale('en'));
        await tester.pumpWidget(en);
        await tester.tap(find.byTooltip('Play completed read'));
        await pumpUntil(tester, () => audio.calls.contains('resume'));
        await tester.pumpWidget(app(hk));
        await tester.pumpAndSettle();
        audio.positionEvents.add(const Duration(seconds: 2));
        await tester.pump();

        expect(audio.calls.where((call) => call == file.path), hasLength(1));
        expect(
          tester.widget<Text>(find.text('0:02 / 0:10')).semanticsLabel,
          '已播放 0:02，總長度 0:10',
        );
        expect(
          find.byWidgetPredicate(
            (widget) =>
                widget is Semantics &&
                widget.properties.label == '調整已完成朗讀的播放位置',
          ),
          findsOneWidget,
        );
        await tester.tap(find.byTooltip('暫停已完成的朗讀'));
        await pumpUntil(tester, () => audio.calls.contains('pause'));
        final slider = tester.widget<Slider>(find.byType(Slider));
        slider.onChanged!(5000);
        slider.onChangeEnd!(5000);
        await pumpUntil(
          tester,
          () => audio.calls.last == const Duration(seconds: 5),
        );
        await tester.tap(find.byTooltip('倒後 10 秒'));
        await pumpUntil(tester, () => audio.calls.last == Duration.zero);
        await tester.tap(find.byTooltip('播放已完成的朗讀'));
        await pumpUntil(
          tester,
          () => audio.calls.where((call) => call == 'resume').length == 2,
        );
        expect(tester.takeException(), isNull);
        await tester.pumpWidget(const SizedBox());
        await pumpUntil(tester, () => audio.calls.last == 'dispose');
      });
    },
  );

  testWidgets('interruption waits for transport and drops late old events', (
    tester,
  ) async {
    final key = GlobalKey<CompletedReadPlayerState>();
    final first = TestAudio();
    final second = TestAudio();
    final player = [first, second].iterator;
    await tester.runAsync(() async {
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: CompletedReadPlayer(
              key: key,
              path: file.path,
              enabled: true,
              createAudio: () {
                player.moveNext();
                return player.current;
              },
            ),
          ),
        ),
      );
      first.resumeGate = Completer<void>();
      await tester.tap(find.byTooltip('Play completed read'));
      await pumpUntil(tester, () => first.calls.contains('resume'));
      var interrupted = false;
      final firstInterrupt = key.currentState!.interrupt();
      final secondInterrupt = key.currentState!.interrupt();
      expect(identical(firstInterrupt, secondInterrupt), isTrue);
      final stopped = firstInterrupt.then((_) => interrupted = true);
      await tester.pump();
      expect(interrupted, isFalse);
      first.completionEvents.add(null);
      first.resumeGate!.complete();
      await stopped;
      await tester.pumpAndSettle();
      expect(first.calls.last, 'dispose');
      expect(find.text('0:00 / 0:10'), findsOneWidget);
      await tester.tap(find.byTooltip('Play completed read'));
      await pumpUntil(tester, () => second.calls.contains('resume'));
      expect(second.calls, [file.path, 'resume']);
      await tester.pumpWidget(const SizedBox());
      await pumpUntil(tester, () => second.calls.last == 'dispose');
    });
  });

  for (final skip in [false, true]) {
    testWidgets(
      'a ${skip ? 'skip' : 'drag'} straight after Pause, while the pause is '
      'still finishing, is kept and lands once it ends',
      (tester) async {
        final audio = TestAudio()..pauseGate = Completer<void>();
        await tester.runAsync(() async {
          await tester.pumpWidget(
            MaterialApp(
              home: Scaffold(
                body: CompletedReadPlayer(
                  path: file.path,
                  enabled: true,
                  createAudio: () => audio,
                ),
              ),
            ),
          );
          await tester.tap(find.byTooltip('Play completed read'));
          await pumpUntil(tester, () => audio.calls.contains('resume'));
          audio.positionEvents.add(const Duration(seconds: 1));
          await tester.pump();
          await tester.tap(find.byTooltip('Pause completed read'));
          await pumpUntil(tester, () => audio.calls.contains('pause'));
          // The pause has not returned; the button already says Resume.
          expect(find.byTooltip('Resume completed read'), findsOneWidget);
          final slider = tester.widget<Slider>(find.byType(Slider));
          if (skip) {
            final forward = find.byTooltip('Forward 10 seconds');
            expect(
              tester
                  .widget<IconButton>(
                    find.ancestor(
                      of: forward,
                      matching: find.byType(IconButton),
                    ),
                  )
                  .onPressed,
              isNotNull,
            );
            await tester.tap(forward);
          } else {
            expect(slider.onChanged, isNotNull);
            slider.onChanged!(6000);
            slider.onChangeEnd!(6000);
          }
          await tester.pump();
          final target = skip
              ? const Duration(seconds: 10)
              : const Duration(seconds: 6);
          expect(audio.calls, isNot(contains(target)));
          audio.pauseGate!.complete();
          await pumpUntil(
            tester,
            () => skip
                ? find.text('0:10 / 0:10').evaluate().isNotEmpty
                : audio.calls.contains(target),
          );
          expect(find.byTooltip('Pause completed read'), findsNothing);
          await tester.pumpWidget(const SizedBox());
        });
      },
    );
  }

  group('#1397: drags and skips that wait for an operation', () {
    late TestAudio audio;
    late GlobalKey<CompletedReadPlayerState> key;

    /// Playing at 0:01 of a 30 s read, then Pause, held unfinished.
    Future<void> pausedAndHeld(WidgetTester tester) async {
      audio = TestAudio()
        ..length = const Duration(seconds: 30)
        ..pauseGate = Completer<void>();
      key = GlobalKey<CompletedReadPlayerState>();
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: CompletedReadPlayer(
              key: key,
              path: file.path,
              enabled: true,
              createAudio: () => audio,
            ),
          ),
        ),
      );
      await tester.tap(find.byTooltip('Play completed read'));
      await pumpUntil(tester, () => audio.calls.contains('resume'));
      audio.positionEvents.add(const Duration(seconds: 1));
      await tester.pump();
      await tester.tap(find.byTooltip('Pause completed read'));
      await pumpUntil(tester, () => audio.calls.contains('pause'));
    }

    void drag(WidgetTester tester, double ms) {
      final slider = tester.widget<Slider>(find.byType(Slider));
      slider.onChanged!(ms);
      slider.onChangeEnd!(ms);
    }

    List<Duration> seeks() => audio.calls.whereType<Duration>().toList();

    testWidgets('of two drags in a row, the second lands', (tester) async {
      await tester.runAsync(() async {
        await pausedAndHeld(tester);
        drag(tester, 6000);
        await tester.pump();
        drag(tester, 9000);
        await tester.pump();
        audio.pauseGate!.complete();
        await pumpUntil(tester, () => seeks().isNotEmpty);
        await Future<void>.delayed(const Duration(milliseconds: 50));
        await tester.pump();
        expect(seeks(), [const Duration(seconds: 9)]);
        await tester.pumpWidget(const SizedBox());
      });
    });

    testWidgets('a skip after a waiting drag goes from where the drag '
        'lands', (tester) async {
      await tester.runAsync(() async {
        await pausedAndHeld(tester);
        drag(tester, 6000);
        await tester.pump();
        await tester.tap(find.byTooltip('Forward 10 seconds'));
        await tester.pump();
        audio.pauseGate!.complete();
        await pumpUntil(tester, () => seeks().isNotEmpty);
        await Future<void>.delayed(const Duration(milliseconds: 50));
        await tester.pump();
        expect(seeks(), [const Duration(seconds: 16)]);
        await tester.pumpWidget(const SizedBox());
      });
    });

    testWidgets('a drag while skips are landing replaces where they land', (
      tester,
    ) async {
      await tester.runAsync(() async {
        await pausedAndHeld(tester);
        audio.pauseGate!.complete();
        await pumpUntil(
          tester,
          () => find.byTooltip('Resume completed read').evaluate().isNotEmpty,
        );
        audio.seekGate = Completer<void>();
        await tester.tap(find.byTooltip('Forward 10 seconds'));
        await pumpUntil(tester, () => seeks().isNotEmpty);
        // The skip's seek is under way; a drag released now must not be
        // lost.
        drag(tester, 3000);
        await tester.pump();
        audio.seekGate!.complete();
        audio.seekGate = null;
        await pumpUntil(
          tester,
          () => seeks().contains(const Duration(seconds: 3)),
        );
        expect(seeks().last, const Duration(seconds: 3));
        await tester.pumpWidget(const SizedBox());
      });
    });

    testWidgets('a drag to the very end that waits still ends the read, so '
        'Play starts again from 0:00', (tester) async {
      await tester.runAsync(() async {
        await pausedAndHeld(tester);
        drag(tester, 30000);
        await tester.pump();
        audio.pauseGate!.complete();
        await pumpUntil(
          tester,
          () => seeks().contains(const Duration(seconds: 30)),
        );
        await pumpUntil(
          tester,
          () => find.byTooltip('Play completed read').evaluate().isNotEmpty,
        );
        final before = audio.calls.length;
        await tester.tap(find.byTooltip('Play completed read'));
        await pumpUntil(
          tester,
          () => audio.calls.skip(before).contains('resume'),
        );
        expect(audio.calls.skip(before), [Duration.zero, 'resume']);
        await tester.pumpWidget(const SizedBox());
      });
    });

    testWidgets('interrupt() drops a waiting drag, so the next Play does '
        'not jump to it', (tester) async {
      await tester.runAsync(() async {
        await pausedAndHeld(tester);
        drag(tester, 6000);
        await tester.pump();
        final interrupted = key.currentState!.interrupt();
        audio.pauseGate!.complete();
        await interrupted;
        await tester.pump();
        expect(seeks(), isEmpty);
        await tester.tap(find.byTooltip('Play completed read'));
        await pumpUntil(
          tester,
          () => audio.calls.where((c) => c == 'resume').length == 2,
        );
        // A leftover drag would run once that resume is done.
        await Future<void>.delayed(const Duration(milliseconds: 100));
        await tester.pump();
        expect(seeks(), isEmpty);
        await tester.pumpWidget(const SizedBox());
      });
    });

    testWidgets('a pause that fails drops a waiting drag', (tester) async {
      await tester.runAsync(() async {
        await pausedAndHeld(tester);
        drag(tester, 6000);
        await tester.pump();
        audio.pauseGate!.completeError(StateError('planted pause failure'));
        await pumpUntil(
          tester,
          () => find
              .text('Completed audio could not play.')
              .evaluate()
              .isNotEmpty,
        );
        await Future<void>.delayed(const Duration(milliseconds: 50));
        await tester.pump();
        expect(seeks(), isEmpty);
        await tester.pumpWidget(const SizedBox());
      });
    });
  });

  testWidgets('stream failure retires pending playback before a fresh retry', (
    tester,
  ) async {
    final first = TestAudio()..resumeGate = Completer<void>();
    final second = TestAudio();
    var opens = 0;
    await tester.runAsync(() async {
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: CompletedReadPlayer(
              path: file.path,
              enabled: true,
              createAudio: () => opens++ == 0 ? first : second,
            ),
          ),
        ),
      );
      final play = find.byWidgetPredicate(
        (widget) =>
            widget is IconButton && widget.tooltip == 'Play completed read',
      );
      await tester.tap(play);
      await pumpUntil(tester, () => first.calls.contains('resume'));
      first.positionEvents.add(const Duration(seconds: 3));
      first.positionEvents.addError(StateError('planted stream error'));
      first.completionEvents.addError(StateError('duplicate error'));
      await tester.pump();
      expect(find.text('Completed audio could not play.'), findsOneWidget);
      expect(tester.widget<IconButton>(play).onPressed, isNull);
      expect(first.calls, [file.path, 'resume']);

      first.resumeGate!.complete();
      await pumpUntil(
        tester,
        () =>
            first.calls.last == 'dispose' &&
            tester.widget<IconButton>(play).onPressed != null,
      );
      expect(first.calls.where((call) => call == 'dispose'), hasLength(1));
      expect(find.text('0:00 / Unavailable'), findsOneWidget);
      await tester.tap(play);
      await pumpUntil(tester, () => second.calls.contains('resume'));
      expect(second.calls, [file.path, 'resume']);
      expect(find.text('Completed audio could not play.'), findsNothing);
      await tester.pumpWidget(const SizedBox());
      await pumpUntil(tester, () => second.calls.last == 'dispose');
    });
  });

  testWidgets('failed disposal fences transport retry and live handoff', (
    tester,
  ) async {
    final key = GlobalKey<CompletedReadPlayerState>();
    final audio = TestAudio()..refuseDispose = true;
    var opens = 0;
    await tester.runAsync(() async {
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: CompletedReadPlayer(
              key: key,
              path: file.path,
              enabled: true,
              createAudio: () {
                opens++;
                return audio;
              },
            ),
          ),
        ),
      );
      await tester.tap(find.byTooltip('Play completed read'));
      await pumpUntil(tester, () => audio.calls.contains('resume'));
      audio.completionEvents.addError(
        StateError('planted completion stream error'),
      );
      final error = find.text(
        'Completed playback could not stop. Restart the app before playing again.',
      );
      await pumpUntil(tester, () => error.evaluate().isNotEmpty);
      final play = tester.widget<IconButton>(
        find.byWidgetPredicate(
          (widget) =>
              widget is IconButton && widget.tooltip == 'Play completed read',
        ),
      );
      expect(play.onPressed, isNull);
      expect(opens, 1);
      await expectLater(key.currentState!.interrupt(), throwsStateError);
      await tester.pumpWidget(const SizedBox());
      await audio.positionEvents.close();
      await audio.completionEvents.close();
    });
  });

  testWidgets('missing file never creates a playback backend', (tester) async {
    file.deleteSync();
    var opened = false;
    await tester.runAsync(() async {
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: CompletedReadPlayer(
              path: file.path,
              enabled: true,
              createAudio: () {
                opened = true;
                return TestAudio();
              },
            ),
          ),
        ),
      );
      await tester.tap(find.byTooltip('Play completed read'));
      await pumpUntil(
        tester,
        () =>
            find.text('Completed audio could not play.').evaluate().isNotEmpty,
      );
      expect(opened, isFalse);
      expect(find.text('Completed audio could not play.'), findsOneWidget);
    });
  });

  test(
    'an incomplete or missing stage cannot replace the latest source',
    () async {
      final result = PendingReadInfo(
        token: 'old',
        text: '',
        options: {},
        audioPath: file.path,
      );
      final invalid = PendingReadInfo(
        token: 'old',
        text: '',
        options: {},
        audioPath: file.path,
        problem: 'Incomplete',
      );
      var current = true;
      Future<String?> lookup(Future<List<PendingReadInfo>> Function() stages) =>
          completedReadAudioPath(
            token: 'old',
            completed: stages,
            isCurrent: () => current,
          );

      expect(await lookup(() async => [invalid]), isNull);
      expect(await lookup(() async => [result]), file.path);
      final pending = Completer<List<PendingReadInfo>>();
      final old = lookup(() => pending.future);
      current = false;
      pending.complete([result]);
      expect(await old, isNull);
      current = true;
      await file.delete();
      expect(await lookup(() async => [result]), isNull);
    },
  );

  testWidgets('a real drag across 10:00 on a phone at text scale 1.3 seeks '
      'where it is released and shows that time', (tester) async {
    tester.view.physicalSize = const Size(360, 780);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final audio = TestAudio()..length = const Duration(minutes: 12);
    await tester.runAsync(() async {
      await loadRoboto();
      await tester.pumpWidget(
        MaterialApp(
          theme: ThemeData(fontFamily: 'Roboto'),
          builder: (context, child) => MediaQuery(
            data: MediaQuery.of(context)
                .copyWith(textScaler: const TextScaler.linear(1.3)),
            child: child!,
          ),
          home: Scaffold(
            body: Align(
              alignment: Alignment.bottomCenter,
              // As in the reader's collapsed play area: 4 dp each side and
              // the expand button after the time.
              child: Padding(
                padding: const EdgeInsets.symmetric(horizontal: 4),
                child: CompletedReadPlayer(
                  path: file.path,
                  enabled: true,
                  createAudio: () => audio,
                  trailing: [
                    IconButton(
                      onPressed: () {},
                      icon: const Icon(Icons.expand_less),
                    ),
                  ],
                ),
              ),
            ),
          ),
        ),
      );
      // Open the read (its length comes from the player), then pause.
      await tester.tap(find.byKey(const Key('player_play')));
      await pumpUntil(tester, () => audio.calls.contains('resume'));
      await pumpUntil(
        tester,
        () =>
            tester
                .widget<IconButton>(find.byKey(const Key('player_play')))
                .onPressed !=
            null,
      );
      await tester.tap(find.byKey(const Key('player_play')));
      await pumpUntil(tester, () => audio.calls.contains('pause'));
      // Start at 9:30.
      await pumpUntil(
        tester,
        () => tester.widget<Slider>(find.byType(Slider)).onChanged != null,
      );
      final slider = tester.widget<Slider>(find.byType(Slider));
      slider.onChanged!(570000);
      slider.onChangeEnd!(570000);
      await pumpUntil(
        tester,
        () => audio.calls.contains(const Duration(seconds: 570)),
      );
      expect(find.text('9:30 / 12:00'), findsOneWidget);

      // Drag the thumb by finger from 9:30 to about 10:30 and let go.
      Offset at(double ms) {
        final box = tester.getRect(find.byType(Slider));
        // The track runs between the thumb overlay's insets at each end.
        const inset = 24.0;
        final left = box.left + inset, right = box.right - inset;
        return Offset(left + (right - left) * ms / 720000, box.center.dy);
      }

      final gesture = await tester.startGesture(at(570000));
      await tester.pump();
      for (var ms = 575000.0; ms <= 630000; ms += 5000) {
        await gesture.moveTo(at(ms));
        await tester.pump();
      }
      final released = tester.widget<Slider>(find.byType(Slider)).value;
      await gesture.up();
      await pumpUntil(tester, () => audio.calls.last is Duration);
      final seek = audio.calls.last as Duration;
      expect(released, greaterThan(600000));
      expect(seek.inMilliseconds, closeTo(released, 1));
      final shown = Duration(milliseconds: released.round());
      expect(
        find.text(
          '${shown.inMinutes}:${(shown.inSeconds % 60).toString().padLeft(2, '0')} / 12:00',
        ),
        findsOneWidget,
      );
    });
  });

  testWidgets('three quick taps on forward add up to 30 s', (tester) async {
    final audio = TestAudio()..length = const Duration(minutes: 2);
    final seekGate = Completer<void>();
    final slow = _SlowSeekAudio(audio, seekGate.future);
    await tester.runAsync(() async {
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: CompletedReadPlayer(
              path: file.path,
              enabled: true,
              createAudio: () => slow,
            ),
          ),
        ),
      );
      await tester.tap(find.byKey(const Key('player_play')));
      await pumpUntil(tester, () => audio.calls.contains('resume'));
      await pumpUntil(
        tester,
        () =>
            tester
                .widget<IconButton>(find.byKey(const Key('player_forward')))
                .onPressed !=
            null,
      );
      // The first seek is held, so the next two taps arrive while it runs.
      for (var i = 0; i < 3; i++) {
        await tester.tap(find.byKey(const Key('player_forward')));
        await tester.pump();
      }
      expect(find.text('0:30 / 2:00'), findsOneWidget);
      seekGate.complete();
      await pumpUntil(
        tester,
        () => audio.calls.contains(const Duration(seconds: 30)),
      );
      expect(
        audio.calls.whereType<Duration>().last,
        const Duration(seconds: 30),
      );
      expect(find.text('0:30 / 2:00'), findsOneWidget);
    });
  });

  testWidgets('after a drag to the very end, Play starts again from 0:00', (
    tester,
  ) async {
    final audio = TestAudio()..length = const Duration(seconds: 20);
    await tester.runAsync(() async {
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: CompletedReadPlayer(
              path: file.path,
              enabled: true,
              createAudio: () => audio,
            ),
          ),
        ),
      );
      await tester.tap(find.byKey(const Key('player_play')));
      await pumpUntil(tester, () => audio.calls.contains('resume'));
      await pumpUntil(
        tester,
        () =>
            tester
                .widget<IconButton>(find.byKey(const Key('player_play')))
                .onPressed !=
            null,
      );
      await tester.tap(find.byKey(const Key('player_play')));
      await pumpUntil(tester, () => audio.calls.contains('pause'));
      await pumpUntil(
        tester,
        () => tester.widget<Slider>(find.byType(Slider)).onChanged != null,
      );
      final slider = tester.widget<Slider>(find.byType(Slider));
      slider.onChanged!(20000);
      slider.onChangeEnd!(20000);
      await pumpUntil(
        tester,
        () => audio.calls.contains(const Duration(seconds: 20)),
      );
      await pumpUntil(
        tester,
        () =>
            tester
                .widget<IconButton>(find.byKey(const Key('player_play')))
                .onPressed !=
            null,
      );
      audio.calls.clear();
      await tester.tap(find.byKey(const Key('player_play')));
      await pumpUntil(tester, () => audio.calls.contains('resume'));
      expect(audio.calls, [Duration.zero, 'resume']);
    });
  });

  testWidgets('the row keeps its shape as the time gains a digit, at every '
      'width and text size', (tester) async {
    await tester.runAsync(loadRoboto);
    Future<double> rowHeight(double width, double scale, String time) async {
      await tester.pumpWidget(
        MaterialApp(
          theme: ThemeData(fontFamily: 'Roboto'),
          builder: (context, child) => MediaQuery(
            data: MediaQuery.of(context)
                .copyWith(textScaler: TextScaler.linear(scale)),
            child: child!,
          ),
          home: Scaffold(
            body: Align(
              alignment: Alignment.topLeft,
              child: SizedBox(
                width: width,
                child: CompactPlayerRow(
                  playing: false,
                  playTooltip: 'Play',
                  onPlay: () {},
                  onBack: () {},
                  onForward: () {},
                  position: 0,
                  max: 1,
                  positionLabel: 'Position',
                  time: time,
                  trailing: [
                    IconButton(onPressed: () {}, icon: const Icon(Icons.stop)),
                  ],
                ),
              ),
            ),
          ),
        ),
      );
      return tester.getSize(find.byKey(const Key('compact_player'))).height;
    }

    for (final scale in [1.0, 1.3]) {
      for (var width = 300.0; width <= 1000; width += 4) {
        expect(
          await rowHeight(width, scale, '10:00 / 12:00'),
          await rowHeight(width, scale, '9:59 / 12:00'),
          reason: 'width $width, text scale $scale',
        );
        expect(tester.takeException(), isNull, reason: 'width $width');
      }
    }
  });

  testWidgets('a release at the end before the first Play counts as the end, '
      'even where the player is a little longer than the header', (
    tester,
  ) async {
    final writer = FlacWriter(file);
    writer.append(Pcm(Float32List(80000), 8000));
    writer.finish();
    final audio = TestAudio()
      ..length = const Duration(seconds: 10, milliseconds: 1);
    await tester.runAsync(() async {
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: CompletedReadPlayer(
              path: file.path,
              enabled: true,
              createAudio: () => audio,
            ),
          ),
        ),
      );
      await pumpUntil(
        tester,
        () => find.text('0:00 / 0:10').evaluate().isNotEmpty,
      );
      final slider = tester.widget<Slider>(find.byType(Slider));
      expect(slider.max, 10000);
      slider.onChanged!(10000);
      slider.onChangeEnd!(10000);
      await pumpUntil(
        tester,
        () => audio.calls.contains(const Duration(seconds: 10)),
      );
      await pumpUntil(
        tester,
        () =>
            tester
                .widget<IconButton>(find.byKey(const Key('player_play')))
                .onPressed !=
            null,
      );
      await tester.tap(find.byKey(const Key('player_play')));
      await pumpUntil(tester, () => audio.calls.contains('resume'));
      expect(audio.calls.sublist(audio.calls.length - 2), [
        Duration.zero,
        'resume',
      ]);
    });
  });

  testWidgets('a drag survives a width change that moves the slider to the '
      'second line', (tester) async {
    await tester.runAsync(loadRoboto);
    final writer = FlacWriter(file);
    writer.append(Pcm(Float32List(8000 * 60), 8000));
    writer.finish();
    final audio = TestAudio()..length = const Duration(seconds: 60);
    final width = ValueNotifier<double>(900);
    tester.view.physicalSize = const Size(1000, 600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.runAsync(() async {
      await tester.pumpWidget(
        MaterialApp(
          theme: ThemeData(fontFamily: 'Roboto'),
          home: Scaffold(
            body: Align(
              alignment: Alignment.topLeft,
              child: ValueListenableBuilder<double>(
                valueListenable: width,
                builder: (context, w, _) => SizedBox(
                  width: w,
                  child: CompletedReadPlayer(
                    path: file.path,
                    enabled: true,
                    createAudio: () => audio,
                    trailing: [
                      IconButton(
                        onPressed: () {},
                        icon: const Icon(Icons.expand_less),
                      ),
                    ],
                  ),
                ),
              ),
            ),
          ),
        ),
      );
      await pumpUntil(
        tester,
        () => find.text('0:00 / 1:00').evaluate().isNotEmpty,
      );
      final sliderFinder = find.byType(Slider);
      final oneLine = tester
          .getSize(find.byKey(const Key('compact_player')))
          .height;
      final start = tester.getCenter(sliderFinder);
      final gesture = await tester.startGesture(start);
      await gesture.moveBy(const Offset(20, 0));
      await tester.pump();
      width.value = 360;
      await tester.pump();
      expect(
        tester.getSize(find.byKey(const Key('compact_player'))).height,
        greaterThan(oneLine),
        reason: 'the slider moved to the second line',
      );
      await gesture.moveBy(const Offset(20, 0));
      await tester.pump();
      final dragged = tester.widget<Slider>(sliderFinder).value;
      await gesture.up();
      await tester.pump();
      await pumpUntil(tester, () => audio.calls.any((c) => c is Duration));
      final seek = audio.calls.whereType<Duration>().single;
      expect(seek.inMilliseconds, closeTo(dragged, 1));
      expect(seek, greaterThan(Duration.zero));
    });
  });
}

/// Holds the first seek until [gate] completes, so taps can arrive during it.
class _SlowSeekAudio implements CompletedReadAudio {
  _SlowSeekAudio(this.inner, this.gate);
  final TestAudio inner;
  final Future<void> gate;
  bool _held = false;

  @override
  Stream<Duration> get positions => inner.positions;
  @override
  Stream<void> get completions => inner.completions;
  @override
  Future<Duration?> position() => inner.position();
  @override
  Future<Duration?> open(String path) => inner.open(path);
  @override
  Future<void> resume() => inner.resume();
  @override
  Future<void> pause() => inner.pause();
  @override
  Future<void> seek(Duration position) async {
    if (!_held) {
      _held = true;
      await gate;
    }
    await inner.seek(position);
  }

  @override
  Future<void> dispose() => inner.dispose();
}
