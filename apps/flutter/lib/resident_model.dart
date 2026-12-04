import 'dart:async';
import 'dart:convert';

/// Serializes access to one native model owned by a single worker isolate.
///
/// [load] receives a detached copy of the complete load document. A changed
/// document (including speaker, device, sampler or cache) replaces the model.
/// A file changed in place has the same document: callers must [invalidate].
/// Cancellation must be signalled independently while a native call blocks;
/// [cancelled] is checked again after load, before any operation can start.
class ResidentModel<T extends Object> {
  ResidentModel({required this.load, required this.release, this.onReplace});

  final FutureOr<T> Function(Map<String, Object?> document) load;

  /// Told the dotted keys whose values differ when a loaded model is replaced
  /// by a changed document (never the values, which can hold private paths),
  /// so a log can say why a read reloaded the engine.
  final void Function(List<String> changed)? onReplace;
  Map<String, Object?>? _document;
  final FutureOr<void> Function(T model) release;
  Future<void> _tail = Future<void>.value();
  Future<void>? _closeFuture;
  T? _model;
  String? _key;
  bool _closing = false;
  bool _poisoned = false;

  Future<R> _enqueue<R>(Future<R> Function() action) {
    final result = Completer<R>();
    _tail = _tail.then((_) async {
      try {
        result.complete(await action());
      } catch (error, stack) {
        result.completeError(error, stack);
      }
    });
    return result.future;
  }

  Future<void> _evict() async {
    final old = _model;
    _model = null;
    _key = null;
    _document = null;
    if (old != null) {
      try {
        await release(old);
      } catch (error, stack) {
        _poisoned = true;
        Error.throwWithStackTrace(ResidentReleaseFailure(error), stack);
      }
    }
  }

  Future<Never> _evictAfterFailure(Object error, StackTrace stack) async {
    try {
      await _evict();
    } catch (cleanup, cleanupStack) {
      throw ResidentCleanupFailure(
        error,
        stack,
        cleanup is ResidentReleaseFailure ? cleanup.cause : cleanup,
        cleanupStack,
      );
    }
    Error.throwWithStackTrace(error, stack);
  }

  /// Runs a preparation or render on the resident model in submission order.
  /// An operation error evicts the model so a later request cannot reuse a
  /// potentially invalid native handle. A caller may opt into retention for
  /// a specifically verified error; a failed decision still evicts.
  Future<R> use<R>(
    Map<String, Object?> document,
    FutureOr<R> Function(T model) action, {
    FutureOr<bool> Function()? cancelled,
    FutureOr<T> Function(Map<String, Object?> document)? open,
    FutureOr<bool> Function(Object error)? retainOnFailure,
  }) {
    if (_closing) return Future<R>.error(StateError('model worker is closing'));
    if (_poisoned) return Future<R>.error(const ResidentPoisoned());
    final snapshot = Map<String, Object?>.from(
      jsonDecode(jsonEncode(document)) as Map,
    );
    final key = jsonEncode(_canonical(snapshot));
    return _enqueue(() async {
      if (_poisoned) throw const ResidentPoisoned();
      Future<bool> interrupted() async {
        if (_closing) return true;
        final stopped = await (cancelled?.call() ?? false);
        return _closing || stopped;
      }

      if (await interrupted()) throw const ResidentStopped();
      if (_key != key || _model == null) {
        final previous = _document;
        if (_model != null && previous != null) {
          onReplace?.call(changedKeys(previous, snapshot));
        }
        await _evict();
        if (await interrupted()) throw const ResidentStopped();
        final value = await (open ?? load)(snapshot);
        _model = value;
        _key = key;
        _document = snapshot;
      }
      try {
        if (await interrupted()) throw const ResidentStopped();
      } catch (error, stack) {
        return _evictAfterFailure(error, stack);
      }
      try {
        final result = await action(_model as T);
        if (await interrupted()) throw const ResidentStopped();
        return result;
      } catch (error, stack) {
        var retain = false;
        if (!_closing && retainOnFailure != null) {
          try {
            retain = await retainOnFailure(error);
          } catch (_) {
            // An uncertain decision must keep the conservative eviction path.
          }
        }
        if (retain && !_closing) Error.throwWithStackTrace(error, stack);
        return _evictAfterFailure(error, stack);
      }
    });
  }

  /// Force a later reload when a file has been replaced at the same path.
  Future<void> invalidate() {
    if (_closing) {
      return Future<void>.error(StateError('model worker is closing'));
    }
    return _enqueue(() async {
      if (_poisoned) throw const ResidentPoisoned();
      await _evict();
    });
  }

  /// Wait for active work to return before releasing the model; idempotent.
  Future<void> close() {
    if (_closeFuture != null) return _closeFuture!;
    _closing = true;
    return _closeFuture = _enqueue(() async {
      if (_poisoned) throw const ResidentPoisoned();
      await _evict();
    });
  }
}

/// Both failures are retained when cleanup also fails after an operation.
class ResidentCleanupFailure implements Exception {
  const ResidentCleanupFailure(
    this.cause,
    this.causeStack,
    this.cleanup,
    this.cleanupStack,
  );
  final Object cause;
  final StackTrace causeStack;
  final Object cleanup;
  final StackTrace cleanupStack;

  @override
  String toString() => 'Operation failed: $cause; cleanup failed: $cleanup';
}

/// Release failed, so the native handle may still be live.
class ResidentReleaseFailure implements Exception {
  const ResidentReleaseFailure(this.cause);
  final Object cause;
  @override
  String toString() => 'Model release failed: $cause. Restart the app.';
}

class ResidentPoisoned implements Exception {
  const ResidentPoisoned();
  @override
  String toString() => 'Model cleanup could not be verified. Restart the app.';
}

class ResidentStopped implements Exception {
  const ResidentStopped();
}

Object? _canonical(Object? value) {
  if (value is Map) {
    final keys = value.keys.cast<String>().toList()..sort();
    return {for (final key in keys) key: _canonical(value[key])};
  }
  if (value is List) return value.map(_canonical).toList();
  return value;
}

/// The dotted keys whose values differ between two documents, sorted: a key in
/// only one of them, or a leaf whose JSON differs. Maps are walked; lists and
/// other values compare whole.
List<String> changedKeys(Map a, Map b, [String prefix = '']) {
  final out = <String>[];
  final keys = {...a.keys, ...b.keys}.map((k) => k.toString()).toList()..sort();
  for (final key in keys) {
    final path = prefix.isEmpty ? key : '$prefix.$key';
    final x = a[key], y = b[key];
    if (x is Map && y is Map) {
      out.addAll(changedKeys(x, y, path));
    } else if (!a.containsKey(key) ||
        !b.containsKey(key) ||
        jsonEncode(x) != jsonEncode(y)) {
      out.add(path);
    }
  }
  return out;
}
