import 'dart:async';
import 'dart:io';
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

/// A transaction that can continue from bytes an earlier, interrupted
/// transfer of the same pinned file kept. Its [commit] must verify every
/// stored byte against the pin, because the transfer's own hash never saw the
/// kept ones.
abstract interface class ResumableModelWriteTransaction
    implements ModelWriteTransaction {
  /// The bytes already in place, which the transfer continues after.
  int get kept;

  /// Close and leave the bytes written so far, for a later transfer.
  Future<void> keep();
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

/// The download stopped before the whole file arrived: the connection closed
/// or dropped, or the body ended short of the pinned size. Unlike a failure,
/// nothing is wrong with the model or its source, so downloading again can
/// succeed. The partial file is removed as for any failed transfer.
class ModelDownloadInterrupted implements Exception {
  const ModelDownloadInterrupted(this.received, this.total, [this.cause]);
  final int received, total;
  final Object? cause;

  /// The reader's message, in the English every reader message starts as
  /// ([downloadMessage] gives the display language's).
  String get message =>
      'Download interrupted at ${wholeMb(received)} / ${wholeMb(total)} MB. '
      'Resume to continue from there.';

  @override
  String toString() =>
      'Model download interrupted at $received of $total bytes'
      '${cause == null ? '' : ': $cause'}';
}

/// Megabytes rounded to the nearest whole one, as the reader shows them.
int wholeMb(int bytes) => (bytes.clamp(0, 1 << 62) + 500000) ~/ 1000000;

/// The server refused the download (an HTTP error status or a bad redirect).
/// A failure, never an interruption: asking again gets the same answer.
class ModelDownloadRefused extends HttpException {
  const ModelDownloadRefused(super.message);
}

/// A source error that means the connection went away mid-transfer.
bool _interrupts(Object error) =>
    error is SocketException ||
    (error is HttpException && error is! ModelDownloadRefused);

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
  final kept = transaction is ResumableModelWriteTransaction
      ? transaction.kept
      : 0;
  var received = kept;
  try {
    if (file.sizeBytes <= 0 ||
        !RegExp(r'^[0-9a-f]{64}$').hasMatch(file.sha256)) {
      throw const FormatException('Invalid model pin');
    }
    if (kept < 0 || kept >= file.sizeBytes) {
      throw StateError('Invalid kept model bytes');
    }
    if (cancellation.isCancelled) throw const ModelTransferCancelled();
    if (kept > 0) onProgress?.call(kept, file.sizeBytes);
    while (await _next(iterator, cancellation, received, file.sizeBytes)) {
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
    if (received < file.sizeBytes) {
      throw ModelDownloadInterrupted(received, file.sizeBytes);
    }
    hash.close();
    // Continued after kept bytes, the hash here covers only the rest: the
    // transaction's commit verifies the whole stored file instead.
    if (received != file.sizeBytes ||
        (kept == 0 && receiver.value.toString() != file.sha256)) {
      throw const FormatException(
        'Model does not match its pinned size and SHA-256',
      );
    }
    if (cancellation.isCancelled) throw const ModelTransferCancelled();
    return await transaction.commit();
  } catch (error, stack) {
    try {
      // An interruption keeps what arrived, for Resume to continue from; any
      // other end deletes it.
      if (error is ModelDownloadInterrupted &&
          transaction is ResumableModelWriteTransaction &&
          received > 0) {
        await transaction.keep();
      } else {
        await transaction.abort();
      }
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

/// The source's next block, with a dropped connection reported as
/// [ModelDownloadInterrupted] at the bytes already received.
Future<bool> _next(
  StreamIterator<List<int>> iterator,
  ModelTransferCancellation cancellation,
  int received,
  int total,
) async {
  try {
    return await iterator.moveNext();
  } catch (error, stack) {
    if (cancellation.isCancelled || !_interrupts(error)) rethrow;
    Error.throwWithStackTrace(
      ModelDownloadInterrupted(received, total, error),
      stack,
    );
  }
}

final _interrupted = RegExp(
  r'^Download interrupted at ([0-9]+) / ([0-9]+) MB\. '
  r'Resume to continue from there\.$',
);

/// [ModelDownloadInterrupted.message] as its parts, for the display language;
/// null for any other message.
(String, String)? interruptedParts(String value) {
  final match = _interrupted.firstMatch(value);
  return match == null ? null : (match[1]!, match[2]!);
}
