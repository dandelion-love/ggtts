import 'dart:convert';

import 'android_shared_model_storage.dart';
import 'shared_model_binding.dart';

/// Replace only the selected provider documents in a detached load document.
/// The adopter owns the lease after success; descriptor paths stay in memory.
Future<Map<String, Object?>> bindManualModelLease({
  required Map<String, Object?> document,
  required Map<String, Uri> selected,
  required SharedModelLeaseHandle lease,
  required void Function(Future<void> Function()) adopt,
}) async {
  try {
    if (selected.isEmpty ||
        selected.length != lease.paths.length ||
        !lease.paths.keys.toSet().containsAll(selected.keys)) {
      throw StateError('The document lease does not match the selection.');
    }
    final copy = Map<String, Object?>.from(
      jsonDecode(jsonEncode(document)) as Map,
    );
    final load = copy['load'];
    if (load is! Map) throw StateError('The load settings are unavailable.');
    for (final role in ['model', 'codec', 'voice']) {
      final value = load[role];
      if (value is String &&
          value.startsWith('content://') &&
          !selected.containsKey(role)) {
        throw StateError('A selected document has no lease.');
      }
    }
    final seen = <String>{};
    for (final entry in selected.entries) {
      final path = lease.paths[entry.key];
      if (!const {'model', 'codec', 'voice'}.contains(entry.key) ||
          entry.value.scheme != 'content' ||
          entry.value.authority.isEmpty ||
          entry.value.userInfo.isNotEmpty ||
          entry.value.hasFragment ||
          load[entry.key] != entry.value.toString() ||
          path == null ||
          !RegExp(r'^/proc/self/fd/[0-9]+$').hasMatch(path) ||
          !seen.add(path)) {
        throw StateError('The manual model selection changed or is invalid.');
      }
      load[entry.key] = path;
    }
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
