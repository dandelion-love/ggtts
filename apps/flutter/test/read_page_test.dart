import 'dart:async';

import 'dart:io';

import 'package:ggtts_app/settings_store.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/main.dart';

class MemoryAdaptiveSettings extends SettingsStore {
  MemoryAdaptiveSettings() : super(File('unused'));
  Map<String, Object?> value = {};
  bool failSave = false;
  Completer<void>? saveGate;
  final saveStarted = Completer<void>();
  @override
  Future<Map<String, Object?>> load() async => Map.of(value);
  @override
  Future<void> save(Map<String, Object?> document) async {
    if (!saveStarted.isCompleted) saveStarted.complete();
    if (saveGate != null) await saveGate!.future;
    if (failSave) throw StateError('planted save failure');
    value = Map.of(document);
  }
}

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
  testWidgets(
    'adaptive-only settings preserve prepared model and frame selection',
    (tester) async {
      final store = MemoryAdaptiveSettings();
      var prepares = 0;
      try {
        await tester.pumpWidget(
          MaterialApp(
            home: ReadPage(
              loadSettings: store.load,
              openSettingsStore: () async => store,
              prepare: (_) async {
                prepares++;
                return {
                  'schema': {
                    'properties': {
                      'render': {
                        'properties': {'stream_unit': {}},
                      },
                    },
                  },
                  'capabilities': {
                    'stream_units': ['chunk', 'frame'],
                  },
                };
              },
            ),
          ),
        );
        await tester.pumpAndSettle();
        final frame = find.byKey(const Key('stream_unit'));
        await tester.ensureVisible(frame);
        await tester.tap(frame);
        await tester.pumpAndSettle();
        await tester.tap(find.text('First chunk by frame').last);
        await tester.pumpAndSettle();
        expect(tester.widget<DropdownButton<String>>(frame).value, 'frame');
        await tester.tap(find.byIcon(Icons.settings));
        await tester.pumpAndSettle();
        final wait = find.byKey(const Key('adaptive_buffer_ms'));
        await tester.ensureVisible(wait);
        await tester.enterText(wait, '5000');
        await tester.ensureVisible(find.text('Save settings'));
        await tester.tap(find.text('Save settings'));
        await tester.pumpAndSettle();
        expect(prepares, 1);
        expect(tester.widget<DropdownButton<String>>(frame).value, 'frame');
        final saved = await tester.runAsync(store.load);
        expect((saved!['output'] as Map)['adaptive_buffer_ms'], 5000);
        await tester.tap(find.byIcon(Icons.settings));
        await tester.pumpAndSettle();
        final threads = find.byWidgetPredicate(
          (w) =>
              w is TextField &&
              w.decoration?.labelText == 'Threads (blank for default)',
        );
        await tester.ensureVisible(threads);
        await tester.enterText(threads, '4');
        await tester.ensureVisible(find.text('Save settings'));
        await tester.tap(find.text('Save settings'));
        await tester.pumpAndSettle();
        expect(prepares, 2);
      } finally {}
    },
  );
  testWidgets('pending stream choice save fences reading until commit', (
    tester,
  ) async {
    final store = MemoryAdaptiveSettings()..saveGate = Completer<void>();
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          loadSettings: store.load,
          openSettingsStore: () async => store,
          prepare: (_) async => {
            'schema': {
              'properties': {
                'render': {
                  'properties': {'stream_unit': {}},
                },
              },
            },
            'capabilities': {
              'stream_units': ['chunk', 'frame'],
            },
          },
        ),
      ),
    );
    await tester.pumpAndSettle();
    final choice = find.byKey(const Key('stream_unit'));
    await tester.ensureVisible(choice);
    await tester.tap(choice);
    await tester.pumpAndSettle();
    await tester.tap(find.text('First chunk by frame').last);
    await tester.pump();
    await store.saveStarted.future;
    await tester.pump();
    expect(tester.widget<DropdownButton<String>>(choice).value, 'chunk');
    expect(tester.widget<DropdownButton<String>>(choice).onChanged, isNull);
    expect(
      tester
          .widget<FilledButton>(find.widgetWithText(FilledButton, 'Speak'))
          .onPressed,
      isNull,
    );
    store.saveGate!.complete();
    await tester.pumpAndSettle();
    expect(tester.widget<DropdownButton<String>>(choice).value, 'frame');
    expect((store.value['render'] as Map)['stream_unit'], 'frame');
  });
  testWidgets('failed stream choice save keeps displayed and stored mode', (
    tester,
  ) async {
    final store = MemoryAdaptiveSettings()..failSave = true;
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          loadSettings: store.load,
          openSettingsStore: () async => store,
          prepare: (_) async => {
            'schema': {
              'properties': {
                'render': {
                  'properties': {'stream_unit': {}},
                },
              },
            },
            'capabilities': {
              'stream_units': ['chunk', 'frame'],
            },
          },
        ),
      ),
    );
    await tester.pumpAndSettle();
    final choice = find.byKey(const Key('stream_unit'));
    await tester.ensureVisible(choice);
    await tester.tap(choice);
    await tester.pumpAndSettle();
    await tester.tap(find.text('First chunk by frame').last);
    await tester.pumpAndSettle();
    expect(tester.widget<DropdownButton<String>>(choice).value, 'chunk');
    expect(
      find.textContaining('Could not save streaming choice'),
      findsOneWidget,
    );
    expect(store.value, isEmpty);
  });
  testWidgets('offline preparation uses selected paths and can read', (
    tester,
  ) async {
    Map<String, Object?>? observed;
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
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
      expect(
        find.textContaining('Model files are missing from the cache.'),
        findsOneWidget,
      );
      expect(find.textContaining('is not in the cache'), findsNothing);
      expect(find.text('Use existing model files'), findsOneWidget);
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
      await tester.tap(find.text('Stop preparation'));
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
    expect(
      find.text('Downloading: 50 of 100 MB (50%), 1.0 MB/s'),
      findsOneWidget,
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
          home: ReadPage(prepare: prepare, loadSettings: () async => {}),
        ),
      );
      expect(
        tester.widget<TextField>(find.byKey(const Key('steering'))).enabled,
        false,
      );
      await tester.pumpAndSettle();
      expect(find.text('Model ready.'), findsOneWidget);
      expect(find.text('Model default'), findsOneWidget);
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
        home: ReadPage(prepare: prepare, loadSettings: () async => {}),
      ),
    );
    await tester.pumpAndSettle();
    expect(
      tester.widget<Text>(find.byKey(const Key('error'))).data,
      contains('offline'),
    );
    await tester.tap(find.text('Retry preparation'));
    await tester.pumpAndSettle();
    expect(find.text('Model ready.'), findsOneWidget);
    expect(attempts, 2);
  });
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
