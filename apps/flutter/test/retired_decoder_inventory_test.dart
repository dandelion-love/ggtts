import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/retired_decoder_cleanup.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/shared_model_inventory.dart';

void main() {
  final tree = Uri.parse('content://provider/tree/models');
  final oldUri = Uri.parse('content://provider/tree/models/document/old');
  final newUri = Uri.parse('content://provider/tree/models/document/new');
  PublishedModelFile file(String digest, int size) => PublishedModelFile(
    role: 'codec_litert',
    filename: 'decoder.tflite',
    url: Uri.parse('https://example.com/decoder'),
    sizeBytes: size,
    sha256: digest,
    licence: 'test',
    optional: true,
  );
  final old = file(
    'ad3573703b3985831b7b0153450296af0aebd7038b09bd309370b98e1312b2d4',
    232413728,
  );
  final replacement = file(
    '93c15b08ce9d5e2ceb4e758bf99415c5e79a5742160cd95b3dcb873df5e82fd4',
    228517136,
  );
  PublishedModel model(String id, PublishedModelFile decoder) => PublishedModel(
    id: id,
    title: id,
    description: '',
    engine: 'qwen3-tts',
    sizeBytes: 1,
    voices: 1,
    isDefault: true,
    files: [decoder],
  );
  test('retirement survives restart and protects manual references', () {
    var inventory = SharedModelInventory.empty().record(
      tree,
      model('m', old),
      old,
      oldUri,
    );
    expect(inventory.retiredForCleanup(tree, 'm', replacement, {}), isEmpty);
    inventory = inventory.record(
      tree,
      model('m', replacement),
      replacement,
      newUri,
    );
    inventory = SharedModelInventory.fromJson(inventory.toJson());
    final recovered = inventory.restoreRetired(tree, 'm', replacement);
    final recoveredJson = recovered.toJson();
    final installs = recoveredJson['installs'] as List;
    final files = (installs.single as Map)['files'] as List;
    expect((files.single as Map)['uri'], oldUri.toString());
    expect(recovered.retiredForCleanup(tree, 'm', replacement, {}), isEmpty);
    expect(
      inventory.retiredForCleanup(tree, 'm', replacement, {oldUri}),
      isEmpty,
    );
    expect(
      inventory.retiredForCleanup(tree, 'm', replacement, {}).single.uri,
      oldUri,
    );
    inventory = SharedModelInventory.fromJson(inventory.toJson());
    expect(
      inventory.retiredForCleanup(tree, 'm', replacement, {}),
      hasLength(1),
    );
    inventory = inventory.forgetRetired(tree, oldUri);
    expect(inventory.retiredForCleanup(tree, 'm', replacement, {}), isEmpty);
  });
  test('shared installations and unknown old pins are never eligible', () {
    var inventory = SharedModelInventory.empty()
        .record(tree, model('m', old), old, oldUri)
        .record(tree, model('other', old), old, oldUri)
        .record(tree, model('m', replacement), replacement, newUri);
    expect(inventory.retiredForCleanup(tree, 'm', replacement, {}), isEmpty);
    final unknown = file('b' * 64, 42);
    inventory = SharedModelInventory.empty()
        .record(tree, model('m', unknown), unknown, oldUri)
        .record(tree, model('m', replacement), replacement, newUri);
    expect(inventory.retiredForCleanup(tree, 'm', replacement, {}), isEmpty);
  });
  test('a failed delete remains retryable after restart', () async {
    final dir = await Directory.systemTemp.createTemp('retired-decoder-');
    addTearDown(() => dir.delete(recursive: true));
    final store = SharedModelInventoryStore(File('${dir.path}/inventory.json'));
    final inventory = SharedModelInventory.empty()
        .record(tree, model('m', old), old, oldUri)
        .record(tree, model('m', replacement), replacement, newUri);
    await store.save(inventory);
    Future<void> run(Future<bool> Function(RetiredDecoder) remove) =>
        cleanupRetiredDecoder(
          store: store,
          tree: tree,
          model: 'm',
          replacement: replacement,
          protected: {},
          remove: remove,
        );
    await run((_) async => false);
    expect(
      (await store.load()).retiredForCleanup(tree, 'm', replacement, {}),
      hasLength(1),
    );
    await run((_) async => throw StateError('provider unavailable'));
    expect(
      (await store.load()).retiredForCleanup(tree, 'm', replacement, {}),
      hasLength(1),
    );
    await run((candidate) async {
      expect(candidate.uri, oldUri);
      return true;
    });
    expect(
      (await store.load()).retiredForCleanup(tree, 'm', replacement, {}),
      isEmpty,
    );
  });
  test('a manual decoder override never authorizes retirement', () {
    const path = '/proc/self/fd/42';
    final paths = {'codec_litert': path};
    final pins = {'codec_litert': replacement.sha256};
    expect(
      replacementDecoderIsEffective(
        {
          'load': {'codec_litert': path},
        },
        paths,
        pins,
        replacement.sha256,
      ),
      isTrue,
    );
    expect(
      replacementDecoderIsEffective(
        {
          'load': {'codec_litert': '/data/user/0/manual.tflite'},
        },
        paths,
        pins,
        replacement.sha256,
      ),
      isFalse,
    );
    expect(
      replacementDecoderIsEffective(
        {
          'load': {'codec_litert': path},
        },
        paths,
        pins,
        'other',
      ),
      isFalse,
    );
    expect(
      replacementDecoderIsEffective(
        {'load': {}},
        paths,
        pins,
        replacement.sha256,
      ),
      isFalse,
    );
  });
  test('only an unopenable replacement rolls back to the previous decoder', () {
    expect(DecoderPrepareEnd.values.where(restoresPreviousDecoder), [
      DecoderPrepareEnd.replacementUnavailable,
    ]);
  });
  test(
    'a stop, a failure or a non-GPU load keeps the replacement tracked',
    () async {
      final dir = await Directory.systemTemp.createTemp('retired-settle-');
      addTearDown(() => dir.delete(recursive: true));
      final store = SharedModelInventoryStore(
        File('${dir.path}/inventory.json'),
      );
      for (final end in [
        DecoderPrepareEnd.stopped,
        DecoderPrepareEnd.failed,
        DecoderPrepareEnd.loadedElsewhere,
        DecoderPrepareEnd.loadedOnGpu,
      ]) {
        await store.save(
          SharedModelInventory.empty()
              .record(tree, model('m', old), old, oldUri)
              .record(tree, model('m', replacement), replacement, newUri),
        );
        await settleReplacementDecoder(
          store: store,
          tree: tree,
          model: 'm',
          replacement: replacement,
          end: end,
        );
        final after = SharedModelInventory.fromJson(
          (await store.load()).toJson(),
        );
        final files =
            ((after.toJson()['installs'] as List).single as Map)['files']
                as List;
        expect((files.single as Map)['uri'], newUri.toString(), reason: '$end');
        // Nothing is offered for download again.
        expect(
          after.missingFilesFor(tree, model('m', replacement)),
          isEmpty,
          reason: '$end',
        );
        // The previous decoder stays recorded for a later GPU load to remove.
        expect(
          after.retiredForCleanup(tree, 'm', replacement, {}).single.uri,
          oldUri,
          reason: '$end',
        );
      }
    },
  );
  test('an unopenable replacement restores the previous record', () async {
    final dir = await Directory.systemTemp.createTemp('retired-restore-');
    addTearDown(() => dir.delete(recursive: true));
    final store = SharedModelInventoryStore(File('${dir.path}/inventory.json'));
    await store.save(
      SharedModelInventory.empty()
          .record(tree, model('m', old), old, oldUri)
          .record(tree, model('m', replacement), replacement, newUri),
    );
    await settleReplacementDecoder(
      store: store,
      tree: tree,
      model: 'm',
      replacement: replacement,
      end: DecoderPrepareEnd.replacementUnavailable,
    );
    final files =
        (((await store.load()).toJson()['installs'] as List).single
                as Map)['files']
            as List;
    expect((files.single as Map)['uri'], oldUri.toString());
  });
}
