import 'dart:async';
import 'dart:ffi';
import 'dart:isolate';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/android_epub_inspection.dart';

const valid =
    '''{"format":"ggtts-book-chapters/1","chapters":[{"title":"One","skippable":false,"blocks":[{"text":"Hello"}],"chunks":[{"paragraph":0}]}]}''';

void main() {
  test('large inspection returns a scoped book from a worker', () async {
    final caller = Isolate.current.controlPort;
    final book = await AndroidEpubInspection.inspectBookInWorker(
      'snapshot',
      17,
      inspectNative: (path, token) {
        if (Isolate.current.controlPort == caller ||
            token != 17 ||
            path != 'snapshot') {
          throw StateError('expected worker inspection');
        }
        final chapter =
            '{"title":"Two","skippable":false,"blocks":[{"text":"${'x' * 1000}"}],"chunks":[{"paragraph":0}]}';
        final prefix = valid.substring(0, valid.length - 2);
        return '$prefix${',$chapter' * 1000}]}';
      },
    );
    expect(book.chapterTitles, hasLength(1001));
    expect(book.chapterText(0), 'Hello');
    expect(book.chapterText(1000), 'x' * 1000);
  });

  test('worker propagates malformed inspection results', () async {
    await expectLater(
      AndroidEpubInspection.inspectBookInWorker(
        'snapshot',
        17,
        inspectNative: (_, _) => '{',
      ),
      throwsFormatException,
    );
  });

  test(
    'cancel fences late success and retains token until worker returns',
    () async {
      final result = Completer<String>();
      final calls = <String>[];
      final inspection = AndroidEpubInspection.forTesting(
        () {
          calls.add('create');
          return 9;
        },
        (id) => calls.add('signal:$id'),
        (id) => calls.add('free:$id'),
        (path, token) {
          calls.add('run:$token');
          return result.future;
        },
      );
      final future = inspection.inspect('owned-snapshot');
      final expectation = expectLater(future, throwsStateError);
      inspection.cancel();
      expect(calls, ['create', 'run:9', 'signal:9']);
      result.complete(valid);
      await expectation;
      expect(calls, ['create', 'run:9', 'signal:9', 'free:9']);
    },
  );

  test('success parses shared result and releases exactly once', () async {
    final calls = <String>[];
    final inspection = AndroidEpubInspection.forTesting(
      () => 3,
      (id) => calls.add('signal:$id'),
      (id) => calls.add('free:$id'),
      (_, _) async => valid,
    );
    final book = await inspection.inspect('owned-snapshot');
    expect(book.text, 'Hello');
    expect(calls, ['free:3']);
  });

  test('worker error is retained and token released after return', () async {
    final result = Completer<String>();
    final calls = <String>[];
    final inspection = AndroidEpubInspection.forTesting(
      () => 7,
      (_) {},
      (id) => calls.add('free:$id'),
      (_, _) => result.future,
    );
    final future = inspection.inspect('owned-snapshot');
    final expectation = expectLater(future, throwsA(isA<StateError>()));
    expect(calls, isEmpty);
    result.completeError(StateError('worker failed'));
    await expectation;
    expect(calls, ['free:7']);
  });
  test('missing optional native inspector is refused visibly', () {
    expect(
      () => inspectEpubNative('unused', 1, library: DynamicLibrary.process()),
      throwsUnsupportedError,
    );
  });

  test(
    'concurrent inspection is refused without releasing active token',
    () async {
      final result = Completer<String>();
      final freed = <int>[];
      final inspection = AndroidEpubInspection.forTesting(
        () => 11,
        (_) {},
        freed.add,
        (_, _) => result.future,
      );
      final first = inspection.inspect('one');
      await expectLater(inspection.inspect('two'), throwsStateError);
      expect(freed, isEmpty);
      result.complete(valid);
      await first;
      expect(freed, [11]);
    },
  );

  test('worker error survives a separate token cleanup failure', () async {
    final inspection = AndroidEpubInspection.forTesting(
      () => 1,
      (_) {},
      (_) => throw StateError('cleanup failure'),
      (_, _) async => throw StateError('worker failure'),
    );
    await expectLater(
      inspection.inspect('snapshot'),
      throwsA(
        predicate(
          (error) =>
              error is EpubTokenCleanupException &&
              error.toString().contains('worker failure') &&
              error.toString().contains('cleanup failure'),
        ),
      ),
    );
  });
}
