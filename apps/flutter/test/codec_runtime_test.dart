import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/settings_page.dart';
import 'package:ggtts_app/settings_store.dart';

import 'support/reader_menu.dart';

class FakeStore extends SettingsStore {
  FakeStore([Map<String, Object?>? document])
    : document = document ?? {},
      super(File('/unused'));
  Map<String, Object?> document;
  @override
  Future<Map<String, Object?>> load() async => document;
  @override
  Future<void> save(Map<String, Object?> value) async {
    validateSettings(value);
    document = value;
  }
}

Future<List<PublishedModel>> noModels() async => const [];

Finder get runtimeField => find.byKey(const Key('codec_runtime'));

/// The labels of the decoder-runtime menu, opened: the items the open menu
/// adds to those the closed dropdowns on the page already show.
Future<List<String>> runtimeLabels(WidgetTester tester) async {
  List<String> shown() => tester
      .widgetList<DropdownMenuItem<String>>(
        find.byType(DropdownMenuItem<String>),
      )
      .map((item) => (item.child as Text).data!)
      .toList();
  await openAdvancedSettings(tester);
  await tester.ensureVisible(runtimeField);
  final field = tester.widget<DropdownButtonFormField<String>>(runtimeField);
  expect(field.decoration.labelText, 'Decoder runtime');
  final closed = shown();
  await tester.tap(runtimeField);
  await tester.pumpAndSettle();
  final menu = shown();
  for (final label in closed) {
    menu.remove(label);
  }
  return menu;
}

Future<void> pumpSettings(
  WidgetTester tester,
  FakeStore store,
  List<String> runtimes,
) async {
  await tester.pumpWidget(
    MaterialApp(
      home: SettingsPage(
        loadModels: noModels,
        store: store,
        codecRuntimes: runtimes,
      ),
    ),
  );
  await tester.pumpAndSettle();
  await openAdvancedSettings(tester);
}

void main() {
  test('the choices follow capabilities.codec_runtimes, the fastest first', () {
    expect(codecRuntimeChoices(const ['ggml'], null), ['fastest', 'ggml']);
    expect(codecRuntimeChoices(const ['ggml', 'litert-cpu'], null), [
      'fastest',
      'ggml',
      'litert-cpu',
    ]);
    // A runtime the engine adds later appears with no app change.
    expect(
      codecRuntimeChoices(const ['ggml', 'litert-cpu', 'litert-gpu'], null),
      ['fastest', 'ggml', 'litert-cpu', 'litert-gpu'],
    );
    expect(
      codecRuntimeChoices(const [
        'ggml',
        'litert-cpu',
        'litert-gpu',
        'litert-gpu-fp16',
      ], null),
      ['fastest', 'ggml', 'litert-cpu', 'litert-gpu', 'litert-gpu-fp16'],
    );
    // Before a model is prepared, only the default, ggml and the saved choice.
    expect(codecRuntimeChoices(const [], 'litert-cpu'), [
      'fastest',
      'ggml',
      'litert-cpu',
    ]);
    // The runtime in use is the engine's word for it (#800): the backend's
    // part after '+', ggml without one, the request when no backend is stated.
    expect(
      activeCodecRuntimeOf({'backend': 'ggml-cpu+litert-gpu-fp16'}, null),
      'litert-gpu-fp16',
    );
    expect(activeCodecRuntimeOf({'backend': 'ggml-cpu'}, null), 'ggml');
    expect(activeCodecRuntimeOf({}, 'litert-cpu'), 'litert-cpu');
    expect(activeCodecRuntimeOf({}, null), 'ggml');
    expect(
      codecRuntimesOf({
        'codec_runtimes': ['ggml', 'litert-cpu'],
      }),
      ['ggml', 'litert-cpu'],
    );
    expect(codecRuntimesOf({}), ['ggml']);
  });

  test('the default fallback drops the runtime and the LiteRT file only', () {
    expect(
      withDefaultDecoder({
        'load': {
          'model': '/m.gguf',
          'codec_runtime': 'litert-cpu',
          'codec_litert': '/d.tflite',
        },
        'render': {'seed': 1},
      }),
      {
        'load': {'model': '/m.gguf'},
        'render': {'seed': 1},
      },
    );
  });

  testWidgets('the menu lists exactly the engine runtimes', (tester) async {
    await pumpSettings(tester, FakeStore(), const ['ggml', 'litert-cpu']);
    expect(await runtimeLabels(tester), [
      'Fastest available (default)',
      'ggml',
      'litert-cpu',
    ]);
    await tester.pumpWidget(const SizedBox());
    await pumpSettings(tester, FakeStore(), const [
      'ggml',
      'litert-cpu',
      'litert-gpu',
      'litert-gpu-fp16',
    ]);
    // The fp16 GPU decode is its own entry beside litert-gpu; the default is
    // the fastest that loads, which tries it first (#800).
    expect(await runtimeLabels(tester), [
      'Fastest available (default)',
      'ggml',
      'litert-cpu',
      'litert-gpu',
      'litert-gpu-fp16',
    ]);
  });

  testWidgets('the default keeps a LiteRT file and names no runtime', (
    tester,
  ) async {
    final store = FakeStore();
    await pumpSettings(tester, store, const ['ggml', 'litert-gpu-fp16']);
    // The default takes an optional file: with one, the engine decodes on
    // the fastest LiteRT runtime that loads (#800).
    await tester.enterText(
      find.byKey(const Key('codec_litert_path')),
      '/decoder.tflite',
    );
    await tester.ensureVisible(find.text('Save settings'));
    await tester.tap(find.text('Save settings'));
    await tester.pumpAndSettle();
    expect(store.document['load'], {'codec_litert': '/decoder.tflite'});
  });

  testWidgets('a chosen runtime and its file persist; ggml clears the file', (
    tester,
  ) async {
    final store = FakeStore();
    await pumpSettings(tester, store, const ['ggml', 'litert-cpu']);
    expect(find.byKey(const Key('codec_litert_path')), findsOneWidget);
    await runtimeLabels(tester);
    await tester.tap(find.text('litert-cpu').last);
    await tester.pumpAndSettle();
    await tester.enterText(
      find.byKey(const Key('codec_litert_path')),
      '/decoder.tflite',
    );
    await tester.ensureVisible(find.text('Save settings'));
    await tester.tap(find.text('Save settings'));
    await tester.pumpAndSettle();
    expect(store.document['load'], {
      'codec_runtime': 'litert-cpu',
      'codec_litert': '/decoder.tflite',
    });

    // Reopened, the saved choice is shown; choosing ggml names it and drops
    // the file, which ggml refuses.
    await tester.pumpWidget(const SizedBox());
    await pumpSettings(tester, store, const ['ggml', 'litert-cpu']);
    expect(
      tester.widget<DropdownButtonFormField<String>>(runtimeField).initialValue,
      'litert-cpu',
    );
    await runtimeLabels(tester);
    await tester.tap(find.text('ggml').last);
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('codec_litert_path')), findsNothing);
    await tester.ensureVisible(find.text('Save settings'));
    await tester.tap(find.text('Save settings'));
    await tester.pumpAndSettle();
    expect(store.document['load'], {'codec_runtime': 'ggml'});
  });

  test('a document link is refused for the LiteRT file', () {
    expect(
      () => validateSettings({
        'load': {
          'codec_runtime': 'litert-cpu',
          'codec_litert': 'content://x/y',
        },
      }, allowDocumentUris: true),
      throwsFormatException,
    );
    expect(
      () => validateSettings({
        'load': {'codec_runtime': ''},
      }),
      throwsFormatException,
    );
  });

  testWidgets('the runtime is passed on load and shown in use', (tester) async {
    final store = FakeStore({
      'load': {
        'codec_runtime': 'litert-cpu',
        'codec_litert': '/decoder.tflite',
      },
    });
    final loads = <Map<String, Object?>>[];
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          collapseModelWhenReady: false,
          loadSettings: store.load,
          openSettingsStore: () async => store,
          prepare: (document) async {
            loads.add(document);
            return {
              'schema': <String, Object?>{},
              'capabilities': {
                'codec_runtimes': ['ggml', 'litert-cpu'],
              },
            };
          },
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(loads, hasLength(1));
    final load = loads.single['load'] as Map;
    expect(load['codec_runtime'], 'litert-cpu');
    expect(load['codec_litert'], '/decoder.tflite');
    await showModelDetails(tester);
    expect(find.text('Decoder: litert-cpu'), findsOneWidget);
  });

  testWidgets('a refused runtime shows the engine error and offers ggml', (
    tester,
  ) async {
    final store = FakeStore({
      'load': {'model': '/m.gguf', 'codec_runtime': 'litert-cpu'},
    });
    final loads = <Map<String, Object?>>[];
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          collapseModelWhenReady: false,
          loadSettings: store.load,
          openSettingsStore: () async => store,
          prepare: (document) async {
            loads.add(document);
            if ((document['load'] as Map)['codec_runtime'] != null) {
              throw GgttsException(
                -2,
                'load.codec_runtime: litert-cpu needs load.codec_litert, '
                'the codec decoder exported to LiteRT',
                key: 'load.codec_runtime',
              );
            }
            return {
              'schema': <String, Object?>{},
              'capabilities': {
                'codec_runtimes': ['ggml', 'litert-cpu'],
              },
            };
          },
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(
      find.textContaining('litert-cpu needs load.codec_litert'),
      findsWidgets,
    );
    expect(find.textContaining('load.codec_runtime'), findsWidgets);
    final fallback = find.byKey(const Key('use_default_decoder'));
    expect(
      find.descendant(
        of: fallback,
        matching: find.text('Use the default decoder'),
      ),
      findsOneWidget,
    );
    expect(fallback, findsOneWidget);
    await tester.ensureVisible(fallback);
    await tester.tap(fallback);
    await tester.pumpAndSettle();
    expect(store.document['load'], {'model': '/m.gguf'});
    expect(loads, hasLength(2));
    expect((loads.last['load'] as Map).containsKey('codec_runtime'), isFalse);
    await showModelDetails(tester);
    expect(find.text('Decoder: ggml'), findsOneWidget);
    expect(find.byKey(const Key('use_default_decoder')), findsNothing);
  });

  group('litert-cpu for a catalog model', () {
    const runtimes = ['ggml', 'litert-cpu', 'litert-gpu', 'litert-gpu-fp16'];

    Future<DropdownMenuItem<String?>> cpuItem(
      WidgetTester tester,
      Map<String, Object?> load,
    ) async {
      await tester.pumpWidget(
        MaterialApp(
          home: SettingsPage(
            loadModels: () async => legacyModels,
            store: FakeStore({'load': load}),
            codecRuntimes: runtimes,
          ),
        ),
      );
      await tester.pumpAndSettle();
      final field = find.byKey(const Key('codec_runtime'));
      await openAdvancedSettings(tester);
      await tester.ensureVisible(field);
      await tester.tap(field);
      await tester.pumpAndSettle();
      final item = tester
          .widgetList<DropdownMenuItem<String?>>(
            find.byWidgetPredicate(
              (w) => w is DropdownMenuItem<String?> && w.value == 'litert-cpu',
            ),
          )
          .last;
      await tester.tapAt(Offset.zero);
      await tester.pumpAndSettle();
      return item;
    }

    testWidgets('is marked unavailable for every catalog release', (
      tester,
    ) async {
      expect(legacyModels, isNotEmpty);
      for (final model in legacyModels) {
        final item = await cpuItem(tester, {
          'model': model.id,
          'engine': model.engine,
        });
        expect(item.enabled, isFalse, reason: model.id);
        expect(
          (item.child as Text).data,
          contains('unavailable'),
          reason: model.id,
        );
      }
    });

    testWidgets('is offered once the reader names a LiteRT file', (
      tester,
    ) async {
      final model = legacyModels.first;
      final item = await cpuItem(tester, {
        'model': model.id,
        'engine': model.engine,
        'codec_runtime': 'litert-gpu',
        'codec_litert': '/data/cpu.tflite',
      });
      expect(item.enabled, isTrue);
      expect((item.child as Text).data, 'litert-cpu');
    });

    testWidgets('is offered for a model from files', (tester) async {
      final item = await cpuItem(tester, {'model': '/m.gguf'});
      expect(item.enabled, isTrue);
    });

    test('the rule', () {
      expect(litertCpuUnavailable(catalogModel: true, codecLitert: ''), isTrue);
      expect(
        litertCpuUnavailable(catalogModel: true, codecLitert: ' '),
        isTrue,
      );
      expect(
        litertCpuUnavailable(catalogModel: true, codecLitert: '/c.tflite'),
        isFalse,
      );
      expect(
        litertCpuUnavailable(catalogModel: false, codecLitert: ''),
        isFalse,
      );
    });
  });
}
