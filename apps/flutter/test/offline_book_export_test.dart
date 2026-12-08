import 'dart:async';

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
}
