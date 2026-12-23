import 'dart:io';
import 'dart:typed_data';

import 'package:jni/jni.dart';
import 'package:mp_audio_stream/ggtts_audio_session.dart';

import 'android_push.dart';
import 'output_timing.dart';
import 'pcm_queue.dart';

/// Android uses controlled AudioTrack playback to observe the presentation
/// head. A build can opt out if the platform output is unavailable.
const bool experimentalAndroidPlayback = bool.fromEnvironment(
  'GGTTS_EXPERIMENTAL_ANDROID_AUDIO',
  defaultValue: true,
);
const bool experimentalRouteRecovery = bool.fromEnvironment(
  'GGTTS_EXPERIMENTAL_ROUTE_RECOVERY',
  defaultValue: true,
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

/// Dropping what is queued, for a move inside a read still being made.
abstract interface class FlushablePlayback {
  bool get supportsFlush;

  /// Drops every queued sample and keeps the output open, paused or playing
  /// as it was. Returns the samples played so far, where the next push plays
  /// from (Android: presented by the track; desktop: handed to the device), or
  /// a negative value on failure.
  int flush();
}

/// An output another isolate can stop, as Stop does: a feeder that fails
/// after a move stops the output so the read learns of it at once (#1397).
abstract interface class StoppablePlayback {
  /// 0 on success; negative if the output is gone.
  int stop();
}

/// An output that stays silent after a flush until it holds enough audio, as
/// an Android track waits for its start threshold (#1397).
abstract interface class StartThresholdPlayback {
  /// Frames needed before playback starts after a flush: 0 if it starts at
  /// once, negative if unknown.
  int startFrames();
}

/// Where playback was when the read last checked, without asking the device
/// again (#1397). On Android a fresh check can end the read if the audio
/// device has just changed; this one cannot.
abstract interface class LastHeadPlayback {
  /// The last head read, or negative if unknown.
  int lastHead();
}

/// Handing a read's output to a new producer, for a move (#1396). Pushes are
/// admitted one at a time, so once [takeProducer] returns no push from an
/// earlier producer lands, and a flush after it leaves only the new
/// producer's audio to follow.
abstract interface class ProducerHandover {
  bool get supportsHandover;

  /// The new producer's number, or a negative value. From then on [push] and
  /// every earlier producer get [producerReplaced].
  int takeProducer();

  /// Writes what fits from [producer] and returns the samples accepted (0
  /// when the output is full), or -2 paused, -3 stopped or failed, or
  /// [producerReplaced]. Never waits, so a move never queues behind it.
  int pushAs(int producer, Float32List samples);
}

/// Optional, passive diagnostics from the controlled Android output.
abstract interface class PlaybackOutputTimingSource {
  bool get supportsOutputTiming;
  PlaybackOutputSnapshot? outputTiming();
}

/// Whether the current output still supports trustworthy text following.
abstract interface class PlaybackTrackingValidity {
  bool trackingValid();
}

/// Source PCM handed to a software output callback, not heard audio.
abstract interface class PlaybackHandoffSource {
  bool get supportsHandoff;
  int handedOffFrames();
}

class PlaybackRecoveryCandidate {
  const PlaybackRecoveryCandidate(
    this.generation,
    this.fence,
    this.head,
    this.submitted,
  );
  final int generation, fence, head, submitted;
}

abstract interface class PlaybackRecoverySource {
  int recoveryGeneration();
  PlaybackRecoveryCandidate? recoveryCandidate();
}

/// The error text for an Android interruption with coordinator reason [code]
/// (`InterruptionReason` in PlaybackCoordinator.kt).
String androidInterruptionMessage(int code) {
  final cause = switch (code) {
    1 => 'focus-transient',
    2 => 'focus',
    3 => 'activity-stopped',
    _ => 'output',
  };
  return 'Android audio was interrupted ($cause).';
}

/// An Android output interruption reported when the output is released
/// (#1342). The coordinator keeps the cause until release, and its release
/// fails for a session that was interrupted, so the release's failure is the
/// interruption, not a failed cleanup. A Stop that already ended the read
/// supersedes it.
class AndroidOutputInterrupted implements Exception {
  const AndroidOutputInterrupted(this.message);
  final String message;
  @override
  String toString() => message;
}

/// The interruption [audio] reports before it is released, or null.
AndroidOutputInterrupted? pendingOutputInterruption(ReadPlayback audio) {
  try {
    audio.state();
    return null;
  } on StateError catch (error) {
    return error.message.startsWith('Android audio was interrupted')
        ? AndroidOutputInterrupted(error.message)
        : null;
  } catch (_) {
    return null;
  }
}

/// Whether Stop left [session]'s output stopped, given the result of its
/// stop. Throws when the output is live and would not stop. An output
/// Android already interrupted has nothing left to stop, so Stop is
/// confirmed: the coordinator refuses to stop a failed session (#1342).
bool confirmOutputStop(ReadPlayback session, int stopResult) {
  if (stopResult == 0) return true;
  if (pendingOutputInterruption(session) != null) return true;
  if (session.state() != -1) throw StateError('Could not stop audio.');
  return false;
}

/// Synchronous per-read output. Other platforms use miniaudio.
class PlaybackSession
    implements
        ReadPlayback,
        PlaybackTrackingValidity,
        PlaybackRecoverySource,
        PlaybackHandoffSource,
        PlaybackOutputTimingSource,
        BufferedReadPlayback,
        FlushablePlayback,
        ProducerHandover,
        StoppablePlayback,
        StartThresholdPlayback,
        LastHeadPlayback {
  PlaybackSession._(this.id, this._native);
  final int id;
  final AudioSession? _native;
  static bool get nativeHandoffAvailable => AudioSession.handoffAvailable();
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
  bool get supportsHandoff => _native?.supportsHandoff ?? false;

  @override
  int handedOffFrames() => _native?.handedOffFrames() ?? -1;

  @override
  bool trackingValid() =>
      _native == null && _callInt('trackingValid', '(J)I', [id]) == 1;

  @override
  int recoveryGeneration() {
    if (_native != null || !experimentalRouteRecovery) return -1;
    try {
      return _call('recoveryGeneration', '(J)J', [id]);
    } catch (_) {
      return -1;
    }
  }

  @override
  PlaybackRecoveryCandidate? recoveryCandidate() {
    if (_native != null || !experimentalRouteRecovery) return null;
    try {
      final generation = recoveryGeneration();
      if (generation <= 0) return null;
      final fence = _call('recoveryFence', '(J)J', [id]);
      final head = _call('recoveryFrame', '(J)J', [id]);
      final submitted = _call('recoverySubmitted', '(J)J', [id]);
      if (recoveryGeneration() != generation ||
          fence < 0 ||
          head <= fence ||
          submitted < head)
        return null;
      return PlaybackRecoveryCandidate(generation, fence, head, submitted);
    } catch (_) {
      return null;
    }
  }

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

  @override
  bool get supportsFlush => _native?.supportsFlush ?? true;

  @override
  int flush() => _native?.flush() ?? _call('flush', '(J)J', [id]);

  @override
  bool get supportsHandover => _native?.supportsHandover ?? true;

  @override
  int takeProducer() =>
      _native?.takeProducer() ?? _call('takeProducer', '(J)J', [id]);

  @override
  int pushAs(int producer, Float32List samples) {
    if (_native != null) {
      // Desktop writes all or nothing: 0 is all, -1 is a full ring.
      final result = _native.pushAs(producer, samples);
      return result == 0 ? samples.length : (result == -1 ? 0 : result);
    }
    final buffer = JFloatArray.of(samples);
    try {
      final written = _callInt('pushAs', '(JJ[F)I', [id, producer, buffer]);
      return written == -5 ? -3 : written;
    } finally {
      buffer.release();
    }
  }

  int pause() => _native?.pause() ?? _callInt('pause', '(J)I', [id]);
  int resume() => _native?.resume() ?? _callInt('resume', '(J)I', [id]);
  @override
  int stop() => _native?.stop() ?? _callInt('stop', '(J)I', [id]);

  // Desktop plays whatever its ring holds; an Android track waits for its
  // start threshold.
  @override
  int startFrames() {
    if (_native != null) return 0;
    try {
      return _call('startFrames', '(J)J', [id]);
    } catch (_) {
      return -1;
    }
  }

  // Desktop reads its own ring, which never ends the read.
  @override
  int lastHead() {
    if (_native != null) return head();
    try {
      return _call('lastHead', '(J)J', [id]);
    } catch (_) {
      return -1;
    }
  }

  @override
  int release() => _native?.release() ?? _callInt('release', '(J)I', [id]);
  @override
  int state() {
    final value = _native?.state() ?? _callInt('status', '(J)I', [id]);
    if (value == -2) throw StateError(_interruption());
    return value;
  }

  /// The interruption with its cause, as the coordinator kept it through
  /// teardown (#1082): `focus-transient` (a call, a notification), `focus`
  /// (another app's playback), `activity-stopped` (the app left the screen)
  /// or `output`. No other app is named; Android does not say which.
  String _interruption() {
    if (_native != null) return 'Android audio was interrupted.';
    int code;
    try {
      code = _callInt('reason', '(J)I', [id]);
    } catch (_) {
      code = -1;
    }
    return androidInterruptionMessage(code);
  }

  /// Coherent AudioTrack head snapshot at a validated route revision.
  /// It describes track progress at observation time, not audible output.
  List<int> adaptiveTrackProgress() {
    if (_native != null) throw StateError('AudioTrack snapshot unavailable.');
    final host = _host;
    try {
      final values = host.staticMethodId('adaptiveProgress', '(J)[J').call(
        host,
        JLongArray.type,
        [id],
      );
      try {
        if (values.length != 5)
          throw StateError('Invalid AudioTrack snapshot.');
        return List<int>.generate(5, (i) => values[i], growable: false);
      } finally {
        values.release();
      }
    } finally {
      host.release();
    }
  }

  @override
  bool get supportsOutputTiming => _native == null;

  @override
  PlaybackOutputSnapshot? outputTiming() {
    if (!supportsOutputTiming) return null;
    final host = _host;
    try {
      final values = host.staticMethodId('outputTiming', '(J)[J').call(
        host,
        JLongArray.type,
        [id],
      );
      try {
        if (values.length != 6) return null;
        return PlaybackOutputSnapshot.fromPacked(
          List<int>.generate(6, (i) => values[i], growable: false),
        );
      } finally {
        values.release();
      }
    } finally {
      host.release();
    }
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
    final result = pushAdaptive(samples);
    return result == -5 ? -3 : result;
  }

  /// Android returns -5 only when this output session was stopped cleanly.
  /// Native backends retain their original return codes.
  int pushAdaptive(Float32List samples) {
    if (_native != null) {
      final result = _native.push(samples);
      // Only the Android coordinator proves the origin of -5.
      return result == -5 ? -3 : result;
    }
    return pushUntilAccepted(
      length: samples.length,
      state: state,
      write: (offset) {
        final buffer = JFloatArray.of(samples.sublist(offset));
        int written;
        try {
          written = _callInt('push', '(J[F)I', [id, buffer]);
        } finally {
          buffer.release();
        }
        return written;
      },
      interruption: _interruption,
    );
  }
}
