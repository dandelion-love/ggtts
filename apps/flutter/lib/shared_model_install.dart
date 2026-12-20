import 'dart:async';
import 'dart:io';

import 'package:crypto/crypto.dart';

import 'android_shared_model_storage.dart';
import 'device_room.dart';
import 'device_profile.dart';
import 'model_catalog.dart';
import 'shared_model_inventory.dart';
import 'verified_model_transfer.dart';

typedef ModelSource = Stream<List<int>> Function(
  PublishedModelFile file,
  ModelTransferCancellation cancellation,
);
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
  bool Function(PublishedModelFile file)? wants,
}) async {
  if (cancellation.isCancelled) throw const ModelTransferCancelled();
  for (final file in inventory.missingFilesFor(tree, model)) {
    if (wants != null && !wants(file)) continue;
    if (cancellation.isCancelled) throw const ModelTransferCancelled();
    final transaction = await destination(tree, file);
    final uri = await transferVerifiedModel(
      file: file,
      // Defer even a synchronously throwing source until the transfer owns
      // cleanup of the temporary destination.
      source: (() async* {
        yield* source(file, cancellation);
      })(),
      transaction: transaction,
      cancellation: cancellation,
      onProgress: (received, total) => onProgress?.call(file, received, total),
    );
    inventory = inventory.record(tree, model, file, uri);
    await store.save(inventory);
    // Publication is atomic from the transfer's perspective. Record the
    // committed document before honoring a stop requested during verification
    // or publication, so the next attempt can reuse it safely.
    if (cancellation.isCancelled) throw const ModelTransferCancelled();
  }
  return inventory;
}

Future<ModelWriteTransaction> _androidDestination(
  Uri tree,
  PublishedModelFile file,
) => AndroidSharedModelTransaction.begin(tree: tree, file: file);

/// Prefer an existing engine cache file if its bytes still match the release.
/// The transfer checks the pin again while copying, so replacement between
/// this probe and the copy cannot publish a different file.
ModelSource preferCachedModelSource(
  Directory cache, {
  ModelSource fallback = httpsModelSource,
}) => (file, cancellation) async* {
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
    yield* cached.openRead();
  } else {
    yield* fallback(file, cancellation);
  }
};

/// Follow Hugging Face's CDN redirects only over HTTPS. The exact bytes remain
/// subject to the catalog's size and SHA-256 pins before they are published.
Stream<List<int>> httpsModelSource(
  PublishedModelFile file,
  ModelTransferCancellation cancellation,
) async* {
  final client = HttpClient();
  // Pins describe the repository bytes, not a transparently decompressed body.
  client.autoUncompress = false;
  unawaited(cancellation.whenCancelled.then((_) => client.close(force: true)));
  try {
    var uri = file.url;
    for (var redirects = 0; redirects <= 5; redirects++) {
      if (cancellation.isCancelled) throw const ModelTransferCancelled();
      if (uri.scheme != 'https' ||
          uri.host.isEmpty ||
          uri.userInfo.isNotEmpty ||
          uri.hasFragment) {
        throw const FormatException('Invalid model download URL.');
      }
      final request = await client.getUrl(uri);
      request.followRedirects = false;
      request.headers.set(HttpHeaders.acceptEncodingHeader, 'identity');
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
