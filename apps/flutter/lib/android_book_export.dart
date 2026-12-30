import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:crypto/crypto.dart';
import 'package:flutter/services.dart';

import 'offline_book_export.dart';

/// An Android audiobook export (#1350) through the same ggtts-book export the
/// Windows reader uses ([OfflineBookExport]): no Android-only render path.
///
/// ggtts-book needs real files, so the export works in the app's private
/// storage, in a folder keyed by the EPUB's content: the EPUB copy, ggtts-book's
/// work folder (chunks, chapter FLACs, manifests) and the finished file. Stop,
/// a failure or a killed app leaves that folder in place, so the next export of
/// the same book reuses every chapter already rendered under the same settings
/// and renders the rest (ggtts-book refuses a manifest made under other
/// settings and renders that chapter again). Only the finished file reaches the
/// folder the person picked, copied in by the platform under a name that never
/// starts with a dot (#1339); the private folder is then removed.
class AndroidBookExportPlace {
  AndroidBookExportPlace(this.directory);

  final Directory directory;

  String get epub => '${directory.path}/book.epub';
  String get work => '${directory.path}/work';
  String output(String format) => '${directory.path}/out/audiobook.$format';

  /// Removes the copy of a book whose export did not start. One with a record
  /// or rendered chapters belongs to an unfinished export, and stays.
  Future<void> discardUnstarted() async {
    try {
      if (await File('${directory.path}/${PendingBookExport.file}').exists() ||
          await Directory(work).exists()) {
        return;
      }
      await directory.delete(recursive: true);
    } on FileSystemException {
      // The next export of the same book uses the copy.
    }
  }
}

Directory _openBooks(Directory support) =>
    Directory('${support.path}/open_book');

/// Keeps the EPUB at [snapshot] in private storage, so that the open book can
/// be exported without asking for it again. Each copy has its own name: one
/// made for a book that then does not open never stands in for the open one.
/// Null where it cannot be kept: the book still opens, and the export then asks
/// for the file.
Future<String?> keepOpenBook(String snapshot, Directory support) async {
  try {
    final folder = _openBooks(support);
    await folder.create(recursive: true);
    final name = DateTime.now().microsecondsSinceEpoch;
    return (await File(snapshot).copy('${folder.path}/$name.epub')).path;
  } on FileSystemException {
    return null;
  }
}

/// Deletes the kept copies but [open], the open book's.
Future<void> dropOpenBooks(Directory support, {String? open}) async {
  try {
    await for (final file in _openBooks(support).list()) {
      if (file is File && file.path != open) await file.delete();
    }
  } on FileSystemException {
    // None kept, or one that the next book opened removes.
  }
}

/// Where an export of the EPUB at [snapshot] works: `<root>/<sha256 prefix>/`.
/// The EPUB is copied there once, so the picker's snapshot can be released.
Future<AndroidBookExportPlace> keepEpubForExport(
  String snapshot,
  Directory root,
) async {
  final digest = await sha256.bind(File(snapshot).openRead()).first;
  final place = AndroidBookExportPlace(
    Directory('${root.path}/${digest.toString().substring(0, 16)}'),
  );
  await place.directory.create(recursive: true);
  final kept = File(place.epub);
  if (!await kept.exists()) {
    final partial = File('${place.epub}.part');
    await File(snapshot).copy(partial.path);
    await partial.rename(kept.path);
  }
  return place;
}

/// An export that has not reached the person's folder yet: stopped, failed,
/// paused at Android's daily limit for background work, or killed with the
/// app. Its record sits in its private folder, so the reader can offer
/// Continue export after a restart without asking for the book again.
class PendingBookExport {
  const PendingBookExport({
    required this.place,
    required this.tree,
    required this.title,
    required this.format,
    required this.language,
    required this.readIn,
  });

  final AndroidBookExportPlace place;
  final Uri tree;
  final String title;
  final String format;

  /// The `load.language` the export set for the reading language (#1391), or
  /// null when it set none: its load then has only what the saved settings hold.
  /// It is the engine's own code, not the name a person was shown, and alone it
  /// does not say the language: the same code, or none, can mean another one on
  /// another model or with other saved settings.
  final String? language;

  /// The language the person was shown when the export began, which Continue
  /// export stays in (`continuedExport`). Null when it is not known: in a record
  /// from before it was kept, and for a model that takes no language.
  final String? readIn;

  /// This export with [language] set in its load.
  PendingBookExport asking(String? language) => PendingBookExport(
    place: place,
    tree: tree,
    title: title,
    format: format,
    language: language,
    readIn: readIn,
  );

  static const file = 'pending.json';

  Future<void> save() async {
    final partial = File('${place.directory.path}/$file.part');
    await partial.writeAsString(
      jsonEncode({
        'tree': '$tree',
        'title': title,
        'format': format,
        'language': ?language,
        'read_in': ?readIn,
      }),
    );
    await partial.rename('${place.directory.path}/$file');
  }

  /// The most recently started export under [root] that has not been
  /// published, or null. A folder whose record or EPUB is missing or unreadable
  /// is passed over, not offered.
  static Future<PendingBookExport?> latest(Directory root) async {
    if (!await root.exists()) return null;
    PendingBookExport? best;
    DateTime? bestAt;
    await for (final entry in root.list()) {
      if (entry is! Directory) continue;
      final record = File('${entry.path}/$file');
      final place = AndroidBookExportPlace(entry);
      try {
        if (!await record.exists() || !await File(place.epub).exists()) {
          continue;
        }
        final body = jsonDecode(await record.readAsString());
        if (body is! Map) continue;
        final tree = Uri.tryParse('${body['tree']}');
        final format = body['format'];
        final title = body['title'];
        // Absent where the export set none, and in a record from before they
        // were kept. An unreadable one is not taken for either: the book would
        // go on in another language.
        final language = body['language'], readIn = body['read_in'];
        if (tree == null ||
            tree.scheme != 'content' ||
            (format != 'm4b' && format != 'flac') ||
            title is! String ||
            (language != null && (language is! String || language.isEmpty)) ||
            (readIn != null && (readIn is! String || readIn.isEmpty))) {
          continue;
        }
        final at = await record.lastModified();
        if (bestAt == null || at.isAfter(bestAt)) {
          bestAt = at;
          best = PendingBookExport(
            place: place,
            tree: tree,
            title: title,
            format: format as String,
            language: language as String?,
            readIn: readIn as String?,
          );
        }
      } on FileSystemException {
        continue;
      } on FormatException {
        continue;
      }
    }
    return best;
  }
}

/// How far an export's render is: chapters ready of chapters planned.
class BookExportProgress {
  const BookExportProgress(this.ready, this.total);
  final int ready;
  final int total;

  @override
  bool operator ==(Object other) =>
      other is BookExportProgress &&
      other.ready == ready &&
      other.total == total;

  @override
  int get hashCode => Object.hash(ready, total);

  @override
  String toString() => '$ready/$total';
}

/// Reads ggtts-book's work folder: `book.json` lists the chapter folders its
/// latest render planned, and a chapter is ready once its joined
/// `<chapter>.flac` exists beside them. Null before the render has planned.
BookExportProgress? readBookExportProgress(String work) {
  try {
    final marker = File('$work/book.json');
    if (!marker.existsSync()) return null;
    final body = jsonDecode(marker.readAsStringSync());
    final chapters = body is Map ? body['chapters'] : null;
    if (chapters is! List) return null;
    var ready = 0;
    for (final stem in chapters) {
      if (stem is String && File('$work/$stem.flac').existsSync()) ready++;
    }
    return BookExportProgress(ready, chapters.length);
  } on FileSystemException {
    return null;
  } on FormatException {
    return null; // A marker caught mid-write; the next read gets it whole.
  }
}

/// Copies a finished audiobook into the picked folder; answers its name there.
typedef AudiobookPublish = Future<String> Function({
  required Uri tree,
  required String source,
  required String title,
  required String format,
});

Future<String> publishAudiobook({
  required Uri tree,
  required String source,
  required String title,
  required String format,
  MethodChannel channel = const MethodChannel('ggtts/audiobook_export'),
}) async {
  final name = await channel.invokeMethod<String>('publish', {
    'tree': tree.toString(),
    'source': source,
    'title': title,
    'format': format,
  });
  if (name == null || name.isEmpty) {
    throw StateError('The audiobook was not saved.');
  }
  return name;
}

/// One Android export: render and export into [place], then publish.
class AndroidBookExportRun {
  AndroidBookExportRun({
    required this.place,
    required this.job,
    required this.publish,
    this.poll = const Duration(seconds: 2),
  });

  final AndroidBookExportPlace place;
  final OfflineBookExport job;
  final AudiobookPublish publish;
  final Duration poll;

  /// Renders what is not yet rendered, exports [format], copies the file into
  /// [tree] and removes the private folder. [onProgress] hears each change in
  /// chapters ready. A Stop, a pause at Android's daily limit or a failure
  /// keeps the private folder and its [PendingBookExport] record, so the next
  /// run continues from the chunks already rendered. [language] and [readIn]
  /// are that record's.
  Future<String> run({
    required Map<String, Object?> loadDocument,
    required Map<String, Object?> renderDocument,
    required Uri tree,
    required String title,
    required String format,
    required String? language,
    required String? readIn,
    void Function(BookExportProgress progress)? onProgress,
    void Function()? onPublishing,
  }) async {
    if (format != 'm4b' && format != 'flac') {
      throw ArgumentError('An audiobook is .m4b or .flac, not .$format');
    }
    // Until the book reaches the folder, a record says what to continue.
    await PendingBookExport(
      place: place,
      tree: tree,
      title: title,
      format: format,
      language: language,
      readIn: readIn,
    ).save();
    final output = File(place.output(format));
    // ggtts-book never replaces a file: an output left by an earlier run that
    // was stopped while publishing is made again from the kept chapters.
    if (await output.exists()) await output.delete();
    await output.parent.create(recursive: true);
    BookExportProgress? last;
    void report() {
      final now = readBookExportProgress(place.work);
      if (now != null && now != last) {
        last = now;
        onProgress?.call(now);
      }
    }

    report();
    final timer = Timer.periodic(poll, (_) => report());
    try {
      await job.run(
        loadDocument: loadDocument,
        renderDocument: renderDocument,
        epubPath: place.epub,
        workDirectory: place.work,
        outputPath: output.path,
      );
    } finally {
      timer.cancel();
    }
    report();
    onPublishing?.call();
    final name = await publish(
      tree: tree,
      source: output.path,
      title: title,
      format: format,
    );
    await place.directory.delete(recursive: true);
    return name;
  }
}
