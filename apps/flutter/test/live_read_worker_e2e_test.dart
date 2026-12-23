// The read worker, the feeder isolate and the output together (#1396). The
// worker runs in its own isolate with a slow fake engine; the output's state
// lives in native memory, which the worker, the feeder isolate and this test
// all reach by address, as the real native output is reached by session id.
import 'dart:async';
import 'dart:ffi';
import 'dart:io';
import 'dart:isolate';
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:ffi/ffi.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/main.dart'
    show readEndedShortNotice, renderWithSession;
import 'package:ggtts_app/pcm_queue.dart' show producerReplaced;
import 'package:ggtts_app/playback_session.dart';
import 'package:ggtts_app/shared_engine_session.dart';

const _rate = 24000;
const _pieceSamples = 2400;
const _capacity = 9600;
const _ring = 1 << 16;
const _heardMax = 1 << 19;
const _header = 16;

// Header slots.
const _producer = 0, _state = 1, _tail = 2, _head = 3, _flushTo = 4;
const _played = 5, _heard = 6, _interrupted = 7, _generated = 8;
// 1: Android-like, with presentation tracking. Frames per 10 ms tick.
const _android = 9, _speed = 10;
// 1: the feeder's pushes throw, as a failed feeder output would. 2: the
// feeder's own view of the output throws, before any move.
const _failFeeder = 11;
// Outputs attached so far: the worker's first, then the feeder's.
const _attaches = 12;
// Samples a track needs queued before it starts after a flush, as an
// Android track needs its start threshold; and whether it has started.
const _minFill = 13, _started = 14;
// Samples the output's queue holds; 0 for [_capacity].
const _room = 15;

/// The sample value the fake engine generates at stream sample [k], as int16.
int expected(int k) => (k * 7919) % 20001 - 10000;

/// An output with all-or-nothing pushes, a bounded queue, a flush that
/// drops it, and a producer number for moves. Desktop-like by default;
/// Android-like with [_android] set: presentation tracking, whose counts read
/// -1 once the session is stopped. An interruption makes [state] throw, as
/// Android's does.
class SharedOutput
    implements
        ReadPlayback,
        ProducerHandover,
        FlushablePlayback,
        PlaybackHandoffSource,
        StoppablePlayback,
        StartThresholdPlayback {
  SharedOutput(int address)
    : _h = Pointer<Int64>.fromAddress(address),
      _q = Pointer<Float>.fromAddress(address + _header * 8),
      _out = Pointer<Float>.fromAddress(address + _header * 8 + _ring * 4);

  static int allocate({required bool android, required int speed}) {
    final bytes = _header * 8 + (_ring + _heardMax) * 4;
    final p = calloc<Uint8>(bytes);
    final h = p.cast<Int64>();
    h[_state] = 1;
    h[_android] = android ? 1 : 0;
    h[_speed] = speed;
    return p.address;
  }

  static void free(int address) =>
      calloc.free(Pointer<Uint8>.fromAddress(address));

  final Pointer<Int64> _h;
  final Pointer<Float> _q, _out;

  int get _queued => _h[_tail] - math.max(_h[_head], _h[_flushTo]);
  bool get _down => _h[_interrupted] == 1;
  int get _roomFor => _h[_room] > 0 ? _h[_room] : _capacity;

  void _append(Float32List samples, int n) {
    final tail = _h[_tail];
    for (var i = 0; i < n; i++) {
      _q[(tail + i) % _ring] = samples[i];
    }
    _h[_tail] = tail + n;
  }

  @override
  int state() {
    if (_down) throw StateError('Android audio was interrupted (test).');
    return _h[_state];
  }

  @override
  int push(Float32List samples) {
    if (_down || _h[_state] == 3) return -3;
    if (_h[_producer] != 0) return producerReplaced;
    if (_h[_state] == 2) return -2;
    if (_queued + samples.length > _roomFor) return -1;
    _append(samples, samples.length);
    return 0;
  }

  @override
  int pushAs(int producer, Float32List samples) {
    if (_h[_failFeeder] == 1) throw StateError('Feeder output failed (test).');
    if (producer != _h[_producer]) return producerReplaced;
    if (_down || _h[_state] == 3) return -3;
    if (_h[_state] == 2) return -2;
    final n = math.min(samples.length, _roomFor - _queued);
    _append(samples, n);
    return n;
  }

  @override
  int stop() {
    if (_down) return -1;
    _h[_state] = 3;
    return 0;
  }

  @override
  int takeProducer() {
    if (_down || _h[_state] == 3) return -1;
    return _h[_producer] = _h[_producer] + 1;
  }

  @override
  int flush() {
    if (_down || _h[_state] == 3) return -1;
    _h[_started] = 0;
    _h[_flushTo] = _h[_tail];
    return _h[_played];
  }

  @override
  bool get supportsHandover => true;
  @override
  bool get supportsFlush => true;
  @override
  bool get supportsHandoff => true;
  @override
  int handedOffFrames() => _h[_played];
  @override
  bool get usesPresentationTracking => _h[_android] == 1;
  @override
  int init({required int sampleRate}) => 0;
  @override
  int release() => 0;
  @override
  int queuedFrames() => _queued;
  @override
  int startFrames() => _h[_minFill];

  // A flush drops the queued frames from the count, as on Android.
  @override
  int submitted() {
    if (usesPresentationTracking) state();
    if (usesPresentationTracking && _h[_state] == 3) return -1;
    return _h[_played] + _queued;
  }

  @override
  int head() {
    if (usesPresentationTracking) state();
    if (usesPresentationTracking && _h[_state] == 3) return -1;
    return _h[_played];
  }

  // The test's side: the device playing.
  void play(int frames) {
    if (_down || _h[_state] != 1) return;
    if (_h[_started] == 0) {
      if (_queued < _h[_minFill]) return;
      _h[_started] = 1;
    }
    final from = math.max(_h[_head], _h[_flushTo]);
    final n = math.min(frames, _h[_tail] - from);
    final heard = _h[_heard];
    for (var i = 0; i < n && heard + i < _heardMax; i++) {
      _out[heard + i] = _q[(from + i) % _ring];
    }
    _h[_head] = from + n;
    _h[_played] = _h[_played] + n;
    _h[_heard] = heard + n;
  }

  List<int> heardSamples() => [
    for (var i = 0; i < _h[_heard]; i++) (_out[i] * 32767).round(),
  ];

  void set(int slot, int value) => _h[slot] = value;
  int get(int slot) => _h[slot];
}

/// The feeder's view of the shared output; with [_failFeeder] at 2 it
/// throws, though the read's own view works.
class _FeederSide extends SharedOutput {
  _FeederSide(super.address);
  void _check() {
    if (get(_failFeeder) == 2) {
      throw StateError('Feeder output failed (test).');
    }
  }

  @override
  int queuedFrames() {
    _check();
    return super.queuedFrames();
  }

  @override
  int head() {
    _check();
    return super.head();
  }
}

class _SlowApi implements SharedModelApi {
  _SlowApi(
    this.address,
    this.pieces,
    this.pieceMs, {
    this.gapAfter,
    this.gapMs = 0,
    this.tailMs = 0,
  });
  final int address, pieces, pieceMs, gapMs, tailMs;

  /// After this many pieces, the next one takes [gapMs] more.
  final int? gapAfter;
  @override
  int load(
    Map<String, Object?> document,
    void Function(String) notice,
    int? token, {
    required bool withProgress,
  }) => 1;
  @override
  Map<String, Object?> schema() => {};
  @override
  Map<String, Object?> capabilities(int handle) => {};
  @override
  void free(int handle) {}
  @override
  void render(
    int handle,
    String text,
    Map<String, Object?> options,
    bool Function(Pcm) onPiece,
    int? token,
  ) {
    final output = SharedOutput(address);
    for (var i = 0; i < pieces; i++) {
      sleep(Duration(milliseconds: pieceMs + (i == gapAfter ? gapMs : 0)));
      final samples = Float32List(_pieceSamples);
      for (var j = 0; j < _pieceSamples; j++) {
        samples[j] = expected(i * _pieceSamples + j) / 32767;
      }
      output.set(_generated, i + 1);
      if (!onPiece(Pcm(samples, _rate))) return;
    }
    // The engine finishing after its last piece.
    sleep(Duration(milliseconds: tailMs));
  }
}

ReadPlayback Function(int) _attach(int address) => (_) {
  final shared = SharedOutput(address);
  final attached = shared.get(_attaches);
  shared.set(_attaches, attached + 1);
  return attached == 0 ? shared : _FeederSide(address);
};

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

      for (final moved in [false, true])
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
