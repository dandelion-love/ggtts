import 'model_catalog.dart';
import 'shared_model_inventory.dart';

/// Retryable best-effort cleanup; callers first verify the replacement is active.
Future<void> cleanupRetiredDecoder({
  required SharedModelInventoryStore store,
  required Uri tree,
  required String model,
  required PublishedModelFile replacement,
  required Set<Uri> protected,
  required Future<bool> Function(RetiredDecoder) remove,
}) async {
  try {
    var inventory = await store.load();
    final candidates = inventory.retiredForCleanup(
      tree,
      model,
      replacement,
      protected,
    );
    for (final candidate in candidates) {
      inventory = await store.load();
      if (!inventory
          .retiredForCleanup(tree, model, replacement, protected)
          .any((item) => item.uri == candidate.uri))
        continue;
      if (await remove(candidate)) {
        inventory = await store.load();
        await store.save(
          inventory.forgetRetired(candidate.tree, candidate.uri),
        );
      }
    }
  } catch (_) {
    // Keep the retirement record for a later attempt. Preparation succeeded.
  }
}

/// A catalog lease alone is not proof of use: a manual decoder may override it.
bool replacementDecoderIsEffective(
  Map<String, Object?> bound,
  Map<String, String> leasePaths,
  Map<String, String> pins,
  String? replacementDigest,
) {
  final load = bound['load'];
  final path = leasePaths['codec_litert'];
  return replacementDigest != null &&
      path != null &&
      pins['codec_litert'] == replacementDigest &&
      load is Map &&
      load['codec_litert'] == path;
}

/// How a preparation that may have installed a replacement decoder ended.
enum DecoderPrepareEnd {
  /// The replacement's documents could not be opened or verified.
  replacementUnavailable,

  /// The user stopped, or the page went away, after installation.
  stopped,

  /// Preparation failed for a reason other than opening the replacement.
  failed,

  /// The model loaded, but not with the replacement on the GPU decoder.
  loadedElsewhere,

  /// The model loaded with the replacement active on the GPU decoder.
  loadedOnGpu,
}

/// Only a replacement that cannot be opened is rolled back. A verified
/// replacement stays installed and tracked after a stop, a failure or a load on
/// another runtime: rolling it back would leave its document untracked and make
/// the app download it again. The retirement record stays, so the previous
/// decoder is removed after a later load activates the replacement on the GPU.
bool restoresPreviousDecoder(DecoderPrepareEnd end) =>
    end == DecoderPrepareEnd.replacementUnavailable;

/// Apply [restoresPreviousDecoder] to the stored inventory. The store is
/// captured before installation, so this does not depend on a widget still
/// being mounted after an asynchronous operation.
Future<void> settleReplacementDecoder({
  required SharedModelInventoryStore store,
  required Uri tree,
  required String model,
  required PublishedModelFile replacement,
  required DecoderPrepareEnd end,
}) async {
  if (!restoresPreviousDecoder(end)) return;
  await restoreRetiredDecoder(store, tree, model, replacement);
}

Future<void> restoreRetiredDecoder(
  SharedModelInventoryStore store,
  Uri tree,
  String model,
  PublishedModelFile replacement,
) async {
  final inventory = await store.load();
  await store.save(inventory.restoreRetired(tree, model, replacement));
}
