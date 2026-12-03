import 'dart:async';
import 'dart:typed_data';

import 'package:crypto/crypto.dart';

import 'model_catalog.dart';

/// A destination owns a new temporary document. Commit must publish only that
/// document without damaging an existing published file; abort must remove it.
/// Provider-specific implementations must establish those guarantees before
/// using this interface. Write must not mutate the supplied bytes. Once commit
/// starts, cancellation cannot roll it back.
abstract interface class ModelWriteTransaction {
  Future<void> write(Uint8List bytes);
  Future<Uri> commit();
  Future<void> abort();
}

class ModelTransferCancellation {
  final _signal = Completer<void>();
  bool get isCancelled => _signal.isCompleted;
  Future<void> get whenCancelled => _signal.future;
  void cancel() {
    if (!_signal.isCompleted) _signal.complete();
  }
}

class ModelTransferCancelled implements Exception {
  const ModelTransferCancelled();
}

class ModelTransferCleanupFailure implements Exception {
  const ModelTransferCleanupFailure(this.cause, this.cleanup);
  final Object cause, cleanup;
  @override
  String toString() =>
      'Model transfer failed: $cause; temporary file cleanup failed: $cleanup';
}

/// A transfer failed and its newly created temporary document remains possible.
class ModelTemporaryFileCleanupFailure extends ModelTransferCleanupFailure {
  const ModelTemporaryFileCleanupFailure(super.cause, super.cleanup);
}

class _DigestReceiver implements Sink<Digest> {
  Digest? value;
  @override
  void add(Digest data) => value = data;
  @override
  void close() {}
}

/// Streams a pinned file into a temporary destination and publishes it only
/// after exact size and SHA-256 verification. This does not open a URL itself.
Future<Uri> transferVerifiedModel({
  required PublishedModelFile file,
  required Stream<List<int>> source,
  required ModelWriteTransaction transaction,
  required ModelTransferCancellation cancellation,
  void Function(int received, int total)? onProgress,
}) async {
  final iterator = StreamIterator<List<int>>(source);
  Future<void>? closeFuture;
  Future<void> closeIterator() => closeFuture ??= iterator.cancel();
  // Cancelling the iterator also interrupts a pending read from the source.
  unawaited(
    cancellation.whenCancelled.then((_) async {
      try {
        await closeIterator();
      } catch (_) {
        /* the transfer reports cleanup below */
      }
    }),
  );
  final receiver = _DigestReceiver();
  final hash = sha256.startChunkedConversion(receiver);
  var received = 0;
  try {
    if (file.sizeBytes <= 0 ||
        !RegExp(r'^[0-9a-f]{64}$').hasMatch(file.sha256)) {
      throw const FormatException('Invalid model pin');
    }
    if (cancellation.isCancelled) throw const ModelTransferCancelled();
    while (await iterator.moveNext()) {
      if (cancellation.isCancelled) throw const ModelTransferCancelled();
      final bytes = iterator.current;
      if (bytes.length > file.sizeBytes - received) {
        throw const FormatException('Model exceeds its pinned size');
      }
      if (bytes is! Uint8List && bytes.any((byte) => byte < 0 || byte > 255)) {
        throw const FormatException('Invalid model byte');
      }
      // Own the buffer across the asynchronous write: a source may reuse its
      // buffer after yielding. Bound our copy even for oversized source chunks.
      const blockSize = 1024 * 1024;
      for (var offset = 0; offset < bytes.length; offset += blockSize) {
        if (cancellation.isCancelled) throw const ModelTransferCancelled();
        final end = (offset + blockSize).clamp(0, bytes.length);
        final data = Uint8List.fromList(bytes.sublist(offset, end));
        hash.add(data);
        await transaction.write(data);
        if (cancellation.isCancelled) throw const ModelTransferCancelled();
        received += data.length;
        onProgress?.call(received, file.sizeBytes);
      }
    }
    await closeIterator();
    if (cancellation.isCancelled) throw const ModelTransferCancelled();
    hash.close();
    if (received != file.sizeBytes ||
        receiver.value.toString() != file.sha256) {
      throw const FormatException(
        'Model does not match its pinned size and SHA-256',
      );
    }
    if (cancellation.isCancelled) throw const ModelTransferCancelled();
    return await transaction.commit();
  } catch (error, stack) {
    try {
      await transaction.abort();
    } catch (cleanup) {
      Error.throwWithStackTrace(
        ModelTemporaryFileCleanupFailure(error, cleanup),
        stack,
      );
    }
    Error.throwWithStackTrace(error, stack);
  } finally {
    try {
      await closeIterator();
    } catch (_) {
      /* handled before commit or in the failure path */
    }
  }
}
