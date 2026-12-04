import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/shared_model_inventory.dart';

void main() {
  final tree = Uri.parse('content://provider/tree/models');
  final otherTree = Uri.parse('content://provider/tree/other');
  final talker = PublishedModelFile(
    role: 'talker',
    filename: 'model.gguf',
    url: Uri.parse('https://example.com/model'),
    sizeBytes: 10,
    sha256: 'a' * 64,
    licence: 'test',
  );
  final codec = PublishedModelFile(
    role: 'codec',
    filename: 'codec.gguf',
    url: Uri.parse('https://example.com/codec'),
    sizeBytes: 5,
    sha256: 'b' * 64,
    licence: 'test',
  );
  PublishedModel model(List<PublishedModelFile> files) => PublishedModel(
    id: 'test-model',
    title: 'Test',
    description: '',
    engine: 'qwen3-tts',
    sizeBytes: 15,
    voices: 1,
    isDefault: true,
    files: files,
  );
  final release = model([talker, codec]);
  Uri doc(String name) => Uri.parse('content://provider/document/$name');

  test('partial installation survives restart and becomes ready only when complete', () async {
    final dir = await Directory.systemTemp.createTemp('ggtts-inventory-test-');
    addTearDown(() => dir.delete(recursive: true));
    final store = SharedModelInventoryStore(File('${dir.path}/inventory.json'));
    var inventory = (await store.load())
        .prefer(tree)
        .record(tree, release, talker, doc('model'));
    await store.save(inventory);
    inventory = await store.load();
    expect(inventory.preferredTree, tree);
    expect(inventory.documentsFor(tree, release), isNull);
    expect(inventory.missingFilesFor(tree, release), [codec]);
    inventory = inventory.record(tree, release, codec, doc('codec'));
    await store.save(inventory);
    final ready = (await store.load()).documentsFor(tree, release)!;
    expect(ready.map((f) => f.role), ['model', 'codec']);
    expect(ready.map((f) => f.uri), [doc('model'), doc('codec')]);
    expect(await store.file.readAsString(), isNot(contains('/proc/self/fd/')));
  });

  test(
    'changed catalog pins and a different folder cannot reuse old files',
    () {
      var inventory = SharedModelInventory.empty()
          .record(tree, release, talker, doc('model'))
          .record(tree, release, codec, doc('codec'));
      inventory = inventory.prefer(otherTree);
      expect(inventory.documentsFor(tree, release), isNotNull);
      expect(inventory.documentsFor(otherTree, release), isNull);
      final changed = PublishedModelFile(
        role: 'codec',
        filename: 'codec.gguf',
        url: codec.url,
        sizeBytes: codec.sizeBytes,
        sha256: 'c' * 64,
        licence: 'test',
      );
      expect(inventory.documentsFor(tree, model([talker, changed])), isNull);
      expect(inventory.missingFilesFor(tree, model([talker, changed])), [
        changed,
      ]);
      final forgotten = inventory.forget(tree, release.id);
      expect(forgotten.missingFilesFor(tree, release), [talker, codec]);
      expect(inventory.documentsFor(tree, release), isNotNull);
      expect(
        () => inventory.record(
          tree,
          release,
          codec,
          Uri.parse('content://other/document/x'),
        ),
        throwsFormatException,
      );
    },
  );

  test('corrupt inventory is reported and left untouched', () async {
    final dir = await Directory.systemTemp.createTemp('ggtts-inventory-test-');
    addTearDown(() => dir.delete(recursive: true));
    final file = File('${dir.path}/inventory.json');
    await file.writeAsString('{invalid');
    await expectLater(
      SharedModelInventoryStore(file).load(),
      throwsFormatException,
    );
    expect(await file.readAsString(), '{invalid');
  });
}
