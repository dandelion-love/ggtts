// Explicitly enabled integration of the optional ABI-10 software controller.
import 'dart:ffi';
import 'dart:typed_data';

import 'package:ffi/ffi.dart';

import 'adaptive_trial_logic.dart';
import 'pcm_queue.dart';

final class _Metrics extends Struct {
  @Size()
  external int pending;
  @Size()
  external int inFlight;
  @Size()
  external int target;
  @Int64()
  external int rateMillionths;
  @Uint64()
  external int pauseEpoch;
  @Int32()
  external int rateStale;
}

class AdaptiveTrialMetrics {
  const AdaptiveTrialMetrics(
    this.pending,
    this.inFlight,
    this.target,
    this.rateMillionths,
    this.pauseEpoch,
    this.rateStale,
  );
  final int pending, inFlight, target, rateMillionths, pauseEpoch, rateStale;
}

final class _Config extends Struct {
  @Size()
  external int size;
  @Uint32()
  external int rate;
  @Size()
  external int cap;
  @Size()
  external int min;
  @Size()
  external int initial;
  @Size()
  external int horizon;
  @Size()
  external int hysteresis;
  @Uint64()
  external int waitMs;
  @Uint64()
  external int stallMs;
  @Uint64()
  external int rateWindowMs;
  @Uint64()
  external int rateStaleMs;
}

typedef _NewC = Int32 Function(Pointer<_Config>, Pointer<Uint64>);
typedef _NewD = int Function(Pointer<_Config>, Pointer<Uint64>);
typedef _PushC = Int32 Function(Uint64, Pointer<Float>, Size, Uint32);
typedef _PushD = int Function(int, Pointer<Float>, int, int);
typedef _AvailableC = Uint32 Function();
typedef _AvailableD = int Function();
typedef _TakeC = Int32 Function(
  Uint64,
  Size,
  Pointer<Pointer<Float>>,
  Pointer<Size>,
);
typedef _TakeD = int Function(int, int, Pointer<Pointer<Float>>, Pointer<Size>);
typedef _IdC = Int32 Function(Uint64);
typedef _IdD = int Function(int);
typedef _OffsetC = Int32 Function(Uint64, Uint64);
typedef _OffsetD = int Function(int, int);
typedef _PauseC = Int32 Function(Uint64, Int32);
typedef _PauseD = int Function(int, int);
typedef _MetricsC = Int32 Function(Uint64, Pointer<_Metrics>);
typedef _MetricsD = int Function(int, Pointer<_Metrics>);
typedef _ClockFirstC = Int32 Function(Uint64, Size);
typedef _ClockFirstD = int Function(int, int);
typedef _ClockNewC = Int32 Function(Pointer<Uint64>);
typedef _ClockNewD = int Function(Pointer<Uint64>);
typedef _ClockStateC = Int32 Function(Uint64, Pointer<Int32>);
typedef _ClockStateD = int Function(int, Pointer<Int32>);
typedef _ClockTickC = Int32 Function(Uint64, Size, Int32, Pointer<Int32>);
typedef _ClockTickD = int Function(int, int, int, Pointer<Int32>);
typedef _PcmFreeC = Void Function(Pointer<Float>, Size);
typedef _PcmFreeD = void Function(Pointer<Float>, int);

/// Every method is synchronous. Run potentially blocking push/take off the UI isolate.
/// Each isolate attaches to the same opaque, non-reused native id.
class AdaptiveTrialApi {
  AdaptiveTrialApi._(DynamicLibrary lib)
    : _library = lib,
      _available = lib.lookupFunction<_AvailableC, _AvailableD>(
        'ggtts_adaptive_available',
      ),
      _new = lib.lookupFunction<_NewC, _NewD>('ggtts_adaptive_new'),
      _push = lib.lookupFunction<_PushC, _PushD>('ggtts_adaptive_push'),
      _take = lib.lookupFunction<_TakeC, _TakeD>('ggtts_adaptive_take'),
      _boundary = lib.lookupFunction<_OffsetC, _OffsetD>(
        'ggtts_adaptive_boundary',
      ),
      _end = lib.lookupFunction<_IdC, _IdD>('ggtts_adaptive_end'),
      _ack = lib.lookupFunction<_OffsetC, _OffsetD>('ggtts_adaptive_ack'),
      _stop = lib.lookupFunction<_IdC, _IdD>('ggtts_adaptive_stop'),
      _free = lib.lookupFunction<_IdC, _IdD>('ggtts_adaptive_free'),
      _metrics = lib.lookupFunction<_MetricsC, _MetricsD>(
        'ggtts_adaptive_metrics',
      ),
      _clockNew = lib.lookupFunction<_ClockNewC, _ClockNewD>(
        'ggtts_adaptive_clock_new',
      ),
      _clockStart = lib.lookupFunction<_IdC, _IdD>(
        'ggtts_adaptive_clock_start',
      ),
      _clockBind = lib.lookupFunction<_OffsetC, _OffsetD>(
        'ggtts_adaptive_clock_bind',
      ),
      _clockTick = lib.lookupFunction<_ClockTickC, _ClockTickD>(
        'ggtts_adaptive_clock_tick',
      ),
      _clockPause = lib.lookupFunction<_PauseC, _PauseD>(
        'ggtts_adaptive_clock_pause',
      ),
      _clockState = lib.lookupFunction<_ClockStateC, _ClockStateD>(
        'ggtts_adaptive_clock_is_stopped',
      ),
      _clockStop = lib.lookupFunction<_IdC, _IdD>('ggtts_adaptive_clock_stop'),
      _clockFree = lib.lookupFunction<_IdC, _IdD>('ggtts_adaptive_clock_free'),
      _pcmFree = lib.lookupFunction<_PcmFreeC, _PcmFreeD>('ggtts_pcm_free');
  _ClockFirstD? _recordFirst;
  bool get hasFirstClockRecord => _recordFirst != null;
  factory AdaptiveTrialApi(DynamicLibrary lib) {
    try {
      final abi = lib.lookupFunction<_AvailableC, _AvailableD>(
        'ggtts_abi_version',
      )();
      if (abi < 10)
        throw UnsupportedError(
          'Adaptive software buffering requires native ABI 10.',
        );
      final api = AdaptiveTrialApi._(lib);
      if (abi >= 11) {
        api._recordFirst = lib.lookupFunction<_ClockFirstC, _ClockFirstD>(
          'ggtts_adaptive_clock_record_first',
        );
      }
      if (api._available() != 1)
        throw UnsupportedError('Adaptive software buffering is unavailable.');
      return api;
    } on ArgumentError {
      throw UnsupportedError(
        'Adaptive software buffering is unavailable in this native library.',
      );
    }
  }
  final DynamicLibrary _library;
  final _AvailableD _available;
  final _NewD _new;
  final _PushD _push;
  final _TakeD _take;
  final _OffsetD _boundary, _ack;
  final _IdD _end, _stop, _free;

  final _MetricsD _metrics;
  final _ClockNewD _clockNew;
  final _IdD _clockStart, _clockStop, _clockFree;
  final _OffsetD _clockBind;
  final _ClockTickD _clockTick;
  final _ClockStateD _clockState;
  final _PauseD _clockPause;
  final _PcmFreeD _pcmFree;
  void _check(int rc, String op) {
    if (rc == -5) throw ReadStopped();
    if (rc != 0) throw StateError('Adaptive buffering $op failed ($rc).');
  }

  bool get defaultBoundaryPrefetch =>
      _library.lookupFunction<_AvailableC, _AvailableD>(
        'ggtts_abi_version',
      )() >=
      19;

  void enableBoundaryPrefetch(int id) {
    try {
      final version = _library.lookupFunction<_AvailableC, _AvailableD>(
        'ggtts_abi_version',
      )();
      if (version < 18)
        throw UnsupportedError('Boundary prefetch requires native ABI 18.');
      final enable = _library.lookupFunction<_IdC, _IdD>(
        'ggtts_adaptive_enable_boundary_prefetch',
      );
      _check(enable(id), 'boundary prefetch');
    } on ArgumentError {
      throw UnsupportedError('Boundary prefetch is unavailable.');
    }
  }

  int create({
    required int rate,
    required int cap,
    required int min,
    required int initial,
    required int horizon,
    required int hysteresis,
    required int waitMs,
    required int stallMs,
    required int rateWindowMs,
    required int rateStaleMs,
  }) => using((a) {
    if (_available() != 1)
      throw UnsupportedError('Adaptive software buffering unavailable.');
    final out = a<Uint64>();
    final config = a<_Config>();
    config.ref
      ..size = sizeOf<_Config>()
      ..rate = rate
      ..cap = cap
      ..min = min
      ..initial = initial
      ..horizon = horizon
      ..hysteresis = hysteresis
      ..waitMs = waitMs
      ..stallMs = stallMs
      ..rateWindowMs = rateWindowMs
      ..rateStaleMs = rateStaleMs;
    _check(_new(config, out), 'create');
    if (out.value == 0)
      throw StateError('Adaptive buffering returned no handle.');
    return out.value;
  });
  void push(int id, Float32List pcm, int rate) => using((a) {
    if (pcm.isEmpty) return;
    final data = a<Float>(pcm.length);
    data.asTypedList(pcm.length).setAll(0, pcm);
    _check(_push(id, data, pcm.length, rate), 'push');
  });

  /// Null means either clean EOF or Stop; callers must consult their own terminal state.
  Float32List? take(int id, int limit) => using((a) {
    final ptr = a<Pointer<Float>>();
    final len = a<Size>();
    _check(_take(id, limit, ptr, len), 'take');
    if (ptr.value == nullptr) {
      if (len.value != 0)
        throw StateError('Invalid adaptive buffering output.');
      return null;
    }
    try {
      return Float32List.fromList(ptr.value.asTypedList(len.value));
    } finally {
      _pcmFree(ptr.value, len.value);
    }
  });
  void boundary(int id, int end) => _check(_boundary(id, end), 'boundary');
  void end(int id) => _check(_end(id), 'end');
  void acknowledge(int id, int end) => _check(_ack(id, end), 'acknowledge');

  void stop(int id) => _check(_stop(id), 'stop');
  void free(int id) => _check(_free(id), 'free');
  AdaptiveTrialMetrics metrics(int id) => using((a) {
    final m = a<_Metrics>();
    _check(_metrics(id, m), 'metrics');
    return AdaptiveTrialMetrics(
      m.ref.pending,
      m.ref.inFlight,
      m.ref.target,
      m.ref.rateMillionths,
      m.ref.pauseEpoch,
      m.ref.rateStale,
    );
  });
  int clockNew() => using((a) {
    final out = a<Uint64>();
    _check(_clockNew(out), 'clock create');
    if (out.value == 0) throw StateError('Adaptive clock returned no handle.');
    return out.value;
  });
  void clockStart(int clock) => _check(_clockStart(clock), 'clock start');
  void clockBind(int clock, int buffer) =>
      _check(_clockBind(clock, buffer), 'clock bind');
  void clockRecordFirst(int clock, int frames) =>
      _check(_recordFirst!(clock, frames), 'first clock record');
  bool clockTick(int clock, int frames, {required bool end}) => using((a) {
    final accepted = a<Int32>();
    _check(_clockTick(clock, frames, end ? 1 : 0, accepted), 'clock tick');
    return accepted.value != 0;
  });
  void clockPause(int clock, bool pause) =>
      _check(_clockPause(clock, pause ? 1 : 0), 'clock pause');
  bool clockStopped(int clock) => using((a) {
    final state = a<Int32>();
    _check(_clockState(clock, state), 'clock status');
    return state.value != 0;
  });
  void clockStop(int clock) => _check(_clockStop(clock), 'clock stop');
  void clockFree(int clock) => _check(_clockFree(clock), 'clock free');
}

/// Render-isolate side of one native trial queue.
class AdaptiveFfiProducer implements AdaptiveProducerPort {
  AdaptiveFfiProducer(this.api, this.id, this.rate, this.clock);
  final AdaptiveTrialApi api;
  final int id;
  final int rate;
  final int clock;
  @override
  void generationStart() => api.clockStart(clock);
  @override
  void generationEnd(int frames) => api.clockTick(clock, frames, end: true);
  @override
  void push(Float32List samples) => api.push(id, samples, rate);
  @override
  void sentenceEnd(int end) => api.boundary(id, end);
}
