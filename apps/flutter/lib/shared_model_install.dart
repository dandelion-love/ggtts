import 'dart:async';
import 'dart:io';

import 'package:crypto/crypto.dart';
import 'package:flutter/foundation.dart' show debugPrint, visibleForTesting;

import 'android_shared_model_storage.dart';
import 'device_room.dart';
import 'device_profile.dart';
import 'model_catalog.dart';
import 'shared_model_inventory.dart';
import 'verified_model_transfer.dart';

/// The bytes of [file] from byte [from] on. A source asked for a later start
/// that can only give the whole file throws [ModelRangeRefused].
typedef ModelSource = Stream<List<int>> Function(
  PublishedModelFile file,
  ModelTransferCancellation cancellation, {
  int from,
});

/// The source could not continue from the kept bytes (a server that ignores
/// Range, or a `Content-Range` that does not match): start again from zero.
class ModelRangeRefused implements Exception {
  const ModelRangeRefused(this.reason);
  final String reason;
  @override
  String toString() => 'Model download cannot continue: $reason';
}

typedef ModelDestination = Future<ModelWriteTransaction> Function(
  Uri tree,
  PublishedModelFile file,
);

/// Recover provider documents after an app reinstall or a folder change.
/// The platform returns a URI only after checking the published length and
/// digest. Persist each hit independently so a retry can resume offline.
Future<SharedModelInventory> recoverSharedModel({
  required SharedModelInventoryStore store,
  required SharedModelInventory inventory,
  required Uri tree,
  required PublishedModel model,
  required SharedInstallPlan plan,
  required bool fetchOptional,
  required bool Function() stopped,
  Future<Uri?> Function(Uri, PublishedModelFile) find = findVerifiedSharedModel,
}) async {
  if (!fetchOptional && inventory.documentsFor(tree, model) != null) {
    return inventory;
  }
  for (final file in inventory.missingFilesFor(tree, model)) {
    if (!plan.fetches(file, asked: fetchOptional)) continue;
    if (stopped()) throw const ModelTransferCancelled();
    final uri = await find(tree, file);
    if (stopped()) throw const ModelTransferCancelled();
    if (uri == null) continue;
    inventory = inventory.record(tree, model, file, uri);
    await store.save(inventory);
  }
  return inventory;
}

/// Download each missing, pinned file into the user's shared folder. Each
/// published document is recorded before moving on to the next file. With
/// `wants`, a file it refuses is not fetched: the device profile's choice of
/// optional files (#830).
Future<SharedModelInventory> installSharedModel({
  required SharedModelInventoryStore store,
  required SharedModelInventory inventory,
  required Uri tree,
  required PublishedModel model,
  required ModelTransferCancellation cancellation,
  ModelSource source = httpsModelSource,
  ModelDestination destination = _androidDestination,
  void Function(PublishedModelFile file, int received, int total)? onProgress,

  /// The bytes of every file this install fetches, together: received, and the
  /// total.
  void Function(int received, int total)? onOverall,
  bool Function(PublishedModelFile file)? wants,
  Future<void> Function(Uri tree)? retirePartials,
}) async {
  if (cancellation.isCancelled) throw const ModelTransferCancelled();
  // Partials an interrupted download kept for a model no longer offered are
  // deleted here. Cleanup never stands between the user and their model.
  if (retirePartials != null) {
    try {
      await retirePartials(tree);
    } catch (error) {
      debugPrint('ggtts: kept partial cleanup failed: $error');
    }
  }
  final missing = [
    for (final file in inventory.missingFilesFor(tree, model))
      if (wants == null || wants(file)) file,
  ];
  final overall = missing.fold(0, (sum, file) => sum + file.sizeBytes);
  var finished = 0;
  for (final file in missing) {
    if (cancellation.isCancelled) throw const ModelTransferCancelled();
    Future<Uri> attempt() async {
      final transaction = await destination(tree, file);
      final from = transaction is ResumableModelWriteTransaction
          ? transaction.kept
          : 0;
      try {
        return await transferVerifiedModel(
          file: file,
          // Defer even a synchronously throwing source until the transfer owns
          // cleanup of the temporary destination.
          source: (() async* {
            yield* source(file, cancellation, from: from);
          })(),
          transaction: transaction,
          cancellation: cancellation,
          onProgress: (received, total) {
            onProgress?.call(file, received, total);
            onOverall?.call(finished + received, overall);
          },
        );
      } on ModelDownloadInterrupted catch (error, stack) {
        // Said of the whole download, as its progress was.
        Error.throwWithStackTrace(
          ModelDownloadInterrupted(
            finished + error.received,
            overall,
            error.cause,
          ),
          stack,
        );
      } catch (error, stack) {
        // A continued transfer that could not continue, or whose kept bytes
        // turned out not to belong to this file, is retried once from zero:
        // the failed transfer has already deleted its bytes.
        if (from > 0 &&
            error is! ModelTransferCancelled &&
            error is! ModelTransferCleanupFailure &&
            !cancellation.isCancelled) {
          throw _RestartFromZero(error, stack);
        }
        rethrow;
      }
    }

    Uri uri;
    try {
      uri = await attempt();
    } on _RestartFromZero {
      if (cancellation.isCancelled) throw const ModelTransferCancelled();
      uri = await attempt();
    }
    finished += file.sizeBytes;
    inventory = inventory.record(tree, model, file, uri);
    await store.save(inventory);
    // Publication is atomic from the transfer's perspective. Record the
    // committed document before honoring a stop requested during verification
    // or publication, so the next attempt can reuse it safely.
    if (cancellation.isCancelled) throw const ModelTransferCancelled();
  }
  return inventory;
}

class _RestartFromZero implements Exception {
  const _RestartFromZero(this.cause, this.stack);
  final Object cause;
  final StackTrace stack;
}

Future<ModelWriteTransaction> _androidDestination(
  Uri tree,
  PublishedModelFile file,
) => AndroidSharedModelTransaction.begin(
  tree: tree,
  file: file,
  resumable: true,
);

/// Prefer an existing engine cache file if its bytes still match the release.
/// The transfer checks the pin again while copying, so replacement between
/// this probe and the copy cannot publish a different file.
ModelSource preferCachedModelSource(
  Directory cache, {
  ModelSource fallback = httpsModelSource,
}) => (file, cancellation, {int from = 0}) async* {
  if (!RegExp(r'^[0-9a-f]{64}$').hasMatch(file.sha256) ||
      !RegExp(r'^[A-Za-z0-9][A-Za-z0-9._-]{0,255}$').hasMatch(file.filename)) {
    throw const FormatException('Invalid model cache entry.');
  }
  final cached = File('${cache.path}/models/${file.sha256}/${file.filename}');
  var valid = false;
  try {
    if (await cached.length() == file.sizeBytes) {
      final iterator = StreamIterator(sha256.bind(cached.openRead()));
      unawaited(
        cancellation.whenCancelled.then((_) async {
          try {
            await iterator.cancel();
          } catch (_) {
            /* transfer reports cancellation */
          }
        }),
      );
      try {
        valid =
            await iterator.moveNext() &&
            iterator.current.toString() == file.sha256;
      } finally {
        await iterator.cancel();
      }
    }
  } on FileSystemException {
    // A missing or unreadable cache is a normal first installation.
  }
  if (cancellation.isCancelled) throw const ModelTransferCancelled();
  if (valid) {
    yield* cached.openRead(from);
  } else {
    yield* fallback(file, cancellation, from: from);
  }
};

/// Follow Hugging Face's CDN redirects only over HTTPS. The exact bytes remain
/// subject to the catalog's size and SHA-256 pins before they are published.
Stream<List<int>> httpsModelSource(
  PublishedModelFile file,
  ModelTransferCancellation cancellation, {
  int from = 0,
}) => _fetchModel(
  file,
  cancellation,
  from,
  allowed: (uri) =>
      uri.scheme == 'https' &&
      uri.host.isNotEmpty &&
      uri.userInfo.isEmpty &&
      !uri.hasFragment,
);

/// [httpsModelSource] against a local test server: plain HTTP, and only to the
/// loopback address. The shipped source stays HTTPS only.
@visibleForTesting
Stream<List<int>> loopbackModelSource(
  PublishedModelFile file,
  ModelTransferCancellation cancellation, {
  int from = 0,
}) => _fetchModel(
  file,
  cancellation,
  from,
  allowed: (uri) =>
      uri.scheme == 'http' &&
      uri.host == InternetAddress.loopbackIPv4.address &&
      uri.userInfo.isEmpty,
);

/// `bytes <from>-<size - 1>/<size>`, the only answer that continues the file.
bool _continues(String? range, int from, int size) =>
    range == 'bytes $from-${size - 1}/$size';

Stream<List<int>> _fetchModel(
  PublishedModelFile file,
  ModelTransferCancellation cancellation,
  int from, {
  required bool Function(Uri uri) allowed,
}) async* {
  if (from < 0 || from >= file.sizeBytes) {
    throw ArgumentError.value(from, 'from', 'Outside the pinned file');
  }
  final client = HttpClient();
  // Pins describe the repository bytes, not a transparently decompressed body.
  client.autoUncompress = false;
  unawaited(cancellation.whenCancelled.then((_) => client.close(force: true)));
  try {
    var uri = file.url;
    for (var redirects = 0; redirects <= 5; redirects++) {
      if (cancellation.isCancelled) throw const ModelTransferCancelled();
      if (!allowed(uri)) {
        throw const FormatException('Invalid model download URL.');
      }
      final request = await client.getUrl(uri);
      request.followRedirects = false;
      request.headers.set(HttpHeaders.acceptEncodingHeader, 'identity');
      if (from > 0)
        request.headers.set(HttpHeaders.rangeHeader, 'bytes=$from-');
      final response = await request.close();
      if (response.isRedirect) {
        final location = response.headers.value(HttpHeaders.locationHeader);
        await response.drain<void>();
        if (location == null || redirects == 5) {
          throw const ModelDownloadRefused('Invalid model download redirect.');
        }
        uri = uri.resolve(location);
        continue;
      }
      if (from > 0) {
        // Continue only on a 206 for exactly the rest of the file. A server
        // that sends the whole file (200) or another range cannot continue it.
        final range = response.headers.value(HttpHeaders.contentRangeHeader);
        if (response.statusCode != HttpStatus.partialContent ||
            !_continues(range, from, file.sizeBytes) ||
            (response.contentLength >= 0 &&
                response.contentLength != file.sizeBytes - from)) {
          await response.drain<void>().catchError((_) {});
          throw ModelRangeRefused(
            '${response.statusCode} ${range ?? 'without Content-Range'}',
          );
        }
        yield* response;
        return;
      }
      if (response.statusCode != HttpStatus.ok) {
        throw ModelDownloadRefused(
          'Model download failed (${response.statusCode}).',
        );
      }
      if (response.contentLength >= 0 &&
          response.contentLength != file.sizeBytes) {
        throw const FormatException(
          'Model download size does not match its catalog.',
        );
      }
      yield* response;
      return;
    }
    throw const ModelDownloadRefused('Too many model download redirects.');
  } finally {
    client.close(force: true);
  }
}

/// What [installForProfile] did: the inventory after it, the roles it wrote
/// into the folder, and the bytes the faster-decoder offer should show.
class ProfileInstall {
  const ProfileInstall({
    required this.inventory,
    required this.written,
    required this.offerBytes,
    this.needsDownload = false,
    this.storage = RoomCheck.notNeeded,
  });
  final SharedModelInventory inventory;
  final List<String> written;
  final int offerBytes;

  /// Offline, and the install lacks a file it needs: nothing was fetched.
  final bool needsDownload;

  /// How the free-storage check before the fetch ended.
  final RoomCheck storage;
}

/// The shared-folder install's decisions for one load (#830), apart from the
/// page so they can be tested: whether to fetch, which files (`plan`), and the
/// offer. `fetchOptional` is the offer's button or Optimize; `reconfigure` is
/// Optimize, whose failed configure must not fetch the optional export.
/// `install` runs the fetch with the filter, normally [installSharedModel].
/// Before a fetch, `freeBytes` (the folder's free space, null where the
/// platform cannot say) is compared with the size of the files to fetch: too
/// little throws [ModelStorageTooSmall] with both figures and fetches nothing.
Future<ProfileInstall> installForProfile({
  required SharedModelInventory inventory,
  required Uri tree,
  required PublishedModel model,
  required SharedInstallPlan plan,
  required bool fetchOptional,
  required bool reconfigure,
  required bool offline,
  required Future<SharedModelInventory> Function(
    bool Function(PublishedModelFile file) wants,
  )
  install,
  Future<int?> Function()? freeBytes,
}) async {
  var storage = RoomCheck.notNeeded;
  final asked = fetchOptional && !reconfigure;
  bool wants(PublishedModelFile file) => plan.fetches(file, asked: asked);
  final before = {
    for (final f in inventory.missingFilesFor(tree, model)) f.role,
  };
  final fetch =
      inventory.documentsFor(tree, model) == null ||
      (fetchOptional && inventory.missingFilesFor(tree, model).any(wants));
  if (fetch) {
    if (offline) {
      return ProfileInstall(
        inventory: inventory,
        written: const [],
        offerBytes: 0,
        needsDownload: true,
      );
    }
    final needed = inventory
        .missingFilesFor(tree, model)
        .where(wants)
        .fold<int>(0, (sum, f) => sum + f.sizeBytes);
    if (freeBytes != null && needed > 0) {
      final free = await freeBytes();
      if (free != null && free < needed) {
        throw ModelStorageTooSmall(needed, free);
      }
      storage = free == null ? RoomCheck.skipped : RoomCheck.passed;
    }
    inventory = await install(wants);
  }
  final missing = inventory.missingFilesFor(tree, model).toList();
  final after = {for (final f in missing) f.role};
  return ProfileInstall(
    inventory: inventory,
    written: [
      for (final role in before)
        if (!after.contains(role)) role,
    ],
    offerBytes: missing
        .where(plan.offers)
        .fold<int>(0, (sum, f) => sum + f.sizeBytes),
    storage: storage,
  );
}
