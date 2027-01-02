import 'dart:async';
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/display_language.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/android_book_export.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/settings_store.dart';
import 'package:ggtts_app/shared_model_inventory.dart';
import 'package:ggtts_app/verified_model_transfer.dart';

import 'shared_text_test.dart' show FakeSharedTextInbox;

class MemoryInventory extends SharedModelInventoryStore {
  MemoryInventory(this.value) : super(File('/unused'));
  SharedModelInventory value;
  @override
  Future<SharedModelInventory> load() async => value;
  @override
  Future<void> save(SharedModelInventory inventory) async => value = inventory;
}

/// The reader's own preferences, kept between two starts of the app.
class MemoryUi extends SettingsStore {
  MemoryUi() : super(File('/unused'));
  Map<String, Object?> value = {};
  @override
  Future<Map<String, Object?>> load() async => {...value};
  @override
  Future<void> save(Map<String, Object?> document) async => value = document;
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

  group('the first launch (#1560)', () {
    const hk = Locale.fromSubtags(
      languageCode: 'zh',
      scriptCode: 'Hant',
      countryCode: 'HK',
    );

    /// A phone without a model. [download] is what a download ends in, and
    /// [folder] what the system's picker gives. With a [picker] it is the app's
    /// own installation that runs, up to the folder.
    Future<void> start(
      WidgetTester tester, {
      Future<void> Function()? download,
      Future<Uri?> Function()? picker,
      Uri? folder,
      FakeSharedTextInbox? inbox,
      Locale locale = const Locale('en'),
      double scale = 1,
    }) async {
      tester.view.physicalSize = const Size(360, 780);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final store = MemoryInventory(SharedModelInventory.empty());
      await tester.pumpWidget(
        MaterialApp(
          locale: locale,
          localizationsDelegates: const [
            AppLocalizations.delegate,
            ...GlobalMaterialLocalizations.delegates,
          ],
          supportedLocales: AppLocalizations.supportedLocales,
          builder: (context, child) => MediaQuery(
            data: MediaQuery.of(context)
                .copyWith(textScaler: TextScaler.linear(scale)),
            child: child!,
          ),
          home: ReadPage(
            loadSettings: () async => {},
            loadCatalogOverride: () async => [model],
            prepare: (_) async => ready,
            sharedTextInbox: inbox,
            sharedInventoryStore: () async => store,
            sharedFolderPicker: picker ?? () async => folder,
            sharedInstallForTesting: picker != null,
            sharedDocumentOverride: picker != null
                ? null
                : (document, offline) async {
              if (offline) {
                throw SharedModelMissing(
                  hasFolder: store.value.preferredTree != null,
                );
              }
              await download!();
              return document;
            },
          ),
        ),
      );
      await tester.pumpAndSettle();
    }

    final action = find.byKey(const Key('setup_action'));
    final notice = find.byKey(const Key('setup_notice'));
    final filled = find.bySubtype<FilledButton>();
    String told(WidgetTester tester) => tester
        .widget<Text>(find.descendant(of: notice, matching: find.byType(Text)))
        .data!;
    void onlyTheCard() {
      expect(filled, findsOneWidget);
      expect(action, findsOneWidget);
      for (final key in const [
        'text',
        'book_block',
        'advanced_panel',
        'activity_controls',
      ]) {
        expect(find.byKey(Key(key)), findsNothing, reason: key);
      }
    }

    void theReader() {
      expect(action, findsNothing);
      for (final key in const [
        'text',
        'advanced_panel',
        'activity_controls',
      ]) {
        expect(find.byKey(Key(key)), findsOneWidget, reason: key);
      }
    }

    for (final locale in const [Locale('en'), hk]) {
      for (final scale in const [1.0, 1.6]) {
        testWidgets('is one card with one filled button: $locale at $scale', (
          tester,
        ) async {
          await start(
            tester,
            download: () async {},
            locale: locale,
            scale: scale,
          );
          final strings = lookupAppLocalizations(locale);
          onlyTheCard();
          expect(find.text(strings.readerSetupTitle), findsOneWidget);
          expect(find.text('Model'), findsOneWidget);
          expect(find.byKey(const Key('model_state')), findsOneWidget);
          expect(find.byKey(const Key('download_why')), findsOneWidget);
          expect(find.text(strings.readerUseFolder), findsOneWidget);
          expect(find.text(strings.readerChooseModel), findsOneWidget);
          expect(tester.takeException(), isNull);

          await tester.ensureVisible(action);
          await tester.tap(action);
          await tester.pumpAndSettle();
          theReader();
          expect(tester.takeException(), isNull);
        });
      }
    }

    testWidgets('keeps the card and says so when no folder is chosen', (
      tester,
    ) async {
      await start(tester, download: () async {});
      await tester.tap(find.text('Use existing folder'));
      await tester.pumpAndSettle();
      onlyTheCard();
      expect(told(tester), startsWith('No folder was chosen.'));
      await tester.tap(action);
      await tester.pumpAndSettle();
      theReader();
    });

    testWidgets('keeps the card when a download is given no folder', (
      tester,
    ) async {
      var asked = 0;
      await start(
        tester,
        picker: () async {
          asked++;
          return null;
        },
      );
      onlyTheCard();
      // Nothing is asked for before the person presses the button.
      expect(asked, 0);
      for (var press = 1; press <= 2; press++) {
        await tester.tap(action);
        await tester.pumpAndSettle();
        expect(asked, press);
        onlyTheCard();
        expect(told(tester), startsWith('No folder was chosen.'));
        expect(find.text('Download model'), findsOneWidget);
      }
    });

    testWidgets('says why shared text was refused', (tester) async {
      final inbox = FakeSharedTextInbox()..refusal = 'too_long';
      await start(tester, download: () async {}, inbox: inbox);
      onlyTheCard();
      expect(find.textContaining('too long'), findsOneWidget);
      await tester.tap(find.text('OK'));
      await tester.pumpAndSettle();
      expect(find.textContaining('too long'), findsNothing);
      onlyTheCard();
    });

    // Windows has no shared folder: the engine says what its cache lacks.
    for (final locale in const [Locale('en'), hk]) {
      for (final scale in const [1.0, 1.6]) {
        testWidgets('is the same card without a folder: $locale at $scale', (
          tester,
        ) async {
          tester.view.physicalSize = const Size(360, 780);
          tester.view.devicePixelRatio = 1;
          addTearDown(tester.view.reset);
          var downloads = 0;
          await tester.pumpWidget(
            MaterialApp(
              locale: locale,
              localizationsDelegates: const [
                AppLocalizations.delegate,
                ...GlobalMaterialLocalizations.delegates,
              ],
              supportedLocales: AppLocalizations.supportedLocales,
              builder: (context, child) => MediaQuery(
                data: MediaQuery.of(context)
                    .copyWith(textScaler: TextScaler.linear(scale)),
                child: child!,
              ),
              home: ReadPage(
                loadSettings: () async => {},
                loadCatalogOverride: () async => [model],
                prepare: (document) async {
                  if ((document['load'] as Map)['offline'] == true) {
                    throw StateError(
                      'ggtts error -3: talker model.gguf is not in the cache '
                      '(/cache/model.gguf) and offline mode does not download '
                      'it from https://example.com/model',
                    );
                  }
                  // The first download fails.
                  if (downloads++ == 0) throw StateError('no connection');
                  return ready;
                },
              ),
            ),
          );
          await tester.pumpAndSettle();
          final strings = lookupAppLocalizations(locale);
          onlyTheCard();
          expect(find.text('Model'), findsOneWidget);
          expect(find.text(strings.readerSetupWhy), findsOneWidget);
          expect(find.text(strings.readerDownloadModel), findsOneWidget);
          expect(find.text(strings.readerChooseModel), findsOneWidget);
          expect(find.text(strings.readerUseFolder), findsNothing);
          expect(tester.takeException(), isNull);

          await tester.ensureVisible(action);
          await tester.tap(action);
          await tester.pumpAndSettle();
          onlyTheCard();
          expect(told(tester), strings.readerSetupFailed);
          await tester.ensureVisible(action);
          await tester.tap(action);
          await tester.pumpAndSettle();
          expect(downloads, 2);
          theReader();
          expect(tester.takeException(), isNull);
        });
      }
    }

    /// A start without a shared folder, whose cache lacks [model].
    Widget desktop({
      Map<String, Object?> load = const {},
      SettingsStore? ui,
      Future<Map<String, Object?>> Function()? online,
      PendingBookExport? export,
      bool missing = true,
    }) => MaterialApp(
      home: ReadPage(
        key: UniqueKey(),
        loadSettings: () async => {'load': load},
        loadCatalogOverride: () async => [model],
        openReaderUi: ui == null ? null : () async => ui,
        pendingExportForTesting: export,
        prepare: (document) async {
          if ((document['load'] as Map)['offline'] != true) {
            return await online!();
          }
          if (!missing) return ready;
          throw StateError(
            'ggtts error -3: talker model.gguf is not in the cache '
            '(/cache/model.gguf) and offline mode does not download '
            'it from https://example.com/model',
          );
        },
      ),
    );

    testWidgets('is not shown again once a model has loaded, also after a '
        'restart', (tester) async {
      final ui = MemoryUi();
      await tester.pumpWidget(desktop(ui: ui, missing: false));
      await tester.pumpAndSettle();
      theReader();
      // Another model was chosen and not downloaded before the app closed.
      await tester.pumpWidget(desktop(ui: ui, load: {'model': model.id}));
      await tester.pumpAndSettle();
      theReader();
      expect(find.text('Download missing model files'), findsOneWidget);
    });

    testWidgets('is not shown where the person chose files of their own', (
      tester,
    ) async {
      for (final load in [
        {'model': '/mine/talker.gguf'},
        {'codec': '/mine/codec.gguf'},
      ]) {
        await tester.pumpWidget(desktop(load: load));
        await tester.pumpAndSettle();
        expect(action, findsNothing, reason: '$load');
        expect(find.byKey(const Key('text')), findsOneWidget);
      }
    });

    testWidgets('leaves the page to an export that waits to go on', (
      tester,
    ) async {
      await tester.pumpWidget(
        desktop(
          export: PendingBookExport(
            place: AndroidBookExportPlace(Directory('/unused')),
            tree: newTree,
            title: 'The Lantern Cat',
            format: 'm4b',
            language: null,
            readIn: null,
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(action, findsNothing);
      expect(find.byKey(const Key('continue_export')), findsOneWidget);
    });

    testWidgets('can stop a download without a folder too', (tester) async {
      final waiting = Completer<Map<String, Object?>>();
      await tester.pumpWidget(desktop(online: () => waiting.future));
      await tester.pumpAndSettle();
      onlyTheCard();
      await tester.tap(action);
      await tester.pump();
      await tester.pump();
      await tester.tap(find.byKey(const Key('stop_preparation')));
      await tester.pump();
      waiting.completeError(StateError('stopped'));
      await tester.pumpAndSettle();
      onlyTheCard();
      expect(told(tester), startsWith('The download was stopped.'));
    });

    testWidgets('keeps the card when the folder has no usable files', (
      tester,
    ) async {
      await start(tester, download: () async {}, folder: newTree);
      await tester.tap(find.text('Use existing folder'));
      await tester.pumpAndSettle();
      onlyTheCard();
      expect(
        told(tester),
        'Some model files are missing or do not match this release.',
      );
      await tester.tap(find.text('Download missing model files'));
      await tester.pumpAndSettle();
      theReader();
    });

    testWidgets('a stopped download is not ready, and can start again', (
      tester,
    ) async {
      var attempts = 0;
      final waiting = Completer<void>();
      await start(
        tester,
        download: () => attempts++ == 0 ? waiting.future : Future.value(),
      );
      await tester.tap(action);
      await tester.pump();
      await tester.pump();
      expect(filled, findsNothing);
      expect(find.byKey(const Key('activity_progress')), findsOneWidget);
      await tester.tap(find.byKey(const Key('stop_preparation')));
      await tester.pump();
      waiting.completeError(const ModelTransferCancelled());
      await tester.pumpAndSettle();
      onlyTheCard();
      expect(told(tester), startsWith('The download was stopped.'));
      await tester.tap(action);
      await tester.pumpAndSettle();
      expect(attempts, 2);
      theReader();
    });

    testWidgets('an interrupted download offers to resume', (tester) async {
      var attempts = 0;
      await start(
        tester,
        download: () async {
          if (attempts++ == 0) throw const ModelDownloadInterrupted(1, 2);
        },
      );
      await tester.tap(action);
      await tester.pumpAndSettle();
      onlyTheCard();
      expect(notice, findsOneWidget);
      await tester.tap(find.text('Resume download'));
      await tester.pumpAndSettle();
      expect(attempts, 2);
      theReader();
    });

    testWidgets('text from another app waits until a model is ready', (
      tester,
    ) async {
      final inbox = FakeSharedTextInbox()..send('A shared passage');
      await start(tester, download: () async {}, inbox: inbox);
      onlyTheCard();
      expect(find.byKey(const Key('shared_text_preview')), findsNothing);
      expect(find.byKey(const Key('setup_text_waits')), findsOneWidget);
      await tester.tap(action);
      await tester.pumpAndSettle();
      await tester.tap(find.text('Use shared text'));
      await tester.pumpAndSettle();
      expect(
        tester
            .widget<TextField>(find.byKey(const Key('text')))
            .controller!
            .text,
        'A shared passage',
      );
    });
  });
}
