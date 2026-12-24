import 'settings_store.dart';

/// The reader's own UI choices (`reader-ui.json`): the display language and
/// whether the play area is collapsed (#1388). Every write merges into the
/// stored document, and writes run one at a time, so a choice saved from one
/// place never drops one saved from another.
class ReaderUiPreferences {
  ReaderUiPreferences(this._open);

  final Future<SettingsStore> Function() _open;
  Future<void> _last = Future<void>.value();

  Future<Map<String, Object?>> load() async => (await _open()).load();

  /// Merge [patch] into the stored document. An unreadable document is
  /// replaced by one that holds the patch.
  Future<void> update(Map<String, Object?> patch) {
    final next = _last.then((_) async {
      final store = await _open();
      var ui = <String, Object?>{};
      try {
        ui = await store.load();
      } catch (_) {
        // Replaced below.
      }
      await store.save({...ui, ...patch});
    });
    _last = next.catchError((Object _) {});
    return next;
  }

  /// Completes once every write asked for so far has finished.
  Future<void> get settled => _last;
}
