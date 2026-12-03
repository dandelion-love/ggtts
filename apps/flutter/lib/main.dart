// A thin read-aloud screen over the shared ggtts options-document ABI.
import 'dart:async';
import 'dart:convert';
import 'dart:developer' as developer;
import 'dart:io';
import 'dart:isolate';
import 'dart:ui' as ui;

import 'package:material_ui/material_ui.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:audioplayers/audioplayers.dart';
import 'package:file_selector/file_selector.dart';

import 'adaptive_trial.dart';
import 'adaptive_trial_logic.dart';
import 'adaptive_trial_output.dart';
import 'playback_session.dart';
import 'buffer_diagnostics.dart';
import 'pcm_spectrum.dart';
import 'playback_timeline.dart';
import 'queue_controller.dart';
import 'queue_monitor.dart';
import 'queue_status.dart';
import 'queue_shutdown.dart';
import 'diagnostics_server.dart';

import 'package:path_provider/path_provider.dart';

import 'ggtts.dart';
import 'resident_model.dart';
import 'shared_engine_session.dart';
import 'audio_drain.dart';
import 'read_options.dart';
import 'read_control_gate.dart';
import 'read_worker_outcome.dart';
import 'read_cleanup.dart';
import 'read_timings.dart';
import 'pcm_queue.dart';
import 'settings_page.dart';
import 'shared_text.dart';
import 'settings_store.dart';
import 'saved_reads.dart';
import 'saved_reads_page.dart';
import 'listening_page.dart';
import 'epub_import.dart';
import 'android_epub_import.dart';
import 'android_epub_inspection.dart' show EpubTokenCleanupException;

void main() => runApp(const ReadApp());

class ReadApp extends StatelessWidget {
  const ReadApp({super.key});
  @override
  Widget build(BuildContext context) => MaterialApp(
    title: 'ggtts',
    theme: ThemeData(colorSchemeSeed: Colors.teal, useMaterial3: true),
    home: const ReadPage(),
  );
}

/// Kept as the offline default for callers and tests; downloads require an explicit preparation action.
Map<String, Object?> loadDocument(String cacheDir) => loadOptions(cacheDir);

Future<SettingsStore> settingsStore() async => SettingsStore(
  File('${(await getApplicationSupportDirectory()).path}/options.json'),
);

Future<Map<String, Object?>> loadSavedSettings() async =>
    (await settingsStore()).load();

void _inspectModelWorker(Map<String, Object?> request) {
  final port = request['port'] as SendPort;
  try {
    final engine = Ggtts(openGgtts());
    final schema = engine.optionsSchema();
    final handle = engine.loadWithProgress(
      Map<String, Object?>.from(request['document'] as Map),
      (notice) => port.send({'notice': notice}),
      cancellationToken: request['token'] as int?,
    );
    Map<String, Object?> caps;
    try {
      caps = engine.capabilities(handle);
    } finally {
      engine.free(handle);
    }
    port.send({
      'result': {'schema': schema, 'capabilities': caps},
    });
  } catch (error) {
    port.send({'error': error.toString()});
  }
}

Future<Map<String, Object?>> inspectModel(
  Map<String, Object?> document, [
  void Function(String)? onProgress,
  int? token,
]) async {
  final port = ReceivePort();
  try {
    await Isolate.spawn(
      _inspectModelWorker,
      {'port': port.sendPort, 'document': document, 'token': token},
      onError: port.sendPort,
      onExit: port.sendPort,
    );
    await for (final dynamic message in port) {
      if (message is! Map) {
        throw StateError('Model preparation worker exited unexpectedly.');
      }
      if (message['notice'] is String) {
        onProgress?.call(message['notice'] as String);
      } else if (message['error'] != null) {
        throw StateError(message['error']);
      } else if (message['result'] is Map) {
        return Map<String, Object?>.from(message['result'] as Map);
      }
    }
    throw StateError('Model preparation worker exited unexpectedly.');
  } finally {
    port.close();
  }
}

/// Controls are executed outside the UI and rendering isolates. The token and
/// reservation are unique to this read, so late messages cannot affect another.
void controlWorker(SendPort parent) => _controlWorker(parent, true);
void controlWorkerWithoutCancellation(SendPort parent) =>
    _controlWorker(parent, false);
void controlWorkerAdaptive(SendPort parent) =>
    _controlWorker(parent, true, adaptive: true);

void _controlWorker(
  SendPort parent,
  bool cancellable, {
  bool adaptive = false,
}) {
  final commands = ReceivePort();
  PlaybackSession? audio;
  CancellationApi? cancellation;
  int? token;
  AdaptiveTrialApi? adaptiveApi;
  int? clock;
  try {
    if (cancellable) {
      cancellation = CancellationApi(openGgtts());
      token = cancellation.create();
    }
    if (adaptive) {
      adaptiveApi = AdaptiveTrialApi(openGgtts());
      clock = adaptiveApi.clockNew();
    }
    audio = PlaybackSession.reserve();
    if (audio == null) throw StateError('Audio output is already in use.');
    parent.send({
      'port': commands.sendPort,
      'audio': audio.id,
      'token': token,
      if (clock != null) 'adaptiveClock': clock,
    });
  } catch (error) {
    if (audio != null) audio.release();
    if (token != null) cancellation?.free(token);
    if (clock != null) adaptiveApi?.clockFree(clock);
    parent.send({'error': error.toString()});
    commands.close();
    return;
  }
  final session = audio;
  final cancel = cancellation;
  final cancelToken = token;
  final clockId = clock;
  final clockApi = adaptiveApi;
  commands.listen((dynamic message) {
    final command = message as Map;
    final reply = command['reply'] as SendPort;
    try {
      switch (command['op']) {
        case 'pause':
          if (clockId != null) clockApi!.clockPause(clockId, true);
          if (session.pause() != 0) {
            if (clockId != null) clockApi!.clockPause(clockId, false);
            throw StateError('Could not pause audio.');
          }
        case 'resume':
          if (session.resume() != 0) {
            throw StateError('Could not resume audio.');
          }
          if (clockId != null) clockApi!.clockPause(clockId, false);
        case 'stop':
          Object? cancelError;
          try {
            if (clockId != null) clockApi!.clockStop(clockId);
          } catch (error) {
            cancelError = error;
          }
          try {
            if (cancel == null || cancelToken == null) {
              throw UnsupportedError(
                'Cancellation is unavailable for this engine.',
              );
            }
            cancel.signal(cancelToken);
          } catch (error) {
            cancelError ??= error;
          }
          final stopResult = session.stop();
          if (cancelError != null) throw cancelError;
          if (stopResult != 0 && session.state() != -1) {
            throw StateError('Could not stop audio.');
          }
        case 'close':
          Object? cleanupError;
          try {
            if (session.state() != -1 && session.release() != 0) {
              throw StateError('Audio cleanup failed.');
            }
          } catch (error) {
            cleanupError = error;
          }
          try {
            if (cancel != null && cancelToken != null) cancel.free(cancelToken);
          } catch (error) {
            cleanupError ??= error;
          }
          try {
            if (clockId != null) clockApi!.clockFree(clockId);
          } catch (error) {
            cleanupError ??= error;
          }
          reply.send(cleanupError?.toString());
          commands.close();
          return;
        default:
          throw StateError('Unknown audio command.');
      }
      reply.send(null);
    } catch (error) {
      reply.send(error.toString());
    }
  });
}

Future<String?> controlCommand(SendPort port, String op) async {
  final reply = ReceivePort();
  try {
    port.send({'op': op, 'reply': reply.sendPort});
    return await reply.first as String?;
  } finally {
    reply.close();
  }
}

/// Native callbacks remain synchronous on the render isolate.
void renderWorker(Map<String, Object?> request) async {
  try {
    final session = SharedEngineSession(GgttsModelApi(Ggtts(openGgtts())));
    await renderWithSession(request, session, closeSession: true);
  } catch (error) {
    (request['port'] as SendPort).send({'error': error.toString()});
  }
}

@visibleForTesting
Future<void> renderWithSession(
  Map<String, Object?> request,
  SharedEngineSession session, {
  bool closeSession = false,
  ReadPlayback Function(int)? attachAudio,
}) async {
  final port = request['port'] as SendPort;
  late ReadPlayback audio;
  var audioAttached = false;
  var audioReady = false;
  int? sampleRate;
  PcmQueue? queue;
  PendingRead? pending;
  // Sink-owned policy, validated before dispatch. The trial override remains
  // available for isolated measurements and never overrides a saved choice.
  final trialPrebufferMs =
      request['playbackPrebufferMs'] as int? ??
      request['trialPrebufferMs'] as int? ??
      0;
  final trialBufferDiagnostics = request['trialBufferDiagnostics'] == true;
  AdaptiveTrialOutput? adaptiveOutput;
  AdaptiveTrialProducer? adaptiveProducer;
  var unsafeAdaptiveCleanup = false;
  final timingPort = request['timingPort'] as SendPort?;
  Pcm? spectrumPiece;
  final timings = ReadTimings(
    onPiece: (wait, audio) {
      List<int>? spectrum;
      try {
        final piece = spectrumPiece;
        if (piece != null) spectrum = sampleSpectrum(piece.samples, piece.rate);
      } catch (_) {
        // Visualization must never change reading.
      }
      port.send({
        'pieceMetrics': [wait, audio],
        if (spectrum != null) 'spectrum': spectrum,
      });
    },
    sink: timingPort == null
        ? null
        : (line) => timingPort.send({'timing': line}),
  );
  Future<void> adaptiveUiHandshake(String kind, int id) async {
    if (request['adaptiveUiManaged'] != true) return;
    final ack = ReceivePort();
    try {
      port.send({
        kind: id,
        'adaptiveReadId': request['adaptiveReadId'],
        'ack': ack.sendPort,
      });
      if (await ack.first.timeout(const Duration(seconds: 5)) != true) {
        throw StateError('Adaptive UI handshake was not acknowledged.');
      }
    } finally {
      ack.close();
    }
  }

  await runReadOutcome(
    generate: () async {
      final fixedPrebuffer =
          request['playbackPrebufferMs'] ?? request['trialPrebufferMs'] ?? 0;
      if (request['adaptiveTrial'] == true && fixedPrebuffer != 0) {
        throw UnsupportedError(
          'Adaptive buffering cannot be combined with fixed playback prebuffer.',
        );
      }
      audio = (attachAudio ?? PlaybackSession.attach)(request['audio'] as int);
      audioAttached = true;
      if (trialPrebufferMs > 0 || trialBufferDiagnostics) {
        if (audio is! BufferedReadPlayback ||
            !(audio as BufferedReadPlayback).supportsBufferedStart ||
            (trialBufferDiagnostics &&
                !(audio as BufferedReadPlayback).supportsBufferDiagnostics)) {
          throw UnsupportedError(
            'Buffered output is unavailable for this audio backend.',
          );
        }
      }
      if (request['adaptiveTrial'] == true) {
        final adaptiveWait = request['adaptiveWaitMs'];
        final clock = request['adaptiveClock'];
        if (adaptiveWait is! int ||
            adaptiveWait <= 0 ||
            clock is! int ||
            clock == 0) {
          throw UnsupportedError(
            'Adaptive software buffering requires an explicit valid wait and native clock.',
          );
        }
        try {
          adaptiveOutput = await AdaptiveTrialOutput.start(
            audio: request['audio'] as int,
            readId: request['adaptiveReadId'] as int,
            clock: clock,
            forward: port,
            onCreated: (id) => port.send({'adaptiveId': id}),
            beforeMonitorStop: (id) =>
                adaptiveUiHandshake('adaptiveMonitorStopping', id),
            beforeFree: (id) => adaptiveUiHandshake('adaptiveDetach', id),
          );
        } on AdaptiveTrialUnsafeCleanup {
          unsafeAdaptiveCleanup = true;
          port.send({'adaptiveUnsafe': true});
          rethrow;
        }
      }
      pending = await SavedReads(Directory(request['library'] as String)).begin(
        text: request['text'] as String,
        options: Map<String, Object?>.from(request['options'] as Map),
      );
      final cancellable = request['cancellable'] == true;
      var nativeLoadAttempted = false;
      int? nativeLoadUs;
      var adaptiveClockRunning = false;
      Object? renderFailure;
      StackTrace? renderFailureStack;
      try {
        await session.render(
          Map<String, Object?>.from(request['load'] as Map),
          request['text'] as String,
          Map<String, Object?>.from(request['render'] as Map),
          (piece) {
            adaptiveProducer?.beginPiece(piece);
            spectrumPiece = piece;
            try {
              timings.piece(
                samples: piece.samples.length,
                rate: piece.rate,
                setup: () {
                  if (!audioReady) {
                    final int initResult;
                    if (trialPrebufferMs > 0 || trialBufferDiagnostics) {
                      if (trialPrebufferMs > playbackBufferMs(piece.rate)) {
                        throw StateError(
                          'Playback prebuffer exceeds this output buffer capacity.',
                        );
                      }
                      if (audio is! BufferedReadPlayback ||
                          !(audio as BufferedReadPlayback)
                              .supportsBufferedStart ||
                          (trialBufferDiagnostics &&
                              !(audio as BufferedReadPlayback)
                                  .supportsBufferDiagnostics)) {
                        throw UnsupportedError(
                          'Buffered output is unavailable for this audio backend.',
                        );
                      }
                      initResult = (audio as BufferedReadPlayback).initBuffered(
                        sampleRate: piece.rate,
                        prebufferMs: trialPrebufferMs,
                      );
                    } else {
                      initResult = audio.init(sampleRate: piece.rate);
                    }
                    if (initResult != 0) {
                      if (audio.state() == 3) throw ReadStopped();
                      throw StateError('Could not initialize audio playback.');
                    }
                    audioReady = true;
                    sampleRate = piece.rate;
                    queue = PcmQueue(
                      audio.push,
                      maxChunkSamples:
                          (piece.rate * playbackBufferMs(piece.rate) ~/ 1000)
                              .clamp(1, 2048),
                      onFirstHandoff: () {
                        port.send({'audioHandedOff': true, 'rate': piece.rate});
                      },
                    );
                    port.send({
                      'audioReady': true,
                      'rate': piece.rate,
                      if (trialPrebufferMs > 0) 'buffered': true,
                    });
                  }
                  if (sampleRate != piece.rate) {
                    throw StateError(
                      'Audio sample rate changed during the read.',
                    );
                  }
                },
                save: () => pending!.append(piece),
                handoff: () {
                  if (adaptiveProducer != null) {
                    adaptiveProducer!.pushPiece(piece);
                  } else {
                    queue!.add(piece.samples);
                  }
                },
              );
            } finally {
              spectrumPiece = null;
            }
            return true;
          },
          cancellationToken: cancellable ? request['token'] as int : null,
          onBoundary: request['boundaryEvents'] == true
              ? (boundary) {
                  adaptiveProducer?.boundary(boundary);
                  port.send({
                    'boundary': {
                      'chunk': boundary.chunk,
                      'end': boundary.end,
                      'sentence': boundary.sentenceEnd,
                      'paragraph': boundary.paragraphEnd,
                      'input': boundary.inputEnd,
                    },
                  });
                  return true;
                }
              : null,
          onBoundaryEventEntry: request['adaptiveTrial'] == true
              ? (frames, rate) {
                  final clock = request['adaptiveClock'] as int;
                  if (rate != null && adaptiveProducer == null) {
                    final id = adaptiveOutput!.activate(
                      rate,
                      request['adaptiveWaitMs'] as int,
                    );
                    adaptiveProducer = AdaptiveTrialProducer(
                      AdaptiveFfiProducer(adaptiveOutput!.api, id, rate, clock),
                      expectedRate: rate,
                    );
                  }
                  adaptiveOutput!.api.clockTick(clock, frames, end: true);
                  adaptiveClockRunning = false;
                }
              : null,
          onBoundaryEventExit: request['adaptiveTrial'] == true
              ? () {
                  adaptiveOutput!.api.clockStart(
                    request['adaptiveClock'] as int,
                  );
                  adaptiveClockRunning = true;
                }
              : null,
          onBoundaryPcm: request['boundaryEvents'] == true
              ? (provisional) =>
                    port.send({'boundaryPcmProvisional': provisional})
              : null,
          onBoundaryAvailability: request['boundaryEvents'] == true
              ? (available) => port.send({'boundaryAvailable': available})
              : null,
          requireBoundaries: request['requireBoundaries'] == true,
          stopped: () {
            final state = audio.state();
            if (state < 0) throw StateError('Audio session is unavailable.');
            return state == 3;
          },
          measureLoad: (load) {
            nativeLoadAttempted = true;
            final clock = Stopwatch()..start();
            try {
              return timings.load(load);
            } finally {
              nativeLoadUs = clock.elapsedMicroseconds;
            }
          },
          onReady: (handle) {
            if (cancellable &&
                session.api.capabilities(handle)['cancellable'] != true) {
              throw UnsupportedError(
                'Loaded engine does not support cancellation.',
              );
            }
            port.send({
              'loaded': true,
              'reused': !nativeLoadAttempted,
              if (nativeLoadUs != null) 'nativeLoadUs': nativeLoadUs,
            });
            timings.beginStream();
            if (request['adaptiveTrial'] == true) {
              adaptiveOutput!.api.clockStart(request['adaptiveClock'] as int);
              adaptiveClockRunning = true;
            }
          },
        );
      } catch (error, stack) {
        renderFailure = error;
        renderFailureStack = stack;
        rethrow;
      } finally {
        try {
          if (adaptiveClockRunning) {
            adaptiveOutput!.api.clockTick(
              request['adaptiveClock'] as int,
              0,
              end: true,
            );
            adaptiveClockRunning = false;
          }
        } catch (cleanup) {
          final cooperativeStop =
              renderFailure is ReadStopped ||
              renderFailure is ResidentStopped ||
              (renderFailure is GgttsException && renderFailure.code == -5);
          if (renderFailure != null &&
              !(cleanup is ReadStopped && cooperativeStop)) {
            Error.throwWithStackTrace(
              ReadOutcomeFailure(renderFailure, cleanup),
              renderFailureStack!,
            );
          }
          if (renderFailure == null) rethrow;
        } finally {
          timings.streamEnded();
        }
      }
      if (audioReady && (trialPrebufferMs > 0 || trialBufferDiagnostics)) {
        final ended = (audio as BufferedReadPlayback).endInput();
        if (ended != 0) {
          if (audio.state() == 3) throw ReadStopped();
          throw StateError('Could not finish buffered audio input.');
        }
      }
      port.send({'generationEnded': true});
      if (adaptiveOutput != null) await adaptiveOutput!.finish();
      if (audioReady) {
        timings.drain(() {
          if (audio.usesPresentationTracking) {
            drainPresentation(
              state: audio.state,
              submitted: audio.submitted,
              head: audio.head,
            );
          } else {
            drainAudio(state: audio.state, queuedFrames: audio.queuedFrames);
          }
        });
      }
      if (audio.state() == 3) throw ReadStopped();
    },
    cleanup: () => closeReadResources(
      closeAudio: () async {
        Object? adaptiveClosedFailure;
        if (unsafeAdaptiveCleanup) {
          throw StateError(
            'Adaptive worker cleanup could not be confirmed. Restart the app.',
          );
        }
        if (adaptiveOutput != null) {
          try {
            await adaptiveOutput!.close(
              beforeMonitorStop: () => adaptiveUiHandshake(
                'adaptiveMonitorStopping',
                adaptiveOutput!.idOrNull ?? 0,
              ),
              beforeFree: () =>
                  adaptiveUiHandshake('adaptiveDetach', adaptiveOutput!.id),
            );
            port.send({'adaptiveClosed': true});
          } on AdaptiveTrialClosedFailure catch (error) {
            adaptiveClosedFailure = error.cause;
            port.send({'adaptiveClosed': true});
          } catch (_) {
            port.send({'adaptiveUnsafe': true});
            rethrow;
          }
        }
        if (request['queueMonitorManaged'] == true) {
          final answer = ReceivePort();
          try {
            port.send({'monitorCloseRequested': answer.sendPort});
            final stopped = await answer.first.timeout(
              const Duration(seconds: 4),
            );
            if (stopped != true)
              throw StateError('Queue monitor did not stop. Restart the app.');
          } finally {
            answer.close();
          }
        }
        if (audioAttached &&
            trialBufferDiagnostics &&
            audio is BufferedReadPlayback) {
          try {
            port.send({
              'finalBufferCounters': (audio as BufferedReadPlayback)
                  .bufferDiagnostics(),
              'bufferRate': sampleRate,
            });
          } catch (_) {
            // Observation must never prevent audio release.
            port.send({'finalBufferCounters': null});
          }
        }
        if (audioAttached && audio.release() != 0) {
          final failure = StateError('Audio cleanup failed.');
          if (adaptiveClosedFailure != null)
            throw ReadOutcomeFailure(adaptiveClosedFailure, failure);
          throw failure;
        }
        if (request['adaptiveTrial'] == true) port.send({'adaptiveSafe': true});
        if (adaptiveClosedFailure != null) throw adaptiveClosedFailure;
      },
      closeModel: () async {
        if (closeSession) await session.close();
      },
    ),
    finish: () => pending!.finish(),
    discard: () async {
      await pending?.discard();
    },
    send: port.send,
    isStopped: (error) =>
        error is ReadStopped ||
        error is ResidentStopped ||
        (error is GgttsException && error.code == -5),
  );
}

// One isolate owns the shared handle; native cancellation remains independent.
@visibleForTesting
void residentEngineWorker(
  SendPort startup, {
  SharedModelApi Function()? makeApi,
  ReadPlayback Function(int)? attachAudio,
}) async {
  final commands = ReceivePort();
  startup.send(commands.sendPort);
  final session = SharedEngineSession(
    makeApi?.call() ?? GgttsModelApi(Ggtts(openGgtts())),
  );
  await for (final dynamic raw in commands) {
    final command = Map<String, Object?>.from(raw as Map);
    if (command['op'] == 'close') {
      final reply = command['port'] as SendPort;
      final ack = ReceivePort();
      try {
        try {
          await session.close();
          reply.send({'closed': true, 'ack': ack.sendPort});
        } catch (error) {
          reply.send({'error': error.toString(), 'ack': ack.sendPort});
        }
        await ack.first.timeout(
          const Duration(seconds: 10),
          onTimeout: () => null,
        );
      } finally {
        ack.close();
        commands.close();
      }
      return;
    }
    final port = command['port'] as SendPort;
    try {
      if (command['op'] == 'prepare') {
        Future<bool> stopped() async {
          final answer = ReceivePort();
          try {
            port.send({'stopCheck': answer.sendPort});
            return await answer.first.timeout(
              const Duration(seconds: 10),
              onTimeout: () => true,
            ) as bool;
          } finally {
            answer.close();
          }
        }

        final result = await session.prepare(
          Map<String, Object?>.from(command['document'] as Map),
          onProgress: (notice) => port.send({'notice': notice}),
          cancellationToken: command['token'] as int?,
          stopped: stopped,
        );
        port.send({'result': result});
      } else if (command['op'] == 'invalidate') {
        await session.invalidate();
        port.send({'invalidated': true});
      } else if (command['op'] == 'render') {
        await renderWithSession(command, session, attachAudio: attachAudio);
      }
    } catch (error) {
      port.send({'error': error.toString()});
    }
  }
}

@visibleForTesting
class ResidentWorkerClient {
  ResidentWorkerClient({this.entry = residentEngineWorker});

  // Every reader widget in the Flutter UI isolate shares this fence. The
  // native registry outlives individual worker isolates and reader widgets.
  static bool _unsafeToReload = false;
  static ResidentWorkerClient? _owner;
  static bool get requiresRestart => _unsafeToReload;
  static void fenceUnsafeMonitor() => _unsafeToReload = true;

  @visibleForTesting
  static void resetFenceForTesting() {
    _unsafeToReload = false;
    _owner = null;
  }

  final void Function(SendPort) entry;
  Future<SendPort>? _startup;
  final Set<SendPort> _active = {};
  bool _closed = false;
  bool _dead = false;
  bool _cleanClose = false;
  Future<void>? _closeFuture;

  Future<SendPort> _start() async {
    final ready = ReceivePort();
    final events = ReceivePort();
    final result = Completer<SendPort>();
    final readySub = ready.listen((dynamic value) {
      if (!result.isCompleted) result.complete(value as SendPort);
    });
    events.listen((dynamic event) {
      _dead = true;
      if (!_cleanClose) _unsafeToReload = true;
      if (!result.isCompleted) {
        result.completeError(
          StateError(
            'Model worker stopped unexpectedly. Restart the app before loading a model again.',
          ),
        );
      }
      for (final port in _active.toList()) {
        port.send({
          'error': 'Model worker stopped unexpectedly. Restart the app before loading a model again.',
        });
      }
      events.close();
    });
    try {
      await Isolate.spawn(
        entry,
        ready.sendPort,
        onError: events.sendPort,
        onExit: events.sendPort,
      );
      return await result.future;
    } finally {
      await readySub.cancel();
      ready.close();
    }
  }

  Future<void> _claimOwner() async {
    final previous = _owner;
    if (previous != null && previous != this) {
      if (!previous._closed) {
        throw StateError('Another reader is still using the model.');
      }
      try {
        await previous.close();
      } catch (_) {
        _unsafeToReload = true;
      }
    }
    if (_unsafeToReload || _dead) {
      throw StateError(
        'Model worker stopped unexpectedly. Restart the app before loading a model again.',
      );
    }
    if (_closed) throw StateError('Model worker is closing.');
    if (_owner != null && _owner != this) {
      throw StateError('Another reader is still using the model.');
    }
    _owner = this;
  }

  Future<void> send(Map<String, Object?> request, SendPort port) async {
    if (_closed) throw StateError('Model worker is closing.');
    if (_unsafeToReload || _dead) {
      throw StateError(
        'Model worker stopped unexpectedly. Restart the app before loading a model again.',
      );
    }
    _active.add(port);
    try {
      await _claimOwner();
      if (_closed) throw StateError('Model worker is closing.');
      final commands = await (_startup ??= _start());
      if (_closed || _dead) throw StateError('Model worker is unavailable.');
      commands.send({...request, 'port': port});
    } catch (_) {
      _active.remove(port);
      rethrow;
    }
  }

  void forget(SendPort port) => _active.remove(port);

  Future<void> invalidate() async {
    if (_startup == null || _dead) return;
    final reply = ReceivePort();
    try {
      await send({'op': 'invalidate'}, reply.sendPort);
      final dynamic result = await reply.first;
      if (result is! Map || result['invalidated'] != true) {
        throw StateError('Could not invalidate model: $result');
      }
    } finally {
      forget(reply.sendPort);
      reply.close();
    }
  }

  Future<void> close() => _closeFuture ??= _close();

  Future<void> _close() async {
    _closed = true;
    final startup = _startup;
    if (startup == null) {
      if (_owner == this) _owner = null;
      return;
    }
    final reply = ReceivePort();
    _active.add(reply.sendPort);
    try {
      final commands = await startup;
      if (_dead) throw StateError('Model worker exited before cleanup.');
      commands.send({'op': 'close', 'port': reply.sendPort});
      final dynamic result = await reply.first;
      if (result is Map && result['closed'] == true) {
        _cleanClose = true;
      } else {
        _unsafeToReload = true;
      }
      if (result is Map && result['ack'] is SendPort) {
        (result['ack'] as SendPort).send(true);
      }
      if (!_cleanClose) {
        throw StateError('Model cleanup failed: $result');
      }
    } finally {
      if (_owner == this) _owner = null;
      _active.remove(reply.sendPort);
      reply.close();
    }
  }
}

abstract interface class PrepareCancellation {
  int get token;
  void signal();
  void close();
}

class _NativePrepareCancellation implements PrepareCancellation {
  _NativePrepareCancellation() : _api = CancellationApi(openGgtts()) {
    token = _api.create();
  }
  final CancellationApi _api;
  @override
  late final int token;
  @override
  void signal() => _api.signal(token);
  @override
  void close() => _api.free(token);
}

class ReadPage extends StatefulWidget {
  const ReadPage({
    super.key,
    this.prepare,
    this.prepareWithProgress,
    this.createPrepareCancellation,
    this.loadSettings = loadSavedSettings,
    this.openSettingsStore = settingsStore,
    this.controlEntry,
    this.renderEntry = renderWorker,
    this.residentEntry,
    this.queueMonitorEntry = queueMonitorWorker,
    this.readDirectory,
    this.pendingScan,
    this.sharedTextInbox,
    this.androidEpubImport,
    this.adaptiveTrialOverride,
    this.adaptiveConfig,
    this.allowMissingAdaptiveClockForTesting = false,
  });
  final Future<Map<String, Object?>> Function(Map<String, Object?>)? prepare;
  final Future<Map<String, Object?>> Function(
    Map<String, Object?>,
    void Function(String),
  )?
  prepareWithProgress;
  final PrepareCancellation Function()? createPrepareCancellation;
  final Future<Map<String, Object?>> Function() loadSettings;
  final Future<SettingsStore> Function() openSettingsStore;
  final void Function(SendPort)? controlEntry;
  final void Function(Map<String, Object?>) renderEntry;
  final void Function(SendPort)? residentEntry;
  final void Function(Map<String, Object?>) queueMonitorEntry;
  final Future<Directory> Function()? readDirectory;
  @visibleForTesting
  final Future<List<PendingReadInfo>> Function(SavedReads)? pendingScan;
  final SharedTextInbox? sharedTextInbox;
  @visibleForTesting
  final AndroidEpubImport Function()? androidEpubImport;
  @visibleForTesting
  final bool? adaptiveTrialOverride;
  @visibleForTesting
  final Map<String, int>? adaptiveConfig;
  @visibleForTesting
  final bool allowMissingAdaptiveClockForTesting;
  @override
  State<ReadPage> createState() => _ReadPageState();
}

/// Recognize the resolver's current missing-cache diagnostic, not arbitrary
/// offline failures. A changed native diagnostic fails closed and remains visible.
bool isMissingCachedModel(Object error) {
  final message = error.toString();
  final pattern = RegExp(
    r'^(?:Bad state: )*(?:ggtts error -3: )?(?:[a-zA-Z][a-zA-Z0-9_-]* [^;\r\n]+ is not in the cache \([^\r\n]*?\) and offline mode does not download it from https://[^\s;]+)(?:; [a-zA-Z][a-zA-Z0-9_-]* [^;\r\n]+ is not in the cache \([^\r\n]*?\) and offline mode does not download it from https://[^\s;]+)*(?: \(downloading is off: set load\.offline to false to allow it\))?$',
  );
  return pattern.hasMatch(message);
}

class _ReadPageState extends State<ReadPage> {
  late final ResidentWorkerClient _resident;
  final _queue = QueueController();
  bool get _adaptiveTrial {
    final output = _settings['output'];
    final wait = output is Map ? output['adaptive_buffer_ms'] : null;
    return widget.adaptiveTrialOverride ?? (wait is int && wait > 0);
  }

  int _queueReadId = 0;
  int? _adaptiveTrialId, _adaptiveClockId;
  int? _adaptiveRateMillionths;
  bool _adaptiveRateStale = false;
  int? _adaptivePending;
  String? _adaptiveFailure;
  bool _adaptiveMonitorClosing = false;
  final _text = TextEditingController(text: '今日天氣幾好，我哋出去行下啦。');
  final _steering = TextEditingController();
  SendPort? _control;
  ReadControlGate _gate = ReadControlGate();
  bool _audioReady = false;
  bool _cancellable = false;
  bool _paused = false;
  bool _controlPending = false;
  bool _busy = false;
  bool _epubImporting = false;
  int _epubGeneration = 0;
  bool _epubCancelled = false;
  AndroidEpubImport? _epubOperation;
  bool _preparing = false;
  bool _missingCachedModel = false;
  String? _modelLocation;
  bool _prepareStopped = false;
  PrepareCancellation? _prepareCancellation;
  String _status = 'Prepare the model to get started.';
  String? _error;
  String? _speaker;
  String? _streamChoice;
  bool _savingStreamChoice = false;
  Map<String, Object?>? _schema;
  Map<String, Object?>? _caps;
  Map<String, Object?> _settings = {};
  SavedReads? _library;
  String? _pendingToken;
  int? _pendingCount;
  String? _pendingError;
  int _pendingScanGeneration = 0;
  SharedTextInbox? _sharedInbox;
  String? _sharedPending;
  bool _sharedPolling = false;
  bool _sharedRepoll = false;
  final _diagnosticBoundary = GlobalKey();
  DiagnosticsServer? _diagnostics;
  AudioPlayer? _diagnosticPlayer;
  SavedRead? _diagnosticSaved;
  final List<String> _diagnosticTimings = [];
  BufferDiagnostics? _bufferSnapshot;
  bool _bufferSnapshotUnavailable = false;
  int? _bufferRate;
  int _bufferSnapshotSequence = 0;
  final List<DeliveryTiming> _deliveryTimings = [];
  ImportedBook? _importedBook;
  Stopwatch? _readClock;
  int? _readStartMonoUs;
  Duration? _loadedAfter;
  Duration? _nativeLoadDuration;
  bool? _modelReused;
  Duration? _firstAudioAfter;
  Timer? _readTicker;

  @override
  void initState() {
    super.initState();
    _resident = ResidentWorkerClient(
      entry: widget.residentEntry ?? residentEngineWorker,
    );
    _sharedInbox = widget.sharedTextInbox ?? platformSharedTextInbox();
    _sharedInbox?.onAvailable(_pollSharedText);
    _pollSharedText();
    _refreshPending();
    if (const bool.fromEnvironment('GGTTS_DIAGNOSTICS') &&
        (Platform.isLinux || Platform.isWindows)) {
      _startDiagnostics();
    }
    WidgetsBinding.instance.addPostFrameCallback((_) async {
      if (!mounted || _busy) return;
      await _prepare(offline: true);
      if (const bool.fromEnvironment('GGTTS_AUTOSPEAK')) {
        if (mounted && _caps != null) await _speak();
        if (const bool.fromEnvironment('GGTTS_SMOKE_SAVE') &&
            mounted &&
            _pendingToken != null) {
          await _saveRead();
          debugPrint('ggtts-read: saved smoke read');
        }
        if (const bool.fromEnvironment('GGTTS_SMOKE_REPEAT')) {
          await Future<void>.delayed(const Duration(seconds: 5));
          if (mounted && _caps != null) await _speak();
        }
      }
    });
  }

  Future<void> _startDiagnostics() async {
    try {
      final token = Platform.environment['GGTTS_DIAGNOSTICS_TOKEN'] ?? '';
      final server = await DiagnosticsServer.start(token, _diagnosticAction);
      if (!mounted) {
        await server.close();
        return;
      }
      _diagnostics = server;
      debugPrint('ggtts-diagnostics port=${server.port}');
    } catch (_) {
      debugPrint('ggtts-diagnostics unavailable');
    }
  }

  Future<Object?> _diagnosticAction(
    String operation,
    Map<String, Object?> input,
  ) async {
    if (!mounted) throw StateError('page closed');
    switch (operation) {
      case 'status':
        return {
          'busy': _busy,
          'preparing': _preparing,
          'ready': _caps != null,
          'pending': _pendingToken != null,
          'saved': _diagnosticSaved != null,
          'audio_ready': _audioReady,
          'failed': _error != null,
          'status': _error != null
              ? 'failed'
              : _busy
              ? 'working'
              : _pendingToken != null
              ? 'pending'
              : _caps != null
              ? 'ready'
              : 'unprepared',
          'timings': List<String>.of(_diagnosticTimings),
          'queue_state': _queue.visible ? _queue.display.state.name : 'hidden',
          'queue_seconds': _queue.visible ? _queue.display.queuedSeconds : null,
        };
      case 'text':
        if (_busy) throw StateError('busy');
        setState(() {
          _text.text = input['text'] as String;
          _importedBook = null;
        });
        return {'ok': true};
      case 'epub':
        if (_busy) throw StateError('busy');
        final book = await inspectEpub(input['path'] as String);
        if (!mounted) throw StateError('page closed');
        setState(() {
          _text.text = book.text;
          _importedBook = book;
        });
        return {'ok': true, 'chapters': book.chapterChunks};
      case 'prepare':
        if (_busy) throw StateError('busy');
        await _prepare(offline: true);
        return {'ok': _caps != null && _error == null};
      case 'speak':
        if (_busy || _caps == null) {
          throw StateError('read unavailable');
        }
        _diagnosticSaved = null;
        _diagnosticTimings.clear();
        await _speak();
        return {'ok': _error == null && _pendingToken != null};
      case 'stop':
        if (!_busy) return {'ok': false};
        if (_preparing) {
          _stopPreparation();
          return {'ok': true};
        }
        if (!_cancellable || _gate.terminal) return {'ok': false};
        _stopRead();
        return {'ok': _gate.stopRequested};
      case 'save':
        if (_busy || _pendingToken == null) {
          throw StateError('save unavailable');
        }
        await _saveRead();
        return {
          'ok': _diagnosticSaved != null && _error == null,
          if (_diagnosticSaved != null) 'read': _diagnosticSaved!.id,
        };
      case 'reopen':
        if (_busy) throw StateError('busy');
        final root = widget.readDirectory == null
            ? Directory(
                '${(await getApplicationSupportDirectory()).path}/reads',
              )
            : await widget.readDirectory!();
        final reads = await SavedReads(root).list();
        final selected = reads
            .where((r) => r.id == input['id'] && !r.invalid && !r.missing)
            .toList();
        if (selected.length != 1) throw StateError('read unavailable');
        _diagnosticSaved = selected.single;
        return {'ok': true};
      case 'replay':
        if (_busy || _diagnosticSaved == null) {
          throw StateError('replay unavailable');
        }
        await (_diagnosticPlayer ??= AudioPlayer()).play(
          DeviceFileSource(_diagnosticSaved!.audioPath),
        );
        return {'ok': true, 'meaning': 'playback requested'};
      case 'audio':
        final saved = _diagnosticSaved;
        if (saved == null) throw StateError('audio unavailable');
        final file = File(saved.audioPath);
        if (await FileSystemEntity.type(file.path, followLinks: false) !=
                FileSystemEntityType.file ||
            await file.length() > 64 * 1024 * 1024) {
          throw StateError('audio unavailable');
        }
        return await file.readAsBytes();
      case 'screenshot':
        await WidgetsBinding.instance.endOfFrame;
        final boundary = _diagnosticBoundary.currentContext?.findRenderObject();
        if (boundary is! RenderRepaintBoundary || boundary.debugNeedsPaint) {
          throw StateError('screenshot unavailable');
        }
        final image = await boundary.toImage(pixelRatio: 1);
        try {
          final data = await image.toByteData(format: ui.ImageByteFormat.png);
          if (data == null || data.lengthInBytes > 16 * 1024 * 1024) {
            throw StateError('screenshot unavailable');
          }
          return Uint8List.view(
            data.buffer,
            data.offsetInBytes,
            data.lengthInBytes,
          );
        } finally {
          image.dispose();
        }
      default:
        throw StateError('unknown operation');
    }
  }

  Future<void> _pollSharedText() async {
    if (_sharedInbox == null || !mounted || _sharedPending != null) return;
    if (_sharedPolling) {
      _sharedRepoll = true;
      return;
    }
    _sharedPolling = true;
    try {
      final text = await _sharedInbox!.take();
      if (mounted && text != null) setState(() => _sharedPending = text);
    } catch (_) {
      if (mounted) setState(() => _error = 'Could not receive shared text.');
    } finally {
      _sharedPolling = false;
      if (_sharedRepoll) {
        _sharedRepoll = false;
        if (mounted && _sharedPending == null) _pollSharedText();
      }
    }
  }

  void _finishSharedText({required bool use}) {
    final text = _sharedPending;
    if (_busy || text == null) return;
    setState(() {
      if (use) {
        _text.value = TextEditingValue(
          text: text,
          selection: TextSelection.collapsed(offset: text.length),
        );
        _importedBook = null;
      }
      _sharedPending = null;
    });
    _pollSharedText();
  }

  Future<String> _cacheDir() async {
    final override = Platform.environment['GGTTS_CACHE_DIR'];
    if (override != null && override.isNotEmpty) return override;
    if (Platform.isAndroid) {
      return '${(await getApplicationDocumentsDirectory()).path}/ggtts-cache';
    }
    if (Platform.isWindows) {
      return '${Platform.environment['LOCALAPPDATA']}/ggtts/cache';
    }
    return '${Platform.environment['HOME']}/.cache/ggtts';
  }

  Future<Map<String, Object?>> _prepareResident(
    Map<String, Object?> document,
    void Function(String) onProgress,
    int token,
  ) async {
    final port = ReceivePort();
    try {
      await _resident.send({
        'op': 'prepare',
        'document': document,
        'token': token,
      }, port.sendPort);
      await for (final dynamic raw in port) {
        if (raw is! Map) throw StateError('Model worker exited unexpectedly.');
        if (raw['stopCheck'] is SendPort) {
          (raw['stopCheck'] as SendPort).send(_prepareStopped || !mounted);
        } else if (raw['notice'] is String) {
          onProgress(raw['notice'] as String);
        } else if (raw['error'] != null) {
          throw StateError(raw['error']);
        } else if (raw['result'] is Map) {
          return Map<String, Object?>.from(raw['result'] as Map);
        }
      }
      throw StateError('Model worker exited unexpectedly.');
    } finally {
      _resident.forget(port.sendPort);
      port.close();
    }
  }

  Future<void> _prepare({bool offline = true}) async {
    _epubGeneration++;
    if (ResidentWorkerClient.requiresRestart) {
      if (mounted)
        setState(() {
          _caps = null;
          _schema = null;
          _error = 'A session could not be safely closed. Restart the app before another read.';
          _status = 'Model preparation unavailable.';
        });
      return;
    }
    setState(() {
      _busy = true;
      _preparing = true;
      _prepareStopped = false;
      _error = null;
      _missingCachedModel = false;
      _caps = null;
      _schema = null;
      _status = offline
          ? 'Preparing model from selected and cached files...'
          : 'Preparing model. Download may take several minutes...';
    });
    try {
      final settings = await widget.loadSettings();
      final document = composeLoadDocument(
        settings,
        await _cacheDir(),
        offline: offline,
      );
      final load = document['load'] as Map;
      final selected = load['model'];
      final cache = load['cache_dir'];
      if (mounted) {
        setState(() {
          final codec = load['codec'];
          _modelLocation = [
            'Model cache: $cache',
            if (selected is String && selected.isNotEmpty) 'Model: $selected',
            if (codec is String && codec.isNotEmpty) 'Codec: $codec',
          ].join('\n');
        });
      }
      void onProgress(String progress) {
        // Notices may contain URLs and private cache paths. Only display the
        // numeric progress generated by the pinned-model downloader.
        final match = RegExp(
          r'^[^:]*: ([0-9.]+ of [0-9.]+ MB \([0-9]+%\), [0-9.]+ MB/s)$',
        ).firstMatch(progress);
        if (mounted && !_prepareStopped && match != null) {
          setState(() => _status = 'Downloading: ${match.group(1)}');
        }
      }

      if (_prepareStopped || !mounted) {
        if (mounted) setState(() => _status = 'Model preparation stopped.');
        return;
      }
      late final Map<String, Object?> result;
      if (widget.prepare != null) {
        result = await widget.prepare!(document);
      } else if (widget.prepareWithProgress != null) {
        if (widget.createPrepareCancellation != null) {
          _prepareCancellation = widget.createPrepareCancellation!();
        }
        result = await widget.prepareWithProgress!(document, onProgress);
      } else {
        _prepareCancellation =
            (widget.createPrepareCancellation ??
            _NativePrepareCancellation.new)();
        result = await _prepareResident(
          document,
          onProgress,
          _prepareCancellation!.token,
        );
      }
      if (!mounted) return;
      if (_prepareStopped) {
        setState(() => _status = 'Model preparation stopped.');
        return;
      }
      final caps = Map<String, Object?>.from(result['capabilities'] as Map);
      final schema = Map<String, Object?>.from(result['schema'] as Map);
      setState(() {
        _caps = caps;
        _schema = schema;
        _settings = settings;
        _streamChoice = null;
        final savedLoad = settings['load'];
        final savedSpeaker = savedLoad is Map ? savedLoad['speaker'] : null;
        _speaker = savedSpeaker is String && savedSpeaker.isNotEmpty
            ? savedSpeaker
            : null;
        _status = 'Model ready.';
        debugPrint('ggtts-read: model ready');
      });
    } catch (error) {
      if (mounted) {
        setState(() {
          if (_prepareStopped) {
            _status = 'Model preparation stopped.';
          } else {
            _missingCachedModel = offline && isMissingCachedModel(error);
            _error = _missingCachedModel ? null : error.toString();
            _status = _missingCachedModel
                ? 'Model files are missing from the cache.'
                : 'Model preparation failed. Check the error and retry.';
          }
        });
      }
    } finally {
      try {
        _prepareCancellation?.close();
      } catch (error) {
        if (mounted) {
          setState(() {
            _caps = null;
            _schema = null;
            _error = error.toString();
            _status = 'Model preparation cleanup failed.';
          });
        }
      }
      _prepareCancellation = null;
      _preparing = false;
      if (mounted) setState(() => _busy = false);
    }
  }

  void _stopPreparation({bool updateUi = true}) {
    if (!_preparing || _prepareStopped) return;
    try {
      _prepareCancellation?.signal();
      _prepareStopped = true;
      if (mounted && updateUi) {
        setState(() => _status = 'Stopping model preparation...');
      }
    } catch (error) {
      if (mounted && updateUi) {
        setState(() => _error = 'Could not request stop: $error');
      }
    }
  }

  Future<void> _openEpub() async {
    setState(() {
      _busy = true;
      _epubImporting = true;
      _epubGeneration++;
      _epubCancelled = false;
      _error = null;
    });
    try {
      ImportedBook? book;
      if (Platform.isAndroid || widget.androidEpubImport != null) {
        final operation =
            widget.androidEpubImport?.call() ?? AndroidEpubImport();
        _epubOperation = operation;
        book = await operation.run();
      } else {
        final file = await openFile(
          acceptedTypeGroups: [
            const XTypeGroup(label: 'EPUB', extensions: ['epub']),
          ],
        );
        if (file != null) book = await inspectEpub(file.path);
      }
      if (book != null && mounted && !_epubCancelled) {
        setState(() {
          _text.text = book!.text;
          _importedBook = book;
        });
      }
    } catch (error) {
      if (mounted &&
          (!_epubCancelled ||
              error is EpubSnapshotCleanupException ||
              error is EpubTokenCleanupException)) {
        setState(
          () => _error = _error == null ? error.toString() : '$_error; $error',
        );
      }
    } finally {
      _epubOperation = null;
      if (mounted) {
        setState(() {
          _busy = false;
          _epubImporting = false;
        });
      }
    }
  }

  void _cancelEpubImport({bool updateUi = true}) {
    if (!_epubImporting) return;
    _epubCancelled = true;
    final operation = _epubOperation;
    final generation = _epubGeneration;
    if (operation != null) {
      unawaited(
        operation.cancel().catchError((Object error) {
          if (updateUi && mounted && generation == _epubGeneration) {
            setState(
              () => _error = _error == null
                  ? error.toString()
                  : '$_error; $error',
            );
          } else {
            debugPrint('ggtts-read: EPUB cancellation failed: $error');
          }
        }),
      );
    }
  }

  void _startReadClock() {
    _readTicker?.cancel();
    _readStartMonoUs = developer.Timeline.now;
    _readClock = Stopwatch()..start();
    _loadedAfter = null;
    _nativeLoadDuration = null;
    _modelReused = null;
    _firstAudioAfter = null;
    // Redraws the elapsed wait until the first audio arrives.
    _readTicker = Timer.periodic(const Duration(milliseconds: 250), (_) {
      if (mounted) setState(() {});
    });
  }

  void _stopReadTicker() {
    _readTicker?.cancel();
    _readTicker = null;
    _readClock?.stop();
  }

  static String _seconds(Duration d) =>
      '${(d.inMilliseconds / 1000).toStringAsFixed(1)} s';

  /// UI timing ends when the first PCM is accepted by the software output;
  /// it does not measure device presentation or audible playback.
  String? _readTimingText() {
    final clock = _readClock;
    if (clock == null) return null;
    final ready = _loadedAfter;
    final first = _firstAudioAfter;
    final origin = _modelReused == true
        ? 'model reused'
        : _nativeLoadDuration != null
        ? 'native model load ${_seconds(_nativeLoadDuration!)}'
        : 'model ready';
    if (first != null) {
      return ready == null
          ? 'First audio handed to output after ${_seconds(first)}'
          : 'First audio handed to output after ${_seconds(first)} '
                '($origin; ready after ${_seconds(ready)}, '
                'handoff after ready ${_seconds(first - ready)})';
    }
    if (!_busy) return null;
    final now = clock.elapsed;
    if (ready == null) return 'Preparing read… ${_seconds(now)}';
    return '$origin · ready after ${_seconds(ready)} · '
        'waiting for first output handoff… ${_seconds(now - ready)}';
  }

  Future<void> _pasteText() async {
    _epubGeneration++;
    try {
      final data = await Clipboard.getData(Clipboard.kTextPlain);
      final text = data?.text;
      if (!mounted) return;
      if (text == null || text.isEmpty) {
        ScaffoldMessenger.of(
          context,
        ).showSnackBar(const SnackBar(content: Text('Clipboard has no text.')));
        return;
      }
      setState(() {
        _text.value = TextEditingValue(
          text: text,
          selection: TextSelection.collapsed(offset: text.length),
        );
        _importedBook = null;
      });
    } catch (error) {
      if (mounted) setState(() => _error = 'Could not paste: $error');
    }
  }

  void _clearText() {
    _epubGeneration++;
    final previous = _text.value;
    final book = _importedBook;
    setState(() {
      _text.clear();
      _importedBook = null;
    });
    ScaffoldMessenger.of(context)
      ..hideCurrentSnackBar()
      ..showSnackBar(
        SnackBar(
          content: const Text('Text cleared.'),
          action: SnackBarAction(
            label: 'Undo',
            onPressed: () {
              if (!mounted || _busy) return;
              setState(() {
                _text.value = previous;
                _importedBook = book;
              });
            },
          ),
        ),
      );
  }

  String get _streamSelected {
    final render = _settings['render'];
    final value = render is Map ? render['stream_unit'] : null;
    return _streamChoice ?? (value is String ? value : 'chunk');
  }

  Future<void> _chooseStreamUnit(String unit) async {
    setState(() => _savingStreamChoice = true);
    try {
      final store = await widget.openSettingsStore();
      final saved = await store.load();
      final render = Map<String, Object?>.from((saved['render'] as Map?) ?? {});
      render['stream_unit'] = unit;
      saved['render'] = render;
      await store.save(saved);
      if (!mounted) return;
      setState(() {
        _settings = saved;
        _streamChoice = unit;
        _error = null;
      });
    } catch (error) {
      if (mounted)
        setState(() => _error = 'Could not save streaming choice: $error');
    } finally {
      if (mounted) setState(() => _savingStreamChoice = false);
    }
  }

  Future<void> _speak() async {
    _epubGeneration++;
    if ((_streamSelected == 'frame' &&
            !supportsFrameStreaming(_schema, _caps)) ||
        (_streamSelected == 'frame_all' &&
            !supportsAllFrameStreaming(_schema, _caps))) {
      setState(
        () => _error = 'Selected streaming mode is unavailable for this model. Choose another mode to continue.',
      );
      return;
    }
    if (_streamSelected == 'frame_all' && !supportsAllFrameOutput(_settings)) {
      setState(
        () => _error = 'All-chunk frame streaming requires raw output. Change output settings to continue.',
      );
      return;
    }
    _pendingScanGeneration++;
    if (ResidentWorkerClient.requiresRestart) {
      if (mounted)
        setState(() {
          _caps = null;
          _schema = null;
          _error = 'A session could not be safely closed. Restart the app before another read.';
          _status = 'Read unavailable.';
        });
      return;
    }
    _bufferSnapshot = null;
    _bufferSnapshotUnavailable = false;
    _bufferRate = null;
    _bufferSnapshotSequence = 0;
    _deliveryTimings.clear();
    _adaptiveTrialId = null;
    _adaptiveClockId = null;
    _adaptiveRateMillionths = null;
    _adaptiveRateStale = false;
    _adaptivePending = null;
    _adaptiveFailure = null;
    _adaptiveMonitorClosing = false;
    final queueReadId = ++_queueReadId;
    _queue.begin(queueReadId);
    setState(() {
      _busy = true;
      // Earlier completed reads remain in the library until explicitly managed.
      _pendingToken = null;
      _error = null;
      _status = 'Preparing read…';
      _startReadClock();
    });
    final text = _text.text;
    final steering = _steering.text;
    final speaker = _speaker;
    String? completedStatus;
    try {
      final cache = await _cacheDir();
      if (!mounted) return;
      final readRoot = widget.readDirectory == null
          ? Directory('${(await getApplicationSupportDirectory()).path}/reads')
          : await widget.readDirectory!();
      final library = SavedReads(readRoot);
      if (!mounted) return;
      _library = library;
      if (ResidentWorkerClient.requiresRestart) {
        throw StateError(
          'A session could not be safely closed. Restart the app.',
        );
      }
      final adaptiveWait = adaptiveBufferWait(_settings);
      if ((adaptiveWait ?? 0) > 0 && !_adaptiveTrial) {
        throw UnsupportedError(
          'Adaptive software buffering is unavailable in this reader. Turn it off to continue.',
        );
      }
      final load = composeLoadDocument(_settings, cache, speaker: speaker);
      if (speaker == null) (load['load'] as Map).remove('speaker');
      final render = renderOptions(
        saved: _settings,
        steering: steering,
        streamUnit: _streamChoice,
        supportsStreamUnit:
            _schema != null &&
            hasSchemaOption(_schema!, 'render', 'stream_unit'),
      );
      final prebufferMs = effectivePlaybackPrebufferMs(
        _settings,
        trialMs: const int.fromEnvironment('GGTTS_TRIAL_PREBUFFER_MS'),
      );
      final options = <String, Object?>{
        'load_document': load,
        'render_document': render,
        'playback_prebuffer_ms': prebufferMs,
        if (adaptiveWait != null)
          'output_policy': {'adaptive_buffer_ms': adaptiveWait},
      };
      _gate = ReadControlGate();
      _cancellable = _caps?['cancellable'] == true;
      _audioReady = false;
      _paused = false;
      final controlEvents = ReceivePort();
      await Isolate.spawn(
        widget.controlEntry ??
            (_adaptiveTrial
                ? controlWorkerAdaptive
                : (_cancellable
                      ? controlWorker
                      : controlWorkerWithoutCancellation)),
        controlEvents.sendPort,
        onError: controlEvents.sendPort,
        onExit: controlEvents.sendPort,
      );
      final dynamic startup = await controlEvents.first;
      if (startup is! Map) throw StateError('Control worker exited: $startup');
      final initial = startup;
      controlEvents.close();
      if (initial['error'] != null) throw StateError(initial['error']);
      final control = initial['port'] as SendPort;
      if (_adaptiveTrial) {
        final clock = initial['adaptiveClock'];
        if (clock is int && clock != 0) {
          _adaptiveClockId = clock;
        } else if (!widget.allowMissingAdaptiveClockForTesting ||
            widget.controlEntry == null) {
          final cleanup = await controlCommand(control, 'close');
          if (cleanup != null) {
            throw StateError(
              'Adaptive clock is unavailable; control cleanup failed: $cleanup',
            );
          }
          throw UnsupportedError('Adaptive clock is unavailable.');
        }
      }
      _control = control;
      if (mounted) setState(() {});
      final port = ReceivePort();
      Isolate? queueMonitor;
      ReceivePort? queueMonitorExit;
      var monitorShutdownSafe = true;
      var adaptiveOwnershipSafe = !_adaptiveTrial;
      var workerStopped = false;
      Future<bool> stopQueueMonitor() async {
        final monitor = queueMonitor;
        final exited = queueMonitorExit;
        queueMonitor = null;
        queueMonitorExit = null;
        if (monitor == null || exited == null) {
          exited?.close();
          return true;
        }
        return terminateQueueMonitor(
          monitor,
          exited,
          onUnsafe: ResidentWorkerClient.fenceUnsafeMonitor,
        );
      }

      try {
        final request = <String, Object?>{
          'port': port.sendPort,
          'load': load,
          'render': render,
          'options': options,
          'library': library.root.path,
          'text': text,
          'audio': initial['audio'],
          'token': initial['token'],
          'cancellable': _cancellable,
          if (_adaptiveTrial) 'adaptiveClock': initial['adaptiveClock'],
          'queueMonitorManaged': true,
          'playbackPrebufferMs': prebufferMs,
          if (const bool.fromEnvironment('GGTTS_TRIAL_BUFFER_DIAGNOSTICS'))
            'trialBufferDiagnostics': true,
          'boundaryEvents': _adaptiveTrial,
          'adaptiveTrial': _adaptiveTrial,
          if (_adaptiveTrial)
            'adaptiveWaitMs': adaptiveWait ?? widget.adaptiveConfig?['waitMs'],
          'adaptiveReadId': queueReadId,
          'adaptiveUiManaged': _adaptiveTrial,
          'requireBoundaries': _adaptiveTrial,
          if (_diagnostics != null) 'timingPort': port.sendPort,
        };
        if (widget.renderEntry == renderWorker &&
            widget.prepare == null &&
            widget.prepareWithProgress == null) {
          await _resident.send({...request, 'op': 'render'}, port.sendPort);
        } else {
          await Isolate.spawn(
            widget.renderEntry,
            request,
            onError: port.sendPort,
            onExit: port.sendPort,
          );
        }
        if (_cancellable && (_gate.stopRequested || !mounted)) {
          _gate.requestStop();
          await controlCommand(control, 'stop');
        }
        await for (final dynamic message in port) {
          if (message is! Map) {
            throw StateError('Read worker exited unexpectedly: $message');
          }
          if (message['adaptiveFirstHandoffDirect'] == true) {
            final mono = message['monoUs'];
            final start = _readStartMonoUs;
            if (mounted &&
                _adaptiveTrial &&
                !_gate.stopRequested &&
                !_gate.terminal &&
                message['adaptiveReadId'] == _queueReadId &&
                mono is int &&
                start != null &&
                mono >= start &&
                mono <= developer.Timeline.now) {
              setState(() {
                _firstAudioAfter ??= Duration(microseconds: mono - start);
                _readTicker?.cancel();
                _readTicker = null;
              });
            }
            continue;
          }
          if (message['adaptiveMonitorStopping'] is int &&
              message['ack'] is SendPort) {
            final sameRead = message['adaptiveReadId'] == _queueReadId;
            if (sameRead) _adaptiveMonitorClosing = true;
            (message['ack'] as SendPort).send(sameRead);
            continue;
          }
          if (message['adaptiveMonitorExited'] == true &&
              message['adaptiveReadId'] == _queueReadId &&
              !_adaptiveMonitorClosing &&
              !_gate.terminal &&
              !_gate.stopRequested) {
            _adaptiveFailure ??=
                'Adaptive progress monitor exited unexpectedly.';
            final id = _adaptiveTrialId;
            if (id != null) {
              try {
                AdaptiveTrialApi(openGgtts()).stop(id);
              } catch (_) {
                ResidentWorkerClient.fenceUnsafeMonitor();
              }
            }
            controlCommand(control, 'stop').then((error) {
              if (error != null &&
                  mounted &&
                  _queueReadId == queueReadId &&
                  !_gate.terminal) {
                setState(
                  () => _error = '${_adaptiveFailure!}; Stop failed: $error',
                );
              }
            });
            continue;
          }
          if (message['adaptiveSafe'] == true) {
            adaptiveOwnershipSafe = true;
            continue;
          }
          if (message['adaptiveUnsafe'] == true) {
            monitorShutdownSafe = false;
            ResidentWorkerClient.fenceUnsafeMonitor();
            continue;
          }
          if (message['adaptiveFailure'] is String &&
              message['adaptiveReadId'] == _queueReadId &&
              !_gate.terminal &&
              !_gate.stopRequested) {
            final nextFailure = message['adaptiveFailure'] as String;
            final existingFailure = _adaptiveFailure;
            if (existingFailure == null) {
              _adaptiveFailure = nextFailure;
            } else if (!existingFailure.contains(nextFailure)) {
              _adaptiveFailure = '$existingFailure; additionally: $nextFailure';
            }
            final id = _adaptiveTrialId;
            if (id != null) {
              try {
                AdaptiveTrialApi(openGgtts()).stop(id);
              } catch (_) {
                ResidentWorkerClient.fenceUnsafeMonitor();
              }
            }
            controlCommand(control, 'stop').then((error) {
              if (error != null &&
                  mounted &&
                  _queueReadId == queueReadId &&
                  !_gate.terminal) {
                setState(
                  () => _error = '${_adaptiveFailure!}; Stop failed: $error',
                );
              }
            });
            continue;
          }
          if (message['adaptiveDetach'] is int && message['ack'] is SendPort) {
            final sameRead = message['adaptiveReadId'] == _queueReadId;
            if (sameRead && _adaptiveTrialId == message['adaptiveDetach'])
              _adaptiveTrialId = null;
            (message['ack'] as SendPort).send(sameRead);
            continue;
          }
          if (message['adaptiveId'] is int) {
            _adaptiveTrialId = message['adaptiveId'] as int;
            if (_gate.stopRequested || _adaptiveFailure != null) {
              AdaptiveTrialApi(openGgtts()).stop(_adaptiveTrialId!);
            }
            continue;
          }
          if (message['adaptiveClosed'] == true) {
            _adaptiveTrialId = null;
            continue;
          }
          if (message['adaptiveMetrics'] is Map &&
              message['adaptiveReadId'] == _queueReadId &&
              mounted &&
              !_gate.terminal &&
              !_gate.stopRequested) {
            final value = message['adaptiveMetrics'] as Map;
            setState(() {
              _adaptiveRateMillionths = value['rate'] as int?;
              _adaptiveRateStale = value['stale'] == true;
              _adaptivePending = value['pending'] as int?;
            });
            continue;
          }
          if (message['monitorCloseRequested'] is SendPort) {
            monitorShutdownSafe = await stopQueueMonitor();
            (message['monitorCloseRequested'] as SendPort).send(
              monitorShutdownSafe,
            );
            continue;
          }
          if (message['readId'] != null) {
            final value = BufferDiagnostics.tryParse(message['bufferCounters']);
            final sequence = message['sequence'];
            if (mounted &&
                _queueReadId == queueReadId &&
                message['readId'] == queueReadId &&
                sequence is int &&
                sequence > _bufferSnapshotSequence &&
                value != null &&
                !_gate.terminal &&
                !_gate.stopRequested) {
              _bufferSnapshotSequence = sequence;
              if (_bufferSnapshot != value) {
                final rate = message['rate'];
                setState(() {
                  _bufferSnapshot = value;
                  _bufferSnapshotUnavailable = false;
                  if (rate is int && rate > 0) _bufferRate = rate;
                });
                debugPrint(
                  'ggtts-buffer seq=$sequence rate=$_bufferRate entries=${value.entries} releases=${value.releases} gatedFrames=${value.gatedFrames} missingFrames=${value.missingFrames} flags=${value.flags}',
                );
              }
            }
            _queue.receive(message);
            continue;
          }
          if (message.containsKey('finalBufferCounters')) {
            final value = BufferDiagnostics.tryParse(
              message['finalBufferCounters'],
            );
            if (mounted && _queueReadId == queueReadId) {
              final rate = message['bufferRate'];
              setState(() {
                _bufferSnapshot = value;
                _bufferSnapshotUnavailable = value == null;
                if (rate is int && rate > 0) _bufferRate = rate;
              });
              if (value == null) {
                debugPrint('ggtts-buffer final unavailable');
              } else {
                debugPrint(
                  'ggtts-buffer final rate=$_bufferRate entries=${value.entries} releases=${value.releases} gatedFrames=${value.gatedFrames} missingFrames=${value.missingFrames} flags=${value.flags}',
                );
              }
            }
            continue;
          }
          if (message['generationEnded'] == true) {
            if (!_gate.stopRequested) _queue.draining();
            continue;
          }
          final metrics = message['pieceMetrics'];
          if (metrics is List &&
              metrics.length == 2 &&
              metrics[0] is int &&
              metrics[1] is int &&
              (metrics[0] as int) >= 0 &&
              (metrics[1] as int) >= 0 &&
              mounted &&
              !_gate.terminal &&
              !_gate.stopRequested &&
              _deliveryTimings.length < 128) {
            setState(
              () => _deliveryTimings.add(
                DeliveryTiming(
                  metrics[0] as int,
                  metrics[1] as int,
                  spectrum: validateSpectrum(message['spectrum']),
                ),
              ),
            );
            continue;
          }
          if (message['timing'] is String) {
            if (_diagnosticTimings.length < 132) {
              _diagnosticTimings.add(message['timing'] as String);
            }
            continue;
          }
          if (message['loaded'] == true) {
            if (mounted) {
              setState(() {
                _loadedAfter ??= _readClock?.elapsed;
                _modelReused = message['reused'] as bool?;
                final loadUs = message['nativeLoadUs'];
                _nativeLoadDuration = loadUs is int
                    ? Duration(microseconds: loadUs)
                    : null;
                if (!_audioReady && !_gate.stopRequested) {
                  _status = 'Generating first audio…';
                }
              });
            }
            continue;
          }
          if (message['audioReady'] == true) {
            if (mounted) {
              setState(() {
                _audioReady = true;
                if (!_gate.stopRequested) {
                  _status = 'Reading...';
                }
              });
            }
            continue;
          }
          if (message['audioHandedOff'] == true) {
            if (mounted && !_gate.stopRequested && !_adaptiveTrial) {
              setState(() {
                _firstAudioAfter ??= _readClock?.elapsed;
                _readTicker?.cancel();
                _readTicker = null;
              });
            }
            if (!_gate.stopRequested && message['rate'] is int) {
              _queue.audioReady();
              try {
                final monitorExit = ReceivePort();
                queueMonitorExit = monitorExit;
                final monitor = await Isolate.spawn(widget.queueMonitorEntry, {
                  'port': port.sendPort,
                  'audio': initial['audio'],
                  'rate': message['rate'],
                  'readId': queueReadId,
                  if (const bool.fromEnvironment(
                    'GGTTS_TRIAL_BUFFER_DIAGNOSTICS',
                  ))
                    'bufferDiagnostics': true,
                }, onExit: monitorExit.sendPort);
                queueMonitor = monitor;
                if (_gate.stopRequested || !mounted) {
                  monitor.kill(priority: Isolate.beforeNextEvent);
                }
              } catch (_) {
                queueMonitorExit?.close();
                queueMonitorExit = null;
                _queue.monitorFailed();
              }
            }
            continue;
          }
          if (message['stopped'] == true) {
            if (_adaptiveFailure != null) throw StateError(_adaptiveFailure!);
            _queue.stopped();
            workerStopped = true;
            _gate.finish();
            break;
          }
          if (message['error'] != null) {
            _gate.finish();
            throw StateError(message['error']);
          }
          if (message['done'] == true) {
            _gate.finish();
            final token = message['token'] as String;
            if (_gate.stopRequested) {
              await library.discardPending(token);
            } else {
              _pendingToken = token;
            }
            break;
          }
        }
        if (_gate.stopRequested || workerStopped) {
          _queue.stopped();
        } else {
          _queue.draining();
        }
        completedStatus = _gate.stopRequested || workerStopped
            ? 'Read stopped.'
            : 'Audio submitted. Save the read or discard it.';
        if (mounted) setState(() => _status = 'Finishing read...');
      } finally {
        _gate.finish();
        if (queueMonitor != null) {
          monitorShutdownSafe = await stopQueueMonitor() && monitorShutdownSafe;
        }
        _resident.forget(port.sendPort);
        port.close();
        if (!adaptiveOwnershipSafe) {
          monitorShutdownSafe = false;
          ResidentWorkerClient.fenceUnsafeMonitor();
        }
        _control = null;
        _adaptiveClockId = null;
        if (mounted) setState(() {});
        if (!monitorShutdownSafe) {
          if (mounted)
            setState(() {
              _caps = null;
              _schema = null;
            });
          throw StateError(
            'Queue monitor did not stop. Restart the app before another read.',
          );
        }
        final closeError = await controlCommand(control, 'close');
        if (_gate.stopRequested && _pendingToken != null) {
          final token = _pendingToken!;
          _pendingToken = null;
          await library.discardPending(token);
        }
        if (closeError != null) {
          throw StateError(closeError);
        }
        if (completedStatus != null && !_gate.stopRequested && !workerStopped) {
          _queue.completed();
        }
      }
    } catch (error) {
      _queue.failed();
      completedStatus = null;
      if (mounted) {
        setState(() {
          _error = error.toString();
          _status = 'Read failed.';
        });
      }
    } finally {
      _stopReadTicker();
      await _refreshPending();
      if (mounted) {
        setState(() {
          _busy = false;
          if (completedStatus != null) _status = completedStatus;
          _audioReady = false;
          _controlPending = false;
        });
      }
    }
  }

  void _stopRead({bool updateUi = true}) {
    if (!_cancellable || !_gate.requestStop()) return;
    _queue.stopPending();
    final adaptiveId = _adaptiveTrialId;
    final adaptiveClock = _adaptiveClockId;
    if (adaptiveClock != null || adaptiveId != null) {
      try {
        final api = AdaptiveTrialApi(openGgtts());
        if (adaptiveClock != null) {
          api.clockStop(adaptiveClock);
        } else {
          api.stop(adaptiveId!);
        }
      } catch (error) {
        ResidentWorkerClient.fenceUnsafeMonitor();
        if (mounted && updateUi) {
          setState(
            () => _error = 'Adaptive Stop failed: $error. Restart the app.',
          );
        }
      }
    }
    if (mounted && updateUi) setState(() => _status = 'Stopping...');
    final control = _control;
    final originatingGate = _gate;
    final originatingReadId = _queueReadId;
    if (control != null) {
      controlCommand(control, 'stop').then((error) {
        if (error != null &&
            mounted &&
            identical(_gate, originatingGate) &&
            _queueReadId == originatingReadId &&
            !originatingGate.terminal) {
          setState(() => _error = error);
        }
      });
    }
  }

  Future<void> _togglePause() async {
    final control = _control;
    if (control == null ||
        _controlPending ||
        _gate.stopRequested ||
        _gate.terminal) {
      return;
    }
    final originatingGate = _gate;
    final originatingReadId = _queueReadId;
    _queue.pausePending();
    setState(() => _controlPending = true);
    final adaptiveId = _adaptiveTrialId;
    final wasPaused = _paused;
    final adaptiveClock = _adaptiveClockId;
    if (!wasPaused && adaptiveClock != null) {
      try {
        AdaptiveTrialApi(openGgtts()).clockPause(adaptiveClock, true);
      } catch (error) {
        setState(() {
          _controlPending = false;
          _error = error.toString();
        });
        _stopRead();
        return;
      }
    }
    final error = await controlCommand(control, wasPaused ? 'resume' : 'pause');
    if (!mounted ||
        !identical(_gate, originatingGate) ||
        _queueReadId != originatingReadId ||
        (adaptiveId != null && adaptiveId != _adaptiveTrialId) ||
        originatingGate.terminal ||
        originatingGate.stopRequested)
      return;
    setState(() {
      _controlPending = false;
      if (error != null) {
        _queue.paused(_paused);
        _error = error;
      } else if (!_gate.stopRequested) {
        _paused = !_paused;
        _queue.paused(_paused);
        _status = _paused ? 'Paused.' : 'Reading...';
      }
    });
  }

  Future<void> _saveRead() async {
    if (_busy || _pendingToken == null) return;
    _epubGeneration++;
    _pendingScanGeneration++;
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      final published = await _library!.publish(_pendingToken!);
      if (_diagnostics != null) _diagnosticSaved = published;
      if (mounted) {
        setState(() {
          _pendingToken = null;
          _status = 'Read saved.';
        });
      }
    } catch (error) {
      if (mounted) setState(() => _error = error.toString());
    } finally {
      await _refreshPending();
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _discardRead() async {
    if (_busy || _pendingToken == null) return;
    _epubGeneration++;
    _pendingScanGeneration++;
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      await _library!.discardPending(_pendingToken!);
      if (mounted) {
        setState(() {
          _pendingToken = null;
          _status = 'Read discarded.';
        });
      }
    } catch (error) {
      if (mounted) setState(() => _error = error.toString());
    } finally {
      await _refreshPending();
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<Directory> _readRoot() async => widget.readDirectory == null
      ? Directory('${(await getApplicationSupportDirectory()).path}/reads')
      : await widget.readDirectory!();

  Future<void> _refreshPending({bool reconcileCurrent = false}) async {
    final generation = ++_pendingScanGeneration;
    final tokenAtStart = _pendingToken;
    try {
      final library = SavedReads(await _readRoot());
      final pending =
          await (widget.pendingScan?.call(library) ??
              library.completedPending());
      if (!mounted || generation != _pendingScanGeneration) return;
      setState(() {
        _pendingCount = pending.length;
        _pendingError = null;
        if (reconcileCurrent &&
            _pendingToken == tokenAtStart &&
            _pendingToken != null &&
            !pending.any((read) => read.token == _pendingToken)) {
          _pendingToken = null;
        }
      });
    } catch (error) {
      if (mounted && generation == _pendingScanGeneration) {
        setState(() {
          _pendingCount = null;
          _pendingError = 'Could not check unsaved reads: $error';
        });
      }
    }
  }

  Future<void> _openReads() async {
    _epubGeneration++;
    _pendingScanGeneration++;
    try {
      final library = SavedReads(await _readRoot());
      if (mounted) {
        await Navigator.of(context).push(
          MaterialPageRoute(builder: (_) => SavedReadsPage(library: library)),
        );
        await _refreshPending(reconcileCurrent: true);
      }
    } catch (error) {
      if (mounted) setState(() => _error = error.toString());
    }
  }

  // A change solely to this reader-owned output option does not affect the
  // native model configuration. Compare everything else conservatively.
  String _settingsWithoutAdaptiveWait(Map<String, Object?> document) {
    final copy = Map<String, Object?>.from(document);
    if (copy['load'] is Map && (copy['load'] as Map).isEmpty) {
      copy.remove('load');
    }
    final output = copy['output'];
    if (output is Map) {
      final remaining = Map<String, Object?>.from(output)
        ..remove('adaptive_buffer_ms');
      if (remaining.isEmpty) {
        copy.remove('output');
      } else {
        copy['output'] = remaining;
      }
    }
    return jsonEncode(copy);
  }

  Future<void> _openSettings() async {
    _epubGeneration++;
    try {
      final store = await widget.openSettingsStore();
      if (!mounted) return;
      final changed = await Navigator.of(context).push<bool>(
        MaterialPageRoute(
          builder: (_) => SettingsPage(
            store: store,
            devices:
                (_caps?['devices'] as List?)?.whereType<String>().toList() ??
                [],
          ),
        ),
      );
      if (changed == true && mounted) {
        final updated = await store.load();
        if (!mounted) return;
        if (_caps != null &&
            _schema != null &&
            _settingsWithoutAdaptiveWait(updated) ==
                _settingsWithoutAdaptiveWait(_settings)) {
          setState(() => _settings = updated);
          return;
        }
        setState(() {
          _busy = true;
          _caps = null;
          _schema = null;
          _status = 'Prepare the model with the new settings.';
        });
        try {
          await _resident.invalidate();
        } finally {
          if (mounted) setState(() => _busy = false);
        }
        if (mounted) await _prepare(offline: true);
      }
    } catch (error) {
      if (mounted) setState(() => _error = error.toString());
    }
  }

  @override
  void dispose() {
    _diagnostics?.close();
    _diagnosticPlayer?.dispose();
    _sharedInbox?.close();
    _cancelEpubImport(updateUi: false);
    _stopPreparation(updateUi: false);
    _stopRead(updateUi: false);
    _queue.dispose();
    unawaited(
      _resident.close().catchError((Object error) {
        debugPrint('ggtts-read: model cleanup failed: $error');
      }),
    );
    _readTicker?.cancel();
    _text.dispose();
    _steering.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final names =
        (_caps?['speaker_names'] as List?)?.whereType<String>().toList() ??
        <String>[];
    final speakerAvailable =
        _schema != null &&
        hasSchemaOption(_schema!, 'load', 'speaker') &&
        names.isNotEmpty;
    final steeringAvailable =
        _schema != null &&
        hasSchemaOption(_schema!, 'render', 'steer') &&
        _caps?['steering'] == true;
    final page = Scaffold(
      appBar: AppBar(
        title: const Text('ggtts'),
        actions: [
          if (Platform.isWindows ||
              Platform.isAndroid ||
              widget.androidEpubImport != null)
            IconButton(
              tooltip: 'Open EPUB',
              onPressed: _busy ? null : _openEpub,
              icon: const Icon(Icons.book_outlined),
            ),
          IconButton(
            tooltip: 'Listening sessions',
            onPressed: _busy
                ? null
                : () => Navigator.of(context).push(
                    MaterialPageRoute(builder: (_) => const ListeningPage()),
                  ),
            icon: const Icon(Icons.headphones),
          ),
          IconButton(
            tooltip: 'Saved reads',
            onPressed: _busy ? null : _openReads,
            icon: const Icon(Icons.library_music),
          ),
          IconButton(
            tooltip: 'Licences',
            onPressed: () => Navigator.of(context)
                .push(MaterialPageRoute(builder: (_) => const LicencePage())),
            icon: const Icon(Icons.info_outline),
          ),
          IconButton(
            tooltip: 'Settings',
            onPressed: _busy || _savingStreamChoice ? null : _openSettings,
            icon: const Icon(Icons.settings),
          ),
        ],
      ),
      body: SingleChildScrollView(
        child: Padding(
          padding: const EdgeInsets.all(16),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Text('Model', style: Theme.of(context).textTheme.titleMedium),
              Text(
                _preparing
                    ? 'Preparing…'
                    : _caps == null
                    ? 'Not prepared. Prepare once; later reads reuse the files.'
                    : names.isEmpty
                    ? 'Ready.'
                    : 'Ready · ${names.length} '
                          '${names.length == 1 ? 'voice' : 'voices'}.',
                key: const Key('model_state'),
              ),
              const SizedBox(height: 8),
              if (_modelLocation != null) SelectableText(_modelLocation!),
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: [
                  if (_missingCachedModel)
                    OutlinedButton(
                      onPressed: _busy || _savingStreamChoice
                          ? null
                          : _openSettings,
                      child: const Text('Use existing model files'),
                    ),
                  if (_missingCachedModel)
                    FilledButton(
                      onPressed: _busy ? null : () => _prepare(offline: false),
                      child: const Text('Download missing model files'),
                    )
                  else if (_caps == null && !_preparing)
                    FilledButton(
                      onPressed: _busy ? null : () => _prepare(offline: true),
                      child: const Text('Retry preparation'),
                    ),
                  if (_preparing)
                    TextButton(
                      onPressed: _prepareStopped ? null : _stopPreparation,
                      child: const Text('Stop preparation'),
                    ),
                ],
              ),
              const Divider(height: 32),
              if (_importedBook != null)
                Text('Book: ${_importedBook!.chapterTitles.length} chapters'),
              TextField(
                key: const Key('text'),
                controller: _text,
                minLines: 4,
                maxLines: 12,
                keyboardType: TextInputType.multiline,
                enabled: !_busy,
                onChanged: (_) => setState(() {
                  _importedBook = null;
                }),
                decoration: const InputDecoration(
                  labelText: 'Text',
                  alignLabelWithHint: true,
                  border: OutlineInputBorder(),
                ),
              ),
              Row(
                children: [
                  Expanded(
                    child: Text(
                      '${_text.text.runes.length} '
                      '${_text.text.runes.length == 1 ? 'character' : 'characters'}',
                      key: const Key('char_count'),
                      style: Theme.of(context).textTheme.bodySmall,
                    ),
                  ),
                  TextButton(
                    onPressed: _busy ? null : _pasteText,
                    child: const Text('Paste'),
                  ),
                  TextButton(
                    onPressed: _busy || _text.text.isEmpty ? null : _clearText,
                    child: const Text('Clear'),
                  ),
                ],
              ),
              if (_sharedPending != null) ...[
                Text(
                  'Shared text: ${String.fromCharCodes(_sharedPending!.runes.take(120))}${_sharedPending!.runes.length > 120 ? "..." : ""}',
                  key: const Key('shared_text_preview'),
                ),
                Row(
                  children: [
                    TextButton(
                      onPressed: _busy
                          ? null
                          : () => _finishSharedText(use: true),
                      child: const Text('Use shared text'),
                    ),
                    TextButton(
                      onPressed: _busy
                          ? null
                          : () => _finishSharedText(use: false),
                      child: const Text('Discard shared text'),
                    ),
                  ],
                ),
              ],
              const SizedBox(height: 8),
              DropdownButtonFormField<String>(
                key: const Key('voice'),
                initialValue: speakerAvailable ? (_speaker ?? '') : null,
                decoration: const InputDecoration(labelText: 'Voice'),
                items:
                    [
                          '',
                          ...names,
                          if (_speaker != null && !names.contains(_speaker))
                            _speaker!,
                        ]
                        .map(
                          (name) => DropdownMenuItem(
                            value: name,
                            child: Text(name.isEmpty ? 'Model default' : name),
                          ),
                        )
                        .toList(),
                onChanged: !_busy && speakerAvailable
                    ? (value) => setState(
                        () => _speaker = value == null || value.isEmpty
                            ? null
                            : value,
                      )
                    : null,
              ),
              TextField(
                key: const Key('steering'),
                controller: _steering,
                enabled: !_busy && steeringAvailable,
                decoration: const InputDecoration(
                  labelText: 'Steering file or URL',
                  helperText: 'Optional; local file or cached URL',
                ),
              ),
              const Text('Audio streaming mode'),
              DropdownButton<String>(
                key: const Key('stream_unit'),
                value: _streamSelected,
                isExpanded: true,
                items: [
                  const DropdownMenuItem(
                    value: 'chunk',
                    child: Text('Complete chunks'),
                  ),
                  DropdownMenuItem(
                    value: 'frame',
                    enabled: supportsFrameStreaming(_schema, _caps),
                    child: const Text('First chunk by frame'),
                  ),
                  DropdownMenuItem(
                    value: 'frame_all',
                    enabled: supportsAllFrameStreaming(_schema, _caps),
                    child: const Text('All chunks by frame'),
                  ),
                  if (!const [
                    'chunk',
                    'frame',
                    'frame_all',
                  ].contains(_streamSelected))
                    DropdownMenuItem(
                      value: _streamSelected,
                      enabled: false,
                      child: Text('Unavailable: $_streamSelected'),
                    ),
                ],
                onChanged: !_busy && !_savingStreamChoice && _caps != null
                    ? (value) {
                        if (value != null) _chooseStreamUnit(value);
                      }
                    : null,
              ),
              const Text(
                'Frame audio is provisional until its chunk completes; streamed chunks are not trimmed or redrawn. All-chunk streaming requires raw output and may sound different.',
              ),
              if (_caps != null &&
                  ((_streamSelected == 'frame' &&
                          !supportsFrameStreaming(_schema, _caps)) ||
                      (_streamSelected == 'frame_all' &&
                          !supportsAllFrameStreaming(_schema, _caps))))
                const Text(
                  'Selected streaming mode is unavailable for this model. Choose another mode to continue.',
                ),
              const SizedBox(height: 16),
              Wrap(
                spacing: 8,
                runSpacing: 8,
                crossAxisAlignment: WrapCrossAlignment.center,
                children: [
                  FilledButton(
                    onPressed:
                        !_busy &&
                            !_savingStreamChoice &&
                            _caps != null &&
                            _text.text.trim().isNotEmpty
                        ? _speak
                        : null,
                    child: const Text('Speak'),
                  ),
                  if (_busy && _control != null) ...[
                    if (_cancellable)
                      TextButton(
                        onPressed: _gate.stopRequested || _gate.terminal
                            ? null
                            : () => _stopRead(),
                        child: const Text('Stop'),
                      ),
                    TextButton(
                      onPressed:
                          _audioReady &&
                              !_controlPending &&
                              !_gate.stopRequested &&
                              !_gate.terminal
                          ? _togglePause
                          : null,
                      child: Text(_paused ? 'Resume' : 'Pause'),
                    ),
                    if (!_cancellable)
                      const Text('Stop is unavailable for this engine.'),
                  ],
                ],
              ),
              AnimatedBuilder(
                animation: _queue,
                builder: (context, _) => _queue.visible
                    ? SoftwareQueueStatus(value: _queue.display)
                    : const SizedBox.shrink(),
              ),
              if (_bufferSnapshot != null)
                Text(
                  '${_bufferSnapshot!.label}${_bufferRate == null ? '' : ' Sample rate: $_bufferRate Hz.'}',
                ),
              if (_bufferSnapshotUnavailable)
                const Text('Final software callback counters unavailable.'),
              PlaybackTimeline(deliveries: _deliveryTimings),
              if (_readTimingText() != null)
                Padding(
                  padding: const EdgeInsets.only(top: 8),
                  child: Text(
                    _readTimingText()!,
                    key: const Key('read_timing'),
                  ),
                ),
              if (_pendingCount != null && _pendingCount! > 0)
                TextButton(
                  onPressed: _busy ? null : _openReads,
                  child: Text(
                    '$_pendingCount unsaved read${_pendingCount == 1 ? '' : 's'} on this device — manage',
                  ),
                ),
              if (_pendingToken != null) ...[
                FilledButton(
                  onPressed: _busy ? null : _saveRead,
                  child: const Text('Save read'),
                ),
                TextButton(
                  onPressed: _busy ? null : _discardRead,
                  child: const Text('Discard read'),
                ),
              ],
              if (_epubImporting &&
                  (Platform.isAndroid || widget.androidEpubImport != null))
                TextButton(
                  onPressed: () => _cancelEpubImport(),
                  child: const Text('Stop EPUB import'),
                ),
              if (_busy) const LinearProgressIndicator(),
              Text(_status, key: const Key('status')),
              if (_adaptiveTrial)
                Text(
                  'Adaptive software buffering; maximum gate wait ${(_settings['output'] is Map ? (_settings['output'] as Map)['adaptive_buffer_ms'] : null) ?? widget.adaptiveConfig?['waitMs'] ?? 'unknown'} ms when audio is available; paused time and pending downstream output are excluded. Estimated delivered audio per active-render second (includes prefill and planned gaps) '
                  '${adaptiveRateLabel(_adaptiveRateMillionths, _adaptiveRateStale)}; '
                  'queued frames ${_adaptivePending ?? 'unknown'}. Software progress is not audible playback.',
                ),
              if (_pendingError != null)
                Text(
                  _pendingError!,
                  key: const Key('pending_error'),
                  style: TextStyle(color: Theme.of(context).colorScheme.error),
                ),
              if (_error != null)
                Text(
                  _error!,
                  key: const Key('error'),
                  style: TextStyle(color: Theme.of(context).colorScheme.error),
                ),
            ],
          ),
        ),
      ),
    );
    return const bool.fromEnvironment('GGTTS_DIAGNOSTICS') &&
            (Platform.isLinux || Platform.isWindows)
        ? RepaintBoundary(key: _diagnosticBoundary, child: page)
        : page;
  }
}

class LicencePage extends StatelessWidget {
  const LicencePage({super.key});
  @override
  Widget build(BuildContext context) => Scaffold(
    appBar: AppBar(title: const Text('Licences')),
    body: const Padding(
      padding: EdgeInsets.all(16),
      child: Text(
        'Model and voice licence details are not available from this engine. Consult the source of each model or voice.',
      ),
    ),
  );
}
