/// A phone and a desktop that had the app before a model's name moved to a
/// newer release (#1428): the files on them, what the app before the update
/// had stored, and stand-ins for the engine and for Android's channels.
library;

import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';
import 'dart:ui' show Locale;

import 'package:crypto/crypto.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/verified_model_transfer.dart';
import 'package:ggtts_app/offline_book_export.dart';
import 'package:ggtts_app/pinned_voices.dart';
import 'package:ggtts_app/settings_store.dart';
import 'package:ggtts_app/shared_model_inventory.dart';
import 'package:ggtts_app/system_engine.dart';

import '../read_control_integration_test.dart' show Harness;
import 'model_languages.dart';
import 'reader_language.dart' show modelStatement;

/// The name that moved, and the older release's own name.
const plain = 'hk-cantonese-1.7b', older = 'hk-cantonese-1.7b-v0.0.5';

/// A small file in a release's place, with its own size and hash.
class StandIn {
  StandIn(this.role, this.filename, {this.optional = false})
    : bytes = utf8.encode('$filename:${'.' * filename.length}');
  final String role, filename;
  final bool optional;
  final List<int> bytes;
  late final String digest = sha256.convert(bytes).toString();
}

final talker5 = StandIn('talker', 'qwen-talker-v0.0.5-q4_0.gguf');
final talker6 = StandIn('talker', 'qwen-talker-v0.0.6-q4_0.gguf');
final talker5q8 = StandIn('talker', 'qwen-talker-v0.0.5-q8_0.gguf');
final talker6q8 = StandIn('talker', 'qwen-talker-v0.0.6-q8_0.gguf');
final talkerSmall = StandIn('talker', 'qwen-talker-0.6B-q8_0.gguf');
final codec = StandIn('codec', 'qwen-tokenizer-12hz-q8_0.gguf');
final export = StandIn(
  'codec_litert',
  'qwen-codec-12hz-litert.tflite',
  optional: true,
);

Map<String, Object?> _entry(
  String id,
  String title,
  List<StandIn> files,
  Map<String, Object?> languages, {
  String description = '',
  Map<String, Object?>? edition,
  Map<String, Object?>? updates,
}) => {
  'id': id,
  'title': title,
  'description': description,
  'edition': ?edition,
  'engine': 'qwen3-tts',
  'size_bytes': files
      .where((file) => !file.optional)
      .fold<int>(0, (sum, file) => sum + file.bytes.length),
  'voices': 2,
  'default': id == plain,
  'requires_voice': false,
  'default_speaker': 'hk_voice_343',
  ...languages,
  'updates': ?updates,
  'files': [
    for (final file in files)
      {
        'role': file.role,
        'filename': file.filename,
        'url': 'https://example.com/${file.filename}',
        'size_bytes': file.bytes.length,
        'sha256': file.digest,
        'licence': 'Apache-2.0',
        if (file.optional) 'optional': true,
      },
  ],
};

/// The catalogue of a library that has the newer releases. [android] adds the
/// codec's LiteRT export, as Android's library does.
List<PublishedModel> updatedCatalog({bool android = false}) {
  List<StandIn> files(StandIn talker) => [talker, codec, if (android) export];
  Map<String, Object?> edition(int bits, {bool old = false}) => {
    'family': 'Qwen3-TTS 1.7B',
    'version': old ? 'v0.0.5' : 'v0.0.6',
    'bits': bits,
    'listed_languages': [
      if (!old) ...['yue', 'cmn', 'en', 'ko', 'de', 'fr', 'ru', 'es'],
      if (!old && bits == 8) ...['ja', 'pt', 'it'],
    ],
  };
  Map<String, Object?> newer(String id, StandIn talker) => {
    'id': id,
    'adds': 'Mandarin',
    'files': [talker.filename],
    'size_bytes': talker.bytes.length,
  };
  return parseModelCatalog({
    'format': 'ggtts-model-catalog/1',
    'models': [
      _entry(
        plain,
        'Cantonese 1.7B',
        files(talker6),
        releasedWithMandarin,
        description: 'Recommended',
        edition: edition(4),
        updates: newer(older, talker6),
      ),
      _entry(
        '$plain-q8',
        'Cantonese 1.7B (8-bit)',
        files(talker6q8),
        releasedWithMandarin,
        edition: edition(8),
        updates: newer('$older-q8', talker6q8),
      ),
      _entry(
        older,
        'Cantonese 1.7B v0.0.5',
        files(talker5),
        released,
        edition: edition(4, old: true),
      ),
      _entry(
        '$older-q8',
        'Cantonese 1.7B v0.0.5 (8-bit)',
        files(talker5q8),
        released,
        edition: edition(8, old: true),
      ),
      _entry(
        'hk-cantonese-0.6b',
        'Cantonese 0.6B',
        files(talkerSmall),
        released,
      ),
    ],
  });
}

/// The catalogue of the app before the update: the name means the older files.
List<PublishedModel> earlierCatalog({bool android = false}) =>
    parseModelCatalog({
      'format': 'ggtts-model-catalog/1',
      'models': [
        for (final (id, talker) in [
          (plain, talker5),
          ('$plain-q8', talker5q8),
          ('hk-cantonese-0.6b', talkerSmall),
        ])
          _entry(id, id, [talker, codec, if (android) export], released),
      ],
    });

/// What the engine states about the model whose talker is [file].
Map<String, Object?> _loaded(StandIn file) => modelStatement(
  {
    ...speaking(
      identical(file, talker6) || identical(file, talker6q8)
          ? releasedWithMandarin
          : released,
    ),
    'steering': true,
  },
  optionsSchema([
    'read_language', 'max_read_s', 'seed_salt', //
    'steer', 'steer_scale', 'steer_layers',
  ]),
);

/// Files the app keeps between two starts, and the reader's settings.
abstract class _Device {
  _Device() : home = Directory.systemTemp.createTempSync('ggtts-updated-') {
    // A failed test leaves its reader open, and the next would wait for it.
    ResidentWorkerClient.resetFenceForTesting();
    addTearDown(() {
      try {
        home.deleteSync(recursive: true);
      } on FileSystemException {
        // A temporary folder left behind is harmless.
      }
    });
  }

  final Directory home;
  Map<String, Object?> settings = {};
  Harness? reader;

  /// Whether the app is the one from before the update.
  bool earlier = false;

  /// Hold the catalogue, and the reader's own choices, until completed.
  Completer<void>? holdCatalog, holdUi;

  Locale? locale;
  PinnedVoiceStore? pins;

  Future<List<PublishedModel>> _catalog({bool android = false}) async {
    await holdCatalog?.future;
    return earlier
        ? earlierCatalog(android: android)
        : updatedCatalog(android: android);
  }

  Future<SettingsStore> _ui() async {
    await holdUi?.future;
    return SettingsStore(ui);
  }

  /// The exports begun: the talker each load names, and the load. An export of
  /// a file that is not there fails as the engine's does.
  final exports = <(StandIn?, Map<String, Object?>)>[];
  StandIn? exported(Map<String, Object?> load);

  /// Runs while an export renders.
  void Function()? whileExporting;

  OfflineBookExport _export() => OfflineBookExport.forTesting(
    () => 1,
    (_) {},
    (_) {},
    (load, render, book, work, output, _) async {
      final document = load['load'] as Map<String, Object?>;
      exports.add((exported(document), document));
      whileExporting?.call();
      await File(output).writeAsString('audio');
    },
  );

  File get ui => File('${home.path}/reader-ui.json');

  /// The talkers the engine loaded, in order.
  final loaded = <StandIn>[];

  Map<String, Object?> engine(Map<String, Object?> document);

  /// Starts the app, which is ready once it shows [until].
  Future<Harness> start(WidgetTester tester, {String? until});

  /// The app is closed and started again on what it left.
  Future<Harness> restart(WidgetTester tester, {String? until}) async {
    await close();
    return start(tester, until: until);
  }

  Future<void> close() async {
    final open = reader;
    if (open == null) return;
    // The page keeps its choices in a real file: the next start needs them.
    final page = open.tester.state(
      find.byType(ReadPage, skipOffstage: false),
    ) as dynamic;
    var settled = false;
    (page.readerUiSettled as Future<void>).whenComplete(() => settled = true);
    for (var i = 0; i < 1500 && !settled; i++) {
      await open.tick();
    }
    expect(settled, isTrue, reason: 'the choices are not written');
    settings = open.settings.value;
    reader = null;
    await open.close();
  }
}

/// The loads the reads so far were made with.
List<Map> readLoads(Harness harness) => [
  for (final event in harness.events)
    if (event is Map && event['kind'] == 'render_request')
      (event['load'] as Map)['load'] as Map,
];

/// One read, stopped once its worker has its documents; answers its load.
Future<Map> readOnce(Harness harness) async {
  final count = readLoads(harness).length + 1;
  await harness.tap('Speak');
  await harness.waitFor('worker', count: count);
  harness.worker!.send('stopped');
  await harness.waitText('Read stopped.');
  await harness.waitSpeakReady();
  return readLoads(harness).last;
}

/// The work folder of an audiobook whose first chapter [talker] rendered, as the
/// book library writes it.
void beginBook(String work, StandIn talker) {
  Directory('$work/ch001').createSync(recursive: true);
  File('$work/book.json').writeAsStringSync(
    jsonEncode({
      'format': 'ggtts-book-work/1',
      'book_id': 'one',
      'chapters': ['ch001', 'ch002'],
      'complete': false,
    }),
  );
  File('$work/ch001/manifest.json').writeAsStringSync(
    jsonEncode({
      'manifest': {
        'format': 'ggtts-book-manifest/1',
        'engine': {
          'family': 'qwen3-tts',
          'files': [
            for (final file in [talker, codec])
              {'role': file.role, 'sha256': file.digest},
          ],
        },
      },
      'sha256': '',
    }),
  );
}

/// An Android phone: the shared model folder, and the app's own files.
class Phone extends _Device {
  Phone() {
    void answer(String channel, Future<Object?> Function(MethodCall) reply) {
      final messenger =
          TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
      final at = MethodChannel(channel);
      messenger.setMockMethodCallHandler(at, reply);
      addTearDown(() => messenger.setMockMethodCallHandler(at, null));
    }

    answer('ggtts/shared_model_storage', _storage);
    answer(
      'ggtts/device_room',
      (call) async => call.method == 'freeStorage' ? freeBytes : null,
    );
    answer('ggtts/system_engine', (call) async {
      if (call.method == 'publishVoice') {
        voices.add(
          jsonDecode((call.arguments as Map)['document'] as String) as Map,
        );
      }
      return true;
    });
    answer('plugins.flutter.io/path_provider', (_) async => home.path);
    answer('ggtts/audiobook_export', (_) async => 'Outing.m4b');
    settings = {
      'load': {'cache_dir': '${home.path}/cache'},
    };
  }

  static final tree = Uri.parse('content://files/tree/models');
  final _files = <String, StandIn>{};

  /// The talkers in the engine's own cache in the app. The engine looks for a
  /// release there where the load gives a codec or a voice of the person's own.
  final engineCache = <StandIn>{};

  /// The person's own files, by their address and, while open, by their path.
  final _own = <String>{}, _ownOpen = <String>{};
  final _ownLeases = <String, List<String>>{};

  /// A file of the person's own, picked in Settings; answers its address.
  String own(String filename) {
    final address = 'content://files/own/$filename';
    _own.add(address);
    return address;
  }

  /// A codec path entered directly in Settings.
  String typedCodec() =>
      (File('${home.path}/mine.gguf')..writeAsBytesSync(codec.bytes)).path;

  /// Whether [path] names one of the person's available files.
  bool isOwn(Object? path) =>
      _ownOpen.contains(path) || path == '${home.path}/mine.gguf';

  /// The names of the files looked for in the folder, and of those a download
  /// was begun for.
  final looked = <String>[], fetched = <String>[];

  /// The voices handed to Android's text-to-speech.
  final voices = <Map>[];
  int? freeBytes;

  /// Holds a download's first bytes until completed.
  Completer<void>? holdDownload;

  final _open = <String, StandIn>{};
  final _leases = <String, List<String>>{};
  final _writes = <String, (StandIn, BytesBuilder)>{};
  var _next = 40;

  Uri uri(StandIn file) => Uri.parse('content://files/doc/${file.filename}');

  void put(Iterable<StandIn> files) {
    for (final file in files) {
      _files['${uri(file)}'] = file;
    }
  }

  void delete(StandIn file) => _files.remove('${uri(file)}');
  bool has(StandIn file) => _files.containsKey('${uri(file)}');

  /// The file behind a path the engine was given, or null once it is closed.
  StandIn? at(Object? path) => _open[path];

  /// Whether the server has the newer talkers.
  void serve(Iterable<StandIn> files) {
    // The app reads its engine cache before the network, so a file there
    // stands in for the server's.
    for (final file in files) {
      File('${home.path}/cache/models/${file.digest}/${file.filename}')
        ..createSync(recursive: true)
        ..writeAsBytesSync(file.bytes);
    }
  }

  late final store = SharedModelInventoryStore(
    File('${home.path}/shared-models.json'),
  );

  Map<String, Object?> get inventory =>
      jsonDecode(store.file.readAsStringSync()) as Map<String, Object?>;

  /// The files of [talker]'s release in the folder and, as the app before the
  /// update recorded them, under the name [id].
  void install(StandIn talker, {String id = plain, bool decoder = true}) {
    final files = [talker, codec, if (decoder) export];
    put(files);
    final installs = store.file.existsSync()
        ? inventory['installs'] as List
        : const [];
    store.file.writeAsStringSync(
      jsonEncode({
        'format': 'ggtts-shared-models/1',
        'preferred_tree': '$tree',
        'retired_decoders': <Object?>[],
        'installs': [
          ...installs,
          {
            'tree': '$tree',
            'model': id,
            'files': [
              for (final file in files)
                {
                  'role': file.role,
                  'uri': '${uri(file)}',
                  'size_bytes': file.bytes.length,
                  'sha256': file.digest,
                },
            ],
          },
        ],
      }),
    );
    File('${home.path}/device-profile.json').writeAsStringSync(
      jsonEncode({..._profile, 'ggtts_build': '1.1.3 before the update'}),
    );
    if (!ui.existsSync()) {
      ui.writeAsStringSync(jsonEncode({'player_collapsed': false}));
    }
  }

  static const _profile = {
    'format': 'ggtts-profile/1',
    'profile': 'android-gpu',
    'picked_by': 'auto',
    'ggtts_build': '0.0.0-test abc1234',
    'files': [
      {'role': 'talker'},
      {'role': 'codec'},
      {'role': 'codec_litert'},
    ],
  };

  @override
  Map<String, Object?> engine(Map<String, Object?> document) {
    final load = document['load'] as Map;
    if (isOwn(load['codec'])) {
      final talker = releaseTalker(
        load,
        engineCache,
        ownCodec: true,
        download: (missing) => throw StateError('not in this test: $missing'),
      );
      loaded.add(talker);
      return _loaded(talker);
    }
    final file = at(load['model']);
    if (file == null || at(load['codec']) != codec) {
      throw StateError('no such file: ${load['model']}, ${load['codec']}');
    }
    if (broken.contains(file)) throw StateError('cannot read ${file.filename}');
    loaded.add(file);
    return _loaded(file);
  }

  /// Files the engine cannot load.
  final broken = <StandIn>{};

  @override
  StandIn? exported(Map<String, Object?> load) => isOwn(load['codec'])
      ? releaseTalker(
          load,
          engineCache,
          ownCodec: true,
          download: (missing) => throw StateError('not in this test: $missing'),
        )
      : at(load['model']);

  @override
  Future<Harness> start(WidgetTester tester, {String? until}) async =>
      reader = await Harness.start(
        tester,
        until: until,
        catalog: _catalog(android: true),
        savedSettings: settings,
        readerUi: _ui,
        locale: locale,
        pinnedVoices: pins,
        model: engine,
        sharedInstall: store,
        sharedFolderPicker: () async => tree,
        systemEngine: SystemEngine(android: true),
        configure: (document) async {
          configured.add(document['load'] as Map);
          return _profile;
        },
        deviceProfile: File('${home.path}/device-profile.json'),
        offlineExportEnabled: true,
        androidExport: true,
        offlineExportFactory: _export,
      );

  final configured = <Map>[];

  Future<Object?> _storage(MethodCall call) async {
    final values = call.arguments as Map? ?? const {};
    switch (call.method) {
      case 'findVerified':
        looked.add(values['filename'] as String);
        for (final MapEntry(:key, :value) in _files.entries) {
          if (value.filename == values['filename'] &&
              value.bytes.length == values['size'] &&
              value.digest == values['sha256']) {
            return key;
          }
        }
        return null;
      case 'openLease':
        final paths = <String, String>{};
        for (final row in values['files'] as List) {
          final file = _files[row['uri']];
          if (file == null || file.digest != row['sha256']) {
            throw PlatformException(code: 'shared_model_storage');
          }
          _open[paths[row['role'] as String] = '/proc/self/fd/${_next++}'] =
              file;
        }
        final token =
            '00000000-0000-0000-0000-${'${_next++}'.padLeft(12, '0')}';
        _leases[token] = paths.values.toList();
        return {'token': token, 'paths': paths};
      case 'openManualLease':
        final paths = <String, String>{};
        for (final row in values['files'] as List) {
          if (!_own.contains(row['uri'])) {
            throw PlatformException(code: 'shared_model_storage');
          }
          _ownOpen.add(
            paths[row['role'] as String] = '/proc/self/fd/${_next++}',
          );
        }
        final token =
            '00000000-0000-0000-0002-${'${_next++}'.padLeft(12, '0')}';
        _ownLeases[token] = paths.values.toList();
        return {'token': token, 'paths': paths};
      case 'releaseManualLease':
        _ownLeases.remove(values['token'])!.forEach(_ownOpen.remove);
        return null;
      case 'releaseLease':
        _leases.remove(values['token'])!.forEach(_open.remove);
        return null;
      case 'begin':
        fetched.add(values['filename'] as String);
        final token =
            '00000000-0000-0000-0001-${'${_next++}'.padLeft(12, '0')}';
        _writes[token] = (
          [
            talker5, talker6, talker5q8, talker6q8, talkerSmall, codec, //
            export,
          ].firstWhere((file) => file.digest == values['sha256']),
          BytesBuilder(),
        );
        return {'token': token, 'kept': 0};
      case 'write':
        await holdDownload?.future;
        _writes[values['token']]!.$2.add(values['bytes'] as Uint8List);
        return null;
      case 'commit':
        final (file, bytes) = _writes.remove(values['token'])!;
        if (sha256.convert(bytes.takeBytes()).toString() != file.digest) {
          throw PlatformException(code: 'shared_model_storage');
        }
        put([file]);
        return '${uri(file)}';
      case 'abort':
        _writes.remove(values['token']);
        return null;
      case 'retirePartials':
        return {'deleted': <String>[], 'failed': <String>[]};
    }
    return null;
  }
}

final _releases = {
  plain: talker6,
  '$plain-q8': talker6q8,
  older: talker5,
  '$older-q8': talker5q8,
  'hk-cantonese-0.6b': talkerSmall,
};

/// The talker of a load by a release's name, as the engine finds it in [cache].
/// Offline the engine refuses missing files in its own words; else [download]
/// gets them. A codec of the person's own is not looked for.
StandIn releaseTalker(
  Map load,
  Set<StandIn> cache, {
  required bool ownCodec,
  required void Function(List<StandIn> missing) download,
}) {
  final name = load['model'] as String? ?? plain;
  final talker = _releases[name]!;
  bool has(StandIn file) => (ownCodec && file == codec) || cache.contains(file);
  final missing = [
    for (final file in [talker, codec])
      if (!has(file)) file,
  ];
  if (missing.isEmpty) return talker;
  if (load['offline'] != true) {
    download(missing);
    return talker;
  }
  // With the older release it could load.
  final kept = updatedCatalog()
      .firstWhere((model) => model.id == name)
      .updates
      ?.id;
  final usable = kept != null && has(_releases[kept]!) && has(codec);
  throw StateError(
    'ggtts error -3: '
    '${usable ? '$kept is in the cache and can be loaded now; '
              '$name needs a download: ' : ''}'
    '${missing.map((file) => '${file.role} ${file.filename} is not in '
        'the cache (/cache/models/${file.digest}/${file.filename}) and '
        'offline mode does not download it from '
        'https://example.com/${file.filename}').join('; ')}'
    ' (downloading is off: set load.offline to false to allow it)',
  );
}

/// A desktop, where the engine finds and downloads a release's files itself.
class Desktop extends _Device {
  /// The files in the engine's cache, and those it downloaded.
  final cache = <StandIn>{}, fetched = <StandIn>[];

  /// Whether a download fails, and whether it stops midway.
  bool unreachable = false, dropped = false;

  /// The load of every model loaded, in order.
  final loads = <Map>[];

  /// A file of the person's own on the disk; answers its path.
  String own(String filename) {
    final file = File('${home.path}/$filename')..writeAsStringSync('own');
    return file.path;
  }

  @override
  Map<String, Object?> engine(Map<String, Object?> document) {
    final load = document['load'] as Map;
    final talker = _find(load);
    loaded.add(talker);
    loads.add(load);
    return _loaded(talker);
  }

  @override
  StandIn? exported(Map<String, Object?> load) => _find(load);

  /// The talker of a load whose files are in the cache, or are downloaded.
  StandIn _find(Map load) => releaseTalker(
    load,
    cache,
    ownCodec: load['codec'] != null,
    download: (missing) {
      if (unreachable) throw StateError('ggtts error -3: could not download');
      if (dropped) {
        throw const ModelDownloadInterrupted(
          859400000,
          1298869504,
          HttpException('Connection closed while receiving data'),
        );
      }
      cache.addAll(missing);
      fetched.addAll(missing);
    },
  );

  /// The book an export asks for, and the file it asks to write.
  String? book, output;

  /// The documents the library was configured with.
  final configured = <Map>[];

  @override
  Future<Harness> start(WidgetTester tester, {String? until}) async =>
      reader = await Harness.start(
        tester,
        until: until,
        catalog: _catalog(),
        savedSettings: settings,
        readerUi: _ui,
        locale: locale,
        pinnedVoices: pins,
        offlineExportEnabled: true,
        offlineBookPicker: () async => book,
        offlineSavePicker: () async => output,
        offlineExportFactory: _export,
        model: engine,
        configure: (document) async {
          final load = document['load'] as Map;
          configured.add(load);
          // The library fetches its default release's files.
          final missing = [
            for (final file in [talker6, codec])
              if (!cache.contains(file)) file,
          ];
          if (load['offline'] != true) {
            cache.addAll(missing);
            fetched.addAll(missing);
          }
          return {
            'format': 'ggtts-profile/1',
            'profile': 'cpu',
            'files': [
              for (final file in [talker6, codec])
                {
                  'role': file.role,
                  'fetched': load['offline'] != true && missing.contains(file),
                },
            ],
          };
        },
        deviceProfile: File('${home.path}/device-profile.json'),
      );
}
