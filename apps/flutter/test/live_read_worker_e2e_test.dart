// The read worker, the feeder isolate and the output together (#1396). The
// worker runs in its own isolate with a slow fake engine; the output's state
// lives in native memory, which the worker, the feeder isolate and this test
// all reach by address, as the real native output is reached by session id.
import 'dart:async';
import 'dart:io';
import 'dart:isolate';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/main.dart'
    show readEndedShortNotice, renderWithSession;
import 'package:ggtts_app/shared_engine_session.dart';

import 'support/live_output.dart';

// The stand-ins live in support/live_output.dart; the names this file uses.
const _pieceSamples = livePieceSamples;
const _state = slotState;
const _heard = slotHeard;
const _interrupted = slotInterrupted;
const _generated = slotGenerated;
const _speed = slotSpeed;
const _failFeeder = slotFailFeeder;
const _minFill = slotMinFill;
const _started = slotStarted;
const _room = slotRoom;
typedef _SlowApi = SlowApi;
final _attach = attachShared;

@pragma('vm:entry-point')
Future<void> _worker(Map<String, Object?> args) async {
  final address = args['output'] as int;
  final port = args['port'] as SendPort;
  final session = SharedEngineSession(
    _SlowApi(
      address,
      args['pieces'] as int,
      args['pieceMs'] as int,
      gapAfter: args['gapAfter'] as int?,
      gapMs: args['gapMs'] as int? ?? 0,
      tailMs: args['tailMs'] as int? ?? 0,
    ),
  );
  try {
    await renderWithSession(
      {
        'port': port,
        'audio': 0,
        'library': args['library'],
        'text': 'A read long enough to move in.',
        'load': {'load': {}},
        'render': <String, Object?>{},
        'options': <String, Object?>{},
        'cancellable': false,
        'feederStallMs': ?args['stallMs'],
      },
      session,
      attachAudio: _attach(address),
    );
  } catch (error) {
    port.send({'error': '$error'});
  } finally {
    await session.close();
  }
}

/// One read in a worker isolate, with the device playing [playPerTick]
/// frames every 10 ms.
class _Read {
  _Read._(this.output, this.address, this._root, this._events, this._exit);
  final SharedOutput output;
  final int address;
  final Directory _root;
  final ReceivePort _events;
  final ReceivePort _exit;
  final messages = <Map>[];
  final _arrived = StreamController<void>.broadcast();
  Timer? _device;
  SendPort? feeder;
  final clock = Stopwatch();

  static Future<_Read> start({
    required int pieces,
    required int pieceMs,
    required bool android,
    int playPerTick = 480,
    int? stallMs,
    int? gapAfter,
    int gapMs = 0,
    int tailMs = 0,
    int minFill = 0,
    int room = 0,
  }) async {
    final root = await Directory.systemTemp.createTemp('ggtts-e2e-');
    final address = SharedOutput.allocate(android: android, speed: playPerTick);
    final events = ReceivePort();
    final exit = ReceivePort();
    final read = _Read._(SharedOutput(address), address, root, events, exit);
    read.output.set(_minFill, minFill);
    read.output.set(_room, room);
    // The read's first output starts as soon as it has audio.
    read.output.set(_started, 1);
    events.listen((message) {
      if (message is Map) {
        read.messages.add(message);
        if (message['liveFeeder'] case final SendPort port) read.feeder = port;
      }
      read._arrived.add(null);
    });
    read.clock.start();
    await Isolate.spawn(
      _worker,
      {
        'output': address,
        'port': events.sendPort,
        'library': root.path,
        'pieces': pieces,
        'pieceMs': pieceMs,
        'stallMs': ?stallMs,
        'gapAfter': ?gapAfter,
        'gapMs': gapMs,
        'tailMs': tailMs,
      },
      onError: events.sendPort,
      onExit: exit.sendPort,
    );
    read._device = Timer.periodic(
      const Duration(milliseconds: 10),
      (_) => read.output.play(read.output.get(_speed)),
    );
    return read;
  }

  Map? get outcome => messages
      .where(
        (m) =>
            m.containsKey('done') ||
            m.containsKey('stopped') ||
            m.containsKey('error'),
      )
      .firstOrNull;

  Future<void> until(
    bool Function() condition, {
    Duration limit = const Duration(seconds: 20),
    String what = 'a condition',
  }) async {
    final deadline = DateTime.now().add(limit);
    while (!condition()) {
      if (DateTime.now().isAfter(deadline)) {
        throw TimeoutException('Waiting for $what; messages: $messages');
      }
      await Future<void>.delayed(const Duration(milliseconds: 5));
    }
  }

  Future<Map> end() async {
    await until(() => outcome != null, what: 'the end of the read');
    return outcome!;
  }

  Future<Map?> move(int sample) async {
    await until(() => feeder != null, what: 'the feeder');
    final reply = ReceivePort();
    try {
      feeder!.send({'move': sample, 'reply': reply.sendPort});
      final answer = await reply.first.timeout(
        const Duration(seconds: 2),
        onTimeout: () => null,
      );
      return answer is Map && answer['sample'] is int ? answer : null;
    } finally {
      reply.close();
    }
  }

  Future<void> close() async {
    _device?.cancel();
    // A read still running (a failed test) is stopped, and its memory is
    // freed only once the worker has exited, so one failure cannot crash
    // the isolates of the next test and hide its messages.
    output.set(_state, 3);
    final exited = await _exit.first
        .then((_) => true)
        .timeout(const Duration(seconds: 20), onTimeout: () => false);
    await _arrived.close();
    _events.close();
    _exit.close();
    // The worker kills its feeder on the way out; let it go.
    await Future<void>.delayed(const Duration(milliseconds: 200));
    if (exited) SharedOutput.free(address);
    await _root.delete(recursive: true);
  }
}

void main() {
  for (final android in [false, true]) {
    final path = android ? 'Android' : 'desktop';
    Future<_Read> start({
      required int pieces,
      required int pieceMs,
      int playPerTick = 480,
      int? stallMs,
      int? gapAfter,
      int gapMs = 0,
      int tailMs = 0,
      int minFill = 0,
      int room = 0,
    }) => _Read.start(
      pieces: pieces,
      pieceMs: pieceMs,
      android: android,
      playPerTick: playPerTick,
      stallMs: stallMs,
      gapAfter: gapAfter,
      gapMs: gapMs,
      tailMs: tailMs,
      minFill: minFill,
      room: room,
    );
    Future<void> generationEnded(_Read read) => read.until(
      () => read.messages.any((m) => m['generationEnded'] == true),
      what: 'the end of generation',
    );

    group(path, () {
      test('with no move, every sample plays once, in order, and the read '
          'is saved', () async {
        final read = await start(pieces: 12, pieceMs: 5);
        try {
          expect(await read.end(), containsPair('done', true));
          expect(read.output.heardSamples(), [
            for (var k = 0; k < 12 * _pieceSamples; k++) expected(k),
          ]);
          // The page hears that the feeder has finished, before the read's
          // outcome, so its controls go off with it (#1397).
          final closed = read.messages.indexWhere(
            (m) => m['liveFeederClosed'] == true,
          );
          expect(closed, isNonNegative, reason: 'no liveFeederClosed');
          expect(closed, lessThan(read.messages.indexOf(read.outcome!)));
        } finally {
          await read.close();
        }
      });

      test('a move during generation plays on from there, and the read is '
          'saved', () async {
        final read = await start(pieces: 30, pieceMs: 20);
        try {
          await read.until(
            () => read.output.get(_generated) >= 6,
            what: '6 pieces',
          );
          final moved = await read.move(2000);
          expect(moved?['sample'], 2000);
          final heardBefore = read.output.get(_heard);
          expect(await read.end(), containsPair('done', true));
          expect(read.output.heardSamples().sublist(heardBefore), [
            for (var k = 2000; k < 30 * _pieceSamples; k++) expected(k),
          ]);
        } finally {
          await read.close();
        }
      });

      test('Stop during the last audio ends the read as stopped', () async {
        // The device plays slowly, so audio is still queued after generation.
        final read = await start(pieces: 8, pieceMs: 2, playPerTick: 24);
        try {
          await generationEnded(read);
          expect(read.output.queuedFrames(), greaterThan(0));
          read.output.set(_state, 3);
          final outcome = await read.end();
          expect(outcome, containsPair('stopped', true), reason: '$outcome');
        } finally {
          await read.close();
        }
      });

      test('an interruption after a move ends the read at once, not after '
          'the rest is generated', () async {
        final read = await start(pieces: 80, pieceMs: 40);
        try {
          await read.until(
            () => read.output.get(_generated) >= 5,
            what: '5 pieces',
          );
          expect(await read.move(0), isNotNull);
          // Once the read has pushed after the move and been refused.
          final taken = read.output.get(_generated) + 3;
          await read.until(
            () => read.output.get(_generated) >= taken,
            what: 'three more pieces',
          );
          read.output.set(_interrupted, 1);
          final at = read.clock.elapsed;
          final outcome = await read.end();
          expect(outcome.containsKey('done'), isFalse, reason: '$outcome');
          expect(
            read.clock.elapsed - at,
            lessThan(const Duration(seconds: 1)),
            reason:
                'the read ended '
                '${(read.clock.elapsed - at).inMilliseconds} ms after the '
                'interruption',
          );
          expect(read.output.get(_generated), lessThan(80));
        } finally {
          await read.close();
        }
      });

      Future<void> movedAndGenerating(_Read read) async {
        await read.until(
          () => read.output.get(_generated) >= 5,
          what: '5 pieces',
        );
        expect(await read.move(0), isNotNull);
        // Once the read has pushed after the move and been refused.
        final taken = read.output.get(_generated) + 3;
        await read.until(
          () => read.output.get(_generated) >= taken,
          what: 'three more pieces',
        );
      }

      void endsWithin(_Read read, Duration at, Duration limit) => expect(
        read.clock.elapsed - at,
        lessThan(limit),
        reason:
            'the read ended ${(read.clock.elapsed - at).inMilliseconds} ms '
            'after',
      );

      test('AC7: Stop after a move, while generating, ends the read as '
          'stopped within 1 s', () async {
        final read = await start(pieces: 80, pieceMs: 40);
        try {
          await movedAndGenerating(read);
          read.output.set(_state, 3);
          final at = read.clock.elapsed;
          final outcome = await read.end();
          expect(outcome, containsPair('stopped', true), reason: '$outcome');
          endsWithin(read, at, const Duration(seconds: 1));
          expect(read.output.get(_generated), lessThan(80));
        } finally {
          await read.close();
        }
      });

      test('AC6: a feeder that fails after a move, while generating, ends '
          'the read at once with its reason', () async {
        final read = await start(pieces: 80, pieceMs: 40);
        try {
          await movedAndGenerating(read);
          read.output.set(_failFeeder, 1);
          final at = read.clock.elapsed;
          final outcome = await read.end();
          expect(
            outcome['error'],
            contains('Feeder output failed (test).'),
            reason: '$outcome',
          );
          endsWithin(read, at, const Duration(seconds: 1));
          expect(read.output.get(_generated), lessThan(80));
        } finally {
          await read.close();
        }
      });

      test('AC6: a feeder that fails after a move, once generation has '
          'ended, keeps the read with a notice', () async {
        // The device plays slowly, so the feeder still has audio to push.
        final read = await start(pieces: 8, pieceMs: 2, playPerTick: 24);
        try {
          await generationEnded(read);
          expect(await read.move(0), isNotNull);
          await Future<void>.delayed(const Duration(milliseconds: 100));
          read.output.set(_failFeeder, 1);
          final outcome = await read.end();
          expect(outcome, containsPair('done', true), reason: '$outcome');
          expect(outcome['notice'], readEndedShortNotice);
        } finally {
          await read.close();
        }
      });

      test('AC5: an output that stalls after a move keeps the read with a '
          'notice, not as finished', () async {
        final read = await start(
          pieces: 8,
          pieceMs: 2,
          playPerTick: 48,
          stallMs: 300,
        );
        try {
          await generationEnded(read);
          expect(await read.move(0), isNotNull);
          await Future<void>.delayed(const Duration(milliseconds: 100));
          // Playing, but nothing more is taken.
          read.output.set(_speed, 0);
          final outcome = await read.end();
          expect(outcome, containsPair('done', true), reason: '$outcome');
          expect(outcome['notice'], readEndedShortNotice);
        } finally {
          await read.close();
        }
      });

      test('AC5: an output that stalls after a move while text is still '
          'being generated ends the read within the limit, not when '
          'generation ends', () async {
        final read = await start(pieces: 80, pieceMs: 40, stallMs: 300);
        try {
          await movedAndGenerating(read);
          // Playing, but nothing more is taken.
          read.output.set(_speed, 0);
          final at = read.clock.elapsed;
          final outcome = await read.end();
          expect(
            outcome['error'],
            contains('Audio output stalled.'),
            reason: '$outcome',
          );
          endsWithin(read, at, const Duration(seconds: 2));
          expect(read.output.get(_generated), lessThan(80));
        } finally {
          await read.close();
        }
      });

      test('after a move, generation slower than playback is waiting, not '
          'a stall', () async {
        // Each 0.1 s piece takes 0.5 s to make, so the output runs dry for
        // 0.4 s between pieces, longer than the 0.3 s stall limit.
        final read = await start(pieces: 6, pieceMs: 500, stallMs: 300);
        try {
          await read.until(
            () => read.output.get(_generated) >= 2,
            what: '2 pieces',
          );
          expect(await read.move(0), isNotNull);
          final outcome = await read.end();
          expect(outcome, containsPair('done', true), reason: '$outcome');
          expect(outcome.containsKey('notice'), isFalse);
        } finally {
          await read.close();
        }
      });

      test('a feeder that fails right after a move ends the read with its '
          'reason, not as stopped', () async {
        // Long pieces: the read's own next push is far off when the feeder
        // stops the output.
        final read = await start(pieces: 40, pieceMs: 600);
        try {
          await read.until(
            () => read.output.get(_generated) >= 2,
            what: '2 pieces',
          );
          read.output.set(_failFeeder, 1);
          expect(await read.move(0), isNotNull);
          final at = read.clock.elapsed;
          final outcome = await read.end();
          expect(
            outcome['error'],
            contains('Feeder output failed (test).'),
            reason: '$outcome',
          );
          endsWithin(read, at, const Duration(milliseconds: 1500));
        } finally {
          await read.close();
        }
      });

      test('an output that sticks right after a move ends the read with '
          'its reason, not as stopped', () async {
        final read = await start(pieces: 40, pieceMs: 600, stallMs: 300);
        try {
          await read.until(
            () => read.output.get(_generated) >= 8,
            what: '8 pieces',
          );
          read.output.set(_speed, 0);
          expect(await read.move(0), isNotNull);
          final outcome = await read.end();
          expect(
            outcome['error'],
            contains('Audio output stalled.'),
            reason: '$outcome',
          );
          expect(read.output.get(_generated), lessThan(40));
        } finally {
          await read.close();
        }
      });

      test('a feeder that fails after the last piece, before the engine '
          'returns, does not end the read as stopped', () async {
        final read = await start(
          pieces: 6,
          pieceMs: 20,
          playPerTick: 24,
          tailMs: 1500,
        );
        try {
          await read.until(
            () => read.output.get(_generated) >= 6,
            what: 'the last piece',
          );
          read.output.set(_failFeeder, 1);
          expect(await read.move(0), isNotNull);
          final outcome = await read.end();
          expect(outcome.containsKey('stopped'), isFalse, reason: '$outcome');
          expect(
            outcome['error'] ?? outcome['notice'],
            anyOf(
              contains('Feeder output failed (test).'),
              readEndedShortNotice,
            ),
            reason: '$outcome',
          );
        } finally {
          await read.close();
        }
      });

      test('Stop in the final wait after a move ends the read as stopped, '
          'not finished', () async {
        final read = await start(pieces: 8, pieceMs: 2, playPerTick: 24);
        try {
          await generationEnded(read);
          expect(await read.move(0), isNotNull);
          await Future<void>.delayed(const Duration(milliseconds: 100));
          read.output.set(_state, 3);
          final outcome = await read.end();
          expect(outcome, containsPair('stopped', true), reason: '$outcome');
        } finally {
          await read.close();
        }
      });

      test('a feeder that fails before any move leaves the read alone: it '
          'plays to the end and is saved', () async {
        final read = await start(pieces: 12, pieceMs: 5);
        try {
          read.output.set(_failFeeder, 2);
          final outcome = await read.end();
          expect(outcome, containsPair('done', true), reason: '$outcome');
          expect(outcome.containsKey('notice'), isFalse);
          // The feeder never stopped the read's output.
          expect(read.output.get(_state), 1);
          expect(read.output.heardSamples(), [
            for (var k = 0; k < 12 * _pieceSamples; k++) expected(k),
          ]);
        } finally {
          await read.close();
        }
      });

      test('a move to the newest audio, on a track that starts only once '
          'enough is queued, waits for the next piece: not a stall', () async {
        // After a flush the track holds 4,800 samples (0.2 s) before it
        // starts, as an Android track waits for its start threshold. The
        // move lands on a whole frame on file and leaves less than that
        // queued. The next piece takes 0.8 s, longer than the 0.3 s stall
        // limit.
        final read = await start(
          pieces: 6,
          pieceMs: 20,
          stallMs: 300,
          gapAfter: 3,
          gapMs: 800,
          minFill: 4800,
        );
        try {
          await read.until(
            () => read.output.get(_generated) >= 3,
            what: '3 pieces',
          );
          final moved = await read.move(3 * _pieceSamples - 1000);
          expect(moved, isNotNull);
          await read.until(
            () => read.output.queuedFrames() > 0,
            what: 'the feeder pushing from the move',
          );
          expect(
            read.output.queuedFrames(),
            lessThan(4800),
            reason: 'the move leaves less than the start threshold queued',
          );
          expect(read.output.get(_started), 0);
          final outcome = await read.end();
          expect(outcome, containsPair('done', true), reason: '$outcome');
          expect(outcome.containsKey('notice'), isFalse);
        } finally {
          await read.close();
        }
      });

      for (final moved in [false, true]) {
        test(
          'AC11: an interruption that a resident engine reports as its own '
          'stop ends the read with the cause${moved ? ', after a move' : ''}',
          () async {
            final read = await start(
              pieces: 6,
              pieceMs: 20,
              playPerTick: 24,
              tailMs: 1500,
              // Room for every piece, so the last push is done before the
              // interruption and the engine's own stop is what ends the read.
              room: 48000,
            );
            read.output.set(slotResidentStop, 1);
            try {
              await read.until(
                () => read.output.get(slotTail) >= 6 * _pieceSamples,
                what: 'the last piece',
              );
              if (moved) expect(await read.move(0), isNotNull);
              read.output.set(_interrupted, 1);
              final outcome = await read.end();
              expect(
                outcome.containsKey('stopped'),
                isFalse,
                reason: '$outcome',
              );
              expect(
                outcome['error'],
                contains('Android audio was interrupted (test).'),
                reason: '$outcome',
              );
            } finally {
              await read.close();
            }
          },
        );
      }

      test(
        'AC10: a track that cannot report its start threshold is taken '
        'to need 1 s: a move that leaves 0.7 s queued is not a stall',
        () async {
          final read = await start(
            pieces: 12,
            pieceMs: 20,
            stallMs: 300,
            gapAfter: 7,
            gapMs: 800,
            minFill: 24000,
            room: 48000,
          );
          read.output.set(slotStartUnknown, 1);
          try {
            await read.until(
              () => read.output.get(_generated) >= 7,
              what: '7 pieces',
            );
            expect(await read.move(0), isNotNull);
            final outcome = await read.end();
            expect(outcome, containsPair('done', true), reason: '$outcome');
            expect(outcome.containsKey('notice'), isFalse);
          } finally {
            await read.close();
          }
        },
      );

      for (final left in [0, 300]) {
        test('AC9: a move to ${left == 0 ? 'the exact end' : '$left samples '
                      'before the end'} of a finished read, with a 1 s start '
            'threshold, ends as finished', () async {
          final read = await start(
            pieces: 8,
            pieceMs: 2,
            stallMs: 300,
            minFill: 24000,
            room: 48000,
            playPerTick: 24,
          );
          try {
            await generationEnded(read);
            const total = 8 * _pieceSamples;
            final at = read.clock.elapsed;
            expect(await read.move(total - left), isNotNull);
            read.output.set(_speed, 4800);
            final outcome = await read.end();
            expect(outcome, containsPair('done', true), reason: '$outcome');
            expect(outcome.containsKey('notice'), isFalse, reason: '$outcome');
            endsWithin(read, at, const Duration(seconds: 2));
            final heard = read.output.heardSamples();
            if (left > 0) {
              var from = heard.length - left;
              while (from >= 0 && heard[from + left - 1] == 0) {
                from--;
              }
              expect(heard.sublist(from, from + left), [
                for (var k = total - left; k < total; k++) expected(k),
              ]);
            }
          } finally {
            await read.close();
          }
        });
      }

      for (final moved in [false, true]) {
        test(
          'AC11: an interruption after the last piece, before the engine '
          'returns, ends the read with its cause${moved ? ', after a move' : ''}',
          () async {
            final read = await start(
              pieces: 6,
              pieceMs: 20,
              playPerTick: 24,
              tailMs: 1500,
            );
            try {
              await read.until(
                () => read.output.get(_generated) >= 6,
                what: 'the last piece',
              );
              if (moved) expect(await read.move(0), isNotNull);
              read.output.set(_interrupted, 1);
              final outcome = await read.end();
              expect(
                outcome.containsKey('stopped'),
                isFalse,
                reason: '$outcome',
              );
              expect(
                outcome['error'],
                contains('Android audio was interrupted (test).'),
                reason: '$outcome',
              );
            } finally {
              await read.close();
            }
          },
        );
      }

      test('AC10: with a 1 s start threshold, a move that leaves 0.7 s '
          'queued waits for the next pieces: not a stall', () async {
        // The track holds 24,000 samples (1 s) before it starts. A move to
        // the start leaves 7 pieces (0.7 s) queued, and the next piece takes
        // 0.8 s, longer than the 0.3 s stall limit.
        final read = await start(
          pieces: 12,
          pieceMs: 20,
          stallMs: 300,
          gapAfter: 7,
          gapMs: 800,
          minFill: 24000,
          room: 48000,
        );
        try {
          await read.until(
            () => read.output.get(_generated) >= 7,
            what: '7 pieces',
          );
          expect(await read.move(0), isNotNull);
          await read.until(
            () => read.output.queuedFrames() >= 7 * _pieceSamples,
            what: 'the feeder pushing from the move',
          );
          expect(read.output.get(_started), 0);
          final outcome = await read.end();
          expect(outcome, containsPair('done', true), reason: '$outcome');
          expect(outcome.containsKey('notice'), isFalse);
        } finally {
          await read.close();
        }
      });

      test('AC9: a move to the last moment of a finished read, on a track '
          'that starts only once enough is queued, plays it and ends as '
          'finished', () async {
        final read = await start(
          pieces: 8,
          pieceMs: 2,
          stallMs: 300,
          minFill: 4800,
          playPerTick: 24,
        );
        try {
          // Still playing: a read that has played out ends at once, and a
          // move after that is refused.
          await generationEnded(read);
          expect(read.output.queuedFrames(), greaterThan(0));
          const total = 8 * _pieceSamples;
          final at = read.clock.elapsed;
          expect(await read.move(total - 1000), isNotNull);
          read.output.set(_speed, 480);
          final outcome = await read.end();
          expect(outcome, containsPair('done', true), reason: '$outcome');
          expect(outcome.containsKey('notice'), isFalse, reason: '$outcome');
          endsWithin(read, at, const Duration(seconds: 2));
          // The last moment, once, then the silence that let the track
          // start, and nothing after it.
          final heard = read.output.heardSamples();
          final moment = [
            for (var k = total - 1000; k < total; k++) expected(k),
          ];
          var from = heard.length - 1000;
          while (from >= 0 && heard[from + 999] == 0) {
            from--;
          }
          expect(from, greaterThanOrEqualTo(0));
          expect(heard.sublist(from, from + 1000), moment);
          expect(heard.sublist(from + 1000), isNotEmpty);
          expect(heard.sublist(from + 1000), everyElement(0));
        } finally {
          await read.close();
        }
      });

      test(
        'a read with a move that plays to its end carries no notice',
        () async {
          final read = await start(pieces: 8, pieceMs: 2, playPerTick: 480);
          try {
            await generationEnded(read);
            expect(await read.move(0), isNotNull);
            final outcome = await read.end();
            expect(outcome, containsPair('done', true), reason: '$outcome');
            expect(outcome.containsKey('notice'), isFalse);
          } finally {
            await read.close();
          }
        },
      );

      test('paused, a move to the end and a move back both play, and the '
          'read is saved after the resume', () async {
        final read = await start(pieces: 10, pieceMs: 2, playPerTick: 48);
        try {
          await generationEnded(read);
          read.output.set(_state, 2);
          const total = 10 * _pieceSamples;
          final end = await read.move(1 << 40);
          expect(end?['sample'], total);
          await Future<void>.delayed(const Duration(milliseconds: 300));
          expect(read.outcome, isNull, reason: 'paused, the read waits');
          final back = await read.move(1000);
          expect(back?['sample'], 1000, reason: 'the move back is answered');
          final heardBefore = read.output.get(_heard);
          read.output.set(_state, 1);
          expect(await read.end(), containsPair('done', true));
          expect(read.output.heardSamples().sublist(heardBefore), [
            for (var k = 1000; k < total; k++) expected(k),
          ]);
        } finally {
          await read.close();
        }
      });

      test(
        'a move to the end before any sound played saves the read',
        () async {
          // Three pieces fit the output's queue, so generation ends unheard.
          final read = await start(pieces: 3, pieceMs: 2, playPerTick: 0);
          try {
            await generationEnded(read);
            expect(read.output.get(_heard), 0);
            final end = await read.move(1 << 40);
            expect(end?['sample'], 3 * _pieceSamples);
            read.output.set(_speed, 480);
            final outcome = await read.end();
            expect(outcome, containsPair('done', true), reason: '$outcome');
          } finally {
            await read.close();
          }
        },
      );
    });
  }
}
