import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/chapter_audio.dart';
import 'package:ggtts_app/saved_reads.dart';

class _Library extends SavedReads {
  _Library(this.pending, this.saved) : super(Directory('unused'));
  final List<PendingReadInfo> pending;
  final List<SavedRead> saved;
  @override
  Future<List<PendingReadInfo>> completedPending() async => pending;
  @override
  Future<List<SavedRead>> list() async => saved;
}

Map<String, Object?> _options(String book, int chapter) => {
  bookChapterKey: bookChapterOption(
    book: bookIdOf(book),
    chapter: chapter,
    language: 'en',
  ),
};

PendingReadInfo _pending(String token, String book, int chapter, int minute) =>
    PendingReadInfo(
      token: token,
      text: '',
      options: _options(book, chapter),
      audioPath: '/$token.flac',
      completedAt: DateTime.utc(2027, 1, 1, 0, minute),
    );

void main() {
  test(
    "#1520 AC5: a book opened again finds its chapters' newest audio",
    () async {
      final found = await findChapterAudio(
        _Library(
          [
            _pending('old', 'my book', 0, 1),
            _pending('new', 'my book', 0, 2),
            _pending('other', 'another book', 1, 3),
            PendingReadInfo(token: 'text', text: '', options: {}),
          ],
          [
            for (final missing in [false, true])
              SavedRead(
                id: missing ? 'gone' : 'saved',
                text: '',
                options: _options('my book', missing ? 3 : 2),
                audioPath: '/saved.flac',
                missing: missing,
                savedAt: DateTime.utc(2027),
              ),
          ],
        ),
        bookIdOf('my book'),
      );
      expect(found.keys.toSet(), {0, 2});
      expect(found[0], (
        token: 'new',
        path: '/new.flac',
        language: 'en',
        pending: true,
      ));
      expect(found[2]!.pending, isFalse);
    },
  );
}
