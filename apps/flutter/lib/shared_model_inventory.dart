import 'dart:convert';
import 'dart:io';

import 'android_shared_model_storage.dart';
import 'model_catalog.dart';
import 'shared_model_legacy.dart';

/// Durable metadata only. Provider documents remain in the selected shared folder;
/// process-local descriptors are acquired afresh whenever a model is loaded.
class RetiredDecoder {
  const RetiredDecoder(
    this.tree,
    this.model,
    this.uri,
    this.size,
    this.sha256,
    this.replacement,
  );
  final Uri tree;
  final String model;
  final Uri uri;
  final int size;
  final String sha256;
  final String replacement;
}

class SharedModelInventory {
  SharedModelInventory._(this.preferredTree, this._installs, this._retired);
  factory SharedModelInventory.empty() =>
      SharedModelInventory._(null, {}, const []);

  final Uri? preferredTree;
  final Map<String, _Install> _installs;
  final List<RetiredDecoder> _retired;
  static String _key(Uri tree, String model) =>
      '${tree.toString()}\u0000$model';

  SharedModelInventory prefer(Uri tree) {
    _checkUri(tree);
    return SharedModelInventory._(tree, Map.of(_installs), List.of(_retired));
  }

  /// Forget an installation after the provider reports that its documents are
  /// missing or unreadable. This never deletes files from the shared folder.
  SharedModelInventory forget(Uri tree, String modelId) {
    final installs = Map<String, _Install>.of(_installs);
    installs.remove(_key(tree, modelId));
    return SharedModelInventory._(preferredTree, installs, List.of(_retired));
  }

  /// Record each committed document immediately so an interrupted download can
  /// resume without mistaking a partially installed release for a complete one.
  SharedModelInventory record(
    Uri tree,
    PublishedModel model,
    PublishedModelFile file,
    Uri document,
  ) {
    _checkUri(tree);
    _checkUri(document, authority: tree.authority);
    final files = model.files;
    if (files == null ||
        !files.any(
          (f) =>
              f.role == file.role &&
              f.filename == file.filename &&
              f.sizeBytes == file.sizeBytes &&
              f.sha256 == file.sha256,
        )) {
      throw ArgumentError('File is not part of this published model.');
    }
    final key = _key(tree, model.id);
    final old = _installs[key];
    final entries = <String, _Entry>{...?old?.files};
    final retired = List<RetiredDecoder>.of(_retired);
    final previous = entries[file.role];
    if (previous != null &&
        previous.uri != document &&
        legacyDecoderFile(file, previous.size, previous.sha256) != null &&
        !retired.any(
          (r) => r.tree == tree && r.model == model.id && r.uri == previous.uri,
        )) {
      retired.add(
        RetiredDecoder(
          tree,
          model.id,
          previous.uri,
          previous.size,
          previous.sha256,
          file.sha256,
        ),
      );
    }
    entries[file.role] = _Entry(document, file.sizeBytes, file.sha256);
    final installs = Map<String, _Install>.of(_installs);
    installs[key] = _Install(tree, model.id, entries);
    // Validate the entire updated inventory before returning it.
    return SharedModelInventory.fromJson(
      SharedModelInventory._(preferredTree, installs, retired).toJson(),
    );
  }

  /// Moves each installation whose name now means a newer release to its own
  /// name (#1428). The app before the update recorded the older files under the
  /// name they had then; the hash of the talker says whose they are. Answers
  /// this inventory where there is nothing to move.
  SharedModelInventory settleReleases(List<PublishedModel> models) {
    var installs = _installs, retired = _retired;
    for (final newer in models) {
      final older = olderRelease(newer, models);
      final files = older?.files;
      if (older == null || files == null || newer.files == null) continue;
      final own = files.where(
        (file) => !newer.files!.any((other) => other.sha256 == file.sha256),
      );
      for (final row in installs.values.toList()) {
        if (row.model != newer.id ||
            !own.any((file) => row.files[file.role]?.sha256 == file.sha256)) {
          continue;
        }
        final key = _key(row.tree, older.id);
        installs = Map.of(installs)..remove(_key(row.tree, newer.id));
        installs[key] = _Install(row.tree, older.id, {
          ...row.files,
          ...?installs[key]?.files,
        });
        retired = [
          for (final r in retired)
            r.tree == row.tree && r.model == newer.id
                ? RetiredDecoder(
                    r.tree,
                    older.id,
                    r.uri,
                    r.size,
                    r.sha256,
                    r.replacement,
                  )
                : r,
        ];
      }
    }
    return identical(installs, _installs)
        ? this
        : SharedModelInventory._(preferredTree, installs, retired);
  }

  /// Records for [model] the files it shares with an installation of [other] in
  /// [tree] (#1428), so an update does not look for them again or download
  /// them. A decoder of an earlier version that still works is shared too.
  SharedModelInventory shareFiles(
    Uri tree,
    PublishedModel model,
    PublishedModel other,
  ) {
    final from = _installs[_key(tree, other.id)], files = model.files;
    if (from == null || files == null) return this;
    final key = _key(tree, model.id);
    final entries = <String, _Entry>{...?_installs[key]?.files};
    var shared = false;
    for (final file in files) {
      bool serves(_Entry? entry) =>
          entry != null &&
          ((entry.size == file.sizeBytes && entry.sha256 == file.sha256) ||
              legacyDecoderFile(file, entry.size, entry.sha256) != null);
      final entry = from.files[file.role];
      if (serves(entries[file.role]) || !serves(entry)) continue;
      entries[file.role] = entry!;
      shared = true;
    }
    if (!shared) return this;
    return SharedModelInventory._(preferredTree, {
      ..._installs,
      key: _Install(tree, model.id, entries),
    }, List.of(_retired));
  }

  /// Returns null for incomplete or outdated installations. Pins are compared
  /// with the current engine catalog; a stored URI alone never proves readiness.
  ///
  /// With `load`, an optional file that load does not use
  /// ([PublishedModelFile.usedBy]) is left out, so it is never leased.
  List<SharedModelDocument>? documentsFor(
    Uri tree,
    PublishedModel model, {
    Map? load,
  }) {
    final files = model.files;
    final install = _installs[_key(tree, model.id)];
    if (files == null || files.isEmpty || install == null) return null;
    final result = <SharedModelDocument>[];
    final roles = <String>{};
    for (final file in files) {
      if (file.optional && load != null && !file.usedBy(load)) continue;
      final entry = install.files[file.role];
      final legacy = entry == null
          ? null
          : legacyDecoderFile(file, entry.size, entry.sha256);
      if (entry == null ||
          ((entry.size != file.sizeBytes || entry.sha256 != file.sha256) &&
              legacy == null)) {
        // An install without an optional file (the codec's LiteRT export)
        // still loads, decoding on ggml.
        if (file.optional) continue;
        return null;
      }
      final role = switch (file.role) {
        'talker' || 'model' => 'model',
        'codec' => 'codec',
        'codec_litert' => 'codec_litert',
        _ => throw StateError('Unsupported published model file role.'),
      };
      if (!roles.add(role)) {
        throw StateError('Ambiguous published model files.');
      }
      result.add(
        SharedModelDocument(role: role, uri: entry.uri, pin: legacy ?? file),
      );
    }
    if (!roles.contains('model')) {
      throw StateError('Published model has no model file.');
    }
    return List.unmodifiable(result);
  }

  /// Files that must still be downloaded for this catalog revision. Callers
  /// must still verify each provider document when opening a complete release.
  List<PublishedModelFile> missingFilesFor(Uri tree, PublishedModel model) {
    final files = model.files;
    if (files == null || files.isEmpty) {
      throw StateError('Model file pins are unavailable.');
    }
    final install = _installs[_key(tree, model.id)];
    return List.unmodifiable(
      files.where((file) {
        final entry = install?.files[file.role];
        return entry == null ||
            entry.size != file.sizeBytes ||
            entry.sha256 != file.sha256;
      }),
    );
  }

  /// Retired app-installed decoders remain recorded until the replacement is
  /// active and no current install or saved manual selection refers to them.
  List<RetiredDecoder> retiredForCleanup(
    Uri tree,
    String model,
    PublishedModelFile activeFile,
    Set<Uri> protected,
  ) {
    return List.unmodifiable(
      _retired.where((r) {
        final install = _installs[_key(tree, model)];
        final current = install?.files['codec_litert'];
        return r.tree == tree &&
            r.model == model &&
            r.replacement == activeFile.sha256 &&
            current?.sha256 == activeFile.sha256 &&
            legacyDecoderFile(activeFile, r.size, r.sha256) != null &&
            !protected.contains(r.uri) &&
            !_installs.values.any(
              (i) => i.files.values.any((f) => f.uri == r.uri),
            );
      }),
    );
  }

  /// Restore the previous decoder if opening its replacement failed. Its bytes
  /// are still verified by the normal lease path before any use.
  SharedModelInventory restoreRetired(
    Uri tree,
    String model,
    PublishedModelFile replacement,
  ) {
    final key = _key(tree, model);
    final install = _installs[key];
    final current = install?.files['codec_litert'];
    if (install == null || current?.sha256 != replacement.sha256) return this;
    final matches = _retired
        .where(
          (r) =>
              r.tree == tree &&
              r.model == model &&
              r.replacement == replacement.sha256 &&
              legacyDecoderFile(replacement, r.size, r.sha256) != null,
        )
        .toList();
    if (matches.length != 1) return this;
    final previous = matches.single;
    final files = Map<String, _Entry>.of(install.files);
    files['codec_litert'] = _Entry(
      previous.uri,
      previous.size,
      previous.sha256,
    );
    final installs = Map<String, _Install>.of(_installs);
    installs[key] = _Install(tree, model, files);
    return SharedModelInventory._(
      preferredTree,
      installs,
      _retired.where((r) => !identical(r, previous)).toList(),
    );
  }

  /// After a confirmed delete (or confirmed absence), remove all matching
  /// retirement entries. A failed delete leaves them for a later retry.
  SharedModelInventory forgetRetired(Uri tree, Uri uri) =>
      SharedModelInventory._(
        preferredTree,
        Map.of(_installs),
        _retired.where((r) => r.tree != tree || r.uri != uri).toList(),
      );

  Map<String, Object?> toJson() => {
    'format': 'ggtts-shared-models/1',
    'preferred_tree': preferredTree?.toString(),
    'retired_decoders': [
      for (final r in _retired)
        {
          'tree': r.tree.toString(),
          'model': r.model,
          'uri': r.uri.toString(),
          'size_bytes': r.size,
          'sha256': r.sha256,
          'replacement': r.replacement,
        },
    ],
    'installs': [
      for (final install in _installs.values)
        {
          'tree': install.tree.toString(),
          'model': install.model,
          'files': [
            for (final entry in install.files.entries)
              {
                'role': entry.key,
                'uri': entry.value.uri.toString(),
                'size_bytes': entry.value.size,
                'sha256': entry.value.sha256,
              },
          ],
        },
    ],
  };

  factory SharedModelInventory.fromJson(Object? value) {
    if (value is! Map ||
        value['format'] != 'ggtts-shared-models/1' ||
        value['installs'] is! List) {
      throw const FormatException('Invalid shared model inventory.');
    }
    final rawPreferred = value['preferred_tree'];
    final preferred = rawPreferred == null ? null : _parseUri(rawPreferred);
    final rows = value['installs'] as List;
    if (rows.length > 1000) {
      throw const FormatException('Too many model installations.');
    }
    final installs = <String, _Install>{};
    final name = RegExp(r'^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$');
    for (final row in rows) {
      if (row is! Map ||
          row['model'] is! String ||
          !name.hasMatch(row['model'] as String) ||
          row['files'] is! List ||
          (row['files'] as List).length > 100) {
        throw const FormatException('Invalid model installation.');
      }
      final tree = _parseUri(row['tree']);
      final model = row['model'] as String;
      final entries = <String, _Entry>{};
      for (final file in row['files'] as List) {
        if (file is! Map ||
            file['role'] is! String ||
            !name.hasMatch(file['role'] as String) ||
            file['size_bytes'] is! int ||
            (file['size_bytes'] as int) <= 0 ||
            file['sha256'] is! String ||
            !RegExp(r'^[0-9a-f]{64}$').hasMatch(file['sha256'] as String)) {
          throw const FormatException('Invalid shared model file.');
        }
        final role = file['role'] as String;
        final uri = _parseUri(file['uri'], authority: tree.authority);
        if (entries.containsKey(role)) {
          throw const FormatException('Duplicate shared model file.');
        }
        entries[role] = _Entry(
          uri,
          file['size_bytes'] as int,
          file['sha256'] as String,
        );
      }
      final key = _key(tree, model);
      if (installs.containsKey(key)) {
        throw const FormatException('Duplicate model installation.');
      }
      installs[key] = _Install(tree, model, entries);
    }
    final rawRetired = value['retired_decoders'] ?? const [];
    if (rawRetired is! List || rawRetired.length > 1000) {
      throw const FormatException('Invalid retired decoder list.');
    }
    final retired = <RetiredDecoder>[];
    final sha = RegExp(r'^[0-9a-f]{64}$');
    for (final row in rawRetired) {
      if (row is! Map ||
          row['model'] is! String ||
          !name.hasMatch(row['model'] as String) ||
          row['size_bytes'] is! int ||
          (row['size_bytes'] as int) <= 0 ||
          row['sha256'] is! String ||
          !sha.hasMatch(row['sha256'] as String) ||
          row['replacement'] is! String ||
          !sha.hasMatch(row['replacement'] as String)) {
        throw const FormatException('Invalid retired decoder.');
      }
      final tree = _parseUri(row['tree']);
      final uri = _parseUri(row['uri'], authority: tree.authority);
      retired.add(
        RetiredDecoder(
          tree,
          row['model'] as String,
          uri,
          row['size_bytes'] as int,
          row['sha256'] as String,
          row['replacement'] as String,
        ),
      );
    }
    return SharedModelInventory._(preferred, installs, retired);
  }
}

Uri _parseUri(Object? value, {String? authority}) {
  if (value is! String) {
    throw const FormatException('Invalid shared folder URI.');
  }
  final uri = Uri.tryParse(value);
  if (uri == null) throw const FormatException('Invalid shared folder URI.');
  _checkUri(uri, authority: authority);
  return uri;
}

void _checkUri(Uri uri, {String? authority}) {
  if (uri.scheme != 'content' ||
      uri.authority.isEmpty ||
      uri.userInfo.isNotEmpty ||
      uri.hasFragment ||
      (authority != null && uri.authority != authority)) {
    throw const FormatException('Invalid shared folder URI.');
  }
}

class _Entry {
  const _Entry(this.uri, this.size, this.sha256);
  final Uri uri;
  final int size;
  final String sha256;
}

class _Install {
  const _Install(this.tree, this.model, this.files);
  final Uri tree;
  final String model;
  final Map<String, _Entry> files;
}

class SharedModelInventoryStore {
  SharedModelInventoryStore(this.file);
  final File file;

  Future<SharedModelInventory> load() async {
    try {
      return SharedModelInventory.fromJson(
        jsonDecode(await file.readAsString()),
      );
    } on PathNotFoundException {
      return SharedModelInventory.empty();
    }
  }

  Future<void> save(SharedModelInventory inventory) async {
    final data = inventory.toJson();
    SharedModelInventory.fromJson(data);
    final parent = file.absolute.parent;
    await parent.create(recursive: true);
    final temporary = await parent.createTemp('.shared-models-');
    try {
      final staged = File('${temporary.path}/inventory.json');
      await staged.writeAsString(jsonEncode(data), flush: true);
      await staged.rename(file.absolute.path);
    } finally {
      await temporary.delete(recursive: true);
    }
  }
}
