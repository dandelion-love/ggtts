import 'dart:convert';

import 'package:crypto/crypto.dart';

import 'saved_reads.dart';

/// The options key a read of a book keeps its book and chapter under (#1520).
const bookChapterKey = 'book_chapter';

/// A finished recording of one chapter.
typedef ChapterAudio = ({
  String token,
  String path,
  String? language,
  bool pending,
});

/// Names a book by its text, so that a copy of the file, or the same file
/// opened again, finds its recordings.
String bookIdOf(String bookText) =>
    sha256.convert(utf8.encode(bookText)).toString();

/// What [bookChapterKey] holds for a read of [chapter].
Map<String, Object?> bookChapterOption({
  required String book,
  required int chapter,
  String? language,
}) => {'book': book, 'chapter': chapter, 'language': ?language};

/// The newest recording of each chapter of [book] in [library], saved or not.
Future<Map<int, ChapterAudio>> findChapterAudio(
  SavedReads library,
  String book,
) async {
  final found = <int, ({DateTime at, ChapterAudio audio})>{};
  void offer(
    Map<String, Object?> options,
    DateTime at,
    String token,
    String path,
    bool pending,
  ) {
    final option = options[bookChapterKey];
    if (option is! Map || option['book'] != book) return;
    final chapter = option['chapter'], language = option['language'];
    if (chapter is! int) return;
    final best = found[chapter];
    if (best != null && !at.isAfter(best.at)) return;
    found[chapter] = (
      at: at,
      audio: (
        token: token,
        path: path,
        language: language is String ? language : null,
        pending: pending,
      ),
    );
  }

  for (final read in await library.completedPending()) {
    if (read.invalid) continue;
    offer(read.options, read.completedAt, read.token, read.audioPath, true);
  }
  for (final read in await library.list()) {
    if (read.invalid || read.missing) continue;
    offer(read.options, read.savedAt, read.id, read.audioPath, false);
  }
  return {for (final MapEntry(:key, :value) in found.entries) key: value.audio};
}
