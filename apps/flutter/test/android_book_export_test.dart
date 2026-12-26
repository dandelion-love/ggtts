import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/android_book_export.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/offline_book_export.dart';

/// Stands in for ggtts-book's render and export: it plans [chapters], renders
/// each chapter not already joined in the work folder (recording which), and
/// stops with the native cancellation code after [stopAfter] new chapters.
class FakeBook {
  FakeBook(this.chapters);
  final List<String> chapters;
  final rendered = <String>[];
  int? stopAfter;

  Future<void> run(
    Map<String, Object?> load,
    Map<String, Object?> render,
    String epub,
    String work,
    String output,
    int token,
  ) async {
    expect(File(epub).existsSync(), isTrue);
    await Directory(work).create(recursive: true);
    File('$work/book.json').writeAsStringSync(
      jsonEncode({'book_id': 'b', 'chapters': chapters, 'complete': false}),
    );
    var fresh = 0;
    for (final stem in chapters) {
      final joined = File('$work/$stem.flac');
      if (joined.existsSync()) continue; // kept from an earlier run
      if (stopAfter != null && fresh == stopAfter) {
        throw GgttsException(-5, 'offline render cancelled');
      }
      joined.writeAsStringSync('audio of $stem');
      rendered.add(stem);
      fresh++;
    }
    expect(File(output).existsSync(), isFalse, reason: 'never replaces');
    File(output).writeAsStringSync(chapters.join('|'));
  }
}

OfflineBookExport job(FakeBook book) =>
    OfflineBookExport.forTesting(() => 1, (_) {}, (_) {}, book.run);

void main() {
  late Directory temp;
  late File epub;

  setUp(() async {
    temp = await Directory.systemTemp.createTemp('ggtts-export-');
    epub = File('${temp.path}/snapshot.epub')..writeAsStringSync('an epub');
  });
  tearDown(() => temp.delete(recursive: true));

  test(
    'the work folder is keyed by the EPUB content and keeps a copy',
    () async {
      final root = Directory('${temp.path}/exports');
      final a = await keepEpubForExport(epub.path, root);
      final b = await keepEpubForExport(epub.path, root);
      expect(a.directory.path, b.directory.path);
      expect(File(a.epub).readAsStringSync(), 'an epub');
      final other = File('${temp.path}/other.epub')
        ..writeAsStringSync('another');
      expect(
        (await keepEpubForExport(other.path, root)).directory.path,
        isNot(a.directory.path),
      );
    },
  );

  test('progress counts the joined chapters the render planned', () async {
    final work = Directory('${temp.path}/work')..createSync();
    expect(readBookExportProgress(work.path), isNull);
    File('${work.path}/book.json').writeAsStringSync(
      jsonEncode({
        'chapters': ['001_a', '002_b', '003_c'],
      }),
    );
    File('${work.path}/001_a.flac').writeAsStringSync('x');
    expect(readBookExportProgress(work.path), const BookExportProgress(1, 3));
    File('${work.path}/book.json').writeAsStringSync('{"chap');
    expect(readBookExportProgress(work.path), isNull);
  });

  test('a stopped export keeps its chapters, and the next one renders only '
      'the rest and publishes once', () async {
    final root = Directory('${temp.path}/exports');
    final book = FakeBook(['001_one', '002_two', '003_three'])..stopAfter = 1;
    final published = <Map<String, String>>[];
    Future<String> publish({
      required Uri tree,
      required String source,
      required String title,
      required String format,
    }) async {
      published.add({
        'tree': '$tree',
        'title': title,
        'format': format,
        'bytes': File(source).readAsStringSync(),
      });
      return '$title.$format';
    }

    final tree = Uri.parse('content://provider/tree/books');
    final place = await keepEpubForExport(epub.path, root);
    final first = AndroidBookExportRun(
      place: place,
      job: job(book),
      publish: publish,
      poll: const Duration(milliseconds: 5),
    );
    await expectLater(
      first.run(
        loadDocument: const {},
        renderDocument: const {},
        tree: tree,
        title: 'Outing',
        format: 'm4b',
        language: null,
        readIn: null,
      ),
      throwsA(isA<GgttsException>().having((e) => e.code, 'code', -5)),
    );
    expect(book.rendered, ['001_one']);
    expect(published, isEmpty);
    expect(readBookExportProgress(place.work), const BookExportProgress(1, 3));

    // A new run, as after the app was killed: the same EPUB finds the same
    // folder, and only the two chapters not yet joined are rendered.
    book.stopAfter = null;
    final again = await keepEpubForExport(epub.path, root);
    final seen = <BookExportProgress>[];
    final name =
        await AndroidBookExportRun(
          place: again,
          job: job(book),
          publish: publish,
          poll: const Duration(milliseconds: 5),
        ).run(
          loadDocument: const {},
          renderDocument: const {},
          tree: tree,
          title: 'Outing',
          format: 'm4b',
          language: null,
          readIn: null,
          onProgress: seen.add,
        );
    expect(book.rendered, ['001_one', '002_two', '003_three']);
    expect(seen.first, const BookExportProgress(1, 3));
    expect(seen.last, const BookExportProgress(3, 3));
    expect(name, 'Outing.m4b');
    expect(published.single, {
      'tree': '$tree',
      'title': 'Outing',
      'format': 'm4b',
      'bytes': '001_one|002_two|003_three',
    });
    expect(
      again.directory.existsSync(),
      isFalse,
      reason: 'the private folder goes once the book is published',
    );
  });

  test(
    'an output left by a run stopped while publishing is made again',
    () async {
      final root = Directory('${temp.path}/exports');
      final place = await keepEpubForExport(epub.path, root);
      File(place.output('flac'))
        ..createSync(recursive: true)
        ..writeAsStringSync('stale');
      final book = FakeBook(['001_one']);
      String? bytes;
      await AndroidBookExportRun(
        place: place,
        job: job(book),
        publish:
            ({
              required tree,
              required source,
              required title,
              required format,
            }) async {
              bytes = File(source).readAsStringSync();
              return 'x.flac';
            },
      ).run(
        loadDocument: const {},
        renderDocument: const {},
        tree: Uri.parse('content://p/tree/t'),
        title: 't',
        format: 'flac',
        language: null,
        readIn: null,
      );
      expect(bytes, '001_one');
    },
  );

  test('a failed publish keeps the rendered chapters', () async {
    final root = Directory('${temp.path}/exports');
    final place = await keepEpubForExport(epub.path, root);
    final book = FakeBook(['001_one']);
    await expectLater(
      AndroidBookExportRun(
        place: place,
        job: job(book),
        publish: ({
          required tree,
          required source,
          required title,
          required format,
        }) => Future.error(StateError('folder gone')),
      ).run(
        loadDocument: const {},
        renderDocument: const {},
        tree: Uri.parse('content://p/tree/t'),
        title: 't',
        format: 'm4b',
        language: null,
        readIn: null,
      ),
      throwsStateError,
    );
    expect(File('${place.work}/001_one.flac').existsSync(), isTrue);
  });

  test('only m4b and flac are exported', () async {
    final place = await keepEpubForExport(
      epub.path,
      Directory('${temp.path}/e'),
    );
    expect(
      () =>
          AndroidBookExportRun(
            place: place,
            job: job(FakeBook(['a'])),
            publish: ({
              required tree,
              required source,
              required title,
              required format,
            }) async => '',
          ).run(
            loadDocument: const {},
            renderDocument: const {},
            tree: Uri.parse('content://p/tree/t'),
            title: 't',
            format: 'wav',
            language: null,
            readIn: null,
          ),
      throwsArgumentError,
    );
  });

  test('an export not yet published is offered to continue, with its book, '
      'folder and format, until it is published', () async {
    final root = Directory('${temp.path}/exports');
    expect(await PendingBookExport.latest(root), isNull);
    final tree = Uri.parse('content://provider/tree/books');
    final place = await keepEpubForExport(epub.path, root);
    final book = FakeBook(['001_one', '002_two'])..stopAfter = 1;
    Future<String> publish({
      required Uri tree,
      required String source,
      required String title,
      required String format,
    }) async => '$title.$format';
    Future<String> run(AndroidBookExportPlace at) =>
        AndroidBookExportRun(place: at, job: job(book), publish: publish).run(
          loadDocument: const {},
          renderDocument: const {},
          tree: tree,
          title: 'Outing',
          format: 'flac',
          language: null,
          readIn: null,
        );
    // Stopped, or paused at Android's limit (both are the native stop): kept.
    await expectLater(run(place), throwsA(isA<GgttsException>()));
    final pending = await PendingBookExport.latest(root);
    expect(pending, isNotNull);
    expect(
      pending!.place.directory.uri.pathSegments.where((p) => p.isNotEmpty).last,
      place.directory.uri.pathSegments.where((p) => p.isNotEmpty).last,
    );
    expect(pending.tree, tree);
    expect(pending.title, 'Outing');
    expect(pending.format, 'flac');
    // Continue export runs from the record alone, as after a restart.
    book.stopAfter = null;
    expect(await run(pending.place), 'Outing.flac');
    expect(book.rendered, ['001_one', '002_two']);
    expect(await PendingBookExport.latest(root), isNull);
  });

  test('the record holds the language the export set and the one it is in, or '
      'nothing', () async {
    final root = Directory('${temp.path}/exports');
    final place = await keepEpubForExport(epub.path, root);
    final record = File('${place.directory.path}/${PendingBookExport.file}');
    for (final (language, readIn) in [
      ('zh', 'yue'),
      (null, 'yue'),
      (null, null),
    ]) {
      await expectLater(
        AndroidBookExportRun(
          place: place,
          job: job(FakeBook(['001_one'])..stopAfter = 0),
          publish: ({
            required tree,
            required source,
            required title,
            required format,
          }) async => '',
        ).run(
          loadDocument: const {},
          renderDocument: const {},
          tree: Uri.parse('content://p/tree/t'),
          title: 't',
          format: 'm4b',
          language: language,
          readIn: readIn,
        ),
        throwsA(isA<GgttsException>()),
      );
      expect(jsonDecode(record.readAsStringSync()), {
        'tree': 'content://p/tree/t',
        'title': 't',
        'format': 'm4b',
        'language': ?language,
        'read_in': ?readIn,
      });
      final pending = (await PendingBookExport.latest(root))!;
      expect((pending.language, pending.readIn), (language, readIn));
      final asking = pending.asking('en');
      expect((asking.language, asking.readIn), ('en', readIn));
      expect((asking.tree, asking.title), (pending.tree, 't'));
      expect((asking.place, asking.format), (pending.place, 'm4b'));
    }
  });

  test('the copy of a book goes with an export that did not start, unless an '
      'unfinished one has it', () async {
    final root = Directory('${temp.path}/exports');
    final place = await keepEpubForExport(epub.path, root);
    final record = File('${place.directory.path}/${PendingBookExport.file}');
    record.writeAsStringSync('{}');
    await place.discardUnstarted();
    expect(File(place.epub).existsSync(), isTrue);
    record.deleteSync();
    Directory(place.work).createSync();
    await place.discardUnstarted();
    expect(File(place.epub).existsSync(), isTrue);
    Directory(place.work).deleteSync();
    await place.discardUnstarted();
    expect(place.directory.existsSync(), isFalse);
    // Already gone.
    await place.discardUnstarted();
  });

  test('a damaged or incomplete record is not offered', () async {
    final root = Directory('${temp.path}/exports');
    final place = await keepEpubForExport(epub.path, root);
    final record = File('${place.directory.path}/${PendingBookExport.file}');
    for (final body in [
      '{"tree": "content://p/tree/t", "title": "t", "format": "wav"}',
      '{"tree": "file:///sdcard", "title": "t", "format": "m4b"}',
      '{"tree": "content://p/tree/t", "format": "m4b"}',
      '{"tree": "content://p/tree/t", "ti',
      // It was begun in a language nobody can tell now.
      '{"tree": "content://p/tree/t", "title": "t", "format": "m4b", '
          '"language": 7}',
      '{"tree": "content://p/tree/t", "title": "t", "format": "m4b", '
          '"language": ""}',
      '{"tree": "content://p/tree/t", "title": "t", "format": "m4b", '
          '"read_in": 7}',
      '{"tree": "content://p/tree/t", "title": "t", "format": "m4b", '
          '"read_in": ""}',
    ]) {
      record.writeAsStringSync(body);
      expect(await PendingBookExport.latest(root), isNull, reason: body);
    }
    record.writeAsStringSync(
      '{"tree": "content://p/tree/t", "title": "t", "format": "m4b"}',
    );
    // A record from before the language was kept.
    final old = (await PendingBookExport.latest(root))!;
    expect((old.language, old.readIn), (null, null));
    File(place.epub).deleteSync();
    expect(
      await PendingBookExport.latest(root),
      isNull,
      reason: 'no book left to continue',
    );
  });
}
