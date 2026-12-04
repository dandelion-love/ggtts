import 'dart:io';
import 'dart:typed_data';

import 'package:crypto/crypto.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/device_profile.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/shared_model_install.dart';
import 'package:ggtts_app/shared_model_inventory.dart';
import 'package:ggtts_app/verified_model_transfer.dart';

class _Destination implements ModelWriteTransaction {
  _Destination(this.uri);
  final Uri uri;
  @override
  Future<void> write(Uint8List data) async {}
  @override
  Future<Uri> commit() async => uri;
  @override
  Future<void> abort() async {}
}

/// A configure report (`ggtts-profile/1`) as ggtts_configure returns it.
Map<String, Object?> report(String profile, List<String> roles) => {
  'format': 'ggtts-profile/1',
  'profile': profile,
  'picked_by': 'auto',
  'settings': {'load.threads': '4'},
  'facts': {'android': true},
  'files': [
    for (final role in roles)
      {'role': role, 'file': '$role.gguf', 'present': false, 'fetched': false},
  ],
};

void main() {
  final tree = Uri.parse('content://provider/tree/models');
  PublishedModelFile file(
    String role,
    List<int> bytes, {
    bool optional = false,
  }) => PublishedModelFile(
    role: role,
    filename: '$role.gguf',
    url: Uri.parse('https://example.com/$role'),
    sizeBytes: bytes.length,
    sha256: sha256.convert(bytes).toString(),
    licence: 'test',
    optional: optional,
  );
  final talker = file('talker', [1, 2, 3]);
  final codec = file('codec', [4, 5]);
  final litert = file('codec_litert', [6, 7, 8, 9], optional: true);
  final model = PublishedModel(
    id: 'test',
    title: 'Test',
    description: '',
    engine: 'qwen3-tts',
    sizeBytes: 5,
    voices: 1,
    isDefault: true,
    files: [talker, codec, litert],
  );
  final gpu = DeviceProfile.fromReport(
    report('android-gpu', ['talker', 'codec', 'codec_litert']),
  )!;
  final cpu = DeviceProfile.fromReport(
    report('android-cpu', ['talker', 'codec']),
  )!;

  test('a configure report reads as its profile and file roles', () {
    expect(gpu.name, 'android-gpu');
    expect(gpu.summary, 'android-gpu (auto)');
    expect(gpu.roles, {'talker', 'codec', 'codec_litert'});
    expect(DeviceProfile.fromReport({'format': 'other'}), isNull);
    expect(DeviceProfile.fromReport(null), isNull);
    expect(
      DeviceProfile.fromReport({...report('x', []), 'files': 'nope'}),
      isNull,
    );
  });

  test(
    'a profile wants every required file and only the optional files it names',
    () {
      expect([talker, codec, litert].where(gpu.wants), [talker, codec, litert]);
      expect([talker, codec, litert].where(cpu.wants), [talker, codec]);
      expect(gpu.installBytes(model), 5 + 4);
      expect(cpu.installBytes(model), 5);
    },
  );

  Future<List<String>> install(DeviceProfile profile) async {
    final dir = await Directory.systemTemp.createTemp('ggtts-profile-test-');
    addTearDown(() => dir.delete(recursive: true));
    final fetched = <String>[];
    final inventory = await installSharedModel(
      store: SharedModelInventoryStore(File('${dir.path}/inventory.json')),
      inventory: SharedModelInventory.empty(),
      tree: tree,
      model: model,
      cancellation: ModelTransferCancellation(),
      wants: profile.wants,
      destination: (_, f) async =>
          _Destination(Uri.parse('content://provider/document/${f.role}')),
      source: (f, _) async* {
        fetched.add(f.role);
        yield switch (f.role) {
          'talker' => [1, 2, 3],
          'codec' => [4, 5],
          _ => [6, 7, 8, 9],
        };
      },
    );
    // Either install loads: the export is optional.
    expect(inventory.documentsFor(tree, model), isNotNull);
    return fetched;
  }

  test(
    'a fresh install fetches exactly the files of the profile it picked',
    () async {
      expect(await install(gpu), ['talker', 'codec', 'codec_litert']);
      expect(await install(cpu), ['talker', 'codec']);
    },
  );
}
