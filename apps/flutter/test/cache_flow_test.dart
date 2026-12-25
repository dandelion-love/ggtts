import 'dart:io';

import 'package:ggtts_app/settings_store.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/main.dart';

class MemorySettings extends SettingsStore {
  MemorySettings() : super(File('/unused'));
  Map<String, Object?> document = {};
  @override
  Future<Map<String, Object?>> load() async => document;
  @override
  Future<void> save(Map<String, Object?> value) async {
    document = value;
  }
}

void main() {
  const missing =
      'talker test.gguf is not in the cache (/cache/models/test.gguf) and offline mode does not download it from https://example.test/test.gguf (downloading is off: set load.offline to false to allow it)';
  final ready = <String, Object?>{
    'schema': <String, Object?>{},
    'capabilities': <String, Object?>{},
  };

  testWidgets(
    'automatically prepares cached files offline and shows effective paths',
    (tester) async {
      final seen = <Map<String, Object?>>[];
      await tester.pumpWidget(
        MaterialApp(
          home: ReadPage(
            collapseModelWhenReady: false,
            loadSettings: () async => {
              'load': {
                'cache_dir': '/chosen/cache',
                'model': '/chosen/model.gguf',
                'codec': '/chosen/codec.gguf',
              },
            },
            prepare: (doc) async {
              seen.add(doc);
              return ready;
            },
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(seen, hasLength(1));
      expect((seen.single['load'] as Map)['offline'], isTrue);
      expect(find.text('Model ready.'), findsOneWidget);
      final details = tester
          .widget<IconButton>(
            find.ancestor(
              of: find.byIcon(Icons.tune),
              matching: find.byType(IconButton),
            ),
          )
          .tooltip!;
      expect(details, contains('Model cache: /chosen/cache'));
      expect(details, contains('Model: /chosen/model.gguf'));
      expect(details, contains('Codec: /chosen/codec.gguf'));
      expect(find.text('Download missing model files'), findsNothing);
    },
  );

  testWidgets('only confirmed missing cache offers explicit download', (
    tester,
  ) async {
    final offline = <bool>[];
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          collapseModelWhenReady: false,
          loadSettings: () async => {},
          prepare: (doc) async {
            final isOffline = (doc['load'] as Map)['offline'] as bool;
            offline.add(isOffline);
            if (isOffline) throw StateError('ggtts error -3: $missing');
            return ready;
          },
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(offline, [true]);
    final download = find.text('Download missing model files');
    expect(download, findsOneWidget);
    await tester.tap(download);
    await tester.pumpAndSettle();
    expect(offline, [true, false]);
    expect(find.text('Model ready.'), findsOneWidget);
  });

  testWidgets('saving unchanged settings keeps the prepared model', (
    tester,
  ) async {
    final store = MemorySettings();
    var preparations = 0;
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          collapseModelWhenReady: false,
          loadSettings: store.load,
          openSettingsStore: () async => store,
          prepare: (_) async {
            preparations++;
            return ready;
          },
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(preparations, 1);
    await tester.tap(find.byTooltip('Settings'));
    await tester.pumpAndSettle();
    for (
      var i = 0;
      i < 100 && find.text('Save settings').evaluate().isEmpty;
      i++
    ) {
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 10)),
      );
      await tester.pump();
    }
    await tester.tap(find.text('Save settings'));
    await tester.pumpAndSettle();
    expect(preparations, 1);
    expect(store.document, isEmpty);
    expect(find.text('Model ready.'), findsOneWidget);
  });

  testWidgets('missing model and codec offer local files without a download', (
    tester,
  ) async {
    const model = '/chosen/model.gguf';
    const codec = '/chosen/codec.gguf';
    final store = MemorySettings();
    final loads = <Map>[];
    const bothMissing =
        'talker talker.gguf is not in the cache (/cache/talker.gguf) and offline mode does not download it from https://example.test/talker.gguf; codec codec.gguf is not in the cache (/cache/codec.gguf) and offline mode does not download it from https://example.test/codec.gguf (downloading is off: set load.offline to false to allow it)';
    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          collapseModelWhenReady: false,
          loadSettings: store.load,
          openSettingsStore: () async => store,
          prepare: (doc) async {
            final load = doc['load'] as Map;
            loads.add(Map.of(load));
            if (load['model'] == null)
              throw StateError('ggtts error -3: $bothMissing');
            return ready;
          },
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.textContaining('is not in the cache'), findsNothing);
    expect(find.text('Choose model or files'), findsOneWidget);
    expect(find.text('Download missing model files'), findsOneWidget);
    await tester.tap(find.text('Choose model or files'));
    await tester.pumpAndSettle();
    for (
      var i = 0;
      i < 100 &&
          find.byKey(const Key('model_source_manual')).evaluate().isEmpty;
      i++
    ) {
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 10)),
      );
      await tester.pump();
    }
    await tester.ensureVisible(find.byKey(const Key('model_source_manual')));
    expect(
      find.byKey(const Key('model_source_manual')).hitTestable(),
      findsOneWidget,
    );
    await tester.tap(find.byKey(const Key('model_source_manual')));
    await tester.pumpAndSettle();
    await tester.enterText(find.byKey(const Key('model_path')), model);
    await tester.enterText(find.byKey(const Key('codec_path')), codec);
    await tester.ensureVisible(find.text('Save settings'));
    await tester.tap(find.text('Save settings'));
    await tester.pumpAndSettle();
    expect(loads, hasLength(2));
    expect(loads.last['model'], model);
    expect(loads.last['codec'], codec);
    expect(loads.every((load) => load['offline'] == true), isTrue);
    expect(find.text('Model ready.'), findsOneWidget);
  });

  testWidgets('invalid and permission errors never offer a download', (
    tester,
  ) async {
    for (final message in [
      'invalid model format',
      'Permission denied',
      'invalid file: offline mode does not download it',
    ]) {
      var calls = 0;
      await tester.pumpWidget(
        MaterialApp(
          key: ValueKey(message),
          home: ReadPage(
            collapseModelWhenReady: false,
            loadSettings: () async => {},
            prepare: (_) async {
              calls++;
              throw StateError(message);
            },
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(calls, 1);
      expect(find.textContaining(message), findsNothing);
      await tester.tap(find.text('Technical details'));
      await tester.pump();
      expect(find.textContaining(message), findsOneWidget);
      expect(find.text('Download missing model files'), findsNothing);
      expect(find.text('Retry preparation'), findsOneWidget);
    }
  });

  test('a refusal that names the older release in the cache is known too', () {
    const older =
        'hk-cantonese-1.7b-v0.0.5 is in the cache and can be loaded now; hk-cantonese-1.7b needs a download: ';
    expect(isMissingCachedModel(StateError(missing)), isTrue);
    expect(isMissingCachedModel(StateError('$older$missing')), isTrue);
    expect(
      isMissingCachedModel(StateError('ggtts error -3: $older$missing')),
      isTrue,
    );
    for (final other in [
      older,
      '$older$older$missing',
      'hk-cantonese-1.7b needs a download: $missing',
      '$older it failed',
      '/private/model is in the cache and can be loaded now; x needs a download: $missing',
    ]) {
      expect(isMissingCachedModel(other), isFalse, reason: other);
    }
  });
}
