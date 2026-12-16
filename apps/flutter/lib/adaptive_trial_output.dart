// Software queue workers do not claim audible presentation.
import 'dart:async';
import 'dart:developer' as developer;
import 'dart:isolate';

import 'package:flutter/foundation.dart' show debugPrint, visibleForTesting;

import 'adaptive_trial.dart';
import 'adaptive_trial_logic.dart';
import 'ggtts.dart';
import 'pcm_queue.dart';
import 'playback_session.dart';
import 'read_worker_outcome.dart';

/// Only a stopped output result paired with this read's stop clock is a Stop.
/// A generic interruption remains an error even if Stop happens afterwards.
@visibleForTesting
int adaptivePushResult(int result, bool Function() stopRequested) {
  if (result == -5 && stopRequested()) throw ReadStopped();
  if (result == -3 || result == -5) {
    throw StateError('Adaptive audio output was interrupted (push $result).');
  }
  return result;
}

/// Runs independently of the blocking native producer. The monitor separately
/// acknowledges downstream progress so a blocked take cannot deadlock it.
void adaptiveTrialConsumer(Map<String, Object?> args) async {
  final report = args['report'] as SendPort;
  final monitor = args['monitor'] as SendPort;
  final status = args['status'] as SendPort;
  final clock = args['clock'] as int?;
  int? id = args['id'] as int?;
  int? rate = args['rate'] as int?;
  final activation = ReceivePort();
  final monitorExit = ReceivePort();
  final monitorExited = Completer<void>();
  monitorExit.listen((_) {
    if (!monitorExited.isCompleted) monitorExited.complete();
  });
  Future<void> announceFinishing() async {
    final ack = ReceivePort();
    try {
      monitor.send({'consumerFinishing': ack.sendPort});
      final accepted = await Future.any<bool>([
        ack.first.then((_) => true),
        monitorExited.future.then((_) => false),
      ]);
      if (!accepted) {
        throw StateError('Adaptive monitor exited before consumer completion.');
      }
    } finally {
      ack.close();
    }
  }

  try {
    final api = AdaptiveTrialApi(openGgtts());
    final audio = PlaybackSession.attach(args['audio'] as int);
    var submitted = 0;
    final queue = PcmQueue(
      (samples) {
        if (clock != null && api.clockStopped(clock)) throw ReadStopped();
        final result = audio.pushAdaptive(samples);
        return adaptivePushResult(
          result,
          () => clock != null && api.clockStopped(clock),
        );
      },
      onFirstHandoff: () {
        status.send({
          'adaptiveFirstHandoffDirect': true,
          'adaptiveReadId': args['readId'],
          'monoUs': developer.Timeline.now,
        });
        report.send({'adaptiveFirstHandoff': true});
      },
    );
    final readyAck = ReceivePort();
    try {
      report.send({
        'adaptiveConsumerReady': true,
        'monitorExitPort': monitorExit.sendPort,
        'activationPort': activation.sendPort,
        'readyAck': readyAck.sendPort,
      });
      await readyAck.first;
    } finally {
      readyAck.close();
    }
    if (id == null) {
      final first = await activation.first;
      if (first is Map && first['id'] is int && first['rate'] is int) {
        id = first['id'] as int;
        rate = first['rate'] as int;
      } else {
        await announceFinishing();
        final doneAck = ReceivePort();
        report.send({'adaptiveConsumerEnded': true, 'ack': doneAck.sendPort});
        try {
          await doneAck.first;
        } finally {
          doneAck.close();
        }
        return;
      }
    }
    if (rate == null)
      throw UnsupportedError('Adaptive output rate is unavailable.');
    final takeLimit = adaptiveOutputChunkFrames(rate);
    while (true) {
      final pcm = api.take(id!, takeLimit);
      if (pcm == null) {
        break; // A null result is EOF; native Stop raises ReadStopped.
      }
      queue.add(pcm);
      submitted += pcm.length;
      monitor.send({'submitted': submitted});
    }
    await announceFinishing();
    final ack = ReceivePort();
    report.send({'adaptiveConsumerEnded': true, 'ack': ack.sendPort});
    try {
      await ack.first;
    } finally {
      ack.close();
    }
  } catch (error) {
    if (error is! ReadStopped) {
      debugPrint(adaptiveFailureLog(AdaptiveFailureStage.consumer, error));
      status.send({
        'adaptiveReadId': args['readId'],
        'adaptiveFailure': error.toString(),
      });
    }
    try {
      if (id != null) AdaptiveTrialApi(openGgtts()).stop(id!);
    } catch (_) {}
    try {
      PlaybackSession.attach(args['audio'] as int).stop();
    } catch (_) {}
    try {
      await announceFinishing();
    } catch (_) {}
    final ack = ReceivePort();
    report.send({
      if (error is! ReadStopped) 'adaptiveConsumerError': error.toString(),
      'adaptiveConsumerEnded': true,
      'ack': ack.sendPort,
    });
    try {
      await ack.first;
    } finally {
      ack.close();
    }
  } finally {
    activation.close();
    monitorExit.close();
  }
}

/// The timestamp precedes the native snapshot, so scheduler delays cannot make
/// an older observation appear newer. Timeline.now must share a monotonic clock
/// across these Dart isolates; incompatible timestamps are rejected by the UI.
({int observedAtUs, T value}) timedAdaptiveMetrics<T>(
  T Function() read, {
  int Function()? nowForTesting,
}) {
  final observedAtUs = (nowForTesting ?? () => developer.Timeline.now)();
  return (observedAtUs: observedAtUs, value: read());
}

/// Polls while consumer and producer may both be blocked. Only software queue
/// progress is used here; no audible or hardware-boundary claim is made.
void adaptiveTrialMonitor(
  Map<String, Object?> args, {
  PlaybackSession Function(int)? attachForTesting,
}) {
  final report = args['report'] as SendPort;
  int? id = args['id'] as int?;
  int? rate = args['rate'] as int?;
  final clock = args['clock'] as int?;
  final commands = ReceivePort();
  Timer? timer;
  try {
    final api = AdaptiveTrialApi(openGgtts());
    final audio = (attachForTesting ?? PlaybackSession.attach)(
      args['audio'] as int,
    );
    final progress = SoftwareProgress();
    final status = args['status'] as SendPort;
    var failing = false;
    void fail(Object error) async {
      if (failing) return;
      failing = true;
      debugPrint(adaptiveFailureLog(AdaptiveFailureStage.monitor, error));
      status.send({
        'adaptiveReadId': args['readId'],
        'adaptiveFailure': error.toString(),
      });
      timer?.cancel();
      try {
        if (id != null) api.stop(id!);
      } catch (_) {}
      try {
        audio.stop();
      } catch (_) {}
      final ack = ReceivePort();
      report.send({
        'adaptiveMonitorError': error.toString(),
        'monitorFailureAck': ack.sendPort,
      });
      try {
        await ack.first;
      } catch (_) {
      } finally {
        ack.close();
        commands.close();
      }
    }

    var ticks = 0;
    timer = Timer.periodic(const Duration(milliseconds: 25), (_) {
      try {
        if (clock != null) api.clockTick(clock, 0, end: false);
        if (id == null) return;
        if (++ticks % 10 == 0) {
          final sample = timedAdaptiveMetrics(() => api.metrics(id!));
          final metrics = sample.value;
          status.send({
            'adaptiveReadId': args['readId'],
            'adaptiveMetrics': {
              'observedAtUs': sample.observedAtUs,
              'rate': metrics.rateMillionths,
              'stale': metrics.rateStale != 0,
              'pending': metrics.pending,
              'target': metrics.target,
            },
          });
        }
        // Snapshot Stop before querying output. A later racing Stop cannot
        // explain an earlier interruption, so classify the overlap as failure.
        if (clock != null && api.clockStopped(clock)) {
          timer?.cancel();
          return;
        }
        final state = audio.state();
        if (state == 0) return; // reservation has not yet been initialized
        if (state == 3) {
          throw StateError('Adaptive audio output stopped unexpectedly.');
        }
        if (state != 1 && state != 2) {
          throw StateError('Audio session unavailable.');
        }
        final int? value;
        if (audio.usesPresentationTracking) {
          final observation = timedAdaptiveMetrics(audio.adaptiveTrackProgress);
          final snapshot = observation.value;
          if (const bool.fromEnvironment('GGTTS_TRACE_PIECE_TIMING') &&
              ticks % 10 == 0 &&
              snapshot[0] == 1) {
            status.send({
              'adaptiveReadId': args['readId'],
              'adaptiveTrackTrace': {
                'at_us': developer.Timeline.now,
                'head': snapshot[1],
                'submitted': snapshot[2],
                'state': snapshot[4],
              },
            });
          }
          if (snapshot[0] == 0) return;
          if (snapshot[0] == -2) {
            throw StateError('Adaptive audio output stopped unexpectedly.');
          }
          if (snapshot[0] != 1)
            throw StateError('AudioTrack progress is unavailable.');
          value = progress.observeTrack(
            head: snapshot[1],
            submitted: snapshot[2],
            revision: snapshot[3],
          );
          if (ticks % 10 == 0 && rate != null && rate! > 0) {
            status.send({
              'adaptiveReadId': args['readId'],
              'adaptivePresentation': {
                'observedAtUs': observation.observedAtUs,
                'head': snapshot[1],
                'submitted': snapshot[2],
                'rate': rate,
              },
            });
          }
        } else {
          value = progress.observeQueued(audio.queuedFrames());
        }
        if (value != null) api.acknowledge(id!, value);
      } catch (error) {
        if (error is ReadStopped) {
          timer?.cancel();
        } else {
          fail(error);
        }
      }
    });
    var consumerFinishing = false;
    commands.listen((dynamic raw) async {
      try {
        if (raw == 'consumer-exited') {
          if (!consumerFinishing) {
            fail(StateError('Adaptive output consumer exited unexpectedly.'));
          }
          return;
        }
        final message = Map<String, Object?>.from(raw as Map);
        if (message['consumerFinishing'] is SendPort) {
          consumerFinishing = true;
          (message['consumerFinishing'] as SendPort).send(true);
          return;
        }
        if (message['activate'] is int) {
          if (id != null)
            throw StateError('Adaptive monitor already activated.');
          id = message['activate'] as int;
          rate = message['rate'] as int?;
        } else if (message['submitted'] is int) {
          progress.submittedThrough(message['submitted'] as int);
        } else if (message['shutdown'] is SendPort) {
          timer?.cancel();
          final finish = ReceivePort();
          try {
            (message['shutdown'] as SendPort).send(finish.sendPort);
            await finish.first.timeout(const Duration(seconds: 5));
          } finally {
            finish.close();
          }
          commands.close();
        }
      } catch (error) {
        fail(error);
      }
    });
    report.send({'adaptiveMonitorReady': commands.sendPort});
  } catch (error) {
    debugPrint(adaptiveFailureLog(AdaptiveFailureStage.monitor, error));
    timer?.cancel();
    try {
      if (id != null) AdaptiveTrialApi(openGgtts()).stop(id!);
    } catch (_) {}
    report.send({'adaptiveMonitorError': error.toString()});
    commands.close();
  }
}

/// Waits for [drained] (the consumer's end) within [adaptiveDrainLimit] of the
/// audio still to play; a consumer that never ends throws [TimeoutException].
Future<void> adaptiveDrainWithin(
  Future<void> drained, {
  required int framesLeft,
  required int? rate,
  Duration margin = adaptiveDrainMargin,
}) => drained.timeout(
  adaptiveDrainLimit(framesLeft: framesLeft, rate: rate, margin: margin),
);

/// The queue and workers were safely released; [cause] is an operational error.
class AdaptiveTrialClosedFailure implements Exception {
  AdaptiveTrialClosedFailure(this.cause);
  final Object cause;
  @override
  String toString() => cause.toString();
}

class AdaptiveTrialUnsafeCleanup implements Exception {
  AdaptiveTrialUnsafeCleanup(this.primary, this.cleanup);
  final Object primary, cleanup;
  @override
  String toString() => '$primary; adaptive cleanup failed: $cleanup';
}

/// Owns trial workers and keeps the native queue alive until both isolates exit.
class AdaptiveTrialOutput {
  AdaptiveTrialOutput._(
    this.api,
    this._id,
    this._events,
    this._forward,
    this._rate,
    this.clock,
    this._onCreated,
  );
  int? _rate;
  int? _id;
  final int? clock;
  final void Function(int id)? _onCreated;
  int get id => _id ?? (throw StateError('Adaptive output is not active.'));
  int? get idOrNull => _id;
  final AdaptiveTrialApi api;
  final ReceivePort _events;
  final SendPort _forward;
  final _monitorReady = Completer<SendPort>();
  final _consumerReady = Completer<void>();
  final _consumerDone = Completer<void>();
  final _monitorExit = Completer<void>();
  final _consumerExit = Completer<void>();
  SendPort? _monitorPort, _consumerActivation;
  Isolate? _monitor, _consumer;
  Object? _failure;

  static Future<AdaptiveTrialOutput> start({
    required int audio,
    required int readId,
    Map<String, int>? config,
    int? clock,
    required SendPort forward,
    void Function(Map<String, Object?>) consumerEntry = adaptiveTrialConsumer,
    void Function(Map<String, Object?>) monitorEntry = adaptiveTrialMonitor,
    SendPort? consumerTestPort,
    SendPort? monitorTestPort,
    void Function(int id)? onCreated,
    Future<void> Function(int id)? beforeMonitorStop,
    Future<void> Function(int id)? beforeFree,
  }) async {
    final api = AdaptiveTrialApi(openGgtts());
    int requiredValue(String key) {
      final value = config?[key];
      if (value == null || value <= 0) {
        throw UnsupportedError(
          'Adaptive software buffering requires explicit valid configuration: $key.',
        );
      }
      return value;
    }

    int? rate;
    int? id;
    if (config != null) {
      rate = requiredValue('rate');
      id = api.create(
        rate: rate,
        cap: requiredValue('capacity'),
        min: requiredValue('min'),
        initial: requiredValue('initial'),
        horizon: requiredValue('horizon'),
        hysteresis: requiredValue('hysteresis'),
        waitMs: requiredValue('waitMs'),
        stallMs: requiredValue('stallMs'),
        rateWindowMs: requiredValue('rateWindowMs'),
        rateStaleMs: requiredValue('rateStaleMs'),
      );
    } else if (clock == null) {
      throw UnsupportedError(
        'Lazy adaptive buffering requires an independent clock.',
      );
    }
    final events = ReceivePort();
    final result = AdaptiveTrialOutput._(
      api,
      id,
      events,
      forward,
      rate,
      clock,
      onCreated,
    );
    events.listen(result._receive);
    try {
      if (id != null) onCreated?.call(id);
      result._monitor = await Isolate.spawn(monitorEntry, {
        'id': id,
        'rate': rate,
        'clock': clock,
        'audio': audio,
        'report': events.sendPort,
        'status': forward,
        'readId': readId,
        'testControl': monitorTestPort,
      });
      result._monitor!.addOnExitListener(
        events.sendPort,
        response: 'monitor-exit',
      );
      // The UI remains responsive while this renderer is blocked in FFI.
      result._monitor!.addOnExitListener(
        forward,
        response: {'adaptiveMonitorExited': true, 'adaptiveReadId': readId},
      );
      final monitor = await result._monitorReady.future.timeout(
        const Duration(seconds: 5),
      );
      result._monitorPort = monitor;
      if (result._failure != null) throw result._failure!;
      result._consumer = await Isolate.spawn(consumerEntry, {
        'id': id,
        'clock': clock,
        'rate': rate,
        'audio': audio,
        'monitor': monitor,
        'report': events.sendPort,
        'status': forward,
        'readId': readId,
        'testControl': consumerTestPort,
      });
      result._consumer!.addOnExitListener(monitor, response: 'consumer-exited');
      result._consumer!.addOnExitListener(
        events.sendPort,
        response: 'consumer-exit',
      );
      await result._consumerReady.future.timeout(const Duration(seconds: 5));
      if (result._failure != null) throw result._failure!;
      return result;
    } catch (error, stack) {
      try {
        if (id != null) api.stop(id);
      } catch (_) {}
      try {
        await result.close(
          beforeMonitorStop: beforeMonitorStop == null
              ? null
              : () => beforeMonitorStop(id ?? 0),
          beforeFree: beforeFree == null ? null : () => beforeFree(id ?? 0),
        );
      } on AdaptiveTrialClosedFailure catch (cleanup) {
        Error.throwWithStackTrace(
          ReadOutcomeFailure(error, cleanup.cause),
          stack,
        );
      } catch (cleanup) {
        Error.throwWithStackTrace(
          AdaptiveTrialUnsafeCleanup(error, cleanup),
          stack,
        );
      }
      Error.throwWithStackTrace(error, stack);
    }
  }

  void _receive(dynamic message) {
    if (message == 'monitor-exit') {
      if (!_monitorExit.isCompleted) _monitorExit.complete();
      if (!_monitorReady.isCompleted) {
        _monitorReady.completeError(
          StateError('Adaptive monitor exited before startup.'),
        );
      }
      return;
    }
    if (message == 'consumer-exit') {
      if (!_consumerExit.isCompleted) _consumerExit.complete();
      if (!_consumerDone.isCompleted) {
        _failure ??= StateError(
          'Adaptive consumer exited without acknowledgement.',
        );
        _consumerDone.complete();
      }
      if (!_consumerReady.isCompleted) {
        _failure ??= StateError('Adaptive consumer exited before startup.');
        _consumerReady.complete();
      }
      return;
    }
    if (message is! Map) return;
    if (message['adaptiveMonitorReady'] is SendPort &&
        !_monitorReady.isCompleted) {
      _monitorReady.complete(message['adaptiveMonitorReady'] as SendPort);
    }
    if (message['adaptiveConsumerReady'] == true &&
        !_consumerReady.isCompleted) {
      final activation = message['activationPort'];
      if (activation is SendPort) _consumerActivation = activation;
      final exitPort = message['monitorExitPort'];
      if (exitPort is SendPort) _monitor?.addOnExitListener(exitPort);
      final ack = message['readyAck'];
      if (ack is SendPort) ack.send(true);
      _consumerReady.complete();
    }
    if (message['adaptiveFirstHandoff'] == true) {
      _forward.send({'audioHandedOff': true, 'rate': _rate});
    }
    final error =
        message['adaptiveConsumerError'] ?? message['adaptiveMonitorError'];
    if (error != null) {
      final nextFailure = StateError(error.toString());
      _failure = _failure == null
          ? nextFailure
          : ReadOutcomeFailure(_failure!, nextFailure);
      if (!_monitorReady.isCompleted) _monitorReady.completeError(_failure!);
      if (!_consumerReady.isCompleted && _consumer != null) {
        _consumerReady.complete();
      }
      try {
        if (_id != null) api.stop(_id!);
      } catch (_) {}
      _forward.send({'adaptiveError': error.toString()});
    }
    if (message['monitorFailureAck'] is SendPort) {
      (message['monitorFailureAck'] as SendPort).send(true);
    }
    if (message['adaptiveConsumerEnded'] == true) {
      final ack = message['ack'];
      if (ack is SendPort) ack.send(true);
      if (!_consumerDone.isCompleted) _consumerDone.complete();
    }
  }

  /// Called synchronously at the first validated PCM header. Workers were
  /// already spawned, so a full producer can always be woken independently.
  int activate(int rate, int waitMs) {
    if (_id != null ||
        clock == null ||
        _consumerActivation == null ||
        _monitorPort == null) {
      throw StateError('Adaptive output activation is unavailable.');
    }
    adaptiveOutputChunkFrames(rate);
    final c = adaptiveConfigFor(rate, waitMs);
    final next = api.create(
      rate: rate,
      cap: c['capacity']!,
      min: c['min']!,
      initial: c['initial']!,
      horizon: c['horizon']!,
      hysteresis: c['hysteresis']!,
      waitMs: c['waitMs']!,
      stallMs: c['stallMs']!,
      rateWindowMs: c['rateWindowMs']!,
      rateStaleMs: c['rateStaleMs']!,
    );
    try {
      if (api.defaultBoundaryPrefetch ||
          const bool.fromEnvironment('GGTTS_ADAPTIVE_BOUNDARY_PREFETCH')) {
        api.enableBoundaryPrefetch(next);
      }
      api.clockBind(clock!, next);
    } catch (_) {
      api.free(next);
      rethrow;
    }
    _id = next;
    _rate = rate;
    _onCreated?.call(next);
    _monitorPort!.send({'activate': next, 'rate': rate});
    _consumerActivation!.send({'id': next, 'rate': rate});
    return next;
  }

  /// The producer calls this only after a successful native render. It waits
  /// for the consumer to play out what is still queued, bounded by that audio
  /// plus [margin] ([adaptiveDrainLimit], #907).
  Future<void> finish({Duration margin = adaptiveDrainMargin}) async {
    var framesLeft = 0;
    if (_id == null) {
      _consumerActivation?.send('abort');
    } else {
      try {
        final m = api.metrics(_id!);
        framesLeft = m.pending + m.inFlight;
      } catch (_) {
        // No snapshot: the margin alone bounds the wait, as before.
      }
      api.end(_id!);
    }
    try {
      await adaptiveDrainWithin(
        _consumerDone.future,
        framesLeft: framesLeft,
        rate: _rate,
        margin: margin,
      );
    } on TimeoutException catch (error) {
      debugPrint(adaptiveFailureLog(AdaptiveFailureStage.drain, error));
      rethrow;
    }
    if (_failure != null) throw _failure!;
  }

  void stop() {
    if (_id != null) {
      api.stop(_id!);
    } else {
      _consumerActivation?.send('abort');
    }
  }

  /// Never free the queue until both worker exits have been acknowledged.
  Future<void> close({
    Future<void> Function()? beforeMonitorStop,
    Future<void> Function()? beforeFree,
  }) async {
    Object? stopFailure;
    try {
      if (_id != null) {
        api.stop(_id!);
      } else {
        _consumerActivation?.send('abort');
      }
    } catch (error) {
      stopFailure = error;
    }
    if (_consumer != null) {
      await _consumerExit.future.timeout(
        const Duration(seconds: 5),
        onTimeout: () => throw StateError('Adaptive consumer exit timed out.'),
      );
    }
    final monitor = _monitorPort;
    if (monitor != null && _monitorExit.isCompleted && _failure == null) {
      _failure = StateError('Adaptive monitor exited unexpectedly.');
    }
    if (monitor != null && !_monitorExit.isCompleted) {
      await beforeMonitorStop?.call();
      final ack = ReceivePort();
      try {
        monitor.send({'shutdown': ack.sendPort});
        // The monitor stays alive until this side receives its acknowledgement.
        // An exit that wins this race is always an unexpected failure.
        final result =
            await Future.any<Object?>([
              ack.first,
              _monitorExit.future.then((_) => null),
            ]).timeout(
              const Duration(seconds: 5),
              onTimeout: () => throw StateError(
                'Adaptive monitor shutdown acknowledgement timed out.',
              ),
            );
        if (result is SendPort) {
          result.send(true);
        } else if (_failure == null) {
          _failure = StateError('Adaptive monitor exited unexpectedly.');
        }
      } finally {
        ack.close();
      }
    }
    if (_monitor != null) {
      await _monitorExit.future.timeout(
        const Duration(seconds: 5),
        onTimeout: () => throw StateError('Adaptive monitor exit timed out.'),
      );
    }
    if (_id != null) {
      await beforeFree?.call();
      api.free(_id!);
    }
    _events.close();
    if (_failure != null && stopFailure != null) {
      throw AdaptiveTrialClosedFailure(
        ReadOutcomeFailure(_failure!, stopFailure),
      );
    }
    if (_failure != null) throw AdaptiveTrialClosedFailure(_failure!);
    if (stopFailure != null) throw AdaptiveTrialClosedFailure(stopFailure);
  }
}
