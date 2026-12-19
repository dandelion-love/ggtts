import 'dart:convert';
import 'dart:io';

import 'read_options.dart';

/// Persists the options document that is passed to the engine. The caller supplies
/// any defaults and edits this document itself; there is no second settings copy.
class SettingsStore {
  SettingsStore(this.file, {bool? allowDocumentUris, this.engines})
    : allowDocumentUris = allowDocumentUris ?? Platform.isAndroid;

  final File file;
  final bool allowDocumentUris;

  /// What `load.engine` may be, as the library's options schema lists it
  /// ([engineChoices]). Null leaves the name for the engine to check.
  final List<String>? engines;

  /// An absent file is a new empty document. Corruption is reported, not reset.
  Future<Map<String, Object?>> load() async {
    String text;
    try {
      text = await file.readAsString();
    } on PathNotFoundException {
      return <String, Object?>{};
    }
    final Object? decoded = jsonDecode(text);
    if (decoded is! Map<String, dynamic>) {
      throw const FormatException('Options document must be an object.');
    }
    final document = Map<String, Object?>.from(decoded);
    validateSettings(
      document,
      allowDocumentUris: allowDocumentUris,
      engines: engines,
    );
    return document;
  }

  /// Validate before touching the previous document, then replace it atomically
  /// with a complete file on the same filesystem.
  Future<void> save(Map<String, Object?> document) async {
    validateSettings(
      document,
      allowDocumentUris: allowDocumentUris,
      engines: engines,
    );
    await validateReadableFiles(document, allowDocumentUris: allowDocumentUris);
    final encoded = jsonEncode(document);
    final parent = file.absolute.parent;
    await parent.create(recursive: true);
    final tempDir = await parent.createTemp('.settings-');
    try {
      final temp = File('${tempDir.path}/options.json');
      await temp.writeAsString(encoded, flush: true);
      await temp.rename(file.absolute.path);
    } finally {
      await tempDir.delete(recursive: true);
    }
  }
}

/// Whether a `load.model` value reads as a released model's name (such as
/// `hk-cantonese-1.7b`) rather than a file: no path separator, no drive or
/// scheme colon, and no `.gguf` or `.json` ending. The engine applies the same
/// rule (`ggtts_models::select`): it downloads a known name when preparing with
/// download allowed, and refuses an unknown one, listing the known names.
bool readsAsModelName(String value) {
  final lower = value.toLowerCase();
  return value.isNotEmpty &&
      !value.contains('/') &&
      !value.contains('\\') &&
      !value.contains(':') &&
      !lower.endsWith('.gguf') &&
      !lower.endsWith('.json');
}

/// Check paths while the old settings file is still intact. This checks access,
/// not model format or future availability; the engine validates those on load.
/// A model given by name is no file here: the engine resolves it.
Future<void> validateReadableFiles(
  Map<String, Object?> document, {
  Future<void> Function(String path)? checkFile,
  bool allowDocumentUris = false,
}) async {
  final load = document['load'];
  if (load is! Map<String, dynamic>) return;
  for (final key in ['model', 'codec', 'voice', 'codec_litert']) {
    final path = load[key];
    if (path is! String) continue;
    if (allowDocumentUris && path.startsWith('content://')) continue;
    if (key == 'model' && readsAsModelName(path)) continue;
    try {
      await (checkFile ?? _checkReadableFile)(path);
    } on FileSystemException {
      throw FormatException('$key must be an app-readable file.');
    }
  }
}

Future<void> _checkReadableFile(String path) async {
  if (await FileSystemEntity.type(path) != FileSystemEntityType.file) {
    throw const FileSystemException('Not a regular file');
  }
  final file = await File(path).open(mode: FileMode.read);
  try {
    await file.read(1);
  } finally {
    await file.close();
  }
}

/// What `load.engine` may be, from the library's options schema
/// (`Ggtts.optionsSchema`): the enum of `load.engine`, which is `auto` and
/// every engine the library registers. Null when the schema does not say.
List<String>? engineChoices(Map<String, Object?> schema) {
  Object? at = schema;
  for (final key in ['properties', 'load', 'properties', 'engine', 'enum']) {
    if (at is! Map) return null;
    at = at[key];
  }
  return at is List ? at.whereType<String>().toList() : null;
}

/// Check settings this screen edits against the shared options schema. Other
/// options stay intact and are checked by the engine when the document is used.
///
/// [engines] is what `load.engine` may be, read from the library
/// ([engineChoices]); the app keeps no engine list of its own. Without it the
/// name is left for the engine to check.
void validateSettings(
  Map<String, Object?> document, {
  bool allowDocumentUris = false,
  List<String>? engines,
}) {
  playbackPrebufferMs(document);
  if (!document.containsKey('load')) return;
  final load = document['load'];
  if (load is! Map<String, dynamic>) {
    throw const FormatException('load must be an object.');
  }
  if (engines != null &&
      load.containsKey('engine') &&
      !engines.contains(load['engine'])) {
    throw FormatException('engine must be one of: ${engines.join(', ')}.');
  }
  for (final key in ['model', 'codec', 'voice']) {
    if (!load.containsKey(key)) continue;
    final value = load[key];
    if (value is! String || value.trim().isEmpty || value.contains('\u0000')) {
      throw FormatException('$key must be a nonempty file path without NUL.');
    }
    if (value.startsWith('content://')) {
      final uri = Uri.tryParse(value);
      if (!allowDocumentUris) {
        throw FormatException(
          '$key cannot be a document-provider link; use an app-readable file path.',
        );
      }
      if (uri == null ||
          uri.authority.isEmpty ||
          uri.userInfo.isNotEmpty ||
          uri.hasFragment) {
        throw FormatException(
          '$key must be a valid accessible file or document.',
        );
      }
    }
  }
  // The decoder runtime is a name; which ones this build runs is the engine's
  // capabilities.codec_runtimes, so the engine, not this list, refuses the rest.
  if (load.containsKey('codec_runtime')) {
    final value = load['codec_runtime'];
    if (value is! String || value.trim().isEmpty || value.contains('\u0000')) {
      throw const FormatException('codec_runtime must be a runtime name.');
    }
  }
  // The LiteRT decoder file is opened by path: document links are not bound.
  if (load.containsKey('codec_litert')) {
    final value = load['codec_litert'];
    if (value is! String || value.trim().isEmpty || value.contains('\u0000')) {
      throw const FormatException(
        'codec_litert must be a nonempty file path without NUL.',
      );
    }
    if (value.startsWith('content://')) {
      throw const FormatException(
        'codec_litert cannot be a document-provider link; use an app-readable file path.',
      );
    }
  }
  if (load.containsKey('device') &&
      load['device'] != 'cpu' &&
      load['device'] != 'cuda') {
    throw const FormatException('device must be cpu or cuda.');
  }
  if (load.containsKey('threads')) {
    final value = load['threads'];
    if (value is! int || value < 1 || value > 2147483647) {
      throw const FormatException(
        'threads must be an integer from 1 to 2147483647.',
      );
    }
  }
  if (load.containsKey('cache_dir')) {
    final value = load['cache_dir'];
    if (value is! String || value.isEmpty || value.contains('\u0000')) {
      throw const FormatException(
        'cache_dir must be a nonempty path without NUL.',
      );
    }
  }
}
