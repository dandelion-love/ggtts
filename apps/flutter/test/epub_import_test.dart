import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/epub_import.dart';

void main() {
  test(
    'native EPUB inspector receives a bounded snapshot and cleans it up',
    () async {
      final dir = await Directory.systemTemp.createTemp('epub-native-test-');
      addTearDown(() => dir.delete(recursive: true));
      final source = File('${dir.path}${Platform.pathSeparator}input.epub');
      await source.writeAsBytes([1, 2, 3]);
      String? snapshot;
      final book = await inspectEpub(
        source.path,
        nativeInspector: (path) async {
          snapshot = path;
          expect(path, isNot(source.path));
          expect(await File(path).readAsBytes(), [1, 2, 3]);
          return jsonEncode({
            'format': 'ggtts-book-chapters/1',
            'chapters': [
              {
                'title': 'One',
                'skippable': false,
                'blocks': [
                  {'text': 'Hello'},
                ],
                'chunks': [
                  {'paragraph': 0},
                ],
              },
            ],
          });
        },
      );
      expect(book.text, 'Hello');
      expect(await File(snapshot!).exists(), isFalse);
      expect(await source.readAsBytes(), [1, 2, 3]);
    },
  );
  test('native EPUB failures clean up the temporary snapshot', () async {
    final dir = await Directory.systemTemp.createTemp('epub-native-failure-');
    addTearDown(() => dir.delete(recursive: true));
    final source = File('${dir.path}${Platform.pathSeparator}input.epub');
    await source.writeAsBytes([1]);
    String? snapshot;
    await expectLater(
      inspectEpub(
        source.path,
        nativeInspector: (path) async {
          snapshot = path;
          throw const FormatException('bad EPUB');
        },
      ),
      throwsFormatException,
    );
    expect(await File(snapshot!).exists(), isFalse);
    expect(await source.exists(), isTrue);
  });

  test('remaining chapter metrics match actual Unicode suffixes', () {
    const text = 'First 😀\n  \n尾聲 🐈\n ';
    final book = ImportedBook(
      text,
      const ['One', 'Blank', 'Three', 'End'],
      const [1, 1, 1, 1],
      chapterOffsets: [
        0,
        text.indexOf('  '),
        text.indexOf('尾'),
        text.length - 1,
      ],
    );
    final metrics = ChapterTextMetrics(book);
    for (var i = 0; i < book.chapterOffsets.length; i++) {
      final suffix = book.fromChapter(i);
      expect(metrics.characters[i], suffix.runes.length);
      expect(metrics.readable[i], suffix.trim().isNotEmpty);
    }
    expect(metrics.readable.last, isFalse);
  });
  test('remaining chapter metrics handle a split surrogate pair', () {
    const text = 'a😀b';
    final book = ImportedBook(
      text,
      const ['One', 'Two'],
      const [1, 1],
      chapterOffsets: const [0, 2],
    );
    final metrics = ChapterTextMetrics(book);
    expect(metrics.characters[0], book.fromChapter(0).runes.length);
    expect(metrics.characters[1], book.fromChapter(1).runes.length);
  });
  test('accepts book text beyond the former one-million-unit limit', () {
    final text = 'A' * 1100000;
    final book = ImportedBook.fromJson(
      jsonEncode({
        'format': 'ggtts-book-chapters/1',
        'title': '  A book\nfor readers  ',
        'chapters': [
          {
            'title': 'Long chapter',
            'skippable': false,
            'blocks': [
              {'text': text},
            ],
            'chunks': [
              {'paragraph': 0},
            ],
          },
        ],
      }),
    );
    expect(book.chapterText(0).length, text.length);
    expect(book.title, 'A book for readers');
  });
  test('reads planned blocks in chapter order and skips front matter', () {
    final book = ImportedBook.fromJson(
      jsonEncode({
        'format': 'ggtts-book-chapters/1',
        'chapters': [
          {
            'title': 'Front',
            'skippable': true,
            'blocks': [
              {'text': 'Do not read'},
            ],
            'chunks': [
              {'paragraph': 0},
            ],
          },
          {
            'title': 'One',
            'skippable': false,
            'blocks': [
              {'text': '甲乙。'},
              {'text': '***'},
              {'text': '丙丁。'},
            ],
            'chunks': [
              {'paragraph': 0},
              {'paragraph': 2},
            ],
          },
          {
            'title': 'Two',
            'skippable': false,
            'blocks': [
              {'text': '第二章。'},
            ],
            'chunks': [
              {'paragraph': 0},
            ],
          },
        ],
      }),
    );
    expect(book.text, '甲乙。\n丙丁。\n第二章。');
    expect(book.chapterTitles, ['One', 'Two']);
    expect(book.chapterChunks, [2, 1]);
    expect(book.chapterOffsets, [0, '甲乙。\n丙丁。\n'.length]);
    expect(book.text.substring(book.chapterOffsets[1]), '第二章。');
    expect(book.chapterText(0), '甲乙。\n丙丁。');
    expect(book.fromChapter(1), '第二章。');
  });

  test('rejects an invalid chapter plan', () {
    final doc = jsonEncode({
      'format': 'ggtts-book-chapters/1',
      'chapters': [
        {
          'skippable': false,
          'blocks': [
            {'text': 'a'},
          ],
          'chunks': [
            {'paragraph': 3},
          ],
        },
      ],
    });
    expect(() => ImportedBook.fromJson(doc), throwsFormatException);
    expect(() => ImportedBook.fromJson('{}'), throwsFormatException);
  });

  test('gives untitled readable chapters usable navigation labels', () {
    final book = ImportedBook.fromJson(
      jsonEncode({
        'format': 'ggtts-book-chapters/1',
        'chapters': [
          for (final title in [null, '  ', '  The third chapter  '])
            {
              'title': title,
              'skippable': false,
              'blocks': [
                {'text': 'Readable text'},
              ],
              'chunks': [
                {'paragraph': 0},
              ],
            },
        ],
      }),
    );
    expect(book.chapterTitles, ['Chapter 1', 'Chapter 2', 'The third chapter']);
    expect(book.chapterText(2), 'Readable text');
  });

  test('native import enforces input, output and text limits', () async {
    final dir = await Directory.systemTemp.createTemp('epub-limits-test-');
    addTearDown(() => dir.delete(recursive: true));
    final file = File('${dir.path}${Platform.pathSeparator}input.epub');
    await file.writeAsBytes([1, 2, 3]);
    var calls = 0;
    String? snapshot;
    final data = jsonEncode({
      'format': 'ggtts-book-chapters/1',
      'chapters': [
        {
          'title': 'One',
          'skippable': false,
          'blocks': [
            {'text': 'abc'},
          ],
          'chunks': [
            {'paragraph': 0},
          ],
        },
      ],
    });
    Future<String> inspect(String path) async {
      calls++;
      snapshot = path;
      expect(await File(path).readAsBytes(), [1, 2, 3]);
      return data;
    }

    Future<ImportedBook> run(EpubImportLimits limits) =>
        inspectEpub(file.path, limits: limits, nativeInspector: inspect);
    await expectLater(
      run(const EpubImportLimits(inputBytes: 2)),
      throwsFormatException,
    );
    expect(calls, 0);
    await expectLater(
      run(const EpubImportLimits(outputBytes: 8)),
      throwsFormatException,
    );
    expect(await File(snapshot!).exists(), isFalse);
    await expectLater(
      run(const EpubImportLimits(textCodeUnits: 3)),
      throwsFormatException,
    );
    expect(await File(snapshot!).exists(), isFalse);
    expect((await run(const EpubImportLimits(textCodeUnits: 4))).text, 'abc');
    expect(await File(snapshot!).exists(), isFalse);
    expect(await file.readAsBytes(), [1, 2, 3]);
  });
}
