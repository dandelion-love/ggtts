import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/resident_model.dart';

void main() {
  test(
    'reference voice changes reload the handle with the same model files',
    () async {
      final loads = <Map<String, Object?>>[];
      final frees = <int>[];
      final resident = ResidentModel<int>(
        load: (doc) {
          loads.add(doc);
          return loads.length;
        },
        release: frees.add,
      );
      Future<int> use(String? voice) => resident.use({
        'load': {
          'model': '/proc/self/fd/17',
          'codec': '/proc/self/fd/18',
          if (voice != null) 'voice': voice,
        },
      }, (id) => id);
      expect(await use(null), 1);
      expect(await use('first/icl-v1.json'), 2);
      expect(await use('first/icl-v1.json'), 2);
      expect(await use('second/icl-v1.json'), 3);
      expect(await use(null), 4);
      expect(frees, [1, 2, 3]);
      await resident.close();
      expect(frees, [1, 2, 3, 4]);
    },
  );

  test(
    'reuses the complete load document and invalidates every changed key',
    () async {
      final loaded = <Map<String, Object?>>[];
      final released = <int>[];
      final resident = ResidentModel<int>(
        load: (doc) {
          loaded.add(doc);
          return loaded.length;
        },
        release: released.add,
      );
      final first = {
        'load': {
          'model': 'm',
          'speaker': 'a',
          'temperature': 0.9,
          'cache_dir': 'c',
        },
      };
      expect(await resident.use(first, (id) => id), 1);
      expect(
        await resident.use({
          'load': {
            'cache_dir': 'c',
            'temperature': 0.9,
            'speaker': 'a',
            'model': 'm',
          },
        }, (id) => id),
        1,
      );
      expect(
        await resident.use({
          'load': {
            'model': 'm',
            'speaker': 'b',
            'temperature': 0.9,
            'cache_dir': 'c',
          },
        }, (id) => id),
        2,
      );
      expect(
        await resident.use({
          'load': {
            'model': 'm',
            'speaker': 'b',
            'temperature': 0.8,
            'cache_dir': 'c',
          },
        }, (id) => id),
        3,
      );
      expect(
        await resident.use({
          'load': {
            'model': 'm',
            'speaker': 'b',
            'temperature': 0.8,
            'cache_dir': 'd',
          },
        }, (id) => id),
        4,
      );
      await resident.invalidate();
      expect(
        await resident.use({
          'load': {
            'model': 'm',
            'speaker': 'b',
            'temperature': 0.8,
            'cache_dir': 'd',
          },
        }, (id) => id),
        5,
      );
      await resident.close();
      await resident.close();
      expect(released, [1, 2, 3, 4, 5]);
    },
  );

  test('stop during load prevents action and releases before retry', () async {
    final entered = Completer<void>();
    final finish = Completer<int>();
    var stopped = false;
    var loads = 0;
    var actions = 0;
    final released = <int>[];
    final resident = ResidentModel<int>(
      load: (_) {
        loads++;
        if (loads == 1) {
          entered.complete();
          return finish.future;
        }
        return 2;
      },
      release: released.add,
    );
    final result = resident.use({'load': {}}, (model) {
      actions++;
      return model;
    }, cancelled: () => stopped);
    final assertion = expectLater(result, throwsA(isA<ResidentStopped>()));
    await entered.future;
    stopped = true;
    finish.complete(1);
    await assertion;
    expect(actions, 0);
    expect(released, [1]);
    expect(await resident.use({'load': {}}, (model) => model), 2);
    await resident.close();
    expect(released, [1, 2]);
  });

  test(
    'close waits for active work, refuses queued work and releases once',
    () async {
      final entered = Completer<void>();
      final finish = Completer<void>();
      final events = <String>[];
      final resident = ResidentModel<int>(
        load: (_) {
          events.add('load');
          return 1;
        },
        release: (_) {
          events.add('free');
        },
      );
      final active = resident.use({'load': {}}, (_) async {
        entered.complete();
        await finish.future;
        events.add('render done');
      });
      final activeAssertion = expectLater(
        active,
        throwsA(isA<ResidentStopped>()),
      );
      await entered.future;
      final queued = resident.use({'load': {}}, (_) {
        events.add('unexpected render');
      });
      final queuedAssertion = expectLater(
        queued,
        throwsA(isA<ResidentStopped>()),
      );
      final closing = resident.close();
      expect(events, ['load']);
      finish.complete();
      await activeAssertion;
      await queuedAssertion;
      await closing;
      await resident.close();
      expect(events, ['load', 'render done', 'free']);
      await expectLater(resident.use({'load': {}}, (_) {}), throwsStateError);
    },
  );

  test('close during load prevents a later operation', () async {
    final entered = Completer<void>();
    final finish = Completer<int>();
    final released = <int>[];
    var actions = 0;
    final resident = ResidentModel<int>(
      load: (_) {
        entered.complete();
        return finish.future;
      },
      release: released.add,
    );
    final pending = resident.use({'load': {}}, (_) {
      actions++;
    });
    final assertion = expectLater(pending, throwsA(isA<ResidentStopped>()));
    await entered.future;
    final closing = resident.close();
    finish.complete(7);
    await assertion;
    await closing;
    expect(actions, 0);
    expect(released, [7]);
  });

  test(
    'operation and cleanup errors are both preserved without double release',
    () async {
      final failure = StateError('render failed');
      final cleanup = StateError('release failed');
      var releases = 0;
      final resident = ResidentModel<int>(
        load: (_) => 1,
        release: (_) {
          releases++;
          throw cleanup;
        },
      );
      await expectLater(
        resident.use({'load': {}}, (_) => throw failure),
        throwsA(
          isA<ResidentCleanupFailure>()
              .having((error) => error.cause, 'cause', same(failure))
              .having((error) => error.cleanup, 'cleanup', same(cleanup)),
        ),
      );
      await expectLater(
        resident.use({'load': {}}, (_) => 2),
        throwsA(isA<ResidentPoisoned>()),
      );
      await expectLater(resident.close(), throwsA(isA<ResidentPoisoned>()));
      expect(releases, 1);
    },
  );

  test(
    'failed operation evicts the handle and a later request reloads',
    () async {
      var loads = 0;
      final released = <int>[];
      final resident = ResidentModel<int>(
        load: (_) => ++loads,
        release: released.add,
      );
      await expectLater(
        resident.use({'load': {}}, (_) => throw StateError('engine failed')),
        throwsStateError,
      );
      expect(released, [1]);
      expect(await resident.use({'load': {}}, (id) => id), 2);
      await resident.close();
      expect(released, [1, 2]);
    },
  );

  test(
    'a replaced model reports the keys that changed, never on first load',
    () async {
      var loads = 0;
      final reports = <List<String>>[];
      final released = <int>[];
      final resident = ResidentModel<int>(
        load: (_) => ++loads,
        release: released.add,
        onReplace: reports.add,
      );
      final first = {
        'load': {'model': '/proc/self/fd/7', 'speaker': 'a', 'offline': true},
      };
      await resident.use(first, (id) => id);
      await resident.use(first, (id) => id);
      expect(reports, isEmpty, reason: 'same document: no reload');
      await resident.use({
        'load': {'model': '/proc/self/fd/7', 'speaker': 'b', 'threads': 4},
        'render': {'x': 1},
      }, (id) => id);
      expect(reports, [
        ['load.offline', 'load.speaker', 'load.threads', 'render'],
      ]);
      expect(released, [
        1,
      ], reason: 'the old model is released before the new load');
      await resident.close();
    },
  );
}
