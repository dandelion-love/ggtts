import 'android_shared_model_storage.dart';
import 'manual_model_binding.dart';
import 'shared_model_binding.dart';
import 'verified_model_transfer.dart';

/// Open any manual documents and the published release as one ownership unit.
/// A failure at any stage releases every lease already acquired.
Future<Map<String, Object?>> bindAndroidModelDocuments({
  required Map<String, Object?> document,
  required Future<SharedModelLeaseHandle> Function(Map<String, Uri>) openManual,
  required Future<Map<String, Object?>> Function(
    Map<String, Object?>,
    void Function(Future<void> Function()),
  )
  bindPublished,
  required void Function(Future<void> Function()) adopt,
  required bool Function() cancelled,
}) async {
  final releases = <Future<void> Function()>[];
  Future<void> releaseAll() async {
    Object? failure;
    for (final release in releases.reversed) {
      try {
        await release();
      } catch (error) {
        failure ??= error;
      }
    }
    if (failure != null) throw failure;
  }

  try {
    final load = document['load'] as Map;
    final documents = <String, Uri>{};
    for (final role in ['model', 'codec', 'voice']) {
      final value = load[role];
      if (value is String && value.startsWith('content://')) {
        documents[role] = Uri.parse(value);
      }
    }
    if (documents.isNotEmpty) {
      final lease = await openManual(documents);
      document = await bindManualModelLease(
        document: document,
        selected: documents,
        lease: lease,
        adopt: releases.add,
      );
    }
    if (cancelled()) throw const ModelTransferCancelled();
    document = await bindPublished(document, releases.add);
    if (cancelled()) throw const ModelTransferCancelled();
    if (releases.isNotEmpty) adopt(releaseAll);
    return document;
  } catch (error, stack) {
    try {
      await releaseAll();
    } catch (cleanup) {
      Error.throwWithStackTrace(
        SharedModelLeaseCleanupFailure(error, cleanup),
        stack,
      );
    }
    Error.throwWithStackTrace(error, stack);
  }
}
