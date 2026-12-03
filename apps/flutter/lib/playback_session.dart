import 'dart:io';
import 'dart:typed_data';

import 'package:jni/jni.dart';
import 'package:mp_audio_stream/ggtts_audio_session.dart';

/// The Android AudioTrack/JNI prototype is opt-in until its route ordering and
/// actual Android execution are verified. Software handoff is not presentation.
const bool experimentalAndroidPlayback = bool.fromEnvironment(
  'GGTTS_EXPERIMENTAL_ANDROID_AUDIO',
  defaultValue: false,
);

bool useAndroidPlaybackBridge({
  required bool isAndroid,
  bool experimental = experimentalAndroidPlayback,
}) => isAndroid && experimental;

/// Allow up to 20 seconds of mono PCM while bounding the native ring to
/// 960,000 float samples (3.84 MB), even for higher sample rates.
const int maxPlaybackBufferSamples = 960000;
const int targetPlaybackBufferMs = 20000;

int playbackBufferMs(int sampleRate) {
  if (sampleRate <= 0 || sampleRate > 192000) {
    throw ArgumentError.value(
      sampleRate,
      'sampleRate',
      'unsupported audio rate',
    );
  }
  final bounded = maxPlaybackBufferSamples * 1000 ~/ sampleRate;
  return bounded < targetPlaybackBufferMs ? bounded : targetPlaybackBufferMs;
}

/// Largest mono write guaranteed to fit the configured native software ring.
/// Uses the exact integer sizing passed to AudioSession.init.
int adaptiveOutputChunkFrames(int sampleRate) {
  final frames = playbackBufferMs(sampleRate) * sampleRate ~/ 1000;
  if (frames <= 0)
    throw UnsupportedError('Audio output ring capacity is unavailable.');
  return frames < 2048 ? frames : 2048;
}

/// Per-read output operations used by the renderer.
abstract interface class ReadPlayback {
  bool get usesPresentationTracking;
  int init({required int sampleRate});
  int state();
  int release();
  int queuedFrames();
  int submitted();
  int head();
  int push(Float32List samples);
}

/// Optional bounded startup/refill gate on the shared software output session.
abstract interface class BufferedReadPlayback {
  bool get supportsBufferedStart;
  bool get supportsBufferDiagnostics;
  List<int>? bufferDiagnostics();
  int initBuffered({required int sampleRate, required int prebufferMs});
  int endInput();
}

/// Synchronous per-read output. All platforms default to miniaudio.
class PlaybackSession implements ReadPlayback, BufferedReadPlayback {
  PlaybackSession._(this.id, this._native);
  final int id;
  final AudioSession? _native;
  static JClass get _host =>
      JClass.forName('dev/ggtts/ggtts_app/AndroidPlaybackBridge');

  static int _call(String method, String signature, List<Object?> args) {
    final host = _host;
    try {
      return host
          .staticMethodId(method, signature)
          .call(host, jlong.type, args);
    } finally {
      host.release();
    }
  }

  static int _callInt(String method, String signature, List<Object?> args) {
    final host = _host;
    try {
      return host.staticMethodId(method, signature).call(host, jint.type, args);
    } finally {
      host.release();
    }
  }

  static PlaybackSession? reserve({bool? isAndroid}) {
    if (!useAndroidPlaybackBridge(isAndroid: isAndroid ?? Platform.isAndroid)) {
      final native = AudioSession.reserve();
      return native == null ? null : PlaybackSession._(native.id, native);
    }
    final id = _call('reserve', '()J', []);
    return id == 0 ? null : PlaybackSession._(id, null);
  }

  static PlaybackSession attach(int id, {bool? isAndroid}) =>
      useAndroidPlaybackBridge(isAndroid: isAndroid ?? Platform.isAndroid)
      ? PlaybackSession._(id, null)
      : PlaybackSession._(id, AudioSession.attach(id));

  @override
  bool get usesPresentationTracking => _native == null;

  @override
  int init({required int sampleRate}) =>
      _native?.init(
        sampleRate: sampleRate,
        bufferMs: playbackBufferMs(sampleRate),
      ) ??
      _callInt('init', '(JI)I', [id, sampleRate]);
  @override
  bool get supportsBufferedStart => _native?.supportsBufferedStart ?? false;

  @override
  bool get supportsBufferDiagnostics =>
      _native?.supportsBufferDiagnostics ?? false;

  @override
  int initBuffered({required int sampleRate, required int prebufferMs}) {
    if (!supportsBufferedStart) {
      throw UnsupportedError(
        'Buffered output is unavailable for this audio backend.',
      );
    }
    return _native!.initBuffered(
      sampleRate: sampleRate,
      bufferMs: playbackBufferMs(sampleRate),
      prebufferMs: prebufferMs,
    );
  }

  @override
  int endInput() {
    if (!supportsBufferedStart) {
      throw UnsupportedError(
        'Buffered output is unavailable for this audio backend.',
      );
    }
    return _native!.endInput();
  }

  /// Packed atomic software callback counters; null for unsupported output.
  @override
  List<int>? bufferDiagnostics() => _native?.bufferDiagnostics();

  int pause() => _native?.pause() ?? _callInt('pause', '(J)I', [id]);
  int resume() => _native?.resume() ?? _callInt('resume', '(J)I', [id]);
  int stop() => _native?.stop() ?? _callInt('stop', '(J)I', [id]);
  @override
  int release() => _native?.release() ?? _callInt('release', '(J)I', [id]);
  @override
  int state() {
    final value = _native?.state() ?? _callInt('status', '(J)I', [id]);
    if (value == -2) throw StateError('Android audio was interrupted.');
    return value;
  }

  int softwareEmpty() => _native!.softwareEmpty();
  @override
  int queuedFrames() => _native!.queuedFrames();
  @override
  int submitted() => _call('submitted', '(J)J', [id]);
  @override
  int head() => _call('head', '(J)J', [id]);

  /// Bounded nonblocking writes, preserving partial-write offsets.
  @override
  int push(Float32List samples) {
    if (_native != null) return _native.push(samples);
    final deadline = Stopwatch()..start();
    var offset = 0;
    while (offset < samples.length) {
      if (deadline.elapsed > const Duration(seconds: 30)) {
        throw StateError('Android audio output stalled.');
      }
      final status = state();
      if (status == 3 || status < 0) return -3;
      if (status == 2) {
        sleep(const Duration(milliseconds: 10));
        continue;
      }
      final buffer = JFloatArray.of(samples.sublist(offset));
      int written;
      try {
        written = _callInt('push', '(J[F)I', [id, buffer]);
      } finally {
        buffer.release();
      }
      if (written == -3) throw StateError('Android audio was interrupted.');
      if (written < 0) throw StateError('Android audio write failed.');
      if (written == 0) {
        sleep(const Duration(milliseconds: 10));
        continue;
      }
      offset += written;
      deadline.reset();
    }
    return 0;
  }
}
