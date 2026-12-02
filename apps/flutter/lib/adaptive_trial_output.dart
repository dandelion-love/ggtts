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
    report.send({'adaptiveConsumerReady': true});
    while (true) {
      final pcm = api.take(id, 2048);
      if (pcm == null) {
        break; // EOF and Stop are intentionally indistinguishable here.
      }
      queue.add(pcm);
      submitted += pcm.length;
      monitor.send({'submitted': submitted});
    }
    final monitorAck = ReceivePort();
    try {
      monitor.send({'consumerFinishing': monitorAck.sendPort});
      await monitorAck.first.timeout(const Duration(seconds: 5));
    } finally {
      monitorAck.close();
    }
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
    final monitorAck = ReceivePort();
    try {
      monitor.send({'consumerFinishing': monitorAck.sendPort});
      await monitorAck.first.timeout(const Duration(seconds: 5));
    } catch (_) {
    } finally {
      monitorAck.close();
    }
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
    commands.listen((dynamic raw) {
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
          (message['shutdown'] as SendPort).send(true);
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
  AdaptiveTrialOutput._(this.api, this.id, this._events, this._forward);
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
    required SendPort forward,
    void Function(Map<String, Object?>) consumerEntry = adaptiveTrialConsumer,
    SendPort? consumerTestPort,
  }) async {
    final api = AdaptiveTrialApi(openGgtts());
    // Explicit S9 experiment, not a default for arbitrary engines or devices.
    final id = api.create(
      rate: 24000,
      cap: 480000,
      min: 24000,
      initial: 48000,
      horizon: 120000,
      hysteresis: 6000,
      waitMs: 3000,
      stallMs: 30000,
    );
    final events = ReceivePort();
    final result = AdaptiveTrialOutput._(api, id, events, forward);
    events.listen(result._receive);
    try {
      result._monitor = await Isolate.spawn(adaptiveTrialMonitor, {
        'id': id,
        'audio': audio,
        'report': events.sendPort,
        'status': forward,
        'readId': readId,
      });
      result._monitor!.addOnExitListener(
        events.sendPort,
        response: 'monitor-exit',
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
        await result.close();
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
      _consumerReady.complete();
    }
    if (message['adaptiveFirstHandoff'] == true) {
      _forward.send({'audioHandedOff': true, 'rate': 24000});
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
  Future<void> close({Future<void> Function()? beforeFree}) async {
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
    if (monitor != null && !_monitorExit.isCompleted) {
      final ack = ReceivePort();
      try {
        monitor.send({'shutdown': ack.sendPort});
        // The monitor may have acknowledged a prior failure and closed its
        // command port just before this send. Its exit is an equally safe
        // terminal acknowledgement; failure reporting is itself acknowledged.
        await Future.any<void>([ack.first.then((_) {}), _monitorExit.future])
            .timeout(
              const Duration(seconds: 5),
              onTimeout: () => throw StateError(
                'Adaptive monitor shutdown acknowledgement timed out.',
              ),
            );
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
