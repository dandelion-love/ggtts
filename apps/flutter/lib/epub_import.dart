import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:isolate';
import 'dart:typed_data';

import 'android_epub_inspection.dart' show inspectEpubNative;
import 'ggtts.dart' show CancellationApi, openGgtts;

/// Conservative app limits, separate from the book parser's inflate limits.
class EpubImportLimits {
  const EpubImportLimits({
    this.inputBytes = 32 * 1024 * 1024,
    this.outputBytes = 16 * 1024 * 1024,
    this.errorBytes = 64 * 1024,
    this.textCodeUnits = 4000000,
  });
  final int inputBytes;
  final int outputBytes;
  final int errorBytes;
  final int textCodeUnits;
}

typedef InspectorStarter = Future<Process> Function(String, List<String>);

/// Read EPUBs with the existing ggtts-book parser, preserving chapter order.
class ImportedBook {
  const ImportedBook(
    this.text,
    this.chapterTitles,
    this.chapterChunks, {
    this.chapterOffsets = const [],
    this.title = '',
  });
  final String text;
  final List<String> chapterTitles;
  final List<int> chapterChunks;

  /// Display metadata only; the book text and chapter offsets remain unchanged.
  final String title;

  /// UTF-16 offsets in [text], in the same order as [chapterTitles].
  final List<int> chapterOffsets;

  String fromChapter(int index) => text.substring(chapterOffsets[index]);

  String chapterText(int index) => text.substring(
    chapterOffsets[index],
    index + 1 < chapterOffsets.length
        ? chapterOffsets[index + 1] - 1
        : text.length,
  );

  static ImportedBook fromJson(
    String source, {
    int maxTextCodeUnits = 4000000,
  }) {
    final doc = jsonDecode(source);
    if (doc is! Map ||
        doc['format'] != 'ggtts-book-chapters/1' ||
        doc['chapters'] is! List) {
      throw const FormatException('Invalid EPUB inspection result');
    }
    final texts = <String>[], names = <String>[];
    final counts = <int>[], offsets = <int>[];
    var textUnits = 0;
    var joinedUnits = 0;
    for (final chapter in doc['chapters'] as List) {
      if (chapter is! Map ||
          chapter['skippable'] is! bool ||
          chapter['blocks'] is! List ||
          chapter['chunks'] is! List) {
        throw const FormatException('Invalid EPUB chapter');
      }
      if (chapter['skippable'] == true || (chapter['chunks'] as List).isEmpty) {
        continue;
      }
      final blocks = <String>[];
      final spoken = <int>{};
      for (final chunk in chapter['chunks'] as List) {
        if (chunk is! Map || chunk['paragraph'] is! int) {
          throw const FormatException('Invalid EPUB plan');
        }
        spoken.add(chunk['paragraph'] as int);
      }
      final allBlocks = chapter['blocks'] as List;
      if (spoken.any((i) => i < 0 || i >= allBlocks.length)) {
        throw const FormatException('Invalid EPUB plan');
      }
      for (var i = 0; i < allBlocks.length; i++) {
        final block = allBlocks[i];
        if (block is! Map || block['text'] is! String) {
          throw const FormatException('Invalid EPUB text');
        }
        final text = (block['text'] as String).trim();
        if (spoken.contains(i) && text.isNotEmpty) {
          textUnits += text.length + 1;
          if (textUnits > maxTextCodeUnits) {
            throw const FormatException('EPUB text exceeds the app limit');
          }
          blocks.add(text);
        }
      }
      if (blocks.isEmpty) continue;
      final title = chapter['title'];
      final trimmedTitle = title is String ? title.trim() : '';
      names.add(
        trimmedTitle.isEmpty ? 'Chapter ${names.length + 1}' : trimmedTitle,
      );
      counts.add((chapter['chunks'] as List).length);
      offsets.add(joinedUnits);
      joinedUnits += blocks.fold<int>(0, (sum, text) => sum + text.length + 1);
      texts.addAll(blocks);
    }
    if (texts.isEmpty) {
      throw const FormatException('The EPUB has no readable chapters');
    }
    final rawTitle = doc['title'];
    final title = rawTitle is String
        ? String.fromCharCodes(
            rawTitle.trim().replaceAll(RegExp(r'\s+'), ' ').runes.take(200),
          )
        : '';
    return ImportedBook(
      texts.join('\n'),
      names,
      counts,
      chapterOffsets: offsets,
      title: title,
    );
  }
}

/// Character counts and readability for each remaining-book suffix.
///
/// Building this index scans each chapter once; looking up another chapter is
/// constant-time, including when playback advances through a long book.
class ChapterTextMetrics {
  ChapterTextMetrics(ImportedBook book)
    : characters = List<int>.filled(book.chapterOffsets.length, 0),
      readable = List<bool>.filled(book.chapterOffsets.length, false) {
    var remaining = 0;
    var hasText = false;
    for (var i = book.chapterOffsets.length - 1; i >= 0; i--) {
      final start = book.chapterOffsets[i];
      final end = i + 1 < book.chapterOffsets.length
          ? book.chapterOffsets[i + 1]
          : book.text.length;
      final section = book.text.substring(start, end);
      remaining += section.runes.length;
      // Preserve String.runes semantics even for a caller-provided offset
      // between the two UTF-16 code units of a supplementary character.
      if (end < book.text.length && end > start) {
        final before = book.text.codeUnitAt(end - 1);
        final after = book.text.codeUnitAt(end);
        if (before >= 0xd800 &&
            before <= 0xdbff &&
            after >= 0xdc00 &&
            after <= 0xdfff) {
          remaining--;
        }
      }
      hasText = hasText || section.trim().isNotEmpty;
      characters[i] = remaining;
      readable[i] = hasText;
    }
  }

  final List<int> characters;
  final List<bool> readable;
}

Future<ImportedBook> inspectEpub(
  String file, {
  EpubImportLimits limits = const EpubImportLimits(),
  InspectorStarter? start,
  String? helperPath,
  Future<String> Function(String)? nativeInspector,
}) async {
  if (!Platform.isWindows && start == null && nativeInspector == null) {
    throw UnsupportedError('EPUB import is available on Windows');
  }
  final helper = File(
    helperPath ??
        '${File(Platform.resolvedExecutable).parent.path}${Platform.pathSeparator}ggtts-book.exe',
  );
  if (start != null && !await helper.exists()) {
    throw StateError('The EPUB reader is missing from this Windows build');
  }
  final source = File(file);
  if (await source.length() > limits.inputBytes) {
    throw const FormatException('EPUB file exceeds the app limit');
  }
  // Give the helper a bounded snapshot: an input that grows after the length
  // check cannot make it read an unbounded file, and the original stays intact.
  final temp = await Directory.systemTemp.createTemp('ggtts-epub-');
  Process? process;
  try {
    final snapshot = File('${temp.path}${Platform.pathSeparator}book.epub');
    final sink = snapshot.openWrite();
    var count = 0;
    try {
      await for (final bytes in source.openRead()) {
        count += bytes.length;
        if (count > limits.inputBytes) {
          throw const FormatException('EPUB file exceeds the app limit');
        }
        sink.add(bytes);
      }
    } finally {
      await sink.close();
    }
    if (start == null) {
      final inspect = nativeInspector ?? _inspectEpubOnWorker;
      final json = await inspect(snapshot.path);
      if (utf8.encode(json).length > limits.outputBytes) {
        throw const FormatException(
          'EPUB inspector output exceeds the app limit',
        );
      }
      return ImportedBook.fromJson(
        json,
        maxTextCodeUnits: limits.textCodeUnits,
      );
    }
    process = await start(helper.path, ['inspect', snapshot.path]);
    final child = process;
    Future<Uint8List> collect(Stream<List<int>> stream, int limit) async {
      final buffer = BytesBuilder(copy: false);
      var size = 0;
      try {
        await for (final bytes in stream) {
          size += bytes.length;
          if (size > limit) {
            throw const FormatException(
              'EPUB inspector output exceeds the app limit',
            );
          }
          buffer.add(bytes);
        }
      } catch (_) {
        child.kill();
        rethrow;
      }
      return buffer.takeBytes();
    }

    final output = await Future.wait<Object>([
      collect(child.stdout, limits.outputBytes),
      collect(child.stderr, limits.errorBytes),
      child.exitCode,
    ]);
    if (output[2] != 0) {
      throw const FormatException('This EPUB could not be opened');
    }
    return ImportedBook.fromJson(
      utf8.decode(output[0] as Uint8List),
      maxTextCodeUnits: limits.textCodeUnits,
    );
  } finally {
    process?.kill();
    await temp.delete(recursive: true);
  }
}

/// Run the shared native EPUB inspector away from the UI isolate.
Future<String> _inspectEpubOnWorker(String path) async {
  final cancellation = CancellationApi(openGgtts());
  final token = cancellation.create();
  try {
    return await Isolate.run(() => inspectEpubNative(path, token));
  } finally {
    cancellation.free(token);
  }
}
