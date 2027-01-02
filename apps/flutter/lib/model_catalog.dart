import 'dart:isolate';

import 'ggtts.dart';
import 'read_language.dart';

/// The engine can identify a release but does not provide verified file pins.
class PublishedModelFilesUnavailable implements Exception {
  const PublishedModelFilesUnavailable();
}

class PublishedModelFile {
  const PublishedModelFile({
    required this.role,
    required this.filename,
    required this.url,
    required this.sizeBytes,
    required this.sha256,
    required this.licence,
    this.optional = false,
    this.codecRuntimes,
  });
  final String role, filename, sha256, licence;
  final Uri url;
  final int sizeBytes;

  /// An install without this file still loads: the codec's LiteRT export,
  /// without which the codec decodes on ggml. An install fetches it when the
  /// device profile renders with it (`SharedInstallPlan`).
  final bool optional;

  /// The `load.codec_runtime` values that use this file, from the engine's
  /// catalog (unset is one too); null: every load uses it.
  final List<String>? codecRuntimes;

  /// Whether a load with `load` uses this file, by the engine's rule: no
  /// `codec_runtime`, or one this file lists. A load naming `ggml` or
  /// `litert-cpu` never leases, binds or is offered the GPU export.
  bool usedBy(Map load) {
    final runtimes = codecRuntimes;
    if (runtimes == null) return true;
    final runtime = load['codec_runtime'];
    return runtime == null ||
        (runtime is String && (runtime.isEmpty || runtimes.contains(runtime)));
  }
}

/// What a release says of the older one it replaces (#1428): a name moves to a
/// newer release, and the older one is listed under a name of its own.
class ReleaseUpdate {
  const ReleaseUpdate({
    required this.id,
    required this.adds,
    required this.sizeBytes,
  });

  /// The older release's name.
  final String id;

  /// What the newer one adds, in English, such as `Mandarin`.
  final String adds;

  /// The size of the files the older release does not have.
  final int sizeBytes;

  /// Null for a statement this app cannot read: the release is still offered,
  /// but not as an update.
  static ReleaseUpdate? parse(Object? value) => switch (value) {
    {
      'id': final String id,
      'adds': final String adds,
      'size_bytes': final int size,
    }
        when id.isNotEmpty && adds.isNotEmpty && size > 0 =>
      ReleaseUpdate(id: id, adds: adds, sizeBytes: size),
    _ => null,
  };
}

/// Optional display metadata for this exact talker. The publisher's list is
/// narrower than the selectable languages on some models. Never filter the
/// reader's language choices by it or infer a version from a moving model ID.
class ModelEdition {
  const ModelEdition._(this.family, this.version, this.bits, this.listed);

  final String family, version;
  final int bits;
  final List<String> listed;

  static ModelEdition? parse(Object? value, ModelLanguages? languages) {
    if (value
        case {
          'family': final String family,
          'version': final String version,
          'bits': final int bits,
          'listed_languages': final List listed,
        }
        when family.trim().isNotEmpty &&
            version.trim().isNotEmpty &&
            bits > 0) {
      final choices =
          languages?.spoken.map((row) => row.code).toSet() ?? const <String>{};
      if (listed.toSet().length != listed.length ||
          !listed.every(choices.contains)) {
        return null;
      }
      return ModelEdition._(
        family,
        version,
        bits,
        List<String>.unmodifiable(listed),
      );
    }
    return null;
  }
}

class PublishedModel {
  const PublishedModel({
    required this.id,
    required this.title,
    required this.description,
    required this.engine,
    required this.sizeBytes,
    required this.voices,
    required this.isDefault,
    this.requiresVoice = false,
    this.defaultSpeaker,
    this.files,
    this.memoryBytes,
    this.languages,
    this.updates,
    this.edition,
  });
  final String id, title, description, engine;
  final int sizeBytes, voices;
  final bool isDefault;
  final bool requiresVoice;
  final String? defaultSpeaker;

  /// Null means the loaded engine predates file metadata in its catalog.
  final List<PublishedModelFile>? files;

  /// The memory a load of this release needs, as the engine's catalog states
  /// it (`memory_bytes`); null where the catalog does not state it.
  final int? memoryBytes;

  /// The languages the release speaks (#1391), before anything is installed.
  /// Null where the catalog does not state them, or states them in a form this
  /// app cannot read: the model is still offered.
  final ModelLanguages? languages;

  /// The older release this one is an update of (#1428), or null.
  final ReleaseUpdate? updates;
  final ModelEdition? edition;

  String get details => [
    if (description.isNotEmpty) description,
    '${(sizeBytes / 1000000000).toStringAsFixed(2)} GB',
    if (!requiresVoice) '$voices ${voices == 1 ? 'voice' : 'voices'}',
  ].join(' · ');
}

/// Resolve the saved selection against the engine catalog. Explicit codec or
/// unsupported voice overrides make it a custom configuration.
PublishedModel? selectedPublishedModel(
  Map<String, Object?> settings,
  List<PublishedModel> models,
) {
  final model = namedRelease(settings, models);
  if (model == null) return null;
  final load = settings['load'] as Map? ?? const {};
  return load['codec'] != null ||
          (load['voice'] != null && !model.requiresVoice)
      ? null
      : model;
}

/// The release whose talker [settings] load: the one they name, or the default
/// where they name none. A codec or a voice file of the person's own does not
/// change that, so it is this that says what a name means here (#1428).
PublishedModel? namedRelease(
  Map<String, Object?> settings,
  List<PublishedModel> models,
) {
  final raw = settings['load'];
  if (raw != null && raw is! Map) return null;
  final load = raw as Map? ?? const {};
  final selected = load['model'];
  final engine = load['engine'];
  for (final model in models) {
    if ((selected == null || selected == ''
            ? model.isDefault
            : selected == model.id) &&
        (engine == null || engine == 'auto' || engine == model.engine)) {
      return model;
    }
  }
  return null;
}

/// The release [newer] is an update of, or null. An update is between two
/// releases of one engine that a load can be given the same way.
PublishedModel? olderRelease(
  PublishedModel? newer,
  List<PublishedModel> models,
) {
  final id = newer?.updates?.id;
  if (id == null || id == newer!.id) return null;
  return models
      .where((model) => model.id == id && model.engine == newer.engine)
      .firstOrNull;
}

/// The release that is an update of [older], or null.
PublishedModel? newerRelease(
  PublishedModel? older,
  List<PublishedModel> models,
) => older == null
    ? null
    : models
          .where((model) => olderRelease(model, models)?.id == older.id)
          .firstOrNull;

List<PublishedModelFile> _parseFiles(Object? value, int totalBytes) {
  if (value is! List || value.isEmpty || value.length > 100) {
    throw const FormatException('Invalid model files');
  }
  final files = <PublishedModelFile>[];
  final roles = <String>{};
  var total = 0;
  for (final row in value) {
    if (row is! Map ||
        row['role'] is! String ||
        row['filename'] is! String ||
        row['url'] is! String ||
        row['size_bytes'] is! int ||
        row['sha256'] is! String ||
        row['licence'] is! String ||
        (row.containsKey('optional') && row['optional'] is! bool) ||
        (row.containsKey('codec_runtimes') &&
            (row['codec_runtimes'] is! List ||
                (row['codec_runtimes'] as List).any((r) => r is! String)))) {
      throw const FormatException('Invalid model file');
    }
    final role = row['role'] as String;
    final filename = row['filename'] as String;
    final digest = row['sha256'] as String;
    final size = row['size_bytes'] as int;
    final url = Uri.tryParse(row['url'] as String);
    if (!RegExp(r'^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$').hasMatch(role) ||
        !roles.add(role) ||
        !RegExp(r'^[A-Za-z0-9][A-Za-z0-9._-]{0,255}$').hasMatch(filename) ||
        !RegExp(r'^[0-9a-f]{64}$').hasMatch(digest) ||
        size <= 0 ||
        url == null ||
        url.scheme != 'https' ||
        url.host.isEmpty ||
        url.userInfo.isNotEmpty ||
        url.hasFragment ||
        (row['licence'] as String).isEmpty) {
      throw const FormatException('Invalid model file');
    }
    final optional = row['optional'] == true;
    if (!optional) total += size;
    files.add(
      PublishedModelFile(
        role: role,
        filename: filename,
        url: url,
        sizeBytes: size,
        sha256: digest,
        licence: row['licence'] as String,
        optional: optional,
        codecRuntimes: row['codec_runtimes'] == null
            ? null
            : List.unmodifiable(row['codec_runtimes'] as List),
      ),
    );
  }
  if (total != totalBytes) {
    throw const FormatException('Invalid model file sizes');
  }
  return List.unmodifiable(files);
}

/// Only the historic default is guaranteed by pre-catalog engine versions.
const legacyModels = [
  PublishedModel(
    id: 'hk-cantonese-1.7b',
    title: 'Hong Kong Cantonese · Qwen3-TTS 1.7B',
    description: 'Recommended',
    engine: 'qwen3-tts',
    sizeBytes: 2333984768,
    voices: 2,
    isDefault: true,
  ),
];

List<PublishedModel> parseModelCatalog(Map<String, Object?> catalog) {
  final rows = catalog['models'];
  if (catalog['format'] != 'ggtts-model-catalog/1' ||
      rows is! List ||
      rows.length > 1000) {
    throw const FormatException('Invalid model catalog');
  }
  final models = <PublishedModel>[];
  final ids = <String>{};
  for (final row in rows) {
    if (row is! Map ||
        row['id'] is! String ||
        row['title'] is! String ||
        row['description'] is! String ||
        row['engine'] is! String ||
        row['size_bytes'] is! int ||
        row['voices'] is! int ||
        row['default'] is! bool) {
      throw const FormatException('Invalid model catalog entry');
    }
    final id = row['id'] as String;
    if (row.containsKey('requires_voice') && row['requires_voice'] is! bool) {
      throw const FormatException('Invalid model catalog entry');
    }
    if (row['memory_bytes'] != null &&
        (row['memory_bytes'] is! int || (row['memory_bytes'] as int) <= 0)) {
      throw const FormatException('Invalid model memory');
    }
    if (row['default_speaker'] != null &&
        (row['default_speaker'] is! String ||
            (row['default_speaker'] as String).isEmpty)) {
      throw const FormatException('Invalid default speaker');
    }
    if (!RegExp(r'^[a-zA-Z0-9][a-zA-Z0-9._-]{0,127}$').hasMatch(id) ||
        const {'manual', 'published', 'compact'}.contains(id) ||
        id.toLowerCase().endsWith('.gguf') ||
        id.toLowerCase().endsWith('.json') ||
        !ids.add(id) ||
        (row['size_bytes'] as int) <= 0 ||
        (row['voices'] as int) < 0 ||
        (row['title'] as String).isEmpty ||
        (row['engine'] as String).isEmpty) {
      throw const FormatException('Invalid model catalog entry');
    }
    final languages = ModelLanguages.parse(row);
    models.add(
      PublishedModel(
        id: id,
        title: row['title'] as String,
        description: row['description'] as String,
        engine: row['engine'] as String,
        sizeBytes: row['size_bytes'] as int,
        voices: row['voices'] as int,
        isDefault: row['default'] as bool,
        requiresVoice: row['requires_voice'] == true,
        defaultSpeaker: row['default_speaker'] as String?,
        files: row.containsKey('files')
            ? _parseFiles(row['files'], row['size_bytes'] as int)
            : null,
        memoryBytes: row['memory_bytes'] as int?,
        languages: languages,
        edition: ModelEdition.parse(row['edition'], languages),
        updates: ReleaseUpdate.parse(row['updates']),
      ),
    );
  }
  if (models.isEmpty || models.where((m) => m.isDefault).length != 1) {
    throw const FormatException('Invalid model catalog default');
  }
  return List.unmodifiable(models);
}

Future<List<PublishedModel>> loadPublishedModels() async {
  try {
    final catalog = await Isolate.run(() => Ggtts(openGgtts()).modelCatalog());
    return parseModelCatalog(catalog);
  } catch (_) {
    return legacyModels;
  }
}

/// What installing `model` downloads: its required files and, on a build
/// whose catalog lists them, its optional ones (the codec's LiteRT export),
/// which a new install fetches too.
int publishedInstallBytes(PublishedModel model) =>
    model.sizeBytes +
    (model.files ?? const <PublishedModelFile>[])
        .where((f) => f.optional)
        .fold<int>(0, (sum, f) => sum + f.sizeBytes);
