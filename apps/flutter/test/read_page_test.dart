import 'dart:async';
import 'dart:io' show HttpException;
import 'dart:ui' show SemanticsFlag;

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/playback_session.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/verified_model_transfer.dart';

class FakePrepareCancellation implements PrepareCancellation {
  @override
  int get token => 1;
  int signals = 0;
  int closes = 0;
  @override
  void signal() {
    signals++;
  }

  @override
  void close() {
    closes++;
  }
}

void main() {
  testWidgets('preparation status and errors are accessibility live regions', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    final pending = Completer<Map<String, Object?>>();
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          collapseModelWhenReady: false,
          loadSettings: () async => {},
          prepare: (_) => pending.future,
        ),
      ),
    );
    await tester.pump();
    expect(
      tester
          .getSemantics(find.byKey(const Key('status')))
          .hasFlag(SemanticsFlag.isLiveRegion),
      isTrue,
    );
    pending.completeError(StateError('unavailable'));
    await tester.pumpAndSettle();
    expect(
      tester
          .getSemantics(find.byKey(const Key('error_announcement')))
          .hasFlag(SemanticsFlag.isLiveRegion),
      isTrue,
    );
    semantics.dispose();
  });
  testWidgets('0.6B model does not offer 1.7B emotion presets', (tester) async {
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          collapseModelWhenReady: false,
          loadSettings: () async => {
            'load': {'model': 'hk-cantonese-0.6b'},
          },
          prepare: (_) async => {
            'schema': {
              'properties': {
                'render': {
                  'properties': {
                    'steer': {},
                    'steer_scale': {},
                    'steer_layers': {},
                  },
                },
              },
            },
            'capabilities': {'steering': true},
          },
        ),
      ),
    );
    await tester.pumpAndSettle();
    await tester.ensureVisible(find.byKey(const Key('advanced_controls')));
    await tester.tap(find.byKey(const Key('advanced_controls')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('steering_preset')), findsNothing);
    expect(find.byKey(const Key('steering')), findsOneWidget);
  });
  testWidgets('stopping preparation reports a failed temporary-file cleanup', (
    tester,
  ) async {
    final pending = Completer<Map<String, Object?>>();
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          collapseModelWhenReady: false,
          loadSettings: () async => {},
          sharedDocumentOverride: (_, _) => pending.future,
          prepare: (_) async => {},
        ),
      ),
    );
    await tester.pump();
    await tester.tap(find.byKey(const Key('stop_preparation')));
    await tester.pump();
    pending.completeError(
      ModelTemporaryFileCleanupFailure(
        const ModelTransferCancelled(),
        StateError('private provider path'),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('Model preparation cleanup failed.'), findsOneWidget);
    expect(
      find.textContaining('temporary model file could not be removed'),
      findsOneWidget,
    );
    expect(find.textContaining('private provider path'), findsNothing);
    expect(find.text('Model preparation stopped.'), findsNothing);
  });
  testWidgets('long voice names remain selectable at enlarged text size', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(320, 640);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    const voice = 'A particularly long descriptive voice name';
    await tester.pumpWidget(
      MaterialApp(
        builder: (context, child) => MediaQuery(
          data: MediaQuery.of(context)
              .copyWith(textScaler: const TextScaler.linear(2)),
          child: child!,
        ),
        home: ReadPage(
          collapseModelWhenReady: false,
          loadSettings: () async => {},
          prepare: (_) async => {
            'schema': {
              'properties': {
                'load': {
                  'properties': {'speaker': {}},
                },
              },
            },
            'capabilities': {
              'speaker_names': [voice],
            },
          },
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    await tester.ensureVisible(find.byKey(const Key('voice')));
    await tester.tap(find.byKey(const Key('voice')));
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    expect(tester.getSize(find.text(voice).last).height, greaterThan(48));
    await tester.tap(find.text(voice).last);
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    expect(find.text(voice), findsOneWidget);
  });
  testWidgets('voice choice is visible before the reader content', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(360, 720);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          collapseModelWhenReady: false,
          loadSettings: () async => {},
          prepare: (_) async => {
            'schema': {
              'properties': {
                'load': {
                  'properties': {'speaker': {}},
                },
              },
            },
            'capabilities': {
              'speaker_names': ['voice-a', 'voice-b'],
            },
          },
        ),
      ),
    );
    await tester.pumpAndSettle();
    final voice = find.byKey(const Key('voice'));
    final editor = find.byKey(const Key('text'));
    expect(
      tester.getBottomLeft(voice).dy,
      lessThan(tester.getTopLeft(editor).dy),
    );
    expect(tester.getBottomLeft(voice).dy, lessThan(720));
    await tester.tap(voice);
    await tester.pumpAndSettle();
    await tester.tap(find.text('voice-b').last);
    await tester.pumpAndSettle();
    expect(find.text('voice-b'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });
  testWidgets('missing-model recovery fits narrow enlarged displays', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(320, 640);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    await tester.pumpWidget(
      MaterialApp(
        builder: (context, child) => MediaQuery(
          data: MediaQuery.of(context)
              .copyWith(textScaler: const TextScaler.linear(2)),
          child: child!,
        ),
        home: ReadPage(
          collapseModelWhenReady: false,
          loadSettings: () async => {},
          prepare: (doc) async {
            if ((doc['load'] as Map)['offline'] == true) {
              throw StateError(
                'talker test.gguf is not in the cache (/cache/test.gguf) and offline mode does not download it from https://example.test/test.gguf',
              );
            }
            return {
              'schema': <String, Object?>{},
              'capabilities': <String, Object?>{},
            };
          },
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    final download = find.text('Download missing model files');
    await tester.ensureVisible(download);
    await tester.tap(download);
    await tester.pumpAndSettle();
    expect(find.text('Model ready.'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });
  testWidgets('reader controls fit a narrow screen with enlarged text', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(320, 640);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    await tester.pumpWidget(
      MaterialApp(
        builder: (context, child) => MediaQuery(
          data: MediaQuery.of(context)
              .copyWith(textScaler: const TextScaler.linear(2)),
          child: child!,
        ),
        home: ReadPage(
          collapseModelWhenReady: false,
          loadSettings: () async => {},
          prepare: (_) async => {
            'schema': {
              'properties': {
                'render': {
                  'properties': {
                    'steer': {},
                    'steer_scale': {},
                    'steer_layers': {},
                  },
                },
              },
            },
            'capabilities': {'steering': true},
          },
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    await tester.ensureVisible(find.byKey(const Key('advanced_controls')));
    await tester.tap(find.byKey(const Key('advanced_controls')));
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    await tester.ensureVisible(find.byKey(const Key('steering_preset')));
    await tester.tap(find.byKey(const Key('steering_preset')));
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    expect(
      tester.getSize(find.text('Use saved or manual steering').last).height,
      greaterThan(48),
    );
    await tester.tap(find.text('Sad').last);
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
  });
  testWidgets('model status uses the loaded engine catalog title', (
    tester,
  ) async {
    const model = PublishedModel(
      id: 'future-model',
      title: 'New Cantonese model',
      description: '',
      engine: 'qwen3-tts',
      sizeBytes: 1,
      voices: 1,
      isDefault: false,
    );
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          collapseModelWhenReady: false,
          loadSettings: () async => {
            'load': {'model': model.id},
          },
          loadCatalogOverride: () async => [...legacyModels, model],
          prepare: (_) async => {
            'schema': <String, Object?>{},
            'capabilities': <String, Object?>{},
          },
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('New Cantonese model'), findsOneWidget);
    expect(find.text('Custom model'), findsNothing);
  });
  test('audio interruption offers a useful way to resume', () {
    final interruption = StateError('Android audio was interrupted.');
    expect(
      readFailureMessage(interruption, restartRequired: false, hasBook: true),
      'Playback was interrupted. Start again from the selected chapter.',
    );
    expect(
      readFailureMessage(interruption, restartRequired: false, hasBook: false),
      'Playback was interrupted. Start the read again.',
    );
    expect(
      readFailureMessage(interruption, restartRequired: true, hasBook: true),
      contains('Restart the app'),
    );
  });
  test('an Android interruption names its cause, never another app', () {
    String message(int code, {bool hasBook = false}) => readFailureMessage(
      StateError(androidInterruptionMessage(code)),
      restartRequired: false,
      hasBook: hasBook,
    );
    expect(message(1), startsWith('Another app took the audio for a moment'));
    expect(message(2), startsWith('Another app started playing audio'));
    expect(message(3), startsWith('The read stopped when the app left'));
    // An output failure, or a cause this build does not know, is generic.
    expect(message(4), 'Playback was interrupted. Start the read again.');
    expect(message(-1), 'Playback was interrupted. Start the read again.');
    expect(
      message(4, hasBook: true),
      'Playback was interrupted. Start again from the selected chapter.',
    );
    expect(androidInterruptionMessage(1), contains('(focus-transient)'));
    expect(androidInterruptionMessage(2), contains('(focus)'));
    expect(androidInterruptionMessage(3), contains('(activity-stopped)'));
    expect(androidInterruptionMessage(4), contains('(output)'));
    for (final code in [1, 2, 3, 4, -1]) {
      final error = StateError(androidInterruptionMessage(code));
      expect(isAndroidInterruption(error), isTrue);
    }
    expect(isAndroidInterruption(StateError('planted failure')), isFalse);
  });
  testWidgets(
    'invalid prepared voice gives a useful action instead of a native log',
    (tester) async {
      await tester.pumpWidget(
        MaterialApp(
          home: ReadPage(
            collapseModelWhenReady: false,
            loadSettings: () async => {},
            prepare: (_) async => throw GgttsException(
              -1,
              'private path and native command',
              key: 'load.voice',
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(
        find.text(
          'The prepared voice could not be used. Choose another voice in model settings.',
        ),
        findsOneWidget,
      );
      expect(find.textContaining('private path'), findsNothing);
    },
  );
  testWidgets(
    'published model exposes emotion presets with a manual override',
    (tester) async {
      await tester.pumpWidget(
        MaterialApp(
          home: ReadPage(
            collapseModelWhenReady: false,
            loadSettings: () async => {},
            prepare: (_) async => {
              'schema': {
                'properties': {
                  'render': {
                    'properties': {
                      'steer': {},
                      'steer_scale': {},
                      'steer_layers': {},
                    },
                  },
                },
              },
              'capabilities': {'steering': true},
            },
          ),
        ),
      );
      await tester.pumpAndSettle();
      await tester.ensureVisible(find.byKey(const Key('advanced_controls')));
      await tester.tap(find.byKey(const Key('advanced_controls')));
      await tester.pumpAndSettle();
      await tester.ensureVisible(find.byKey(const Key('steering_preset')));
      await tester.tap(find.byKey(const Key('steering_preset')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Sad').last);
      await tester.pumpAndSettle();
      expect(
        tester.widget<TextField>(find.byKey(const Key('steering'))).enabled,
        isFalse,
      );
      await tester.tap(find.byKey(const Key('steering_preset')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Use saved or manual steering').last);
      await tester.pumpAndSettle();
      expect(
        tester.widget<TextField>(find.byKey(const Key('steering'))).enabled,
        isTrue,
      );
    },
  );
  testWidgets('offline preparation uses selected paths and can read', (
    tester,
  ) async {
    Map<String, Object?>? observed;
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          collapseModelWhenReady: false,
          loadSettings: () async => {
            'load': {
              'model': '/chosen/model.gguf',
              'codec': '/chosen/codec.gguf',
              'offline': false,
            },
          },
          prepare: (doc) async {
            observed = doc;
            return {
              'schema': <String, Object?>{},
              'capabilities': <String, Object?>{},
            };
          },
        ),
      ),
    );
    await tester.pumpAndSettle();
    final load = observed!['load'] as Map;
    expect(load['offline'], true);
    expect(load['model'], '/chosen/model.gguf');
    expect(load['codec'], '/chosen/codec.gguf');
    expect(find.text('Model ready.'), findsOneWidget);
    expect(
      tester
          .widget<FilledButton>(find.widgetWithText(FilledButton, 'Speak'))
          .onPressed,
      isNotNull,
    );
  });

  testWidgets(
    'offline missing files report failure and explicit download retries',
    (tester) async {
      final seen = <bool>[];
      await tester.pumpWidget(
        MaterialApp(
          home: ReadPage(
            collapseModelWhenReady: false,
            loadSettings: () async => {},
            prepare: (doc) async {
              final offline = (doc['load'] as Map)['offline'] as bool;
              seen.add(offline);
              if (offline) {
                throw StateError(
                  'talker test.gguf is not in the cache (/cache/test.gguf) and offline mode does not download it from https://example.test/test.gguf',
                );
              }
              return {
                'schema': <String, Object?>{},
                'capabilities': <String, Object?>{},
              };
            },
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text('Model not downloaded yet.'), findsOneWidget);
      expect(find.textContaining('is not in the cache'), findsNothing);
      expect(find.text('Choose model or files'), findsOneWidget);
      expect(
        tester
            .widget<FilledButton>(find.widgetWithText(FilledButton, 'Speak'))
            .onPressed,
        isNull,
      );
      final download = find.text('Download missing model files');
      await tester.ensureVisible(download);
      await tester.tap(download);
      await tester.pumpAndSettle();
      expect(seen, [true, false]);
      expect(find.text('Model ready.'), findsOneWidget);
    },
  );

  testWidgets('missing selected release shows its name and maximum size', (
    tester,
  ) async {
    const model = PublishedModel(
      id: 'small-release',
      title: 'Small Cantonese model',
      description: '',
      engine: 'qwen3-tts',
      sizeBytes: 1250000000,
      voices: 1,
      isDefault: false,
    );
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          collapseModelWhenReady: false,
          loadSettings: () async => {
            'load': {'model': model.id},
          },
          loadCatalogOverride: () async => [...legacyModels, model],
          prepare: (_) async => throw StateError(
            'talker model.gguf is not in the cache (/cache/model.gguf) and offline mode does not download it from https://example.test/model.gguf',
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text(model.title), findsOneWidget);
    expect(find.text('Up to 1.25 GB'), findsOneWidget);
    expect(find.text('Download missing model files'), findsOneWidget);
    expect(find.text('Choose model or files'), findsOneWidget);
  });

  testWidgets(
    'stop preparation waits for worker and rejects late success; retry works',
    (tester) async {
      final first = Completer<Map<String, Object?>>();
      final controls = <FakePrepareCancellation>[];
      var attempts = 0;
      Future<Map<String, Object?>> prepare(
        Map<String, Object?> _,
        void Function(String) notice,
      ) {
        attempts++;
        return attempts == 1
            ? first.future
            : Future.value({
                'schema': <String, Object?>{},
                'capabilities': <String, Object?>{},
              });
      }

      await tester.pumpWidget(
        MaterialApp(
          home: ReadPage(
            collapseModelWhenReady: false,
            loadSettings: () async => {},
            prepareWithProgress: prepare,
            createPrepareCancellation: () {
              final control = FakePrepareCancellation();
              controls.add(control);
              return control;
            },
          ),
        ),
      );
      await tester.pump();
      await tester.tap(find.byKey(const Key('stop_preparation')));
      await tester.pump();
      expect(controls.single.signals, 1);
      expect(controls.single.closes, 0);
      expect(find.text('Stopping model preparation...'), findsOneWidget);
      first.complete({
        'schema': <String, Object?>{},
        'capabilities': <String, Object?>{},
      });
      await tester.pumpAndSettle();
      expect(find.text('Model preparation stopped.'), findsOneWidget);
      expect(find.text('Model ready.'), findsNothing);
      expect(controls.single.closes, 1);
      await tester.tap(find.text('Retry preparation'));
      await tester.pumpAndSettle();
      expect(find.text('Model ready.'), findsOneWidget);
      expect(controls.length, 2);
      expect(controls.last.closes, 1);
    },
  );

  testWidgets('shows numeric download progress without private notices', (
    tester,
  ) async {
    final done = Completer<Map<String, Object?>>();
    late void Function(String) notice;
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          collapseModelWhenReady: false,
          loadSettings: () async => {},
          prepareWithProgress: (_, onProgress) {
            notice = onProgress;
            return done.future;
          },
        ),
      ),
    );
    await tester.pump();
    notice('downloading https://secret.invalid into /private/path');
    await tester.pump();
    expect(find.textContaining('secret.invalid'), findsNothing);
    expect(find.textContaining('/private/path'), findsNothing);
    notice('model.gguf: 50 of 100 MB (50%), 1.0 MB/s');
    await tester.pump();
    expect(find.text('Downloading model…'), findsOneWidget);
    expect(find.text('50%'), findsOneWidget);
    expect(find.text('Current file · 50 / 100 MB'), findsOneWidget);
    expect(find.text('1.0 MB/s'), findsOneWidget);
    expect(find.widgetWithText(FilledButton, 'Speak'), findsNothing);
    expect(
      find.descendant(
        of: find.byKey(const Key('activity_controls')),
        matching: find.byKey(const Key('download_percent')),
      ),
      findsOneWidget,
    );
    expect(
      tester
          .widget<LinearProgressIndicator>(
            find.byKey(const Key('activity_progress')),
          )
          .value,
      .5,
    );
    done.complete({
      'schema': <String, Object?>{},
      'capabilities': <String, Object?>{},
    });
    await tester.pumpAndSettle();
    expect(find.text('Model ready.'), findsOneWidget);
  });

  testWidgets(
    'model capabilities populate voices and disable unavailable steering',
    (tester) async {
      Future<Map<String, Object?>> prepare(Map<String, Object?> _) async => {
        'schema': {
          'properties': {
            'load': {
              'properties': {'speaker': {}},
            },
            'render': {
              'properties': {'steer': {}},
            },
          },
        },
        'capabilities': {
          'speaker_names': ['voice-a', 'voice-b'],
          'steering': false,
        },
      };
      await tester.pumpWidget(
        MaterialApp(
          home: ReadPage(
            collapseModelWhenReady: false,
            prepare: prepare,
            loadSettings: () async => {},
          ),
        ),
      );
      await tester.ensureVisible(find.byKey(const Key('advanced_controls')));
      await tester.tap(find.byKey(const Key('advanced_controls')));
      await tester.pumpAndSettle();
      expect(
        tester.widget<TextField>(find.byKey(const Key('steering'))).enabled,
        false,
      );
      await tester.pumpAndSettle();
      expect(find.text('Model ready.'), findsOneWidget);
      expect(find.text('Model default'), findsOneWidget);
      await tester.ensureVisible(find.byKey(const Key('voice')));
      await tester.tap(find.byKey(const Key('voice')));
      await tester.pumpAndSettle();
      expect(find.text('voice-a'), findsOneWidget);
      await tester.tap(find.text('voice-a').last);
      await tester.pumpAndSettle();
      expect(find.text('voice-a'), findsOneWidget);
      expect(
        tester.widget<TextField>(find.byKey(const Key('steering'))).enabled,
        false,
      );
      expect(
        tester
            .widget<DropdownButtonFormField<String>>(
              find.byKey(const Key('voice')),
            )
            .onChanged,
        isNotNull,
      );
    },
  );

  testWidgets('preparation error is shown and can be retried', (tester) async {
    var attempts = 0;
    Future<Map<String, Object?>> prepare(Map<String, Object?> _) async {
      attempts++;
      if (attempts == 1) throw StateError('offline');
      return {
        'schema': <String, Object?>{},
        'capabilities': <String, Object?>{},
      };
    }

    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          collapseModelWhenReady: false,
          prepare: prepare,
          loadSettings: () async => {},
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(
      tester.widget<Text>(find.byKey(const Key('error'))).data,
      'The model could not be prepared. Check your settings and try again.',
    );
    expect(find.textContaining('Bad state: offline'), findsNothing);
    await tester.tap(find.text('Technical details'));
    await tester.pump();
    expect(find.textContaining('Bad state: offline'), findsOneWidget);
    await tester.tap(find.text('Retry preparation'));
    await tester.pumpAndSettle();
    expect(find.text('Model ready.'), findsOneWidget);
    expect(attempts, 2);
  });
  for (final (locale, message, status, resume, details) in [
    (
      const Locale('en'),
      'Download interrupted at 859 / 1518 MB. Resume to continue from there.',
      'Model download interrupted.',
      'Resume download',
      'Technical details',
    ),
    (
      const Locale.fromSubtags(
        languageCode: 'zh',
        scriptCode: 'Hant',
        countryCode: 'HK',
      ),
      '下載於 859 / 1518 MB 時中斷。按「繼續下載」會由中斷處繼續。',
      '模型下載中斷。',
      '繼續下載',
      '技術詳細資料',
    ),
  ]) {
    testWidgets('a dropped download reads as interrupted at the bytes it '
        'reached and resumes online ($locale)', (tester) async {
      final offline = <Object?>[];
      Future<Map<String, Object?>> prepare(Map<String, Object?> doc) async {
        offline.add((doc['load'] as Map?)?['offline']);
        if (offline.length == 1) {
          throw const ModelDownloadInterrupted(
            859400000,
            1517531200,
            HttpException('Connection closed while receiving data'),
          );
        }
        return {
          'schema': <String, Object?>{},
          'capabilities': <String, Object?>{},
        };
      }

      await tester.pumpWidget(
        MaterialApp(
          locale: locale,
          localizationsDelegates: [
            AppLocalizations.delegate,
            ...GlobalMaterialLocalizations.delegates,
          ],
          supportedLocales: AppLocalizations.supportedLocales,
          home: ReadPage(
            collapseModelWhenReady: false,
            prepare: prepare,
            loadSettings: () async => {},
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text(message), findsWidgets);
      expect(find.text(status), findsWidgets);
      // Not the generic failure, and the cause is one tap away.
      expect(find.textContaining('Connection closed'), findsNothing);
      await tester.tap(find.text(details));
      await tester.pump();
      expect(find.textContaining('Connection closed'), findsOneWidget);
      await tester.tap(find.text(resume));
      await tester.pumpAndSettle();
      expect(offline, hasLength(2));
      expect(offline.last, isNot(true), reason: 'Resume downloads again');
      expect(find.byKey(const Key('resume_download')), findsNothing);
    });
  }
  testWidgets('saved settings are sent in the load options document', (
    tester,
  ) async {
    Map<String, Object?>? observed;
    Future<Map<String, Object?>> prepare(Map<String, Object?> doc) async {
      observed = doc;
      return {
        'schema': <String, Object?>{},
        'capabilities': <String, Object?>{},
      };
    }

    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          collapseModelWhenReady: false,
          prepare: prepare,
          loadSettings: () async => {
            'load': {'device': 'cpu', 'threads': 3, 'cache_dir': '/chosen'},
          },
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(observed!['load'], {
      'device': 'cpu',
      'threads': 3,
      'cache_dir': '/chosen',
      'offline': true,
    });
  });
  testWidgets('prepare uses saved model and voice paths', (tester) async {
    Map<String, Object?>? observed;
    final settings = <String, Object?>{
      'load': {
        'engine': 'kitten-tts-2',
        'model': '/models/lm.gguf',
        'codec': '/models/codec.gguf',
        'voice': '/models/voice.json',
      },
    };
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          collapseModelWhenReady: false,
          prepare: (doc) async {
            observed = doc;
            return {
              'schema': <String, Object?>{},
              'capabilities': <String, Object?>{},
            };
          },
          loadSettings: () async => settings,
        ),
      ),
    );
    await tester.pumpAndSettle();
    final load = observed!['load'] as Map;
    expect(load['engine'], 'kitten-tts-2');
    expect(load['model'], '/models/lm.gguf');
    expect(load['codec'], '/models/codec.gguf');
    expect(load['voice'], '/models/voice.json');
    expect(load['offline'], true);
  });
}
