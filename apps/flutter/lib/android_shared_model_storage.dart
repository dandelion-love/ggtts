import 'dart:typed_data';

import 'package:flutter/services.dart';

import 'model_catalog.dart';
import 'verified_model_transfer.dart';

/// Opens Android's folder picker and retains read/write permission when granted.
Future<Uri?> chooseSharedModelFolder({
  MethodChannel channel = const MethodChannel('ggtts/shared_model_storage'),
  Uri? initialTree,
}) async {
  if (initialTree != null &&
      (initialTree.scheme != 'content' || initialTree.authority.isEmpty)) {
    throw ArgumentError('Invalid initial folder');
  }
  final value = await channel.invokeMethod<String>(
    'chooseFolder',
    initialTree == null ? null : {'initialTree': initialTree.toString()},
  );
  if (value == null) return null;
  final uri = Uri.tryParse(value);
  if (uri == null || uri.scheme != 'content' || uri.authority.isEmpty) {
    throw StateError('The folder picker returned an invalid URI.');
  }
  return uri;
}

/// Look only inside the selected tree. The Android reader verifies the pin
/// on a seekable descriptor before returning the document.
Future<Uri?> findVerifiedSharedModel(
  Uri tree,
  PublishedModelFile file, {
  MethodChannel channel = const MethodChannel('ggtts/shared_model_storage'),
}) async {
  final result = await channel.invokeMethod<String>('findVerified', {
    'tree': tree.toString(),
    'filename': file.filename,
    'size': file.sizeBytes,
    'sha256': file.sha256,
  });
  if (result == null) return null;
  final uri = Uri.parse(result);
  if (uri.scheme != 'content' || uri.authority != tree.authority) {
    throw StateError('The folder returned an invalid document.');
  }
  return uri;
}

/// What [retireKeptPartials] did: the kept partials it deleted, and those it
/// could not delete.
class RetiredPartials {
  const RetiredPartials(this.deleted, this.failed);
  final List<String> deleted;
  final List<String> failed;
}

/// Delete the partial downloads kept in [tree] whose pinned file is none of
/// [keep]. A partial a running transfer is writing is never deleted.
Future<RetiredPartials> retireKeptPartials({
  required Uri tree,
  required Iterable<PublishedModelFile> keep,
  MethodChannel channel = const MethodChannel('ggtts/shared_model_storage'),
}) async {
  if (tree.scheme != 'content' || tree.authority.isEmpty) {
    throw ArgumentError.value(tree, 'tree', 'Expected a document tree URI');
  }
  final result = await channel.invokeMapMethod<String, Object?>(
    'retirePartials',
    {
      'tree': tree.toString(),
      'keep': [
        for (final file in keep)
          {'size': file.sizeBytes, 'sha256': file.sha256},
      ],
    },
  );
  List<String> names(Object? value) =>
      value is List ? value.whereType<String>().toList() : const [];
  return RetiredPartials(names(result?['deleted']), names(result?['failed']));
}

class SharedModelDocument {
  const SharedModelDocument({
    required this.role,
    required this.uri,
    required this.pin,
  });
  final String role;
  final Uri uri;
  final PublishedModelFile pin;
}

abstract interface class SharedModelLeaseHandle {
  Map<String, String> get paths;
  Map<String, SharedModelPin> get pins;
  Future<void> release();
}

class SharedModelPin {
  const SharedModelPin(this.sizeBytes, this.sha256);
  final int sizeBytes;
  final String sha256;
}

/// Keeps verified provider descriptors alive. Never persist [paths]: they are
/// process-local and cease to be valid after [release] or process exit.
class AndroidSharedModelLease implements SharedModelLeaseHandle {
  AndroidSharedModelLease._(this._channel, this._token, this.paths, this.pins);
  final MethodChannel _channel;
  final String _token;
  @override
  final Map<String, String> paths;
  @override
  final Map<String, SharedModelPin> pins;
  bool _released = false;
  bool _releasing = false;

  static Future<AndroidSharedModelLease> open({
    required Uri tree,
    required List<SharedModelDocument> files,
    MethodChannel channel = const MethodChannel('ggtts/shared_model_storage'),
  }) async {
    if (tree.scheme != 'content' ||
        tree.authority.isEmpty ||
        files.isEmpty ||
        files.length > 4) {
      throw ArgumentError('Invalid shared model selection');
    }
    final roles = <String>{};
    for (final file in files) {
      if (!const {
            'model',
            'codec',
            'codec_litert',
            'voice',
          }.contains(file.role) ||
          !roles.add(file.role) ||
          file.uri.scheme != 'content' ||
          file.uri.authority != tree.authority ||
          file.pin.sizeBytes <= 0 ||
          !RegExp(r'^[0-9a-f]{64}$').hasMatch(file.pin.sha256)) {
        throw ArgumentError('Invalid shared model document');
      }
    }
    final raw = await channel.invokeMapMethod<Object?, Object?>('openLease', {
      'tree': tree.toString(),
      'files': [
        for (final file in files)
          {
            'role': file.role,
            'uri': file.uri.toString(),
            'size': file.pin.sizeBytes,
            'sha256': file.pin.sha256,
          },
      ],
    });
    final token = raw?['token'];
    if (token is! String || !RegExp(r'^[0-9a-f-]{36}$').hasMatch(token)) {
      throw StateError('The document provider did not return a valid lease.');
    }
    try {
      final values = raw?['paths'];
      if (values is! Map || values.length != roles.length)
        throw const FormatException('Invalid descriptor lease');
      final paths = <String, String>{};
      for (final role in roles) {
        final path = values[role];
        if (path is! String ||
            !RegExp(r'^/proc/self/fd/[0-9]+$').hasMatch(path) ||
            paths.containsValue(path)) {
          throw const FormatException('Invalid descriptor lease');
        }
        paths[role] = path;
      }
      await channel.invokeMethod<void>('claimLease', {'token': token});
      final pins = <String, SharedModelPin>{
        for (final file in files)
          file.role: SharedModelPin(file.pin.sizeBytes, file.pin.sha256),
      };
      return AndroidSharedModelLease._(
        channel,
        token,
        Map.unmodifiable(paths),
        Map.unmodifiable(pins),
      );
    } catch (error, stack) {
      try {
        await channel.invokeMethod<void>('releaseLease', {'token': token});
      } catch (cleanup) {
        Error.throwWithStackTrace(
          ModelTransferCleanupFailure(error, cleanup),
          stack,
        );
      }
      Error.throwWithStackTrace(error, stack);
    }
  }

  /// Call only after every native operation using [paths] has finished.
  @override
  Future<void> release() async {
    if (_released) return;
    if (_releasing) throw StateError('Model lease release is in progress.');
    _releasing = true;
    try {
      await _channel.invokeMethod<void>('releaseLease', {'token': _token});
      _released = true;
    } finally {
      _releasing = false;
    }
  }
}

/// A single temporary document in a user-granted Android document tree.
/// The native side independently verifies size and SHA-256 before publishing.
class AndroidSharedModelTransaction implements ResumableModelWriteTransaction {
  AndroidSharedModelTransaction._(
    this._channel,
    this._tree,
    this._token, [
    this.kept = 0,
  ]);
  final MethodChannel _channel;
  final Uri _tree;
  final String _token;

  /// The bytes an earlier interrupted transfer of this pin kept, which this
  /// one continues after. Zero unless begun resumable.
  @override
  final int kept;
  bool _closed = false;
  bool _busy = false;

  static Future<AndroidSharedModelTransaction> begin({
    required Uri tree,
    required PublishedModelFile file,
    MethodChannel channel = const MethodChannel('ggtts/shared_model_storage'),
    bool resumable = false,
  }) async {
    if (tree.scheme != 'content' || tree.authority.isEmpty) {
      throw ArgumentError.value(tree, 'tree', 'Expected a document tree URI');
    }
    if (resumable) {
      // The partial is named for the pin, so a retry in any later process
      // finds it, and a second writer of the same pin is refused.
      final begun = await channel.invokeMapMethod<String, Object?>('begin', {
        'tree': tree.toString(),
        'filename': file.filename,
        'size': file.sizeBytes,
        'sha256': file.sha256,
        'resumable': true,
      });
      final token = begun?['token'];
      final kept = begun?['kept'];
      if (token is! String ||
          !RegExp(r'^[0-9a-f-]{36}$').hasMatch(token) ||
          kept is! int ||
          kept < 0 ||
          kept >= file.sizeBytes) {
        throw StateError(
          'The document provider did not start a model transfer.',
        );
      }
      return AndroidSharedModelTransaction._(channel, tree, token, kept);
    }
    final token = await channel.invokeMethod<String>('begin', {
      'tree': tree.toString(),
      'filename': file.filename,
      'size': file.sizeBytes,
      'sha256': file.sha256,
    });
    if (token == null || !RegExp(r'^[0-9a-f-]{36}$').hasMatch(token)) {
      throw StateError('The document provider did not start a model transfer.');
    }
    return AndroidSharedModelTransaction._(channel, tree, token);
  }

  Future<T> _perform<T>(Future<T> Function() action) async {
    if (_closed || _busy) throw StateError('Model transfer is unavailable.');
    _busy = true;
    try {
      return await action();
    } finally {
      _busy = false;
    }
  }

  @override
  Future<void> write(Uint8List bytes) => _perform(() async {
    if (bytes.isEmpty || bytes.length > 1024 * 1024) {
      throw ArgumentError('Invalid model transfer block');
    }
    await _channel.invokeMethod<void>('write', {
      'token': _token,
      'bytes': bytes,
    });
  });

  @override
  Future<Uri> commit() => _perform(() async {
    final value = await _channel.invokeMethod<String>('commit', {
      'token': _token,
    });
    _closed = true;
    final result = value == null ? null : Uri.tryParse(value);
    if (result == null ||
        result.scheme != 'content' ||
        result.authority != _tree.authority) {
      throw StateError(
        'The document provider returned an invalid published URI.',
      );
    }
    return result;
  });

  @override
  Future<void> abort() => _end(keep: false);

  @override
  Future<void> keep() => _end(keep: true);

  Future<void> _end({required bool keep}) async {
    if (_closed) return;
    await _perform(() async {
      await _channel.invokeMethod<void>('abort', {
        'token': _token,
        if (keep) 'keep': true,
      });
      _closed = true;
    });
  }
}
