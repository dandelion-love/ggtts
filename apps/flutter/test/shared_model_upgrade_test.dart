import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/android_shared_model_storage.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/shared_model_binding.dart';
import 'package:ggtts_app/shared_model_inventory.dart';

class TestLease implements SharedModelLeaseHandle {
  TestLease(this.pins);
  @override
  final Map<String, SharedModelPin> pins;
  @override
  final paths = <String, String>{
    'model': '/proc/self/fd/21',
    'codec_litert': '/proc/self/fd/22',
  };
  @override
  Future<void> release() async {
    released = true;
  }

  bool released = false;
}

void main() {
  const oldDigest =
      'ad3573703b3985831b7b0153450296af0aebd7038b09bd309370b98e1312b2d4';
  const newDigest =
      '93c15b08ce9d5e2ceb4e758bf99415c5e79a5742160cd95b3dcb873df5e82fd4';
  final tree = Uri.parse('content://provider/tree/models');
  final talker = PublishedModelFile(
    role: 'talker',
    filename: 'model',
    url: Uri.https('example.com', '/model'),
    sizeBytes: 10,
    sha256: 'a' * 64,
    licence: 'test',
  );
  PublishedModelFile codec(String digest, int size) => PublishedModelFile(
    role: 'codec_litert',
    filename: 'decoder',
    url: Uri.https('example.com', '/decoder'),
    sizeBytes: size,
    sha256: digest,
    licence: 'test',
    optional: true,
    codecRuntimes: const ['auto', 'litert-gpu'],
  );
  PublishedModel model(PublishedModelFile f) => PublishedModel(
    id: 'release',
    title: 'Release',
    description: '',
    engine: 'qwen3-tts',
    sizeBytes: 10,
    voices: 1,
    defaultSpeaker: 'test',
    isDefault: true,
    files: [talker, f],
  );
  test('a verified previous GPU decoder remains usable and the update remains offered', () async {
    final old = codec(oldDigest, 232413728);
    final next = codec(newDigest, 228517136);
    final inv = SharedModelInventory.empty()
        .record(
          tree,
          model(old),
          talker,
          Uri.parse('content://provider/document/model'),
        )
        .record(
          tree,
          model(old),
          old,
          Uri.parse('content://provider/document/old'),
        );
    final documents = inv.documentsFor(tree, model(next))!;
    expect(documents.map((e) => e.role), ['model', 'codec_litert']);
    expect(documents.last.pin.sha256, oldDigest);
    expect(inv.missingFilesFor(tree, model(next)), [next]);
    expect(
      inv
          .documentsFor(tree, model(next), load: {'codec_runtime': 'ggml'})!
          .map((e) => e.role),
      ['model'],
    );
    final lease = TestLease({
      'model': SharedModelPin(10, 'a' * 64),
      'codec_litert': const SharedModelPin(232413728, oldDigest),
    });
    Future<void> Function()? release;
    final bound = await bindSharedModelLease(
      model: model(next),
      lease: lease,
      document: {'load': {}},
      adopt: (callback) => release = callback,
    );
    await release!();
    expect(lease.released, isTrue);
    expect((bound['load'] as Map)['codec_litert'], '/proc/self/fd/22');
    final wrongSize = TestLease({
      'model': SharedModelPin(10, 'a' * 64),
      'codec_litert': const SharedModelPin(232413729, oldDigest),
    });
    await expectLater(
      bindSharedModelLease(
        model: model(next),
        lease: wrongSize,
        document: {'load': {}},
        adopt: (_) {},
      ),
      throwsStateError,
    );
    final wrongDigest = TestLease({
      'model': SharedModelPin(10, 'a' * 64),
      'codec_litert': SharedModelPin(232413728, 'f' * 64),
    });
    await expectLater(
      bindSharedModelLease(
        model: model(next),
        lease: wrongDigest,
        document: {'load': {}},
        adopt: (_) {},
      ),
      throwsStateError,
    );
    expect(wrongDigest.released, isTrue);
    final unknown = codec('f' * 64, 232413728);
    final badInventory = SharedModelInventory.empty()
        .record(
          tree,
          model(unknown),
          talker,
          Uri.parse('content://provider/document/model'),
        )
        .record(
          tree,
          model(unknown),
          unknown,
          Uri.parse('content://provider/document/unknown'),
        );
    expect(badInventory.documentsFor(tree, model(next))!.map((e) => e.role), [
      'model',
    ]);
  });
}
