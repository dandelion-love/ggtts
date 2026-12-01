import 'dart:async';
import 'dart:isolate';
import 'dart:developer' show Timeline;

import 'playback_session.dart';
import 'queue_observation.dart';

/// A bounded poller. Run it on an isolate separate from render and controls.
class QueuePoller {
  QueuePoller({
    required this.observe,
    required this.emit,
    this.onFinished,
    this.interval = const Duration(milliseconds: 250),
    this.maxSamples = 2400,
  }) {
    if (interval <= Duration.zero || maxSamples <= 0) {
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
  final int maxSamples;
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
      if (_sequence >= maxSamples) stop();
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
  PlaybackSession Function(int)? attach,
}) {
  final port = request['port'] as SendPort;
  final readId = request['readId'] as int;
  final rate = request['rate'] as int?;
  final commands = ReceivePort();
  port.send({'monitorPort': commands.sendPort, 'readId': readId});
  try {
    final audio = (attach ?? PlaybackSession.attach)(request['audio'] as int);
    final poller = QueuePoller(
      onFinished: () {
        port.send({'readId': readId, 'monitorEnded': true});
        commands.close();
      },
      observe: () => observeSoftwareQueue(
        readState: audio.state,
        readQueuedFrames: audio.queuedFrames,
        sampleRate: rate,
        supportsQueue: !audio.usesPresentationTracking,
      ),
      emit: (sequence, elapsed, queryTime, observedAtUs, observation) {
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
            'bufferCounters': readBufferDiagnosticsSafely(
              audio.bufferDiagnostics,
            ),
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
