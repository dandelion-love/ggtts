// Local experiment only: these isolates do not claim audible presentation.
import 'dart:async';
import 'dart:isolate';

import 'adaptive_trial.dart';
import 'adaptive_trial_logic.dart';
import 'ggtts.dart';
import 'pcm_queue.dart';
import 'playback_session.dart';
import 'read_worker_outcome.dart';

/// Runs independently of the blocking native producer. The monitor separately
/// acknowledges downstream progress so a blocked take cannot deadlock it.
void adaptiveTrialConsumer(Map<String, Object?> args) async {
  final report = args['report'] as SendPort;
  final monitor = args['monitor'] as SendPort;
  final status = args['status'] as SendPort;
  final id = args['id'] as int;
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
      audio.push,
      onFirstHandoff: () {
        report.send({'adaptiveFirstHandoff': true});
      },
    );
    final readyAck = ReceivePort();
    try {
      report.send({
        'adaptiveConsumerReady': true,
        'monitorExitPort': monitorExit.sendPort,
        'readyAck': readyAck.sendPort,
      });
      await readyAck.first;
    } finally {
      readyAck.close();
    }
    while (true) {
      final pcm = api.take(id, 2048);
      if (pcm == null) {
        break; // EOF and Stop are intentionally indistinguishable here.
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
      status.send({
        'adaptiveReadId': args['readId'],
        'adaptiveFailure': error.toString(),
      });
    }
    try {
      AdaptiveTrialApi(openGgtts()).stop(id);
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
    monitorExit.close();
  }
}

/// Polls while consumer and producer may both be blocked. Only software queue
/// progress is used here; no audible or hardware-boundary claim is made.
void adaptiveTrialMonitor(Map<String, Object?> args) {
  final report = args['report'] as SendPort;
  final id = args['id'] as int;
  final commands = ReceivePort();
  Timer? timer;
  try {
    final api = AdaptiveTrialApi(openGgtts());
    final audio = PlaybackSession.attach(args['audio'] as int);
    if (audio.usesPresentationTracking) {
      throw UnsupportedError(
        'Adaptive trial requires verified software queue progress.',
      );
    }
    final progress = SoftwareProgress();
    final status = args['status'] as SendPort;
    var failing = false;
    void fail(Object error) async {
      if (failing) return;
      failing = true;
      status.send({
        'adaptiveReadId': args['readId'],
        'adaptiveFailure': error.toString(),
      });
      timer?.cancel();
      try {
        api.stop(id);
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
        if (++ticks % 10 == 0) {
          final metrics = api.metrics(id);
          status.send({
            'adaptiveReadId': args['readId'],
            'adaptiveMetrics': {
              'rate': metrics.rateMillionths,
              'stale': metrics.rateStale != 0,
              'pending': metrics.pending,
              'target': metrics.target,
            },
          });
        }
        final state = audio.state();
        if (state == 0) return; // reservation has not yet been initialized
        if (state == 3) {
          api.stop(id);
          return;
        }
        if (state != 1 && state != 2) {
          throw StateError('Audio session unavailable.');
        }
        final value = progress.observeQueued(audio.queuedFrames());
        if (value != null) api.acknowledge(id, value);
      } catch (error) {
        fail(error);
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
        if (message['submitted'] is int) {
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
    timer?.cancel();
    try {
      AdaptiveTrialApi(openGgtts()).stop(id);
    } catch (_) {}
    report.send({'adaptiveMonitorError': error.toString()});
    commands.close();
  }
}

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
    this.id,
    this._events,
    this._forward,
    this.rate,
  );
  final int rate;
  final AdaptiveTrialApi api;
  final int id;
  final ReceivePort _events;
  final SendPort _forward;
  final _monitorReady = Completer<SendPort>();
  final _consumerReady = Completer<void>();
  final _consumerDone = Completer<void>();
  final _monitorExit = Completer<void>();
  final _consumerExit = Completer<void>();
  SendPort? _monitorPort;
  Isolate? _monitor, _consumer;
  Object? _failure;

  static Future<AdaptiveTrialOutput> start({
    required int audio,
    required int readId,
    required Map<String, int> config,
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
      final value = config[key];
      if (value == null || value <= 0) {
        throw UnsupportedError(
          'Adaptive software buffering requires explicit valid configuration: $key.',
        );
      }
      return value;
    }

    final rate = requiredValue('rate');
    final id = api.create(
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
    final events = ReceivePort();
    final result = AdaptiveTrialOutput._(api, id, events, forward, rate);
    events.listen(result._receive);
    try {
      onCreated?.call(id);
      result._monitor = await Isolate.spawn(monitorEntry, {
        'id': id,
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
        api.stop(id);
      } catch (_) {}
      try {
        await result.close(
          beforeMonitorStop: beforeMonitorStop == null
              ? null
              : () => beforeMonitorStop(id),
          beforeFree: beforeFree == null ? null : () => beforeFree(id),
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
      final exitPort = message['monitorExitPort'];
      if (exitPort is SendPort) _monitor?.addOnExitListener(exitPort);
      final ack = message['readyAck'];
      if (ack is SendPort) ack.send(true);
      _consumerReady.complete();
    }
    if (message['adaptiveFirstHandoff'] == true) {
      _forward.send({'audioHandedOff': true, 'rate': rate});
    }
    final error =
        message['adaptiveConsumerError'] ?? message['adaptiveMonitorError'];
    if (error != null) {
      _failure ??= StateError(error.toString());
      if (!_monitorReady.isCompleted) _monitorReady.completeError(_failure!);
      if (!_consumerReady.isCompleted && _consumer != null) {
        _consumerReady.complete();
      }
      try {
        api.stop(id);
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

  /// The producer calls this only after a successful native render.
  Future<void> finish() async {
    api.end(id);
    await _consumerDone.future.timeout(const Duration(seconds: 35));
    if (_failure != null) throw _failure!;
  }

  void stop() => api.stop(id);

  /// Never free the queue until both worker exits have been acknowledged.
  Future<void> close({
    Future<void> Function()? beforeMonitorStop,
    Future<void> Function()? beforeFree,
  }) async {
    Object? stopFailure;
    try {
      api.stop(id);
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
        final result = await Future.any<Object?>([
          ack.first,
          _monitorExit.future.then((_) => null),
        ]).timeout(const Duration(seconds: 5), onTimeout: () =>
          throw StateError('Adaptive monitor shutdown acknowledgement timed out.'));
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
    await beforeFree?.call();
    api.free(id);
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
