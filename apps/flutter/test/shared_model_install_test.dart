import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:crypto/crypto.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/shared_model_install.dart';
import 'package:ggtts_app/shared_model_inventory.dart';
import 'package:ggtts_app/verified_model_transfer.dart';

class Destination implements ModelWriteTransaction {
  Destination(this.uri);
  final Uri uri;
  final bytes = <int>[];
  bool committed = false;
  bool aborted = false;
  @override
  Future<void> write(Uint8List data) async => bytes.addAll(data);
  @override
  Future<Uri> commit() async {
    committed = true;
    return uri;
  }

  @override
  Future<void> abort() async {
    aborted = true;
  }
}

class DelayedCommitDestination extends Destination {
  DelayedCommitDestination(super.uri);
  final started = Completer<void>();
  final resume = Completer<void>();

  @override
  Future<Uri> commit() async {
    started.complete();
    await resume.future;
    return super.commit();
  }
}

void main() {
  final tree = Uri.parse('content://provider/tree/models');
  PublishedModelFile file(String role, List<int> bytes) => PublishedModelFile(
    role: role,
    filename: '$role.gguf',
    url: Uri.parse('https://example.com/$role'),
    sizeBytes: bytes.length,
    sha256: sha256.convert(bytes).toString(),
    licence: 'test',
  );
  final talker = file('talker', [1, 2, 3]);
  final codec = file('codec', [4, 5]);
  final model = PublishedModel(
    id: 'test',
    title: 'Test',
    description: '',
    engine: 'qwen3-tts',
    sizeBytes: 5,
    voices: 1,
    isDefault: true,
    files: [talker, codec],
  );

  test('stopping during final publication records the file and reports cancellation', () async {
    final dir = await Directory.systemTemp.createTemp('ggtts-install-test-');
    addTearDown(() => dir.delete(recursive: true));
    final store = SharedModelInventoryStore(File('${dir.path}/inventory.json'));
    final singleFileModel = PublishedModel(
      id: 'single',
      title: 'Single',
      description: '',
      engine: 'qwen3-tts',
      sizeBytes: talker.sizeBytes,
      voices: 1,
      isDefault: true,
      files: [talker],
    );
    final destination = DelayedCommitDestination(
      Uri.parse('content://provider/document/talker'),
    );
    final cancellation = ModelTransferCancellation();
    final install = installSharedModel(
      store: store,
      inventory: SharedModelInventory.empty(),
      tree: tree,
      model: singleFileModel,
      cancellation: cancellation,
      destination: (_, _) async => destination,
      source: (_, _) async* {
        yield [1, 2, 3];
      },
    );
    final result = expectLater(install, throwsA(isA<ModelTransferCancelled>()));
    await destination.started.future;
    cancellation.cancel();
    destination.resume.complete();
    await result;
    expect(destination.committed, isTrue);
    expect(destination.aborted, isFalse);
    expect(
      (await store.load()).documentsFor(tree, singleFileModel),
      hasLength(1),
    );
  });

  test(
    'an interrupted installation resumes with only the missing file',
    () async {
      final dir = await Directory.systemTemp.createTemp('ggtts-install-test-');
      addTearDown(() => dir.delete(recursive: true));
      final store = SharedModelInventoryStore(
        File('${dir.path}/inventory.json'),
      );
      final destinations = <String, Destination>{};
      Future<ModelWriteTransaction> destination(
        Uri _,
        PublishedModelFile f,
      ) async => destinations[f.role] = Destination(
        Uri.parse('content://provider/document/${f.role}'),
      );
      Stream<List<int>> failingSource(
        PublishedModelFile f,
        ModelTransferCancellation _,
      ) async* {
        if (f.role == 'codec') throw const HttpException('offline');
        yield [1, 2, 3];
      }

      await expectLater(
        installSharedModel(
          store: store,
          inventory: SharedModelInventory.empty(),
          tree: tree,
          model: model,
          cancellation: ModelTransferCancellation(),
          source: failingSource,
          destination: destination,
        ),
        throwsA(isA<HttpException>()),
      );
      expect(destinations['talker']!.committed, isTrue);
      expect(destinations['codec']!.aborted, isTrue);
      final partial = await store.load();
      expect(partial.missingFilesFor(tree, model), [codec]);
      final requested = <String>[];
      final complete = await installSharedModel(
        store: store,
        inventory: partial,
        tree: tree,
        model: model,
        cancellation: ModelTransferCancellation(),
        destination: destination,
        source: (f, _) async* {
          requested.add(f.role);
          yield [4, 5];
        },
      );
      expect(requested, ['codec']);
      expect(complete.documentsFor(tree, model), hasLength(2));
      expect((await store.load()).documentsFor(tree, model), hasLength(2));
    },
  );

  test(
    'a synchronously failing source aborts its temporary document',
    () async {
      final dir = await Directory.systemTemp.createTemp('ggtts-install-test-');
      addTearDown(() => dir.delete(recursive: true));
      final destination = Destination(
        Uri.parse('content://provider/document/temp'),
      );
      await expectLater(
        installSharedModel(
          store: SharedModelInventoryStore(File('${dir.path}/inventory.json')),
          inventory: SharedModelInventory.empty(),
          tree: tree,
          model: model,
          cancellation: ModelTransferCancellation(),
          destination: (_, _) async => destination,
          source: (_, _) => throw StateError('source failed'),
        ),
        throwsStateError,
      );
      expect(destination.aborted, isTrue);
      expect(destination.committed, isFalse);
    },
  );

  test('a corrupt download is not recorded or published', () async {
    final dir = await Directory.systemTemp.createTemp('ggtts-install-test-');
    addTearDown(() => dir.delete(recursive: true));
    final store = SharedModelInventoryStore(File('${dir.path}/inventory.json'));
    final destination = Destination(
      Uri.parse('content://provider/document/temp'),
    );
    await expectLater(
      installSharedModel(
        store: store,
        inventory: SharedModelInventory.empty(),
        tree: tree,
        model: model,
        cancellation: ModelTransferCancellation(),
        destination: (_, _) async => destination,
        source: (_, _) async* {
          yield [9, 9, 9];
        },
      ),
      throwsFormatException,
    );
    expect(destination.aborted, isTrue);
    expect(destination.committed, isFalse);
    expect((await store.load()).missingFilesFor(tree, model), [talker, codec]);
  });

  test(
    'reuses verified private cache and falls back when it was changed',
    () async {
      final dir = await Directory.systemTemp.createTemp(
        'ggtts-cache-move-test-',
      );
      addTearDown(() => dir.delete(recursive: true));
      final cached = File(
        '${dir.path}/models/${talker.sha256}/${talker.filename}',
      );
      await cached.parent.create(recursive: true);
      await cached.writeAsBytes([1, 2, 3]);
      var networkRequests = 0;
      final source = preferCachedModelSource(
        dir,
        fallback: (_, _) async* {
          networkRequests++;
          yield [7];
        },
      );
      expect(
        await source(
          talker,
          ModelTransferCancellation(),
        ).expand((x) => x).toList(),
        [1, 2, 3],
      );
      expect(networkRequests, 0);
      await cached.writeAsBytes([3, 2, 1]);
      expect(
        await source(
          talker,
          ModelTransferCancellation(),
        ).expand((x) => x).toList(),
        [7],
      );
      expect(networkRequests, 1);
    },
  );
}
