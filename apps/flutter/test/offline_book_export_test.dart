import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/offline_book_export.dart';

void main() {
  test(
    'stop signals the live worker and token remains owned until exit',
    () async {
      final done = Completer<void>();
      final calls = <String>[];
      final job = OfflineBookExport.forTesting(
        () {
          calls.add('create');
          return 7;
        },
        (token) => calls.add('stop:$token'),
        (token) => calls.add('free:$token'),
        (_, _, _, _, _, token) {
          calls.add('run:$token');
          return done.future;
        },
      );
      final result = job.run(
        loadDocument: {},
        renderDocument: {},
        epubPath: 'book',
        workDirectory: 'work',
        outputPath: 'out',
      );
      job.cancel();
      expect(calls, ['create', 'run:7', 'stop:7']);
      await expectLater(
        job.run(
          loadDocument: {},
          renderDocument: {},
          epubPath: 'book',
          workDirectory: 'work',
          outputPath: 'out',
        ),
        throwsStateError,
      );
      done.complete();
      await result;
      job.cancel();
      expect(calls, ['create', 'run:7', 'stop:7', 'free:7']);
    },
  );

  test('a worker failure still releases the cancellation token', () async {
    final calls = <String>[];
    final job = OfflineBookExport.forTesting(
      () => 9,
      (_) {},
      (token) => calls.add('free:$token'),
      (_, _, _, _, _, _) async {
        throw StateError('export failed');
      },
    );
    await expectLater(
      job.run(
        loadDocument: {},
        renderDocument: {},
        epubPath: 'book',
        workDirectory: 'work',
        outputPath: 'out',
      ),
      throwsStateError,
    );
    expect(calls, ['free:9']);
  });
  test('worker and token cleanup errors are both retained', () async {
    final job = OfflineBookExport.forTesting(
      () => 9,
      (_) {},
      (_) {
        throw StateError('cleanup failed');
      },
      (_, _, _, _, _, _) async {
        throw StateError('export failed');
      },
    );
    await expectLater(
      job.run(
        loadDocument: {},
        renderDocument: {},
        epubPath: 'book',
        workDirectory: 'work',
        outputPath: 'out',
      ),
      throwsA(
        isA<OfflineExportCleanupException>().having(
          (e) => e.toString(),
          'message',
          allOf(contains('export failed'), contains('cleanup failed')),
        ),
      ),
    );
  });

  test(
    'the talker that rendered a kept chapter is read from its record',
    () async {
      final work = await Directory.systemTemp.createTemp('ggtts-work-');
      addTearDown(() => work.delete(recursive: true));
      expect(await bookTalker('${work.path}/none'), isNull);
      expect(await bookTalker(work.path), isNull);
      Future<void> book(String text) =>
          File('${work.path}/book.json').writeAsString(text);
      Future<void> chapter(String name, String text) async {
        final folder = await Directory('${work.path}/$name').create();
        await File('${folder.path}/manifest.json').writeAsString(text);
      }

      String record(Object? files) => jsonEncode({
        'manifest': {
          'engine': {'files': files},
        },
        'sha256': '',
      });

      await book('{"chapters":["one","two","three"]}');
      expect(await bookTalker(work.path), isNull);
      // The first chapter has no record yet.
      await chapter(
        'two',
        record([
          {'role': 'codec', 'sha256': 'c0'},
          {'role': 'talker', 'sha256': 'a2'},
        ]),
      );
      await chapter(
        'three',
        record([
          {'role': 'talker', 'sha256': 'a3'},
        ]),
      );
      expect(await bookTalker(work.path), 'a2');
      for (final unreadable in [
        '{"manifest":',
        '[]',
        '{"manifest":7}',
        record(null),
        record([7]),
        record([
          {'role': 'talker', 'sha256': 7},
        ]),
      ]) {
        await chapter('two', unreadable);
        expect(await bookTalker(work.path), isNull, reason: unreadable);
      }
      await book('{"chapters":{}}');
      expect(await bookTalker(work.path), isNull);
    },
  );
}
