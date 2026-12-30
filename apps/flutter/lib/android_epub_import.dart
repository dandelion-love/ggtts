import 'dart:async';

import 'package:flutter/services.dart';

import 'android_epub_inspection.dart';
import 'epub_import.dart';

/// Coordinates only frontend selection and ownership. The shared native
/// inspector is the sole EPUB parser; an owned snapshot survives cancellation
/// until inspection has actually returned.
class EpubSnapshotCleanupException implements Exception {
  EpubSnapshotCleanupException([this.primary]);
  final Object? primary;
  @override
  String toString() => primary == null
      ? 'Could not remove the temporary EPUB snapshot.'
      : '$primary; could not remove the temporary EPUB snapshot.';
}

class EpubCancellationException implements Exception {
  EpubCancellationException(this.failures);
  final List<Object> failures;
  @override
  String toString() =>
      'Could not fully signal EPUB cancellation: ${failures.join('; ')}';
}

class AndroidEpubImport {
  AndroidEpubImport({
    Future<Map<String, Object?>?> Function()? pick,
    Future<bool?> Function(String)? release,
    Future<void> Function()? cancelPicker,
    AndroidEpubInspection Function()? inspector,
    this.keep,
  }) : _pick =
           pick ?? (() => _channel.invokeMapMethod<String, Object?>('pick')),
       _release =
           release ??
           ((handle) =>
               _channel.invokeMethod<bool>('release', {'handle': handle})),
       _cancelPicker =
           cancelPicker ?? (() => _channel.invokeMethod<void>('cancel')),
       _inspector = inspector ?? AndroidEpubInspection.new;

  static const _channel = MethodChannel('ggtts/epub_picker');

  /// Copies a readable book's snapshot before it is released, so that the open
  /// book can be exported. The copy is made whether or not the import is then
  /// stopped, so the caller drops one it does not use.
  Future<void> Function(String path)? keep;
  final Future<Map<String, Object?>?> Function() _pick;
  final Future<bool?> Function(String) _release;
  final Future<void> Function() _cancelPicker;
  final AndroidEpubInspection Function() _inspector;
  AndroidEpubInspection? _activeInspection;
  bool _cancelled = false;
  bool _running = false;
  bool _started = false;

  Future<ImportedBook?> run() async {
    if (_running || _started) throw StateError('EPUB import is one-shot.');
    _running = true;
    _started = true;
    String? handle;
    ImportedBook? book;
    Object? failure;
    StackTrace? trace;
    try {
      final selected = await _pick();
      if (selected != null) {
        handle = selected['handle'] as String;
        final path = selected['path'] as String;
        if (!_cancelled) {
          final inspection = _inspector();
          _activeInspection = inspection;
          book = await inspection.inspect(path);
          if (!_cancelled) await keep?.call(path);
        }
      }
    } catch (error, stack) {
      failure = error;
      trace = stack;
    }
    _activeInspection = null;
    if (handle != null) {
      try {
        if (await _release(handle) != true) {
          throw EpubSnapshotCleanupException();
        }
      } catch (_, stack) {
        failure = EpubSnapshotCleanupException(failure);
        trace ??= stack;
      }
    }
    _running = false;
    if (failure != null) Error.throwWithStackTrace(failure, trace!);
    return _cancelled ? null : book;
  }

  Future<void> cancel() async {
    _cancelled = true;
    final failures = <Object>[];
    try {
      _activeInspection?.cancel();
    } catch (error) {
      failures.add(error);
    }
    try {
      await _cancelPicker();
    } catch (error) {
      failures.add(error);
    }
    if (failures.isNotEmpty) throw EpubCancellationException(failures);
  }
}
