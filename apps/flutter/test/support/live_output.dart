// The stand-ins a live read runs against in tests (#1396, #1397): an output
// whose state lives in native memory, so a worker isolate, the feeder isolate
// and the test all reach it by address, as the real output is reached by
// session id; and a slow engine that writes known samples.
import 'dart:ffi';
import 'dart:io';
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:ffi/ffi.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/pcm_queue.dart' show producerReplaced;
import 'package:ggtts_app/playback_session.dart';
import 'package:ggtts_app/resident_model.dart' show ResidentStopped;
import 'package:ggtts_app/shared_engine_session.dart';

const liveRate = 24000;
const livePieceSamples = 2400;

/// The most frames one write takes, as on Android.
const liveMaxWrite = 2048;
const liveCapacity = 9600;
const liveRing = 1 << 16;
const liveHeardMax = 1 << 19;
const liveHeader = 18;

// Header slots.
const slotProducer = 0,
    slotState = 1,
    slotTail = 2,
    slotHead = 3,
    slotFlushTo = 4;
const slotPlayed = 5, slotHeard = 6, slotInterrupted = 7, slotGenerated = 8;
// 1: Android-like, with presentation tracking. Frames per 10 ms tick.
const slotAndroid = 9, slotSpeed = 10;
// 1: the feeder's pushes throw, as a failed feeder output would. 2: the
// feeder's own view of the output throws, before any move.
const slotFailFeeder = 11;
// Outputs attached so far: the worker's first, then the feeder's.
const slotAttaches = 12;
// Samples a track needs queued before it starts after a flush, as an
// Android track needs its start threshold; and whether it has started.
const slotMinFill = 13, slotStarted = 14;
// Samples the output's queue holds; 0 for [liveCapacity].
const slotRoom = 15;
// 1: the output cannot report its start threshold, as an Android build
// that cannot read it, though the track still waits for [slotMinFill].
const slotStartUnknown = 16;
// 1: once the output is interrupted, the engine reports the stop as a
// resident engine does ([ResidentStopped]) rather than as [ReadStopped].
const slotResidentStop = 17;

/// The sample value the fake engine generates at stream sample [k], as int16.
int expected(int k) => (k * 7919) % 20001 - 10000;

/// An output with all-or-nothing pushes, a bounded queue, a flush that
/// drops it, and a producer number for moves. Desktop-like by default;
/// Android-like with [slotAndroid] set: presentation tracking, whose counts read
/// -1 once the session is stopped. An interruption makes [state] throw, as
/// Android's does.
class SharedOutput
    implements
        ReadPlayback,
        ProducerHandover,
        FlushablePlayback,
        PlaybackHandoffSource,
        StoppablePlayback,
        StartThresholdPlayback,
        LastHeadPlayback {
  SharedOutput(int address)
    : _h = Pointer<Int64>.fromAddress(address),
      _q = Pointer<Float>.fromAddress(address + liveHeader * 8),
      _out = Pointer<Float>.fromAddress(
        address + liveHeader * 8 + liveRing * 4,
      );

  static int allocate({required bool android, required int speed}) {
    final bytes = liveHeader * 8 + (liveRing + liveHeardMax) * 4;
    final p = calloc<Uint8>(bytes);
    final h = p.cast<Int64>();
    h[slotState] = 1;
    h[slotAndroid] = android ? 1 : 0;
    h[slotSpeed] = speed;
    return p.address;
  }

  static void free(int address) =>
      calloc.free(Pointer<Uint8>.fromAddress(address));

  final Pointer<Int64> _h;
  final Pointer<Float> _q, _out;

  int get _queued => _h[slotTail] - math.max(_h[slotHead], _h[slotFlushTo]);
  bool get _down => _h[slotInterrupted] == 1;
  int get _roomFor => _h[slotRoom] > 0 ? _h[slotRoom] : liveCapacity;

  void _append(Float32List samples, int n) {
    final tail = _h[slotTail];
    for (var i = 0; i < n; i++) {
      _q[(tail + i) % liveRing] = samples[i];
    }
    _h[slotTail] = tail + n;
  }

  @override
  int state() {
    if (_down) throw StateError('Android audio was interrupted (test).');
    return _h[slotState];
  }

  @override
  int push(Float32List samples) {
    if (_down || _h[slotState] == 3) return -3;
    if (_h[slotProducer] != 0) return producerReplaced;
    if (_h[slotState] == 2) return -2;
    if (_queued + samples.length > _roomFor) return -1;
    _append(samples, samples.length);
    return 0;
  }

  @override
  int pushAs(int producer, Float32List samples) {
    if (_h[slotFailFeeder] == 1) {
      throw StateError('Feeder output failed (test).');
    }
    // Android's ControlledPcmSession.write refuses more at once.
    if (samples.length > liveMaxWrite) {
      throw StateError('Failed requirement: ${samples.length} > $liveMaxWrite');
    }
    if (producer != _h[slotProducer]) return producerReplaced;
    if (_down || _h[slotState] == 3) return -3;
    if (_h[slotState] == 2) return -2;
    final n = math.min(samples.length, _roomFor - _queued);
    _append(samples, n);
    return n;
  }

  @override
  int stop() {
    if (_down) return -1;
    _h[slotState] = 3;
    return 0;
  }

  @override
  int takeProducer() {
    if (_down || _h[slotState] == 3) return -1;
    return _h[slotProducer] = _h[slotProducer] + 1;
  }

  @override
  int flush() {
    if (_down || _h[slotState] == 3) return -1;
    _h[slotStarted] = 0;
    _h[slotFlushTo] = _h[slotTail];
    return _h[slotPlayed];
  }

  @override
  bool get supportsHandover => true;
  @override
  bool get supportsFlush => true;
  @override
  bool get supportsHandoff => true;
  @override
  int handedOffFrames() => _h[slotPlayed];
  @override
  bool get usesPresentationTracking => _h[slotAndroid] == 1;
  @override
  int init({required int sampleRate}) => 0;
  @override
  int release() => 0;
  @override
  int queuedFrames() => _queued;
  @override
  int startFrames() => _h[slotStartUnknown] == 1 ? -1 : _h[slotMinFill];
  @override
  int lastHead() => _h[slotPlayed];

  // A flush drops the queued frames from the count, as on Android.
  @override
  int submitted() {
    if (usesPresentationTracking) state();
    if (usesPresentationTracking && _h[slotState] == 3) return -1;
    return _h[slotPlayed] + _queued;
  }

  @override
  int head() {
    if (usesPresentationTracking) state();
    if (usesPresentationTracking && _h[slotState] == 3) return -1;
    return _h[slotPlayed];
  }

  // The test's side: the device playing.
  void play(int frames) {
    if (_down || _h[slotState] != 1) return;
    if (_h[slotStarted] == 0) {
      if (_queued < _h[slotMinFill]) return;
      _h[slotStarted] = 1;
    }
    final from = math.max(_h[slotHead], _h[slotFlushTo]);
    final n = math.min(frames, _h[slotTail] - from);
    final heard = _h[slotHeard];
    for (var i = 0; i < n && heard + i < liveHeardMax; i++) {
      _out[heard + i] = _q[(from + i) % liveRing];
    }
    _h[slotHead] = from + n;
    _h[slotPlayed] = _h[slotPlayed] + n;
    _h[slotHeard] = heard + n;
  }

  List<int> heardSamples() => [
    for (var i = 0; i < _h[slotHeard]; i++) (_out[i] * 32767).round(),
  ];

  void set(int slot, int value) => _h[slot] = value;
  int get(int slot) => _h[slot];
}

/// The feeder's view of the shared output; with [slotFailFeeder] at 2 it
/// throws, though the read's own view works.
class FeederSideOutput extends SharedOutput {
  FeederSideOutput(super.address);
  void _check() {
    if (get(slotFailFeeder) == 2) {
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

class SlowApi implements SharedModelApi {
  SlowApi(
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
      final samples = Float32List(livePieceSamples);
      for (var j = 0; j < livePieceSamples; j++) {
        samples[j] = expected(i * livePieceSamples + j) / 32767;
      }
      output.set(slotGenerated, i + 1);
      if (!onPiece(Pcm(samples, liveRate))) return;
    }
    // The engine finishing after its last piece. A resident engine stops as
    // soon as the output is interrupted, before the read's own checks see it.
    final tail = Stopwatch()..start();
    while (tail.elapsedMilliseconds < tailMs) {
      if (output.get(slotResidentStop) == 1 &&
          output.get(slotInterrupted) == 1) {
        throw const ResidentStopped();
      }
      sleep(const Duration(milliseconds: 2));
    }
  }
}

ReadPlayback Function(int) attachShared(int address) => (_) {
  final shared = SharedOutput(address);
  final attached = shared.get(slotAttaches);
  shared.set(slotAttaches, attached + 1);
  return attached == 0 ? shared : FeederSideOutput(address);
};
