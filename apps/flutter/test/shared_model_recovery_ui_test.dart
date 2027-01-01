import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/display_language.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/shared_model_inventory.dart';

class MemoryInventory extends SharedModelInventoryStore {
  MemoryInventory(this.value) : super(File('/unused'));
  SharedModelInventory value;
  @override
  Future<SharedModelInventory> load() async => value;
  @override
  Future<void> save(SharedModelInventory inventory) async => value = inventory;
}

void main() {
  final oldTree = Uri.parse('content://provider/tree/old');
  final newTree = Uri.parse('content://provider/tree/new');
  final file = PublishedModelFile(
    role: 'model',
    filename: 'model.gguf',
    url: Uri.parse('https://example.com/model'),
    sizeBytes: 1,
    sha256: 'a' * 64,
    licence: 'test',
  );
  final model = PublishedModel(
    id: 'model-id',
    title: 'Model',
    description: '',
    engine: 'qwen3-tts',
    sizeBytes: 1,
    voices: 1,
    isDefault: true,
    files: [file],
  );
  MemoryInventory inventory() => MemoryInventory(
    SharedModelInventory.empty()
        .prefer(oldTree)
        .record(
          oldTree,
          model,
          file,
          Uri.parse('content://provider/document/model'),
        ),
  );
  const ready = {
    'schema': <String, Object?>{},
    'capabilities': <String, Object?>{},
  };

  testWidgets(
    'existing folder selection checks offline before offering missing files',
    (tester) async {
      final store = MemoryInventory(SharedModelInventory.empty());
      final modes = <bool>[];
      await tester.pumpWidget(
        MaterialApp(
          home: ReadPage(
            loadSettings: () async => {},
            prepare: (_) async => ready,
            sharedInventoryStore: () async => store,
            sharedFolderPicker: () async => newTree,
            sharedDocumentOverride: (document, offline) async {
              modes.add(offline);
              if (offline) {
                throw SharedModelMissing(
                  hasFolder: store.value.preferredTree != null,
                );
              }
              return document;
            },
          ),
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.text('Use existing folder'));
      await tester.pumpAndSettle();
      expect(store.value.preferredTree, newTree);
      expect(modes, [true, true]);
      expect(
        find.text('Some model files are missing or do not match this release.'),
        findsOneWidget,
      );
      await tester.tap(find.text('Download missing model files'));
      await tester.pumpAndSettle();
      expect(modes, [true, true, false]);
    },
  );

  testWidgets('older engines explain how to use a published model', (
    tester,
  ) async {
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          loadSettings: () async => {},
          prepare: (_) async => ready,
          sharedDocumentOverride: (_, _) async =>
              throw const PublishedModelFilesUnavailable(),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(
      find.textContaining('Update the engine or choose your own model files'),
      findsOneWidget,
    );
    expect(
      find.byWidgetPredicate(
        (widget) =>
            widget is IconButton &&
            (widget.tooltip?.startsWith('Model settings') ?? false),
      ),
      findsOneWidget,
    );
  });

  testWidgets(
    'changing an unavailable model folder preserves settings and old inventory',
    (tester) async {
      final store = inventory();
      var attempts = 0;
      Map<String, Object?>? prepared;
      await tester.pumpWidget(
        MaterialApp(
          home: ReadPage(
            loadSettings: () async => {
              'load': {'model': model.id, 'threads': 3},
            },
            prepare: (document) async {
              prepared = document;
              return ready;
            },
            sharedInventoryStore: () async => store,
            sharedFolderPicker: () async => newTree,
            sharedDocumentOverride: (document, offline) async {
              if (attempts++ == 0) {
                throw SharedModelUnavailable(
                  oldTree,
                  model.id,
                  StateError('removed'),
                );
              }
              expect(offline, isTrue);
              return document;
            },
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(
        find.textContaining('shared model files are unavailable'),
        findsOneWidget,
      );
      await tester.tap(find.text('Change model folder'));
      await tester.pumpAndSettle();
      expect(store.value.preferredTree, newTree);
      expect(store.value.documentsFor(oldTree, model), isNotNull);
      expect((prepared!['load'] as Map)['threads'], 3);
      expect(find.text('Model ready.'), findsOneWidget);
    },
  );

  testWidgets('a lost folder permission is asked for again', (tester) async {
    final store = inventory();
    final modes = <bool>[];
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          loadSettings: () async => {
            'load': {'model': model.id},
          },
          prepare: (_) async => ready,
          sharedInventoryStore: () async => store,
          sharedFolderPicker: () async => oldTree,
          sharedDocumentOverride: (document, offline) async {
            modes.add(offline);
            if (modes.length == 1) {
              throw SharedModelUnavailable(
                oldTree,
                model.id,
                PlatformException(
                  code: 'folder_access',
                  details: 'SharedFolderAccessLost',
                ),
              );
            }
            return document;
          },
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(
      find.text(
        'Android needs your permission to open the model folder again.',
      ),
      findsOneWidget,
    );
    expect(find.textContaining('Your model files are not deleted'), findsOne);
    expect(find.textContaining('Check the error and retry'), findsNothing);
    // The one button that helps is the only one.
    expect(find.text('Retry preparation'), findsNothing);
    expect(find.text('Download model again'), findsNothing);
    expect(find.text('Change model folder'), findsNothing);
    await tester.tap(find.text('Allow folder access'));
    await tester.pumpAndSettle();
    expect(modes, [true, true]);
    expect(store.value.documentsFor(oldTree, model), isNotNull);
    expect(find.text('Model ready.'), findsOneWidget);
  });

  testWidgets('a lost folder permission is asked for in Hong Kong Chinese', (
    tester,
  ) async {
    final store = inventory();
    final modes = <bool>[];
    await tester.pumpWidget(
      MaterialApp(
        locale: DisplayLanguage.hongKong.locale,
        localizationsDelegates: [
          AppLocalizations.delegate,
          ...GlobalMaterialLocalizations.delegates,
        ],
        supportedLocales: AppLocalizations.supportedLocales,
        home: ReadPage(
          loadSettings: () async => {
            'load': {'model': model.id},
          },
          prepare: (_) async => ready,
          sharedInventoryStore: () async => store,
          sharedFolderPicker: () async => oldTree,
          sharedDocumentOverride: (document, offline) async {
            modes.add(offline);
            if (modes.length == 1) {
              throw SharedModelUnavailable(
                oldTree,
                model.id,
                PlatformException(
                  code: 'folder_access',
                  details: 'SharedFolderAccessLost',
                ),
              );
            }
            return document;
          },
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('Android 需要你再次准許，才能開啟模型資料夾。'), findsOneWidget);
    expect(find.byKey(const Key('folder_access_why')), findsOneWidget);
    expect(find.text('重試準備'), findsNothing);
    await tester.tap(find.text('准許存取資料夾'));
    await tester.pumpAndSettle();
    expect(modes, [true, true]);
  });

  testWidgets('folder picker starts from the previously chosen tree', (
    tester,
  ) async {
    const channel = MethodChannel('ggtts/shared_model_storage');
    final messenger =
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
    final store = inventory();
    Object? received;
    messenger.setMockMethodCallHandler(channel, (call) async {
      expect(call.method, 'chooseFolder');
      received = call.arguments;
      return null;
    });
    addTearDown(() => messenger.setMockMethodCallHandler(channel, null));
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          loadSettings: () async => {},
          prepare: (_) async => ready,
          sharedInventoryStore: () async => store,
          sharedDocumentOverride: (_, _) async => throw SharedModelUnavailable(
            oldTree,
            model.id,
            StateError('removed'),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('Change model folder'));
    await tester.pumpAndSettle();
    expect(received, {'initialTree': oldTree.toString()});
    expect(store.value.preferredTree, oldTree);
  });

  testWidgets('explicit redownload forgets only the unavailable installation', (
    tester,
  ) async {
    final store = inventory();
    final modes = <bool>[];
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          loadSettings: () async => {
            'load': {'model': model.id},
          },
          prepare: (_) async => ready,
          sharedInventoryStore: () async => store,
          sharedDocumentOverride: (document, offline) async {
            modes.add(offline);
            if (offline) {
              throw SharedModelUnavailable(
                oldTree,
                model.id,
                StateError('missing'),
              );
            }
            return document;
          },
        ),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('Download model again'));
    await tester.pumpAndSettle();
    expect(modes, [true, false]);
    expect(store.value.missingFilesFor(oldTree, model), [file]);
    expect(store.value.preferredTree, oldTree);
    expect(find.text('Model ready.'), findsOneWidget);
  });
}
