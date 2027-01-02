import 'dart:io';
import 'dart:async';
import 'dart:convert';
import 'dart:ui' show SemanticsFlag;

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/display_language.dart';
import 'package:ggtts_app/main.dart' show ReadApp;
import 'package:ggtts_app/settings_page.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/model_picker.dart';
import 'package:ggtts_app/settings_store.dart';
import 'package:ggtts_app/read_options.dart';

import 'support/model_update.dart'
    show earlierCatalog, older, plain, updatedCatalog;
import 'support/reader_menu.dart';

class FakeStore extends SettingsStore {
  FakeStore() : super(File('/unused'));
  Map<String, Object?> document = {};
  @override
  Future<Map<String, Object?>> load() async => document;
  @override
  Future<void> save(Map<String, Object?> value) async {
    validateSettings(value);
    document = value;
  }
}

class DelayedStore extends FakeStore {
  final gate = Completer<void>();
  @override
  Future<void> save(Map<String, Object?> value) async {
    await gate.future;
    await super.save(value);
  }
}

class FailedSaveStore extends FakeStore {
  @override
  Future<void> save(Map<String, Object?> value) async {
    throw const FileSystemException('private path', '/private/settings.json');
  }
}

class FailedLoadStore extends FakeStore {
  @override
  Future<Map<String, Object?>> load() async {
    throw const FormatException('private options contents');
  }
}

class AndroidDocumentStore extends FakeStore {
  @override
  Future<void> save(Map<String, Object?> value) async {
    validateSettings(value, allowDocumentUris: true);
    document = value;
  }
}

class ObservedStore extends FakeStore {
  Map<String, Object?>? submitted;
  final checkedPaths = <String>[];
  @override
  Future<void> save(Map<String, Object?> value) async {
    submitted = value;
    validateSettings(value);
    await validateReadableFiles(
      value,
      checkFile: (path) async {
        checkedPaths.add(path);
        if (path == '/missing.gguf') {
          throw const FileSystemException('missing');
        }
      },
    );
    document = value;
  }
}

Future<void> chooseManual(WidgetTester tester) async {
  await tester.ensureVisible(find.byKey(const Key('model_source_manual')));
  await tester.tap(find.byKey(const Key('model_source_manual')));
  await tester.pumpAndSettle();
}

Future<List<PublishedModel>> testModels() async => [
  ...legacyModels,
  const PublishedModel(
    id: 'hk-cantonese-0.6b',
    title: 'Hong Kong Cantonese · Qwen3-TTS 0.6B',
    description: 'Smaller pre-release · more reading errors',
    engine: 'qwen3-tts',
    sizeBytes: 1259738976,
    voices: 1,
    isDefault: false,
  ),
];

/// Settings on a disk that is full.
class FullStore extends FakeStore {
  @override
  Future<void> save(Map<String, Object?> value) async =>
      throw const FileSystemException('full');
}

void main() {
  group(
    'compare model versions and languages before downloading',
    _modelEditions,
  );
  testWidgets('unchanged reselected owned model is not deleted', (
    tester,
  ) async {
    final root = Directory.systemTemp.createTempSync('ggtts-same-model-');
    addTearDown(() => root.delete(recursive: true));
    final model = File('${root.path}/model.gguf');
    model.writeAsStringSync('model');
    final store = FakeStore()
      ..document = {
        'load': {'model': model.path},
      };
    await tester.pumpWidget(
      MaterialApp(
        home: SettingsPage(
          store: store,
          loadModels: testModels,
          pickedFilesAreOwned: true,
          pickFile: (_) async => model.path,
        ),
      ),
    );
    await tester.pumpAndSettle();
    await tester.ensureVisible(find.byTooltip('Choose model file'));
    await tester.pumpAndSettle();
    await tester.tap(find.byTooltip('Choose model file'));
    await tester.pumpAndSettle();
    await applySettings(tester);
    await tester.pumpAndSettle();
    await tester.pumpWidget(const SizedBox());
    await tester.pumpAndSettle();
    expect(model.existsSync(), isTrue);
  });
  group('leaving with choices that are not saved', () {
    Future<FakeStore> open(WidgetTester tester) async {
      final store = FakeStore();
      await tester.pumpWidget(
        MaterialApp(
          home: Builder(
            builder: (context) => TextButton(
              onPressed: () => Navigator.of(context).push(
                MaterialPageRoute<void>(
                  builder: (_) =>
                      SettingsPage(store: store, loadModels: testModels),
                ),
              ),
              child: const Text('Open'),
            ),
          ),
        ),
      );
      await tester.tap(find.text('Open'));
      await tester.pumpAndSettle();
      return store;
    }

    Future<void> change(WidgetTester tester) async {
      await tester.tap(find.byKey(const Key('model_source_compact')));
      await tester.pumpAndSettle();
    }

    final asked = find.byKey(const Key('unsaved_settings'));

    testWidgets('nothing changed: it closes without asking', (tester) async {
      await open(tester);
      await tester.pageBack();
      await tester.pumpAndSettle();
      expect(asked, findsNothing);
      expect(find.byType(SettingsPage), findsNothing);
    });

    testWidgets('discard leaves the stored settings alone', (tester) async {
      final store = await open(tester);
      await change(tester);
      await tester.pageBack();
      await tester.pumpAndSettle();
      expect(asked, findsOneWidget);
      await tester.tap(find.text('Keep the current model'));
      await tester.pumpAndSettle();
      expect(find.byType(SettingsPage), findsNothing);
      expect(store.document, isEmpty);
    });

    testWidgets('save stores the choice and closes', (tester) async {
      final store = await open(tester);
      await change(tester);
      await tester.pageBack();
      await tester.pumpAndSettle();
      await tester.tap(
        find.descendant(of: asked, matching: find.text('Apply and reload')),
      );
      await tester.pumpAndSettle();
      expect(find.byType(SettingsPage), findsNothing);
      expect(store.document, isNotEmpty);
    });

    testWidgets('a tap outside the question stays on the page', (tester) async {
      await open(tester);
      await change(tester);
      await tester.pageBack();
      await tester.pumpAndSettle();
      await tester.tapAt(const Offset(4, 4));
      await tester.pumpAndSettle();
      expect(asked, findsNothing);
      expect(find.byType(SettingsPage), findsOneWidget);
    });
  });

  group('#1563: settings are kept as they are chosen', () {
    final wait = find.byKey(const Key('adaptive_buffer_ms'));
    final apply = find.byKey(const Key('apply_settings'));
    final asked = find.byKey(const Key('unsaved_settings'));

    Future<FakeStore> open(WidgetTester tester) async {
      final store = FakeStore()
        ..document = {
          'output': {'adaptive_buffer_ms': 2000},
        };
      await tester.pumpWidget(
        MaterialApp(
          home: Builder(
            builder: (context) => TextButton(
              onPressed: () => Navigator.of(context).push(
                MaterialPageRoute<void>(
                  builder: (_) => SettingsPage(
                    store: store,
                    loadModels: testModels,
                    schedulers: const ['sequential', 'batched'],
                  ),
                ),
              ),
              child: const Text('Open'),
            ),
          ),
        ),
      );
      await tester.tap(find.text('Open'));
      await tester.pumpAndSettle();
      return store;
    }

    int stored(FakeStore store) =>
        (store.document['output'] as Map)['adaptive_buffer_ms'] as int;

    testWidgets('with no button and no question', (tester) async {
      final store = await open(tester);
      final scheduler = find.byKey(const Key('scheduler'));
      await tester.ensureVisible(scheduler);
      await tester.tap(scheduler);
      await tester.pumpAndSettle();
      await tester.tap(find.text('batched').last);
      await tester.pumpAndSettle();
      expect(store.document['render'], {'scheduler': 'batched'});
      await tester.ensureVisible(wait);
      await tester.enterText(wait, '5000');
      await tester.pump();
      expect(apply, findsNothing);
      await tester.pageBack();
      await tester.pumpAndSettle();
      expect(asked, findsNothing);
      expect(find.byType(SettingsPage), findsNothing);
      expect(stored(store), 5000);
    });

    testWidgets('and a value that is not valid leaves the last one', (
      tester,
    ) async {
      final store = await open(tester);
      await tester.ensureVisible(wait);
      await tester.enterText(wait, '20001');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pumpAndSettle();
      expect(
        find.textContaining('whole number from 0 to 20000'),
        findsOneWidget,
      );
      expect(stored(store), 2000);
      await tester.enterText(wait, '300');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pumpAndSettle();
      expect(find.textContaining('whole number from 0 to 20000'), findsNothing);
      expect(stored(store), 300);
    });
  });

  testWidgets('a choice that cannot be stored is said before the page closes', (
    tester,
  ) async {
    await tester.pumpWidget(
      MaterialApp(
        home: Builder(
          builder: (context) => TextButton(
            onPressed: () => Navigator.of(context).push(
              MaterialPageRoute<void>(
                builder: (_) =>
                    SettingsPage(store: FullStore(), loadModels: testModels),
              ),
            ),
            child: const Text('Open'),
          ),
        ),
      ),
    );
    await tester.tap(find.text('Open'));
    await tester.pumpAndSettle();
    await openAdvancedSettings(tester);
    final wait = find.byKey(const Key('adaptive_buffer_ms'));
    await tester.ensureVisible(wait);
    await tester.enterText(wait, '5000');
    await tester.pump();
    await tester.pageBack();
    await tester.pumpAndSettle();
    expect(find.byType(SettingsPage), findsOneWidget);
    expect(find.textContaining('could not be saved'), findsOneWidget);
    await tester.pageBack();
    await tester.pumpAndSettle();
    expect(find.byType(SettingsPage), findsNothing);
  });

  testWidgets('a model choice is asked about while browsing models', (tester) async {
    tester.view.physicalSize = const Size(320, 640);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    await tester.pumpWidget(
      MaterialApp(
        home: SettingsPage(store: FakeStore(), loadModels: testModels),
      ),
    );
    await tester.pumpAndSettle();
    final save = find.text('Apply and reload');
    expect(save, findsNothing);
    await tester.ensureVisible(find.byKey(const Key('model_source_compact')));
    await tester.tap(find.byKey(const Key('model_source_compact')));
    await tester.pumpAndSettle();
    expect(tester.getBottomLeft(save).dy, lessThanOrEqualTo(640));
    await tester.drag(
      find.byType(SingleChildScrollView).first,
      const Offset(0, -300),
    );
    await tester.pumpAndSettle();
    expect(tester.getBottomLeft(save).dy, lessThanOrEqualTo(640));
    expect(tester.takeException(), isNull);
  });
  testWidgets('model choices announce which release is selected', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    await tester.pumpWidget(
      MaterialApp(
        home: SettingsPage(store: FakeStore(), loadModels: testModels),
      ),
    );
    await tester.pumpAndSettle();
    final recommended = find.byKey(const Key('model_source_published'));
    final compact = find.byKey(const Key('model_source_compact'));
    expect(tester.getSemantics(recommended).label, contains('Recommended'));
    expect(
      tester.getSemantics(recommended).hasFlag(SemanticsFlag.isSelected),
      isTrue,
    );
    expect(
      tester.getSemantics(compact).hasFlag(SemanticsFlag.isSelected),
      isFalse,
    );
    await tester.tap(compact);
    await tester.pumpAndSettle();
    expect(
      tester.getSemantics(recommended).hasFlag(SemanticsFlag.isSelected),
      isFalse,
    );
    expect(
      tester.getSemantics(compact).hasFlag(SemanticsFlag.isSelected),
      isTrue,
    );
    semantics.dispose();
  });
  testWidgets('large model catalogs can be searched without losing selection', (
    tester,
  ) async {
    final store = FakeStore();
    await tester.pumpWidget(
      MaterialApp(
        home: SettingsPage(
          store: store,
          loadModels: () async => [
            ...legacyModels,
            for (var i = 0; i < 40; i++)
              PublishedModel(
                id: 'release-$i',
                title: 'Voice release $i',
                description: 'Variant $i',
                engine: 'qwen3-tts',
                sizeBytes: 1000000,
                voices: 1,
                isDefault: false,
              ),
          ],
        ),
      ),
    );
    await tester.pumpAndSettle();
    final search = find.byKey(const Key('model_search'));
    expect(find.byKey(const Key('model_source_release-20')), findsNothing);
    await tester.ensureVisible(find.byKey(const Key('more_models')));
    await tester.tap(find.byKey(const Key('more_models')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('model_source_release-20')), findsOneWidget);
    await tester.ensureVisible(search);
    await tester.enterText(search, 'VOICE RELEASE 37');
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('model_source_release-37')));
    await tester.pumpAndSettle();
    await tester.enterText(search, 'no such model');
    await tester.pumpAndSettle();
    expect(find.text('No matching published models.'), findsOneWidget);
    expect(find.text('Selected: Voice release 37'), findsOneWidget);
    expect(find.byKey(const Key('model_source_manual')), findsOneWidget);
    await tester.enterText(search, '');
    await tester.pumpAndSettle();
    await applySettings(tester);
    await tester.pumpAndSettle();
    expect((store.document['load'] as Map)['model'], 'release-37');
  });
  testWidgets('settings remain usable with enlarged text on a narrow screen', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(320, 640);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final store = FakeStore();
    await tester.pumpWidget(
      MaterialApp(
        builder: (context, child) => MediaQuery(
          data: MediaQuery.of(context)
              .copyWith(textScaler: const TextScaler.linear(2)),
          child: child!,
        ),
        home: SettingsPage(loadModels: testModels, store: store),
      ),
    );
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull, reason: 'initial settings');
    await chooseManual(tester);
    expect(tester.takeException(), isNull, reason: 'manual selection');
    final threads = find.widgetWithText(
      TextField,
      'Threads (blank for default)',
    );
    await openAdvancedSettings(tester);
    await tester.ensureVisible(threads);
    await tester.enterText(threads, 'not a number');
    await applySettings(tester);
    await tester.pumpAndSettle();
    // At the field, and beside the button that was pressed.
    expect(find.text('Threads must be a whole number.'), findsNWidgets(2));
    expect(tester.takeException(), isNull, reason: 'validation error');
    await openAdvancedSettings(tester);
    await tester.ensureVisible(threads);
    await tester.enterText(threads, '4');
    await applySettings(tester);
    await tester.pumpAndSettle();
    expect((store.document['load'] as Map)['threads'], 4);
    expect(tester.takeException(), isNull);
  });
  testWidgets('save errors are actionable without raw filesystem details', (
    tester,
  ) async {
    await tester.pumpWidget(
      MaterialApp(
        home: SettingsPage(store: FailedSaveStore(), loadModels: testModels),
      ),
    );
    await tester.pumpAndSettle();
    final threads = find.widgetWithText(
      TextField,
      'Threads (blank for default)',
    );
    await openAdvancedSettings(tester);
    await tester.ensureVisible(threads);
    await tester.enterText(threads, '4');
    await applySettings(tester);
    await tester.pumpAndSettle();
    expect(
      find.text(
        'Settings could not be saved. Check access to the settings folder and try again.',
      ),
      findsOneWidget,
    );
    expect(find.textContaining('/private/settings.json'), findsNothing);
    expect(find.textContaining('FileSystemException'), findsNothing);
  });
  testWidgets('unreadable settings do not expose raw file contents', (
    tester,
  ) async {
    await tester.pumpWidget(
      MaterialApp(
        home: SettingsPage(store: FailedLoadStore(), loadModels: testModels),
      ),
    );
    await tester.pumpAndSettle();
    expect(
      find.text(
        'Settings could not be opened. Check the settings file and try again.',
      ),
      findsOneWidget,
    );
    expect(find.textContaining('private options contents'), findsNothing);
  });
  testWidgets('runtime controls adapt to narrow windows without losing edits', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(320, 640);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final store = FakeStore();
    await tester.pumpWidget(
      MaterialApp(
        home: SettingsPage(loadModels: testModels, store: store),
      ),
    );
    await tester.pumpAndSettle();
    final threads = find.widgetWithText(
      TextField,
      'Threads (blank for default)',
    );
    await openAdvancedSettings(tester);
    await tester.ensureVisible(threads);
    await tester.enterText(threads, '4');
    tester.view.physicalSize = const Size(900, 640);
    await tester.pumpAndSettle();
    expect(tester.widget<TextField>(threads).controller!.text, '4');
    expect(tester.takeException(), isNull);
  });
  testWidgets(
    'published Kitten selection requires and retains a prepared voice',
    (tester) async {
      final store = FakeStore();
      Future<List<PublishedModel>> models() async => [
        ...await testModels(),
        const PublishedModel(
          id: 'hk-cantonese-kitten-tq1',
          title: 'Kitten Cantonese',
          description: 'Requires a voice',
          engine: 'kitten-tts-2',
          sizeBytes: 2342209088,
          voices: 0,
          isDefault: false,
          requiresVoice: true,
        ),
      ];
      Future<void> open() async {
        await tester.pumpWidget(
          MaterialApp(
            home: SettingsPage(store: store, loadModels: models),
          ),
        );
        await tester.pumpAndSettle();
      }

      await open();
      await tester.tap(
        find.byKey(const Key('model_source_hk-cantonese-kitten-tq1')),
      );
      await tester.pump();
      await applySettings(tester);
      await tester.pumpAndSettle();
      expect(
        find.textContaining('Choose a prepared voice'),
        findsWidgets,
      );
      await tester.ensureVisible(find.byKey(const Key('published_voice_path')));
      await tester.enterText(
        find.byKey(const Key('published_voice_path')),
        '/voice.json',
      );
      await applySettings(tester);
      await tester.pumpAndSettle();
      expect(store.document['load'], {
        'engine': 'kitten-tts-2',
        'model': 'hk-cantonese-kitten-tq1',
        'voice': '/voice.json',
      });
      await tester.pumpWidget(const SizedBox());
      await open();
      expect(find.byKey(const Key('published_voice_path')), findsOneWidget);
    },
  );
  testWidgets(
    'catalog additions become selectable without Flutter release names',
    (tester) async {
      final store = FakeStore();
      await tester.pumpWidget(
        MaterialApp(
          home: SettingsPage(
            store: store,
            loadModels: () async => [
              ...await testModels(),
              const PublishedModel(
                id: 'new-kitten',
                title: 'A new model',
                description: 'Experimental',
                engine: 'kitten-tts-2',
                sizeBytes: 1000000000,
                voices: 1,
                isDefault: false,
              ),
            ],
          ),
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('model_source_new-kitten')));
      await applySettings(tester);
      await tester.pumpAndSettle();
      expect(store.document['load'], {
        'engine': 'kitten-tts-2',
        'model': 'new-kitten',
      });
    },
  );
  testWidgets('compact published model is selectable and survives reopening', (
    tester,
  ) async {
    final store = FakeStore();
    await tester.pumpWidget(
      MaterialApp(
        home: SettingsPage(loadModels: testModels, store: store),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('model_source_compact')));
    await tester.pumpAndSettle();
    expect(find.text('Pre-release'), findsOneWidget);
    await applySettings(tester);
    await tester.pumpAndSettle();
    expect(store.document['load'], {'model': 'hk-cantonese-0.6b'});
    await tester.pumpWidget(const SizedBox());
    await tester.pumpWidget(
      MaterialApp(
        home: SettingsPage(loadModels: testModels, store: store),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('model_source_compact')), findsOneWidget);
    expect(find.text('Pre-release'), findsOneWidget);
  });
  testWidgets('published model replaces manual files with a named release', (
    tester,
  ) async {
    final store = FakeStore()
      ..document = {
        'load': {
          'engine': 'kitten-tts-2',
          'model': '/old.gguf',
          'codec': '/codec.gguf',
        },
      };
    await tester.pumpWidget(
      MaterialApp(
        home: SettingsPage(loadModels: testModels, store: store),
      ),
    );
    await tester.pumpAndSettle();
    await tester.ensureVisible(find.byKey(const Key('model_source_published')));
    await tester.tap(find.byKey(const Key('model_source_published')));
    await tester.pumpAndSettle();
    await chooseManual(tester);
    expect(
      tester
          .widget<TextField>(find.byKey(const Key('model_path')))
          .controller!
          .text,
      '/old.gguf',
    );
    await tester.ensureVisible(find.byKey(const Key('model_source_published')));
    await tester.tap(find.byKey(const Key('model_source_published')));
    await tester.pumpAndSettle();
    await applySettings(tester);
    await tester.pumpAndSettle();
    expect(store.document['load'], {'model': 'hk-cantonese-1.7b'});
  });
  testWidgets(
    'playback prebuffer is opt-in, bounded, and preserves output settings',
    (tester) async {
      final store = FakeStore()
        ..document = {
          'output': {'stream': 'raw'},
        };
      await tester.pumpWidget(
        MaterialApp(
          home: SettingsPage(store: store, loadModels: testModels),
        ),
      );
      await tester.pumpAndSettle();
      final field = find.byKey(const Key('playback_prebuffer_ms'));
      await openAdvancedSettings(tester);
      await tester.ensureVisible(field);
      await tester.enterText(field, '20001');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pumpAndSettle();
      expect(
        find.textContaining('Playback prebuffer must be a whole number'),
        findsOneWidget,
      );
      expect(store.document, {
        'output': {'stream': 'raw'},
      });
      await openAdvancedSettings(tester);
      await tester.ensureVisible(field);
      await tester.enterText(field, '1200');
      await applySettings(tester);
      await tester.pumpAndSettle();
      expect(store.document['output'], {
        'stream': 'raw',
        'playback_prebuffer_ms': 1200,
      });
    },
  );
  testWidgets('a rejected selection reports the error and keeps settings', (
    tester,
  ) async {
    final store = ObservedStore();
    final valid = <String, Object?>{
      'load': {'threads': 2, 'model': '/valid.gguf'},
    };
    store.document = valid;
    final original = utf8.encode(jsonEncode(store.document));
    await tester.pumpWidget(
      MaterialApp(
        home: SettingsPage(loadModels: testModels, store: store),
      ),
    );
    await tester.pumpAndSettle();
    await tester.enterText(
      find.byKey(const Key('model_path')),
      '/missing.gguf',
    );
    await applySettings(tester);
    await tester.pumpAndSettle();
    expect(
      find.textContaining('model must be an app-readable file'),
      findsOneWidget,
    );
    expect(store.submitted!['load'], {'threads': 2, 'model': '/missing.gguf'});
    expect(store.checkedPaths, ['/missing.gguf']);
    expect(utf8.encode(jsonEncode(store.document)), original);
  });
  testWidgets('CUDA is disabled unless the loaded engine reports it', (
    tester,
  ) async {
    Future<bool> cudaEnabled(List<String> devices) async {
      await tester.pumpWidget(
        MaterialApp(
          home: SettingsPage(
            loadModels: testModels,
            store: FakeStore(),
            devices: devices,
          ),
        ),
      );
      await tester.pumpAndSettle();
      final device = find.byWidgetPredicate(
        (widget) =>
            widget is DropdownButtonFormField<String> &&
            widget.decoration.labelText == 'Device',
      );
      await openAdvancedSettings(tester);
      await tester.ensureVisible(device);
      await tester.tap(device);
      await tester.pumpAndSettle();
      final items = tester.widgetList<DropdownMenuItem<String>>(
        find.byType(DropdownMenuItem<String>),
      );
      return items.firstWhere((item) => item.value == 'cuda').enabled;
    }

    expect(await cudaEnabled(['cpu']), isFalse);
    await tester.pumpWidget(const SizedBox());
    expect(await cudaEnabled(['cpu', 'cuda']), isTrue);
  });
  testWidgets('the advanced part is closed until asked for, and open where a '
      'value of it is stored', (tester) async {
    for (final (load, open) in [
      (<String, Object?>{}, false),
      (<String, Object?>{'threads': 3}, true),
    ]) {
      await tester.pumpWidget(const SizedBox());
      await tester.pumpWidget(
        MaterialApp(
          home: SettingsPage(
            loadModels: testModels,
            store: FakeStore()..document = {'load': load},
          ),
        ),
      );
      await tester.pumpAndSettle();
      final threads = find.widgetWithText(
        TextField,
        'Threads (blank for default)',
      );
      expect(threads, open ? findsOneWidget : findsNothing);
      await openAdvancedSettings(tester);
      expect(threads, findsOneWidget);
    }
  });
  testWidgets('edits persist settings in a scrollable form', (tester) async {
    final store = FakeStore();
    await tester.pumpWidget(
      MaterialApp(
        home: SettingsPage(
          loadModels: testModels,
          store: store,
          devices: const ['cpu'],
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byType(SingleChildScrollView), findsWidgets);
    await openAdvancedSettings(tester);
    await tester.enterText(
      find.widgetWithText(TextField, 'Threads (blank for default)'),
      '3',
    );
    await tester.ensureVisible(find.byKey(const Key('cache_override')));
    await tester.tap(find.byKey(const Key('cache_override')));
    await tester.pumpAndSettle();
    await tester.enterText(
      find.widgetWithText(TextField, 'Cache folder (blank for default)'),
      '/cache',
    );
    await applySettings(tester);
    await tester.pumpAndSettle();
    expect(store.document['load'], {'threads': 3, 'cache_dir': '/cache'});
  });
  testWidgets(
    'model selections persist, preserve other fields, and can be cleared',
    (tester) async {
      final store = FakeStore();
      store.document = {
        'load': {'threads': 2},
        'render': {'instruction': 'keep'},
      };
      await tester.pumpWidget(
        MaterialApp(
          home: SettingsPage(
            loadModels: testModels,
            store: store,
            engines: const ['qwen3-tts', 'kitten-tts-2'],
          ),
        ),
      );
      await tester.pumpAndSettle();
      await chooseManual(tester);
      await tester.tap(find.byKey(const Key('engine')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Kitten-TTS 2').last);
      await tester.pumpAndSettle();
      await tester.enterText(
        find.byKey(const Key('model_path')),
        '/models/lm.gguf',
      );
      await tester.enterText(
        find.byKey(const Key('codec_path')),
        '/models/codec.gguf',
      );
      await tester.enterText(
        find.byKey(const Key('voice_path')),
        '/models/voice.json',
      );
      await applySettings(tester);
      await tester.pumpAndSettle();
      expect(store.document, {
        'load': {
          'threads': 2,
          'engine': 'kitten-tts-2',
          'model': '/models/lm.gguf',
          'codec': '/models/codec.gguf',
          'voice': '/models/voice.json',
        },
        'render': {'instruction': 'keep'},
      });

      final forRead = composeLoadDocument(
        store.document,
        '/cache',
        offline: true,
      );
      expect((forRead['load'] as Map)['model'], '/models/lm.gguf');
      expect((forRead['load'] as Map)['codec'], '/models/codec.gguf');
      expect((forRead['load'] as Map)['voice'], '/models/voice.json');
      expect((forRead['load'] as Map)['engine'], 'kitten-tts-2');
      expect((forRead['load'] as Map)['offline'], true);

      await tester.pumpWidget(const SizedBox());
      await tester.pumpWidget(
        MaterialApp(
          home: SettingsPage(loadModels: testModels, store: store),
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('engine')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Automatic').last);
      await tester.pumpAndSettle();
      for (final key in ['model_path', 'codec_path', 'voice_path']) {
        await tester.enterText(find.byKey(Key(key)), '');
      }
      await applySettings(tester);
      await tester.pumpAndSettle();
      expect(store.document, {
        'load': {'threads': 2},
        'render': {'instruction': 'keep'},
      });
    },
  );

  testWidgets('document-provider URI is refused without replacing settings', (
    tester,
  ) async {
    final store = FakeStore();
    store.document = {
      'load': {'model': '/safe/model.gguf'},
    };
    await tester.pumpWidget(
      MaterialApp(
        home: SettingsPage(loadModels: testModels, store: store),
      ),
    );
    await tester.pumpAndSettle();
    await tester.enterText(
      find.byKey(const Key('model_path')),
      'content://provider/model',
    );
    await applySettings(tester);
    await tester.pumpAndSettle();
    expect(
      find.textContaining('cannot be a document-provider link'),
      findsOneWidget,
    );
    expect(store.document, {
      'load': {'model': '/safe/model.gguf'},
    });
  });
  testWidgets('a damaged copy of a published file is refused', (tester) async {
    final store = FakeStore()
      ..document = {
        'load': {'model': '/existing.gguf'},
      };
    final checked = Completer<void>();
    await tester.pumpWidget(
      MaterialApp(
        home: SettingsPage(
          loadModels: testModels,
          store: store,
          pickFile: (_) async => '/picked/talker.gguf',
          checkFile: (selected, models) {
            expect(selected, '/picked/talker.gguf');
            expect(models, isNotEmpty);
            return checked.future;
          },
        ),
      ),
    );
    await tester.pumpAndSettle();
    await tester.ensureVisible(find.byTooltip('Choose model file'));
    await tester.pumpAndSettle();
    await tester.tap(find.byTooltip('Choose model file'));
    await tester.pumpAndSettle();
    expect(find.text('Checking the file…'), findsOneWidget);
    checked.completeError(const ModelFileMismatch('talker.gguf'));
    await tester.pumpAndSettle();
    expect(find.text('Checking the file…'), findsNothing);
    expect(
      find.textContaining('talker.gguf is damaged or changed'),
      findsOneWidget,
    );
    expect(
      tester
          .widget<TextField>(find.byKey(const Key('model_path')))
          .controller!
          .text,
      '/existing.gguf',
    );
  });
  testWidgets(
    'picker cancel preserves path; selection persists and error is visible',
    (tester) async {
      final store = FakeStore();
      store.document = {
        'load': {'model': '/existing.gguf'},
      };
      var attempt = 0;
      await tester.pumpWidget(
        MaterialApp(
          home: SettingsPage(
            loadModels: testModels,
            store: store,
            pickFile: (kind) async {
              expect(kind, 'model');
              attempt++;
              if (attempt == 1) return null;
              if (attempt == 2) return '/private/imported.gguf';
              throw StateError('provider failure');
            },
          ),
        ),
      );
      await tester.pumpAndSettle();
      Future<void> choose() async {
        await tester.ensureVisible(find.byTooltip('Choose model file'));
        await tester.pumpAndSettle();
        await tester.tap(find.byTooltip('Choose model file'));
        await tester.pumpAndSettle();
      }

      await choose();
      expect(
        tester
            .widget<TextField>(find.byKey(const Key('model_path')))
            .controller!
            .text,
        '/existing.gguf',
      );
      await choose();
      expect(
        tester
            .widget<TextField>(find.byKey(const Key('model_path')))
            .controller!
            .text,
        '/private/imported.gguf',
      );
      await choose();
      expect(
        find.text('Could not select or import the file. Please try again.'),
        findsOneWidget,
      );
      expect(
        tester
            .widget<TextField>(find.byKey(const Key('model_path')))
            .controller!
            .text,
        '/private/imported.gguf',
      );
      await applySettings(tester);
      await tester.pumpAndSettle();
      expect(
        (store.document['load'] as Map)['model'],
        '/private/imported.gguf',
      );
    },
  );
  testWidgets('Android manual picker saves the original document URI', (
    tester,
  ) async {
    final store = AndroidDocumentStore();
    final retained = <Set<String>>[];
    await tester.pumpWidget(
      MaterialApp(
        home: SettingsPage(
          loadModels: testModels,
          store: store,
          pickedFilesAreOwned: true,
          pickFile: (_) async => 'content://provider/document/model',
          checkFile: (_, _) async {},
          settleDocumentGrants: (keep) async => retained.add(keep),
        ),
      ),
    );
    await tester.pumpAndSettle();
    await chooseManual(tester);
    await tester.ensureVisible(find.byTooltip('Choose model file'));
    await tester.pumpAndSettle();
    await tester.tap(find.byTooltip('Choose model file'));
    await tester.pumpAndSettle();
    await applySettings(tester);
    await tester.pumpAndSettle();
    expect(
      (store.document['load'] as Map)['model'],
      'content://provider/document/model',
    );
    expect(
      retained.any(
        (keep) =>
            keep.length == 1 &&
            keep.contains('content://provider/document/model'),
      ),
      isTrue,
    );
  });

  testWidgets('discarding an unsaved document keeps the existing selection', (
    tester,
  ) async {
    final store = AndroidDocumentStore()
      ..document = {
        'load': {'model': 'content://provider/document/old'},
      };
    final retained = <Set<String>>[];
    await tester.pumpWidget(
      MaterialApp(
        home: SettingsPage(
          loadModels: testModels,
          store: store,
          pickedFilesAreOwned: true,
          pickFile: (_) async => 'content://provider/document/new',
          checkFile: (_, _) async {},
          settleDocumentGrants: (keep) async => retained.add(keep),
        ),
      ),
    );
    await tester.pumpAndSettle();
    await tester.ensureVisible(find.byTooltip('Choose model file'));
    await tester.pumpAndSettle();
    await tester.tap(find.byTooltip('Choose model file'));
    await tester.pumpAndSettle();
    await tester.pumpWidget(const SizedBox());
    await tester.pump();
    expect(
      retained.any(
        (keep) =>
            keep.length == 1 &&
            keep.contains('content://provider/document/old'),
      ),
      isTrue,
    );
    expect(
      (store.document['load'] as Map)['model'],
      'content://provider/document/old',
    );
  });
  testWidgets(
    'discard removes a new private import; save in progress preserves it',
    (tester) async {
      final root = Directory.systemTemp.createTempSync('settings-import-');
      Future<void> settleIo() async {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 100)),
        );
        await tester.pump();
      }

      try {
        final discardedDir = Directory('${root.path}/discard')..createSync();
        final discarded = File('${discardedDir.path}/model.gguf')
          ..writeAsStringSync('GGUF');
        await tester.pumpWidget(
          MaterialApp(
            home: SettingsPage(
              loadModels: testModels,
              store: FakeStore(),
              pickedFilesAreOwned: true,
              pickFile: (_) async => discarded.path,
            ),
          ),
        );
        await tester.pumpAndSettle();
        await chooseManual(tester);
        await tester.ensureVisible(find.byTooltip('Choose model file'));
        await tester.pumpAndSettle();
        await tester.tap(find.byTooltip('Choose model file'));
        await tester.pumpAndSettle();
        await tester.pumpWidget(const SizedBox());
        await settleIo();
        expect(discarded.existsSync(), isFalse);

        final keepDir = Directory('${root.path}/keep')..createSync();
        final kept = File('${keepDir.path}/model.gguf')
          ..writeAsStringSync('GGUF');
        final store = DelayedStore();
        await tester.pumpWidget(
          MaterialApp(
            home: SettingsPage(
              loadModels: testModels,
              store: store,
              pickedFilesAreOwned: true,
              pickFile: (_) async => kept.path,
            ),
          ),
        );
        await tester.pumpAndSettle();
        await chooseManual(tester);
        await tester.ensureVisible(find.byTooltip('Choose model file'));
        await tester.pumpAndSettle();
        await tester.tap(find.byTooltip('Choose model file'));
        await tester.pumpAndSettle();
        await applySettings(tester);
        await tester.pump();
        await tester.pumpWidget(const SizedBox());
        await settleIo();
        expect(
          kept.existsSync(),
          isTrue,
          reason: 'pending save must not lose its file',
        );
        store.gate.complete();
        await settleIo();
        expect(kept.existsSync(), isTrue);
        expect((store.document['load'] as Map)['model'], kept.path);
      } finally {
        await tester.pumpWidget(const SizedBox());
        if (root.existsSync()) root.deleteSync(recursive: true);
      }
    },
  );

  const FlowRange flow = (
    minSteps: 1,
    maxSteps: 100,
    minGuidance: 1,
    maxGuidance: 10,
    defaultSteps: 10,
    defaultGuidance: 2,
  );

  testWidgets('flow settings appear only for an engine that declares a flow', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(900, 2400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final root = Directory.systemTemp.createTempSync('ggtts-flow-');
    addTearDown(() => root.delete(recursive: true));
    final model = File('${root.path}/voxcpm.gguf')..writeAsStringSync('model');
    Map<String, Object?> saved() => {
      'load': {'engine': 'voxcpm', 'model': model.path},
    };

    // No engine loaded, or one with no flow: nothing is offered.
    await tester.pumpWidget(
      MaterialApp(
        home: SettingsPage(
          store: FakeStore()..document = saved(),
          loadModels: testModels,
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('flow_steps')), findsNothing);
    expect(find.byKey(const Key('flow_guidance')), findsNothing);
    await tester.pumpWidget(const SizedBox());
    await tester.pumpAndSettle();

    // The loaded engine declares a flow: its range and its own values show,
    // and what is typed is saved as the two load options.
    final store = FakeStore()..document = saved();
    await tester.pumpWidget(
      MaterialApp(
        home: SettingsPage(
          store: store,
          loadModels: testModels,
          flow: flow,
          flowEngine: 'voxcpm',
        ),
      ),
    );
    await tester.pumpAndSettle();
    await openAdvancedSettings(tester);
    expect(find.text('Flow steps, 1 to 100 (blank for 10)'), findsOneWidget);
    expect(find.text('Flow guidance, 1 to 10 (blank for 2)'), findsOneWidget);
    await tester.enterText(find.byKey(const Key('flow_steps')), '500');
    await applySettings(tester);
    await tester.pumpAndSettle();
    expect(
      find.text('Flow steps must be a whole number from 1 to 100.'),
      findsNWidgets(2),
    );
    expect((store.document['load'] as Map).containsKey('flow_steps'), isFalse);
    await tester.enterText(find.byKey(const Key('flow_steps')), '6');
    await tester.enterText(find.byKey(const Key('flow_guidance')), '1.5');
    await applySettings(tester);
    await tester.pumpAndSettle();
    final load = store.document['load'] as Map;
    expect(load['flow_steps'], 6);
    expect(load['flow_guidance'], 1.5);
    expect(tester.takeException(), isNull);
  });

  testWidgets('flow settings are dropped for a model of another engine', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(900, 2400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    // The saved model is the published Qwen3-TTS default while the loaded
    // engine was a flow engine: Qwen3-TTS would refuse the two options.
    final store = FakeStore()
      ..document = {
        'load': {'flow_steps': 6, 'flow_guidance': 1.5, 'threads': 2},
      };
    await tester.pumpWidget(
      MaterialApp(
        home: SettingsPage(
          store: store,
          loadModels: testModels,
          flow: flow,
          flowEngine: 'voxcpm',
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('flow_steps')), findsNothing);
    await openAdvancedSettings(tester);
    await tester.enterText(
      find.widgetWithText(TextField, 'Threads (blank for default)'),
      '3',
    );
    await tester.pump();
    await applySettings(tester);
    await tester.pumpAndSettle();
    final load = store.document['load'] as Map;
    expect(load.containsKey('flow_steps'), isFalse);
    expect(load.containsKey('flow_guidance'), isFalse);
    expect(load['threads'], 3);
  });

  test('an engine states its flow range, or has none', () {
    expect(flowOf(null), isNull);
    expect(flowOf({'flow': null}), isNull);
    expect(
      flowOf({
        'flow': {
          'steps': [1, 100],
        },
      }),
      isNull,
    );
    final read = flowOf({
      'flow': {
        'steps': [1, 100],
        'guidance': [1.0, 10],
        'default_steps': 10,
        'default_guidance': 2.0,
      },
    });
    expect(read, flow);
    expect(engineLabel('voxcpm'), 'VoxCPM');
  });

  group('a newer release of the model in use', () {
    const newer = 'hk-cantonese-1.7b', older = 'hk-cantonese-1.7b-v0.0.5';
    PublishedModel release(String id, {ReleaseUpdate? updates}) =>
        PublishedModel(
          id: id,
          title: id,
          description: '',
          engine: 'qwen3-tts',
          sizeBytes: 1590020128,
          voices: 2,
          isDefault: id == newer,
          updates: updates,
        );
    final models = [
      release(
        newer,
        updates: const ReleaseUpdate(
          id: older,
          adds: 'Mandarin',
          sizeBytes: 1298869504,
        ),
      ),
      release(older),
    ];
    final offer = find.byKey(const Key('model_update'));

    /// The page over [store], what it said was chosen, and whether it closed.
    Future<({List<(String, bool)> chosen, List<bool?> closed})> open(
      WidgetTester tester,
      FakeStore store, {
      bool inUse = true,
    }) async {
      final chosen = <(String, bool)>[], closed = <bool?>[];
      await tester.pumpWidget(
        MaterialApp(
          home: Builder(
            builder: (context) => TextButton(
              onPressed: () async => closed.add(
                await Navigator.of(context).push<bool>(
                  MaterialPageRoute(
                    builder: (_) => SettingsPage(
                      store: store,
                      loadModels: () async => models,
                      engines: const ['qwen3-tts', 'kitten-tts-2'],
                      standIn: inUse ? (newer: newer, older: older) : null,
                      onChosen: (id, {required update}) =>
                          chosen.add((id, update)),
                    ),
                  ),
                ),
              ),
              child: const Text('open'),
            ),
          ),
        ),
      );
      await tester.tap(find.text('open'));
      await tester.pumpAndSettle();
      return (chosen: chosen, closed: closed);
    }

    Future<void> press(WidgetTester tester, Finder button) async {
      await tester.ensureVisible(button);
      await tester.tap(button);
      await tester.pumpAndSettle();
    }

    testWidgets('is offered with the size of what it downloads', (
      tester,
    ) async {
      final store = FakeStore()
        ..document = {
          'load': {'model': newer},
        };
      final page = await open(tester, store);
      expect(
        find.text('Newer version available: adds Mandarin. 1.30 GB.'),
        findsOneWidget,
      );
      expect(page.closed, isEmpty);
      await press(tester, find.byKey(const Key('model_update_button')));
      expect(page.chosen, [(newer, true)]);
      expect(page.closed, [true]);
      expect(store.document['load'], {'model': newer});
    });

    testWidgets("keeps the person's own codec, and is of the release also "
        'after other files were typed', (tester) async {
      const own = '/mine/codec.gguf';
      for (final (stored, typed) in [
        (null, false),
        (newer, false),
        (newer, true),
      ]) {
        final before = {
          'load': {'model': ?stored, 'codec': own},
        };
        final store = FakeStore()
          ..document = jsonDecode(jsonEncode(before)) as Map<String, Object?>;
        final page = await open(tester, store);
        expect(find.byKey(const Key('codec_path')), findsOneWidget);
        if (typed) {
          await press(tester, find.byKey(const Key('engine')));
          await tester.tap(find.text('Kitten-TTS 2').last);
          await tester.pumpAndSettle();
          await tester.enterText(
            find.byKey(const Key('model_path')),
            '/models/other.gguf',
          );
        }
        await press(tester, find.byKey(const Key('model_update_button')));
        expect(page.chosen, [(newer, true)], reason: '$stored $typed');
        expect(page.closed, [true]);
        expect(store.document, before);
      }
    });

    testWidgets('keeps a codec that was typed just before Update', (
      tester,
    ) async {
      const own = '/mine/codec.gguf';
      final store = FakeStore()
        ..document = {
          'load': {'model': newer},
        };
      final page = await open(tester, store);
      await press(tester, find.byKey(const Key('model_source_manual')));
      await tester.enterText(find.byKey(const Key('codec_path')), own);
      await press(tester, find.byKey(const Key('model_update_button')));
      expect(page.chosen, [(newer, true)]);
      expect(page.closed, [true]);
      expect((store.document['load'] as Map)['codec'], own);
    });

    testWidgets('is not offered to someone who has it, or chose the older', (
      tester,
    ) async {
      final page = await open(
        tester,
        FakeStore()
          ..document = {
            'load': {'model': older},
          },
        inUse: false,
      );
      expect(offer, findsNothing);
      // Choosing it by its card is a choice too, and starts no download.
      await press(tester, find.byKey(const Key('model_source_published')));
      await applySettings(tester);
      expect(page.chosen, [(newer, false)]);
    });

    testWidgets('leaves the stored settings alone until it is chosen', (
      tester,
    ) async {
      final store = FakeStore()
        ..document = {
          'load': {'model': newer, 'threads': 4},
        };
      final before = jsonEncode(store.document);
      final page = await open(tester, store);
      await applySettings(tester);
      expect(page.chosen, isEmpty);
      expect(jsonEncode(store.document), before);
      // Another setting saved beside it keeps the name too.
      await press(tester, find.text('open'));
      final threads = find.widgetWithText(
        TextField,
        'Threads (blank for default)',
      );
      await openAdvancedSettings(tester);
      await tester.ensureVisible(threads);
      await tester.enterText(threads, '2');
      await applySettings(tester);
      expect(page.chosen, isEmpty);
      expect(store.document['load'], {'model': newer, 'threads': 2});
    });
  });
}

void _modelEditions() {
  for (final locale in DisplayLanguage.values) {
    testWidgets(
      'one card holds every version and size, and looking at them downloads nothing ($locale)',
      (tester) async {
        tester.view.physicalSize = const Size(320, 700);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.resetPhysicalSize);
        addTearDown(tester.view.resetDevicePixelRatio);
        final store = FakeStore();
        final testModelsForSearch = [
          for (final id in ['other', 'another', 'a', 'b', 'c', 'd'])
            PublishedModel(
              id: id,
              title: id,
              description: '',
              engine: 'test',
              sizeBytes: 1,
              voices: 1,
              isDefault: false,
            ),
        ];
        await tester.pumpWidget(
          ReadApp(
            openDisplaySettings: () async =>
                FakeStore()..document = {'display_language': locale.tag},
            home: SettingsPage(
              store: store,
              loadModels: () async => [
                ...updatedCatalog(),
                ...testModelsForSearch,
              ],
              standIn: (newer: plain, older: older),
            ),
          ),
        );
        await tester.pumpAndSettle();
        final zh = locale == DisplayLanguage.hongKong;
        expect(
          find.text(
            zh ? 'v0.0.6 新增普通話。0.00 GB。' : 'v0.0.6 adds Mandarin. 0.00 GB.',
          ),
          findsOneWidget,
        );
        final eight = zh
            ? '廣東話 · 普通話 · 英文 · 韓文 · 德文 · 法文 · 俄文 · 西班牙文'
            : 'Cantonese · Mandarin · English · Korean · German · French · Russian · Spanish';
        final eleven =
            eight +
            (zh ? ' · 日文 · 葡萄牙文 · 意大利文' : ' · Japanese · Portuguese · Italian');
        // One card for the model, showing the version in use.
        final card = find.byKey(const Key('model_source_published'));
        String title() =>
            tester.widget<Semantics>(card).properties.label!.split(', ').first;
        Finder pill(String text) =>
            find.descendant(of: card, matching: find.text(text));
        final tile = find.byKey(const Key('model_versions'));
        Finder inTile(String text) =>
            find.descendant(of: tile, matching: find.text(text));
        final bitsOf = {4: zh ? '4 位元' : '4-bit', 8: zh ? '8 位元' : '8-bit'};
        expect(title(), 'Qwen3-TTS 1.7B');
        expect(pill(zh ? '不支援普通話' : 'No Mandarin'), findsOneWidget);
        expect(inTile('v0.0.5 · ${bitsOf[4]}'), findsOneWidget);
        expect(find.byKey(const Key('model_source_$older')), findsNothing);
        expect(find.byKey(const Key('model_version_v0.0.6')), findsNothing);
        Future<void> press(Finder button) async {
          await tester.ensureVisible(button);
          await tester.tap(button);
          await tester.pumpAndSettle();
        }

        await press(find.text(zh ? '版本和大小' : 'Version and size'));
        await press(find.byKey(const Key('model_bits_8')));
        expect(inTile('v0.0.5 · ${bitsOf[8]}'), findsOneWidget);
        for (final bits in [8, 4]) {
          // Another version keeps the size.
          await press(find.byKey(const Key('model_version_v0.0.6')));
          await press(find.byKey(Key('model_bits_$bits')));
          expect(title(), 'Qwen3-TTS 1.7B');
          expect(inTile('v0.0.6 · ${bitsOf[bits]}'), findsOneWidget);
          final count = bits == 4 ? 8 : 11;
          expect(pill(zh ? '$count 種語言' : '$count languages'), findsOneWidget);
          expect(find.text(bits == 4 ? eight : eleven), findsOneWidget);
          expect(tester.widget<Semantics>(card).properties.selected, isTrue);
          expect(store.document, isEmpty);
          expect(tester.takeException(), isNull);
        }
        // With another model selected, the card stands for the recommended one.
        await press(find.byKey(const Key('model_source_other')));
        expect(title(), 'Qwen3-TTS 1.7B');
        expect(find.text(zh ? '版本和大小' : 'Version and size'), findsNothing);
        final search = find.byKey(const Key('model_search'));
        await tester.ensureVisible(search);
        await tester.enterText(search, zh ? '日文' : 'Japanese');
        await tester.pumpAndSettle();
        // Found by what only the 8-bit file lists, it gives that one.
        expect(pill('v0.0.6'), findsOneWidget);
        expect(pill(bitsOf[8]!), findsOneWidget);
        expect(find.byKey(const Key('model_source_another')), findsNothing);
        expect(store.document, isEmpty);
      },
    );
  }

  test('an unknown or inconsistent edition never invents version or language claims', () {
    expect(earlierCatalog().first.edition, isNull);
    expect(legacyModels.single.edition, isNull);
    final old = updatedCatalog().singleWhere((m) => m.id == older);
    for (final list in [
      ['yue', 'cmn'],
      ['yue', 'yue'],
      [123],
    ]) {
      expect(
        ModelEdition.parse({
          'family': 'Example',
          'version': 'v1',
          'bits': 4,
          'listed_languages': list,
        }, old.languages),
        isNull,
      );
    }
  });
}
