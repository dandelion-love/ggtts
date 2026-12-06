import 'dart:convert';

import 'android_shared_model_storage.dart';
import 'model_catalog.dart';
import 'shared_model_legacy.dart';

/// Transfers ownership of a verified lease to the resident worker and returns
/// an in-memory load document. The returned descriptor paths must never be
/// persisted; the original document is left unchanged.
Future<Map<String, Object?>> bindSharedModelLease({
  required PublishedModel model,
  required SharedModelLeaseHandle lease,
  required Map<String, Object?> document,
  required void Function(Future<void> Function()) adopt,
}) async {
  try {
    final files = model.files;
    if (files == null || files.isEmpty) {
      throw StateError('Model file pins are unavailable.');
    }
    final expected = <String, PublishedModelFile>{};
    for (final file in files) {
      final role = switch (file.role) {
        'talker' => 'model',
        'model' => 'model',
        'codec' => 'codec',
        // The codec's LiteRT export: the engine's catalog lists it on an
        // Android LiteRT build (#818).
        'codec_litert' => 'codec_litert',
        _ => throw StateError('Unsupported published model file role.'),
      };
      // An optional file the install lacks is not bound: the codec then
      // decodes on ggml.
      if (file.optional && !lease.paths.containsKey(role)) continue;
      if (expected.containsKey(role)) {
        throw StateError('Ambiguous published model files.');
      }
      expected[role] = file;
    }
    if (!expected.containsKey('model')) {
      throw StateError('Published model has no model file.');
    }
    final allowed = {...expected.keys, if (model.requiresVoice) 'voice'};
    if (!lease.paths.keys.toSet().containsAll(expected.keys) ||
        lease.paths.keys.any((role) => !allowed.contains(role))) {
      throw StateError('The shared model lease does not match this release.');
    }
    if (lease.pins.keys.toSet().length != lease.paths.length ||
        !lease.pins.keys.toSet().containsAll(lease.paths.keys)) {
      throw StateError('The shared model lease has incomplete pins.');
    }
    for (final entry in expected.entries) {
      final pin = lease.pins[entry.key];
      if (pin == null ||
          ((pin.sizeBytes != entry.value.sizeBytes ||
                  pin.sha256 != entry.value.sha256) &&
              legacyDecoderFile(entry.value, pin.sizeBytes, pin.sha256) ==
                  null)) {
        throw StateError('The shared model files do not match this release.');
      }
    }
    final seen = <String>{};
    for (final path in lease.paths.values) {
      if (!RegExp(r'^/proc/self/fd/[0-9]+$').hasMatch(path) ||
          !seen.add(path)) {
        throw StateError('Invalid shared model descriptor.');
      }
    }
    final copy = Map<String, Object?>.from(
      jsonDecode(jsonEncode(document)) as Map,
    );
    final load = Map<String, Object?>.from((copy['load'] as Map?) ?? {});
    final selected = load['model'];
    if (selected != model.id &&
        !(model.isDefault && (selected == null || selected == ''))) {
      throw StateError('The selected model changed before loading.');
    }
    final engine = load['engine'];
    if (engine != null && engine != 'auto' && engine != model.engine) {
      throw StateError('The selected engine changed before loading.');
    }
    load['engine'] = model.engine;
    for (final entry in lease.paths.entries) {
      // A LiteRT file the person chose in Settings stays theirs, and a load
      // that names a runtime the export is not for (ggml, litert-cpu) never
      // gets it: the engine would refuse it.
      if (entry.key == 'codec_litert') {
        final pin = model.files?.where((f) => f.role == 'codec_litert');
        if (pin != null && pin.isNotEmpty && !pin.first.usedBy(load)) {
          continue;
        }
        load.putIfAbsent(entry.key, () => entry.value);
      } else {
        load[entry.key] = entry.value;
      }
    }
    if (model.requiresVoice &&
        (load['voice'] is! String || (load['voice'] as String).isEmpty)) {
      throw StateError('This model requires a prepared reference voice.');
    }
    if (load['speaker'] == null &&
        model.voices > 0 &&
        model.defaultSpeaker == null) {
      throw StateError('The published model default voice is unavailable.');
    }
    if (load['speaker'] == null && model.defaultSpeaker != null) {
      load['speaker'] = model.defaultSpeaker;
    }
    copy['load'] = load;
    // The adopter must either accept ownership synchronously or throw without
    // retaining it. Nothing after adoption may fail before returning.
    adopt(lease.release);
    return copy;
  } catch (error, stack) {
    try {
      await lease.release();
    } catch (cleanup) {
      Error.throwWithStackTrace(
        SharedModelLeaseCleanupFailure(error, cleanup),
        stack,
      );
    }
    Error.throwWithStackTrace(error, stack);
  }
}

class SharedModelLeaseCleanupFailure implements Exception {
  const SharedModelLeaseCleanupFailure(this.cause, this.cleanup);
  final Object cause, cleanup;
  @override
  String toString() =>
      'Shared model binding failed: $cause; lease cleanup failed: $cleanup';
}

/// Apply a still-held lease to a fresh per-read load document. The reader may
/// change the speaker between reads, but must continue using the same files.
void applySharedModelForRead(
  Map<String, Object?> document,
  Map<String, Object?> bound, {
  String? speaker,
}) {
  final shared = bound['load'];
  final target = document['load'];
  if (shared is! Map || target is! Map) {
    throw StateError('Shared model load document is unavailable.');
  }
  for (final key in ['model', 'codec', 'codec_litert', 'voice', 'engine']) {
    if (shared.containsKey(key)) target[key] = shared[key];
  }
  if (speaker == null && shared['speaker'] != null) {
    target['speaker'] = shared['speaker'];
  }
}

/// Make a read's `load.offline` match the prepared model's, so the resident
/// engine sees the document it was prepared with and is reused, not reloaded.
/// A model prepared from "Download model" is online and a read composes
/// offline, and that one key used to reload the engine on the first read (a
/// LiteRT GPU decoder then compiles again). A read whose render names
/// `render.steer` keeps its own value: a typed steering URL resolves under the
/// read's `offline`, so it must never inherit an online prepare's permission to
/// download.
void matchPreparedOffline(
  Map<String, Object?> load,
  Map<String, Object?> render,
  bool? preparedOffline,
) {
  final target = load['load'];
  final options = render['render'];
  if (preparedOffline == null || target is! Map) return;
  if (options is Map && options['steer'] != null) return;
  target['offline'] = preparedOffline;
}
