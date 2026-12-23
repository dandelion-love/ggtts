import 'dart:ffi';
import 'dart:io';
import 'dart:typed_data';
import 'package:ffi/ffi.dart';

typedef _NewC = Uint64 Function();
typedef _NewD = int Function();
typedef _SupportedC = Int64 Function();
typedef _SupportedD = int Function();
typedef _OpC = Int64 Function(Uint64);
typedef _OpD = int Function(int);
typedef _InitC = Int64 Function(Uint64, Int64, Int64, Int64, Int64, Int64);
typedef _InitD = int Function(int, int, int, int, int, int);
typedef _BufferedInitC = Int64 Function(
    Uint64, Int64, Int64, Int64, Int64, Int64, Int64);
typedef _BufferedInitD = int Function(int, int, int, int, int, int, int);
typedef _DiagnosticsC = Int64 Function(Uint64, Pointer<Uint32>, Uint64);
typedef _DiagnosticsD = int Function(int, Pointer<Uint32>, int);
typedef _PushC = Int64 Function(Uint64, Pointer<Float>, Int64);
typedef _PushD = int Function(int, Pointer<Float>, int);
typedef _PushAsC = Int64 Function(Uint64, Int64, Pointer<Float>, Int64);
typedef _PushAsD = int Function(int, int, Pointer<Float>, int);

/// One reservation for one read. Release even after stop-before-init.
/// Device transitions may block; invoke away from the UI isolate.
class AudioSession {
  AudioSession._(DynamicLibrary lib, this.id)
      : _init = lib.lookupFunction<_InitC, _InitD>('ma_stream_session_init'),
        _pause = lib.lookupFunction<_OpC, _OpD>('ma_stream_session_pause'),
        _resume = lib.lookupFunction<_OpC, _OpD>('ma_stream_session_resume'),
        _stop = lib.lookupFunction<_OpC, _OpD>('ma_stream_session_stop'),
        _release = lib.lookupFunction<_OpC, _OpD>('ma_stream_session_uninit'),
        _empty =
            lib.lookupFunction<_OpC, _OpD>('ma_stream_session_software_empty'),
        _state = lib.lookupFunction<_OpC, _OpD>("ma_stream_session_state"),
        _queued =
            lib.lookupFunction<_OpC, _OpD>('ma_stream_session_queued_frames'),
        _push = lib.lookupFunction<_PushC, _PushD>('ma_stream_session_push'),
        _initBuffered = _optionalBufferedInit(lib),
        _endInput = _optionalOp(lib, 'ma_stream_session_end_input'),
        _buffering = _optionalOp(lib, 'ma_stream_session_buffering'),
        _bufferDiagnostics = _optionalDiagnostics(lib),
        _handoff = _optionalHandoff(lib),
        _flush = _optionalOp(lib, 'ma_stream_session_flush'),
        _takeProducer = _optionalOp(lib, 'ma_stream_session_take_producer'),
        _pushAs = _optionalPushAs(lib),
        _handoffSupported = _optionalHandoffSupported(lib);

  static _BufferedInitD? _optionalBufferedInit(DynamicLibrary lib) {
    try {
      return lib.lookupFunction<_BufferedInitC, _BufferedInitD>(
          'ma_stream_session_init_buffered');
    } on ArgumentError {
      return null;
    }
  }

  static _OpD? _optionalHandoff(DynamicLibrary lib) {
    try {
      return lib
          .lookupFunction<_OpC, _OpD>('ma_stream_session_handed_off_frames');
    } on ArgumentError {
      return null;
    }
  }

  static _DiagnosticsD? _optionalDiagnostics(DynamicLibrary lib) {
    try {
      return lib.lookupFunction<_DiagnosticsC, _DiagnosticsD>(
          'ma_stream_session_buffer_diagnostics_v2');
    } on ArgumentError {
      return null;
    }
  }

  static _PushAsD? _optionalPushAs(DynamicLibrary lib) {
    try {
      return lib.lookupFunction<_PushAsC, _PushAsD>('ma_stream_session_push_as');
    } on ArgumentError {
      return null;
    }
  }

  static _OpD? _optionalOp(DynamicLibrary lib, String name) {
    try {
      return lib.lookupFunction<_OpC, _OpD>(name);
    } on ArgumentError {
      return null;
    }
  }

  static _SupportedD? _optionalHandoffSupported(DynamicLibrary lib) {
    try {
      return lib.lookupFunction<_SupportedC, _SupportedD>(
          'ma_stream_handoff_supported');
    } on ArgumentError {
      return null;
    }
  }

  static DynamicLibrary _library() {
    if (Platform.isLinux || Platform.isAndroid) {
      return DynamicLibrary.open('libmp_audio_stream.so');
    }
    if (Platform.isWindows) return DynamicLibrary.open('mp_audio_stream.dll');
    throw UnsupportedError(
        'Controlled audio is not supported on this platform.');
  }

  static AudioSession? reserve() {
    final lib = _library();
    final id = lib.lookupFunction<_NewC, _NewD>('ma_stream_session_new')();
    return id == 0 ? null : AudioSession._(lib, id);
  }

  static AudioSession attach(int id) {
    if (id <= 0) throw ArgumentError.value(id, 'id');
    return AudioSession._(_library(), id);
  }

  /// False for older libraries or platforms without lock-free accounting.
  static bool handoffAvailable() {
    try {
      final lib = _library();
      return _optionalHandoff(lib) != null &&
          _optionalHandoffSupported(lib)?.call() == 1;
    } catch (_) {
      return false;
    }
  }

  final int id;
  final _InitD _init;
  final _OpD _pause, _resume, _stop, _release, _empty, _state, _queued;
  final _OpD? _handoff, _flush;
  final _OpD? _takeProducer;
  final _PushAsD? _pushAs;
  final _SupportedD? _handoffSupported;
  final _PushD _push;
  final _BufferedInitD? _initBuffered;
  final _OpD? _endInput, _buffering;
  final _DiagnosticsD? _bufferDiagnostics;

  /// All three symbols are required; unsupported libraries never silently fall back.
  bool get supportsBufferedStart =>
      _initBuffered != null && _endInput != null && _buffering != null;

  int init({required int sampleRate, int channels = 1, int bufferMs = 5000}) =>
      _init(id, channels * bufferMs * sampleRate ~/ 1000, 0, channels,
          sampleRate, 0);

  /// Init an output gate with a high-water threshold and quarter-height low
  /// watermark. A write blocked by a partially full ring can release the gate
  /// early to ensure progress. endInput releases a short final tail. This does
  /// not imply hardware presentation or gap-free audio.
  int initBuffered(
      {required int sampleRate,
      required int bufferMs,
      required int prebufferMs,
      int channels = 1}) {
    if (!supportsBufferedStart) {
      throw UnsupportedError('Buffered audio start is unavailable.');
    }
    if (sampleRate <= 0 ||
        channels <= 0 ||
        bufferMs <= 0 ||
        prebufferMs < 0 ||
        prebufferMs > bufferMs) {
      throw ArgumentError('Invalid audio buffer configuration.');
    }
    final frames = prebufferMs * sampleRate ~/ 1000;
    if (prebufferMs > 0 && frames == 0) {
      throw ArgumentError('Prebuffer threshold is smaller than one frame.');
    }
    return _initBuffered!(id, channels * bufferMs * sampleRate ~/ 1000, 0,
        channels, sampleRate, 0, frames);
  }

  int endInput() {
    if (!supportsBufferedStart) {
      throw UnsupportedError('Buffered audio start is unavailable.');
    }
    return _endInput!(id);
  }

  /// 1 = startup/refill buffering, 0 = gate released, -1 = invalid/stopped.
  int buffering() {
    if (!supportsBufferedStart) {
      throw UnsupportedError('Buffered audio start is unavailable.');
    }
    return _buffering!(id);
  }

  /// Packed callback-observed software counters; null means unsupported.
  bool get supportsBufferDiagnostics => _bufferDiagnostics != null;
  List<int>? bufferDiagnostics() {
    final read = _bufferDiagnostics;
    if (read == null) return null;
    final values = calloc<Uint32>(5);
    try {
      if (read(id, values, 5) != 0) return null;
      return List<int>.generate(5, (index) => values[index], growable: false);
    } finally {
      calloc.free(values);
    }
  }

  int pause() => _pause(id);
  int resume() => _resume(id);
  int stop() => _stop(id);
  int release() => _release(id);

  /// 1 = software ring empty, 0 = nonempty, -1 = invalid session.
  int softwareEmpty() => _empty(id);

  /// Queued software frames, not frames presented by hardware; -1 if invalid.
  int queuedFrames() => _queued(id);

  /// Availability does not imply that audio has reached the hardware.
  bool get supportsHandoff =>
      _handoff != null && _handoffSupported?.call() == 1;

  /// Source frames supplied to output callbacks, or -1 if unavailable.
  int handedOffFrames() => _handoff?.call(id) ?? -1;

  /// False for older libraries, and where the handoff count is not kept.
  bool get supportsFlush => _flush != null && supportsHandoff;

  /// Drops every queued frame and keeps the session paused or running.
  /// Returns the frames handed off so far, where the next push plays from,
  /// or -1. Unsupported libraries never silently fall back.
  int flush() {
    if (_flush == null) throw UnsupportedError('Audio flush is unavailable.');
    return _flush(id);
  }

  /// False for older libraries, and where a move cannot flush.
  bool get supportsHandover =>
      _takeProducer != null && _pushAs != null && supportsFlush;

  /// Hands the output to a new producer and returns its number, or -1. From
  /// then on [push] and earlier producers get -10.
  int takeProducer() {
    if (_takeProducer == null) {
      throw UnsupportedError('Audio handover is unavailable.');
    }
    return _takeProducer(id);
  }

  /// -1 invalid, 0 reserved, 1 running, 2 paused, 3 stopped.
  int state() => _state(id);
  int push(Float32List samples) => _write(samples, (ptr) => _push(id, ptr, samples.length));

  /// As [push], from [producer]; -10 once a later producer has taken over.
  int pushAs(int producer, Float32List samples) {
    final push = _pushAs;
    if (push == null) throw UnsupportedError('Audio handover is unavailable.');
    return _write(samples, (ptr) => push(id, producer, ptr, samples.length));
  }

  int _write(Float32List samples, int Function(Pointer<Float>) write) {
    final ptr = calloc<Float>(samples.length);
    try {
      ptr.asTypedList(samples.length).setAll(0, samples);
      return write(ptr);
    } finally {
      calloc.free(ptr);
    }
  }
}
