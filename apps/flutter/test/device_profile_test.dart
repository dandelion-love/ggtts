import 'dart:io';
import 'dart:typed_data';

import 'package:crypto/crypto.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/device_profile.dart';
import 'package:ggtts_app/device_room.dart';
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
    List<String>? codecRuntimes,
  }) => PublishedModelFile(
    role: role,
    filename: '$role.gguf',
    url: Uri.parse('https://example.com/$role'),
    sizeBytes: bytes.length,
    sha256: sha256.convert(bytes).toString(),
    licence: 'test',
    optional: optional,
    codecRuntimes: codecRuntimes,
  );
  final talker = file('talker', [1, 2, 3]);
  final codec = file('codec', [4, 5]);
  final litert = file(
    'codec_litert',
    [6, 7, 8, 9],
    optional: true,
    codecRuntimes: ['litert-gpu'],
  );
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
      source: (f, _, {from = 0}) async* {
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

  test('the install and the offer read one plan, and the load narrows it', () {
    final files = [talker, codec, litert];
    List<PublishedModelFile> fetched(SharedInstallPlan plan, bool asked) =>
        files.where((f) => plan.fetches(f, asked: asked)).toList();
    List<PublishedModelFile> offered(SharedInstallPlan plan) =>
        files.where(plan.offers).toList();

    // The profile decides when the load can use the export.
    expect(fetched(SharedInstallPlan(gpu, {}), false), files);
    expect(offered(SharedInstallPlan(gpu, {})), [litert]);
    expect(fetched(SharedInstallPlan(cpu, {}), true), [talker, codec]);
    expect(offered(SharedInstallPlan(cpu, {})), isEmpty);

    // ggml chosen, or the user's own LiteRT file: never fetched nor offered,
    // whatever the profile says.
    for (final load in [
      {'codec_runtime': 'ggml'},
      {'codec_litert': '/sdcard/mine.tflite'},
    ]) {
      expect(fetched(SharedInstallPlan(gpu, load), true), [talker, codec]);
      expect(offered(SharedInstallPlan(gpu, load)), isEmpty);
    }

    // No profile (configure failed): only what the user asked for.
    expect(fetched(SharedInstallPlan(null, {}), false), [talker, codec]);
    expect(fetched(SharedInstallPlan(null, {}), true), files);
    expect(offered(SharedInstallPlan(null, {})), [litert]);
  });

  test(
    'optimize says what it fetched, that nothing was, or that it failed',
    () {
      expect(
        optimizeNote(gpu, ['codec_litert']),
        'Set up for android-gpu (auto); fetched codec_litert.',
      );
      expect(
        optimizeNote(cpu, []),
        'Set up for android-cpu (auto); nothing to fetch.',
      );
      expect(optimizeNote(null, []), contains('Could not set up'));
      final desktop = DeviceProfile.fromReport({
        ...report('desktop-cpu', []),
        'files': [
          {'role': 'talker', 'fetched': true},
          {'role': 'codec', 'fetched': false},
        ],
      })!;
      expect(desktop.fetched, ['talker']);
    },
  );

  /// One page load's shared-folder install, through the real installer with
  /// a stand-in folder: what it wrote and what it offers.
  Future<(ProfileInstall, List<String>)> page(
    DeviceProfile? profile, {
    Map load = const {},
    bool existing = false,
    bool fetchOptional = false,
    bool reconfigure = false,
    bool offline = false,
    SharedModelInventory? from,
    Future<int?> Function()? freeBytes,
  }) async {
    final dir = await Directory.systemTemp.createTemp('ggtts-page-test-');
    addTearDown(() => dir.delete(recursive: true));
    var inventory = from ?? SharedModelInventory.empty().prefer(tree);
    if (existing) {
      for (final f in [talker, codec]) {
        inventory = inventory.record(
          tree,
          model,
          f,
          Uri.parse('content://provider/document/${f.role}'),
        );
      }
    }
    final fetched = <String>[];
    final store = SharedModelInventoryStore(File('${dir.path}/inventory.json'));
    final done = await installForProfile(
      inventory: inventory,
      tree: tree,
      model: model,
      plan: SharedInstallPlan(profile, load),
      fetchOptional: fetchOptional,
      reconfigure: reconfigure,
      offline: offline,
      freeBytes: freeBytes,
      install: (wants) => installSharedModel(
        store: store,
        inventory: inventory,
        tree: tree,
        model: model,
        cancellation: ModelTransferCancellation(),
        wants: wants,
        destination: (_, f) async =>
            _Destination(Uri.parse('content://provider/document/${f.role}')),
        source: (f, _, {from = 0}) async* {
          fetched.add(f.role);
          yield switch (f.role) {
            'talker' => [1, 2, 3],
            'codec' => [4, 5],
            _ => [6, 7, 8, 9],
          };
        },
      ),
    );
    // What it says it wrote is what the folder received.
    expect([...done.written]..sort(), [...fetched]..sort());
    return (done, fetched);
  }

  test('a download larger than the folder\'s free space is refused with both '
      'figures, and fetches nothing', () async {
    // The CPU profile fetches the talker and the codec: 5 bytes.
    await expectLater(
      page(cpu, freeBytes: () async => 4),
      throwsA(
        isA<ModelStorageTooSmall>()
            .having((e) => e.neededBytes, 'needed', 5)
            .having((e) => e.freeBytes, 'free', 4),
      ),
    );
    // The GPU profile also fetches the export: 9 bytes, so 5 free is short.
    await expectLater(
      page(gpu, freeBytes: () async => 5),
      throwsA(
        isA<ModelStorageTooSmall>().having((e) => e.neededBytes, 'needed', 9),
      ),
    );
    // Exactly enough is enough.
    final (done, fetched) = await page(cpu, freeBytes: () async => 5);
    expect(fetched, ['talker', 'codec']);
    expect(done.storage, RoomCheck.passed);
  });

  test('free space the platform cannot state skips the check and says so, '
      'and the download goes on', () async {
    final (done, fetched) = await page(cpu, freeBytes: () async => null);
    expect(fetched, ['talker', 'codec']);
    expect(done.storage, RoomCheck.skipped);
  });

  test('free space is not asked when nothing is to be fetched', () async {
    var asked = 0;
    Future<int?> free() async {
      asked++;
      return 0;
    }

    var (done, fetched) = await page(cpu, existing: true, freeBytes: free);
    expect(fetched, isEmpty);
    expect(done.storage, RoomCheck.notNeeded);
    (done, fetched) = await page(cpu, offline: true, freeBytes: free);
    expect(done.needsDownload, isTrue);
    expect(asked, 0);
  });

  test(
    'a first install fetches the profile\'s files and offers nothing more',
    () async {
      var (done, fetched) = await page(gpu);
      expect(fetched, ['talker', 'codec', 'codec_litert']);
      expect(done.offerBytes, 0);
      (done, fetched) = await page(cpu);
      expect(fetched, ['talker', 'codec']);
      expect(done.offerBytes, 0);
    },
  );

  test(
    'a load on ggml never fetches or offers the export, even for android-gpu',
    () async {
      var (done, fetched) = await page(gpu, load: {'codec_runtime': 'ggml'});
      expect(fetched, ['talker', 'codec']);
      expect(done.offerBytes, 0);
      (done, fetched) = await page(
        gpu,
        load: {'codec_runtime': 'ggml'},
        existing: true,
        fetchOptional: true,
      );
      expect(fetched, isEmpty);
      expect(done.offerBytes, 0);
    },
  );

  test(
    'with no profile, only the offer\'s button fetches the export',
    () async {
      var (done, fetched) = await page(null);
      expect(fetched, ['talker', 'codec']);
      expect(done.offerBytes, 4);
      // Optimize whose configure failed: nothing optional.
      (done, fetched) = await page(
        null,
        existing: true,
        fetchOptional: true,
        reconfigure: true,
      );
      expect(fetched, isEmpty);
      expect(done.offerBytes, 4);
      // The offer's button.
      (done, fetched) = await page(null, existing: true, fetchOptional: true);
      expect(fetched, ['codec_litert']);
      expect(done.offerBytes, 0);
    },
  );

  test('Optimize on an install without the export fetches it once', () async {
    final (first, fetched) = await page(
      gpu,
      existing: true,
      fetchOptional: true,
      reconfigure: true,
    );
    expect(fetched, ['codec_litert']);
    expect(first.offerBytes, 0);
    final (again, refetched) = await page(
      gpu,
      fetchOptional: true,
      reconfigure: true,
      from: first.inventory,
    );
    expect(refetched, isEmpty);
    expect(again.written, isEmpty);
  });

  test('offline with files missing fetches nothing and says so', () async {
    final (done, fetched) = await page(gpu, offline: true);
    expect(done.needsDownload, isTrue);
    expect(fetched, isEmpty);
  });
}
