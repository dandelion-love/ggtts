import 'dart:io';
import 'dart:isolate';

import 'package:crypto/crypto.dart';
import 'package:file_selector/file_selector.dart';
import 'package:flutter/services.dart';

import 'model_catalog.dart';

/// Select a model file. Android retains access to the selected document;
/// desktop platforms return the selected filesystem path.
Future<String?> pickModelFile(String kind) async {
  if (!const ['model', 'codec', 'voice'].contains(kind)) {
    throw ArgumentError.value(kind, 'kind');
  }
  if (Platform.isAndroid) {
    return const MethodChannel('ggtts/model_picker')
        .invokeMethod<String>('pickDocument', {'kind': kind});
  }
  if (Platform.isLinux || Platform.isWindows || Platform.isMacOS) {
    final file = await openFile(
      acceptedTypeGroups: [
        XTypeGroup(
          label: kind == 'voice' ? 'Voice JSON' : 'GGUF model',
          extensions: [kind == 'voice' ? 'json' : 'gguf'],
        ),
      ],
    );
    return file?.path;
  }
  throw UnsupportedError('File selection is unavailable on this platform.');
}

/// A picked file has a published file's name but not its content.
class ModelFileMismatch implements Exception {
  const ModelFileMismatch(this.name);
  final String name;
}

/// What a picked file is, asked of Android or the file system.
class PickedFile {
  const PickedFile();
  static const _channel = MethodChannel('ggtts/model_picker');

  /// Without a name where the document's provider does not tell it.
  Future<({String? name, int? size})> describe(String selected) async {
    if (selected.startsWith('content://')) {
      try {
        final found = await _channel.invokeMapMethod<String, Object?>(
          'describe',
          {'uri': selected},
        );
        return (name: found?['name'] as String?, size: found?['size'] as int?);
      } on PlatformException {
        return (name: null, size: null);
      } on MissingPluginException {
        return (name: null, size: null);
      }
    }
    return (name: Uri.file(selected).pathSegments.lastOrNull, size: null);
  }

  Future<String> digest(String selected) async =>
      selected.startsWith('content://')
      ? (await _channel.invokeMethod<String>('sha256', {'uri': selected}))!
      : await Isolate.run(
          () async => '${await sha256.bind(File(selected).openRead()).first}',
        );
}

/// Compares a picked file with the published file of its name (#1544), and
/// throws [ModelFileMismatch] where they differ. Only for the files of the
/// 1.7B releases: other models' names are also what ggtts's own conversion
/// guides call a file that someone makes, which is rightly different. A file
/// with another name is not read. Two releases may publish different files
/// under one name: either will do.
Future<void> checkPickedModelFile(
  String selected,
  List<PublishedModel> models, [
  PickedFile file = const PickedFile(),
]) async {
  final (:name, :size) = await file.describe(selected);
  final published = [
    for (final model in models)
      for (final f in model.files ?? const <PublishedModelFile>[])
        if (f.filename == name) f,
  ];
  final checked = models.any(
    (model) =>
        model.id.startsWith('hk-cantonese-1.7b') &&
        (model.files?.any((f) => f.filename == name) ?? false),
  );
  if (name == null || !checked) return;
  if (size != null && !published.any((f) => f.sizeBytes == size)) {
    throw ModelFileMismatch(name);
  }
  final digest = await file.digest(selected);
  if (!published.any((f) => f.sha256 == digest)) throw ModelFileMismatch(name);
}

/// Keep documents referenced by saved settings and release newly acquired,
/// unsaved grants. Previously held grants are never released by the picker.
Future<void> settleModelDocumentGrants(Set<String> keep) async {
  if (!Platform.isAndroid) return;
  await const MethodChannel('ggtts/model_picker')
      .invokeMethod<void>('settleDocuments', {'keep': keep.toList()});
}
