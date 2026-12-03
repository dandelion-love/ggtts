import 'dart:async';
import 'dart:isolate';
import 'dart:developer' show Timeline;

import 'playback_session.dart';
import 'queue_observation.dart';
import 'presentation_observation.dart';

/// A rate-limited poller. Run it on an isolate separate from render and controls.
class QueuePoller {
  QueuePoller({
    required this.observe,
    required this.emit,
    this.onFinished,
    this.interval = const Duration(milliseconds: 250),
    this.maxSamples,
  }) {
    if (interval <= Duration.zero || (maxSamples != null && maxSamples! <= 0)) {
      throw ArgumentError(
        'Polling interval and sample limit must be positive.',
      );
    }
  }
  final QueueObservation Function() observe;
  final void Function(
    int sequence,
    Duration elapsed,
    Duration queryTime,
    int observedAtUs,
    QueueObservation observation,
  )
  emit;
  final void Function()? onFinished;
  final Duration interval;
  final int? maxSamples;
  final Stopwatch _clock = Stopwatch();
  Timer? _timer;
  int _sequence = 0;
  bool _started = false;
  bool _finished = false;

  void start() {
    if (_started || _finished) throw StateError('poller already started');
    _started = true;
    _clock.start();
    _timer = Timer.periodic(interval, (_) {
      final observedAtUs = Timeline.now;
      final query = Stopwatch()..start();
      QueueObservation result;
      try {
        result = observe();
      } catch (_) {
        result = const QueueObservation.state(QueueObservationState.error);
      }
      query.stop();
      emit(++_sequence, _clock.elapsed, query.elapsed, observedAtUs, result);
      if (maxSamples != null && _sequence >= maxSamples!) stop();
    });
  }

  void stop() {
    if (_finished) return;
    _finished = true;
    _timer?.cancel();
    _timer = null;
    _clock.stop();
    onFinished?.call();
  }
}

List<int>? readBufferDiagnosticsSafely(List<int>? Function() read) {
  try {
    return read();
  } catch (_) {
    return null;
  }
}

/// Observes an existing session by ID; never reserves, mutates or releases it.
/// A caller must stop or kill this isolate when its read ends.
void queueMonitorWorker(
  Map<String, Object?> request, {
  ReadPlayback Function(int)? attach,
  bool recoveryEnabled = experimentalRouteRecovery,
}) {
  final port = request['port'] as SendPort;
  final readId = request['readId'] as int;
  final rate = request['rate'] as int?;
  final commands = ReceivePort();
  port.send({'monitorPort': commands.sendPort, 'readId': readId});
  try {
    final audio = (attach ?? PlaybackSession.attach)(request['audio'] as int);
    PresentationObservation? presentation;
    PlaybackRecoveryCandidate? candidate;
    var recoveryGeneration = -1;
    var recoveryMode = false;
    var recoverySuspended = false;
    var deliveredGeneration = 0;
    var presentationStarting = false;
    int? handedOff;
    bool? handoffValid;
    final poller = QueuePoller(
      onFinished: () {
        port.send({'readId': readId, 'monitorEnded': true});
        commands.close();
      },
      observe: () {
        handedOff = null;
        handoffValid = null;
        final handoffSource = audio is PlaybackHandoffSource
            ? audio as PlaybackHandoffSource
            : null;
        if (!audio.usesPresentationTracking &&
            handoffSource != null &&
            handoffSource.supportsHandoff &&
            rate != null &&
            rate > 0) {
          final before = audio.state();
          if (before == 1 || before == 2) {
            final value = handoffSource.handedOffFrames();
            final after = audio.state();
            if (before == after) {
              handoffValid = value >= 0;
              if (handoffValid!) handedOff = value;
            }
          }
        }
        presentationStarting =
            audio.usesPresentationTracking && audio.state() == 0;
        final tracking = audio is PlaybackTrackingValidity
            ? audio as PlaybackTrackingValidity
            : null;
        final rawPresentation = audio.usesPresentationTracking
            ? observePresentation(
                state: audio.state,
                head: audio.head,
                submitted: audio.submitted,
              )
            : null;
        presentation = tracking == null || tracking.trackingValid()
            ? rawPresentation
            : null;
        candidate = null;
        recoveryGeneration = -1;
        if (recoveryEnabled &&
            audio is PlaybackRecoverySource &&
            presentation == null &&
            rawPresentation != null) {
          final source = audio as PlaybackRecoverySource;
          recoveryGeneration = source.recoveryGeneration();
          final value = source.recoveryCandidate();
          if (value != null && value.generation == recoveryGeneration)
            candidate = value;
        }
        if (audio.usesPresentationTracking &&
            rawPresentation != null &&
            rate != null &&
            rate > 0) {
          if (rawPresentation.paused) {
            return const QueueObservation.state(QueueObservationState.paused);
          }
          return QueueObservation.running(
            rawPresentation.submitted - rawPresentation.head,
            rate,
          );
        }
        return observeSoftwareQueue(
          readState: audio.state,
          readQueuedFrames: audio.queuedFrames,
          sampleRate: rate,
          supportsQueue: !audio.usesPresentationTracking,
        );
      },
      emit: (sequence, elapsed, queryTime, observedAtUs, observation) {
        bool? valid;
        PlaybackRecoveryCandidate? accepted;
        if (audio.usesPresentationTracking &&
            !presentationStarting &&
            observation.state != QueueObservationState.starting) {
          if (presentation != null && !recoveryMode) {
            valid = true;
          } else if (!recoveryEnabled || audio is! PlaybackRecoverySource) {
            valid = false;
          } else if (!recoveryMode ||
              recoveryGeneration <= 0 ||
              (!recoverySuspended &&
                  deliveredGeneration != recoveryGeneration)) {
            recoveryMode = true;
            if (!recoverySuspended) valid = false;
            recoverySuspended = true;
          } else if (candidate != null && rate != null && rate > 0) {
            accepted = candidate;
            valid = true;
            deliveredGeneration = candidate!.generation;
            recoverySuspended = false;
          }
        }
        port.send({
          'readId': readId,
          'sequence': sequence,
          'elapsedUs': elapsed.inMicroseconds,
          'observedAtUs': observedAtUs,
          'queryUs': queryTime.inMicroseconds,
          'state': observation.state.name,
          'frames': observation.queuedFrames,
          'rate': observation.sampleRate,
          if (request['bufferDiagnostics'] == true)
            'bufferCounters': audio is BufferedReadPlayback
                ? readBufferDiagnosticsSafely(
                    (audio as BufferedReadPlayback).bufferDiagnostics,
                  )
                : null,
          // Before initialization there is no presentation observation yet;
          // that is not evidence that a later session is invalid.
          if (valid != null) 'presentationValid': valid,
          if (audio.usesPresentationTracking) 'presentationRate': rate,
          if (valid == true && (accepted != null || presentation != null))
            'presented': accepted?.head ?? presentation!.head,
          if (valid == true && (accepted != null || presentation != null))
            'submitted': accepted?.submitted ?? presentation!.submitted,
          if (accepted != null)
            'presentationRecovery': {
              'head': accepted.head,
              'submitted': accepted.submitted,
              'rate': rate,
              'fence': accepted.fence,
            },
          if (presentation != null) 'presentationPaused': presentation!.paused,
          if (handoffValid != null) 'handoffValid': handoffValid,
          if (handedOff != null) 'handedOff': handedOff,
          if (handedOff != null) 'handoffRate': rate,
        });
      },
    );
    commands.listen((dynamic message) {
      if (message == 'stop') {
        poller.stop();
      }
    });
    poller.start();
  } catch (_) {
    port.send({
      'readId': readId,
      'state': QueueObservationState.error.name,
      'observedAtUs': Timeline.now,
    });
    port.send({'readId': readId, 'monitorEnded': true});
    commands.close();
  }
}
