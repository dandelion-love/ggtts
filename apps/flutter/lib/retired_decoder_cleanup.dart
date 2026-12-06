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

/// The store is captured before installation, so recovery does not depend on
/// a widget still being mounted after an asynchronous operation.
Future<void> restoreRetiredDecoder(
  SharedModelInventoryStore store,
  Uri tree,
  String model,
  PublishedModelFile replacement,
) async {
  final inventory = await store.load();
  await store.save(inventory.restoreRetired(tree, model, replacement));
}

/// Restore an installed replacement before leaving an interrupted preparation.
Future<bool> recoverInterruptedDecoder(
  bool interrupted,
  Future<void> Function() restore,
) async {
  if (!interrupted) return false;
  await restore();
  return true;
}
