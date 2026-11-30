import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/main.dart';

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
      expect(find.textContaining('Model cache: /chosen/cache'), findsOneWidget);
      expect(find.textContaining('Model: /chosen/model.gguf'), findsOneWidget);
      expect(find.textContaining('Codec: /chosen/codec.gguf'), findsOneWidget);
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
      expect(find.textContaining(message), findsOneWidget);
      expect(find.text('Download missing model files'), findsNothing);
      expect(find.text('Retry preparation'), findsOneWidget);
    }
  });
}
