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
