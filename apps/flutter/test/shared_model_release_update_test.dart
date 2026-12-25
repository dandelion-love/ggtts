import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/shared_model_inventory.dart';
import 'package:ggtts_app/shared_model_install.dart';
import 'package:ggtts_app/device_profile.dart';

// The shared folder's record when a name moves to a newer release (#1428), with
// the pins of the two releases.

const _name = 'hk-cantonese-1.7b', _olderName = 'hk-cantonese-1.7b-v0.0.5';
const _repo = 'https://huggingface.co/jmtl/hk-cantonese-cc0-qwen3-tts-GGUF';

PublishedModelFile _file(
  String role,
  String filename,
  int size,
  String digest,
) => PublishedModelFile(
  role: role,
  filename: filename,
  url: Uri.parse('$_repo/resolve/main/$filename'),
  sizeBytes: size,
  sha256: digest,
  licence: 'Apache-2.0',
  optional: role == 'codec_litert',
);

final _talker6 = _file(
  'talker',
  'qwen-talker-hk-cantonese-cc0-v0.0.6-q4_0.gguf',
  1298869504,
  '132d0566167ce5b2a9ac8244e41d86417010f2b078645e8b9499a25abbd6b011',
);
final _talker5 = _file(
  'talker',
  'qwen-talker-hk-cantonese-cc0-v0.0.5-q4_0.gguf',
  1298869472,
  '90ab4088135cd5337aaffee4addcde5437b33bcdc3d542cda225d4908c4b762f',
);
final _codec = _file(
  'codec',
  'qwen-tokenizer-12hz-q8_0.gguf',
  291150624,
  '7771c653aea5d26cdbf461cf00279b78e6c97af5f313da3a8cb3d2b61b837824',
);
final _export = _file(
  'codec_litert',
  'qwen-codec-12hz-litert-b16-fp16-gpufix1.tflite',
  228517136,
  '93c15b08ce9d5e2ceb4e758bf99415c5e79a5742160cd95b3dcb873df5e82fd4',
);

// The decoder of an earlier app, which still works.
const _legacySize = 232413728;
const _legacyDigest =
    'ad3573703b3985831b7b0153450296af0aebd7038b09bd309370b98e1312b2d4';

PublishedModel _release(
  String id,
  PublishedModelFile talker, {
  ReleaseUpdate? updates,
}) => PublishedModel(
  id: id,
  title: id,
  description: '',
  engine: 'qwen3-tts',
  sizeBytes: talker.sizeBytes + _codec.sizeBytes,
  voices: 2,
  isDefault: id == _name,
  files: [talker, _codec, _export],
  updates: updates,
);

final _newer = _release(
  _name,
  _talker6,
  updates: const ReleaseUpdate(
    id: _olderName,
    adds: 'Mandarin',
    sizeBytes: 1298869504,
  ),
);
final _older = _release(_olderName, _talker5);
final _models = [_newer, _older];

final _tree = Uri.parse('content://provider/tree/models');
final _otherTree = Uri.parse('content://provider/tree/other');

Map<String, Object?> _entry(PublishedModelFile file) => {
  'role': file.role,
  // The folder's own name for the document, which is not always the release's.
  'uri': 'content://provider/document/${file.role}%20(1)',
  'size_bytes': file.sizeBytes,
  'sha256': file.sha256,
};

/// The record as the app before the update wrote it, for an install that took
/// the decoder of an earlier app with it.
SharedModelInventory _recorded(
  List<Map<String, Object?>> files, {
  String model = _name,
  List<Object?> others = const [],
}) => SharedModelInventory.fromJson({
  'format': 'ggtts-shared-models/1',
  'preferred_tree': '$_tree',
  'retired_decoders': [
    {
      'tree': '$_tree',
      'model': model,
      'uri': 'content://provider/document/retired',
      'size_bytes': _legacySize,
      'sha256': _legacyDigest,
      'replacement': _export.sha256,
    },
  ],
  'installs': [
    {'tree': '$_tree', 'model': model, 'files': files},
    ...others,
  ],
});

/// A phone whose profile decodes with the codec's export.
final _profile = DeviceProfile.fromReport({
  'format': 'ggtts-profile/1',
  'profile': 'android-gpu',
  'files': [
    {'role': 'talker'},
    {'role': 'codec'},
    {'role': 'codec_litert'},
  ],
});

/// The files an install of [model] asks the network for, and the bytes the
/// faster-decoder offer then shows.
Future<(List<String>, int)> _fetched(
  SharedModelInventory inventory,
  PublishedModel model, {
  bool update = true,
}) async {
  final fetched = <String>[];
  final done = await installForProfile(
    inventory: inventory,
    tree: _tree,
    model: model,
    plan: SharedInstallPlan(_profile, const {}, update: update),
    fetchOptional: false,
    reconfigure: false,
    offline: false,
    install: (wants) async {
      fetched.addAll([
        for (final file in inventory.missingFilesFor(_tree, model))
          if (wants(file)) file.filename,
      ]);
      return inventory;
    },
  );
  return (fetched, done.offerBytes);
}

void main() {
  test(
    'the older files get their own name, with the decoder kept for them',
    () {
      final before = _recorded([
        _entry(_talker5),
        _entry(_codec),
        _entry(_export),
      ]);
      expect(before.documentsFor(_tree, _newer), isNull);
      final after = before.settleReleases(_models);
      expect(after.documentsFor(_tree, _newer), isNull);
      expect(after.documentsFor(_tree, _older)!.map((file) => file.pin), [
        _talker5,
        _codec,
        _export,
      ]);
      expect(after.preferredTree, _tree);
      expect(
        after
            .retiredForCleanup(_tree, _olderName, _export, {})
            .single
            .uri
            .toString(),
        'content://provider/document/retired',
      );
      expect(after.retiredForCleanup(_tree, _name, _export, {}), isEmpty);
      // Once, and in a form the store reads back.
      expect(identical(after.settleReleases(_models), after), isTrue);
      expect(
        SharedModelInventory.fromJson(after.toJson()).toJson(),
        after.toJson(),
      );
    },
  );

  test('what is already right, or not known, stays where it is', () {
    for (final files in [
      [_entry(_talker6), _entry(_codec)],
      [_entry(_codec)],
      [
        {..._entry(_talker5), 'sha256': 'a' * 64},
        _entry(_codec),
      ],
    ]) {
      final before = _recorded(files);
      expect(identical(before.settleReleases(_models), before), isTrue);
    }
    // A catalogue from before the update knows of no older release.
    final before = _recorded([_entry(_talker5), _entry(_codec)]);
    expect(
      identical(before.settleReleases([_release(_name, _talker5)]), before),
      isTrue,
    );
  });

  test('another folder keeps its own record, and two records become one', () {
    final after = _recorded(
      [_entry(_talker5), _entry(_codec)],
      others: [
        {
          'tree': '$_otherTree',
          'model': _name,
          'files': [_entry(_talker6), _entry(_codec)],
        },
        {
          'tree': '$_tree',
          'model': _olderName,
          'files': [_entry(_export)],
        },
      ],
    ).settleReleases(_models);
    expect(after.documentsFor(_otherTree, _newer), hasLength(2));
    expect(after.documentsFor(_tree, _older), hasLength(3));
  });

  test('an update downloads the talker and nothing else', () async {
    final before = _recorded([
      _entry(_talker5),
      _entry(_codec),
      _entry(_export),
    ]).settleReleases(_models);
    final after = before.shareFiles(_tree, _newer, _older);
    expect(after.missingFilesFor(_tree, _newer), [_talker6]);
    final (fetched, _) = await _fetched(after, _newer);
    expect(fetched, ['qwen-talker-hk-cantonese-cc0-v0.0.6-q4_0.gguf']);
    // Its bytes are all that is added.
    expect(_newer.updates!.sizeBytes, _talker6.sizeBytes);
    // The older release is as it was, and going back downloads nothing.
    expect(after.documentsFor(_tree, _older), hasLength(3));
    final done = after.record(
      _tree,
      _newer,
      _talker6,
      Uri.parse('content://provider/document/new'),
    );
    expect(done.documentsFor(_tree, _newer), hasLength(3));
    expect(identical(done.shareFiles(_tree, _newer, _older), done), isTrue);
  });

  test('an update does not add the decoder a phone does without', () async {
    final before = _recorded([_entry(_talker5), _entry(_codec)])
        .settleReleases(_models)
        .shareFiles(_tree, _newer, _older);
    final (fetched, offered) = await _fetched(before, _newer);
    expect(fetched, [_talker6.filename]);
    expect(offered, _export.sizeBytes);
    // An install that is no update has the profile's files, as before.
    final (all, _) = await _fetched(before, _newer, update: false);
    expect(all, [_talker6.filename, _export.filename]);
  });

  test('an update keeps a decoder of an earlier app that still works', () {
    final before = _recorded([
      _entry(_talker5),
      _entry(_codec),
      {..._entry(_export), 'size_bytes': _legacySize, 'sha256': _legacyDigest},
    ]).settleReleases(_models);
    final done = before
        .shareFiles(_tree, _newer, _older)
        .record(
          _tree,
          _newer,
          _talker6,
          Uri.parse('content://provider/document/new'),
        );
    final decoder = done
        .documentsFor(_tree, _newer)!
        .singleWhere((file) => file.role == 'codec_litert');
    expect(decoder.pin.sha256, _legacyDigest);
    // Replacing it for one release does not delete it under the other.
    final replaced = done.record(
      _tree,
      _newer,
      _export,
      Uri.parse('content://provider/document/replacement'),
    );
    expect(replaced.retiredForCleanup(_tree, _name, _export, {}), isEmpty);
  });
}
