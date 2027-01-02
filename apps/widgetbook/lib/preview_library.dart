import 'package:ggtts_app/read_feedback.dart';
import 'package:ggtts_app/read_files.dart';
import 'package:ggtts_app/saved_reads.dart';

/// Saved reads that are only listed. Nothing is shared or sent.
class PreviewLibrary extends SavedReads {
  PreviewLibrary(super.root, this._reads);
  final List<SavedRead> _reads;

  @override
  Future<List<SavedRead>> list() async => [..._reads];
  @override
  Future<List<PendingReadInfo>> completedPending() async => const [];
  @override
  Future<int> upgradeAudioLayout() async => 0;
  @override
  Future<void> delete(SavedRead read) async =>
      _reads.removeWhere((r) => r.id == read.id);
}

class PreviewShare extends ReadFiles {
  const PreviewShare();

  @override
  Future<bool> canSaveToMusic() async => true;
  @override
  Future<void> share(SavedRead read) async {}
  @override
  Future<void> shareFeedback(SavedRead read, String feedback) async {}
  @override
  Future<String> saveToMusic(SavedRead read) async => 'ggtts ${read.id}.flac';
}

class PreviewFeedback extends ReadFeedback {
  const PreviewFeedback();

  @override
  Future<bool> open(SavedRead read) async {
    ReadFeedback.fileOf(read).writeAsBytesSync(const []);
    return true;
  }

  @override
  Future<void> forget(SavedRead read) async {}
}
