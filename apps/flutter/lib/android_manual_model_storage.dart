import 'package:flutter/services.dart';

import 'android_shared_model_storage.dart';
import 'verified_model_transfer.dart';

/// A user-selected document remains in its provider. Descriptor paths exist
/// only while this lease is held and must never be persisted in settings.
class AndroidManualModelLease implements SharedModelLeaseHandle {
  AndroidManualModelLease._(this._channel, this._token, this.paths);
  final MethodChannel _channel;
  final String _token;
  @override
  final Map<String, String> paths;
  @override
  Map<String, SharedModelPin> get pins => const {};
  bool _released = false;
  bool _releasing = false;

  static Future<AndroidManualModelLease> open({
    required Map<String, Uri> files,
    MethodChannel channel = const MethodChannel('ggtts/shared_model_storage'),
  }) async {
    if (files.isEmpty ||
        files.length > 3 ||
        files.entries.any(
          (entry) =>
              !const {'model', 'codec', 'voice'}.contains(entry.key) ||
              entry.value.scheme != 'content' ||
              entry.value.authority.isEmpty ||
              entry.value.userInfo.isNotEmpty ||
              entry.value.hasFragment,
        )) {
      throw ArgumentError('Invalid manual model documents.');
    }
    final raw = await channel.invokeMapMethod<Object?, Object?>(
      'openManualLease',
      {
        'files': [
          for (final entry in files.entries)
            {'role': entry.key, 'uri': entry.value.toString()},
        ],
      },
    );
    final token = raw?['token'];
    if (token is! String || !RegExp(r'^[0-9a-f-]{36}$').hasMatch(token)) {
      throw StateError('The document provider did not return a valid lease.');
    }
    try {
      final values = raw?['paths'];
      if (values is! Map || values.length != files.length) {
        throw const FormatException('Invalid descriptor lease.');
      }
      final paths = <String, String>{};
      for (final role in files.keys) {
        final value = values[role];
        if (value is! String ||
            !RegExp(r'^/proc/self/fd/[0-9]+$').hasMatch(value) ||
            paths.containsValue(value)) {
          throw const FormatException('Invalid descriptor lease.');
        }
        paths[role] = value;
      }
      await channel.invokeMethod<void>('claimManualLease', {'token': token});
      return AndroidManualModelLease._(channel, token, Map.unmodifiable(paths));
    } catch (error, stack) {
      try {
        await channel.invokeMethod<void>('releaseManualLease', {
          'token': token,
        });
      } catch (cleanup) {
        Error.throwWithStackTrace(
          ModelTransferCleanupFailure(error, cleanup),
          stack,
        );
      }
      Error.throwWithStackTrace(error, stack);
    }
  }

  @override
  Future<void> release() async {
    if (_released) return;
    if (_releasing) throw StateError('Model lease release is in progress.');
    _releasing = true;
    try {
      await _channel.invokeMethod<void>('releaseManualLease', {
        'token': _token,
      });
      _released = true;
    } finally {
      _releasing = false;
    }
  }
}
