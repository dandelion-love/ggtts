// A thin read-aloud screen over the shared ggtts options-document ABI.
import 'dart:async';
import 'dart:convert';
import 'dart:developer' as developer;
import 'dart:io';
import 'dart:isolate';
import 'dart:math';
import 'dart:developer' show Timeline;
import 'dart:ui' as ui;

import 'package:material_ui/material_ui.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter/foundation.dart' show kDebugMode;
import 'package:audioplayers/audioplayers.dart';
import 'package:file_selector/file_selector.dart';

import 'adaptive_buffer_status.dart';
import 'adaptive_trial.dart';
import 'adaptive_trial_logic.dart';
import 'adaptive_trial_output.dart';
import 'first_audio.dart';
import 'playback_session.dart';
import 'buffer_diagnostics.dart';
import 'playback_timeline.dart';
import 'read_progress.dart';
import 'app_strings.dart';
import 'app_update.dart';
import 'voice_references.dart';
import 'narrators.dart';
import 'pinned_voices.dart';
import 'voice_reference_store.dart';
import 'read_timing.dart';
import 'read_timing_view.dart';
import 'queue_controller.dart';
import 'replay.dart';
import 'completed_read_player.dart';
import 'queue_monitor.dart';
import 'queue_status.dart';
import 'queue_shutdown.dart';
import 'diagnostics_server.dart';
import 'diagnostic_shared_storage.dart';
import 'diagnostic_steering.dart';
import 'device_profile.dart';
import 'device_room.dart';
import 'download_progress.dart';
import 'model_download_notice.dart';
import 'read_playback_notice.dart';
import 'render_queue.dart';
import 'android_shared_model_storage.dart';
import 'android_manual_model_storage.dart';
import 'android_model_binding.dart';
import 'model_catalog.dart';
import 'model_labels.dart';
import 'model_onboarding_card.dart';
import 'model_update.dart';
import 'licence_page.dart';
import 'shared_model_binding.dart';
import 'shared_model_install.dart';
import 'shared_model_inventory.dart';
import 'retired_decoder_cleanup.dart';
import 'verified_model_transfer.dart';

import 'package:path_provider/path_provider.dart';

import 'app_title.dart';
import 'ggtts.dart';
import 'chunk_evidence_index.dart';
import 'evidence_text_alignment.dart';
import 'reading_follower.dart';
import 'chapter_audio.dart';
import 'chapter_picker.dart';
import 'book_chapter_view.dart';
import 'resident_model.dart';
import 'shared_engine_session.dart';
import 'audio_drain.dart';
import 'read_language.dart';
import 'read_language_view.dart';
import 'read_options.dart';
import 'read_control_gate.dart';
import 'read_worker_outcome.dart';
import 'read_cleanup.dart';
import 'read_timings.dart';
import 'benchmark.dart';
import 'live_benchmark.dart';
import 'live_benchmark_view.dart';
import 'live_read_feeder.dart';
import 'live_seek.dart';
import 'pcm_queue.dart';
import 'settings_page.dart';
import 'shared_text.dart';
import 'shared_text_offer.dart';
import 'settings_store.dart';
import 'display_language.dart';
import 'reader_ui_preferences.dart';
import 'l10n/app_localizations.dart';
import 'saved_reads.dart';
import 'saved_reads_page.dart';
import 'listening_page.dart';
import 'epub_import.dart';
import 'offline_book_export.dart';
import 'android_book_export.dart';
import 'output_timing.dart';
import 'android_epub_import.dart';
import 'system_engine.dart';
import 'android_epub_inspection.dart'
    show AndroidEpubInspection, EpubTokenCleanupException;

void main() => runApp(const ReadApp());

class ReadApp extends StatefulWidget {
  const ReadApp({
    super.key,
    this.openDisplaySettings = displaySettingsStore,
    this.home = const ReadPage(),
  });

  final Future<SettingsStore> Function() openDisplaySettings;
  final Widget home;

  @override
  State<ReadApp> createState() => _ReadAppState();
}

class _ReadAppState extends State<ReadApp> {
  DisplayLanguage _language = DisplayLanguage.english;
  bool _languageReady = false;

  @override
  void initState() {
    super.initState();
    unawaited(_loadDisplayLanguage());
  }

  late final _ui = ReaderUiPreferences(widget.openDisplaySettings);

  Future<void> _loadDisplayLanguage() async {
    var language = DisplayLanguage.english;
    try {
      final settings = await _ui.load();
      language = DisplayLanguage.fromStored(settings['display_language']);
    } catch (_) {
      // The reader stays in English if its separate UI preference is unreadable.
    }
    if (mounted) {
      setState(() {
        _language = language;
        _languageReady = true;
      });
    }
  }

  Future<void> _saveDisplayLanguage(DisplayLanguage language) async {
    if (!_languageReady || language == _language) return;
    // The reader keeps its own choices in the same document (#1388).
    await _ui.update({'display_language': language.tag});
    if (mounted) setState(() => _language = language);
  }

  @override
  Widget build(BuildContext context) => MaterialApp(
    onGenerateTitle: (context) => appStrings(context).appTitle,
    locale: _language.locale,
    localizationsDelegates: [
      AppLocalizations.delegate,
      ...GlobalMaterialLocalizations.delegates,
    ],
    supportedLocales: DisplayLanguage.values.map((language) => language.locale),
    theme: ThemeData(colorSchemeSeed: Colors.teal, useMaterial3: true),
    darkTheme: ThemeData(
      colorSchemeSeed: Colors.teal,
      brightness: Brightness.dark,
      useMaterial3: true,
    ),
    themeMode: ThemeMode.system,
    builder: (_, child) => DisplayLanguageScope(
      selected: _language,
      ready: _languageReady,
      save: _saveDisplayLanguage,
      ui: _ui,
      child: child!,
    ),
    home: widget.home,
  );
}

/// Kept as the offline default for callers and tests; downloads require an explicit preparation action.
Map<String, Object?> loadDocument(String cacheDir) => loadOptions(cacheDir);

Future<Directory> readAppSupportDirectory() async {
  if (const bool.fromEnvironment('GGTTS_DIAGNOSTICS')) {
    final path = Platform.environment['GGTTS_DIAGNOSTICS_DATA_DIR'];
    if (path != null && path.isNotEmpty) return Directory(path);
  }
  return getApplicationSupportDirectory();
}

/// The voices the reader pinned (#1308), beside the saved settings.
Future<PinnedVoiceStore> pinnedVoiceStore() async => FilePinnedVoiceStore(
  File('${(await readAppSupportDirectory()).path}/pinned_voices.json'),
);

Future<SettingsStore> settingsStore() async => SettingsStore(
  File('${(await readAppSupportDirectory()).path}/options.json'),
  engines: _libraryEngines(),
);

/// The engines the library registers, from its options schema. Null when the
/// library cannot be opened here; the engine then checks the name itself.
List<String>? _libraryEngines() {
  try {
    return engineChoices(Ggtts(openGgtts()).optionsSchema());
  } on Object {
    return null;
  }
}

/// The model engines the settings page offers, from the same schema.
List<String> _libraryModelEngines() {
  try {
    return modelEnginesOf(Ggtts(openGgtts()).optionsSchema());
  } on Object {
    return const [];
  }
}

Future<SettingsStore> displaySettingsStore() async => SettingsStore(
  File('${(await readAppSupportDirectory()).path}/reader-ui.json'),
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
void controlWorkerSilent(SendPort parent) =>
    _controlWorker(parent, true, silent: true);
void controlWorkerSilentWithoutCancellation(SendPort parent) =>
    _controlWorker(parent, false, silent: true);
void controlWorkerAdaptive(SendPort parent) =>
    _controlWorker(parent, true, adaptive: true);

void _controlWorker(
  SendPort parent,
  bool cancellable, {
  bool adaptive = false,
  bool silent = false,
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
    if (!silent) {
      audio = PlaybackSession.reserve();
      if (audio == null) throw StateError('Audio output is already in use.');
    }
    parent.send({
      'port': commands.sendPort,
      'audio': ?audio?.id,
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
  var stopConfirmed = false;
  final clockId = clock;
  final clockApi = adaptiveApi;
  commands.listen((dynamic message) {
    final command = message as Map;
    final reply = command['reply'] as SendPort;
    try {
      switch (command['op']) {
        case 'pause':
          if (clockId != null) clockApi!.clockPause(clockId, true);
          if (session?.pause() != 0) {
            if (clockId != null) clockApi!.clockPause(clockId, false);
            throw StateError('Could not pause audio.');
          }
        case 'resume':
          if (session?.resume() != 0) {
            throw StateError('Could not resume audio.');
          }
          if (clockId != null) clockApi!.clockPause(clockId, false);
        case 'confirmStop':
          // This command queues behind Stop, including the audio stop that
          // follows the native cancellation signal.
          reply.send(stopConfirmed);
          return;
        case 'stop':
          stopConfirmed = false;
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
          final stopResult = session?.stop() ?? 0;
          if (cancelError != null) throw cancelError;
          stopConfirmed =
              session == null || confirmOutputStop(session, stopResult);
        case 'close':
          Object? cleanupError;
          try {
            if (session != null &&
                session.state() != -1 &&
                session.release() != 0) {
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

Future<bool> _confirmStop(SendPort control) async {
  final reply = ReceivePort();
  try {
    control.send({'op': 'confirmStop', 'reply': reply.sendPort});
    return await reply.first.timeout(const Duration(seconds: 1)) == true;
  } finally {
    reply.close();
  }
}

Future<bool> _silentStopRequested(SendPort port) async {
  final answer = ReceivePort();
  try {
    port.send({'silentStopCheck': answer.sendPort});
    return await answer.first.timeout(
          const Duration(seconds: 4),
          onTimeout: () => false,
        ) ==
        true;
  } finally {
    answer.close();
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
  final silent = request['silent'] == true;
  final adaptive = !silent && request['adaptiveTrial'] == true;
  final captureReadTiming = !silent && request['captureReadTiming'] == true;
  late ReadPlayback audio;
  var audioAttached = false;
  var audioReady = false;
  int? sampleRate;
  var adaptiveFollowStart = 0;
  PcmQueue? queue;
  OutputTimingRecorder? outputTiming;
  PendingRead? pending;
  // Moves inside the read (#1396): null where the output cannot hand over.
  LiveFeederClient? feeder;
  var outputTaken = false;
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
  int? streamStartUs;
  int? embeddedHoldAfterMs;
  var deliveredPieces = 0;
  var capturedAudioUs = 0;
  var planReceived = false;
  final observeEvidence = request['observeEvidence'] == true;
  final followEvidence = request['followEvidence'] == true;
  final evidenceIndex = observeEvidence
      ? ChunkEvidenceIndex(request['text'] as String)
      : null;
  final timings = ReadTimings(
    onPiece: (wait, audio) {
      port.send({
        'pieceMetrics': [wait, audio],
        'embeddedHoldAfterMs': ?embeddedHoldAfterMs,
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

  // See [readEndedShortNotice].
  String? endNotice;
  // A stop's cause is the outcome, when it has one (#1397). After a move the
  // feeder stops the output when it fails or the output sticks; the read then
  // ends with the feeder's reason, not as a Stop. Any stop asks: the worker
  // may see the output stopped before its own push is refused, such as right
  // after a move or after the last piece. Then the output itself is asked: a
  // call or another app's audio leaves Android's output interrupted, and its
  // state names the cause (AC11).
  Future<void> Function() stopCauseIsTheOutcome(Future<void> Function() read) =>
      () async {
        try {
          await read();
        } on Exception catch (error) {
          final stopped =
              error is ReadStopped ||
              error is ResidentStopped ||
              (error is GgttsException && error.code == -5);
          if (stopped && feeder != null) {
            final failure = await feeder!.failureAfterMove(
              wait: const Duration(milliseconds: 200),
            );
            if (failure != null) throw LivePlaybackFailed(failure);
          }
          // The engine's cancel is the user's Stop, which wins over an
          // interruption it meets (#1342); only a stop the output made
          // itself asks it for a cause.
          if (stopped && audioAttached && error is! GgttsException) {
            Object? cause;
            try {
              audio.state();
            } catch (interruption) {
              cause = interruption;
            }
            if (cause != null) throw cause;
          }
          rethrow;
        }
      };

  await runReadOutcome(
    generate: stopCauseIsTheOutcome(() async {
      if (!silent) {
        final fixedPrebuffer =
            request['playbackPrebufferMs'] ?? request['trialPrebufferMs'] ?? 0;
        if (adaptive && fixedPrebuffer != 0) {
          throw UnsupportedError(
            'Adaptive buffering cannot be combined with fixed playback prebuffer.',
          );
        }
        audio = (attachAudio ?? PlaybackSession.attach)(
          request['audio'] as int,
        );
        audioAttached = true;
        final output = audio;
        if (captureReadTiming &&
            !adaptive &&
            output is PlaybackOutputTimingSource) {
          final source = output as PlaybackOutputTimingSource;
          if (source.supportsOutputTiming) {
            outputTiming = OutputTimingRecorder(source.outputTiming);
          }
        }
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
        if (adaptive) {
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
      }
      pending = await SavedReads(Directory(request['library'] as String)).begin(
        text: request['text'] as String,
        options: Map<String, Object?>.from(request['options'] as Map),
      );
      if (!silent &&
          !adaptive &&
          trialPrebufferMs == 0 &&
          !trialBufferDiagnostics &&
          liveFeedOutput(audio) != null) {
        try {
          feeder = await LiveFeederClient.spawn(
            audio: request['audio'] as int,
            path: pending!.audioPath,
            attach: attachAudio,
            // Tests shorten the feeder's 30 s stall wait.
            stallAfter: request['feederStallMs'] is int
                ? Duration(milliseconds: request['feederStallMs'] as int)
                : null,
          );
          port.send({'liveFeeder': feeder!.commands});
        } catch (_) {
          // Moving is an addition: without a feeder the read plays as before.
          feeder = null;
        }
      }
      final cancellable = request['cancellable'] == true;
      var nativeLoadAttempted = false;
      int? nativeLoadUs;
      var adaptiveClockRunning = false;
      Object? renderFailure;
      StackTrace? renderFailureStack;
      try {
        final pieceTiming = Stopwatch()..start();
        var pieceIndex = 0;
        final renderDocument = await narratedRender(request, pending!);
        await session.render(
          Map<String, Object?>.from(request['load'] as Map),
          request['text'] as String,
          renderDocument,
          (piece) {
            if (const bool.fromEnvironment('GGTTS_TRACE_PIECE_TIMING')) {
              port.send({
                'pieceTiming': {
                  'index': pieceIndex++,
                  'elapsed_us': pieceTiming.elapsedMicroseconds,
                  'frames': piece.samples.length,
                  'rate': piece.rate,
                },
              });
            }
            if (silent) {
              timings.capture(
                samples: piece.samples.length,
                rate: piece.rate,
                save: () => pending!.append(piece),
              );
              embeddedHoldAfterMs = null;
              deliveredPieces++;
              capturedAudioUs += piece.samples.length * 1000000 ~/ piece.rate;
              port.send({'renderPieces': deliveredPieces});
              return true;
            }
            adaptiveProducer?.beginPiece(piece);
            final deferEmpty =
                adaptive && adaptiveProducer == null && piece.samples.isEmpty;
            try {
              void deliver() => timings.piece(
                samples: piece.samples.length,
                rate: piece.rate,
                setup: () {
                  if (deferEmpty) return;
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
                        // Stamped at the accepted push, not when the UI
                        // isolate receives the message.
                        final monoUs = Timeline.now;
                        timings.firstAudio();
                        port.send({
                          'audioHandedOff': true,
                          'rate': piece.rate,
                          'monoUs': monoUs,
                        });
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
                save: () {
                  if (!deferEmpty) pending!.append(piece);
                },
                handoff: () {
                  if (deferEmpty) return;
                  // Saved above, so the feeder finds its frames on file.
                  feeder?.piece(piece.samples);
                  if (adaptiveProducer != null) {
                    adaptiveProducer!.pushPiece(piece);
                  } else if (!outputTaken) {
                    try {
                      queue!.add(piece.samples);
                    } on OutputTaken {
                      // A move: the feeder plays from here on (#1396).
                      outputTaken = true;
                    }
                  } else {
                    // The feeder plays, but the read still ends with its
                    // output: a stop, a failure, or an interruption, which
                    // throws.
                    final state = audio.state();
                    if (state == 3 || state < 0) throw ReadStopped();
                  }
                },
              );
              final recorder = outputTiming;
              if (recorder == null) {
                deliver();
              } else {
                recorder.piece(piece.rate, piece.samples.length, deliver);
              }
            } finally {
              embeddedHoldAfterMs = null;
              deliveredPieces++;
            }
            return true;
          },
          onProgress: (kind, indexOrCount, value, rate) {
            if (kind == 0) {
              // Only the first complete plan can describe this read. A
              // subsequent window invalidates its denominator and estimate.
              final valid =
                  !planReceived &&
                  deliveredPieces == 0 &&
                  indexOrCount > 0 &&
                  rate == 0;
              port.send({
                'readPlan': valid ? indexOrCount : null,
                if (valid && streamStartUs != null)
                  'streamStartUs': streamStartUs,
                if (valid &&
                    streamStartUs != null &&
                    value > 0 &&
                    value <= 0x7fffffff)
                  'generationEndMs':
                      (Timeline.now - streamStartUs!) ~/ 1000 + value,
              });
              planReceived = true;
              embeddedHoldAfterMs = null;
            } else if (kind == 1) {
              embeddedHoldAfterMs =
                  indexOrCount == deliveredPieces &&
                      rate > 0 &&
                      value >= 0 &&
                      value <= 0x7fffffff
                  ? (value * 1000 / rate).round()
                  : null;
            }
          },
          onTiming: captureReadTiming
              ? (line) {
                  void emit(String event) =>
                      port.send({'readTimingEvent': event});
                  final recorder = outputTiming;
                  if (recorder == null) {
                    emit(line);
                  } else {
                    recorder.nativeEvent(line, emit);
                  }
                }
              : null,
          onTimingUnavailable: captureReadTiming
              ? (reason) => port.send({'timingUnavailable': reason})
              : null,
          cancellationToken: cancellable ? request['token'] as int : null,
          adaptivePlanningClock:
              adaptive && request['adaptivePlanningOpening'] is int
              ? request['adaptiveClock'] as int
              : null,
          adaptiveOpeningCeiling: adaptive
              ? request['adaptivePlanningOpening'] as int?
              : null,
          onEvidence: evidenceIndex == null && !followEvidence
              ? null
              : (piece) {
                  // Diagnostic evidence must not alter audio delivery on a mismatch.
                  try {
                    evidenceIndex?.add(
                      chunk: piece.chunk,
                      text: piece.text,
                      start: piece.start,
                      speechEnd: piece.speechEnd,
                      end: piece.start + piece.pcm.samples.length,
                      rate: piece.pcm.rate,
                    );
                    if (followEvidence) {
                      port.send({
                        'followChunk': {
                          'chunk': piece.chunk,
                          'text': piece.text,
                          'start': piece.start,
                          'speechEnd': piece.speechEnd,
                          'end': piece.start + piece.pcm.samples.length,
                          'rate': piece.pcm.rate,
                        },
                      });
                    }
                  } catch (_) {
                    // A bad index is diagnostic only and must not interrupt PCM.
                    evidenceIndex?.invalidate();
                    if (followEvidence) port.send({'followInvalid': true});
                  }
                },
          onBoundary: !silent && request['boundaryEvents'] == true
              ? (boundary) {
                  adaptiveProducer?.boundary(boundary);
                  if (adaptive && (followEvidence || evidenceIndex != null)) {
                    final speechEnd = boundary.speechEnd;
                    if (speechEnd == null || sampleRate == null) {
                      evidenceIndex?.invalidate();
                      if (followEvidence) port.send({'followInvalid': true});
                    } else {
                      try {
                        evidenceIndex?.add(
                          chunk: boundary.chunk,
                          text: boundary.text,
                          start: adaptiveFollowStart,
                          speechEnd: speechEnd,
                          end: boundary.end,
                          rate: sampleRate!,
                        );
                      } catch (_) {
                        evidenceIndex?.invalidate();
                      }
                      if (followEvidence) {
                        port.send({
                          'followChunk': {
                            'chunk': boundary.chunk,
                            'text': boundary.text,
                            'start': adaptiveFollowStart,
                            'speechEnd': speechEnd,
                            'end': boundary.end,
                            'rate': sampleRate,
                          },
                        });
                      }
                      adaptiveFollowStart = boundary.end;
                    }
                  }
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
          onBoundaryEventEntry: adaptive
              ? (frames, rate) {
                  final clock = request['adaptiveClock'] as int;
                  final first =
                      rate != null && frames > 0 && adaptiveProducer == null;
                  final frozen =
                      first && adaptiveOutput!.api.hasFirstClockRecord;
                  if (frozen) {
                    adaptiveOutput!.api.clockTick(clock, 0, end: true);
                    adaptiveClockRunning = false;
                  }
                  if (first) {
                    final id = adaptiveOutput!.activate(
                      rate,
                      request['adaptiveWaitMs'] as int,
                    );
                    adaptiveProducer = AdaptiveTrialProducer(
                      AdaptiveFfiProducer(adaptiveOutput!.api, id, rate, clock),
                      expectedRate: rate,
                    );
                  }
                  if (frozen) {
                    adaptiveOutput!.api.clockRecordFirst(clock, frames);
                  } else {
                    adaptiveOutput!.api.clockTick(clock, frames, end: true);
                    adaptiveClockRunning = false;
                  }
                }
              : null,
          onBoundaryEventExit: adaptive
              ? () {
                  adaptiveOutput!.api.clockStart(
                    request['adaptiveClock'] as int,
                  );
                  adaptiveClockRunning = true;
                }
              : null,
          onBoundaryPcm: !silent && request['boundaryEvents'] == true
              ? (provisional) =>
                    port.send({'boundaryPcmProvisional': provisional})
              : null,
          onBoundaryAvailability: !silent && request['boundaryEvents'] == true
              ? (available) => port.send({'boundaryAvailable': available})
              : null,
          requireBoundaries: !silent && request['requireBoundaries'] == true,
          confirmCancellation: request['stopController'] is SendPort
              ? () => _confirmStop(request['stopController'] as SendPort)
              : null,
          stopped: () {
            // Silent reads have no output session. Ask the owner of this
            // request before retaining a model after native cancellation.
            if (silent) return _silentStopRequested(port);
            // An output Android interrupted has stopped; that is no reason
            // to drop a model whose render stopped cleanly (#1342).
            if (pendingOutputInterruption(audio) != null) return true;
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
              if (request['benchmark'] == true)
                'benchmarkStartUs': Timeline.now,
              if (nativeLoadUs != null) 'nativeLoadUs': nativeLoadUs,
            });
            timings.beginStream();
            streamStartUs = Timeline.now;
            if (adaptive) {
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
      if (observeEvidence) {
        port.send({
          'evidence': {
            'chunks': evidenceIndex!.count,
            'aligned': evidenceIndex.valid && evidenceIndex.count > 0,
            'frames': evidenceIndex.frames,
            'first_text_start': evidenceIndex.atFrame(0)?.text.start,
            'first_text_end': evidenceIndex.atFrame(0)?.text.end,
          },
        });
      }
      if (audioReady && (trialPrebufferMs > 0 || trialBufferDiagnostics)) {
        final ended = (audio as BufferedReadPlayback).endInput();
        if (ended != 0) {
          if (audio.state() == 3) throw ReadStopped();
          throw StateError('Could not finish buffered audio input.');
        }
      }
      port.send({
        'generationEnded': true,
        if (silent && streamStartUs != null)
          'silentGenerationMs': (Timeline.now - streamStartUs!) ~/ 1000,
        if (silent) 'capturedAudioMs': capturedAudioUs ~/ 1000,
        if (request['benchmark'] == true) 'benchmarkEndUs': Timeline.now,
      });
      if (adaptiveOutput != null) await adaptiveOutput!.finish();
      // The feeder owns the end of the read (#1396): it returns once the
      // output has played everything, or stopped. A Stop during that wait
      // ends the read as stopped, before the drain asks a stopped session for
      // its count. After a move the feeder has already played everything, so
      // the drain is skipped.
      var feederPlayedAll = false;
      if (feeder != null && audioReady) {
        final ended = await feeder!.end();
        // The page's controls go off: a move now has nothing to move.
        port.send({'liveFeederClosed': true});
        feederPlayedAll = ended.taken;
        if (ended.taken && (ended.stalled || ended.failure != null)) {
          // Every sample is on file; only playback stopped short. Keep the
          // read rather than report it finished, or discard it.
          endNotice = readEndedShortNotice;
        } else if (audioAttached && audio.state() == 3) {
          throw ReadStopped();
        }
      }
      if (audioReady && !feederPlayedAll) {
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
      if (endNotice == null && audioAttached && audio.state() == 3) {
        throw ReadStopped();
      }
    }),
    notice: () => endNotice,
    cleanup: () => closeReadResources(
      closeAudio: () async {
        // Before the output is released and the staging file is moved.
        await feeder?.close();
        outputTiming?.finish(
          readTimingFormat,
          (line) => port.send({'readTimingEvent': line}),
        );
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
        if (audioAttached && request['queueMonitorManaged'] == true) {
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
        final interruption = audioAttached
            ? pendingOutputInterruption(audio)
            : null;
        if (audioAttached && audio.release() != 0) {
          final Object failure =
              interruption ?? StateError('Audio cleanup failed.');
          if (adaptiveClosedFailure != null)
            throw ReadOutcomeFailure(adaptiveClosedFailure, failure);
          throw failure;
        }
        if (adaptive) port.send({'adaptiveSafe': true});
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
    supersededByStop: (error) => error is AndroidOutputInterrupted,
    isStopped: (error) =>
        error is ReadStopped ||
        error is ResidentStopped ||
        (error is GgttsException && error.code == -5),
  );
}

/// The feeder failed or the output stuck after a move, so the read ended
/// (#1397). Its text says so for [readFailureMessage].
class LivePlaybackFailed implements Exception {
  const LivePlaybackFailed(this.reason);
  final String reason;
  static const prefix = 'Live playback failed: ';
  @override
  String toString() => '$prefix$reason';
}

/// The status of a read kept although playback stopped short of its end
/// after a move: a stalled output, or a feeder that failed (#1397).
/// The notice a finished read's worker sent with it, if any (#1397).
@visibleForTesting
String? readEndNotice(Map message) =>
    message['notice'] is String ? message['notice'] as String : null;

/// The status a read ends with: a notice from its worker, such as playback
/// stopping short after a move, replaces "Ready to save" (#1397).
@visibleForTesting
String completedReadStatus({
  required bool stopped,
  required bool silent,
  String? notice,
}) => stopped
    ? 'Read stopped.'
    : silent
    ? 'Render complete'
    : notice ?? 'Ready to save';

/// Every sample is on file but playback stopped short of the end after a
/// move: the read is kept, with this notice (#1397).
const readEndedShortNotice =
    'Playback stopped before the end. The read is ready to save.';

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
      port.send({
        'error': error.toString(),
        if (error is GgttsException) 'errorCode': error.code,
        if (error is GgttsException) 'errorMessage': error.message,
        if (error is GgttsException && error.key != null) 'errorKey': error.key,
      });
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

  /// Waits until a disposed reader has closed its model worker and released
  /// its model lease, so the next reader in the same process can open one.
  @visibleForTesting
  static Future<void> settleForTesting() async {
    final owner = _owner;
    if (owner != null && owner._closed) await owner.close();
  }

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
  Future<void> Function()? _modelLeaseRelease;
  Future<void>? _modelLeaseReleaseFuture;
  bool _leaseTransition = false;
  bool _leaseSafeToReplace = true;

  /// Adopt only while no resident operation or model can use another lease.
  /// The callback must release the process-held descriptor lease.
  void adoptModelLease(Future<void> Function() release) {
    if (_closed ||
        _dead ||
        _unsafeToReload ||
        _leaseTransition ||
        !_leaseSafeToReplace ||
        _active.isNotEmpty ||
        _modelLeaseRelease != null) {
      throw StateError('The model worker cannot adopt a lease now.');
    }
    _modelLeaseRelease = release;
    _modelLeaseReleaseFuture = null;
  }

  Future<void> _releaseHeldModelLease() async {
    final release = _modelLeaseRelease;
    if (release == null) return;
    try {
      await (_modelLeaseReleaseFuture ??= Future<void>.sync(release));
      _modelLeaseRelease = null;
    } catch (_) {
      _unsafeToReload = true;
      rethrow;
    }
  }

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
    if (_leaseTransition && request['op'] != 'invalidate') {
      throw StateError('Model files are being released.');
    }
    if (_unsafeToReload || _dead) {
      throw StateError(
        'Model worker stopped unexpectedly. Restart the app before loading a model again.',
      );
    }
    _active.add(port);
    if (request['op'] != 'invalidate') _leaseSafeToReplace = false;
    try {
      await _claimOwner();
      if (_closed) throw StateError('Model worker is closing.');
      if (_leaseTransition && request['op'] != 'invalidate') {
        throw StateError('Model files are being released.');
      }
      final commands = await (_startup ??= _start());
      if (_closed || _dead) throw StateError('Model worker is unavailable.');
      if (_leaseTransition && request['op'] != 'invalidate') {
        throw StateError('Model files are being released.');
      }
      commands.send({...request, 'port': port});
    } catch (_) {
      _active.remove(port);
      rethrow;
    }
  }

  void forget(SendPort port) => _active.remove(port);

  Future<void> invalidate() async {
    if (_leaseTransition) throw StateError('Model files are being released.');
    if (_startup == null && _active.isNotEmpty) {
      throw StateError('Model worker is starting.');
    }
    if (_dead) {
      if (_modelLeaseRelease != null)
        throw StateError('Model worker stopped before lease cleanup.');
      return;
    }
    _leaseTransition = true;
    final reply = ReceivePort();
    try {
      if (_startup == null) {
        await _releaseHeldModelLease();
        _leaseSafeToReplace = true;
        return;
      }
      await send({'op': 'invalidate'}, reply.sendPort);
      final dynamic result = await reply.first;
      if (result is! Map || result['invalidated'] != true) {
        throw StateError('Could not invalidate model: $result');
      }
      await _releaseHeldModelLease();
      _leaseSafeToReplace = true;
    } finally {
      _leaseTransition = false;
      forget(reply.sendPort);
      reply.close();
    }
  }

  Future<void> close() => _closeFuture ??= _close();

  Future<void> _close() async {
    _closed = true;
    final startup = _startup;
    if (startup == null) {
      try {
        await _releaseHeldModelLease();
      } finally {
        if (_owner == this) _owner = null;
      }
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
      await _releaseHeldModelLease();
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

class SharedModelMissing implements Exception {
  const SharedModelMissing({
    this.hasFolder = false,
    this.bytes,
    this.olderHere = false,
  });
  final bool hasFolder;

  /// What a download of the model would fetch, where that is known.
  final int? bytes;

  /// Whether the release it updates is in the folder.
  final bool olderHere;
}

class _SharedFolderCancelled implements Exception {
  const _SharedFolderCancelled();
}

class SharedModelUnavailable implements Exception {
  const SharedModelUnavailable(
    this.tree,
    this.model,
    this.cause, {
    this.alsoTried,
  });
  final Uri tree;
  final String model;
  final Object cause;

  /// The other release of the same name, whose files did not open either.
  final String? alsoTried;

  /// Android no longer lets the app open the folder, so nothing is known about
  /// the files in it (#1485). `SharedFolderAccess.kt` names this error.
  bool get accessLost => switch (cause) {
    PlatformException(code: 'folder_access') => true,
    _ => false,
  };
  @override
  String toString() => 'Shared model files could not be opened: $cause';
}

Future<bool> _prefetchSteering(String url, String? cacheDir) => Isolate.run(() {
  final engine = Ggtts(openGgtts());
  if (!engine.supportsSteerPrefetch) return false;
  engine.prefetchSteer(url, cacheDir: cacheDir);
  return true;
});

/// Whether a kept configure report was made by the library build the app now
/// loads (#843). An unknown build, a report naming none, or another build is
/// stale: the app configures again rather than trust it.
bool keptReportIsCurrent(Object? report, String? libraryBuild) =>
    libraryBuild != null &&
    report is Map &&
    report['ggtts_build'] is String &&
    report['ggtts_build'] == libraryBuild;

class ReadPage extends StatefulWidget {
  const ReadPage({
    super.key,
    this.prepare,
    this.prepareWithProgress,
    this.createPrepareCancellation,
    this.loadSettings = loadSavedSettings,
    this.openSettingsStore = settingsStore,
    this.openVoiceStore = VoiceStore.open,
    this.openPinnedVoices = pinnedVoiceStore,
    this.controlEntry,
    this.renderEntry = renderWorker,
    this.residentEntry,
    this.residentForTesting,
    this.queueMonitorEntry = queueMonitorWorker,
    this.readDirectory,
    this.pendingScan,
    this.benchmarkSetupForTesting,
    this.benchmarkBeforeRunForTesting,
    this.sharedTextInbox,
    this.androidEpubImport,
    this.keepOpenBookForTesting,
    this.followPlaybackOverride,
    this.followHandoffOverride,
    this.followRecoveryOverride,
    this.sharedDocumentOverride,
    this.sharedInstallForTesting = false,
    this.sharedFolderPicker,
    this.sharedInventoryStore,
    this.loadCatalogOverride,
    this.configureOverride,
    this.deviceProfileFile,
    this.libraryBuildOverride,
    this.prefetchSteeringOverride,
    this.adaptiveTrialOverride,
    this.adaptiveConfig,
    this.allowMissingAdaptiveClockForTesting = false,
    this.offlineExportEnabledOverride,
    this.collapseModelWhenReady = true,
    this.offlineBookPicker,
    this.epubPicker,
    this.offlineSavePicker,
    this.offlineExportFactory,
    this.offlineBookInspector,
    this.bookExportNotice,
    this.readPlaybackNotice,
    this.renderQueueNotice,
    this.pendingExportForTesting,
    this.androidExportForTesting = false,
    this.systemEngine,
    this.replayPlayerForTesting,
    this.openReaderUi,
    this.appUpdates,
    this.completedAudioForTesting,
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
  final Future<VoiceStore> Function() openVoiceStore;
  final Future<PinnedVoiceStore> Function() openPinnedVoices;
  final void Function(SendPort)? controlEntry;
  final void Function(Map<String, Object?>) renderEntry;
  final void Function(SendPort)? residentEntry;
  @visibleForTesting
  final ResidentWorkerClient? residentForTesting;
  final void Function(Map<String, Object?>) queueMonitorEntry;
  final Future<Directory> Function()? readDirectory;
  @visibleForTesting
  final Future<List<PendingReadInfo>> Function(SavedReads)? pendingScan;
  @visibleForTesting
  final Future<void> Function()? benchmarkSetupForTesting;
  @visibleForTesting
  final Future<void> Function(int)? benchmarkBeforeRunForTesting;
  final SharedTextInbox? sharedTextInbox;
  @visibleForTesting
  final AndroidEpubImport Function()? androidEpubImport;

  /// Where the open book's EPUB is kept, given the picker's snapshot.
  @visibleForTesting
  final Future<String?> Function(String snapshot)? keepOpenBookForTesting;
  @visibleForTesting
  final bool? followPlaybackOverride;
  @visibleForTesting
  final bool? followHandoffOverride;
  @visibleForTesting
  final bool? followRecoveryOverride;
  @visibleForTesting
  final Future<Map<String, Object?>> Function(Map<String, Object?>, bool)?
  sharedDocumentOverride;

  /// Keeps the published models in a shared folder as on Android, on any
  /// platform: the test answers the platform's channels.
  @visibleForTesting
  final bool sharedInstallForTesting;
  @visibleForTesting
  final Future<Uri?> Function()? sharedFolderPicker;
  @visibleForTesting
  final Future<SharedModelInventoryStore> Function()? sharedInventoryStore;
  @visibleForTesting
  final Future<List<PublishedModel>> Function()? loadCatalogOverride;

  /// Stands in for ggtts_configure (#830): the options document in, the
  /// report (`ggtts-profile/1`) out.
  @visibleForTesting
  final Future<Map<String, Object?>> Function(Map<String, Object?>)?
  configureOverride;

  /// Where the app keeps the last configure report; `device-profile.json` in
  /// the app's support folder unless a test names another.
  @visibleForTesting
  final Future<File> Function()? deviceProfileFile;

  /// Stands in for ggtts_version (#843): the build of the library the app
  /// loads, which a kept configure report must name to be used.
  @visibleForTesting
  final String? Function()? libraryBuildOverride;
  @visibleForTesting
  final Future<bool> Function(String, String?)? prefetchSteeringOverride;
  final bool? adaptiveTrialOverride;
  @visibleForTesting
  final Map<String, int>? adaptiveConfig;
  @visibleForTesting
  final bool allowMissingAdaptiveClockForTesting;
  @visibleForTesting
  final bool? offlineExportEnabledOverride;

  /// Once a model is ready, its card shrinks to one line (engine, model and
  /// status) with a control to expand it (#1300). Tests of the controls inside
  /// the card turn this off so the card stays open.
  @visibleForTesting
  final bool collapseModelWhenReady;
  @visibleForTesting
  final Future<String?> Function()? offlineBookPicker;
  @visibleForTesting
  final Future<String?> Function()? epubPicker;
  @visibleForTesting
  final Future<String?> Function()? offlineSavePicker;
  @visibleForTesting
  /// Reads an EPUB picked for export, to find the reader's kept narrator
  /// for it (#1354); the platform's own inspector when null.
  final Future<ImportedBook> Function(String path)? offlineBookInspector;
  final OfflineBookExport Function()? offlineExportFactory;

  /// The Android export's background notice (#1351); tests pass their own.
  final ModelDownloadNotice? bookExportNotice;

  /// Keeps a read playing after the listener leaves the app (#1516); tests
  /// pass their own.
  final ReadPlaybackNotice? readPlaybackNotice;

  /// Keeps the render queue going after the listener leaves the app (#1545);
  /// tests pass their own.
  final ModelDownloadNotice? renderQueueNotice;

  /// An Android export left to continue, as if found at start; it offers
  /// Continue export on any platform, so a test can run the Android path.
  final PendingBookExport? pendingExportForTesting;

  /// Exports as on Android, on any platform: the book is picked, kept and
  /// published through the app's platform channels.
  @visibleForTesting
  final bool androidExportForTesting;

  /// Android's text-to-speech side of the app; a test passes its own.
  @visibleForTesting
  final SystemEngine? systemEngine;
  @visibleForTesting
  final AudioPlayer Function()? replayPlayerForTesting;

  /// The reader's own UI preferences, beside the display language: whether the
  /// play area is one row (#1388). Null: the app's, shared through
  /// [DisplayLanguageScope], or the default file when there is no app.
  final Future<SettingsStore> Function()? openReaderUi;

  /// Test seam: updates of the app, which only Android has otherwise.
  final AppUpdateController? appUpdates;

  /// Stands in for the completed read's audio output; tests pass their own.
  @visibleForTesting
  final CompletedReadAudio Function()? completedAudioForTesting;
  @override
  State<ReadPage> createState() => _ReadPageState();
}

const _preparationFailed =
    'The model could not be prepared. Check your settings and try again.';

/// The reader's own preference that a model has loaded here (#1560).
const modelLoadedPreference = 'model_loaded';

/// Recognize the resolver's current missing-cache diagnostic, not arbitrary
/// offline failures. A changed native diagnostic fails closed and remains visible.
/// It may first name the older release that is in the cache (#1428).
bool isMissingCachedModel(Object error) {
  final message = error.toString();
  final pattern = RegExp(
    r'^(?:Bad state: )*(?:ggtts error -3: )?(?:[a-zA-Z0-9][a-zA-Z0-9._-]* is in the cache and can be loaded now; [a-zA-Z0-9][a-zA-Z0-9._-]* needs a download: )?(?:[a-zA-Z][a-zA-Z0-9_-]* [^;\r\n]+ is not in the cache \([^\r\n]*?\) and offline mode does not download it from https://[^\s;]+)(?:; [a-zA-Z][a-zA-Z0-9_-]* [^;\r\n]+ is not in the cache \([^\r\n]*?\) and offline mode does not download it from https://[^\s;]+)*(?: \(downloading is off: set load\.offline to false to allow it\))?$',
  );
  return pattern.hasMatch(message);
}

/// What the engine's refusal of a model that is not in its cache says: the
/// bytes of the files it names by their address, or null where the catalogue
/// has none of them, and whether the older release can be loaded (#1486).
(int?, bool) cachedModelNeeds(Object error, List<PublishedModel> models) {
  final message = error.toString();
  final named = {
    for (final match in RegExp(
      r'does not download it from (https://[^\s;]+)',
    ).allMatches(message))
      match[1],
  };
  final sizes = {
    for (final model in models)
      for (final file in model.files ?? const <PublishedModelFile>[])
        if (named.contains(file.url.toString())) file.sha256: file.sizeBytes,
  };
  return (
    sizes.length == named.length && named.isNotEmpty
        ? sizes.values.fold<int>(0, (sum, size) => sum + size)
        : null,
    message.contains(' is in the cache and can be loaded now; '),
  );
}

@visibleForTesting
String readFailureMessage(
  Object error, {
  required bool restartRequired,
  required bool hasBook,
}) {
  final detail = error.toString();
  if (isSchedulerRefusal(error)) {
    return schedulerRefusalMessage(error as GgttsException);
  }
  if (restartRequired || detail.contains('Restart the app')) {
    return 'The audio session could not be closed safely. Restart the app before another read.';
  }
  if (isAndroidInterruption(error)) {
    switch (androidInterruptionCause(error)) {
      case 'focus-transient':
        return 'Another app took the audio for a moment, such as a call or a notification, so the read stopped. Continue reading starts it again.';
      case 'focus':
        return 'Another app started playing audio, so the read stopped. Continue reading starts it again.';
      case 'activity-stopped':
        return 'The read stopped when the app left the screen. Continue reading starts it again.';
    }
    return hasBook
        ? 'Playback was interrupted. Start again from the selected chapter.'
        : 'Playback was interrupted. Start the read again.';
  }
  if (detail.contains(LivePlaybackFailed.prefix)) {
    return 'Playback stopped working, so the read ended. Start it again.';
  }
  return 'The read could not be completed. Check your settings and try again.';
}

/// Whether a read failed because Android's audio output was interrupted
/// (focus lost, the app left the screen, or the output failed), not Stop.
bool isAndroidInterruption(Object error) =>
    error.toString().contains('Android audio was interrupted');

/// The cause `PlaybackSession` named for an Android interruption (#1082), or
/// null when it named none.
String? androidInterruptionCause(Object error) =>
    RegExp(r'Android audio was interrupted \(([a-z-]+)\)')
        .firstMatch(error.toString())
        ?.group(1);

/// The display language's text for an optimize note ([optimizeNote]).
@visibleForTesting
String displayOptimizeNote(AppLocalizations text, String value) {
  if (value == 'Could not set up for this device; the install is unchanged.') {
    return text.readerOptimizeFailed;
  }
  if (value ==
      'Could not set up for this device: a download failed. The install is unchanged.') {
    return text.readerOptimizeDownloadFailed;
  }
  if (value ==
      'Could not set up for this device: a downloaded file did not match the release. The install is unchanged.') {
    return text.readerOptimizeChecksumFailed;
  }
  final noFile = RegExp(
    r'^Set up for (.+); this release has no file for this device\.$',
  ).firstMatch(value);
  if (noFile != null) return text.readerOptimizeNoFile(noFile[1]!);
  final configured = RegExp(r'^Set up for (.+); nothing to fetch\.$')
      .firstMatch(value);
  if (configured != null) return text.readerOptimized(configured[1]!);
  final fetched = RegExp(r'^Set up for (.+); fetched (.+)\.$')
      .firstMatch(value);
  return fetched == null
      ? value
      : text.readerOptimizedFiles(fetched[1]!, fetched[2]!);
}

String _readerMessage(AppLocalizations text, String value) => switch (value) {
  "Prepare the model to get started." => text.readerGetStarted,
  "Preparing model files…" => text.readerPreparingFiles,
  "Android's text-to-speech is reading with ggtts. Prepare the model when it ends." =>
    text.readerSystemPrepareBusy,
  "Android's text-to-speech is reading with ggtts. Try again when it ends." =>
    text.readerSystemReadBusy,
  'Could not start the read. Try again.' => text.readerStartFailed,
  "A session could not be safely closed. Restart the app before another read." =>
    text.readerSessionUnavailable,
  "Model preparation unavailable." => text.readerModelPreparationUnavailable,
  "Preparing model from selected and cached files..." =>
    text.readerPrepareCached,
  "Preparing model. Download may take several minutes..." =>
    text.readerPrepareNetwork,
  "Downloading model…" => text.readerDownloadingModel,
  "Model preparation stopped." => text.readerPrepareStopped,
  "The model was not updated. Your current model is still in use." =>
    text.readerModelNotUpdated,
  "Model download interrupted." => text.readerDownloadInterruptedStatus,
  "Setting up for this device…" => text.readerSettingUpDevice,
  "Model ready." => text.readerReady,
  "The temporary model file could not be removed. Check the shared model folder before trying again." =>
    text.readerTemporaryModelCleanup,
  "The app could not finish releasing model files. Restart the app before trying again." =>
    text.readerModelFilesCleanup,
  "Model preparation cleanup failed." => text.readerPrepareCleanupFailure,
  "The shared model files are unavailable. Choose another folder or download them again." =>
    text.readerSharedModelsUnavailable,
  "Permission needed." => text.readerPermissionNeeded,
  "Android needs your permission to open the model folder again." =>
    text.readerFolderAccessLost,
  "This engine cannot download published models to a shared folder. Update the engine or choose your own model files in settings." =>
    text.readerPublishedModelsUnavailable,
  "The prepared voice could not be used. Choose another voice in model settings." =>
    text.readerVoiceUnavailable,
  "The model could not be opened. Check your model selection and files." =>
    text.readerModelCannotOpen,
  "The model’s audio decoder could not be opened. Check your model files." =>
    text.readerDecoderCannotOpen,
  "The selected device is unavailable. Choose another device in settings." =>
    text.readerDeviceUnavailable,
  _preparationFailed =>
    text.readerPrepareFailedCheck,
  "Checking existing model files…" => text.readerCheckingFiles,
  "Choose a folder with model files or download a model." =>
    text.readerDownloadShared,
  "Some model files are missing or do not match this release." =>
    text.readerFolderIncomplete,
  "Model not downloaded yet." => text.readerModelNotDownloaded,
  "Model preparation failed. Check the error and retry." =>
    text.readerPrepareFailedStatus,
  "Could not change the shared model folder." => text.readerChangeFolderFailed,
  "Could not restart the model download." => text.readerDownloadAgainFailed,
  "Stopping model preparation..." => text.readerStoppingPreparation,
  "Choose an EPUB to export." => text.readerChooseEpubExport,
  "Exporting audiobook. Progress is kept beside the output." =>
    text.readerExporting,
  "Audiobook exported." => text.readerAudiobookExported,
  "Export stopped. Progress is kept for resuming." => text.readerExportStopped,
  "Stopping export…" => text.readerStoppingExport,
  "Read unavailable." => text.readerReadUnavailable,
  "Preparing render…" => text.readerPreparingRender,
  "Preparing read…" => text.readerPreparingRead,
  "Preparing sound preset…" => text.readerPreparingPreset,
  "Generating first audio…" => text.readerFirstAudio,
  "Rendering audio…" => text.readerRenderingStatus,
  "Reading..." => text.readerReadingStatus,
  "Read stopped." => text.readerReadStopped,
  "Render complete" => text.readerRenderComplete,
  "Ready to save" => text.readerReadyToSave,
  readEndedShortNotice => text.readerPlaybackEndedShort,
  "Finishing read..." => text.readerFinishing,
  "Read failed." => text.readerReadFailed,
  "Playing the saved read…" => text.readerPlayingSaved,
  "The saved audio did not play; rendering the read." =>
    text.readerSavedPlayFailed,
  "Replay stopped." => text.readerReplayStopped,
  "Replay complete." => text.readerReplayComplete,
  "Switching chapter…" => text.readerSwitchingChapter,
  "Stopping..." => text.readerStopping,
  "Paused." => text.readerPaused,
  "Read saved." => text.readerReadSaved,
  "Read discarded." => text.readerReadDiscarded,
  "Settings could not be saved. Check access to the settings folder and try again." =>
    text.readerSettingsFailed,
  "Prepare the model with the new settings." => text.readerPrepareNewSettings,
  "The audio session could not be closed safely. Restart the app before another read." =>
    text.readerAudioSessionFailure,
  "Playback was interrupted. Start again from the selected chapter." =>
    text.readerInterruptedChapter,
  "Playback was interrupted. Start the read again." => text.readerInterrupted,
  "Another app took the audio for a moment, such as a call or a notification, so the read stopped. Continue reading starts it again." =>
    text.readerInterruptedFocusTransient,
  "Another app started playing audio, so the read stopped. Continue reading starts it again." =>
    text.readerInterruptedFocus,
  "The read stopped when the app left the screen. Continue reading starts it again." =>
    text.readerInterruptedAppLeft,
  "Playback stopped working, so the read ended. Start it again." =>
    text.readerLivePlaybackFailed,
  "The read could not be completed. Check your settings and try again." =>
    text.readerReadCouldNotComplete,
  "These presets require the published Hong Kong Cantonese model. Select the model again or clear the preset." =>
    text.readerPresetNeedsModel,
  "Selected streaming mode is unavailable for this model. Choose another mode to continue." =>
    text.readerStreamingUnavailable,
  "All-chunk frame streaming requires raw output. Change output settings to continue." =>
    text.readerRawRequired,
  "Could not receive shared text." => text.readerSharedTextFailed,
  "That text is too long." => text.readerSharedTooLong,
  "That file is not plain text." => text.readerSharedNotText,
  "There is no text in that." => text.readerSharedEmpty,
  "Could not paste text. Try again." => text.readerPasteFailed,
  "Could not finish cleaning up the book import. Try again." =>
    text.readerBookCleanupFailed,
  "Could not cancel the book import. Wait for it to finish." =>
    text.readerBookCancelFailed,
  "Could not open this book. Check the EPUB and try again." =>
    text.readerBookOpenFailed,
  _ when value.startsWith('Could not request stop: ') =>
    text.readerStopRequestFailed(value.substring(24)),
  _ when value.startsWith('Could not stop export: ') =>
    text.readerStopExportFailed(value.substring(23)),
  _ when value.startsWith('Could not save streaming choice: ') =>
    text.readerSaveStreamFailed(value.substring(33)),
  _ when value.startsWith('Benchmark profile unavailable: ') =>
    text.readerBenchmarkProfileFailed(value.substring(31)),
  _ when value.startsWith('Could not save report: ') =>
    text.readerBenchmarkSaveFailed(value.substring(23)),
  _ when value.startsWith('Could not update report: ') =>
    text.readerBenchmarkUpdateFailed(value.substring(25)),
  _ when value.startsWith('Could not remove benchmark temporary read: ') =>
    text.readerBenchmarkCleanupFailed(value.substring(43)),
  _ when value.startsWith('The decoder runtime was refused. ') =>
    text.readerDecoderRefused(value.substring(33)),
  _ when value.startsWith('Could not check unsaved reads: ') =>
    text.readerPendingError(
      value.substring('Could not check unsaved reads: '.length),
    ),
  _ when value.startsWith('Could not release model files: ') =>
    text.readerReleaseError(
      value.substring('Could not release model files: '.length),
    ),
  _
      when value.startsWith('Adaptive Stop failed: ') &&
          value.endsWith('. Restart the app.') =>
    text.readerAdaptiveStopError(
      value.substring(
        'Adaptive Stop failed: '.length,
        value.length - '. Restart the app.'.length,
      ),
    ),
  _
      when value.startsWith('render.scheduler: ') &&
          value.endsWith(
            ' Choose "Fastest available" for the scheduler in settings, or use the button below.',
          ) =>
    text.readerSchedulerRefused(
      value.substring(
        'render.scheduler: '.length,
        value.length -
            ' Choose "Fastest available" for the scheduler in settings, or use the button below.'
                .length,
      ),
    ),
  _ =>
    roomMessage(text, value) ??
        switch (interruptedParts(value)) {
          (final received, final total) => text.readerDownloadInterrupted(
            received,
            total,
          ),
          null => text.readerTechnicalFailure(value),
        },
};

/// Moves inside a live read (#1396); the reader's controls are #1397's.
abstract interface class LiveReadMoves {
  /// Moves the live read to stream sample [sample]; null if it cannot move.
  Future<LiveMove?> moveLiveRead(int sample);
}

/// Read-only test observation of the saved player's completed handoff.
@visibleForTesting
abstract interface class ReplayHandoffObservation {
  int get readIdForTesting;
  (int, Duration)? get replayHandoffForTesting;

  /// The loaded engine's family (`capabilities.family`), or null before a load.
  String? get loadedFamilyForTesting;

  /// While set, Speak always renders and never replays saved audio, so a
  /// timed device-flow read reports an RTF.
  abstract bool renderEveryReadForTesting;

  /// Prepares the selected model again, as a settings save does.
  Future<void> prepareForTesting();

  /// Runs one of the diagnostics server's actions (`preview_follow`, ...)
  /// without the server.
  Future<Object?> diagnosticActionForTesting(
    String operation,
    Map<String, Object?> input,
  );
}

/// A reading on its way from one chapter to the next: its notice stays, and
/// Stop on it ends the reading (#1521, #1535).
class _BetweenChapters {
  _BetweenChapters(this._turn) {
    _turn?.handOver(
      onStop: () {
        stopped = true;
        end();
      },
    );
  }

  final ReadPlaybackTurn? _turn;
  bool stopped = false;

  /// Nothing follows. Where the next chapter has its own notice by now, that
  /// one stays.
  void end() => _turn?.end();
}

class _ReadPageState extends State<ReadPage>
    implements ReplayHandoffObservation, LiveReadMoves {
  @override
  int get readIdForTesting => _queueReadId;
  @override
  String? get loadedFamilyForTesting => _caps?['family'] as String?;
  @override
  bool renderEveryReadForTesting = false;

  @override
  Future<void> prepareForTesting() => _prepare();

  @override
  Future<Object?> diagnosticActionForTesting(
    String operation,
    Map<String, Object?> input,
  ) => _diagnosticAction(operation, input);

  /// The engine library's build, part of every replay key (null: no replay).
  late final String? _engineBuild =
      (widget.libraryBuildOverride ?? libraryBuildNative)();
  @override
  (int, Duration)? get replayHandoffForTesting =>
      _replayed && _firstAudioAfter != null
      ? (_queueReadId, _firstAudioAfter!)
      : null;

  bool get _routeRecoveryEnabled =>
      widget.followRecoveryOverride ?? experimentalRouteRecovery;
  late final ResidentWorkerClient _resident;
  final _queue = QueueController();
  final _activityScroll = ScrollController();
  bool _nativeAdaptiveChecked = false;
  int? _nativeAdaptiveWait;

  int? get _sharedAdaptiveWait {
    if (!_nativeAdaptiveChecked) {
      _nativeAdaptiveChecked = true;
      try {
        final library = openGgtts();
        final engine = Ggtts(library);
        final wait = engine.adaptiveDefaultWaitMs();
        if (wait != null &&
            engine.supportsBoundaryEvents &&
            engine.supportsAdaptivePlanning) {
          AdaptiveTrialApi(library);
          _nativeAdaptiveWait = wait;
        }
      } catch (_) {
        _nativeAdaptiveWait = null;
      }
    }
    return _nativeAdaptiveWait;
  }

  bool get _adaptiveTrial {
    final output = _settings['output'];
    final wait = output is Map ? output['adaptive_buffer_ms'] : null;
    if (widget.adaptiveTrialOverride != null)
      return widget.adaptiveTrialOverride!;
    if (wait != null) return wait is int && wait > 0;
    if (widget.controlEntry != null ||
        widget.renderEntry != renderWorker ||
        widget.prepare != null ||
        widget.prepareWithProgress != null)
      return false;
    return useSharedAdaptiveByDefault(
      settings: _settings,
      nativeAvailable: _sharedAdaptiveWait != null,
      cancellable: _caps?['cancellable'] == true,
      frameStreaming: _frameSelected,
    );
  }

  int? get _adaptiveOpening {
    const override = int.fromEnvironment('GGTTS_ADAPTIVE_OPENING_CEILING');
    if (override > 0) return override;
    return _sharedAdaptiveWait == null ? null : 0;
  }

  int _queueReadId = 0;
  int? _adaptiveTrialId, _adaptiveClockId;
  int? _adaptiveRateMillionths;
  bool _adaptiveRateStale = false;
  int? _adaptivePending, _adaptiveTarget, _adaptiveMetricsAtUs;
  String? _adaptiveFailure;
  bool _adaptiveMonitorClosing = false;
  final _text = TextEditingController(text: '今日天氣幾好，我哋出去行下啦。');
  final _steering = TextEditingController();

  /// The voice description (#1372), sent as render.instruction when the
  /// loaded model takes one ([takesDescription]).
  final _description = TextEditingController();
  String? _steeringPreset;
  SendPort? _control;
  ReadControlGate _gate = ReadControlGate();
  bool _audioReady = false;
  bool _cancellable = false;
  bool _paused = false;
  bool _controlPending = false;

  /// The running read's notification, which keeps it playing after the
  /// listener leaves the app (#1516).
  ReadPlaybackTurn? _playbackTurn;
  bool _busy = false;
  late final SystemEngine _systemEngine = widget.systemEngine ?? SystemEngine();
  // The voice a load in progress will hand to Android's text-to-speech once
  // the load succeeds (#940): a failed or stopped load hands over nothing.
  final _systemVoice = SystemVoiceHandoff();
  OfflineBookExport? _offlineExport;

  /// How much of the running export is rendered, 0 to 1. Null until a chapter
  /// is counted, and for an export that does not count them.
  double? _exportShare;

  /// An Android export not yet published, offered as Continue export.
  PendingBookExport? _pendingExport;
  bool _offlineExportStopRequested = false;
  bool _epubImporting = false;
  int _epubGeneration = 0;
  bool _epubCancelled = false;
  AndroidEpubImport? _epubOperation;
  bool _preparing = false;
  DownloadProgress? _downloadProgress;
  bool _missingCachedModel = false;
  bool _missingSharedModel = false;
  bool _sharedFolderChosen = false;

  /// From a first launch without any model until one has loaded.
  bool _settingUp = false;

  /// A model has loaded here once, now or before the app last closed. What is
  /// missing after that is no first launch.
  bool _modelLoaded = false;

  /// The folder picker was left without a folder, which the setup card says.
  bool _noFolder = false;

  /// The last preparation was allowed to download, so trying it again is too.
  bool _mayDownload = false;

  /// No model folder has been chosen yet, and the model has to be downloaded.
  bool get _firstSharedDownload => _missingSharedModel && !_sharedFolderChosen;

  /// The same without a folder: nothing is in the cache. An older release that
  /// can be read with, or the person's own files, are no first launch.
  bool get _firstCachedDownload {
    if (!_missingCachedModel || _missingSharedModel || _olderHere) return false;
    final load = (_saved['load'] as Map?) ?? const {};
    final model = '${load['model'] ?? ''}'.trim();
    if (model.isNotEmpty && !readsAsModelName(model)) return false;
    return !const ['codec', 'codec_litert', 'voice'].any(
      (key) => '${load[key] ?? ''}'.trim().isNotEmpty,
    );
  }

  SharedModelUnavailable? _unavailableSharedModel;

  /// What the missing model's download fetches, where that is known, and
  /// whether the older release it updates can be loaded (#1486).
  int? _neededBytes;
  bool _olderHere = false;
  // The last preparation's download stopped partway; Resume downloads again.
  bool _interruptedDownload = false;
  String? _modelLocation;
  // The last loaded engine's capabilities.codec_runtimes, kept after a failed
  // load so the settings still offer them; the runtime the loaded model decodes
  // with; and whether the last preparation was refused for the decoder runtime.
  List<String> _codecRuntimes = const [];
  // The last loaded engine's capabilities.reference.sample_rate: the rate a
  // new reference clip is recorded at.
  int _referenceRate = defaultReferenceRate;
  // The loaded engine's family when it declares references, and whether it
  // needs what is said in a clip (capabilities.reference).
  String? _referenceFamily;
  bool _referenceNeedsTranscript = true;
  String? _activeCodecRuntime;

  /// Bytes of optional release files (the codec's LiteRT export) the shared
  /// install lacks; non-null shows the one-line offer to download them.
  int? _decoderOffer;

  /// Set by the offer's button: the next prepare also fetches optional files.
  bool _fetchDecoder = false;

  /// The device profile this install renders with (#830), from ggtts's
  /// configure step: which optional files an install fetches.
  DeviceProfile? _deviceProfile;

  /// Set by "Optimize for this device": the next prepare configures again.
  bool _reconfigure = false;

  /// While "Optimize for this device" runs: a failure says its reason in the
  /// offer's note (#1301).
  bool _optimizing = false;

  /// Why the last configure failed, shown beside the device profile.
  String? _configureError;

  /// What the last "Optimize for this device" did.
  String? _optimizeNote;

  /// The reader asked to see the whole model card after a model became ready.
  bool _modelExpanded = false;

  /// The voice card names the decoder and the device profile.
  bool _showModelDetails = false;

  /// The text block takes the screen, with one compact bar of read controls.
  bool _focusMode = false;
  bool _playerCollapsed = false;
  ReaderUiPreferences? _readerUi;

  @visibleForTesting
  Future<void> get readerUiSettled => _readerUi?.settled ?? Future.value();

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_readerUi != null) return;
    final open = widget.openReaderUi;
    _readerUi = open != null
        ? ReaderUiPreferences(open)
        : DisplayLanguageScope.maybeOf(context)?.ui ??
              ReaderUiPreferences(displaySettingsStore);
    _readerUiLoad = _loadReaderUi();
    final ui = _readerUi!;
    unawaited(_appUpdates?.start(load: ui.load, save: ui.update));
  }

  /// Updates of the app itself, on Android only.
  late final AppUpdateController? _appUpdates =
      widget.appUpdates ??
      (Platform.isAndroid
          ? AppUpdateController(
              folder: () async => Directory(
                '${(await getTemporaryDirectory()).path}/app-update',
              ),
              mayInterrupt: () {
                final state = WidgetsBinding.instance.lifecycleState;
                final held = !mounted || !_settingsOpening
                    ? 'settings_closed'
                    : _busy
                    ? 'busy'
                    : _benchmarking
                    ? 'benchmark'
                    : _replayActive
                    ? 'replay'
                    : _completedPlayer.currentState?.playing == true
                    ? 'playing'
                    : !appOnScreen(state)
                    ? 'off_screen_${state?.name}'
                    : null;
                if (held != null) logUpdateHeld(held);
                return held == null;
              },
              notice: ModelDownloadNotice.appUpdate,
              words: (update) {
                final strings = appStrings(context);
                return (
                  title: strings.appUpdateVersion('${update.version}'),
                  channel: strings.appUpdateChannel,
                  ready: strings.appUpdateReadyNotice,
                  failed: strings.appUpdateFailedNotice,
                );
              },
            )
          : null);

  /// Marks a Settings button while a newer version of the app is known.
  Widget _settingsIcon(IconData icon) {
    final updates = _appUpdates;
    if (updates == null) return Icon(icon);
    return ListenableBuilder(
      listenable: updates,
      builder: (context, _) => Badge(
        key: const Key('app_update_badge'),
        isLabelVisible: updates.update != null,
        child: Icon(icon),
      ),
    );
  }

  /// The reader's UI preferences: the play area's one-row choice (#1388) and
  /// the reading language (#1391).
  Future<void> _loadReaderUi() async {
    var ui = const <String, Object?>{};
    try {
      ui = await _readerUi!.load();
    } catch (_) {
      // Unreadable preferences leave the play area expanded and no language
      // chosen.
    }
    if (!mounted) return;
    setState(() {
      if (ui['player_collapsed'] == true) _playerCollapsed = true;
      _languageChoice = storedReadLanguage(ui[readLanguagePreference]);
      _languageKnown = true;
      _kept = storedReleases(ui[keptReleasesPreference]);
      if (ui[modelLoadedPreference] == true) _modelLoaded = true;
    });
  }

  /// The language the person chose, for every read (#1391). Null: none chosen.
  String? _languageChoice;

  /// The stored choice has been looked for. A read waits for it, so one asked
  /// for at once is not made in another language.
  bool _languageKnown = false;
  late Future<void> _readerUiLoad;

  /// The catalogue on its way, or null: it names what a release speaks, so a
  /// read or an export waits for it too.
  Future<void>? _catalogLoad;

  bool get _languageSettled => _languageKnown && _catalogLoad == null;
  Future<void> _settleLanguage() async {
    await _readerUiLoad;
    await _catalogLoad;
  }

  /// The person chose Read anyway, with this model and for this choice: a
  /// change of either ends it.
  ({String? model})? _languageWaived;

  /// The last read or export that did not start for its language, while its
  /// message shows, and how to ask for it again.
  ({LanguageStop stop, String error, VoidCallback again})? _languageRefusal;
  final _languageControl = GlobalKey(), _languageActions = GlobalKey();

  /// Speak, Render and the language fit one line of a 360 dp phone with this.
  static const _playPadding = EdgeInsetsDirectional.fromSTEB(12, 0, 16, 0);
  final _errorCard = GlobalKey();
  final _sharedOffer = GlobalKey(), _textInput = GlobalKey();

  ReadLanguage get _language => readLanguageOf(
    schema: _schema,
    capabilities: _caps,
    published: _selectedPublishedModel?.languages,
    newer: newerRelease(_namedRelease, _catalog)?.languages,
    saved: savedLoadLanguage(_settings),
    choice: _languageChoice,
  );

  void _chooseLanguage(String? code) {
    setState(() {
      if (_shownLanguageRefusal != null) _error = null;
      _languageChoice = code;
      _languageWaived = null;
    });
    // A failed save leaves the choice for this session only.
    _readerUi!.update({readLanguagePreference: code}).catchError((Object _) {});
  }

  /// [stop], unless the person chose to read with this model anyway.
  LanguageStop? _standing(LanguageStop? stop) =>
      stop != null && stop.mayGoOn && _languageWaived != null ? null : stop;

  /// Says why a read or an export did not start. One the person cannot pass is
  /// settled in the voice panel, by another language or another model: the panel
  /// opens and focus mode ends.
  void _refuseLanguage(LanguageStop stop, VoidCallback again) {
    setState(() {
      _error = stop.text(
        lookupAppLocalizations(DisplayLanguage.english.locale),
      );
      _languageRefusal = (stop: stop, error: _error!, again: again);
      if (!stop.mayGoOn) {
        _modelExpanded = true;
        _focusMode = false;
      }
    });
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      if (stop.mayGoOn) {
        _bringIntoView(_languageActions);
      } else {
        _bringIntoView(_languageControl);
        _bringIntoView(_errorCard);
      }
    });
  }

  /// Scrolls no further than it takes to show [key] whole or, where it is too
  /// tall, from its start.
  void _bringIntoView(GlobalKey key) {
    for (final policy in const [
      ScrollPositionAlignmentPolicy.keepVisibleAtEnd,
      ScrollPositionAlignmentPolicy.keepVisibleAtStart,
    ]) {
      final at = key.currentContext;
      if (at != null) Scrollable.ensureVisible(at, alignmentPolicy: policy);
    }
  }

  /// The same, once the next frame has laid [key] out.
  void _bringIntoViewNext(GlobalKey key) =>
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _bringIntoView(key);
      });

  /// The language refusal on screen: another error since then replaces it.
  LanguageStop? get _shownLanguageRefusal =>
      _error != null && _languageRefusal?.error == _error
      ? _languageRefusal!.stop
      : null;

  /// What went wrong, in the display language.
  String _shownError(AppLocalizations strings) =>
      _shownLanguageRefusal?.text(strings) ?? _readerMessage(strings, _error!);

  /// Read anyway and Cancel, under a refusal the person may pass.
  Widget? get _languageRefusalActions => _shownLanguageRefusal?.mayGoOn != true
      ? null
      : LanguageStopActions(
          key: _languageActions,
          onReadAnyway: () {
            setState(() {
              _error = null;
              _languageWaived = (model: _modelInUse);
            });
            _languageRefusal!.again();
          },
          onCancel: () => setState(() => _error = null),
        );

  @visibleForTesting
  void foldControls() => _setPlayerCollapsed(true);

  void _setPlayerCollapsed(bool collapsed) {
    // Expanding removes the row, and with it the slider a finger may hold.
    if (!collapsed) _liveSeek?.cancelDrag();
    setState(() => _playerCollapsed = collapsed);
    // A failed save leaves the choice for this session only.
    _readerUi!
        .update({'player_collapsed': collapsed})
        .catchError((Object _) {});
  }

  bool _codecRuntimeRefused = false;

  // The last load or read was refused for its saved `render.scheduler`; the
  // page offers the default (#828 AC3).
  bool _schedulerRefused = false;

  /// The last read stopped because Android's audio was interrupted: the
  /// reader offers Continue reading. Nothing resumes until it is tapped.
  bool _readInterrupted = false;
  bool _prepareStopped = false;
  PrepareCancellation? _prepareCancellation;
  ModelTransferCancellation? _modelTransferCancellation;
  Map<String, Object?>? _sharedModelLoad;

  /// The SHA-256 of each shared model file the prepared load reads through a
  /// descriptor, by load role: the replay key names files by these.
  Map<String, String>? _sharedModelPins, _boundSharedPins;
  (SharedModelInventoryStore, Uri, PublishedModel, PublishedModelFile)?
  _cleanupDecoder;
  bool _replacementDecoderEffective = false;

  /// Playing a finished read's saved audio instead of rendering it (#862).
  bool _replayActive = false;
  Completer<bool>? _replayDone;

  /// The last Speak replayed saved audio; offers Render again.
  bool _replayed = false;

  /// The language of the last read, made or replayed, and of the one that runs
  /// now. Null: it names none.
  String? _replayedLanguage, _readingLanguage;
  bool? _preparedOffline;
  String _status = 'Prepare the model to get started.';

  /// The live read's feeder (#1396), while the read can move.
  SendPort? _liveFeeder;

  /// The live read's back, forward and drag (#1397), with its feeder.
  LiveSeek? _liveSeek;

  /// Asks the live read's feeder where playback is, for its controls. Its
  /// own timer: the page's read ticker stops at first audio (#1397).
  Timer? _liveSeekTimer;
  // The live row's slider, kept across a change of shape (a turn or an
  // unfold), so a drag in progress survives it.
  final _liveSliderKey = GlobalKey();
  // Replies the live controls are waiting for from the feeder.
  final _liveAsks = <ReceivePort>{};

  void _setLiveFeeder(SendPort? feeder) {
    _liveFeeder = feeder;
    // A read that can move keeps the text of what it has played, so a move
    // back can show it (#1397 AC3).
    if (feeder != null) _follower?.keepPresented();
    _liveSeekTimer?.cancel();
    _liveSeekTimer = null;
    _liveSeek?.dispose();
    _liveSeek = null;
    // A question the old feeder will never answer ends now, not at its
    // timeout.
    // Closing a reply removes it from the set, so walk a copy.
    for (final waiting in _liveAsks.toList()) {
      waiting.close();
    }
    _liveAsks.clear();
    if (feeder == null) return;
    final seek = LiveSeek(where: _whereLiveRead, move: moveLiveRead)
      ..addListener(() => _readTick.value++);
    _liveSeek = seek;
    _liveSeekTimer = Timer.periodic(
      const Duration(milliseconds: 250),
      (_) => seek.poll(),
    );
    unawaited(seek.poll());
  }

  /// Where the live read plays, as its feeder reports it; null if it cannot
  /// say.
  Future<LiveWhere?> _whereLiveRead() async {
    final feeder = _liveFeeder;
    if (feeder == null) return null;
    final reply = ReceivePort();
    _liveAsks.add(reply);
    try {
      feeder.send({'where': reply.sendPort});
      return LiveWhere.fromReply(
        await reply.first.timeout(const Duration(seconds: 2)),
      );
    } on TimeoutException {
      return null;
    } on StateError {
      // The feeder went away while asked.
      return null;
    } finally {
      _liveAsks.remove(reply);
      reply.close();
    }
  }

  /// Moves the live read to stream sample [sample]: forward no further than
  /// the newest whole frame on file. The reply is where it plays from, or
  /// null if this read cannot move. Its controls are #1397's.
  @override
  Future<LiveMove?> moveLiveRead(int sample) async {
    final feeder = _liveFeeder;
    if (feeder == null) return null;
    final reply = ReceivePort();
    _liveAsks.add(reply);
    try {
      feeder.send({'move': sample, 'reply': reply.sendPort});
      final answer = await reply.first.timeout(const Duration(seconds: 5));
      if (answer is! Map || answer['sample'] is! int) return null;
      final moved = LiveMove(
        answer['sample'] as int,
        answer['outputFrames'] as int,
        generationEnded: answer['ended'] == true,
        generated: answer['generated'] as int? ?? 0,
      );
      // The highlight follows the move (#1397 AC3).
      final follower = _follower;
      if (follower != null && identical(_liveFeeder, feeder)) {
        follower.moveTo(sample: moved.sample, outputFrames: moved.outputFrames);
        final book = _importedBook;
        if (book != null && mounted) _updateFollowing(book, follower);
      }
      return moved;
    } on TimeoutException {
      return null;
    } on StateError {
      return null;
    } finally {
      _liveAsks.remove(reply);
      reply.close();
    }
  }

  String? _error;
  String? _errorDetails;
  String? _detailsErrorLabel;
  bool _showErrorDetails = false;
  String? _countedText;
  ImportedBook? _countedBook;
  ChapterTextMetrics? _chapterMetrics;
  int? _countedChapter;
  ImportedBook? _visibleChapterBook;
  int? _visibleChapterIndex;
  String? _visibleChapterText;
  int _countedCharacters = 0;
  bool _countedReadable = false;
  String? _speaker;
  PreparedVoice? _clone;

  /// The read's seed (#1308), sent as render.seed_salt; null reads with the
  /// engine's default seeds.
  int? _readSeed;
  final _random = Random();
  PinnedVoiceStore? _pinStore;
  List<PinnedVoice> _pins = const [];

  /// The pinned voice the reader chose, while its voice and seed are unchanged.
  PinnedVoice? _pinned;

  /// The saved clip voices the voice menu lists, for a model that declares
  /// references (#1314).
  List<VoiceReference> _clips = const [];

  Future<void> _loadClips() async {
    if (_referenceFamily == null) {
      if (_clips.isNotEmpty) setState(() => _clips = const []);
      return;
    }
    try {
      final clips = await (await widget.openVoiceStore()).list();
      if (!mounted) return;
      setState(() {
        _clips = clips;
        _voiceMenuRevision++;
      });
    } catch (_) {
      // The menu still offers Manage voices, which reports the error.
    }
  }

  /// Choose a saved clip voice from the menu: it is prepared for the loaded
  /// engine as Manage voices prepares it.
  Future<void> _chooseClip(VoiceReference item) async {
    final family = _referenceFamily;
    if (family == null) return;
    setState(() => _voiceMenuRevision++);
    try {
      final path = await prepareVoiceReference(
        item,
        family == 'qwen3-tts' ? null : writeClipVoiceRecord,
      );
      if (!mounted) return;
      setState(() {
        _clone = (name: item.name, path: path);
        _parkedClone = null;
        _pinned = null;
        _cloneEngine = family;
        _speaker = null;
        _speakerPicked = true;
        _voiceMenuRevision++;
      });
    } catch (_) {
      if (!mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(content: Text(appStrings(context).referencePrepareFailed)),
      );
    }
  }

  bool get _seedAvailable =>
      _schema != null && hasSchemaOption(_schema!, 'render', 'seed_salt');

  bool get _descriptionAvailable => takesDescription(_schema, _caps);

  /// The description a read sends: the field's, on a model that takes one.
  String? get _readDescription {
    if (!_descriptionAvailable) return null;
    final text = _description.text.trim();
    return text.isEmpty ? null : text;
  }

  /// The model in use: the catalog release, or the files' path.
  String? get _modelInUse => _modelOf(_settings);

  String? _modelOf(Map<String, Object?> settings) {
    final published = selectedPublishedModel(settings, _catalog)?.id;
    if (published != null) return published;
    final load = settings['load'];
    final model = load is Map ? load['model'] : null;
    return model is String && model.isNotEmpty ? model : null;
  }

  /// The model a pin belongs to. A release and the one it updates have the same
  /// voices, so a pin belongs to both. It is kept under the newer one's name,
  /// which was the older one's when it was made (#1428).
  String? get _pinModel {
    final model = _modelOf(_saved);
    final release = _catalog.where((row) => row.id == model).firstOrNull;
    return newerRelease(release, _catalog)?.id ?? model;
  }

  Future<void> _loadPins() async {
    try {
      final store = _pinStore ??= await widget.openPinnedVoices();
      final pins = await store.list();
      if (!mounted) return;
      setState(() {
        _pins = pins;
        // A re-prepare of the same model keeps the chosen pin: point it at
        // the reloaded record, or drop it if the record is gone.
        final chosen = _pinned;
        if (chosen != null) {
          final i = pins.indexOf(chosen);
          _pinned = i < 0 ? null : pins[i];
        }
        _voiceMenuRevision++;
      });
    } catch (_) {
      // Pins are a convenience: a store that cannot be read leaves none.
    }
  }

  Future<void> _savePins(List<PinnedVoice> pins) async {
    setState(() {
      _pins = pins;
      _voiceMenuRevision++;
    });
    final store = _pinStore ??= await widget.openPinnedVoices();
    await store.save(pins);
  }

  void _rollSeed() => setState(() {
    _readSeed = rollSeed(_random, current: _readSeed);
    if (_pinned != null) _voiceMenuRevision++;
    _pinned = null;
  });

  /// Whether Roll can play a preview (#1325): a model is ready and its
  /// render options can cap a read's length, so the loaded model reads it.
  bool get _previewAvailable =>
      _caps != null &&
      _schema != null &&
      hasSchemaOption(_schema!, 'render', 'max_read_s');

  /// Roll, then hear a few seconds of the new voice when nothing reads.
  Future<void> _rollAndPreview() async {
    if (_busy) return;
    _rollSeed();
    if (!_previewAvailable) return;
    if (!_languageSettled) await _settleLanguage();
    if (!mounted) return;
    final sentence = previewSentence(
      _language,
      choice: _languageChoice,
      unchosen: appStrings(context).readerPreviewSentence,
    );
    if (sentence != null) await _speak(previewText: sentence);
  }

  void _choosePinned(PinnedVoice pin) => setState(() {
    final clipPath = pin.clipPath;
    _clone = clipPath != null && pin.clipName != null
        ? (name: pin.clipName!, path: clipPath)
        : null;
    _parkedClone = null;
    _speaker = _clone == null ? pin.speaker : null;
    _speakerPicked = true;
    _readSeed = pin.seed;
    _description.text = pin.description ?? '';
    _pinned = pin;
    _voiceMenuRevision++;
  });

  Future<String?> _askPinName(String title, String initial) =>
      showDialog<String>(
        context: context,
        builder: (_) => PinNameDialog(title: title, initial: initial),
      );

  Future<void> _pinVoice() async {
    final seed = _readSeed, model = _pinModel;
    if (seed == null || model == null) return;
    final strings = appStrings(context);
    final voice = _clone?.name ?? _speaker ?? strings.readerModelDefault;
    final name = await _askPinName(
      strings.readerPinVoice,
      strings.readerPinDefaultName(voice, seed),
    );
    if (name == null || !mounted) return;
    // On a model that anchors a read with no voice, the pin keeps the
    // narrator the last read set, so choosing it reads with that voice
    // (#1328).
    String? anchorPath;
    final last = _completedRead?.path;
    final set = last == null ? null : await anchorBeside(last);
    if (set != null && _clone == null && _speaker == null) {
      anchorPath = await keepPinAnchor(set, await _readRoot());
    }
    if (!mounted) return;
    final pin = PinnedVoice(
      name: name,
      model: model,
      seed: seed,
      speaker: _clone == null ? _speaker : null,
      clipName: _clone?.name,
      clipPath: _clone?.path,
      anchorPath: anchorPath,
      description: _readDescription,
    );
    await _savePins([..._pins.where((p) => p != _pinned), pin]);
    if (mounted) {
      setState(() {
        _voiceMenuRevision++;
        _pinned = pin;
      });
    }
  }

  Future<void> _renamePin() async {
    final pin = _pinned;
    if (pin == null) return;
    final strings = appStrings(context);
    final name = await _askPinName(strings.readerRenamePin, pin.name);
    if (name == null || !mounted) return;
    final renamed = pin.renamed(name);
    await _savePins([for (final p in _pins) p == pin ? renamed : p]);
    if (mounted) {
      setState(() {
        _voiceMenuRevision++;
        _pinned = renamed;
      });
    }
  }

  Future<void> _deletePin() async {
    final pin = _pinned;
    if (pin == null) return;
    await _savePins([..._pins.where((p) => p != pin)]);
    await dropPinAnchor(pin.anchorPath);
    if (mounted) {
      setState(() {
        _voiceMenuRevision++;
        _pinned = null;
      });
    }
  }

  /// The voice description field (#1372) on a model that takes one. On one
  /// that does not, nothing, unless a description is set (a pinned voice's, or
  /// one typed for another model): then a line says it is not used.
  Widget _descriptionRow(BuildContext context) {
    final strings = appStrings(context);
    if (!_descriptionAvailable) {
      if (_description.text.trim().isEmpty) return const SizedBox.shrink();
      return Padding(
        padding: const EdgeInsets.only(top: 12),
        child: Text(
          key: const Key('voice_description_none'),
          strings.readerNoVoiceDescription,
          style: Theme.of(context).textTheme.bodySmall,
        ),
      );
    }
    return Padding(
      padding: const EdgeInsets.only(top: 12),
      child: TextField(
        key: const Key('voice_description'),
        controller: _description,
        enabled: !_busy,
        maxLines: 2,
        minLines: 1,
        decoration: InputDecoration(
          labelText: strings.readerVoiceDescription,
          hintText: strings.readerVoiceDescriptionHint,
          border: const OutlineInputBorder(),
        ),
        // A pinned voice is its description too: editing it is a new voice.
        onChanged: (text) {
          final pinned = _pinned;
          if (pinned != null && (pinned.description ?? '') != text.trim()) {
            setState(() {
              _pinned = null;
              _voiceMenuRevision++;
            });
          }
        },
      ),
    );
  }

  Widget _seedRow(BuildContext context) {
    final strings = appStrings(context);
    final seed = _readSeed;
    final pinned = _pinned;
    return Padding(
      key: const Key('seed_row'),
      padding: const EdgeInsets.only(top: 12),
      child: Wrap(
        spacing: 8,
        runSpacing: 4,
        crossAxisAlignment: WrapCrossAlignment.center,
        children: [
          Text(
            key: const Key('read_seed'),
            pinned != null
                ? strings.readerPinnedSeed(pinned.name, pinned.seed)
                : seed == null
                ? strings.readerSeedDefault
                : strings.readerSeed(seed),
          ),
          OutlinedButton.icon(
            key: const Key('roll_seed'),
            onPressed: _busy ? null : _rollAndPreview,
            icon: const Icon(Icons.casino_outlined),
            label: Text(strings.readerRollSeed),
          ),
          if (pinned == null)
            OutlinedButton.icon(
              key: const Key('pin_voice'),
              onPressed: _busy || seed == null || _pinModel == null
                  ? null
                  : () => unawaited(_pinVoice()),
              icon: const Icon(Icons.push_pin_outlined),
              label: Text(strings.readerPinVoice),
            )
          else ...[
            TextButton(
              key: const Key('rename_pin'),
              onPressed: _busy ? null : () => unawaited(_renamePin()),
              child: Text(strings.readerRenamePin),
            ),
            TextButton(
              key: const Key('delete_pin'),
              onPressed: _busy ? null : () => unawaited(_deletePin()),
              child: Text(strings.readerDeletePin),
            ),
          ],
          if (seed != null &&
              (widget.offlineExportEnabledOverride ??
                  (Platform.isWindows || Platform.isAndroid)))
            Text(
              strings.readerSeedExportNote,
              style: Theme.of(context).textTheme.bodySmall,
            ),
        ],
      ),
    );
  }

  /// The engine [_clone] was prepared for: a saved reference is prepared in
  /// the form the loaded engine reads.
  String _cloneEngine = 'qwen3-tts';

  /// A clip voice a load of another engine family set aside (#1258); a load
  /// of [_cloneEngine]'s family selects it again.
  PreparedVoice? _parkedClone;

  void _applyClone(Map<String, Object?> document) {
    if (_clone case final clone?) _applyCloneAt(document, clone.path);
  }

  void _applyCloneAt(Map<String, Object?> document, String clone) {
    final load = document['load'] as Map;
    if (!{null, 'auto', _cloneEngine}.contains(load['engine'])) {
      throw StateError(
        'Select a ${engineLabel(_cloneEngine)} model to use this voice.',
      );
    }
    load.remove('speaker');
    load['engine'] = _cloneEngine;
    load['voice'] = clone;
  }

  // Recreate the form field after choosing its action row. This restores the
  // displayed speaker without firing a second selection or dirtying settings.
  int _voiceMenuRevision = 0;

  Future<void> _openVoiceReferences() async {
    setState(() => _voiceMenuRevision++);
    try {
      final store = await widget.openVoiceStore();
      if (!mounted) return;
      // An engine other than Qwen3-TTS that declares references clones from
      // the saved clip itself; Qwen3-TTS reads a voice its encoder prepared.
      final family = _referenceFamily ?? 'qwen3-tts';
      final selected = await Navigator.of(context).push<PreparedVoice>(
        MaterialPageRoute(
          builder: (_) => VoiceReferencesPage(
            store: store,
            sound: () => ReferenceAudio(sampleRate: _referenceRate),
            transcriptRequired: _referenceNeedsTranscript,
            prepareVoice: family == 'qwen3-tts' ? null : writeClipVoiceRecord,
          ),
        ),
      );
      if (!mounted) return;
      // Manage voices may have added or deleted clips the menu lists.
      unawaited(_loadClips());
      final previous = _clone;
      if (selected == null &&
          (previous == null || await File(previous.path).exists())) {
        return;
      }
      if (!mounted) return;
      // Each saved reference has its own immutable prepared path. The next
      // read changes load.voice and ResidentModel replaces the native handle.
      // Full invalidation would also close the files in _sharedModelLoad.
      setState(() {
        _clone = selected;
        _parkedClone = null;
        _pinned = null;
        if (selected != null) _cloneEngine = family;
        _speaker = null;
        _speakerPicked = true;
        _voiceMenuRevision++;
      });
    } catch (_) {
      if (!mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(content: Text(appStrings(context).referenceError)),
      );
    }
  }

  /// Whether the reader chose the voice on this page (Model default counts).
  bool _speakerPicked = false;

  /// The voice the saved settings held when the model was last prepared.
  String? _savedSpeakerSeen;
  String? _streamChoice;
  bool _savingStreamChoice = false;
  Map<String, Object?>? _schema;
  Map<String, Object?>? _caps;
  bool _supportsEvidence = false;
  ReadingFollower? _follower;
  EvidenceTextRange? _followingRange;
  bool _followReading = true;
  bool _followingGeneration = false;
  bool _followingHandoff = false;
  bool _followObservationFresh = false;

  /// The settings as they are stored.
  Map<String, Object?> _saved = {};

  /// The releases that were installed under a name which has moved to a newer
  /// one, by that name (#1428). The person goes on with those files until they
  /// take the update, and their stored settings stay as they are.
  Map<String, String> _kept = const {};

  /// The older release in use where the settings name the newer.
  ReleaseStandIn? _standIn;

  /// The release the person asked for by choosing it now: it alone is prepared,
  /// with no older one in its place, until it has loaded or its update ended.
  String? _wanted;

  /// What [_kept] says of the release being prepared once it has loaded: the
  /// name, and the older release it goes on with or null.
  (String, String?)? _toKeep;

  /// The interrupted download was an update: Resume goes on with it.
  bool _updateInterrupted = false;

  /// The settings in use: the stored ones, with the older release's name where
  /// it stands in.
  Map<String, Object?> get _settings {
    final older = _standIn?.older;
    return older == null ||
            namedRelease(_saved, _catalog)?.id != _standIn!.newer ||
            !_catalog.any((model) => model.id == older)
        ? _saved
        : withModel(_saved, older);
  }

  bool _settingsKnown = false;
  List<PublishedModel> _catalog = legacyModels;
  SavedReads? _library;
  String? _pendingToken;
  ({String token, String path, String? language})? _completedRead;
  var _completedPlayer = GlobalKey<CompletedReadPlayerState>();

  /// What [_completedRead] says.
  String? _completedText;

  /// A finished read whose file is gone or is no audio, as Play found.
  ({String token, String path, String? language})? _lostRead;

  /// Play leads where the page has a finished read of what it shows, saved or
  /// not and heard or not (#1559). Else Speak does, also beside the player of an
  /// earlier text.
  bool get _playLeads =>
      _completedRead != null &&
      !_readLost &&
      (_chapterPlayed ||
          _completedText ==
              (_hasBookView
                  ? _currentChapterText(_importedBook!)
                  : _text.text));
  bool get _readLost => _completedRead != null && _completedRead == _lostRead;

  /// Takes the place of the player of a read that cannot be played.
  Widget _lostReadNotice(AppLocalizations strings) => Semantics(
    liveRegion: true,
    child: Text(
      strings.playerLost,
      key: const Key('player_lost'),
      style: TextStyle(color: Theme.of(context).colorScheme.error),
    ),
  );

  void _loseRead(({String token, String path, String? language}) read) {
    if (!mounted || _completedRead != read) return;
    setState(() {
      _lostRead = read;
      _forgetChapterAudio([read.token]);
    });
  }

  /// Shows the player of a finished read, made in [language]. A read that ends
  /// early leaves the one before it here, so it does not follow the last read's.
  void _selectCompletedRead(String token, String path, String? language) {
    final next = (token: token, path: path, language: language);
    if (_completedRead == next) return;
    _completedPlayer = GlobalKey<CompletedReadPlayerState>();
    _completedRead = next;
  }

  /// The recordings of the open book's chapters (#1520).
  ImportedBook? _audioBook;
  String _audioBookId = '';
  Map<int, ChapterAudio> _chapterAudio = {};

  String _idOfBook(ImportedBook book) {
    if (!identical(book, _audioBook)) {
      _audioBook = book;
      _audioBookId = bookIdOf(book.text);
      _chapterAudio = {};
    }
    return _audioBookId;
  }

  /// Whether the player on screen is the open chapter's own.
  bool get _chapterPlayed {
    final read = _completedRead;
    return read != null &&
        !_readLost &&
        identical(_importedBook, _audioBook) &&
        _chapterAudio[_chapter]?.token == read.token;
  }

  /// Looks for the recordings that [book] has. [again] after the library may
  /// have changed: what it holds then replaces what was known.
  Future<void> _findBookAudio(ImportedBook book, {bool again = false}) async {
    try {
      final id = _idOfBook(book);
      final found = await findChapterAudio(SavedReads(await _readRoot()), id);
      if (!mounted || !identical(book, _audioBook)) return;
      setState(() {
        final known = _chapterAudio;
        // A chapter read since then has the newer recording.
        _chapterAudio = again ? {...found} : {...found, ...known};
        if (!identical(book, _importedBook) || _busy) return;
        // An unsaved read of a text keeps its player and its Save
        // until a chapter is chosen.
        final own =
            _pendingToken == null ||
            known.values.any((audio) => audio.token == _pendingToken);
        if (own) _showChapterAudio();
      });
    } catch (_) {
      // Without the library no chapter is marked; reading works as before.
    }
  }

  /// The player belongs to its chapter: shows the recording of the chapter on
  /// screen, or none.
  void _showChapterAudio() {
    final audio = identical(_importedBook, _audioBook)
        ? _chapterAudio[_chapter]
        : null;
    if (audio == null) {
      _completedRead = null;
      _pendingToken = null;
    } else {
      _selectCompletedRead(audio.token, audio.path, audio.language);
      _completedText = _currentChapterText(_importedBook!);
      _pendingToken = audio.pending ? audio.token : null;
    }
  }

  void _forgetChapterAudio(Iterable<String> tokens) =>
      _chapterAudio.removeWhere((_, audio) => tokens.contains(audio.token));

  int? _pendingCount;
  String? _pendingError;
  int _pendingScanGeneration = 0;
  SharedTextInbox? _sharedInbox;
  String? _sharedPending;
  /// Why the last text from another app was not taken. Apart from [_error],
  /// which preparing the model clears: the refused text may have opened the
  /// app.
  String? _sharedRefusal;
  final _sharedRefused = GlobalKey();
  bool _sharedPolling = false;
  bool _sharedRepoll = false;
  final _diagnosticBoundary = GlobalKey();
  final _diagnosticChapterBoundary = GlobalKey();
  final _diagnosticSettingsBoundary = GlobalKey();
  bool _chapterPickerOpen = false;
  bool _settingsOpening = false;
  DiagnosticsServer? _diagnostics;
  AudioPlayer? _diagnosticPlayer;
  SavedRead? _diagnosticSaved;
  final List<String> _diagnosticTimings = [];
  BufferDiagnostics? _bufferSnapshot;
  bool _bufferSnapshotUnavailable = false;
  int? _bufferRate;
  int _bufferSnapshotSequence = 0;
  Map<String, Object?>? _diagnosticEvidence;
  final List<DeliveryTiming> _deliveryTimings = [];
  int? _plannedPieces, _generationEndMs, _planStreamStartUs;
  final List<String> _readTimingEvents = [];
  String? _readTimingUnavailableReason;

  /// The current read reached its end (#850): set only where the queue is
  /// marked completed, cleared when a read starts. Anything else (running,
  /// stopped, failed) makes the timing panel's RTF line partial.
  bool _readCompleted = false;
  bool _benchmarking = false;
  bool _benchmarkCancel = false;
  int? _benchmarkStartUs, _benchmarkEndUs;
  Map<String, Object?>? _benchmarkOptions;
  bool _showEngineDetails = false;
  bool _playbackDiagnostics = false;
  String _diagnosticInputText = '';
  String _diagnosticClipType = 'Reader input';
  String _diagnosticSource = 'Reader input · source unavailable';
  String? _diagnosticFixtureId;
  String? _diagnosticModel;
  int? _diagnosticAttempt;
  String? _activeBenchmarkFixtureId;
  String? _activeBenchmarkSource;
  String? _activeBenchmarkModel;
  ImportedBook? _importedBook;
  int _chapter = 0;

  /// The reading goes on by itself, chapter by chapter, each its own recording
  /// (#1521).
  bool _readToEnd = false;

  /// Stop was pressed during the read: no chapter follows it, also where the
  /// press came as the read ended by itself.
  bool _endHere = false;
  bool _countedToEnd = false;
  ImportedBook? _restartBook;
  int? _restartChapter;
  int? _activeStartChapter;

  /// The chapter on screen when the read, preview or benchmark now running
  /// began, or null. Until it ends, [_pendingToken] is its own.
  int? _turnChapter;
  Stopwatch? _readClock;
  int? _readStartMonoUs;
  Duration? _loadedAfter;
  Duration? _nativeLoadDuration;
  bool? _modelReused;
  Duration? _firstAudioAfter;
  Timer? _readTicker;
  final _readTick = ValueNotifier<int>(0);
  bool _silentRead = false;
  int? _silentGenerationMs, _silentAudioMs;
  int _silentPieces = 0;

  /// Pieces delivered in the live read, uncapped (#1388).
  int _livePieces = 0;

  /// The status was last written by a preparation or an export, whose outcome
  /// (stopped, failed, saved) the collapsed play area keeps in view (#1388).
  bool _workStatus = false;

  void _updateTextCounts() {
    final text = _text.text;
    final book = _importedBook;
    if (!identical(book, _countedBook)) _chapterMetrics = null;
    if (book == null) {
      _visibleChapterBook = null;
      _visibleChapterIndex = null;
      _visibleChapterText = null;
    }
    if (identical(text, _countedText) &&
        identical(book, _countedBook) &&
        (book == null ||
            (_countedChapter == _chapter && _countedToEnd == _readToEnd)))
      return;
    _countedText = text;
    _countedBook = book;
    _countedChapter = book == null ? null : _chapter;
    _countedToEnd = _readToEnd;
    if (book != null &&
        book.chapterOffsets.isNotEmpty &&
        book.chapterOffsets.length == book.chapterTitles.length) {
      if (_readToEnd) {
        // Only continuous reading needs an index over the rest of the book.
        final metrics = _chapterMetrics ??= ChapterTextMetrics(book);
        _countedCharacters = metrics.characters[_chapter];
        _countedReadable = metrics.readable[_chapter];
        return;
      }
      final chapter = _currentChapterText(book);
      _countedCharacters = chapter.runes.length;
      _countedReadable = chapter.trim().isNotEmpty;
      return;
    }
    _countedCharacters = text.runes.length;
    _countedReadable = text.trim().isNotEmpty;
  }

  /// The book's chapter on view, following the spoken range while the reader
  /// follows it. Normal and focus mode build the same view.
  Widget _chapterView(ImportedBook book) => BookChapterView(
    key: ValueKey((book, _chapter)),
    text: _currentChapterText(book),
    highlightStart: _followReading && _followingRange != null
        ? _followingRange!.start - book.chapterOffsets[_chapter]
        : null,
    highlightEnd: _followReading && _followingRange != null
        ? _followingRange!.end - book.chapterOffsets[_chapter]
        : null,
    onUserBrowse: _follower != null && _followReading
        ? () => setState(() => _followReading = false)
        : null,
  );

  bool get _hasBookView =>
      _importedBook != null &&
      _importedBook!.chapterOffsets.length ==
          _importedBook!.chapterTitles.length;

  bool get _hasReadableText => _hasBookView || _text.text.trim().isNotEmpty;

  /// The text block's height. Collapsed, it takes at least 60% of the screen
  /// (#1388), less what keeps 48 dp of the page in view above the play row so
  /// the page can still be scrolled. Expanded, it keeps its earlier share.
  double _textBlockHeight(BuildContext context) {
    final size = MediaQuery.sizeOf(context);
    if (!_playerCollapsed) return (size.height * .46).clamp(240.0, 540.0);
    // The page's own height: what the app bar, the play row, system bars and
    // the keyboard leave. Keep 48 dp of page in view beside the text block's
    // padding, and never less than a few lines of text.
    final page = _pageHeight ?? size.height * .62 + 80;
    return max(160.0, page - 48 - 32);
  }

  /// The most a typed text takes while the controls are folded: what the page
  /// shows together with the card's title and the character count (#1514).
  /// A shorter text takes only the lines it has.
  double get _typedTextRoom => max(160.0, (_pageHeight ?? 400) - 176);

  /// Speak, Render and the reading language: equal halves and a button of the
  /// same height beside them, or wrapped where the words need more room.
  Widget _readButtons(AppLocalizations strings, ReadLanguage language) {
    final colors = Theme.of(context).colorScheme;
    final ready = _mayRead;
    const size = Size(64, 48);
    final speak = Tooltip(
      message: strings.readerSpeakHint,
      child: FilledButton.icon(
        style: !_playLeads
            ? FilledButton.styleFrom(padding: _playPadding, minimumSize: size)
            : FilledButton.styleFrom(
                padding: _playPadding,
                minimumSize: size,
                backgroundColor: colors.secondaryContainer,
                foregroundColor: colors.onSecondaryContainer,
              ),
        onPressed: ready ? _readFirst : null,
        icon: const Icon(Icons.volume_up_outlined),
        label: Text(strings.readerSpeak),
      ),
    );
    final render = Tooltip(
      message: strings.readerRenderHint,
      child: OutlinedButton.icon(
        style: OutlinedButton.styleFrom(
          padding: _playPadding,
          minimumSize: size,
        ),
        onPressed: ready ? () => _readFirst(silent: true) : null,
        icon: const Icon(Icons.multitrack_audio),
        label: Text(strings.readerRender),
      ),
    );
    // The whole control is in the voice panel, which is folded as a rule.
    final code = language.selectable && language.shown != null
        ? ReaderLanguageCode(
            language: language,
            enabled: _languageKnown && !_busy && !_benchmarking,
            onChoose: _chooseLanguage,
          )
        : null;
    return LayoutBuilder(
      builder: (context, constraints) {
        // Two labels and the code fit one row from 300 dp, in larger text from
        // as much more.
        if (constraints.maxWidth / MediaQuery.textScalerOf(context).scale(1) <
            300) {
          return Wrap(
            spacing: 8,
            runSpacing: 8,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [speak, render, ?code],
          );
        }
        return Align(
          heightFactor: 1,
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 560),
            child: Row(
              children: [
                Expanded(child: speak),
                const SizedBox(width: 12),
                Expanded(child: render),
                if (code != null) ...[const SizedBox(width: 12), code],
              ],
            ),
          ),
        );
      },
    );
  }

  /// The reader page's height at its last layout, for [_textBlockHeight].
  double? _pageHeight;

  /// The play area as one row (#1388): the completed read's player, or the same
  /// row for a read still being made, with Stop and the expand button. An
  /// error, an unsaved read and the progress of a preparation, download or
  /// export stay visible below it; everything else is one tap away.
  Widget _collapsedPlayArea(BuildContext context, AppLocalizations strings) {
    final colors = Theme.of(context).colorScheme;
    final small = Theme.of(context).textTheme.bodySmall;
    final expand = IconButton(
      key: const Key('player_expand'),
      tooltip: strings.playerExpand,
      onPressed: () => _setPlayerCollapsed(false),
      icon: const Icon(Icons.expand_less),
    );
    final completed = _completedRead;
    final showCompleted =
        completed != null && !_readLost && !_locked && !_benchmarking;
    final live = _busy && _control != null;
    final exporting = _offlineExport != null;
    // An unsaved read keeps Save read (badged: not saved yet) and Discard
    // read in the row itself, so the row stays one block.
    final unsaved = [
      if (_pendingToken != null && !_replayActive) ...[
        if (!_readLost)
          IconButton(
            key: const Key('collapsed_save'),
            tooltip: strings.readerSaveRead,
            onPressed: _locked ? null : _saveRead,
            icon: Badge(
              key: const Key('collapsed_unsaved'),
              smallSize: 8,
              child: Semantics(
                label: strings.playerUnsaved,
                child: const Icon(Icons.save_outlined),
              ),
          ),
        ),
        IconButton(
          key: const Key('collapsed_discard'),
          tooltip: strings.readerDiscardRead,
          onPressed: _locked ? null : _discardRead,
          icon: const Icon(Icons.delete_outline),
        ),
      ],
    ];
    final canSpeak =
        !_busy && !_savingStreamChoice && _caps != null && _countedReadable;
    // Too narrow for the three controls, Save, Discard, Stop and expand on one
    // line: Save and Discard take their own line below the row.
    final narrow =
        MediaQuery.sizeOf(context).width - 8 <
        48.0 * (3 + CompactPlayerRow.reservedTrailing);
    final otherRow = AnimatedBuilder(
      animation: _readTick,
      builder: (context, _) {
        final done = _silentRead ? _silentPieces : _livePieces;
        // A plan the read has outgrown is no longer a total.
        final planned = _plannedPieces;
        final total = planned != null && planned >= done ? planned : null;
        final pausable = live && !_silentRead;
        final canPause =
            pausable &&
            _audioReady &&
            !_controlPending &&
            !_gate.stopRequested &&
            !_gate.terminal;
        final idle = !_busy && !_replayActive && !_preparing && !exporting;
        // The count, bar and label belong to a read being made, and to
        // nothing else that keeps the reader busy.
        final making = live && !_preparing && !exporting && !_replayActive;
        // Stop is always in the row, enabled for whatever is running.
        VoidCallback? stop;
        var stopTooltip = strings.readerStop;
        if (_preparing) {
          stopTooltip = strings.readerStopPreparation;
          if (!_prepareStopped) stop = _stopPreparation;
        } else if (exporting) {
          stopTooltip = strings.readerStopExport;
          if (!_offlineExportStopRequested) stop = _stopOfflineExport;
        } else if (_replayActive) {
          stop = _stopReplay;
        } else if (live && _cancellable) {
          if (_canStop) stop = () => _stopRead();
        } else if (live) {
          stopTooltip = strings.readerStopUnsupported;
        }
        // Back, forward and drag move within the part already made (#1397).
        final seek = _liveSeek;
        final moving =
            making &&
            seek != null &&
            seek.ready &&
            !_gate.stopRequested &&
            !_gate.terminal;
        if (moving) seek.plan(done, total);
        String clock(num sample) => playerClock(
          strings,
          Duration(microseconds: (sample * 1000000 / seek!.rate).round()),
        );
        return CompactPlayerRow(
          sliderKey: _liveSliderKey,
          message:
              idle &&
                  _error == null &&
                  const {'Read stopped.', 'Replay stopped.'}.contains(_status)
              ? _displayReaderStatus()
              : null,
          playing: (pausable && !_paused) || _replayActive,
          playTooltip: _replayActive
              ? strings.readerPause
              : pausable
              ? (_paused ? strings.readerResume : strings.readerPause)
              : strings.readerSpeak,
          onPlay: idle
              ? (canSpeak ? _speak : null)
              : canPause
              ? _togglePause
              : null,
          onBack: moving ? seek.back : null,
          onForward: moving ? seek.forward : null,
          // With no total the bar stays empty rather than full.
          position: moving
              ? seek.shown.toDouble()
              : making && total != null
              ? done.toDouble()
              : 0,
          max: moving
              ? seek.end.toDouble()
              : making
              ? total?.toDouble() ?? 0
              : 0,
          ready: moving ? seek.readyEnd.toDouble() : null,
          onSeeking: moving ? (value) => seek.seeking(value.round()) : null,
          onSeek: moving ? (value) => seek.seek(value.round()) : null,
          positionLabel: moving
              ? strings.playerLiveSeek
              : making
              ? strings.playerLivePosition
              : strings.playerNothingPlaying,
          positionText: moving
              ? (value) => strings.playerLiveSeekValue(
                  clock(value),
                  clock(seek.readyEnd),
                )
              : null,
          time: moving
              ? strings.playerTimeDisplay(
                  clock(seek.shown),
                  clock(seek.readyEnd),
                )
              : making
              ? strings.playerLiveProgress(done, total?.toString() ?? '?')
              : '',
          timeSemantics: moving
              ? strings.playerLiveTimeSemantics(
                  clock(seek.shown),
                  clock(seek.readyEnd),
                )
              : null,
          trailing: [
            if (!narrow) ...unsaved,
            IconButton(
              key: const Key('player_stop'),
              tooltip: stopTooltip,
              onPressed: stop,
              icon: const Icon(Icons.stop),
            ),
            expand,
          ],
        );
      },
    );
    final download = _downloadProgress;
    // A preparation, a download or an export shows its progress here; so does
    // what the last one left (stopped, failed to finish). A read shows its
    // progress in the row, so it adds no line that would move it.
    final working =
        _error == null &&
        (_preparing ||
            exporting ||
            // The row itself says it where it has no player.
            (showCompleted && !_busy && _status == 'Read stopped.') ||
            (_workStatus &&
                !_busy &&
                !_replayActive &&
                _status != 'Model ready.'));
    return Align(
      alignment: Alignment.topCenter,
      heightFactor: 1,
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 960),
        child: Padding(
          key: const Key('collapsed_play_area'),
          padding: const EdgeInsets.fromLTRB(4, 2, 4, 2),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              if (completed != null)
                Offstage(
                  offstage: !showCompleted,
                  child: CompletedReadPlayer(
                    key: _completedPlayer,
                    onEnded: _recordingEnded,
                    notice: widget.readPlaybackNotice,
                    onLost: () => _loseRead(completed),
                    createAudio: widget.completedAudioForTesting,
                    path: completed.path,
                    language: completed.language,
                    enabled: showCompleted,
                    leads: _playLeads,
                    trailing: [
                      // The page's text has changed: reading it leads.
                      if (!_playLeads)
                        IconButton.filled(
                          key: const Key('collapsed_speak'),
                          tooltip: strings.readerSpeak,
                          onPressed: _mayRead ? _readFirst : null,
                          icon: const Icon(Icons.volume_up_outlined),
                        ),
                      if (!narrow) ...unsaved,
                      expand,
                    ],
                  ),
                ),
              if (!showCompleted) ...[
                // As above a finished read, so the row keeps its height when
                // the read ends.
                if (_readingLanguage case final language?)
                  ReadInLanguage(language),
                otherRow,
              ],
              if (narrow && unsaved.isNotEmpty)
                Row(
                  key: const Key('collapsed_unsaved_line'),
                  mainAxisAlignment: MainAxisAlignment.end,
                  children: unsaved,
                ),
              if (_readLost && !_locked && !_benchmarking)
                Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 12),
                  child: _lostReadNotice(strings),
                ),
              if (working)
                Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 12),
                  child: Semantics(
                    key: const Key('collapsed_status'),
                    container: true,
                    liveRegion: true,
                    child: Text(
                      [
                        _displayReaderStatus(),
                        if (_preparing && download != null)
                          '${download.percent}%',
                      ].join(' · '),
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                      style: small,
                    ),
                  ),
                ),
              if (_error != null)
                Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 12),
                  child: Semantics(
                    liveRegion: true,
                    child: Text(
                      _shownError(strings),
                      key: const Key('collapsed_error'),
                      // A language refusal says what to do: it is not cut.
                      maxLines: _shownLanguageRefusal == null ? 2 : null,
                      overflow: _shownLanguageRefusal == null
                          ? TextOverflow.ellipsis
                          : null,
                      style: small?.copyWith(color: colors.error),
                    ),
                  ),
                ),
              if (_languageRefusalActions case final actions?)
                Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 12),
                  child: actions,
                ),
            ],
          ),
        ),
      ),
    );
  }

  /// The page before the first model (#1560): the setup card alone. The text and
  /// what another app shared wait, and are there once a model is ready.
  Widget _setupPage(AppLocalizations strings, AppBar appBar) {
    final model = _selectedPublishedModel;
    final download = _downloadProgress;
    final (action, onAction) = _missingCachedModel
        ? (
            _sharedFolderChosen
                ? strings.readerDownloadMissing
                : strings.readerDownloadModel,
            _downloadModel,
          )
        : _interruptedDownload
        ? (strings.readerResumeDownload, _downloadModel)
        : _mayDownload
        ? (strings.readerDownloadModel, _downloadModel)
        : (strings.readerRetryPreparation, () => _prepare(offline: true));
    return Scaffold(
      backgroundColor: Theme.of(context).colorScheme.surface,
      appBar: appBar,
      body: SingleChildScrollView(
        key: const Key('reader_content'),
        child: SafeArea(
          top: false,
          minimum: const EdgeInsets.all(16),
          child: Center(
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 560),
              child: ModelOnboardingCard(
                key: const Key('model_panel'),
                model: !_settingsKnown
                    ? null
                    : model?.displayTitle(strings, stacked: true) ??
                          strings.readerCustomModel,
                size: model == null
                    ? null
                    : strings.readerModelSize(
                        (_missingBytes(model) / 1000000000).toStringAsFixed(2),
                      ),
                notice: _error == _preparationFailed && _mayDownload
                    ? strings.readerSetupFailed
                    : _error != null
                    ? _shownError(strings)
                    : _noFolder && !_sharedFolderChosen
                    ? strings.readerSetupNoFolder
                    : _prepareStopped && _mayDownload
                    ? strings.readerSetupStopped
                    : _missingCachedModel && !_sharedFolderChosen
                    ? null
                    : _displayReaderStatus(),
                textWaits: _sharedPending != null,
                refusedText: _sharedRefusal == null
                    ? null
                    : _readerMessage(strings, _sharedRefusal!),
                onDismissRefusal: () => setState(() => _sharedRefusal = null),
                inFolder: _sharedInstall,
                failed: _error != null,
                details: _error != null && _error == _detailsErrorLabel
                    ? _errorDetails
                    : null,
                progress: !_preparing
                    ? null
                    : (
                        status: _displayReaderStatus(),
                        share: download == null ? null : download.percent / 100,
                        percent: download == null
                            ? null
                            : '${download.percent}%',
                        size: download == null
                            ? null
                            : (download.whole
                                  ? strings.readerDownloadWhole
                                  : strings.readerDownloadFile)(
                                download.completedMb.toStringAsFixed(0),
                                download.totalMb.toStringAsFixed(0),
                              ),
                        speed: download == null || download.speedMb <= 0
                            ? null
                            : strings.readerDownloadRate(
                                download.speedMb.toStringAsFixed(1),
                              ),
                      ),
                stopLabel: download?.whole == true
                    ? strings.readerStopDownload
                    : strings.readerStopPreparation,
                onStop: _prepareStopped ? null : _stopPreparation,
                actionLabel: action,
                onAction: _busy ? null : onAction,
                onUseFolder: _busy ? null : _changeSharedFolder,
                onChooseModel: _busy ? null : _openSettings,
              ),
            ),
          ),
        ),
      ),
    );
  }

  /// Focus mode (#1300): the text block and one compact bar with Speak or
  /// Render, pause and resume, the position and Stop. Model, voice and engine
  /// selection are hidden. One tap on the bar's close control, or Back, leaves.
  Widget _focusPage(BuildContext context, AppLocalizations strings) {
    final colors = Theme.of(context).colorScheme;
    final type = Theme.of(context).textTheme;
    final book = _hasBookView ? _importedBook : null;
    final text = book == null
        ? BookChapterView(
            key: const ValueKey('focus_passage'),
            text: _text.text,
          )
        : _chapterView(book);
    final idle = !_preparing && !_replayActive && !(_busy && _control != null);
    final canSpeak =
        !_busy && !_savingStreamChoice && _caps != null && _countedReadable;
    final bar = Wrap(
      key: const Key('focus_bar'),
      spacing: 4,
      crossAxisAlignment: WrapCrossAlignment.center,
      children: [
        if (idle) ...[
          FilledButton.icon(
            key: const Key('focus_speak'),
            style: _playLeads
                ? FilledButton.styleFrom(
                    backgroundColor: colors.secondaryContainer,
                    foregroundColor: colors.onSecondaryContainer,
                  )
                : null,
            onPressed: canSpeak ? _speak : null,
            icon: const Icon(Icons.volume_up_outlined),
            label: Text(strings.readerSpeak),
          ),
          IconButton(
            key: const Key('focus_render'),
            tooltip: strings.readerRender,
            onPressed: canSpeak ? () => _speak(silent: true) : null,
            icon: const Icon(Icons.multitrack_audio),
          ),
        ],
        if (_busy && _control != null && !_silentRead)
          IconButton(
            key: const Key('focus_pause'),
            tooltip: _paused ? strings.readerResume : strings.readerPause,
            onPressed:
                _audioReady &&
                    !_controlPending &&
                    !_gate.stopRequested &&
                    !_gate.terminal
                ? _togglePause
                : null,
            icon: Icon(_paused ? Icons.play_arrow : Icons.pause),
          ),
        if (_busy && _control != null && _cancellable)
          IconButton(
            key: const Key('focus_stop'),
            tooltip: strings.readerStop,
            onPressed: _canStop ? () => _stopRead() : null,
            icon: const Icon(Icons.stop),
          ),
        if (_replayActive)
          IconButton(
            key: const Key('focus_stop_replay'),
            tooltip: strings.readerStop,
            onPressed: _stopReplay,
            icon: const Icon(Icons.stop),
          ),
      ],
    );
    // A chapter that has audio is played, not made again: its player takes the
    // place of Speak and Render (#1520).
    final played = book != null && _chapterPlayed && !_busy && !_benchmarking;
    final exit = IconButton(
      key: const Key('leave_focus'),
      tooltip: strings.readerLeaveFocus,
      onPressed: () => setState(() => _focusMode = false),
      icon: const Icon(Icons.fullscreen_exit),
    );
    final position = AnimatedBuilder(
      animation: _readTick,
      builder: (context, _) => Text(
        !_silentRead &&
                _readLive &&
                !_gate.stopRequested &&
                _deliveryTimings.length < maxDeliveries
            ? readProgress(
                _deliveryTimings.length,
                _plannedPieces,
                _paused ? null : _generationEndMs,
                _planStreamStartUs == null
                    ? null
                    : (Timeline.now - _planStreamStartUs!) ~/ 1000,
                strings: strings,
              )
            : strings.readerCharacters(_countedCharacters),
        key: const Key('focus_position'),
        maxLines: 1,
        overflow: TextOverflow.ellipsis,
        style: type.bodySmall,
      ),
    );
    return PopScope(
      canPop: false,
      onPopInvokedWithResult: (didPop, _) {
        if (!didPop) setState(() => _focusMode = false);
      },
      child: Scaffold(
        key: const Key('focus_mode'),
        backgroundColor: colors.surface,
        body: SafeArea(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Expanded(
                child: Padding(
                  key: const Key('focus_text'),
                  padding: const EdgeInsets.fromLTRB(16, 12, 16, 8),
                  child: text,
                ),
              ),
              DecoratedBox(
                decoration: BoxDecoration(
                  color: colors.surfaceContainerHigh,
                  border: Border(top: BorderSide(color: colors.outlineVariant)),
                ),
                child: Padding(
                  padding: const EdgeInsets.fromLTRB(8, 4, 4, 4),
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      if (_completedRead case final read?)
                        Offstage(
                          offstage: _locked || _benchmarking || _readLost,
                          child: CompletedReadPlayer(
                            key: _completedPlayer,
                            onLost: () => _loseRead(read),
                            onEnded: _recordingEnded,
                            notice: widget.readPlaybackNotice,
                            createAudio: widget.completedAudioForTesting,
                            path: read.path,
                            language: read.language,
                            enabled: !_locked && !_benchmarking,
                            leads: _playLeads,
                          ),
                        ),
                      if (_readLost && !_locked && !_benchmarking)
                        _lostReadNotice(strings),
                      if (_error != null)
                        Text(
                          _shownLanguageRefusal?.text(strings) ?? _error!,
                          key: const Key('focus_error'),
                          maxLines: _shownLanguageRefusal == null ? 2 : null,
                          overflow: _shownLanguageRefusal == null
                              ? TextOverflow.ellipsis
                              : null,
                          style: type.bodySmall?.copyWith(color: colors.error),
                        ),
                      ?_languageRefusalActions,
                      if (!played)
                        Row(
                          children: [
                            bar,
                            const SizedBox(width: 8),
                            Expanded(child: position),
                            if (book == null) exit,
                          ],
                        ),
                      if (book != null)
                        Row(
                          children: [
                            Expanded(child: _chapterBar(book, quiet: true)),
                            exit,
                          ],
                        ),
                    ],
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  String _currentChapterText(ImportedBook book) {
    if (!identical(book, _visibleChapterBook) ||
        _chapter != _visibleChapterIndex) {
      _visibleChapterBook = book;
      _visibleChapterIndex = _chapter;
      _visibleChapterText = book.chapterText(_chapter);
    }
    return _visibleChapterText!;
  }

  @override
  void initState() {
    super.initState();
    _resident =
        widget.residentForTesting ??
        ResidentWorkerClient(
          entry: widget.residentEntry ?? residentEngineWorker,
        );
    _sharedInbox = widget.sharedTextInbox ?? platformSharedTextInbox();
    _sharedInbox?.onAvailable(_pollSharedText);
    _pollSharedText();
    _refreshPending();
    unawaited(_openLater());
    unawaited(_readKeptProfile());
    _pendingExport = widget.pendingExportForTesting;
    if (_exportsAsAndroid) unawaited(_loadPendingExport());
    if (widget.loadCatalogOverride != null ||
        (widget.prepare == null && widget.prepareWithProgress == null)) {
      _catalogLoad = (widget.loadCatalogOverride ?? loadPublishedModels)()
          .then((models) {
            if (mounted) setState(() => _catalog = models);
          })
          .catchError((Object _) {
            /* keep the compatible default */
          })
          .whenComplete(() => _catalogLoad = null);
    }
    if (const bool.fromEnvironment('GGTTS_DIAGNOSTICS') &&
        (Platform.isLinux ||
            Platform.isWindows ||
            (Platform.isAndroid && kDebugMode))) {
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
      final token = Platform.isAndroid
          ? await const MethodChannel('ggtts/diagnostics')
                    .invokeMethod<String>('token') ??
                ''
          : Platform.environment['GGTTS_DIAGNOSTICS_TOKEN'] ?? '';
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
          'download_percent': _preparing ? _downloadProgress?.percent : null,
          'ready': _caps != null,
          'pending': _pendingToken != null,
          'saved': _diagnosticSaved != null,
          'audio_ready': _audioReady,
          'model_reused': _modelReused,
          'paused': _paused,
          'control_pending': _controlPending,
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
          'evidence': _diagnosticEvidence,
          'queue_state': _queue.visible ? _queue.display.state.name : 'hidden',
          'queue_seconds': _queue.visible ? _queue.display.queuedSeconds : null,
          'chapter_index': _importedBook == null ? null : _chapter,
          'chapter_count': _importedBook?.chapterTitles.length,
          'reading_start_chapter': _activeStartChapter,
          'follow_active':
              _follower != null &&
              _follower!.valid &&
              !_follower!.suspended &&
              _followReading,
          'follow_start': _followingRange?.start,
          'follow_end': _followingRange?.end,
        };
      case 'text':
        if (_busy) throw StateError('busy');
        setState(() {
          _text.text = input['text'] as String;
          _importedBook = null;
          _followingRange = null;
        });
        return {'ok': true};
      case 'epub':
        if (_busy) throw StateError('busy');
        final book = Platform.isAndroid
            ? await AndroidEpubInspection().inspect(input['path'] as String)
            : await inspectEpub(input['path'] as String);
        if (!mounted) throw StateError('page closed');
        setState(() {
          _text.text = book.text;
          _importedBook = book;
          _openBookPath = null;
          _chapter = book.startChapter;
          _readToEnd = false;
          _followingRange = null;
        });
        return {'ok': true, 'chapters': book.chapterChunks};
      case 'prepare':
        if (_busy) throw StateError('busy');
        await _prepare(offline: true);
        return {'ok': _caps != null && _error == null};
      case 'download':
        if (_busy) throw StateError('busy');
        await _prepare(offline: false);
        return {'ok': _caps != null && _error == null};
      case 'chapter':
        final index = input['index'] as int;
        if (_importedBook == null ||
            index >= _importedBook!.chapterTitles.length) {
          throw StateError('chapter unavailable');
        }
        _viewChapter(index);
        return {'ok': true, 'index': index};
      case 'follow':
        if (_importedBook == null ||
            _follower == null ||
            !_follower!.valid ||
            _follower!.suspended ||
            _followReading) {
          throw StateError('following unavailable');
        }
        _resumeFollowing();
        return {'ok': true};
      case 'preview_follow':
        final book = _importedBook;
        final index = input['chapter'] as int,
            start = input['start'] as int,
            end = input['end'] as int;
        if (_busy ||
            book == null ||
            index >= book.chapterTitles.length ||
            book.chapterOffsets.length != book.chapterTitles.length ||
            end > book.chapterText(index).length) {
          throw StateError('preview unavailable');
        }
        setState(() {
          _chapter = index;
          _followReading = true;
          _followingRange = EvidenceTextRange(
            book.chapterOffsets[index] + start,
            book.chapterOffsets[index] + end,
          );
        });
        return {'ok': true, 'meaning': 'visual preview'};
      case 'chapters':
        if (_importedBook == null || _chapterPickerOpen)
          throw StateError('chapter unavailable');
        unawaited(_showChapterPicker());
        return {'ok': true};
      case 'read_chapter':
        if (!_busy ||
            _importedBook == null ||
            _control == null ||
            !_cancellable ||
            _gate.stopRequested ||
            _gate.terminal)
          throw StateError('chapter restart unavailable');
        _restartAtChapter();
        return {'ok': _gate.stopRequested};
      case 'settings':
        if (_busy || _settingsOpening) throw StateError('settings unavailable');
        unawaited(_openSettings());
        return {'ok': true};
      case 'preset':
        final name = input['name'] as String;
        if (_busy || (name.isNotEmpty && !_presetsAvailable)) {
          throw StateError('preset unavailable');
        }
        setState(() => _steeringPreset = name.isEmpty ? null : name);
        return {'ok': true};
      case 'storage_probe':
        if (!Platform.isAndroid || !kDebugMode || _busy)
          throw StateError('storage probe unavailable');
        setState(() => _busy = true);
        try {
          return {
            'ok': await diagnosticSharedStorageProbe(
              chooseFolder: _pickSharedFolder,
            ),
          };
        } finally {
          if (mounted) setState(() => _busy = false);
        }
      case 'preset_probe':
        if (!Platform.isAndroid || !kDebugMode || _busy) {
          throw StateError('preset probe unavailable');
        }
        setState(() => _busy = true);
        try {
          return {'ok': await diagnosticSteeringPrefetch()};
        } finally {
          if (mounted) setState(() => _busy = false);
        }
      case 'error_details':
        if (_errorDetails == null)
          throw StateError('error details unavailable');
        setState(() => _showErrorDetails = true);
        return {'ok': true};
      case 'speak':
      case 'render':
      case 'evidence_speak':
        if (_busy || _caps == null) {
          throw StateError('read unavailable');
        }
        _diagnosticSaved = null;
        _diagnosticTimings.clear();
        _diagnosticEvidence = null;
        if (operation == 'evidence_speak' && _frameSelected) {
          throw StateError('evidence requires chunk streaming');
        }
        final silent = operation == 'render';
        await _speak(
          observeEvidence: operation == 'evidence_speak',
          silent: silent,
        );
        return {
          'ok': _error == null && _pendingToken != null,
          if (silent && _silentGenerationMs != null)
            'generation_ms': _silentGenerationMs,
          'captured_audio_ms': ?(silent ? _silentAudioMs : null),
        };
      case 'stop':
        if (!_busy) return {'ok': false};
        if (_preparing) {
          _stopPreparation();
          return {'ok': true};
        }
        if (!_cancellable || _gate.terminal) return {'ok': false};
        _stopRead();
        return {'ok': _gate.stopRequested};
      case 'pause':
      case 'resume':
        if (!_busy ||
            !_audioReady ||
            _control == null ||
            _controlPending ||
            _gate.stopRequested ||
            _gate.terminal)
          return {'ok': false};
        final desired = operation == 'pause';
        if (_paused != desired) await _togglePause();
        return {'ok': mounted && _paused == desired && _error == null};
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
            ? Directory('${(await readAppSupportDirectory()).path}/reads')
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
        final boundary =
            (_diagnosticSettingsBoundary.currentContext ??
                    _diagnosticChapterBoundary.currentContext ??
                    _diagnosticBoundary.currentContext)
                ?.findRenderObject();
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
      if (mounted && text != null) {
        setState(() => _sharedPending = text);
        // Its buttons are off while the reader is busy: leave the page alone.
        if (!_locked) _bringIntoViewNext(_sharedOffer);
      }
    } on SharedTextRefused catch (refused) {
      // Another share may wait behind it.
      _sharedRepoll = true;
      if (mounted) {
        setState(
          () => _sharedRefusal = switch (refused.reason) {
            'too_long' => 'That text is too long.',
            'not_text' => 'That file is not plain text.',
            'empty' => 'There is no text in that.',
            _ => 'Could not receive shared text.',
          },
        );
        if (!_locked) _bringIntoViewNext(_sharedRefused);
      }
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
    if (_locked || text == null) return;
    setState(() {
      if (use) {
        _text.value = TextEditingValue(
          text: text,
          selection: TextSelection.collapsed(offset: text.length),
        );
        _importedBook = null;
      }
      _sharedPending = _sharedRefusal = null;
    });
    if (use) _bringIntoViewNext(_textInput);
    _pollSharedText();
  }

  Future<String?> _cacheDir() async {
    final override = Platform.environment['GGTTS_CACHE_DIR'];
    if (override != null && override.isNotEmpty) return override;
    if (Platform.isAndroid) {
      return '${(await getApplicationDocumentsDirectory()).path}/ggtts-cache';
    }
    // The engine owns desktop cache conventions, including XDG_CACHE_HOME and
    // macOS. Omitting the option keeps the app and CLI on the same cache.
    return null;
  }

  Future<SharedModelInventoryStore> _sharedInventoryStore() async =>
      widget.sharedInventoryStore == null
      ? SharedModelInventoryStore(
          File('${(await readAppSupportDirectory()).path}/shared-models.json'),
        )
      : widget.sharedInventoryStore!();

  Future<Uri?> _pickSharedFolder({Uri? initialTree}) =>
      widget.sharedFolderPicker != null
      ? widget.sharedFolderPicker!()
      : chooseSharedModelFolder(initialTree: initialTree);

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
          if (raw['errorCode'] is int && raw['errorMessage'] is String) {
            throw GgttsException(
              raw['errorCode'] as int,
              raw['errorMessage'] as String,
              key: raw['errorKey'] as String?,
            );
          }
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

  /// Published Android models live in a user-selected shared document tree.
  /// Only the transient load document contains native descriptor paths.
  Future<Map<String, Object?>> _sharedAndroidDocument(
    Map<String, Object?> document, {
    required bool offline,
    required void Function(Future<void> Function()) adopt,
  }) async {
    final load = document['load'] as Map;
    final selected = load['model'];
    final fetchOptional = _fetchDecoder;
    _fetchDecoder = false;
    if (load['codec'] != null ||
        (selected is String &&
            selected.isNotEmpty &&
            !readsAsModelName(selected))) {
      return document;
    }
    final models = await (widget.loadCatalogOverride ?? loadPublishedModels)();
    final named = selectedPublishedModel(document, models);
    if (named == null) return document;
    if (named.files == null || named.files!.isEmpty) {
      throw const PublishedModelFilesUnavailable();
    }
    // The library fetches nothing here (offline): the app installs the
    // profile's files into the shared folder itself.
    final reconfigure = _reconfigure;
    _reconfigure = false;
    // Only a release with a device-specific file has a profile to pick
    // (#1301): read from its catalog, not its engine.
    final profile = named.files!.any((file) => file.optional)
        ? await _configureDevice(load, offline: true, again: reconfigure)
        : null;
    final store = await _sharedInventoryStore();
    var inventory = await store.load();
    var tree = inventory.preferredTree;
    if (tree == null) {
      if (offline) throw const SharedModelMissing();
      tree = await _pickSharedFolder();
      if (tree == null) throw const _SharedFolderCancelled();
      inventory = inventory.prefer(tree);
      await store.save(inventory);
    }
    if (_prepareStopped || !mounted) throw const ModelTransferCancelled();
    final folder = tree;
    final settled = inventory.settleReleases(models);
    if (!identical(settled, inventory)) {
      await store.save(inventory = settled);
    }
    // The files that are there decide which release the name means (#1428). With
    // both, it is the one the person had, until they take the update.
    final kept = models
        .where((model) => model.id == _kept[named.id])
        .firstOrNull;
    final older = kept ?? olderRelease(named, models);
    final order = [
      if (kept != null && _wanted != named.id) kept,
      named,
      if (kept == null && older != null && _wanted != named.id) older,
    ];
    bool installed(PublishedModel model) =>
        inventory.documentsFor(folder, model) != null;
    final plan = SharedInstallPlan(
      profile,
      load,
      update: _wanted == named.id && older != null && installed(older),
    );
    var releases = order.where(installed).toList();
    if (releases.isEmpty || fetchOptional) {
      setState(() => _status = 'Checking existing model files…');
    }
    for (final release in releases.isEmpty ? order : releases.take(1)) {
      final other = release == named
          ? older ?? newerRelease(named, models)
          : named;
      if (other != null && !installed(release)) {
        final shared = inventory.shareFiles(folder, release, other);
        if (!identical(shared, inventory)) {
          await store.save(inventory = shared);
        }
      }
      try {
        inventory = await recoverSharedModel(
          store: store,
          inventory: inventory,
          tree: folder,
          model: release,
          plan: plan,
          fetchOptional: fetchOptional && !reconfigure,
          stopped: () => _prepareStopped || !mounted,
        );
      } on ModelTransferCancelled {
        rethrow;
      } catch (error) {
        throw SharedModelUnavailable(folder, release.id, error);
      }
      if (_prepareStopped || !mounted) throw const ModelTransferCancelled();
      if (releases.isEmpty && installed(release)) releases = [release];
      if (releases.isNotEmpty) break;
    }
    // An installation that was not finished goes on with the talker it has.
    // Without one, it is the named release that is downloaded.
    if (releases.isEmpty) {
      releases = [
        order.firstWhere(
          (model) => !inventory
              .missingFilesFor(folder, model)
              .any((file) => file.role == 'talker'),
          orElse: () => named,
        ),
      ];
    }
    SharedModelUnavailable? unavailable;
    for (final release in releases) {
      if (_prepareStopped || !mounted) throw const ModelTransferCancelled();
      final standIn = release == named ? null : release.id;
      setState(
        () => _standIn = standIn == null
            ? null
            : (newer: named.id, older: standIn),
      );
      try {
        final bound = await _openSharedRelease(
          release == named ? document : withModel(document, release.id),
          release,
          store: store,
          inventory: inventory,
          tree: folder,
          plan: plan,
          fetchOptional: fetchOptional,
          reconfigure: reconfigure,
          offline: offline,
          adopt: adopt,
        );
        // One used because the other's files did not open is no choice: the
        // next start tries the other first again.
        if (unavailable == null) _toKeep = (named.id, standIn);
        return bound;
      } on SharedModelUnavailable catch (error) {
        unavailable = unavailable == null
            ? error
            : SharedModelUnavailable(
                folder,
                unavailable.model,
                unavailable.cause,
                alsoTried: error.model,
              );
      }
    }
    throw unavailable!;
  }

  /// Installs what [model] still needs in [tree], opens its files there and
  /// binds them to [document], which names it.
  Future<Map<String, Object?>> _openSharedRelease(
    Map<String, Object?> document,
    PublishedModel model, {
    required SharedModelInventoryStore store,
    required SharedModelInventory inventory,
    required Uri tree,
    required SharedInstallPlan plan,
    required bool fetchOptional,
    required bool reconfigure,
    required bool offline,
    required void Function(Future<void> Function()) adopt,
  }) async {
    final load = document['load'] as Map, profile = plan.profile;
    // Capture the recovery target before install can record a replacement.
    final decoderFiles = model.files!.where(
      (file) => file.role == 'codec_litert',
    );
    _cleanupDecoder = decoderFiles.length == 1
        ? (store, tree, model, decoderFiles.single)
        : null;
    final done = await installForProfile(
      inventory: inventory,
      tree: tree,
      model: model,
      plan: plan,
      fetchOptional: fetchOptional,
      reconfigure: reconfigure,
      offline: offline,
      freeBytes: () => const DeviceRoom().freeStorage(tree),
      install: (wants) {
        final cancellation = _modelTransferCancellation =
            ModelTransferCancellation();
        final progressClock = Stopwatch()..start();
        final progressThrottle = DownloadProgressThrottle();
        // A foreground service with a progress notification keeps the
        // download's connection alive while the reader is in the background.
        final strings = appStrings(context);
        return withModelDownloadNotice(
          const ModelDownloadNotice(),
          model.title.isEmpty
              ? strings.readerModelDownloadTitle
              : model.displayTitle(strings),
          channel: strings.readerModelDownloadsChannel,
          (notify) => installSharedModel(
            store: store,
            inventory: inventory,
            tree: tree,
            model: model,
            cancellation: cancellation,
            wants: wants,
            retirePartials: (tree) async {
              final retired = await retireKeptPartials(
                tree: tree,
                keep: [
                  ...?model.files,
                  for (final offered in _catalog) ...?offered.files,
                ],
              );
              if (retired.failed.isNotEmpty) {
                debugPrint(
                  'ggtts: could not delete kept partials: '
                  '${retired.failed.join(', ')}',
                );
              }
            },
            source: load['cache_dir'] is String
                ? preferCachedModelSource(
                    Directory(load['cache_dir'] as String),
                  )
                : httpsModelSource,
            onOverall: (received, total) {
              if (!progressThrottle.shouldShow(
                model.id,
                received,
                total,
                progressClock.elapsed,
              )) {
                return;
              }
              // The notification follows the bytes whether or not the
              // screen is showing them.
              notify(received, total);
              if (mounted && !_prepareStopped) {
                setState(() {
                  _downloadProgress = DownloadProgress(
                    received / 1000000,
                    total / 1000000,
                    (received * 100 ~/ total).clamp(0, 100),
                    0,
                    whole: true,
                  );
                  // The last bytes are followed by a check of the files.
                  _status = received < total
                      ? 'Downloading model…'
                      : 'Preparing model files…';
                });
              }
            },
          ),
        );
      },
    );
    if (done.needsDownload) {
      throw SharedModelMissing(
        hasFolder: true,
        // The plan decides this for the download too.
        bytes: done.inventory
            .missingFilesFor(tree, model)
            .where((file) => plan.fetches(file, asked: false))
            .fold<int>(0, (sum, file) => sum + file.sizeBytes),
        olderHere: plan.update,
      );
    }
    if (done.storage == RoomCheck.skipped) {
      debugPrint('ggtts: free storage unknown; check before download skipped');
    }
    inventory = done.inventory;
    if (_prepareStopped || !mounted) throw const ModelTransferCancelled();
    final files = inventory.documentsFor(tree, model, load: load);
    if (files == null) throw const SharedModelMissing(hasFolder: true);
    // Before the files are opened: a model larger than the memory the system
    // can give out is closed by the system with no message.
    final (go, memory) = await memoryAllows(
      neededBytes: model.memoryBytes,
      available: const DeviceRoom().availableMemory,
      warn: (needed, available) async =>
          mounted &&
          await confirmLowMemory(
            context,
            neededBytes: needed,
            availableBytes: available,
          ),
    );
    if (memory == RoomCheck.skipped) {
      debugPrint('ggtts: available memory unknown; check before load skipped');
    }
    if (!go || _prepareStopped || !mounted) {
      throw const ModelTransferCancelled();
    }
    if (mounted) {
      setState(() {
        _decoderOffer = done.offerBytes == 0 ? null : done.offerBytes;
        if (reconfigure) {
          _optimizeNote = optimizeNote(
            profile,
            done.written,
            error: profile == null ? _configureError : null,
            deviceFile: optimizeCanApply(model, load, profile),
          );
        }
      });
    }
    final AndroidSharedModelLease lease;
    try {
      lease = await AndroidSharedModelLease.open(tree: tree, files: files);
    } catch (error) {
      await _settleDecoder(DecoderPrepareEnd.replacementUnavailable);
      throw SharedModelUnavailable(tree, model.id, error);
    }
    if (_prepareStopped || !mounted) {
      await lease.release();
      throw const ModelTransferCancelled();
    }
    _boundSharedPins = {
      for (final pin in lease.pins.entries) pin.key: pin.value.sha256,
    };
    final systemVoice = systemEngineVoice(
      document,
      engine: model.engine,
      files: files,
    );
    final bound = await bindSharedModelLease(
      model: model,
      lease: lease,
      document: document,
      adopt: adopt,
    );
    _replacementDecoderEffective = replacementDecoderIsEffective(
      bound,
      lease.paths,
      _boundSharedPins!,
      _cleanupDecoder?.$4.sha256,
    );
    // Android's text-to-speech speaks with the voice the app last loaded
    // successfully, so it is handed over only when the load succeeds.
    _systemVoice.stage(systemVoice);
    return bound;
  }

  /// Roll back an installed replacement only when it could not be opened;
  /// see [restoresPreviousDecoder]. Never throws.
  Future<void> _settleDecoder(DecoderPrepareEnd end) async {
    final target = _cleanupDecoder;
    if (target == null) return;
    try {
      await settleReplacementDecoder(
        store: target.$1,
        tree: target.$2,
        model: target.$3.id,
        replacement: target.$4,
        end: end,
      );
    } catch (error) {
      debugPrint('ggtts: decoder recovery deferred: $error');
    }
  }

  /// Cleanup is best-effort and never changes a successful model preparation.
  Future<void> _cleanRetiredDecoder(Map settings) async {
    final target = _cleanupDecoder;
    if (target == null ||
        _boundSharedPins?['codec_litert'] != target.$4.sha256 ||
        !_replacementDecoderEffective ||
        !(_activeCodecRuntime?.startsWith('litert-gpu') ?? false))
      return;
    final protected = <Uri>{};
    void collect(Object? value) {
      if (value is String) {
        final uri = Uri.tryParse(value);
        if (uri?.scheme == 'content') protected.add(uri!);
      } else if (value is Map) {
        for (final child in value.values) {
          collect(child);
        }
      } else if (value is Iterable) {
        for (final child in value) {
          collect(child);
        }
      }
    }

    collect(settings);
    try {
      await cleanupRetiredDecoder(
        store: target.$1,
        tree: target.$2,
        model: target.$3.id,
        replacement: target.$4,
        protected: protected,
        remove: (candidate) async =>
            await const MethodChannel('ggtts/shared_model_storage')
                .invokeMethod<bool>('deleteRetiredDecoder', {
                  'tree': candidate.tree.toString(),
                  'uri': candidate.uri.toString(),
                }) ==
            true,
      );
    } catch (error) {
      debugPrint('ggtts: decoder cleanup deferred: $error');
    }
  }

  Future<Map<String, Object?>> _bindShared(
    Map<String, Object?> document, {
    required bool offline,
  }) => widget.sharedDocumentOverride == null
      ? _bindAndroidDocuments(document, offline: offline)
      : widget.sharedDocumentOverride!(document, offline);

  /// [_settings] for the release in use, or for [release].
  Map<String, Object?> _settingsFor(PublishedModel? release) =>
      release == null ? _settings : withModel(_saved, release.id);

  /// Releases the reader's model, which closes its files, and opens them again
  /// for the next load: an export's or the reader's own. With [release], those
  /// of that one.
  Future<void> _reopenShared(String? cache, [PublishedModel? release]) async {
    await _resident.invalidate();
    if (!mounted) return;
    final standIn = _standIn, wanted = _wanted;
    final settings = _settingsFor(release);
    _sharedModelLoad = null;
    _sharedModelPins = null;
    _prepareStopped = false;
    // These files, and no others in their place.
    _wanted = selectedPublishedModel(settings, _catalog)?.id;
    try {
      _sharedModelLoad = await _bindShared(
        composeLoadDocument(settings, cache, offline: true),
        offline: true,
      );
      _sharedModelPins = _boundSharedPins;
    } finally {
      _standIn = standIn;
      _wanted = wanted;
    }
  }

  /// The other release of the model in use, where it rendered what is kept in
  /// [work], a book's work folder, and may still be here (#1428). A book begun
  /// with one release goes on with it.
  Future<PublishedModel?> _releaseThatBegan(String work) async {
    final current = _namedRelease;
    final other =
        olderRelease(current, _catalog) ?? newerRelease(current, _catalog);
    final published = _selectedPublishedModel;
    // A typed codec path can be ready without a shared file binding.
    if (other == null ||
        (_sharedInstall &&
            (_caps == null ||
                (published != null && _sharedModelLoad == null)))) {
      return null;
    }
    final talker = await bookTalker(work);
    if (talker == null ||
        !other.files!.any(
          (file) => file.role == 'talker' && file.sha256 == talker,
        )) {
      return null;
    }
    // Off the shared folder, and beside a codec or a voice of the person's own,
    // the engine finds the talker itself.
    if (!_sharedInstall || published == null) return other;
    final inventory = await (await _sharedInventoryStore()).load();
    final tree = inventory.preferredTree;
    return tree == null || inventory.documentsFor(tree, other) == null
        ? null
        : other;
  }

  Future<Map<String, Object?>> _bindAndroidDocuments(
    Map<String, Object?> document, {
    required bool offline,
  }) => bindAndroidModelDocuments(
    document: document,
    openManual: (files) => AndroidManualModelLease.open(files: files),
    bindPublished: (document, adopt) =>
        _sharedAndroidDocument(document, offline: offline, adopt: adopt),
    adopt: _resident.adoptModelLease,
    cancelled: () => _prepareStopped || !mounted,
  );

  /// The device profile from ggtts's configure step (#830): the one kept from
  /// the last configure, unless `again`, else a new one picked from the device
  /// and saved in the cache, so every later load uses it. Null when the
  /// library cannot configure (an older library, no native library): the
  /// install then keeps every file, as before profiles.
  Future<DeviceProfile?> _configureDevice(
    Map load, {
    required bool offline,
    bool again = false,
  }) async {
    if (!again && _deviceProfile != null) return _deviceProfile;
    if (!again) {
      final profile = await _readKeptProfile();
      if (profile != null) return profile;
    }
    File? kept;
    try {
      kept = await _keptProfileFile();
    } catch (_) {
      // No support folder: the profile lasts this session.
    }
    final request = <String, Object?>{
      'offline': offline,
      if (load['cache_dir'] is String) 'cache_dir': load['cache_dir'],
      if (load['device'] is String) 'device': load['device'],
    };
    try {
      final report = await (widget.configureOverride ?? configureNative)({
        'load': request,
      });
      final profile = DeviceProfile.fromReport(report);
      if (profile == null) {
        _setConfigureError('the library returned no profile');
        return null;
      }
      try {
        await kept?.writeAsString(jsonEncode(report));
      } catch (_) {
        // Kept for this session only; the library saved its own copy.
      }
      _setConfigureError(null);
      return _setDeviceProfile(profile);
    } catch (error) {
      _setConfigureError('$error');
      return null;
    }
  }

  void _setConfigureError(String? error) {
    if (mounted) {
      setState(() => _configureError = error);
    } else {
      _configureError = error;
    }
  }

  Future<File> _keptProfileFile() async => widget.deviceProfileFile != null
      ? widget.deviceProfileFile!()
      : File('${(await readAppSupportDirectory()).path}/device-profile.json');

  /// The profile kept from the last configure, so the app shows it from the
  /// start rather than "not set up" until the next configure. A report made by
  /// another build of the library (an app update), or naming no build, is
  /// stale and is not used, so the next prepare configures again (#843).
  Future<DeviceProfile?> _readKeptProfile() async {
    try {
      final report = jsonDecode(
        await (await _keptProfileFile()).readAsString(),
      );
      if (!keptReportIsCurrent(
        report,
        (widget.libraryBuildOverride ?? libraryBuildNative)(),
      )) {
        return null;
      }
      final profile = DeviceProfile.fromReport(report);
      if (profile != null && _deviceProfile == null) {
        return _setDeviceProfile(profile);
      }
      return profile;
    } catch (_) {
      return null; // None kept yet.
    }
  }

  DeviceProfile _setDeviceProfile(DeviceProfile profile) {
    if (mounted) setState(() => _deviceProfile = profile);
    return _deviceProfile = profile;
  }

  /// "Optimize for this device": pick the profile from the device again, fetch
  /// the files it renders with that the install lacks, and load with it.
  Future<void> _optimizeForDevice() async {
    setState(() {
      _reconfigure = true;
      _fetchDecoder = true;
      _decoderOffer = null;
      _optimizeNote = null;
    });
    _optimizing = true;
    try {
      await _prepare(offline: false);
    } finally {
      _optimizing = false;
    }
  }

  /// An install into a user-selected shared folder (Android's published
  /// models), where the app fetches a release's files itself.
  bool get _sharedInstall =>
      widget.sharedDocumentOverride != null ||
      widget.sharedInstallForTesting ||
      (Platform.isAndroid &&
          widget.prepare == null &&
          widget.prepareWithProgress == null);

  /// Whether the reader offers "Optimize for this device" (#1301). Off a
  /// shared install the library's configure picks the profile's settings for
  /// any release, so it is offered; on one, only where the selected release's
  /// catalog lists a file for this device's profile.
  bool get _optimizeOffered =>
      !_sharedInstall ||
      optimizeCanApply(
        _selectedPublishedModel,
        (_settings['load'] as Map?) ?? const {},
        _deviceProfile,
      );

  /// The offer's button: fetch the optional files and load again with them.
  Future<void> _downloadDecoder() {
    setState(() {
      _fetchDecoder = true;
      _decoderOffer = null;
    });
    return _prepare(offline: false);
  }

  /// A model load, taking its turn with Android's text-to-speech like a read
  /// does: while that one reads with ggtts in this process, the app does not
  /// load a second model beside it.
  Future<void> _prepare({bool offline = true}) async {
    if (!await _systemEngine.readStarted(load: true)) {
      if (mounted) {
        setState(() {
          _status = "Android's text-to-speech is reading with ggtts. Prepare the model when it ends.";
          // A refused load is an outcome the collapsed play area shows (#1402).
          _workStatus = true;
        });
      }
      return;
    }
    try {
      await _prepareTurn(offline: offline);
    } finally {
      await _systemEngine.readEnded(load: true);
    }
  }

  /// Notes which release [newer]'s name goes on with here (#1428).
  void _keepRelease(String newer, String? older) {
    if (_kept[newer] == older) return;
    _kept = {
      for (final entry in _kept.entries)
        if (entry.key != newer) entry.key: entry.value,
      newer: ?older,
    };
    // A failed save leaves it for this session only.
    _readerUi!
        .update({keptReleasesPreference: _kept})
        .catchError((Object _) {});
  }

  /// Loads the model of [document], and answers with the document it was loaded
  /// by.
  ///
  /// Where [document] names a release, and not files from a shared folder, the
  /// engine finds the release's files itself, so whether they are there is
  /// learnt by asking it. A codec or a voice of the person's own stays as it is.
  /// A name that has moved to a newer release goes on with the older one where
  /// only that is in the cache, or where the person had it already (#1428).
  /// Nothing is downloaded but the release that is named.
  Future<(Map<String, Object?>, Map<String, Object?>)> _loadRelease(
    Map<String, Object?> document,
    void Function(String) onProgress, {
    required bool offline,
  }) async {
    var named = namedRelease(document, _catalog);
    // Null when its files are not in the cache.
    Future<(Map<String, Object?>, Map<String, Object?>)?> inPlace(
      String older,
    ) async {
      final newer = named!.id;
      final asked = withModel(document, older);
      (asked['load'] as Map)['offline'] = true;
      setState(() => _standIn = (newer: newer, older: older));
      try {
        final loaded = await _loadDocument(asked, onProgress);
        // On a phone this came from the app's own cache, beside a codec or a
        // voice of the person's own. The record is about the shared folder,
        // which may have the newer release already.
        if (!_sharedInstall) _toKeep = (newer, older);
        return (asked, loaded);
      } catch (error) {
        if (!isMissingCachedModel(error)) rethrow;
        if (_prepareStopped || !mounted) rethrow;
        setState(() => _standIn = null);
        return null;
      }
    }

    final wanted = _wanted != null && _wanted == named?.id;
    final kept = wanted ? null : _kept[named?.id];
    if (kept != null && _catalog.any((model) => model.id == kept)) {
      final loaded = await inPlace(kept);
      if (loaded != null) return loaded;
    }
    try {
      final loaded = await _loadDocument(document, onProgress);
      if (named != null) _toKeep = (named.id, null);
      return (document, loaded);
    } catch (error) {
      if (!offline || wanted || !isMissingCachedModel(error)) rethrow;
      await _catalogLoad;
      if (_prepareStopped || !mounted) rethrow;
      named = namedRelease(document, _catalog);
      final older = olderRelease(named, _catalog)?.id;
      final loaded = older == null || older == kept
          ? null
          : await inPlace(older);
      if (loaded != null) return loaded;
      rethrow;
    }
  }

  Future<Map<String, Object?>> _loadDocument(
    Map<String, Object?> document,
    void Function(String) onProgress,
  ) async {
    if (widget.prepare != null) return widget.prepare!(document);
    _prepareCancellation?.close();
    _prepareCancellation = null;
    if (widget.prepareWithProgress != null) {
      if (widget.createPrepareCancellation != null) {
        _prepareCancellation = widget.createPrepareCancellation!();
      }
      return widget.prepareWithProgress!(document, onProgress);
    }
    _prepareCancellation =
        (widget.createPrepareCancellation ?? _NativePrepareCancellation.new)();
    return _prepareResident(document, onProgress, _prepareCancellation!.token);
  }

  /// Downloads and loads the newer release in place of the older one in use
  /// (#1428). The older one stays what the name means here until the newer has
  /// loaded, so an update that is stopped or fails goes back to it, now or when
  /// the app next starts.
  Future<void> _takeUpdate() async {
    final newer = _standIn?.newer ?? _wanted;
    final older =
        _standIn?.older ??
        _kept[newer] ??
        (_olderHere ? olderRelease(_namedRelease, _catalog)?.id : null);
    if (_busy || newer == null || older == null) return;
    _wanted = newer;
    await _prepare(offline: false);
    if (!mounted) return;
    final gone = _unavailableSharedModel;
    if (_caps == null &&
        gone != null &&
        gone.model == newer &&
        !gone.accessLost) {
      // Its files were here once. Look for them again, or download them again.
      await _forgetSharedRelease(gone);
      if (!mounted) return;
      await _prepare(offline: false);
      if (!mounted) return;
    }
    // Loaded; or not begun, and the older one is loaded still.
    _wanted = null;
    if (_caps != null) return;
    final stopped = _prepareStopped, interrupted = _interruptedDownload;
    final error = _error, details = _errorDetails;
    await _prepare(offline: true);
    if (!mounted || _caps == null) return;
    setState(() {
      _status =
          'The model was not updated. Your current model is still in use.';
      if (stopped) return;
      _error = error;
      _errorDetails = details;
      _detailsErrorLabel = error;
      _interruptedDownload = _updateInterrupted = interrupted;
    });
  }

  /// What downloading the missing files of [model] fetches: all of them where
  /// nothing is known of a folder or a cache.
  int _missingBytes(PublishedModel model) =>
      _neededBytes ??
      _deviceProfile?.installBytes(model) ??
      _publishedInstallBytes(model);

  /// Asks to download the model just chosen in Settings, whose files are not
  /// here (#1486). A no goes back to the older release where that is here.
  Future<void> _offerChosenModel() async {
    final model = _selectedPublishedModel;
    if (model == null || !_missingCachedModel || _firstSharedDownload) return;
    final yes = await confirmModelDownload(
      context,
      model: model,
      bytes: _missingBytes(model),
    );
    if (!mounted) return;
    if (yes) return _downloadModel();
    // Also where nothing is noted of it: this looks in the folder for it.
    if (_wanted == model.id && olderRelease(model, _catalog) != null) {
      _wanted = null;
      await _prepare(offline: true);
    }
  }

  /// The missing files' button, and Resume after an interrupted download.
  Future<void> _downloadModel() =>
      _updateInterrupted || _olderHere || _kept.containsKey(_wanted)
      ? _takeUpdate()
      : _prepare(offline: false);

  Future<void> _prepareTurn({bool offline = true}) async {
    _systemVoice.discard();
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
      _workStatus = true;
      _downloadProgress = null;
      _prepareStopped = false;
      _noFolder = false;
      _mayDownload = !offline;
      _error = null;
      _errorDetails = null;
      _detailsErrorLabel = null;
      _showErrorDetails = false;
      _missingCachedModel = false;
      _missingSharedModel = false;
      _sharedFolderChosen = false;
      _unavailableSharedModel = null;
      _neededBytes = null;
      _olderHere = false;
      _interruptedDownload = false;
      _updateInterrupted = false;
      _codecRuntimeRefused = false;
      _activeCodecRuntime = null;
      _caps = null;
      _schema = null;
      _preparedOffline = null;
      _status = offline
          ? 'Preparing model from selected and cached files...'
          : 'Preparing model. Download may take several minutes...';
    });
    _cleanupDecoder = null;
    _replacementDecoderEffective = false;
    var sharedAdopted = false;
    var sharedReady = false;
    try {
      if (_sharedModelLoad != null) {
        await _resident.invalidate();
        _sharedModelLoad = null;
        _sharedModelPins = null;
      }
      final settings = await widget.loadSettings();
      // What the name of a model means here is one of the reader's choices,
      // where the catalogue has two releases for it. The first of the two to
      // arrive says whether the other matters.
      if (_catalogLoad case final loading?) {
        await Future.any([loading, _readerUiLoad]);
      }
      if (_kept.isNotEmpty) await _catalogLoad;
      if (olderRelease(namedRelease(settings, _catalog), _catalog) != null) {
        await _readerUiLoad;
      }
      _toKeep = null;
      if (mounted) {
        setState(() {
          _saved = settings;
          _settingsKnown = true;
          final named = namedRelease(settings, _catalog)?.id;
          final kept = _kept[named];
          _standIn = kept == null || _wanted == named
              ? null
              : (newer: named!, older: kept);
        });
      }
      var document = composeLoadDocument(
        settings,
        await _cacheDir(),
        offline: offline,
      );
      final load = document['load'] as Map;
      final selected = load['model'];
      final cache = load['cache_dir'];
      void showLocation(Object? model) {
        final codec = load['codec'];
        _modelLocation = [
          'Model cache: ${cache ?? 'standard location'}',
          if (model is String && model.isNotEmpty) 'Model: $model',
          if (codec is String && codec.isNotEmpty) 'Codec: $codec',
        ].join('\n');
      }

      if (mounted) setState(() => showLocation(selected));
      void onProgress(String progress) {
        // Notices may contain URLs and private cache paths. Only display the
        // numeric progress generated by the pinned-model downloader.
        final parsed = DownloadProgress.parse(progress);
        if (mounted && !_prepareStopped && parsed != null) {
          setState(() {
            _downloadProgress = parsed;
            _status = 'Downloading model…';
          });
        }
      }

      if (_prepareStopped || !mounted) {
        if (mounted) setState(() => _status = 'Model preparation stopped.');
        return;
      }
      if (_reconfigure && !_sharedInstall) {
        // Off Android the library's cache is the install: configure fetches
        // the profile's files into it.
        _reconfigure = false;
        if (mounted) setState(() => _status = 'Setting up for this device…');
        // Configure fetches the files of the default release. That is one the
        // person did not ask for where another is in use (#1428).
        final profile = await _configureDevice(
          load,
          offline: offline || _selectedPublishedModel?.isDefault != true,
          again: true,
        );
        if (mounted) {
          setState(
            () => _optimizeNote = optimizeNote(
              profile,
              profile?.fetched ?? const [],
              error: profile == null ? _configureError : null,
            ),
          );
        }
      }
      if (_sharedInstall) {
        // A prior resident operation must release its model before new shared
        // descriptors can be adopted, including after a failed preparation.
        await _resident.invalidate();
        final bound = await _bindShared(document, offline: offline);
        sharedAdopted = !identical(bound, document);
        document = bound;
        if (sharedAdopted && mounted) {
          setState(() => _modelLocation = 'Selected model files');
        }
        if (_prepareStopped || !mounted) return;
      }
      final Map<String, Object?> result;
      (document, result) = await _loadRelease(
        document,
        onProgress,
        offline: offline,
      );
      if (!mounted) return;
      if (_prepareStopped) {
        setState(() => _status = 'Model preparation stopped.');
        return;
      }
      final caps = Map<String, Object?>.from(result['capabilities'] as Map);
      final schema = Map<String, Object?>.from(result['schema'] as Map);
      if (_standIn != null && !sharedAdopted) {
        showLocation((document['load'] as Map)['model']);
      }
      if (sharedAdopted) {
        _sharedModelLoad = document;
        _sharedModelPins = _boundSharedPins;
        sharedReady = true;
      }
      _systemVoice.commit(_systemEngine);
      final loaded = document['load'];
      final runtime = loaded is Map ? loaded['codec_runtime'] : null;
      setState(() {
        _caps = caps;
        _settingUp = false;
        if (!_modelLoaded) {
          _modelLoaded = true;
          // A failed save shows the card once more where the files have gone.
          _readerUi?.update({modelLoadedPreference: true})
              .catchError((Object _) {});
        }
        _schema = schema;
        _codecRuntimes = codecRuntimesOf(caps);
        _referenceRate = referenceRateOf(caps);
        _referenceFamily = referenceFamilyOf(caps);
        _referenceNeedsTranscript = referenceNeedsTranscript(caps);
        final cloneChoice = cloneAfterLoad(
          clone: _clone,
          cloneEngine: _cloneEngine,
          parked: _parkedClone,
          loadedFamily: caps['family'] as String?,
        );
        _clone = cloneChoice.clone;
        _parkedClone = cloneChoice.parked;
        if (cloneChoice.setAside != null || cloneChoice.restored != null) {
          // The voice menu shows the new selection; a set-aside clip falls
          // back to the model's default voice.
          _speaker = null;
          _speakerPicked = cloneChoice.restored != null;
          _voiceMenuRevision++;
        }
        _activeCodecRuntime = activeCodecRuntimeOf(caps, runtime);
        _preparedOffline =
            ((document['load'] as Map)['offline'] as bool?) ?? false;
        _supportsEvidence = result['stream_evidence'] == true;
        _saved = settings;
        _wanted = null;
        if (_toKeep case (final name, final older)?) _keepRelease(name, older);
        _streamChoice = null;
        final savedLoad = settings['load'];
        final savedSpeaker = savedLoad is Map ? savedLoad['speaker'] : null;
        final saved = savedSpeaker is String && savedSpeaker.isNotEmpty
            ? savedSpeaker
            : null;
        _speaker = keptSpeaker(
          picked: _speakerPicked,
          current: _speaker,
          saved: saved,
          savedBefore: _savedSpeakerSeen,
          names:
              (caps['speaker_names'] as List?)?.whereType<String>().toList() ??
              const [],
        );
        if (saved != _savedSpeakerSeen) _speakerPicked = false;
        _savedSpeakerSeen = saved;
        final setAside = cloneChoice.setAside;
        final restored = cloneChoice.restored;
        if (_pinned != null && _pinned!.model != _pinModel) _pinned = null;
        if (_languageWaived?.model != _modelInUse) _languageWaived = null;
        _status = setAside != null
            ? 'Model ready. ${setAside.name} is a ${engineLabel(_cloneEngine)} voice, so this model reads with its default voice.'
            : restored != null
            ? 'Model ready. Reading with ${restored.name} again.'
            : 'Model ready.';
        debugPrint('ggtts-read: model ready');
      });
      if (_seedAvailable) unawaited(_loadPins());
      unawaited(_loadClips());
      if (sharedReady && !_prepareStopped) {
        final backend = caps['backend'];
        if (backend is String &&
            backend.contains('+litert-gpu') &&
            _replacementDecoderEffective &&
            (_activeCodecRuntime?.startsWith('litert-gpu') ?? false)) {
          // Best effort: hashing the retired file must not delay Speak.
          unawaited(_cleanRetiredDecoder(settings));
        } else {
          await _settleDecoder(DecoderPrepareEnd.loadedElsewhere);
        }
      }
    } catch (error) {
      // An unopenable replacement was already rolled back where the lease
      // failed; any other failure keeps the verified replacement installed.
      await _settleDecoder(DecoderPrepareEnd.failed);
      // Whether a model has loaded here before decides what a missing one means.
      if (!_modelLoaded &&
          (error is SharedModelMissing || isMissingCachedModel(error))) {
        await _readerUiLoad;
      }
      if (mounted) {
        setState(() {
          if (_optimizing &&
              !_prepareStopped &&
              error is! ModelTransferCancelled &&
              error is! _SharedFolderCancelled) {
            _optimizeNote = optimizeNote(null, const [], error: error);
          }
          if (error is ModelTransferCleanupFailure) {
            _error = error is ModelTemporaryFileCleanupFailure
                ? 'The temporary model file could not be removed. Check the shared model folder before trying again.'
                : 'The app could not finish releasing model files. Restart the app before trying again.';
            _errorDetails = error.toString();
            _detailsErrorLabel = _error;
            _showErrorDetails = false;
            _status = 'Model preparation cleanup failed.';
          } else if (_prepareStopped ||
              error is _SharedFolderCancelled ||
              error is ModelTransferCancelled) {
            if (error is _SharedFolderCancelled) {
              _missingCachedModel = true;
              _missingSharedModel = true;
              _noFolder = true;
            }
            _status = 'Model preparation stopped.';
          } else if (error is ModelDownloadInterrupted) {
            // A dropped connection, not a broken model: say how far it got
            // and offer to download again.
            _interruptedDownload = true;
            _error = error.message;
            _errorDetails = error.toString();
            _detailsErrorLabel = _error;
            _showErrorDetails = false;
            _status = 'Model download interrupted.';
          } else {
            if (error is SharedModelUnavailable) {
              _unavailableSharedModel = error;
            }
            _missingCachedModel =
                error is SharedModelMissing ||
                (offline && isMissingCachedModel(error));
            _missingSharedModel = error is SharedModelMissing;
            final (bytes, older) = switch (error) {
              SharedModelMissing() => (error.bytes, error.olderHere),
              _ when _missingCachedModel => cachedModelNeeds(error, _catalog),
              _ => (null, false),
            };
            _neededBytes = bytes;
            _olderHere = older;
            _sharedFolderChosen =
                error is SharedModelMissing && error.hasFolder;
            if (!_modelLoaded &&
                (_firstSharedDownload || _firstCachedDownload)) {
              _settingUp = true;
            }
            _errorDetails = _missingCachedModel ? null : error.toString();
            _showErrorDetails = false;
            _codecRuntimeRefused = isCodecRuntimeRefusal(error);
            _schedulerRefused = isSchedulerRefusal(error);
            _error = _missingCachedModel
                ? null
                : error is SharedModelUnavailable && error.accessLost
                ? 'Android needs your permission to open the model folder again.'
                : error is SharedModelUnavailable
                ? 'The shared model files are unavailable. Choose another folder or download them again.'
                : error is ModelStorageTooSmall
                ? error.message
                : error is PublishedModelFilesUnavailable
                ? 'This engine cannot download published models to a shared folder. Update the engine or choose your own model files in settings.'
                : switch (error is GgttsException ? error.key : null) {
                    'load.voice' => 'The prepared voice could not be used. Choose another voice in model settings.',
                    'load.model' => 'The model could not be opened. Check your model selection and files.',
                    'load.codec' => 'The model’s audio decoder could not be opened. Check your model files.',
                    'load.device' => 'The selected device is unavailable. Choose another device in settings.',
                    'load.codec_runtime' || 'load.codec_litert' =>
                      codecRuntimeRefusalMessage(error as GgttsException),
                    'render.scheduler' => schedulerRefusalMessage(
                      error as GgttsException,
                    ),
                    _ => _preparationFailed,
                  };
            _detailsErrorLabel = _error;
            _status = _missingCachedModel
                ? (_missingSharedModel
                      ? (_sharedFolderChosen
                            ? 'Some model files are missing or do not match this release.'
                            : 'Choose a folder with model files or download a model.')
                      : 'Model not downloaded yet.')
                : error is SharedModelUnavailable && error.accessLost
                ? 'Permission needed.'
                : 'Model preparation failed. Check the error and retry.';
          }
        });
      }
    } finally {
      if (sharedAdopted && !sharedReady) {
        try {
          await _resident.invalidate();
        } catch (error) {
          if (mounted)
            setState(() => _error = 'Could not release model files: $error');
        }
      }
      _modelTransferCancellation = null;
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

  Future<void> _changeSharedFolder() async {
    if (_busy) return;
    setState(() {
      _busy = true;
      _noFolder = false;
    });
    var changed = false;
    try {
      final store = await _sharedInventoryStore();
      final current = await store.load();
      final folder = await _pickSharedFolder(
        initialTree: current.preferredTree,
      );
      if (folder != null) {
        var inventory = await store.load();
        final unavailable = _unavailableSharedModel;
        // With the permission back, the documents noted there are the ones.
        if (unavailable != null &&
            unavailable.tree == folder &&
            !unavailable.accessLost) {
          // A provider may have replaced a document under the same name.
          for (final model in [unavailable.model, ?unavailable.alsoTried]) {
            inventory = inventory.forget(folder, model);
          }
        }
        await store.save(inventory.prefer(folder));
        changed = true;
      } else if (mounted) {
        setState(() => _noFolder = true);
      }
    } catch (error) {
      if (mounted) {
        setState(() {
          _error = 'Could not change the shared model folder.';
          _errorDetails = error.toString();
          _detailsErrorLabel = _error;
        });
      }
    } finally {
      if (mounted) setState(() => _busy = false);
    }
    if (changed && mounted) await _prepare(offline: true);
  }

  /// Forgets where the files of [unavailable] were, of both releases of its name
  /// where neither opened. The folder keeps its files.
  Future<void> _forgetSharedRelease(SharedModelUnavailable unavailable) async {
    final store = await _sharedInventoryStore();
    var inventory = await store.load();
    for (final model in [unavailable.model, ?unavailable.alsoTried]) {
      inventory = inventory.forget(unavailable.tree, model);
    }
    await store.save(inventory);
  }

  Future<void> _redownloadSharedModel() async {
    final unavailable = _unavailableSharedModel;
    if (_busy || unavailable == null) return;
    setState(() => _busy = true);
    var forgotten = false;
    try {
      await _forgetSharedRelease(unavailable);
      forgotten = true;
    } catch (error) {
      if (mounted) {
        setState(() {
          _error = 'Could not restart the model download.';
          _errorDetails = error.toString();
          _detailsErrorLabel = _error;
        });
      }
    } finally {
      if (mounted) setState(() => _busy = false);
    }
    if (forgotten && mounted) await _prepare(offline: false);
  }

  void _stopPreparation({bool updateUi = true}) {
    if (!_preparing || _prepareStopped) return;
    try {
      _modelTransferCancellation?.cancel();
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

  /// The load and render documents a read is drawn with, from the reader's
  /// settings, model, voice and seed. A book's narrator is kept under them
  /// ([bookAnchorPath]), so an export finds the narrator through the same
  /// documents (#1354).
  (Map<String, Object?>, Map<String, Object?>) _readDocuments(
    String? cache, {
    required String steering,
    required String? speaker,
    required String? readLanguage,
    PublishedModel? release,
    RenderLater? later,
  }) {
    final settings = _settingsFor(release);
    final load = composeLoadDocument(
      settings,
      cache,
      speaker: speaker,
      offline: later == null
          ? _steeringPreset == null
          : _fetchedSteering(later.render) == null,
    );
    final shared = _sharedModelLoad;
    if (shared != null) {
      applySharedModelForRead(load, shared, speaker: speaker);
    } else if (speaker == null) {
      (load['load'] as Map).remove('speaker');
    }
    if (later != null) {
      if (later.clone case final clone?) _applyCloneAt(load, clone);
      final render = (jsonDecode(jsonEncode(later.render)) as Map)
          .cast<String, Object?>();
      matchPreparedOffline(load, render, _preparedOffline);
      return (load, render);
    }
    _applyClone(load);
    final render = renderOptions(
      saved: settings,
      steering: steering,
      steeringPreset: _steeringPreset,
      streamUnit: _streamChoice,
      supportsStreamUnit:
          _schema != null && hasSchemaOption(_schema!, 'render', 'stream_unit'),
      readSeed: _seedAvailable ? _readSeed : null,
      instruction: _readDescription,
      readLanguage: readLanguage,
    );
    matchPreparedOffline(load, render, _preparedOffline);
    return (load, render);
  }

  /// The sound preset a render document names by address, or null.
  static String? _fetchedSteering(Map<String, Object?> document) {
    final steer = (document['render'] as Map?)?['steer'];
    return steer is String && steer.startsWith('https://') ? steer : null;
  }

  /// The passages to render later (#1545). Null until their file is read.
  RenderQueue? _later;
  bool _laterRunning = false, _laterStop = false, _laterByLimit = false;

  /// The passage being rendered, what the person asked for instead, and how
  /// its turn ended.
  RenderLater? _laterNow;
  Future<void> Function()? _laterTakeover;

  /// The reading that waits for the passage in hand to go on with a chapter.
  _BetweenChapters? _laterBetween;
  bool _laterBegan = false, _laterSaved = false, _laterStopped = false;

  Future<void> _openLater() async {
    try {
      final queue = RenderQueue(
        File('${(await _readRoot()).path}/render-queue.json'),
      );
      await queue.load();
      if (!mounted) return;
      queue.addListener(_laterChanged);
      setState(() => _later = queue);
    } catch (_) {
      // Without its folder the reader has no queue.
    }
  }

  void _laterChanged() {
    if (mounted) setState(() {});
  }

  /// The model files a passage is queued for, without where they are open.
  String get _laterModel {
    final load = (_settings['load'] as Map?) ?? const {};
    return jsonEncode(
      _selectedPublishedModel?.id ??
          [for (final role in const ['model', 'codec', 'voice']) load[role]],
    );
  }

  Future<void> _addLater() async {
    final queue = _later;
    final text = _text.text;
    if (queue == null || _caps == null || text.trim().isEmpty) return;
    final strings = appStrings(context);
    final language = _language;
    try {
      final (_, render) = _readDocuments(
        null,
        steering: _steering.text,
        speaker: _speaker,
        readLanguage: language.send,
      );
      await queue.add(
        RenderLater(
          id: RenderQueue.newId(),
          text: text,
          model: _laterModel,
          render: (jsonDecode(jsonEncode(render)) as Map)
              .cast<String, Object?>(),
          speaker: _speaker,
          clone: _clone?.path,
          anchor: _pinned?.anchorPath,
          send: language.send,
          shown: language.shown,
        ),
      );
    } catch (error) {
      if (mounted) {
        setState(() {
          _error = strings.queueSaveFailed;
          _errorDetails = error.toString();
          _detailsErrorLabel = _error;
        });
      }
    }
  }

  void _stopLater() {
    // A read that waits for the passage in hand is not the queue's: it starts.
    _laterStop = true;
    if (_laterNow != null) _stopRead();
  }

  /// Renders the waiting passages one by one into Saved reads. A read that the
  /// person starts takes its turn first: the passage in hand goes back into
  /// the queue, and the queue goes on after that read.
  Future<void> _runLater() async {
    final queue = _later;
    if (queue == null || _laterRunning || _caps == null) return;
    final strings = appStrings(context);
    final notice = widget.renderQueueNotice ?? ModelDownloadNotice.renderQueue;
    setState(() {
      _laterRunning = true;
      _laterStop = _laterByLimit = false;
    });
    var saved = 0, failed = 0, began = false;
    try {
      await queue.retry();
      notice.listen(
        onTimeout: () {
          _laterByLimit = true;
          _stopLater();
        },
        onStop: _stopLater,
      );
      // Another reader screen, opened by another app's text, may be at it.
      if (!await notice.begin(
        strings.queueChannel,
        channel: strings.queueChannel,
        stop: strings.readerStop,
      )) {
        _status = strings.queueElsewhere;
        return;
      }
      began = true;
      final library = await _readLibrary();
      while (mounted && !_laterStop && _caps != null) {
        if (_busy || _handingOver) {
          // The person's own read, or one going on with another chapter.
          await Future<void>.delayed(const Duration(milliseconds: 250));
          continue;
        }
        // Another screen may have added to it.
        await queue.load();
        final passage = queue.next(_laterModel);
        if (passage == null) break;
        if (await queue.settle(passage, library)) {
          saved++;
          continue;
        }
        if (!mounted || _busy || _handingOver || _laterStop) continue;
        final total = saved + queue.waiting.length;
        unawaited(
          notice.progress(
            saved,
            total,
            text: strings.queuePassage(saved + 1, total),
            paused: strings.queuePaused,
          ),
        );
        _laterBegan = _laterSaved = _laterStopped = false;
        _laterNow = passage;
        queue.current = passage.id;
        try {
          await _speak(silent: true, later: passage);
        } finally {
          _laterNow = null;
          queue.current = null;
        }
        final takeover = _laterTakeover;
        _laterTakeover = null;
        if (_laterSaved) {
          saved++;
          await queue.remove(passage.id);
        } else if (!_laterBegan) {
          // The reader refused to begin and said why, as it would for a read.
          if (_error != null) break;
        } else if (_laterStopped) {
          if (takeover == null) break;
        } else if (mounted) {
          failed++;
          await queue.fail(passage.id, _error ?? 'Read failed.');
          if (mounted) setState(() => _error = _errorDetails = null);
          // Nothing else can be read before a restart.
          if (ResidentWorkerClient.requiresRestart) break;
        }
        if (takeover != null && mounted) {
          // The reading has its notice itself from here.
          _laterBetween = null;
          final reading = takeover();
          // A stopped queue does not stay for it.
          if (_laterStop) {
            unawaited(reading);
            break;
          }
          await reading;
        }
      }
    } catch (error) {
      if (mounted) {
        setState(() {
          _error = strings.queueSaveFailed;
          _errorDetails = error.toString();
          _detailsErrorLabel = _error;
        });
      }
    } finally {
      // A chapter that waited and was not read.
      _laterBetween?.end();
      _laterBetween = null;
      notice.listen();
      if (began && !_laterByLimit) await notice.stop();
      if (!_laterStop && saved + failed > 0) {
        await notice.finished(
          strings.queueChannel,
          [
            if (saved > 0) strings.queueDone(saved),
            if (failed > 0) strings.queueFailed(failed),
          ].join(' '),
          failed: saved == 0,
        );
      }
      if (mounted) {
        setState(() {
          _laterRunning = false;
          if (saved > 0 && !_busy) _status = strings.queueDone(saved);
        });
      }
    }
  }

  /// Speak, Render and the next chapter while the queue works: the passage in
  /// hand waits.
  void _readFirst({bool silent = false, _BetweenChapters? between}) {
    if (_laterNow == null) {
      unawaited(_speak(silent: silent, between: between));
      return;
    }
    if (_laterTakeover != null) {
      between?.end();
      return;
    }
    _laterBetween = between;
    setState(
      () => _laterTakeover = () async {
        // Stopped while it waited.
        if (between?.stopped == true) return;
        await _speak(silent: silent, between: between);
      },
    );
    _stopRead();
  }

  /// Only the queue works: the text, the finished read and Saved reads can be
  /// used meanwhile. What the model is prepared with cannot be changed.
  bool get _onlyQueue => _laterNow != null && _laterTakeover == null;
  bool get _locked => _busy && !_onlyQueue;

  /// A read can be started: nothing runs, or only the queue does.
  bool get _mayRead =>
      (!_busy || (_onlyQueue && _control != null)) &&
      !_keeping &&
      !_savingStreamChoice &&
      _caps != null &&
      _countedReadable;

  /// The library a read is saved in.
  Future<SavedReads> _readLibrary() async => SavedReads(
    widget.readDirectory == null
        ? Directory('${(await readAppSupportDirectory()).path}/reads')
        : await widget.readDirectory!(),
  );

  /// The narrator the reader kept for [book] under its current settings and in
  /// [language] (#1328), or null: on an engine that anchors a read with no
  /// voice, an export of the book starts from it (#1354).
  Future<String?> _keptBookNarrator(
    String epubPath,
    String? cache,
    Map<String, Object?> exportRender,
    String? language,
    PublishedModel? release,
  ) async {
    if (!readAnchors(_caps, exportRender)) return null;
    final inspect =
        widget.offlineBookInspector ??
        (Platform.isAndroid
            ? AndroidEpubInspection().inspect
            : (String path) => inspectEpub(path));
    final book = await inspect(epubPath);
    final (load, render) = _readDocuments(
      cache,
      steering: _steering.text,
      speaker: _speaker,
      readLanguage: language,
      release: release,
    );
    final path = await bookAnchorPath(
      library: await _readLibrary(),
      bookText: book.text,
      options: {'load_document': load, 'render_document': render},
      engineBuild: _engineBuild,
      pins: _sharedModelLoad == null ? const {} : (_sharedModelPins ?? {}),
    );
    return chooseAnchor(book: path);
  }

  /// [render] given the reader's kept narrator for the book at [epubPath]
  /// as `render.anchor_clip`, when it has one (#1354).
  Future<Map<String, Object?>> _narratedExport(
    String epubPath,
    String? cache,
    Map<String, Object?> render,
    String? language,
    PublishedModel? release,
  ) async {
    final narrator = await _keptBookNarrator(
      epubPath,
      cache,
      render,
      language,
      release,
    );
    if (narrator == null) return render;
    return {
      ...render,
      'render': {...(render['render'] as Map), 'anchor_clip': narrator},
    };
  }

  /// The load and render documents an offline book export uses, on every
  /// platform: the reader's settings, its model and voice, chunk streaming, no
  /// short opening chunk and the book's own seeds.
  ///
  /// [language] is what a read would send for the reading language (#1391). A
  /// book has one language, its load's, so it is set there, over a saved one.
  /// Null leaves the load as the saved settings make it. [release] is the one a
  /// book was begun with, where that is not the reader's (#1428).
  (Map<String, Object?>, Map<String, Object?>) _offlineExportDocuments(
    String? cache, {
    required String? language,
    PublishedModel? release,
  }) {
    final settings = _settingsFor(release);
    final load = composeLoadDocument(
      settings,
      cache,
      speaker: _speaker,
      offline: true,
    );
    final shared = _sharedModelLoad;
    if (shared != null) {
      applySharedModelForRead(load, shared, speaker: _speaker);
    } else if (_speaker == null) {
      (load['load'] as Map).remove('speaker');
    }
    if (language != null) (load['load'] as Map)['language'] = language;
    _applyClone(load);
    final render = renderOptions(
      saved: settings,
      steering: _steering.text,
      steeringPreset: _steeringPreset,
      streamUnit: 'chunk',
      supportsStreamUnit:
          _schema != null && hasSchemaOption(_schema!, 'render', 'stream_unit'),
      readSeed: _seedAvailable ? _readSeed : null,
      instruction: _readDescription,
    );
    render.remove('output');
    (render['render'] as Map)['first_chunk_ceiling'] = 0;
    // The read's seed becomes the book's seed root (#1350), so a rolled or
    // pinned seed reaches the audiobook.
    final book = bookRenderDocument(render);
    matchPreparedOffline(load, book, _preparedOffline);
    // The other release is used where it is there, and never fetched.
    if (release != null) (load['load'] as Map)['offline'] = true;
    return (load, book);
  }

  /// [book] is the title of the open book, which is the one exported.
  Future<String?> _chooseExportFormat(String? book) {
    final strings = appStrings(context);
    return showDialog<String>(
      context: context,
      builder: (context) => SimpleDialog(
        title: Text(
          book == null || book.isEmpty
              ? strings.readerExportFormat
              : strings.readerExportBookFormat(book),
        ),
        children: [
          ListTile(
            key: const Key('export_format_m4b'),
            contentPadding: const EdgeInsets.symmetric(horizontal: 24),
            onTap: () => Navigator.pop(context, 'm4b'),
            title: Text(strings.readerExportM4b),
            subtitle: Text(strings.readerExportM4bHelp),
          ),
          ListTile(
            key: const Key('export_format_flac'),
            contentPadding: const EdgeInsets.symmetric(horizontal: 24),
            onTap: () => Navigator.pop(context, 'flac'),
            title: Text(strings.readerExportFlac),
            subtitle: Text(strings.readerExportFlacHelp),
          ),
        ],
      ),
    );
  }

  Directory _androidExportRoot(Directory support) =>
      Directory('${support.path}/audiobook_exports');

  /// An Android export not yet in the person's folder (#1351): offered as
  /// Continue export, after a Stop, a pause at Android's daily limit, or a
  /// restart.
  Future<void> _loadPendingExport() async {
    try {
      final pending = await PendingBookExport.latest(
        _androidExportRoot(await readAppSupportDirectory()),
      );
      if (mounted) setState(() => _pendingExport = pending);
      // No book is open after a restart, so none of its copies is of use.
      await _dropOpenBooks();
    } on FileSystemException {
      // Nothing to continue.
    }
  }

  bool get _exportsAsAndroid =>
      Platform.isAndroid || widget.androidExportForTesting;

  /// The file of the last book opened. On Android it is a copy in private
  /// storage ([keepOpenBook]): the picker's own goes after the import.
  String? _openBookPath;

  /// The open book's file, which Export audiobook exports. Null with no book
  /// open, or where its file is gone: the picker then asks.
  String? get _openBook {
    final path = _openBookPath;
    return _importedBook != null && path != null && File(path).existsSync()
        ? path
        : null;
  }

  Future<void> _dropOpenBooks() async {
    if (!_exportsAsAndroid || _epubImporting) return;
    await dropOpenBooks(await readAppSupportDirectory(), open: _openBookPath);
  }

  /// Android (#1350): the same ggtts-book export as Windows, worked in private
  /// storage keyed by the book so Stop or a killed app resumes, and published
  /// into a folder picked with the system picker. [kept] is a book already
  /// picked, which is not asked for again.
  Future<void> _exportAndroidBook([AndroidBookExportPlace? kept]) async {
    if (_busy) return;
    const picker = MethodChannel('ggtts/epub_picker');
    final before = _statusLine;
    // The open book is the one exported.
    final open = kept == null ? _openBook : null;
    setState(() {
      _busy = true;
      _error = null;
      if (kept == null && open == null) _status = 'Choose an EPUB to export.';
      _workStatus = false;
    });
    String? handle;
    PendingBookExport? chosen;
    var place = kept;
    try {
      if (open != null) {
        place = await keepEpubForExport(
          open,
          _androidExportRoot(await readAppSupportDirectory()),
        );
        if (!mounted) return;
      }
      if (place == null) {
        final picked = await picker.invokeMapMethod<String, Object?>('pick');
        if (picked == null || !mounted) return;
        handle = picked['handle'] as String;
        final root = _androidExportRoot(await readAppSupportDirectory());
        place = await keepEpubForExport(picked['path'] as String, root);
        await picker.invokeMethod<bool>('release', {'handle': handle});
        handle = null;
        if (!mounted) return;
      }
      final language = await _exportLanguage(() => _exportAndroidBook(place));
      if (language == null || !mounted) return;
      final format = await _chooseExportFormat(
        open == null ? null : _importedBook?.title,
      );
      if (format == null || !mounted) return;
      final tree = await _pickSharedFolder();
      if (tree == null || !mounted) return;
      final inspect =
          widget.offlineBookInspector ?? AndroidEpubInspection().inspect;
      final book = await inspect(place.epub);
      chosen = PendingBookExport(
        place: place,
        tree: tree,
        title: book.title,
        format: format,
        language: language.send,
        readIn: language.shown,
      );
    } catch (error) {
      if (mounted) setState(() => _error = error.toString());
    } finally {
      if (handle != null) {
        try {
          await picker.invokeMethod<bool>('release', {'handle': handle});
        } catch (_) {
          // The snapshot is in the app's cache; it goes with it.
        }
      }
      // Read anyway goes on with the copy.
      if (chosen == null && _shownLanguageRefusal?.mayGoOn != true) {
        await place?.discardUnstarted();
      }
      if (mounted && chosen == null) {
        setState(() {
          _busy = false;
          _restoreStatusLine(before);
        });
      }
    }
    if (chosen != null && mounted) await _runAndroidExport(chosen, before);
  }

  /// Continue export (#1351): the export not yet published, with the book,
  /// folder, format and language it was started with, from the chunks already
  /// rendered. The reading language chosen since does not change it (#1391).
  /// On a model that cannot go on in it nothing starts, and the reader keeps
  /// its model.
  ///
  /// A book begun with the other release of the model goes on with that one, as
  /// it was started, where its files still open (#1428). With [inUse] it goes on
  /// with the reader's.
  Future<void> _continueAndroidExport({bool inUse = false}) async {
    if (_busy) return;
    if (!_languageSettled) await _settleLanguage();
    final pending = _pendingExport;
    if (!mounted || _busy || pending == null) return;
    final began = inUse ? null : await _releaseThatBegan(pending.place.work);
    if (!mounted || _busy) return;
    final (:send, :stop) = continuedExport(
      schema: _schema,
      capabilities: _caps,
      published: _selectedPublishedModel?.languages,
      saved: savedLoadLanguage(_settingsFor(began)),
      started: pending.language,
      readIn: pending.readIn,
      resuming: began?.languages,
    );
    if (stop != null) {
      _refuseLanguage(stop, () => unawaited(_continueAndroidExport()));
      return;
    }
    final before = _statusLine;
    setState(() {
      _busy = true;
      _error = null;
    });
    await _runAndroidExport(pending.asking(send), before, began: began);
  }

  /// The status line and whether it is a work outcome, as one value.
  (String, bool) get _statusLine => (_status, _workStatus);

  /// Puts back the status from before an export's picker opened (#1402): a
  /// cancel leaves no prompt, and a failure leaves no "Exporting" line, in
  /// the full play area, on the collapsed row, or as the error's heading.
  void _restoreStatusLine((String, bool) line) {
    _status = line.$1;
    _workStatus = line.$2;
  }

  /// [before] is the status to put back if the export fails, and [began] the
  /// release to export with where that is not the reader's.
  Future<void> _runAndroidExport(
    PendingBookExport export,
    (String, bool) before, {
    PublishedModel? began,
  }) async {
    final strings = appStrings(context);
    var pausedByLimit = false, gone = false;
    final held = _sharedModelLoad != null;
    try {
      final cache = await _cacheDir();
      if (!mounted) return;
      // Release the resident reader before loading a second model for export.
      await (held ? _reopenShared(cache, began) : _resident.invalidate());
      if (!mounted) return;
      final (load, plain) = _offlineExportDocuments(
        cache,
        language: export.language,
        release: began,
      );
      final render = await _narratedExport(
        export.place.epub,
        cache,
        plain,
        export.language,
        began,
      );
      if (!mounted) return;
      final job = widget.offlineExportFactory?.call() ?? OfflineBookExport();
      setState(() {
        _offlineExport = job;
        _exportShare = null;
        _workStatus = true;
        _offlineExportStopRequested = false;
        _pendingExport = export;
        _status = strings.readerExportingAndroid;
      });
      // A foreground service with a progress notification keeps the export
      // rendering while the reader is in the background (#1351). Android ends
      // it at its daily limit for background work: the render then stops, its
      // rendered chunks kept, and the reader offers Continue export.
      final notice = widget.bookExportNotice ?? ModelDownloadNotice.bookExport;
      final name = await withModelDownloadNotice(
        notice,
        export.title.isEmpty ? strings.readerExportAudiobook : export.title,
        channel: strings.readerBookExportsChannel,
        onTimeout: () {
          pausedByLimit = true;
          job.cancel();
        },
        (_) =>
            AndroidBookExportRun(
              place: export.place,
              job: job,
              publish: publishAudiobook,
            ).run(
              loadDocument: load,
              renderDocument: render,
              tree: export.tree,
              title: export.title,
              format: export.format,
              language: export.language,
              readIn: export.readIn,
              onProgress: (progress) {
                unawaited(
                  notice.progress(
                    progress.ready,
                    progress.total,
                    text: strings.readerExportProgress(
                      progress.ready,
                      progress.total,
                    ),
                    paused: strings.readerExportPausedNotice(
                      progress.ready,
                      progress.total,
                    ),
                  ),
                );
                if (mounted && !_offlineExportStopRequested) {
                  setState(() {
                    _exportShare = progress.total > 0
                        ? (progress.ready / progress.total).clamp(0.0, 1.0)
                        : null;
                    _status = strings.readerExportProgress(
                      progress.ready,
                      progress.total,
                    );
                  });
                }
              },
              onPublishing: () {
                if (mounted) {
                  setState(() => _status = strings.readerExportSaving);
                }
              },
            ),
      );
      if (mounted) {
        setState(() {
          _pendingExport = null;
          _status = strings.readerAudiobookSavedAs(name);
        });
      }
    } catch (error) {
      gone = began != null && _filesGone(error);
      if (mounted && !gone) {
        setState(() {
          final stopped = error is GgttsException && error.code == -5;
          if (stopped && pausedByLimit) {
            _status = strings.readerExportPaused;
          } else if (stopped && _offlineExportStopRequested) {
            _status = 'Export stopped. Progress is kept for resuming.';
          } else {
            _error = error.toString();
            _restoreStatusLine(before);
          }
        });
      }
    } finally {
      if (began != null && held && mounted) {
        // The reader's own files again.
        try {
          await _reopenShared(await _cacheDir());
        } catch (error) {
          if (mounted) _error = error.toString();
        }
      }
      _endExport(lost: held && _sharedModelLoad == null);
    }
    if (gone && mounted) await _continueAndroidExport(inUse: true);
  }

  /// A release's files are not where they were, to go on with another.
  bool _filesGone(Object error) =>
      error is SharedModelUnavailable || isMissingCachedModel(error);

  /// With [lost], the reader's model files did not open again: it is prepared
  /// anew before the next read.
  void _endExport({bool lost = false}) {
    if (!mounted) return;
    setState(() {
      _offlineExport = null;
      _busy = false;
      if (lost) {
        _caps = null;
        _schema = null;
      }
    });
  }

  /// The language of an export of the book just picked (#1391): what a read
  /// would be made in, by the same answer. Null when a read would not start
  /// either; the reader then says why, and [again] goes on after Read anyway.
  Future<ReadLanguage?> _exportLanguage(Future<void> Function() again) async {
    if (!_languageSettled) await _settleLanguage();
    if (!mounted) return null;
    final language = _language;
    final stop = _standing(language.stop);
    if (stop == null) return language;
    _refuseLanguage(stop, () => unawaited(again()));
    return null;
  }

  Future<String?> _pickExportBook() async => (await openFile(
    acceptedTypeGroups: [
      XTypeGroup(
        label: appStrings(context).readerEpubFile,
        extensions: ['epub'],
      ),
    ],
  ))?.path;

  /// [picked] is a book already picked, which is not asked for again.
  Future<void> _exportOfflineBook([String? picked]) async {
    if (_busy) return;
    if (_exportsAsAndroid && widget.offlineBookPicker == null) {
      return _exportAndroidBook();
    }
    final before = _statusLine;
    var started = false;
    PublishedModel? began;
    setState(() {
      _busy = true;
      _error = null;
      // The open book is the one exported.
      picked ??= _openBook;
      if (picked == null) _status = 'Choose an EPUB to export.';
      _workStatus = false;
    });
    try {
      final bookPath =
          picked ?? await (widget.offlineBookPicker ?? _pickExportBook)();
      if (bookPath == null || !mounted) return;
      final language = await _exportLanguage(
        () => _exportOfflineBook(bookPath),
      );
      if (language == null || !mounted) return;
      final selected = widget.offlineSavePicker == null
          ? (await getSaveLocation(
              suggestedName: 'audiobook.flac',
              acceptedTypeGroups: [
                XTypeGroup(
                  label: appStrings(context).readerLosslessAudiobook,
                  extensions: ['flac', 'm4b'],
                ),
              ],
            ))?.path
          : await widget.offlineSavePicker!();
      if (selected == null || !mounted) return;
      final output =
          selected.toLowerCase().endsWith('.flac') ||
              selected.toLowerCase().endsWith('.m4b')
          ? selected
          : '$selected.flac';
      if (await File(output).exists()) {
        throw StateError(
          'Choose a new file name; existing files are not replaced.',
        );
      }
      final cache = await _cacheDir();
      if (!mounted) return;
      final work = '$output.ggtts-work';
      // A book begun with the other release goes on with it, unless it has not
      // the language chosen now (#1428).
      began = await _releaseThatBegan(work);
      if (language.send != null &&
          !(began?.languages?.spoken.any(
                (row) => row.askedAs.contains(language.send),
              ) ??
              false)) {
        began = null;
      }
      for (final release in [?began, null]) {
        if (!mounted) return;
        final (load, plain) = _offlineExportDocuments(
          cache,
          language: language.send,
          release: release,
        );
        final render = await _narratedExport(
          bookPath,
          cache,
          plain,
          language.send,
          release,
        );
        if (!mounted) return;
        // Release the resident reader before loading a second model for export.
        await _resident.invalidate();
        if (!mounted) return;
        final job = widget.offlineExportFactory?.call() ?? OfflineBookExport();
        started = true;
        setState(() {
          _offlineExport = job;
          _exportShare = null;
          _workStatus = true;
          _offlineExportStopRequested = false;
          _status = 'Exporting audiobook. Progress is kept beside the output.';
        });
        try {
          await job.run(
            loadDocument: load,
            renderDocument: render,
            epubPath: bookPath,
            workDirectory: work,
            outputPath: output,
          );
          break;
        } catch (error) {
          if (release == null || !_filesGone(error)) rethrow;
        }
      }
      if (mounted) setState(() => _status = 'Audiobook exported.');
    } catch (error) {
      if (mounted) {
        setState(() {
          if (_offlineExportStopRequested &&
              error is GgttsException &&
              error.code == -5) {
            _status = 'Export stopped. Progress is kept for resuming.';
          } else {
            _error = error.toString();
            _restoreStatusLine(before);
          }
        });
      }
    } finally {
      _endExport();
      // A cancelled picker, or a failure before the export began.
      if (!started && mounted) setState(() => _restoreStatusLine(before));
    }
  }

  void _stopOfflineExport() {
    try {
      _offlineExport?.cancel();
      setState(() {
        _offlineExportStopRequested = true;
        _status = 'Stopping export…';
      });
    } catch (error) {
      if (mounted) setState(() => _error = 'Could not stop export: $error');
    }
  }

  Future<void> _openEpub() async {
    setState(() {
      _busy = true;
      _epubImporting = true;
      _epubGeneration++;
      _epubCancelled = false;
      _error = null;
      _errorDetails = null;
      _detailsErrorLabel = null;
      _showErrorDetails = false;
    });
    String? file;
    try {
      ImportedBook? book;
      if (Platform.isAndroid || widget.androidEpubImport != null) {
        final operation =
            widget.androidEpubImport?.call() ?? AndroidEpubImport();
        final keep =
            widget.keepOpenBookForTesting ??
            (widget.androidEpubImport != null
                ? null
                : (String path) async =>
                      keepOpenBook(path, await readAppSupportDirectory()));
        if (keep != null) {
          operation.keep = (path) async => file = await keep(path);
        }
        _epubOperation = operation;
        book = await operation.run();
      } else {
        final path = widget.epubPicker == null
            ? (await openFile(
                acceptedTypeGroups: [
                  XTypeGroup(
                    label: appStrings(context).readerEpubFile,
                    extensions: ['epub'],
                  ),
                ],
              ))?.path
            : await widget.epubPicker!();
        if (path != null) book = await inspectEpub(path);
        file = path;
      }
      if (book != null && mounted && !_epubCancelled) {
        setState(() {
          _text.text = book!.text;
          _importedBook = book;
          _openBookPath = file;
          _chapter = book.startChapter;
          // The book is what the person came for: fold the voice card above
          // it, and drop a message about the text before it.
          _modelExpanded = false;
          if (_caps != null && _pendingToken == null) {
            _status = 'Model ready.';
            _workStatus = false;
          }
          _readToEnd = false;
          _followingRange = null;
          // An unsaved text stays on screen until a chapter is chosen; a
          // chapter of the book before this one does not. It is still in the
          // library, and there again with its book.
          if (_pendingToken == null ||
              _chapterAudio.values.any((a) => a.token == _pendingToken)) {
            _showChapterAudio();
          }
        });
        unawaited(_findBookAudio(book));
      }
    } catch (error) {
      if (mounted &&
          (!_epubCancelled ||
              error is EpubSnapshotCleanupException ||
              error is EpubTokenCleanupException)) {
        setState(() => _recordBookImportError(error));
      }
    } finally {
      _epubOperation = null;
      if (mounted) {
        setState(() {
          _busy = false;
          _epubImporting = false;
        });
        // The copy of the book before, or of one that did not open.
        unawaited(_dropOpenBooks());
      }
    }
  }

  void _recordBookImportError(Object error, {bool cancelling = false}) {
    final previous = _error != null && _error == _detailsErrorLabel
        ? _errorDetails
        : null;
    final cleanup =
        error is EpubSnapshotCleanupException ||
        error is EpubTokenCleanupException;
    final label = cleanup
        ? 'Could not finish cleaning up the book import. Try again.'
        : cancelling && previous != null
        ? _error!
        : cancelling
        ? 'Could not cancel the book import. Wait for it to finish.'
        : 'Could not open this book. Check the EPUB and try again.';
    _error = label;
    _errorDetails = [
      if (previous != null) previous,
      error.toString(),
    ].join('\n');
    _detailsErrorLabel = label;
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
            setState(() => _recordBookImportError(error, cancelling: true));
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
    // Render reports actual piece progress. Only live time labels and the
    // adaptive freshness indicator need periodic updates while waiting.
    _readTicker = _silentRead
        ? null
        : Timer.periodic(const Duration(milliseconds: 250), (_) {
            _readTick.value++;
          });
  }

  void _stopReadTicker() {
    _readTicker?.cancel();
    _readTicker = null;
    _readClock?.stop();
  }

  /// A read is running: its queue is shown and the page is busy with it.
  bool get _readLive => _busy && _queue.running && !_preparing && !_replayed;

  ReadTimingSnapshot? _readTimingSnapshot() {
    if (_readTimingEvents.isEmpty) return null;
    try {
      final trace = ReadTimingTrace.parseJsonLines(
        _readTimingEvents.join('\n'),
      );
      final audio = _deliveryTimings.fold<int>(0, (sum, d) => sum + d.audioMs);
      final generated = _deliveryTimings.fold<int>(
        0,
        (sum, d) => sum + d.waitMs,
      );
      return const ReadTimingReducer().reduce(
        trace,
        legacyRtf: audio > 0 ? generated / audio : null,
        appClockMs: {
          'tap': 0,
          'model_ready': _loadedAfter?.inMilliseconds,
          'first_software_callback': _firstAudioAfter?.inMilliseconds,
        },
      );
    } on ReadTimingFormatException {
      return null;
    }
  }

  ReadTimingSnapshot? _completedReadTimingSnapshot() {
    final snapshot = _readTimingSnapshot();
    return snapshot == null || snapshot.completion == 'incomplete'
        ? null
        : snapshot;
  }

  ReadTimingSnapshot? _provisionalReadTimingSnapshot() {
    try {
      return const ReadTimingReducer().reduceAppCallbacks(
        format: readTimingAppCallbackFormat,
        readId: 'app-$_queueReadId',
        callbacks: [
          for (final delivery in _deliveryTimings)
            ReadTimingAppCallback(
              receivedAtMs: delivery.receivedAtMs,
              audioMs: delivery.audioMs,
            ),
        ],
        appClockMs: {
          'tap': 0,
          'model_ready': _loadedAfter?.inMilliseconds,
          'first_software_callback': _firstAudioAfter?.inMilliseconds,
        },
      );
    } on ReadTimingFormatException {
      return null;
    }
  }

  Widget _playbackTimingPanel(
    ReadTimingSnapshot snapshot, {
    bool provisional = false,
  }) => PlaybackTimingPanel(
    snapshot: snapshot,
    inputText: _diagnosticInputText,
    language: _diagnosticFixtureId == null ? 'Unknown' : 'Hong Kong Cantonese',
    voice: _clone?.name ?? _speaker ?? 'Default',
    decoder: _activeCodecRuntime ?? 'Unknown',
    audioAvailable: _pendingToken != null,
    sourceLabel: provisional
        ? 'App UI receive timestamp · read-tap stopwatch'
        : _diagnosticSource,
    clipType: _diagnosticClipType,
    fixtureId: _diagnosticFixtureId,
    attempt: _diagnosticAttempt?.toString(),
    model: _diagnosticModel ?? 'Unknown',
    benchmarkVerdict: _diagnosticFixtureId == null
        ? 'Not applicable'
        : 'Not recorded here; device gate result is separate',
    provisional: provisional,
  );

  Future<void> _persistReadTimingTrace() async {
    try {
      final events = List<String>.unmodifiable(_readTimingEvents);
      final trace = ReadTimingTrace.parseJsonLines(events.join('\n'));
      if (!RegExp(r'^[A-Za-z0-9_-]{1,128}$').hasMatch(trace.readId)) return;
      final directory = Directory(
        '${(await readAppSupportDirectory()).path}/playback-diagnostics',
      );
      await directory.create(recursive: true);
      final stamp = DateTime.now().toUtc().microsecondsSinceEpoch;
      await File('${directory.path}/trace-$stamp-${trace.readId}.jsonl')
          .writeAsString('${events.join('\n')}\n', flush: true);
    } catch (_) {
      // Diagnostic persistence is best effort and cannot interrupt playback.
    }
  }

  String _displayReaderStatus() {
    final strings = appStrings(context);
    if (_status.startsWith('Rendering piece ') && _plannedPieces != null) {
      return strings.readerRenderPiece(_silentPieces, _plannedPieces!);
    }
    if (_status.startsWith('Rendering audio… ') && _silentPieces > 0) {
      return strings.readerRenderedCount(_silentPieces);
    }
    return _readerMessage(strings, _status);
  }

  /// The software handoff clock ends when output accepts the first PCM.
  String? _readTimingText() {
    final text = appStrings(context);
    final clock = _readClock;
    if (clock == null || (_silentRead && !_replayed)) return null;
    String seconds(Duration d) =>
        text.readerSeconds((d.inMilliseconds / 1000).toStringAsFixed(1));
    final ready = _loadedAfter;
    final first = _firstAudioAfter;
    final origin = _modelReused == true
        ? text.readerTimingReused
        : _nativeLoadDuration != null
        ? text.readerNativeLoad(seconds(_nativeLoadDuration!))
        : text.readerTimingReady;
    if (first != null && _replayed)
      return text.readerReplayHandoff(seconds(first));
    if (first != null) {
      return ready == null
          ? text.readerFirstHandoff(seconds(first))
          : text.readerHandoffDetailed(
              seconds(first),
              origin,
              seconds(ready),
              seconds(first - ready),
            );
    }
    if (!_busy) return null;
    final now = clock.elapsed;
    if (ready == null) return text.readerTimingPrepare(seconds(now));
    return text.readerTimingWaiting(
      origin,
      seconds(ready),
      seconds(now - ready),
    );
  }

  Future<void> _pasteText() async {
    final generation = ++_epubGeneration;
    final previous = _text.value;
    final previousBook = _importedBook;
    final previousChapter = _chapter;
    bool stillCurrent() =>
        mounted &&
        !_locked &&
        generation == _epubGeneration &&
        identical(previousBook, _importedBook) &&
        (previousBook == null || previousChapter == _chapter) &&
        previous == _text.value;
    try {
      final data = await Clipboard.getData(Clipboard.kTextPlain);
      final text = data?.text;
      if (!stillCurrent()) return;
      if (text == null || text.isEmpty) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(content: Text(appStrings(context).readerNoClipboard)),
        );
        return;
      }
      setState(() {
        _text.value = TextEditingValue(
          text: text,
          selection: TextSelection.collapsed(offset: text.length),
        );
        _importedBook = null;
      });
      if (previousBook != null) {
        ScaffoldMessenger.of(context)
          ..hideCurrentSnackBar()
          ..showSnackBar(
            SnackBar(
              content: Text(appStrings(context).readerBookReplaced),
              action: SnackBarAction(
                label: appStrings(context).readerUndo,
                onPressed: () {
                  if (!mounted ||
                      _busy ||
                      generation != _epubGeneration ||
                      _importedBook != null ||
                      _text.text != text) {
                    return;
                  }
                  setState(() {
                    _text.value = previous;
                    _importedBook = previousBook;
                    _chapter = previousChapter;
                  });
                },
              ),
            ),
          );
      }
    } catch (_) {
      if (stillCurrent()) {
        setState(() => _error = 'Could not paste text. Try again.');
      }
    }
  }

  void _clearText() {
    final generation = ++_epubGeneration;
    final previous = _text.value;
    final book = _importedBook;
    final chapter = _chapter;
    setState(() {
      _text.clear();
      _importedBook = null;
    });
    ScaffoldMessenger.of(context)
      ..hideCurrentSnackBar()
      ..showSnackBar(
        SnackBar(
          content: Text(
            book == null
                ? appStrings(context).readerTextCleared
                : appStrings(context).readerBookClosed,
          ),
          action: SnackBarAction(
            label: appStrings(context).readerUndo,
            onPressed: () {
              if (!mounted ||
                  _locked ||
                  generation != _epubGeneration ||
                  _importedBook != null ||
                  _text.text.isNotEmpty) {
                return;
              }
              setState(() {
                _text.value = previous;
                _importedBook = book;
                _chapter = chapter;
              });
            },
          ),
        ),
      );
  }

  bool get _frameSelected => _streamSelected != 'chunk';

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
        _saved = saved;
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

  PublishedModel? get _selectedPublishedModel =>
      selectedPublishedModel(_settings, _catalog);

  /// The release whose talker is in use, also beside a codec or a voice file of
  /// the person's own.
  PublishedModel? get _namedRelease => namedRelease(_settings, _catalog);

  bool get _presetsAvailable {
    return _schema != null &&
        _caps?['steering'] == true &&
        hasSchemaOption(_schema!, 'render', 'steer') &&
        hasSchemaOption(_schema!, 'render', 'steer_scale') &&
        hasSchemaOption(_schema!, 'render', 'steer_layers') &&
        _usingPublishedModel;
  }

  /// The release the presets were made for. The one it updates has the same
  /// weights but for the row it adds (#1428).
  static const _presetModel = 'hk-cantonese-1.7b';

  bool get _usingPublishedModel {
    final load = (_settings['load'] as Map?) ?? const {};
    return (load['engine'] == null ||
            load['engine'] == 'auto' ||
            load['engine'] == 'qwen3-tts') &&
        (load['model'] == null ||
            load['model'] == _presetModel ||
            load['model'] ==
                _catalog
                    .where((model) => model.id == _presetModel)
                    .firstOrNull
                    ?.updates
                    ?.id) &&
        load['codec'] == null &&
        load['voice'] == null;
  }

  Future<void> _showChapterPicker() async {
    final book = _importedBook;
    if (book == null || _chapterPickerOpen) return;
    _chapterPickerOpen = true;
    try {
      final selected = await showDialog<int>(
        context: context,
        builder: (_) => RepaintBoundary(
          key: _diagnosticChapterBoundary,
          child: ChapterPicker(
            titles: book.chapterTitles,
            selected: _chapter,
            withAudio: identical(book, _audioBook)
                ? _chapterAudio.keys.toSet()
                : const {},
          ),
        ),
      );
      if (mounted && identical(_importedBook, book) && selected != null) {
        _chooseChapter(selected);
      }
    } finally {
      _chapterPickerOpen = false;
    }
  }

  Widget _chapterBar(ImportedBook book, {bool quiet = false}) => ChapterBar(
    titles: book.chapterTitles,
    chapter: _chapter,
    hasAudio:
        identical(book, _audioBook) && _chapterAudio.containsKey(_chapter),
    quiet: quiet,
    onChoose: _chooseChapter,
    onList: _showChapterPicker,
  );

  /// Goes to a chapter, and takes what is sounding along (#1520): a read aloud
  /// stops and starts there, and where a recording plays, that chapter's plays
  /// or is read. While Render runs, or nothing sounds, it only shows it.
  void _chooseChapter(int index) {
    if (index == _chapter) return;
    final player = _completedPlayer.currentState;
    final sounding = !_locked && player?.sounding == true;
    _viewChapter(index);
    if (_handingOver) return;
    if (sounding) {
      _handingOver = true;
      unawaited(
        player!
            .interrupt()
            .then<Object?>((_) => null, onError: (Object error) => error)
            .then((error) {
              _handingOver = false;
              if (!mounted) return;
              if (error != null) {
                // It may still sound: nothing starts on top of it.
                setState(() => _error = _errorText(error));
              } else if (!_locked) {
                // The chapter on screen now: a later choice counts.
                _startChapter(silent: false);
              }
            }),
      );
    } else if (_restartChapter != null) {
      // Already on the way to another chapter: this one instead.
      _restartChapter = index;
    } else if (_replayActive) {
      _restartBook = _importedBook;
      _restartChapter = index;
      _stopReplay(forChapter: true);
    } else if (_activeStartChapter != null && !_silentRead && _paused) {
      // Nothing sounds: the paused read ends, and the chapter waits for Speak.
      _stopRead();
    } else if (_activeStartChapter != null && !_silentRead) {
      // Before the read has its controls, it is moved once it has them.
      _restartAtChapter();
    }
  }

  /// A recording is stopping for the chapter just chosen.
  bool _handingOver = false;

  /// Plays the chapter on screen where it has audio, else makes it. [between]
  /// where the reading comes from another chapter.
  void _startChapter({required bool silent, _BetweenChapters? between}) {
    if (silent || !identical(_importedBook, _audioBook)) {
      unawaited(_speak(silent: silent, between: between));
      return;
    }
    // The player of the chapter before goes, also where this one is stopped.
    setState(_showChapterAudio);
    if (_chapterAudio[_chapter] == null) {
      if (_caps != null) {
        _readFirst(between: between);
      } else {
        between?.end();
      }
      return;
    }
    _handingOver = true;
    final binding = WidgetsBinding.instance;
    binding.addPostFrameCallback((_) {
      _handingOver = false;
      final player = _completedPlayer.currentState;
      if (!mounted || _locked || between?.stopped == true) {
        between?.end();
      } else if (_chapterPlayed && player != null) {
        unawaited(player.play().whenComplete(() => between?.end()));
      } else if (!_chapterPlayed && _caps != null) {
        // Another chapter, with no audio, was chosen in between.
        _readFirst(between: between);
      } else {
        between?.end();
      }
    });
    // Off screen nothing is drawn, and the chapter's player is made by a frame.
    if (!binding.framesEnabled) binding.scheduleWarmUpFrame();
  }

  /// A chapter's recording played to its end: with **Read to end of book** on,
  /// the reading goes on with the next chapter.
  bool _recordingEnded(ReadPlaybackTurn? turn) {
    final book = _importedBook;
    final next = book == null || !_readToEnd
        ? null
        : _chapterAfter(book, _chapter, silent: false);
    if (next == null ||
        _locked ||
        _benchmarking ||
        _handingOver ||
        !_chapterPlayed ||
        (_caps == null && _chapterAudio[next] == null)) {
      return false;
    }
    final between = _BetweenChapters(turn);
    _viewChapter(next);
    _startChapter(silent: false, between: between);
    return true;
  }

  /// The chapter a reading to the end of [book] goes on with after [chapter],
  /// or null at the end. Live, a chapter chosen as this one ended counts.
  /// Render skips chapters that have audio, and both skip one with nothing to
  /// say, such as a line of stars.
  int? _chapterAfter(ImportedBook book, int chapter, {required bool silent}) {
    if (!silent && _chapter != chapter) return _chapter;
    for (var i = chapter + 1; i < book.chapterTitles.length; i++) {
      final made =
          silent && identical(book, _audioBook) && _chapterAudio.containsKey(i);
      if (!made && _sayable.hasMatch(book.chapterText(i))) return i;
    }
    return null;
  }

  static final _sayable = RegExp(r'[\p{L}\p{N}]', unicode: true);

  static String _errorText(Object error) =>
      error is StateError ? error.message : error.toString();

  void _viewChapter(int index) {
    setState(() {
      _chapter = index;
      // A read shows its chapter's audio when it ends.
      if (_turnChapter == null && !_benchmarking) {
        _showChapterAudio();
        if (!_busy &&
            _completedRead == null &&
            _caps != null &&
            _error == null) {
          // Nothing of the other chapter's read is left to show.
          _status = 'Model ready.';
          _workStatus = false;
          _queue.completed();
        }
      }
      if (_follower != null) {
        _followReading = false;
      } else {
        _followingRange = null;
      }
    });
  }

  void _updateFollowing(ImportedBook book, ReadingFollower follower) {
    if (!mounted ||
        !identical(_importedBook, book) ||
        !identical(_follower, follower))
      return;
    final range = _followObservationFresh ? follower.current : null;
    var nextChapter = _chapter;
    if (_followReading && range != null) {
      var low = 0, high = book.chapterOffsets.length;
      while (low < high) {
        final mid = (low + high) ~/ 2;
        if (book.chapterOffsets[mid] <= range.start) {
          low = mid + 1;
        } else {
          high = mid;
        }
      }
      if (low > 0) nextChapter = low - 1;
    }
    if (_followingRange?.start != range?.start ||
        _followingRange?.end != range?.end ||
        nextChapter != _chapter) {
      setState(() {
        _followingRange = range;
        _chapter = nextChapter;
      });
    }
  }

  void _resumeFollowing() {
    setState(() => _followReading = true);
    _updateFollowing(_importedBook!, _follower!);
  }

  /// A read, taking its turn with Android's text-to-speech, which reads with
  /// a ggtts engine of its own in this process: refused while that one reads.
  Future<void> _speak({
    bool observeEvidence = false,
    bool renderAgain = false,
    bool silent = false,
    String? benchmarkText,
    String? previewText,
    RenderLater? later,
    int? chapter,
    _BetweenChapters? between,
  }) async {
    // Reserve the UI before the platform round trip. Two taps can arrive
    // before Flutter paints the disabled buttons.
    if (!mounted || _busy) {
      between?.end();
      return;
    }
    setState(() {
      _busy = true;
      _readInterrupted = false;
      _error = null;
      _errorDetails = null;
      _detailsErrorLabel = null;
      _showErrorDetails = false;
    });
    // A queued passage starts under the person's hands: they may be typing.
    if (benchmarkText == null && later == null) {
      FocusScope.of(context).unfocus();
      if (_activityScroll.hasClients) _activityScroll.jumpTo(0);
    }
    var entered = false;
    try {
      entered = await _systemEngine.readStarted();
      if (!entered) {
        between?.end();
        if (mounted) {
          setState(
            () => _error = "Android's text-to-speech is reading with ggtts. Try again when it ends.",
          );
        }
        return;
      }
      // The read is in the stored language, so it waits for that (#1391).
      if (!_languageSettled && mounted) await _settleLanguage();
    } on PlatformException catch (error) {
      between?.end();
      if (entered) await _systemEngine.readEnded();
      if (mounted) {
        setState(() {
          _error = 'Could not start the read. Try again.';
          _detailsErrorLabel = _error;
          _errorDetails = error.toString();
        });
      }
      return;
    } finally {
      // _speakTurn validates the options and takes over synchronously.
      if (mounted) setState(() => _busy = false);
    }
    try {
      if (!mounted) return;
      await _speakTurn(
        observeEvidence: observeEvidence,
        renderAgain: renderAgain,
        silent: silent,
        benchmarkText: benchmarkText,
        previewText: previewText,
        later: later,
        chapter: chapter,
        between: between,
      );
    } finally {
      // Nothing to end where this read took the notice over.
      between?.end();
      await _systemEngine.readEnded();
    }
  }

  Future<void> _speakTurn({
    bool observeEvidence = false,
    bool renderAgain = false,
    bool silent = false,
    String? benchmarkText,
    String? previewText,
    RenderLater? later,

    /// The chapter to render where it is not the one on screen.
    int? chapter,
    _BetweenChapters? between,
  }) async {
    final adaptive = !silent && _adaptiveTrial;
    // A queued passage changes nothing on the page, such as what Undo brings back.
    if (later == null) _epubGeneration++;
    if (later == null && _steeringPreset != null && !_presetsAvailable) {
      setState(
        () => _error = 'These presets require the published Hong Kong Cantonese model. Select the model again or clear the preset.',
      );
      return;
    }
    // A benchmark reads its own fixed text, in the language of the load.
    final language = later != null
        ? ReadLanguage(send: later.send, shown: later.shown)
        : benchmarkText == null
        ? _language
        : const ReadLanguage();
    final languageStop = _standing(language.stop);
    if (languageStop != null) {
      _refuseLanguage(
        languageStop,
        () => unawaited(
          _speak(
            observeEvidence: observeEvidence,
            renderAgain: renderAgain,
            silent: silent,
            previewText: previewText,
            chapter: chapter,
          ),
        ),
      );
      return;
    }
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
    _livePieces = 0;
    _workStatus = false;
    _plannedPieces = _generationEndMs = _planStreamStartUs = null;
    _readTimingEvents.clear();
    _readTimingUnavailableReason = null;
    _readCompleted = false;
    _endHere = false;
    _adaptiveTrialId = null;
    _adaptiveClockId = null;
    _adaptiveRateMillionths = null;
    _adaptiveRateStale = false;
    _adaptivePending = null;
    _adaptiveTarget = null;
    _adaptiveMetricsAtUs = null;
    _adaptiveFailure = null;
    _adaptiveMonitorClosing = false;
    final queueReadId = ++_queueReadId;
    final pendingBefore = _pendingToken;
    _queue.begin(queueReadId);
    _laterBegan = later != null;
    setState(() {
      _busy = true;
      _silentRead = silent;
      _silentGenerationMs = _silentAudioMs = null;
      _silentPieces = 0;
      _replayed = false;
      _replayedLanguage = _readingLanguage = language.shown;
      // Earlier completed reads remain in the library until explicitly managed.
      // A queued passage leaves the read on the page alone.
      if (later == null) _pendingToken = null;
      _error = null;
      _errorDetails = null;
      _detailsErrorLabel = null;
      _showErrorDetails = false;
      _status = silent ? 'Preparing render…' : 'Preparing read…';
      _startReadClock();
    });
    final book = benchmarkText == null && previewText == null && later == null
        ? _importedBook
        : null;
    final text =
        later?.text ??
        benchmarkText ??
        previewText ??
        (book != null && book.chapterOffsets.length == book.chapterTitles.length
            ? (chapter == null || chapter == _chapter
                  ? _currentChapterText(book)
                  : book.chapterText(chapter))
            : _text.text);
    _diagnosticInputText = text;
    _diagnosticClipType = benchmarkText != null
        ? 'Public benchmark fixture'
        : book != null
        ? 'EPUB chapter'
        : 'Reader input';
    _diagnosticAttempt = queueReadId;
    _diagnosticFixtureId = benchmarkText == null
        ? null
        : _activeBenchmarkFixtureId;
    _diagnosticSource = benchmarkText == null
        ? book != null
              ? 'Local EPUB chapter'
              : 'Reader input · source metadata unavailable'
        : _activeBenchmarkSource ??
              'Public benchmark fixture source unavailable';
    _diagnosticModel = benchmarkText == null
        ? _selectedPublishedModel?.id ??
              (((_settings['load'] as Map?)?['model'] as String?) ?? 'Unknown')
        : _activeBenchmarkModel ?? 'Unknown';
    final startChapter = book == null ? null : chapter ?? _chapter;
    final toEnd = book != null && _readToEnd;
    _activeStartChapter = startChapter;
    final turnChapter = _chapter;
    // A queued passage is no chapter's read: the page's player stays with the
    // chapter on screen.
    if (later == null) _turnChapter = turnChapter;
    final followAudio =
        !silent &&
        book != null &&
        book.chapterOffsets.length == book.chapterTitles.length &&
        _supportsEvidence &&
        !_frameSelected &&
        (widget.followPlaybackOverride ??
            (Platform.isAndroid &&
                (_adaptiveTrial || experimentalAndroidPlayback)));
    final followHandoff =
        !silent &&
        book != null &&
        book.chapterOffsets.length == book.chapterTitles.length &&
        _supportsEvidence &&
        !_adaptiveTrial &&
        !_frameSelected &&
        !followAudio &&
        !Platform.isAndroid &&
        (widget.followHandoffOverride ??
            (widget.controlEntry == null &&
                PlaybackSession.nativeHandoffAvailable));
    final followGeneration =
        !silent &&
        book != null &&
        book.chapterOffsets.length == book.chapterTitles.length &&
        _supportsEvidence &&
        !_frameSelected &&
        !followAudio &&
        !followHandoff &&
        !Platform.isAndroid;
    final follower = followAudio || followHandoff || followGeneration
        ? ReadingFollower(
            text,
            sourceOffset: book.chapterOffsets[startChapter!],
            followGeneration: followGeneration,
          )
        : null;
    _follower = follower;
    _followingGeneration = followGeneration;
    _followingHandoff = followHandoff;
    _followingRange = null;
    _followReading = true;
    _followObservationFresh = false;
    var followSequence = 0;
    Timer? followExpiry;
    final steering = _steering.text;
    final speaker = _speaker;
    String? completedStatus;
    String? endNotice;
    Map<String, Object?>? evidenceSummary;
    // The notification offers Stop from the start, before there is a read to
    // stop: it is kept until then.
    var started = false, stopFirst = false;
    // The audio this turn made: the page's read, or a queued passage's.
    String? passageMade;
    String? made() => later == null ? _pendingToken : passageMade;
    void keep(String? token) =>
        later == null ? _pendingToken = token : passageMade = token;
    final alone = !silent && (benchmarkText != null || previewText != null);
    final notice = widget.readPlaybackNotice ?? ReadPlaybackNotice.instance;
    try {
      if (later == null) await _completedPlayer.currentState?.interrupt();
      if (!mounted) return;
      // A benchmark and a voice preview end when the app is left: one
      // measures the phone with the screen on, the other is a few seconds.
      if (alone) notice.alone(true);
      // Stopped on the way from the chapter before this one.
      stopFirst = between?.stopped ?? false;
      if (!silent && !alone && !stopFirst) {
        _playbackTurn = notice.begin(
          appStrings(context),
          title: book?.title ?? '',
          onPlay: () {
            if (_paused) unawaited(_togglePause());
          },
          onPause: () {
            if (_audioReady && !_paused) unawaited(_togglePause());
          },
          onStop: () {
            if (_replayActive) {
              _stopReplay();
            } else if (started) {
              _stopRead();
            } else {
              stopFirst = true;
              // Nothing follows: not the next chapter, and not one chosen
              // before the press (#1535).
              _endHere = true;
              _restartBook = null;
              _restartChapter = null;
            }
          },
        );
      }
      final cache = await _cacheDir();
      if (!mounted) return;
      final readRoot = widget.readDirectory == null
          ? Directory('${(await readAppSupportDirectory()).path}/reads')
          : await widget.readDirectory!();
      final library = SavedReads(readRoot);
      if (!mounted) return;
      _library = library;
      if (ResidentWorkerClient.requiresRestart) {
        throw StateError(
          'A session could not be safely closed. Restart the app.',
        );
      }
      final adaptiveWait =
          adaptiveBufferWait(_settings) ??
          (_adaptiveTrial
              ? (widget.adaptiveConfig?['waitMs'] ?? _sharedAdaptiveWait)
              : null);
      if (!silent && (adaptiveWait ?? 0) > 0 && !adaptive) {
        throw UnsupportedError(
          'Adaptive software buffering is unavailable in this reader. Turn it off to continue.',
        );
      }
      final (load, render) = _readDocuments(
        cache,
        steering: steering,
        speaker: later == null ? speaker : later.speaker,
        readLanguage: language.send,
        later: later,
      );
      // A preview of a rolled voice (#1325) reads at most a few seconds.
      if (previewText != null) {
        (render['render'] as Map)['max_read_s'] = previewSeconds;
      }
      final prebufferMs = silent
          ? 0
          : effectivePlaybackPrebufferMs(
              _settings,
              trialMs: const int.fromEnvironment('GGTTS_TRIAL_PREBUFFER_MS'),
            );
      final options = <String, Object?>{
        'load_document': load,
        'render_document': render,
        'playback_prebuffer_ms': prebufferMs,
        readLanguageOption: ?language.shown,
        renderLaterOption: ?later?.id,
        if (!silent && adaptiveWait != null)
          'output_policy': {'adaptive_buffer_ms': adaptiveWait},
        if (adaptive && _adaptiveOpening != null)
          'planning_policy': {
            'kind': 'adaptive-v1',
            'opening_ceiling': _adaptiveOpening,
            'wait_ms': adaptiveWait,
          },
      };
      if (benchmarkText != null) {
        final rawLoad = load['load'] as Map;
        final loadFields = <String, Object?>{
          if (rawLoad['threads'] is int) 'threads': rawLoad['threads'],
          if (rawLoad['offline'] is bool) 'offline': rawLoad['offline'],
          if (rawLoad['engine'] == 'qwen3-tts' ||
              rawLoad['engine'] == 'kitten-tts-2' ||
              rawLoad['engine'] == 'auto')
            'engine': rawLoad['engine'],
          if (rawLoad['device'] == 'cpu' || rawLoad['device'] == 'auto')
            'device': rawLoad['device'],
          if (const {
            'ggml',
            'litert-cpu',
            'litert-gpu',
            'litert-gpu-fp16',
          }.contains(rawLoad['codec_runtime']))
            'codec_runtime': rawLoad['codec_runtime'],
          'speaker_configured': rawLoad['speaker'] != null,
          if (const {
            'hk_voice_343',
            'hk_voice_777',
          }.contains(rawLoad['speaker']))
            'speaker': rawLoad['speaker'],
        };
        _benchmarkOptions = {
          'load_non_file_settings': loadFields,
          'render_document': benchmarkSafeDocument(render),
          'playback_prebuffer_ms': prebufferMs,
          if (_adaptiveTrial)
            'adaptive_buffer_ms':
                adaptiveWait ?? widget.adaptiveConfig?['waitMs'],
          if (_adaptiveTrial && _adaptiveOpening != null)
            'adaptive_opening_ceiling': _adaptiveOpening,
          if (_adaptiveTrial &&
              (_sharedAdaptiveWait != null ||
                  const bool.fromEnvironment(
                    'GGTTS_ADAPTIVE_BOUNDARY_PREFETCH',
                  )))
            'adaptive_boundary_prefetch': true,
          if (const bool.fromEnvironment('GGTTS_TRIAL_BUFFER_DIAGNOSTICS'))
            'software_buffer_diagnostics': true,
          'shared_install_pins': _sharedModelPins,
          'selected_model': _selectedPublishedModel?.id,
          'device_profile':
              const {
                'android-gpu',
                'android-cpu',
                'cpu',
              }.contains(_deviceProfile?.name)
              ? _deviceProfile?.name
              : null,
          'codec_runtime_observed':
              const {
                'ggml',
                'litert-cpu',
                'litert-gpu',
                'litert-gpu-fp16',
              }.contains(_activeCodecRuntime)
              ? _activeCodecRuntime
              : null,
        };
      }
      // A finished read with the same text, model files, voice and render
      // settings plays from its saved audio: no load, no render (#862).
      String? key;
      try {
        key = await replayKey(
          text: text,
          options: options,
          engineBuild: _engineBuild,
          pins: _sharedModelLoad == null ? const {} : (_sharedModelPins ?? {}),
        );
      } catch (_) {
        key = null;
      }
      if (key != null) options[replayKeyOption] = key;
      if (book != null) {
        options[bookChapterKey] = bookChapterOption(
          book: _idOfBook(book),
          chapter: startChapter!,
          language: language.shown,
        );
      }
      if (!silent &&
          previewText == null &&
          key != null &&
          !renderEveryReadForTesting &&
          mayReplayRead(
            renderAgain: renderAgain,
            observeEvidence: observeEvidence,
            followsBook: follower != null,
          )) {
        final saved = await findReplay(library, key);
        if (!mounted) return;
        if (saved != null &&
            !stopFirst &&
            startChapter != null &&
            identical(_importedBook, book) &&
            _chapter != startChapter) {
          // Another chapter was chosen while this one was looked up.
          _restartBook = book;
          _restartChapter = _chapter;
          _queue.stopped();
          completedStatus = 'Replay stopped.';
          return;
        }
        if (saved != null && !stopFirst) {
          final replayed = await _playReplay(saved, queueReadId);
          if (replayed != null) {
            completedStatus = replayed;
            if (mounted &&
                _queueReadId == queueReadId &&
                _readCompleted &&
                benchmarkText == null) {
              _selectCompletedRead(
                saved.token,
                saved.audioPath,
                language.shown,
              );
              _completedText = text;
              if (startChapter != null && identical(book, _audioBook)) {
                _chapterAudio[startChapter] = (
                  token: saved.token,
                  path: saved.audioPath,
                  language: language.shown,
                  pending: saved.pending,
                );
              }
            }
            return;
          }
          // The saved audio could not be opened: render the read instead.
          if (!mounted) return;
        }
      }
      // The narrator (#1328), on an engine that anchors a read with no voice:
      // Render again's own, else the book's, else the chosen pin's. A read
      // given none sets one and keeps it beside its audio.
      final anchors = benchmarkText == null && readAnchors(_caps, render);
      String? anchorClip, bookAnchor;
      if (anchors) {
        final again = renderAgain && key != null
            ? await findReplay(library, key)
            : null;
        if (book != null) {
          bookAnchor = await bookAnchorPath(
            library: library,
            bookText: book.text,
            options: options,
            engineBuild: _engineBuild,
            pins: _sharedModelLoad == null
                ? const {}
                : (_sharedModelPins ?? {}),
          );
        }
        anchorClip = await chooseAnchor(
          renderAgain: again == null
              ? null
              : await anchorBeside(again.audioPath),
          book: bookAnchor,
          pin: later == null ? _pinned?.anchorPath : later.anchor,
        );
        if (!mounted) return;
      }
      if (later != null && (_laterStop || _laterTakeover != null)) {
        stopFirst = true;
      }
      if (stopFirst) {
        _queue.stopped();
        completedStatus = 'Read stopped.';
        return;
      }
      _gate = ReadControlGate();
      started = true;
      _cancellable = _caps?['cancellable'] == true;
      _audioReady = false;
      _paused = false;
      final controlEvents = ReceivePort();
      await Isolate.spawn(
        widget.controlEntry ??
            (silent
                ? (_cancellable
                      ? controlWorkerSilent
                      : controlWorkerSilentWithoutCancellation)
                : adaptive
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
      if (adaptive) {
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
      // The queue was stopped, or a read asked for, while this passage was
      // being prepared.
      if (later != null && (_laterStop || _laterTakeover != null)) {
        _gate.requestStop();
      }
      if (mounted) setState(() {});
      // Another chapter was chosen while this read was being prepared.
      if (startChapter != null && !silent && _chapter != startChapter) {
        _restartAtChapter();
      }
      final port = ReceivePort();
      Isolate? queueMonitor;
      ReceivePort? queueMonitorExit;
      var monitorShutdownSafe = true;
      var adaptiveOwnershipSafe = !adaptive;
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
        if ((later == null
                ? _steeringPreset != null
                : _fetchedSteering(render) != null) &&
            (widget.prefetchSteeringOverride != null ||
                (widget.prepare == null &&
                    widget.prepareWithProgress == null))) {
          if (mounted) setState(() => _status = 'Preparing sound preset…');
          bool prefetched;
          try {
            final url = (render['render'] as Map)['steer'] as String;
            final effectiveCache =
                (load['load'] as Map)['cache_dir'] as String?;
            prefetched =
                await (widget.prefetchSteeringOverride ?? _prefetchSteering)(
                  url,
                  effectiveCache,
                );
          } catch (_) {
            if (!_gate.stopRequested && mounted) rethrow;
            _queue.stopped();
            completedStatus = 'Read stopped.';
            return;
          }
          if (_gate.stopRequested || !mounted) {
            _queue.stopped();
            completedStatus = 'Read stopped.';
            return;
          }
          if (prefetched && _preparedOffline != null) {
            (load['load'] as Map)['offline'] = _preparedOffline;
          }
        }
        final request = <String, Object?>{
          'port': port.sendPort,
          if (benchmarkText != null) 'benchmark': true,
          'load': load,
          'render': render,
          'options': options,
          'library': library.root.path,
          'anchors': anchors,
          'anchorClip': ?anchorClip,
          'text': text,
          if (silent) 'silent': true else 'audio': initial['audio'],
          'token': initial['token'],
          if (!silent && widget.controlEntry == null) 'stopController': control,
          'cancellable': _cancellable,
          if (adaptive) 'adaptiveClock': initial['adaptiveClock'],
          'queueMonitorManaged': !silent,
          'playbackPrebufferMs': prebufferMs,
          if (const bool.fromEnvironment('GGTTS_TRIAL_BUFFER_DIAGNOSTICS'))
            'trialBufferDiagnostics': true,
          if (observeEvidence) 'observeEvidence': true,
          if (followAudio || followHandoff || followGeneration)
            'followEvidence': true,
          'boundaryEvents': adaptive,
          'captureReadTiming':
              !silent && (_playbackDiagnostics || benchmarkText != null),
          'adaptiveTrial': adaptive,
          if (adaptive && _adaptiveOpening != null)
            'adaptivePlanningOpening': _adaptiveOpening,
          if (adaptive)
            'adaptiveWaitMs': adaptiveWait ?? widget.adaptiveConfig?['waitMs'],
          'adaptiveReadId': queueReadId,
          'adaptiveUiManaged': adaptive,
          'requireBoundaries': adaptive,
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
          if (const bool.fromEnvironment('GGTTS_TRACE_PIECE_TIMING') &&
              message['adaptiveTrackTrace'] is Map &&
              message['adaptiveReadId'] == _queueReadId) {
            debugPrint(
              'ggtts-track ${jsonEncode(message['adaptiveTrackTrace'])}',
            );
            continue;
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
              // The direct consumer handoff can arrive long before its relay
              // through the busy producer. Until the output monitor reports,
              // occupancy is unavailable, not still starting.
              _queue.audioReady();
              setState(() {
                _firstAudioAfter ??= Duration(microseconds: mono - start);
                if (!_playbackDiagnostics) {
                  _readTicker?.cancel();
                  _readTicker = null;
                }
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
            final observedAt = value['observedAtUs'];
            final now = Timeline.now;
            if (observedAt is! int ||
                observedAt <= 0 ||
                observedAt > now ||
                now - observedAt > 1000000 ||
                (_adaptiveMetricsAtUs != null &&
                    observedAt < _adaptiveMetricsAtUs!)) {
              continue;
            }
            setState(() {
              _adaptiveRateMillionths = value['rate'] as int?;
              _adaptiveRateStale = value['stale'] == true;
              _adaptivePending = value['pending'] as int?;
              _adaptiveTarget = value['target'] as int?;
              _adaptiveMetricsAtUs = observedAt;
            });
            continue;
          }
          if (followAudio &&
              _adaptiveTrial &&
              follower != null &&
              message['adaptiveReadId'] == queueReadId &&
              message['adaptivePresentation'] is Map &&
              !_gate.stopRequested &&
              !_gate.terminal) {
            final position = message['adaptivePresentation'] as Map;
            final observedAt = position['observedAtUs'];
            final now = Timeline.now;
            if (observedAt is int &&
                observedAt <= now &&
                now - observedAt <= 1000000 &&
                position['head'] is int &&
                position['submitted'] is int &&
                position['rate'] is int) {
              follower.observe(
                head: position['head'] as int,
                submitted: position['submitted'] as int,
                rate: position['rate'] as int,
              );
              _followObservationFresh = follower.valid;
              followExpiry?.cancel();
              followExpiry = Timer(const Duration(seconds: 2), () {
                if (mounted && identical(_follower, follower)) {
                  _followObservationFresh = false;
                  _updateFollowing(book, follower);
                }
              });
              _updateFollowing(book, follower);
            }
            continue;
          }
          if (message['silentStopCheck'] case final SendPort reply) {
            reply.send(
              silent && queueReadId == _queueReadId && _gate.stopRequested,
            );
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
            if (followHandoff &&
                follower != null &&
                message['readId'] == queueReadId) {
              final sequence = message['sequence'];
              if (message['monitorEnded'] == true) {
                follower.invalidate();
                _followObservationFresh = false;
                _updateFollowing(book, follower);
              } else if (sequence is int && sequence > followSequence) {
                followSequence = sequence;
                if (message['handoffValid'] == false) {
                  follower.invalidate();
                  _followObservationFresh = false;
                  _updateFollowing(book, follower);
                  if (mounted) setState(() {});
                } else if (message['handoffValid'] == true &&
                    message['handedOff'] is int &&
                    message['observedAtUs'] is int &&
                    Timeline.now - (message['observedAtUs'] as int) >= 0 &&
                    Timeline.now - (message['observedAtUs'] as int) <=
                        1000000) {
                  final head = message['handedOff'] as int;
                  follower.observe(
                    head: head,
                    submitted: head,
                    rate: (message['handoffRate'] as int?) ?? 0,
                  );
                  _followObservationFresh = follower.valid;
                  followExpiry?.cancel();
                  followExpiry = Timer(const Duration(seconds: 2), () {
                    if (mounted && identical(_follower, follower)) {
                      _followObservationFresh = false;
                      _updateFollowing(book, follower);
                    }
                  });
                  _updateFollowing(book, follower);
                }
              }
            }
            if (followAudio &&
                follower != null &&
                message['readId'] == queueReadId) {
              final sequence = message['sequence'];
              if (message['monitorEnded'] == true) {
                follower.invalidate();
                _followObservationFresh = false;
                _updateFollowing(book, follower);
              } else if (sequence is int && sequence > followSequence) {
                followSequence = sequence;
                if (message['presentationValid'] == false) {
                  final wasAvailable = follower.valid && !follower.suspended;
                  if (_routeRecoveryEnabled) {
                    follower.suspend();
                  } else {
                    follower.invalidate();
                  }
                  _followObservationFresh = false;
                  _updateFollowing(book, follower);
                  if (wasAvailable && mounted) setState(() {});
                } else if (_routeRecoveryEnabled &&
                    follower.suspended &&
                    message['presentationRecovery'] is Map &&
                    message['observedAtUs'] is int &&
                    Timeline.now - (message['observedAtUs'] as int) >= 0 &&
                    Timeline.now - (message['observedAtUs'] as int) <=
                        1000000) {
                  final recovery = message['presentationRecovery'] as Map;
                  try {
                    final recovered = follower.recover(
                      head: recovery['head'] as int,
                      submitted: recovery['submitted'] as int,
                      rate: recovery['rate'] as int,
                      fence: recovery['fence'] as int,
                    );
                    _followObservationFresh = recovered;
                    if (recovered) {
                      followExpiry?.cancel();
                      followExpiry = Timer(const Duration(seconds: 2), () {
                        if (mounted && identical(_follower, follower)) {
                          _followObservationFresh = false;
                          _updateFollowing(book, follower);
                        }
                      });
                    }
                  } catch (_) {
                    follower.invalidate();
                    _followObservationFresh = false;
                  }
                  _updateFollowing(book, follower);
                  if (mounted) setState(() {});
                } else if (!follower.suspended &&
                    message['observedAtUs'] is int &&
                    Timeline.now - (message['observedAtUs'] as int) >= 0 &&
                    Timeline.now - (message['observedAtUs'] as int) <=
                        1000000 &&
                    message['presentationValid'] == true &&
                    message['presented'] is int &&
                    message['submitted'] is int) {
                  follower.observe(
                    head: message['presented'] as int,
                    submitted: message['submitted'] as int,
                    rate: (message['presentationRate'] as int?) ?? 0,
                  );
                  _followObservationFresh = follower.valid;
                  followExpiry?.cancel();
                  followExpiry = Timer(const Duration(seconds: 2), () {
                    if (mounted && identical(_follower, follower)) {
                      _followObservationFresh = false;
                      _updateFollowing(book, follower);
                    }
                  });
                  _updateFollowing(book, follower);
                }
              }
            }
            continue;
          }
          if (follower != null &&
              book != null &&
              message['followChunk'] is Map) {
            final chunk = message['followChunk'] as Map;
            try {
              final added = follower.add(
                chunk: chunk['chunk'] as int,
                text: chunk['text'] as String,
                start: chunk['start'] as int,
                speechEnd: chunk['speechEnd'] as int,
                end: chunk['end'] as int,
                rate: chunk['rate'] as int,
              );
              if (followGeneration) _followObservationFresh = added;
            } catch (_) {
              follower.invalidate();
            }
            _updateFollowing(book, follower);
            continue;
          }
          if (follower != null &&
              book != null &&
              message['followInvalid'] == true) {
            follower.invalidate();
            _updateFollowing(book, follower);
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
          // The feeder has finished: nothing can move the read any more.
          if (message['liveFeederClosed'] == true) {
            _setLiveFeeder(null);
            if (mounted) setState(() {});
            continue;
          }
          if (message['liveFeeder'] case final SendPort feeder) {
            _setLiveFeeder(feeder);
            continue;
          }
          if (message['generationEnded'] == true) {
            if (silent && message['silentGenerationMs'] is int) {
              _silentGenerationMs = message['silentGenerationMs'] as int;
              _silentAudioMs = message['capturedAudioMs'] as int?;
            }
            if (mounted && _generationEndMs != null) {
              setState(() => _generationEndMs = null);
            }
            if (message['benchmarkEndUs'] is int) {
              _benchmarkEndUs = message['benchmarkEndUs'] as int;
            }
            if (!silent && !_gate.stopRequested) _queue.draining();
            continue;
          }
          if (message['evidence'] is Map) {
            evidenceSummary = Map<String, Object?>.from(
              message['evidence'] as Map,
            );
            continue;
          }
          if (message['readTimingEvent'] is String) {
            final event = message['readTimingEvent'] as String;
            if (event.length <= 8192 && _readTimingEvents.length < 2048) {
              _readTimingEvents.add(event);
              if (_playbackDiagnostics) {
                try {
                  final decoded = jsonDecode(event);
                  if (decoded is Map && decoded['ev'] == 'read_end') {
                    unawaited(_persistReadTimingTrace());
                  }
                } catch (_) {}
                if (mounted) setState(() {});
              }
            }
            continue;
          }
          if (message['timingUnavailable'] is String) {
            _readTimingUnavailableReason =
                message['timingUnavailable'] as String;
            if (_playbackDiagnostics && mounted) {
              setState(() {});
            }
            continue;
          }
          if (message.containsKey('readPlan')) {
            if (mounted &&
                queueReadId == _queueReadId &&
                !_gate.terminal &&
                !_gate.stopRequested) {
              final total = message['readPlan'];
              final end = message['generationEndMs'];
              final startUs = message['streamStartUs'];
              setState(() {
                _plannedPieces =
                    total is int &&
                        total > 0 &&
                        _deliveryTimings.isEmpty &&
                        _silentPieces == 0
                    ? total
                    : null;
                _planStreamStartUs =
                    _plannedPieces != null &&
                        startUs is int &&
                        startUs >= 0 &&
                        startUs <= Timeline.now
                    ? startUs
                    : null;
                _generationEndMs =
                    _plannedPieces != null && end is int && end > 0
                    ? end
                    : null;
              });
            }
            continue;
          }
          final pieces = message['renderPieces'];
          if (silent && pieces is int && pieces > _silentPieces) {
            if (mounted && !_gate.stopRequested && !_gate.terminal) {
              setState(() {
                _silentPieces = pieces;
                if (pieces > (_plannedPieces ?? pieces)) _plannedPieces = null;
                final total = _plannedPieces;
                _status = total != null
                    ? 'Rendering piece $pieces of $total…'
                    : 'Rendering audio… $pieces ${pieces == 1 ? 'piece' : 'pieces'} captured';
              });
            }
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
              !_gate.stopRequested) {
            // Every piece counts toward the read's progress; the timings kept
            // for diagnostics stop at [maxDeliveries].
            _livePieces++;
            if (_deliveryTimings.length >= maxDeliveries) {
              _readTick.value++;
              continue;
            }
            setState(() {
              _deliveryTimings.add(
                DeliveryTiming(
                  metrics[0] as int,
                  metrics[1] as int,
                  embeddedHoldAfterMs: embeddedHoldAfterMsFromMessage(
                    message['embeddedHoldAfterMs'],
                    metrics[1] as int,
                  ),
                  receivedAtMs: _readClock?.elapsedMilliseconds,
                ),
              );
            });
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
                if (message['benchmarkStartUs'] is int) {
                  _benchmarkStartUs = message['benchmarkStartUs'] as int;
                }
                _modelReused = message['reused'] as bool?;
                final loadUs = message['nativeLoadUs'];
                _nativeLoadDuration = loadUs is int
                    ? Duration(microseconds: loadUs)
                    : null;
                if (!_audioReady && !_gate.stopRequested) {
                  _status = silent
                      ? 'Rendering audio…'
                      : 'Generating first audio…';
                }
              });
            }
            continue;
          }
          if (const bool.fromEnvironment('GGTTS_TRACE_PIECE_TIMING') &&
              message['pieceTiming'] is Map) {
            debugPrint('ggtts-piece ${jsonEncode(message['pieceTiming'])}');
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
              _playbackTurn?.show(ReadPhase.playing);
            }
            continue;
          }
          if (message['audioHandedOff'] == true) {
            if (mounted && !_gate.stopRequested && !_adaptiveTrial) {
              setState(() {
                _firstAudioAfter ??= firstAudioAfter(
                  startUs: _readStartMonoUs,
                  monoUs: message['monoUs'],
                  nowUs: Timeline.now,
                  fallback: _readClock?.elapsed,
                );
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
            endNotice = readEndNotice(message);
            if (_gate.stopRequested) {
              await library.discardPending(token);
            } else {
              keep(token);
            }
            break;
          }
        }
        if (_gate.stopRequested || workerStopped) {
          _queue.stopped();
        } else if (!silent) {
          _queue.draining();
        }
        completedStatus = completedReadStatus(
          stopped: _gate.stopRequested || workerStopped,
          silent: silent,
          notice: endNotice,
        );
        if (mounted) setState(() => _status = 'Finishing read...');
      } finally {
        _setLiveFeeder(null);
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
        if (_gate.stopRequested && made() != null) {
          final token = made()!;
          keep(null);
          await library.discardPending(token);
        }
        if (closeError != null) {
          if (silent && made() != null) {
            final token = made()!;
            keep(null);
            await library.discardPending(token);
          }
          throw StateError(closeError);
        }
        if (completedStatus != null && !_gate.stopRequested && !workerStopped) {
          _queue.completed();
          _readCompleted = true;
          final kept = made();
          if (kept != null && later != null) {
            keep(null);
            await library.publish(kept);
            _laterSaved = true;
            // A preview is heard and never kept as a read.
          } else if (kept != null && previewText != null) {
            _pendingToken = null;
            completedStatus = mounted
                ? appStrings(context).readerPreviewPlayed
                : completedStatus;
            try {
              await library.discardPending(kept);
            } catch (_) {
              // A stage that cannot be removed now is pruned on a later read.
            }
          } else if (kept != null && benchmarkText == null) {
            bool isCurrent() =>
                mounted &&
                _queueReadId == queueReadId &&
                _pendingToken == kept &&
                !_gate.stopRequested;
            try {
              final path = await completedReadAudioPath(
                token: kept,
                completed: library.completedPending,
                isCurrent: isCurrent,
              );
              if (path != null && isCurrent()) {
                _selectCompletedRead(kept, path, language.shown);
                _completedText = text;
                if (startChapter != null && identical(book, _audioBook)) {
                  _chapterAudio[startChapter] = (
                    token: kept,
                    path: path,
                    language: language.shown,
                    pending: true,
                  );
                }
              }
              // A book keeps the first narrator one of its chapters set, for
              // every other chapter (#1328).
              final set = path == null ? null : await anchorBeside(path);
              if (bookAnchor != null && set != null) {
                await keepAnchor(set, bookAnchor);
              }
            } catch (_) {
              // An unreadable stage cannot replace the previous player source.
            }
            try {
              _forgetChapterAudio(
                await pruneCompleted(
                  library,
                  protect: kept,
                  book: {
                    for (final audio in _chapterAudio.values)
                      if (audio.pending) audio.token,
                  },
                ),
              );
            } catch (_) {
              // A stage that cannot be removed now is tried again next read.
            }
          }
          if (observeEvidence) _diagnosticEvidence = evidenceSummary;
        }
      }
    } catch (error) {
      _queue.failed();
      completedStatus = null;
      final detail = error.toString();
      if (adaptive) {
        debugPrint(adaptiveFailureLog(AdaptiveFailureStage.read, error));
      }
      if (mounted) {
        setState(() {
          _schedulerRefused = isSchedulerRefusal(error);
          _readInterrupted =
              isAndroidInterruption(error) &&
              !ResidentWorkerClient.requiresRestart;
          _error = readFailureMessage(
            error,
            restartRequired: ResidentWorkerClient.requiresRestart,
            hasBook: book != null,
          );
          _errorDetails = detail;
          _detailsErrorLabel = _error;
          _showErrorDetails = false;
          _status = 'Read failed.';
        });
      }
    } finally {
      if (observeEvidence &&
          (completedStatus == null ||
              _gate.stopRequested ||
              _pendingToken == null)) {
        _diagnosticEvidence = null;
      }
      _stopReadTicker();
      if (alone) notice.alone(false);
      final turn = _playbackTurn;
      _playbackTurn = null;
      if (later != null) {
        _laterStopped = stopFirst || (started && _gate.stopRequested);
      }
      // The notice stays where another chapter may follow: Stop on it then
      // means that none does.
      final following =
          !silent &&
              (_restartChapter != null ||
                  (toEnd && _readCompleted && !_endHere))
          ? _BetweenChapters(turn)
          : null;
      if (following == null) turn?.end();
      if (benchmarkText == null) await _refreshPending();
      final restartBook = _restartBook;
      final restartChapter = _restartChapter;
      _restartBook = null;
      _restartChapter = null;
      _activeStartChapter = null;
      _turnChapter = null;
      followExpiry?.cancel();
      _follower = null;
      _followingGeneration = false;
      _followingHandoff = false;
      _followingRange = null;
      _followObservationFresh = false;
      final restart =
          mounted &&
          following?.stopped != true &&
          restartBook != null &&
          restartChapter != null &&
          identical(_importedBook, restartBook) &&
          const {
            'Read stopped.',
            'Replay stopped.',
          }.contains(completedStatus) &&
          _error == null &&
          _caps != null &&
          !ResidentWorkerClient.requiresRestart;
      final next =
          !restart &&
              mounted &&
              following?.stopped != true &&
              !_endHere &&
              toEnd &&
              identical(_importedBook, book) &&
              _readCompleted &&
              completedStatus != null &&
              endNotice == null &&
              _error == null &&
              _caps != null &&
              !ResidentWorkerClient.requiresRestart
          ? _chapterAfter(book, startChapter!, silent: silent)
          : null;
      if (!restart && next == null) following?.end();
      if (mounted) {
        setState(() {
          _busy = false;
          _readingLanguage = null;
          // A preview puts back the Save of the read it was heard after.
          if (previewText != null &&
              _pendingToken == null &&
              pendingBefore != null &&
              _completedRead?.token == pendingBefore) {
            _pendingToken = pendingBefore;
          }
          if (restart) {
            _chapter = restartChapter;
          } else if (next != null && (!silent || _chapter == startChapter)) {
            _chapter = next;
          } else if (_importedBook != null &&
              benchmarkText == null &&
              later == null &&
              (_chapter != turnChapter ||
                  _chapterAudio.containsKey(_chapter))) {
            // The chapter on screen has its own audio: not this read's where
            // it is another one, and the earlier one's where this one stopped.
            _showChapterAudio();
          }
          if (completedStatus != null) _status = completedStatus;
          _audioReady = false;
          _paused = false;
          _controlPending = false;
        });
      }
      if (restart || (next != null && !silent)) {
        _startChapter(silent: silent, between: following);
      } else if (next != null) {
        unawaited(_speak(silent: true, chapter: next));
      }
    }
  }

  Future<Directory> _benchmarkDirectory() async {
    final support = widget.readDirectory == null
        ? await readAppSupportDirectory()
        : await widget.readDirectory!();
    return Directory('${support.path}/benchmarks');
  }

  Future<void> _openBenchmarkHistory() async {
    final strings = appStrings(context);
    final entries = <({String title, String json})>[];
    try {
      final dir = await _benchmarkDirectory();
      if (await dir.exists()) {
        final files = await dir
            .list(followLinks: false)
            .where((entry) => entry is File && entry.path.endsWith('.json'))
            .cast<File>()
            .toList();
        files.sort((a, b) => b.path.compareTo(a.path));
        for (final file in files.take(25)) {
          try {
            final json = await file.readAsString();
            final report = jsonDecode(json);
            if (report is Map &&
                report['format'] == liveBenchmarkReportFormat) {
              final device = report['device'];
              entries.add((
                title:
                    '${report['created_utc'] ?? strings.readerBenchmarkUnknownDate} · ${report['profile_id']} · ${(device is Map ? device['model'] : null) ?? strings.readerBenchmarkUnknownHistoryDevice}',
                json: json,
              ));
              continue;
            }
            if (report is! Map || report['format'] != 'ggtts-app-benchmark/1')
              continue;
            final options = report['options'];
            final model = options is Map ? options['selected_model'] : null;
            entries.add((
              title:
                  '${report['created_utc'] ?? strings.readerBenchmarkUnknownDate} · ${model ?? strings.readerCustomModel}',
              json: json,
            ));
          } catch (_) {
            /* Keep other reports available. */
          }
        }
      }
    } catch (_) {
      /* An unavailable folder is shown as empty. */
    }
    if (!mounted) return;
    await showDialog<void>(
      context: context,
      builder: (context) => AlertDialog(
        title: Text(appStrings(context).readerPreviousBenchmarkReports),
        content: SizedBox(
          width: 500,
          child: entries.isEmpty
              ? Text(appStrings(context).readerNoBenchmarkReports)
              : SingleChildScrollView(
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      for (final entry in entries)
                        ListTile(
                          title: Text(entry.title),
                          trailing: const Icon(Icons.copy),
                          onTap: () async {
                            final report = jsonDecode(entry.json);
                            if (report is Map &&
                                report['format'] == liveBenchmarkReportFormat) {
                              Navigator.pop(context);
                              await _showLiveBenchmarkDetails(
                                report.cast<String, Object?>(),
                                entry.json,
                              );
                              return;
                            }
                            await Clipboard.setData(
                              ClipboardData(text: entry.json),
                            );
                            if (context.mounted) Navigator.pop(context);
                          },
                        ),
                    ],
                  ),
                ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context),
            child: Text(appStrings(context).readerClose),
          ),
        ],
      ),
    );
  }

  Future<ThermalReading?> _benchmarkThermal() async {
    if (!Platform.isAndroid) return null;
    try {
      return ThermalReading.fromMap(
        await const MethodChannel('ggtts/benchmark_device')
            .invokeMapMethod<String, Object?>('thermal'),
      );
    } catch (_) {
      return null; // Older hosts do not report thermals.
    }
  }

  /// The live-read profile (#1017): a warm-up, then every text of the profile
  /// once, in its order, through the normal live read with the current model
  /// and voice. Each read is scored from its delivery timings, as the read chart
  /// draws them, and the report is saved beside the passage benchmark's.
  Future<void> _runLiveBenchmark() async {
    final LiveBenchmarkProfile profile;
    try {
      profile = LiveBenchmarkProfile.parse(
        await rootBundle.loadString(liveBenchmarkProfileAsset),
      );
    } catch (error) {
      if (mounted) {
        setState(() => _error = 'Benchmark profile unavailable: $error');
      }
      return;
    }
    if (!mounted) return;
    setState(() {
      _benchmarking = true;
      _benchmarkCancel = false;
    });
    var progressOpen = true;
    final benchmarkStrings = appStrings(context);
    final progress = ValueNotifier<String>(benchmarkStrings.readerWarmingUp);
    unawaited(
      showDialog<void>(
        context: context,
        barrierDismissible: false,
        builder: (dialogContext) => PopScope(
          canPop: false,
          child: AlertDialog(
            title: Text(appStrings(context).readerBenchmarkTitle(profile.id)),
            content: ValueListenableBuilder<String>(
              valueListenable: progress,
              builder: (_, value, _) =>
                  Text(appStrings(context).readerBenchmarkProgress(value)),
            ),
            actions: [
              TextButton(
                onPressed: () {
                  _benchmarkCancel = true;
                  if (_busy) _stopRead();
                },
                child: Text(appStrings(context).readerStopBenchmark),
              ),
            ],
          ),
        ),
      ),
    );
    final previousPending = _pendingToken;
    Map<String, Object?>? device;
    if (Platform.isAndroid) {
      try {
        device = await const MethodChannel('ggtts/benchmark_device')
            .invokeMapMethod<String, Object?>('info');
      } catch (_) {}
    }
    final start = await _benchmarkThermal();
    var warning = start?.warning ?? false;
    final reads = <LiveRead>[];
    Map<String, Object?>? options;
    String? saveError;
    final report = <String, Object?>{
      'format': liveBenchmarkReportFormat,
      'profile_id': profile.id,
      'profile_schema': liveBenchmarkProfileSchema,
      'texts_sha256': profile.textsSha256,
      'texts_source': profile.textsSource,
      'created_utc': DateTime.now().toUtc().toIso8601String(),
      'app_revision': const String.fromEnvironment(
        'GGTTS_GIT_REV',
        defaultValue: 'not supplied',
      ),
      'platform_version': Platform.operatingSystemVersion,
      'device': device,
      'options': null,
      'thermal': {'start': start?.toJson()},
      'reads': <Object?>[],
      'limits': 'Times come from the delivery callbacks, as the read chart draws them: silence is unplanned waiting after first audio, estimated by playing each piece once it has arrived and the one before it has ended; device playback is not measured. RTF is generation time over audio. first_audio_ms is stream start to the first piece, model load excluded: not the size ladder software-handoff first audio. Battery temperature and Android thermal status only.',
    };
    try {
      final texts = [profile.warmup, ...profile.order];
      for (var i = 0; i < texts.length && mounted && !_benchmarkCancel; i++) {
        _activeBenchmarkFixtureId = texts[i].id;
        _activeBenchmarkSource =
            '${profile.textsSource} · SHA-256 ${profile.textsSha256}';
        _activeBenchmarkModel = _selectedPublishedModel?.id ?? profile.modelId;
        progress.value = i == 0
            ? benchmarkStrings.readerWarmingUp
            : benchmarkStrings.readerBenchmarkProgressRead(
                i,
                profile.order.length,
                texts[i].size,
              );
        _benchmarkOptions = null;
        _readClock = null;
        _loadedAfter = null;
        _firstAudioAfter = null;
        _deliveryTimings.clear();
        _readCompleted = false;
        _error = null;
        _errorDetails = null;
        await _speak(benchmarkText: texts[i].text, renderAgain: true);
        options ??= _benchmarkOptions;
        if (i > 0) {
          reads.add(
            LiveRead.of(
              texts[i],
              List.of(_deliveryTimings),
              completed:
                  _readCompleted && _deliveryTimings.length < maxDeliveries,
              timingTraceJsonl: _readTimingEvents.isEmpty
                  ? null
                  : _readTimingEvents.join('\n'),
              timingUnavailableReason: _readTimingUnavailableReason,
              appClockMs: {
                'tap': 0,
                'model_ready': _loadedAfter?.inMilliseconds,
                'first_software_callback': _firstAudioAfter?.inMilliseconds,
              },
              attempt: i,
            ),
          );
        }
        final generated = _pendingToken;
        if (generated != null &&
            generated != previousPending &&
            _library != null) {
          try {
            await _library!.discardPending(generated);
          } catch (_) {}
        }
        _pendingToken = previousPending;
        warning = warning || ((await _benchmarkThermal())?.warning ?? false);
        if (!_readCompleted) break;
      }
      final end = await _benchmarkThermal();
      report['options'] = options;
      report['thermal'] = {
        'start': start?.toJson(),
        'end': end?.toJson(),
        'warning': warning || (end?.warning ?? false),
      };
      report['reads'] = [for (final r in reads) r.toJson()];
      report['timing_trace_status'] =
          reads.isNotEmpty &&
              reads.every(
                (read) =>
                    read.timingTraceStatus == 'captured' && read.completed,
              )
          ? 'complete'
          : 'incomplete';
      report['sizes'] = [for (final s in liveSizeScores(reads)) s.toJson()];
      final json = const JsonEncoder.withIndent('  ').convert(report);
      try {
        final dir = await _benchmarkDirectory();
        await dir.create(recursive: true);
        await File(
          '${dir.path}/live-${DateTime.now().toUtc().microsecondsSinceEpoch}.json',
        ).writeAsString(json, flush: true);
      } catch (error) {
        saveError = 'Could not save report: $error';
      }
      if (!mounted) return;
      if (progressOpen) {
        Navigator.of(context, rootNavigator: true).pop();
        progressOpen = false;
      }
      if (saveError != null) setState(() => _error = saveError);
      await _showLiveBenchmarkDetails(report, json);
    } finally {
      if (mounted && progressOpen) {
        Navigator.of(context, rootNavigator: true).pop();
      }
      // After the dialog's route is gone, so its builder no longer listens.
      WidgetsBinding.instance.addPostFrameCallback((_) => progress.dispose());
      _pendingToken = previousPending;
      if (mounted) {
        setState(() => _benchmarking = false);
        unawaited(_refreshPending());
      }
    }
  }

  /// The details view of a live-read report, full screen so a screenshot
  /// carries it: the profile name first, then device, temperatures, per-size
  /// medians and every read.
  Future<void> _showLiveBenchmarkDetails(
    Map<String, Object?> report,
    String json,
  ) async {
    if (!mounted) return;
    LiveBenchmarkProfile? profile;
    try {
      profile = LiveBenchmarkProfile.parse(
        await rootBundle.loadString(liveBenchmarkProfileAsset),
      );
    } catch (_) {}
    if (!mounted) return;
    final reportProfile = profileForLiveReport(profile, report);
    final reads = [
      for (final row in report['reads'] as List? ?? const [])
        if (row is Map) LiveRead.fromJson(row),
    ];
    final rawOptions = report['options'];
    final options = rawOptions is Map ? rawOptions : const {};
    final rawLoad = options['load_non_file_settings'];
    final loadOptions = rawLoad is Map ? rawLoad : const {};
    final model =
        options['selected_model'] as String? ??
        reportProfile?.modelId ??
        'Unknown';
    final voice =
        _clone?.name ?? loadOptions['speaker'] as String? ?? 'Default';
    final decoder = options['codec_runtime_observed'] as String? ?? 'Unknown';

    Future<void> openRead(LiveRead read, int index) async {
      final currentProfile = reportProfile;
      final fixture = currentProfile?.order
          .where((text) => text.id == read.id)
          .firstOrNull;
      if (read.timingTraceJsonl == null ||
          read.timingSnapshot == null ||
          fixture == null) {
        if (mounted) {
          ScaffoldMessenger.of(context).showSnackBar(
            SnackBar(content: Text(appStrings(context).readerNoVerifiedTrace)),
          );
        }
        return;
      }
      try {
        final snapshot = readTimingSnapshotFromSavedRead(read);
        await showDialog<void>(
          context: context,
          builder: (dialogContext) => Dialog.fullscreen(
            child: Scaffold(
              appBar: AppBar(
                title: Text(
                  appStrings(context).readerBenchmarkReadTitle(
                    read.id,
                    read.attempt ?? index + 1,
                  ),
                ),
                leading: IconButton(
                  tooltip: appStrings(context).readerBackToBenchmark,
                  icon: const Icon(Icons.arrow_back),
                  onPressed: () => Navigator.pop(dialogContext),
                ),
              ),
              body: SingleChildScrollView(
                padding: const EdgeInsets.all(16),
                child: PlaybackTimingPanel(
                  snapshot: snapshot,
                  inputText: fixture.text,
                  language: 'Hong Kong Cantonese',
                  voice: voice,
                  decoder: decoder,
                  audioAvailable: false,
                  sourceLabel:
                      '${currentProfile!.textsSource} · SHA-256 ${currentProfile.textsSha256}',
                  clipType: 'Public benchmark fixture',
                  fixtureId: fixture.id,
                  attempt: '${read.attempt ?? index + 1}',
                  model: model,
                  benchmarkVerdict:
                      'Not recorded here; device gate verdict is separate',
                ),
              ),
            ),
          ),
        );
      } on ReadTimingFormatException catch (error) {
        if (mounted) {
          ScaffoldMessenger.of(context).showSnackBar(
            SnackBar(
              content: Text(
                appStrings(context).readerDiagnosticsError(error.message),
              ),
            ),
          );
        }
      }
    }

    await showDialog<void>(
      context: context,
      builder: (context) => Dialog.fullscreen(
        child: Scaffold(
          appBar: AppBar(
            title: Text(
              appStrings(context)
                  .readerBenchmarkTitle('${report['profile_id']}'),
            ),
            leading: IconButton(
              tooltip: appStrings(context).readerClose,
              icon: const Icon(Icons.close),
              onPressed: () => Navigator.pop(context),
            ),
            actions: [
              IconButton(
                tooltip: appStrings(context).readerCopyReport,
                icon: const Icon(Icons.copy),
                onPressed: () => Clipboard.setData(ClipboardData(text: json)),
              ),
            ],
          ),
          body: Column(
            children: [
              Expanded(
                child: SingleChildScrollView(
                  key: const ValueKey('live-benchmark-details'),
                  padding: const EdgeInsets.all(16),
                  child: SelectableText(
                    liveBenchmarkDetails(report, strings: appStrings(context)),
                    style: const TextStyle(
                      fontFamily: 'monospace',
                      fontSize: 12,
                    ),
                  ),
                ),
              ),
              const Divider(height: 1),
              Expanded(
                child: LiveBenchmarkReadList(
                  reads: reads,
                  profile: reportProfile,
                  onOpen: (read) => openRead(read, reads.indexOf(read)),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  bool get _exportOffered =>
      widget.offlineExportEnabledOverride ??
      (Platform.isWindows || Platform.isAndroid);

  Future<void> _launchBenchmark() async {
    if (_busy || _benchmarking) return;
    final repetitions = await showDialog<int>(
      context: context,
      builder: (context) => AlertDialog(
        title: Text(appStrings(context).readerBenchmarkModel),
        content: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(appStrings(context).readerBenchmarkDescription),
              const SizedBox(height: 8),
              for (final (runs, title, help) in [
                (
                  3,
                  appStrings(context).readerThreeRuns,
                  appStrings(context).readerThreeRunsHelp,
                ),
                (
                  10,
                  appStrings(context).readerTenRuns,
                  appStrings(context).readerTenRunsHelp,
                ),
                (
                  -2,
                  appStrings(context).readerLiveProfile,
                  appStrings(context).readerLiveProfileHelp,
                ),
              ])
                ListTile(
                  contentPadding: EdgeInsets.zero,
                  enabled: _caps != null,
                  title: Text(title),
                  subtitle: Text(help),
                  trailing: const Icon(Icons.chevron_right),
                  onTap: () => Navigator.pop(context, runs),
                ),
            ],
          ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context, -1),
            child: Text(appStrings(context).readerPreviousReports),
          ),
          TextButton(
            onPressed: () => Navigator.pop(context),
            child: Text(appStrings(context).readerCancel),
          ),
        ],
      ),
    );
    if (repetitions == null || !mounted || _busy) return;
    if (repetitions == -1) {
      await _openBenchmarkHistory();
      return;
    }
    if (repetitions == -2) {
      await _runLiveBenchmark();
      return;
    }
    setState(() {
      _benchmarking = true;
      _benchmarkCancel = false;
    });
    var progressOpen = true;
    unawaited(
      showDialog<void>(
        context: context,
        barrierDismissible: false,
        builder: (dialogContext) => PopScope(
          canPop: false,
          child: AlertDialog(
            title: Text(appStrings(context).readerBenchmarkRunning),
            content: Text(appStrings(dialogContext).readerBenchmarkPlayingHint),
            actions: [
              TextButton(
                onPressed: () {
                  _benchmarkCancel = true;
                  if (_busy) _stopRead();
                },
                child: Text(appStrings(context).readerStopBenchmark),
              ),
            ],
          ),
        ),
      ),
    );
    final previousPending = _pendingToken;
    final runs = <Map<String, Object?>>[];
    Map<String, Object?>? options;
    String? saveError;
    Map<String, Object?>? device;
    if (Platform.isAndroid) {
      try {
        device = (await const MethodChannel('ggtts/benchmark_device')
            .invokeMapMethod<String, Object?>('info'));
      } catch (_) {
        // Older hosts may not expose device metadata.
      }
    }
    final manualLoad = _settings['load'];
    final manualDecoder = manualLoad is Map ? manualLoad['codec_litert'] : null;
    final manualDecoderSha256 = await benchmarkLocalFileSha256(manualDecoder);
    final report = <String, Object?>{
      'format': 'ggtts-app-benchmark/1',
      'created_utc': DateTime.now().toUtc().toIso8601String(),
      'platform': Platform.operatingSystem,
      'platform_version': Platform.operatingSystemVersion,
      'app_revision': const String.fromEnvironment(
        'GGTTS_GIT_REV',
        defaultValue: 'not supplied',
      ),
      'device': device,
      'manual_decoder_selected':
          manualDecoder is String && manualDecoder.isNotEmpty,
      'manual_decoder_sha256': manualDecoderSha256,
      'passage_id': benchmarkPassageId,
      'passage_sha256': benchmarkPassageSha256,
      'passage_text': benchmarkPassage,
      'planned_warmups': 1,
      'planned_measured_runs': repetitions,
      'options': null,
      'limits': 'Render wall includes callbacks and output backpressure; delivered duration is rounded per piece. First output is a software handoff, not audible latency. Read through drain includes playback and cleanup. Software output counters, when present, do not measure audible or hardware underruns. No quality or thermal assessment.',
      'runs': runs,
    };
    File? reportFile;
    Future<void> persist() async {
      final file = reportFile;
      if (file == null) return;
      final temporary = File('${file.path}.tmp');
      await temporary.writeAsString(
        const JsonEncoder.withIndent('  ').convert(report),
        flush: true,
      );
      await temporary.rename(file.path);
    }

    try {
      try {
        final dir = await _benchmarkDirectory();
        await dir.create(recursive: true);
        reportFile = File(
          '${dir.path}/benchmark-${DateTime.now().toUtc().microsecondsSinceEpoch}.json',
        );
        await persist();
      } catch (error) {
        reportFile = null;
        saveError = 'Could not save report: $error';
      }
      await widget.benchmarkSetupForTesting?.call();
      for (var i = 0; i <= repetitions && mounted && !_benchmarkCancel; i++) {
        await widget.benchmarkBeforeRunForTesting?.call(i);
        if (!mounted || _benchmarkCancel) break;
        _benchmarkStartUs = null;
        _benchmarkEndUs = null;
        _benchmarkOptions = null;
        _readClock = null;
        _loadedAfter = null;
        _firstAudioAfter = null;
        _modelReused = null;
        _deliveryTimings.clear();
        _readCompleted = false;
        _error = null;
        _errorDetails = null;
        await _speak(benchmarkText: benchmarkPassage, renderAgain: true);
        options ??= _benchmarkOptions;
        if (options != null)
          options['codec_runtime_observed'] =
              const {
                'ggml',
                'litert-cpu',
                'litert-gpu',
                'litert-gpu-fp16',
              }.contains(_activeCodecRuntime)
              ? _activeCodecRuntime
              : null;
        report['options'] = options;
        final start = _benchmarkStartUs, end = _benchmarkEndUs;
        final audio = _deliveryTimings.fold<int>(
          0,
          (sum, d) => sum + d.audioMs,
        );
        runs.add({
          ...benchmarkRun(
            index: i,
            warmup: i == 0,
            completed: _readCompleted,
            readyMs: _loadedAfter?.inMilliseconds,
            firstOutputMs: _firstAudioAfter?.inMilliseconds,
            renderWallUs: start != null && end != null && end >= start
                ? end - start
                : null,
            audioMs: audio > 0 ? audio : null,
            readWallMs: _readClock?.elapsedMilliseconds,
            modelReused: _modelReused,
            truncated: _deliveryTimings.length >= maxDeliveries,
            error: _errorDetails ?? _error,
          ),
          if (const bool.fromEnvironment('GGTTS_TRIAL_BUFFER_DIAGNOSTICS') &&
              _bufferSnapshot != null)
            'software_output_counters': {
              'sample_rate': _bufferRate,
              'gate_entries': _bufferSnapshot!.entries,
              'gate_releases': _bufferSnapshot!.releases,
              'gated_silence_frames': _bufferSnapshot!.gatedFrames,
              'missing_frames': _bufferSnapshot!.missingFrames,
              'saturation_flags': _bufferSnapshot!.flags,
            },
        });
        final generated = _pendingToken;
        if (generated != null &&
            generated != previousPending &&
            _library != null) {
          try {
            await _library!.discardPending(generated);
          } catch (error) {
            saveError = 'Could not remove benchmark temporary read: $error';
          }
        }
        _pendingToken = previousPending;
        if (saveError != null)
          report['cleanup_error'] =
              'Benchmark report or temporary-read cleanup failed.';
        try {
          await persist();
        } catch (error) {
          saveError = 'Could not update report: $error';
          reportFile = null;
        }
        if (!_readCompleted || saveError != null || _benchmarkCancel) break;
      }
      final rtf = benchmarkMedian(runs, 'render_wall_rtf');
      final first = benchmarkMedian(runs, 'first_software_output_ms');
      final json = const JsonEncoder.withIndent('  ').convert(report);
      final path = reportFile?.path;
      if (!mounted) return;
      if (progressOpen) {
        Navigator.of(context, rootNavigator: true).pop();
        progressOpen = false;
      }
      await showDialog<void>(
        context: context,
        builder: (context) => AlertDialog(
          title: Text(appStrings(context).readerBenchmarkReport),
          content: SingleChildScrollView(
            child: SelectableText(
              appStrings(context).readerBenchmarkSummary(
                runs
                    .where(
                      (r) => r['status'] == 'complete' && r['warmup'] == false,
                    )
                    .length,
                repetitions,
                rtf?.toStringAsFixed(3) ??
                    appStrings(context).readerBenchmarkUnavailable,
                first == null
                    ? appStrings(context).readerBenchmarkUnavailable
                    : appStrings(context)
                          .readerSeconds((first / 1000).toStringAsFixed(2)),
                path == null
                    ? (saveError == null
                          ? appStrings(context).readerReportMissing
                          : _readerMessage(appStrings(context), saveError))
                    : appStrings(context).readerBenchmarkSavedTo(path),
              ),
            ),
          ),
          actions: [
            TextButton(
              onPressed: () => Navigator.pop(context),
              child: Text(appStrings(context).readerClose),
            ),
            FilledButton(
              onPressed: () async {
                await Clipboard.setData(ClipboardData(text: json));
                if (context.mounted) Navigator.pop(context);
              },
              child: Text(appStrings(context).readerCopyReport),
            ),
          ],
        ),
      );
    } finally {
      if (mounted && progressOpen)
        Navigator.of(context, rootNavigator: true).pop();
      _pendingToken = previousPending;
      if (mounted) {
        setState(() => _benchmarking = false);
        unawaited(_refreshPending());
      }
    }
  }

  /// Play a finished read's saved audio. Returns the status to show after,
  /// or null when the player cannot open the file, so the read renders.
  Future<String?> _playReplay(ReplayMatch saved, int queueReadId) async {
    final player = widget.replayPlayerForTesting?.call() ?? AudioPlayer();
    final done = Completer<bool>();
    Object? playError;
    final ended = player.onPlayerComplete.listen(
      (_) {
        if (!done.isCompleted) done.complete(false);
      },
      // Decoding can fail after play() returns. Wake the same waiter as Stop.
      onError: (Object error) {
        if (done.isCompleted) return;
        playError = error;
        done.complete(false);
      },
    );
    _replayActive = true;
    _workStatus = false;
    _replayDone = done;
    final stall = PlaybackStallWatch(
      position: player.getCurrentPosition,
      onStalled: _stopReplay,
    );
    try {
      setState(() {
        _pendingToken = saved.pending ? saved.token : null;
        _replayed = true;
        _modelReused = null;
        _loadedAfter = null;
        _status = 'Playing the saved read…';
      });
      try {
        // Stop must interrupt a slow source open. The losing future remains
        // observed if native preparation reports an error after disposal.
        await Future.any<void>([
          player.play(DeviceFileSource(saved.audioPath)),
          done.future.then<void>((_) {}),
        ]);
      } catch (error) {
        playError ??= error;
      }
      if (playError == null && !done.isCompleted) {
        // A replay has no Pause, here as in the reader.
        _playbackTurn?.show(ReadPhase.playing, pausable: false);
        final notice = widget.readPlaybackNotice ?? ReadPlaybackNotice.instance;
        if (notice.enabled) stall.start();
        _firstAudioAfter = _readClock?.elapsed;
        _stopReadTicker();
        if (mounted) setState(() {});
      } else if (!done.isCompleted) {
        done.complete(false);
      }
      final stopped = await done.future;
      if (playError != null && !stopped) {
        debugPrint('ggtts-read: saved audio did not play: $playError');
        if (mounted) {
          setState(() {
            _replayed = false;
            _pendingToken = null;
            _startReadClock();
            _status = 'The saved audio did not play; rendering the read.';
          });
        }
        _playbackTurn?.show(ReadPhase.preparing);
        return null;
      }
      if (_queueReadId == queueReadId) {
        stopped ? _queue.stopped() : _queue.completed();
      }
      _readCompleted = !stopped;
      if (stopped) return 'Replay stopped.';
      return saved.pending ? 'Ready to save' : 'Replay complete.';
    } finally {
      stall.stop();
      _replayActive = false;
      _replayDone = null;
      // A failed native creation can throw again on release. Cleanup must
      // not replace the decision to regenerate an unreadable recording.
      try {
        await ended.cancel();
      } catch (error) {
        debugPrint('ggtts-read: replay subscription cleanup failed: $error');
      }
      try {
        await player.dispose();
      } catch (error) {
        debugPrint('ggtts-read: replay player cleanup failed: $error');
      }
    }
  }

  void _stopReplay({bool forChapter = false}) {
    if (!forChapter) {
      _restartBook = null;
      _restartChapter = null;
      _endHere = true;
    }
    final done = _replayDone;
    if (done == null || done.isCompleted) return;
    done.complete(true);
    // The replay finally block disposes the player, which stops it.
  }

  /// Whether Stop has something to end: the read, or the chapter that is to
  /// follow it.
  bool get _canStop =>
      _restartChapter != null ||
      (!_gate.stopRequested &&
          (!_gate.terminal ||
              (_readToEnd && _activeStartChapter != null && !_endHere)));

  void _restartAtChapter() {
    final book = _importedBook;
    if (book == null ||
        !_busy ||
        _control == null ||
        !_cancellable ||
        _gate.stopRequested ||
        _gate.terminal)
      return;
    _restartBook = book;
    _restartChapter = _chapter;
    _stopRead(forChapter: true);
  }

  void _stopRead({bool updateUi = true, bool forChapter = false}) {
    if (!forChapter) {
      _restartBook = null;
      _restartChapter = null;
      _endHere = true;
    }
    if (!_cancellable) return;
    if (!_gate.requestStop()) {
      // It is stopping for another chapter, which now does not start.
      if (mounted && updateUi && !forChapter && _busy) {
        setState(() => _status = 'Stopping...');
      }
      return;
    }
    _follower?.invalidate();
    _followObservationFresh = false;
    _followingRange = null;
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
    if (mounted && updateUi)
      setState(
        () => _status = forChapter ? 'Switching chapter…' : 'Stopping...',
      );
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
    _playbackTurn?.show(_paused ? ReadPhase.paused : ReadPhase.playing);
  }

  /// Save or Discard is at work on the finished read.
  bool _keeping = false;

  Future<void> _saveRead() async {
    if (_locked || _keeping || _pendingToken == null) return;
    _keeping = true;
    _epubGeneration++;
    _pendingScanGeneration++;
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      final token = _pendingToken!;
      if (_completedRead?.token == token) {
        await _completedPlayer.currentState?.interrupt();
      }
      final published = await _library!.publish(token);
      if (_diagnostics != null) _diagnosticSaved = published;
      if (mounted) {
        setState(() {
          if (_completedRead case final read? when read.token == token) {
            _selectCompletedRead(token, published.audioPath, read.language);
          }
          _chapterAudio = {
            for (final MapEntry(:key, :value) in _chapterAudio.entries)
              key: value.token == token
                  ? (
                      token: token,
                      path: published.audioPath,
                      language: value.language,
                      pending: false,
                    )
                  : value,
          };
          // Another chapter's read may be on screen by now.
          if (_pendingToken == token) _pendingToken = null;
          _status = 'Read saved.';
        });
      }
    } catch (error) {
      if (mounted) setState(() => _error = error.toString());
    } finally {
      await _refreshPending();
      _keeping = false;
      // A queued passage may be at work.
      if (mounted) setState(() => _busy = _laterNow != null);
    }
  }

  Future<void> _discardRead() async {
    if (_locked || _keeping || _pendingToken == null) return;
    _keeping = true;
    _epubGeneration++;
    _pendingScanGeneration++;
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      final token = _pendingToken!;
      if (_completedRead?.token == token) {
        await _completedPlayer.currentState?.interrupt();
      }
      await _library!.discardPending(token);
      if (mounted) {
        setState(() {
          if (_completedRead?.token == token) _completedRead = null;
          _forgetChapterAudio([token]);
          if (_pendingToken == token) _pendingToken = null;
          _status = 'Model ready.';
        });
        // Nothing of the read is left to show.
        if (_laterNow == null) _queue.completed();
        ScaffoldMessenger.of(context)
          ..hideCurrentSnackBar()
          ..showSnackBar(
            SnackBar(content: Text(appStrings(context).readerReadDiscarded)),
          );
      }
    } catch (error) {
      if (mounted) setState(() => _error = error.toString());
    } finally {
      await _refreshPending();
      _keeping = false;
      // A queued passage may be at work.
      if (mounted) setState(() => _busy = _laterNow != null);
    }
  }

  Future<Directory> _readRoot() async => widget.readDirectory == null
      ? Directory('${(await readAppSupportDirectory()).path}/reads')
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
      await _completedPlayer.currentState?.interrupt();
      final library = SavedReads(await _readRoot());
      if (mounted) {
        await Navigator.of(context).push(
          MaterialPageRoute(builder: (_) => SavedReadsPage(library: library)),
        );
        await _refreshPending(reconcileCurrent: true);
        await _reconcileCompletedRead(library);
        // A chapter's recording may have been saved or deleted there.
        if (_importedBook case final book?) {
          await _findBookAudio(book, again: true);
        }
      }
    } catch (error) {
      if (mounted) setState(() => _error = error.toString());
    }
  }

  Future<void> _reconcileCompletedRead(SavedReads library) async {
    final source = _completedRead;
    if (!mounted || source == null || await File(source.path).exists()) return;
    final saved = await library.list();
    if (!mounted || _completedRead != source) return;
    for (final read in saved) {
      if (read.id == source.token && !read.invalid && !read.missing) {
        setState(
          () => _selectCompletedRead(
            source.token,
            read.audioPath,
            source.language,
          ),
        );
        return;
      }
    }
    setState(() => _completedRead = null);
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

  /// The fallback a refused decoder runtime offers: save the settings with the
  /// default runtime (no saved runtime or LiteRT file) and prepare again. The
  /// default is the fastest runtime that loads, which for a catalog model is
  /// its LiteRT GPU export, so the button names the default, not ggml.
  Future<void> _useDefaultDecoder() async {
    setState(() => _busy = true);
    try {
      final store = await widget.openSettingsStore();
      await store.save(withDefaultDecoder(await store.load()));
    } catch (error) {
      if (mounted) {
        setState(() {
          _busy = false;
          _error = 'Settings could not be saved. Check access to the settings folder and try again.';
          _errorDetails = error.toString();
          _detailsErrorLabel = _error;
        });
      }
      return;
    }
    if (!mounted) return;
    setState(() => _busy = false);
    await _prepare(offline: true);
  }

  /// Drop the saved `render.scheduler` and prepare again: the load document
  /// carries the render defaults, so the engine must be reloaded without it.
  Future<void> _useDefaultScheduler() async {
    setState(() => _busy = true);
    Map<String, Object?> saved;
    try {
      final store = await widget.openSettingsStore();
      saved = withScheduler(await store.load(), null);
      await store.save(saved);
    } catch (error) {
      if (mounted) {
        setState(() {
          _busy = false;
          _error = 'Settings could not be saved. Check access to the settings folder and try again.';
          _errorDetails = error.toString();
          _detailsErrorLabel = _error;
        });
      }
      return;
    }
    if (!mounted) return;
    setState(() {
      _busy = false;
      _saved = saved;
      _schedulerRefused = false;
      _error = null;
    });
    await _prepare(offline: true);
  }

  Future<void> _openSettings() async {
    if (_settingsOpening) return;
    _settingsOpening = true;
    _epubGeneration++;
    // The release the person chose there, and whether to update to it at once.
    ({String id, bool update})? chosen;
    final before = _namedRelease;
    try {
      final store = await widget.openSettingsStore();
      if (!mounted) return;
      final changed = await Navigator.of(context).push<bool>(
        MaterialPageRoute(
          builder: (_) => RepaintBoundary(
            key: _diagnosticSettingsBoundary,
            child: SettingsPage(
              store: store,
              loadModels: widget.loadCatalogOverride ?? loadPublishedModels,
              devices:
                  (_caps?['devices'] as List?)?.whereType<String>().toList() ??
                  [],
              codecRuntimes: _codecRuntimes,
              flow: flowOf(_caps),
              flowEngine: _caps?['family'] as String?,
              schedulers: schedulersOf(_schema),
              engines: _libraryModelEngines(),
              standIn: _standIn,
              appUpdates: _appUpdates,
              onChosen: (id, {required update}) =>
                  chosen = (id: id, update: update),
            ),
          ),
        ),
      );
      if (changed == true && mounted) {
        final updated = await store.load();
        if (!mounted) return;
        if (chosen == null &&
            _caps != null &&
            _schema != null &&
            _settingsWithoutAdaptiveWait(updated) ==
                _settingsWithoutAdaptiveWait(_saved)) {
          setState(() => _saved = updated);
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
          _sharedModelLoad = null;
          _sharedModelPins = null;
        } finally {
          if (mounted) setState(() => _busy = false);
        }
        if (!mounted) return;
        // A newer release chosen there is the one that is meant, whatever was
        // in use before, and never the older one in its place (#1486).
        _wanted = chosen?.id;
        if (chosen?.update == true) {
          await _takeUpdate();
          return;
        }
        await _prepare(offline: true);
        if (mounted && (chosen != null || before?.id != _namedRelease?.id)) {
          await _offerChosenModel();
        }
      }
    } catch (error) {
      if (mounted) setState(() => _error = error.toString());
    } finally {
      _settingsOpening = false;
    }
  }

  @override
  void dispose() {
    _appUpdates?.dispose();
    _diagnostics?.close();
    _diagnosticPlayer?.dispose();
    _sharedInbox?.close();
    _cancelEpubImport(updateUi: false);
    _stopPreparation(updateUi: false);
    _laterStop = true;
    _later?.removeListener(_laterChanged);
    _stopRead(updateUi: false);
    _playbackTurn?.end();
    _playbackTurn = null;
    try {
      _offlineExport?.cancel();
    } catch (error) {
      debugPrint('offline export stop failed: $error');
    }
    _stopReplay();
    _activityScroll.dispose();
    _queue.dispose();
    unawaited(
      _resident.close().catchError((Object error) {
        debugPrint('ggtts-read: model cleanup failed: $error');
      }),
    );
    _readTicker?.cancel();
    // Before [_readTick]: a move that returns now notifies it.
    _setLiveFeeder(null);
    _readTick.dispose();
    _text.dispose();
    _steering.dispose();
    _description.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    _updateTextCounts();
    final choices = voiceChoicesOf(_caps, seedAvailable: _seedAvailable);
    final names = choices.speakers;
    final voiceOptions = [
      '',
      ...names,
      if (_speaker != null && !names.contains(_speaker)) _speaker!,
    ];
    final speakerAvailable =
        _schema != null &&
        hasSchemaOption(_schema!, 'load', 'speaker') &&
        names.isNotEmpty;
    final steeringAvailable =
        _schema != null &&
        hasSchemaOption(_schema!, 'render', 'steer') &&
        _caps?['steering'] == true;
    final colors = Theme.of(context).colorScheme;
    final type = Theme.of(context).textTheme;
    final voiceControl = ReaderVoicePicker(
      key: ValueKey(_voiceMenuRevision),
      speaker: _speaker,
      cloneName: _clone?.name,
      voiceOptions: voiceOptions,
      speakerAvailable: speakerAvailable,
      pinned: _seedAvailable ? pinnedFor(_pins, _pinModel) : const [],
      pinnedChoice: _pinned,
      busy: _busy,
      onManage: () => unawaited(_openVoiceReferences()),
      onPinned: _choosePinned,
      clips: choices.clips ? _clips : const [],
      onClip: (item) => unawaited(_chooseClip(item)),
      generated: choices.generated,
      generatedSeed: _readSeed,
      onSpeaker: (value) => setState(() {
        _clone = null;
        _parkedClone = null;
        _pinned = null;
        _speaker = value.isEmpty ? null : value;
        _speakerPicked = true;
      }),
    );
    final modelStatus = _preparing
        ? strings.readerPreparingModel
        : _missingCachedModel && _selectedPublishedModel != null
        ? strings.readerModelSize(
            (_missingBytes(_selectedPublishedModel!) / 1000000000)
                .toStringAsFixed(2),
          )
        : _caps == null
        ? strings.readerModelNotReady
        : _status == 'Model ready.'
        ? strings.readerReady
        : strings.readerModelReadyCompact;
    final language = _language;
    final renderAgainIn = language.renderAgainIn(_replayedLanguage);
    final canCollapseModel =
        widget.collapseModelWhenReady && _caps != null && !_preparing;
    final modelCollapsed = canCollapseModel && !_modelExpanded;
    final model = _selectedPublishedModel;
    // With large text the name and state take a second line, not an ellipsis.
    final foldedLines = MediaQuery.textScalerOf(context).scale(1) > 1.3 ? 2 : 1;
    final modelLine = Row(
      key: const Key('model_line'),
      children: [
        Icon(Icons.check_circle_outline, color: colors.onSurfaceVariant),
        const SizedBox(width: 12),
        Expanded(
          child: FoldedModelText(
            title: Text(
              [
                if (model?.edition == null)
                  if (_caps?['family'] case final String family) family,
                model?.displayTitle(strings, compact: true) ??
                    strings.readerCustomModel,
              ].join(' · '),
              style: type.titleSmall,
              maxLines: foldedLines,
              overflow: TextOverflow.ellipsis,
            ),
            state: Text(
              modelStatus,
              key: const Key('model_state'),
              maxLines: foldedLines,
              overflow: TextOverflow.ellipsis,
              style: type.bodyMedium?.copyWith(color: colors.onSurfaceVariant),
            ),
            language: language.folded,
          ),
        ),
        IconButton(
          key: const Key('model_expand'),
          tooltip: strings.readerShowModel,
          onPressed: () => setState(() => _modelExpanded = true),
          icon: const Icon(Icons.record_voice_over_outlined),
        ),
      ],
    );
    final modelSummary = Row(
      children: [
        CircleAvatar(
          radius: 20,
          backgroundColor: colors.secondaryContainer,
          foregroundColor: colors.onSecondaryContainer,
          child: Icon(
            _caps == null ? Icons.memory_outlined : Icons.check_circle_outline,
          ),
        ),
        const SizedBox(width: 12),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              if (_caps != null || (_settingsKnown && model != null))
                Text(
                  model?.displayTitle(strings, stacked: true) ??
                      strings.readerCustomModel,
                  style: type.titleMedium,
                ),
              Text(
                modelStatus,
                key: const Key('model_state'),
                style: type.bodyMedium?.copyWith(
                  color: colors.onSurfaceVariant,
                ),
              ),
              if (_showModelDetails &&
                  _caps != null &&
                  _activeCodecRuntime != null)
                Text(
                  strings.readerDecoder(_activeCodecRuntime!),
                  key: const Key('active_codec_runtime'),
                  style: type.bodySmall,
                ),
            ],
          ),
        ),
        if (Platform.isAndroid &&
            _sharedModelLoad != null &&
            _selectedPublishedModel != null)
          IconButton(
            tooltip: strings.readerChangeFolder,
            onPressed: _busy ? null : _changeSharedFolder,
            icon: const Icon(Icons.folder_open),
          ),
        IconButton(
          tooltip: _modelLocation == null
              ? strings.readerModelSettings
              : strings.readerSettingsLocation(_modelLocation!),
          onPressed: _busy ? null : _openSettings,
          icon: const Icon(Icons.tune),
        ),
        if (canCollapseModel)
          IconButton(
            key: const Key('model_collapse'),
            tooltip: strings.readerHideModel,
            onPressed: () => setState(() => _modelExpanded = false),
            icon: const Icon(Icons.close),
          ),
      ],
    );
    final settingUp = _settingUp && _caps == null;
    // One arrow folds the controls, on the right like the one that unfolds
    // them: in the finished read's player, or beside what is running. With
    // neither, the controls are one row and there is nothing to fold.
    final fold = IconButton(
      key: const Key('player_collapse'),
      tooltip: strings.playerCollapse,
      onPressed: () => _setPlayerCollapsed(true),
      icon: const Icon(Icons.expand_more),
    );
    final foldHere =
        _busy ||
        _benchmarking ||
        _preparing ||
        _replayActive ||
        _offlineExport != null;
    final player =
        _completedRead != null && !_readLost && !_locked && !_benchmarking;
    final appBar = AppBar(
      backgroundColor: colors.surfaceContainer,
      title: const AppTitle(),
      actions: [
        IconButton(
          tooltip: strings.readerSavedReads,
          onPressed: _locked ? null : _openReads,
          icon: const Icon(Icons.library_music),
        ),
        IconButton(
          tooltip: strings.readerAbout,
          onPressed: () => Navigator.of(context).push(
            MaterialPageRoute(builder: (_) => LicencePage(models: _catalog)),
          ),
          icon: const Icon(Icons.info_outline),
        ),
        IconButton(
          tooltip: strings.readerSettings,
          onPressed: _busy || _savingStreamChoice ? null : _openSettings,
          icon: _settingsIcon(Icons.settings),
        ),
        PopupMenuButton<VoidCallback>(
          key: const Key('reader_menu'),
          tooltip: strings.readerMore,
          onSelected: (open) => open(),
          itemBuilder: (_) => [
            if (_exportOffered && _importedBook == null)
              PopupMenuItem(
                key: const Key('export_book'),
                enabled: !_busy && _caps?['cancellable'] == true,
                value: _exportOfflineBook,
                child: Text(strings.readerExportAudiobook),
              ),
            CheckedPopupMenuItem(
              key: const Key('playback_diagnostics'),
              enabled: !_busy,
              checked: _playbackDiagnostics,
              value: () => setState(
                () => _playbackDiagnostics = !_playbackDiagnostics,
              ),
              child: Text(strings.readerDiagnostics),
            ),
            PopupMenuItem(
              enabled: !_busy && !_benchmarking,
              value: () => unawaited(_launchBenchmark()),
              child: Text(strings.readerBenchmarkTooltip),
            ),
            PopupMenuItem(
              enabled: !_busy,
              value: () => Navigator.of(context).push(
                MaterialPageRoute<void>(
                  builder: (_) => const ListeningPage(),
                ),
              ),
              child: Text(strings.readerListening),
            ),
          ],
        ),
      ],
    );
    // A failure that has its own way out keeps the whole page, and so does a
    // read or an export that is still here.
    final onboarding =
        settingUp &&
        _unavailableSharedModel == null &&
        !_schedulerRefused &&
        !_codecRuntimeRefused &&
        _completedRead == null &&
        _pendingToken == null &&
        _pendingExport == null;
    final page = _focusMode
        ? _focusPage(context, strings)
        : onboarding
        ? _setupPage(strings, appBar)
        : Scaffold(
            backgroundColor: colors.surface,
            appBar: appBar,
            bottomNavigationBar: SafeArea(
              child: DecoratedBox(
                decoration: BoxDecoration(
                  color: colors.surfaceContainerHigh,
                  border: Border(
                    top: BorderSide(
                      color: Theme.of(context).colorScheme.outlineVariant,
                    ),
                  ),
                ),
                child: _playerCollapsed
                    ? _collapsedPlayArea(context, strings)
                    : Align(
                        alignment: Alignment.topCenter,
                        heightFactor: 1,
                        child: ConstrainedBox(
                          constraints: BoxConstraints(
                            maxWidth: 960,
                            maxHeight: MediaQuery.sizeOf(context).height * .45,
                          ),
                          child: Stack(
                            children: [
                              SingleChildScrollView(
                                key: const Key('activity_scroll'),
                                controller: _activityScroll,
                                child: Padding(
                                  padding: EdgeInsets.fromLTRB(
                                    16,
                                    0,
                                    16,
                                    _busy &&
                                            _control != null &&
                                            _cancellable &&
                                            (_playbackDiagnostics ||
                                                _showEngineDetails)
                                        ? 64
                                        : 12,
                                  ),
                                  child: Column(
                                    mainAxisSize: MainAxisSize.min,
                                    crossAxisAlignment:
                                        CrossAxisAlignment.stretch,
                                    children: [
                                      const SizedBox(height: 16),
                                      AnimatedBuilder(
                                        animation: _queue,
                                        builder: (context, _) {
                                          final others = <Widget>[
                                            if (_offlineExport != null)
                                              TextButton(
                                                onPressed:
                                                    _offlineExportStopRequested
                                                    ? null
                                                    : _stopOfflineExport,
                                                child: Text(
                                                  strings.readerStopExport,
                                                ),
                                              ),
                                            if (_preparing)
                                              TextButton(
                                                key: const Key(
                                                  'stop_preparation',
                                                ),
                                                onPressed: _prepareStopped
                                                    ? null
                                                    : _stopPreparation,
                                                child: Text(
                                                  _downloadProgress?.whole ==
                                                          true
                                                      ? strings
                                                            .readerStopDownload
                                                      : strings
                                                            .readerStopPreparation,
                                                ),
                                              ),
                                            if (_busy && _control != null) ...[
                                              if (_cancellable)
                                                FilledButton.tonalIcon(
                                                  icon: const Icon(Icons.stop),
                                                  onPressed: _canStop
                                                      ? () => _stopRead()
                                                      : null,
                                                  label: Text(
                                                    strings.readerStop,
                                                  ),
                                                ),
                                              if (!_silentRead)
                                                TextButton(
                                                  onPressed:
                                                      _audioReady &&
                                                          !_controlPending &&
                                                          !_gate
                                                              .stopRequested &&
                                                          !_gate.terminal
                                                      ? _togglePause
                                                      : null,
                                                  child: Text(
                                                    _paused
                                                        ? strings.readerResume
                                                        : strings.readerPause,
                                                  ),
                                                ),
                                              if (!_cancellable)
                                                Tooltip(
                                                  message: strings
                                                      .readerStopUnsupported,
                                                  child: Text(
                                                    strings
                                                        .readerStopUnavailable,
                                                  ),
                                                ),
                                            ],
                                            if (_replayActive)
                                              FilledButton.tonalIcon(
                                                onPressed: _stopReplay,
                                                icon: const Icon(Icons.stop),
                                                label: Text(strings.readerStop),
                                              ),
                                            if (_replayed && !_replayActive)
                                              TextButton(
                                                onPressed:
                                                    !_busy && _caps != null
                                                    ? () => _speak(
                                                        renderAgain: true,
                                                      )
                                                    : null,
                                                child: Text(
                                                  renderAgainIn == null
                                                      ? strings
                                                            .readerRenderAgain
                                                      : strings.readerRenderAgainIn(
                                                          strings
                                                              .readerLanguageName(
                                                                renderAgainIn,
                                                              ),
                                                        ),
                                                ),
                                              ),
                                            if (_pendingToken != null &&
                                                !_replayActive) ...[
                                              // Play leads, in the player below.
                                              if (!_readLost)
                                                FilledButton.tonal(
                                                  onPressed: _locked
                                                      ? null
                                                      : _saveRead,
                                                  child: Text(
                                                    strings.readerSaveRead,
                                                  ),
                                              ),
                                              TextButton(
                                                onPressed: _locked
                                                    ? null
                                                    : _discardRead,
                                                child: Text(
                                                  strings.readerDiscardRead,
                                                ),
                                              ),
                                            ],
                                            if (_error == null &&
                                                !_firstSharedDownload &&
                                                (_status != 'Model ready.' ||
                                                    _queue.visible)) ...[
                                              if (_busy)
                                                Icon(
                                                  Icons.graphic_eq,
                                                  size: 20,
                                                  color: Theme.of(context)
                                                      .colorScheme
                                                      .primary,
                                                ),
                                              Semantics(
                                                key: const Key('status'),
                                                container: true,
                                                liveRegion: true,
                                                child: Text(
                                                  _displayReaderStatus(),
                                                  style: Theme.of(context)
                                                      .textTheme
                                                      .titleSmall,
                                                ),
                                              ),
                                              if (_preparing &&
                                                  _downloadProgress !=
                                                      null) ...[
                                                Text(
                                                  '${_downloadProgress!.percent}%',
                                                  key: const Key(
                                                    'download_percent',
                                                  ),
                                                  style: Theme.of(context)
                                                      .textTheme
                                                      .titleSmall,
                                                ),
                                                Text(
                                                  (_downloadProgress!.whole
                                                      ? strings
                                                            .readerDownloadWhole
                                                      : strings
                                                            .readerDownloadFile)(
                                                    _downloadProgress!
                                                        .completedMb
                                                        .toStringAsFixed(0),
                                                    _downloadProgress!.totalMb
                                                        .toStringAsFixed(0),
                                                  ),
                                                  style: Theme.of(context)
                                                      .textTheme
                                                      .bodySmall,
                                                ),
                                                if (_downloadProgress!.speedMb >
                                                    0)
                                                  Text(
                                                    strings.readerDownloadRate(
                                                      _downloadProgress!.speedMb
                                                          .toStringAsFixed(1),
                                                    ),
                                                    style: Theme.of(context)
                                                        .textTheme
                                                        .bodySmall,
                                                  ),
                                              ],
                                              if (_queue.visible &&
                                                  (_showEngineDetails ||
                                                      const {
                                                        QueueDisplayState.empty,
                                                        QueueDisplayState.error,
                                                      }.contains(
                                                        _queue.display.state,
                                                      )) &&
                                                  !_replayed &&
                                                  !_silentRead)
                                                SoftwareQueueStatus(
                                                  value: _queue.display,
                                                ),
                                              if (_bufferSnapshot != null)
                                                Text(
                                                  '${_bufferSnapshot!.label}${_bufferRate == null ? '' : strings.readerSampleRate(_bufferRate!)}',
                                                ),
                                              if (_bufferSnapshotUnavailable)
                                                Text(
                                                  strings
                                                      .readerBufferCountersUnavailable,
                                                ),
                                              if (_busy &&
                                                  _follower != null &&
                                                  (!_follower!.valid ||
                                                      _follower!.suspended))
                                                Tooltip(
                                                  message: strings
                                                      .readerFollowUnavailableHint,
                                                  child: Text(
                                                    strings
                                                        .readerFollowUnavailable,
                                                    key: const Key(
                                                      'following_unavailable',
                                                    ),
                                                  ),
                                                ),
                                              if (!_replayed &&
                                                  (_readTimingText() != null ||
                                                      _deliveryTimings
                                                          .isNotEmpty))
                                                TextButton.icon(
                                                  onPressed: () => setState(
                                                    () => _showEngineDetails =
                                                        !_showEngineDetails,
                                                  ),
                                                  icon: const Icon(
                                                    Icons.insights,
                                                  ),
                                                  label: Text(
                                                    _showEngineDetails
                                                        ? strings
                                                              .readerHideDetails
                                                        : strings.readerDetails,
                                                  ),
                                                ),
                                            ],
                                            if (!_replayed &&
                                                !_silentRead &&
                                                _adaptiveTrial &&
                                                (_queue.visible ||
                                                    _adaptiveMetricsAtUs !=
                                                        null))
                                              AnimatedBuilder(
                                                animation: _readTick,
                                                builder: (context, _) =>
                                                    AdaptiveBufferStatus(
                                                      pending: _adaptivePending,
                                                      target: _adaptiveTarget,
                                                      rateMillionths:
                                                          _adaptiveRateMillionths,
                                                      rateStale:
                                                          _adaptiveRateStale,
                                                      fresh:
                                                          _adaptiveMetricsAtUs !=
                                                              null &&
                                                          Timeline.now >=
                                                              _adaptiveMetricsAtUs! &&
                                                          Timeline.now -
                                                                  _adaptiveMetricsAtUs! <=
                                                              1000000,
                                                      paused: _paused,
                                                      lastObserved:
                                                          _gate.terminal ||
                                                          _gate.stopRequested ||
                                                          !_busy,
                                                    ),
                                              ),
                                          ];
                                          return Column(
                                            key: const Key('activity_controls'),
                                            crossAxisAlignment:
                                                CrossAxisAlignment.stretch,
                                            children: [
                                              // The render queue gives way
                                              // to a read.
                                              if (!_preparing &&
                                                  !_replayActive &&
                                                  (!(_busy &&
                                                          _control != null) ||
                                                      (_laterNow != null &&
                                                          _laterTakeover ==
                                                              null)))
                                                _readButtons(strings, language),
                                              if (others.isNotEmpty ||
                                                  foldHere ||
                                                  _error != null)
                                                Row(
                                                  children: [
                                                    Expanded(
                                                      child: Padding(
                                                        padding:
                                                            const EdgeInsets.only(
                                                              top: 8,
                                                            ),
                                                        child: Wrap(
                                                          spacing: 8,
                                                          runSpacing: 8,
                                                          crossAxisAlignment:
                                                              WrapCrossAlignment
                                                                  .center,
                                                          children: others,
                                                        ),
                                                      ),
                                                    ),
                                                    if (foldHere || !player)
                                                      fold,
                                                  ],
                                                ),
                                            ],
                                          );
                                        },
                                      ),
                                      if (_completedRead case final read?)
                                        Offstage(
                                          offstage:
                                              _locked ||
                                              _benchmarking ||
                                              _readLost,
                                          child: CompletedReadPlayer(
                                            key: _completedPlayer,
                                            onLost: () => _loseRead(read),
                                            onEnded: _recordingEnded,
                                            notice: widget.readPlaybackNotice,
                                            createAudio:
                                                widget.completedAudioForTesting,
                                            path: read.path,
                                            language: read.language,
                                            enabled: !_locked && !_benchmarking,
                                            leads: _playLeads,
                                            trailing: [if (!foldHere) fold],
                                          ),
                                        ),
                                      if (_readLost &&
                                          !_locked &&
                                          !_benchmarking)
                                        Padding(
                                          padding: const EdgeInsets.only(
                                            top: 8,
                                          ),
                                          child: _lostReadNotice(strings),
                                        ),
                                      if (_error == null &&
                                          (_status != 'Model ready.' ||
                                              _queue.visible)) ...[
                                        if (!_silentRead &&
                                            _readLive &&
                                            !_gate.stopRequested &&
                                            _deliveryTimings.length <
                                                maxDeliveries) ...[
                                          // Before the first piece the status
                                          // above says that it starts.
                                          if (_deliveryTimings.isNotEmpty)
                                            const SizedBox(height: 10),
                                          if (_deliveryTimings.isNotEmpty)
                                            AnimatedBuilder(
                                              animation: _readTick,
                                              builder: (context, _) => Text(
                                                readProgress(
                                                  _deliveryTimings.length,
                                                  _plannedPieces,
                                                  _paused
                                                      ? null
                                                      : _generationEndMs,
                                                  _planStreamStartUs == null
                                                      ? null
                                                      : (Timeline.now -
                                                                _planStreamStartUs!) ~/
                                                            1000,
                                                  strings: strings,
                                                ),
                                                key: const Key('read_progress'),
                                              ),
                                            ),
                                        ] else if (_busy &&
                                            !_paused &&
                                            !_replayed) ...[
                                          const SizedBox(height: 10),
                                          LinearProgressIndicator(
                                            key: const Key('activity_progress'),
                                            value:
                                                _preparing &&
                                                    _downloadProgress != null
                                                ? _downloadProgress!.percent /
                                                      100
                                                : _offlineExport != null
                                                ? _exportShare
                                                : _silentRead &&
                                                      (_plannedPieces ?? 0) > 0
                                                ? (_silentPieces /
                                                          _plannedPieces!)
                                                      .clamp(0.0, 1.0)
                                                : null,
                                            semanticsLabel:
                                                _preparing &&
                                                    _downloadProgress != null
                                                ? _downloadProgress!.whole
                                                      ? strings
                                                            .readerDownloadingModel
                                                      : strings
                                                            .readerCurrentFileDownload
                                                : _silentRead &&
                                                      _offlineExport == null
                                                ? strings.readerRenderingAudio
                                                : strings.readerWorking,
                                          ),
                                        ],
                                        if (_showEngineDetails &&
                                            !_replayed &&
                                            !_silentRead) ...[
                                          if (_readTimingText() != null)
                                            Padding(
                                              padding: const EdgeInsets.only(
                                                top: 12,
                                              ),
                                              child: AnimatedBuilder(
                                                animation: _readTick,
                                                builder: (context, _) => Text(
                                                  _readTimingText()!,
                                                  key: const Key('read_timing'),
                                                ),
                                              ),
                                            ),
                                          PlaybackTimeline(
                                            deliveries: _deliveryTimings,
                                            partial: !_readCompleted,
                                          ),
                                        ],
                                      ],
                                      if (_playbackDiagnostics &&
                                          !_replayed &&
                                          !_silentRead) ...[
                                        const SizedBox(height: 10),
                                        if (_completedReadTimingSnapshot()
                                            case final snapshot?)
                                          _playbackTimingPanel(snapshot)
                                        else if (_readLive) ...[
                                          if (_provisionalReadTimingSnapshot()
                                              case final snapshot?)
                                            _playbackTimingPanel(
                                              snapshot,
                                              provisional: true,
                                            )
                                          else
                                            Text(
                                              strings.readerCallbackUnavailable,
                                              key: const Key(
                                                'read_timing_provisional_unavailable',
                                              ),
                                            ),
                                        ] else if (_readTimingEvents.isEmpty)
                                          Text(
                                            _readTimingUnavailableReason == null
                                                ? strings.readerTraceUnavailable
                                                : liveTraceReason(
                                                    strings,
                                                    _readTimingUnavailableReason!,
                                                  ),
                                            key: const Key(
                                              'read_timing_unavailable',
                                            ),
                                          )
                                        else if (_readTimingSnapshot() != null)
                                          Text(
                                            strings.readerTracePending,
                                            key: const Key(
                                              'read_timing_pending',
                                            ),
                                          )
                                        else
                                          Text(
                                            strings.readerTraceInvalid,
                                            key: const Key(
                                              'read_timing_invalid',
                                            ),
                                          ),
                                      ],
                                      if (_error != null)
                                        Card(
                                          key: _errorCard,
                                          color: Theme.of(context)
                                              .colorScheme
                                              .errorContainer,
                                          child: Padding(
                                            padding: const EdgeInsets.symmetric(
                                              horizontal: 16,
                                              vertical: 12,
                                            ),
                                            child: Row(
                                              crossAxisAlignment:
                                                  CrossAxisAlignment.start,
                                              children: [
                                                Icon(
                                                  Icons.error_outline,
                                                  color: Theme.of(context)
                                                      .colorScheme
                                                      .onErrorContainer,
                                                ),
                                                const SizedBox(width: 12),
                                                Expanded(
                                                  child: Column(
                                                    crossAxisAlignment:
                                                        CrossAxisAlignment
                                                            .start,
                                                    children: [
                                                      Text(
                                                        _status ==
                                                                'Model ready.'
                                                            ? strings
                                                                  .readerActionFailed
                                                            : _displayReaderStatus(),
                                                        key: const Key(
                                                          'status',
                                                        ),
                                                        style: Theme.of(context)
                                                            .textTheme
                                                            .titleSmall,
                                                      ),
                                                      Semantics(
                                                        key: const Key(
                                                          'error_announcement',
                                                        ),
                                                        container: true,
                                                        liveRegion: true,
                                                        child: Text(
                                                          _shownError(strings),
                                                          key: const Key(
                                                            'error',
                                                          ),
                                                        ),
                                                      ),
                                                      ?_languageRefusalActions,
                                                      if (_errorDetails !=
                                                              null &&
                                                          _error ==
                                                              _detailsErrorLabel) ...[
                                                        TextButton.icon(
                                                          onPressed: () => setState(
                                                            () => _showErrorDetails =
                                                                !_showErrorDetails,
                                                          ),
                                                          icon: const Icon(
                                                            Icons.info_outline,
                                                          ),
                                                          label: Text(
                                                            _showErrorDetails
                                                                ? strings
                                                                      .readerHideTechnical
                                                                : appStrings(
                                                                    context,
                                                                  ).readerTechnicalDetails,
                                                          ),
                                                        ),
                                                        if (_showErrorDetails)
                                                          ConstrainedBox(
                                                            constraints:
                                                                const BoxConstraints(
                                                                  maxHeight:
                                                                      120,
                                                                ),
                                                            child: SingleChildScrollView(
                                                              child: SelectableText(
                                                                _errorDetails!,
                                                              ),
                                                            ),
                                                          ),
                                                      ],
                                                    ],
                                                  ),
                                                ),
                                              ],
                                            ),
                                          ),
                                        ),
                                    ],
                                  ),
                                ),
                              ),
                              if (_busy && _control != null && _cancellable)
                                AnimatedBuilder(
                                  animation: _activityScroll,
                                  builder: (context, _) {
                                    if (!_activityScroll.hasClients ||
                                        _activityScroll.offset <= 0) {
                                      return const SizedBox.shrink();
                                    }
                                    return Positioned(
                                      right: 16,
                                      bottom: 8,
                                      child: FilledButton.tonalIcon(
                                        key: const Key('pinned_stop'),
                                        icon: const Icon(Icons.stop),
                                        onPressed: _canStop
                                            ? () => _stopRead()
                                            : null,
                                        label: Text(strings.readerStop),
                                      ),
                                    );
                                  },
                                ),
                            ],
                          ),
                        ),
                      ),
              ),
            ),
            body: Align(
              alignment: Alignment.topCenter,
              child: ConstrainedBox(
                constraints: const BoxConstraints(maxWidth: 960),
                child: LayoutBuilder(
                  builder: (context, viewport) {
                    _pageHeight = viewport.maxHeight;
                    return SingleChildScrollView(
                      key: const Key('reader_content'),
                      child: SafeArea(
                        top: false,
                        bottom: false,
                        minimum: const EdgeInsets.all(16),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.stretch,
                          children: [
                            if (_sharedRefusal case final refusal?) ...[
                              Semantics(
                                key: _sharedRefused,
                                liveRegion: true,
                                child: Text(
                                  _readerMessage(strings, refusal),
                                  key: const Key('shared_text_refused'),
                                  style: TextStyle(color: colors.error),
                                ),
                              ),
                              Align(
                                alignment: AlignmentDirectional.centerStart,
                                child: TextButton(
                                  onPressed: () =>
                                      setState(() => _sharedRefusal = null),
                                  child: Text(strings.readerSharedDismiss),
                                ),
                              ),
                            ],
                            // Waiting for a choice, so it comes first.
                            if (_sharedPending != null) ...[
                              SharedTextOffer(
                                key: _sharedOffer,
                                text: _sharedPending!,
                                onUse: _locked
                                    ? null
                                    : () => _finishSharedText(use: true),
                                onDiscard: _locked
                                    ? null
                                    : () => _finishSharedText(use: false),
                              ),
                              const SizedBox(height: 16),
                            ],
                            Card.filled(
                              key: const Key('model_panel'),
                              margin: EdgeInsets.zero,
                              color: colors.surfaceContainer,
                              child: Padding(
                                padding: const EdgeInsets.all(16),
                                child: Column(
                                  crossAxisAlignment:
                                      CrossAxisAlignment.stretch,
                                  children: [
                                    if (modelCollapsed)
                                      // The button is for screen readers and
                                      // the keyboard; a finger may tap anywhere.
                                      InkWell(
                                        excludeFromSemantics: true,
                                        canRequestFocus: false,
                                        borderRadius: BorderRadius.circular(12),
                                        onTap: () => setState(
                                          () => _modelExpanded = true,
                                        ),
                                        child: modelLine,
                                      )
                                    else ...[
                                      // Before the first model there is nothing
                                      // to set: only the download matters.
                                      if (settingUp)
                                        modelSummary
                                      else
                                        ModelControls(
                                          summary: modelSummary,
                                          voice: voiceControl,
                                          language: language.selectable
                                              ? ReaderLanguagePicker(
                                                  key: _languageControl,
                                                  language: language,
                                                  enabled:
                                                      _languageKnown &&
                                                      !_busy &&
                                                      !_benchmarking,
                                                  onChoose: _chooseLanguage,
                                                )
                                              : null,
                                        ),
                                      if (_caps != null && _seedAvailable)
                                        _seedRow(context),
                                      if (_caps != null)
                                        _descriptionRow(context),
                                      if (!settingUp &&
                                          (_deviceProfile != null ||
                                              _caps != null))
                                        Wrap(
                                          key: const Key('device_profile'),
                                          spacing: 12,
                                          crossAxisAlignment:
                                              WrapCrossAlignment.center,
                                          children: [
                                            if (_showModelDetails)
                                              Text(
                                                _deviceProfile == null
                                                    ? strings
                                                          .readerProfilesNotSet
                                                    : strings
                                                          .readerDeviceProfile(
                                                            _deviceProfile!
                                                                .summary,
                                                          ),
                                                style: type.bodyMedium
                                                    ?.copyWith(
                                                      color: colors
                                                          .onSurfaceVariant,
                                                    ),
                                              ),
                                            if (_configureError != null)
                                              Text(
                                                appStrings(context)
                                                    .readerConfigureFailed(
                                                      _configureError!,
                                                    ),
                                                key: const Key(
                                                  'configure_error',
                                                ),
                                              ),
                                            if (_optimizeOffered)
                                              TextButton(
                                                key: const Key(
                                                  'optimize_for_device',
                                                ),
                                                onPressed: _busy
                                                    ? null
                                                    : _optimizeForDevice,
                                                child: Text(
                                                  strings.readerOptimize,
                                                ),
                                              ),
                                            TextButton(
                                              key: const Key('model_details'),
                                              onPressed: () => setState(
                                                () => _showModelDetails =
                                                    !_showModelDetails,
                                              ),
                                              child: Text(
                                                _showModelDetails
                                                    ? strings
                                                          .readerHideModelDetails
                                                    : strings
                                                          .readerModelDetails,
                                              ),
                                            ),
                                          ],
                                        ),
                                      if (_optimizeNote != null)
                                        Text(
                                          displayOptimizeNote(
                                            strings,
                                            _optimizeNote!,
                                          ),
                                          key: const Key('optimize_note'),
                                        ),
                                      if (_decoderOffer != null && !_preparing)
                                        Row(
                                          key: const Key(
                                            'faster_decoder_offer',
                                          ),
                                          children: [
                                            Expanded(
                                              child: Text(
                                                strings.readerFasterDecoder(
                                                  (_decoderOffer! / 1000000)
                                                      .round(),
                                                ),
                                                overflow: TextOverflow.ellipsis,
                                              ),
                                            ),
                                            TextButton(
                                              onPressed: _busy
                                                  ? null
                                                  : _downloadDecoder,
                                              child: Text(
                                                strings.readerDownload,
                                              ),
                                            ),
                                          ],
                                        ),
                                    ],
                                    if (_firstSharedDownload && !_preparing)
                                      Padding(
                                        padding: const EdgeInsets.only(
                                          top: 4,
                                          bottom: 8,
                                        ),
                                        child: Text(
                                          strings.readerDownloadWhy,
                                          key: const Key('download_why'),
                                        ),
                                      ),
                                    if (_unavailableSharedModel?.accessLost ??
                                        false)
                                      Padding(
                                        padding: const EdgeInsets.only(
                                          top: 4,
                                          bottom: 8,
                                        ),
                                        child: Text(
                                          strings.readerFolderAccessWhy,
                                          key: const Key('folder_access_why'),
                                        ),
                                      ),
                                    Wrap(
                                      spacing: 8,
                                      runSpacing: 8,
                                      children: [
                                        // Nothing here yet: the download leads,
                                        // and the folder follows it.
                                        // Only a permission is missing: asking
                                        // for it is the one thing that helps.
                                        if (_unavailableSharedModel
                                                ?.accessLost ??
                                            false)
                                          FilledButton.icon(
                                            key: const Key('allow_folder'),
                                            onPressed: _busy
                                                ? null
                                                : _changeSharedFolder,
                                            icon: const Icon(Icons.folder_open),
                                            label: Text(
                                              strings.readerAllowFolder,
                                            ),
                                          )
                                        else if (!_firstSharedDownload &&
                                            (_missingSharedModel ||
                                                _unavailableSharedModel !=
                                                    null))
                                          OutlinedButton.icon(
                                            onPressed: _busy
                                                ? null
                                                : _changeSharedFolder,
                                            icon: const Icon(Icons.folder_open),
                                            label: Text(
                                              strings.readerChangeFolder,
                                            ),
                                          ),
                                        if (_unavailableSharedModel != null &&
                                            !_unavailableSharedModel!
                                                .accessLost)
                                          OutlinedButton(
                                            onPressed: _busy
                                                ? null
                                                : _redownloadSharedModel,
                                            child: Text(
                                              strings.readerDownloadAgain,
                                            ),
                                          ),
                                        if (_missingCachedModel)
                                          FilledButton(
                                            onPressed: _busy
                                                ? null
                                                : _downloadModel,
                                            child: Text(
                                              _firstSharedDownload
                                                  ? strings.readerDownloadModel
                                                  : strings
                                                        .readerDownloadMissing,
                                            ),
                                          )
                                        else if (_interruptedDownload &&
                                            !_preparing)
                                          FilledButton(
                                            key: const Key('resume_download'),
                                            onPressed: _busy
                                                ? null
                                                : _downloadModel,
                                            child: Text(
                                              strings.readerResumeDownload,
                                            ),
                                          )
                                        else if (_caps == null &&
                                            !_preparing &&
                                            !(_unavailableSharedModel
                                                    ?.accessLost ??
                                                false))
                                          FilledButton(
                                            onPressed: _busy
                                                ? null
                                                : () => _prepare(offline: true),
                                            child: Text(
                                              strings.readerRetryPreparation,
                                            ),
                                          ),
                                        if (_readInterrupted &&
                                            _caps != null &&
                                            !_preparing)
                                          FilledButton(
                                            key: const Key('continue_reading'),
                                            onPressed: _busy
                                                ? null
                                                : () => _speak(),
                                            child: Text(
                                              strings.readerContinueReading,
                                            ),
                                          ),
                                        if (_schedulerRefused && !_preparing)
                                          OutlinedButton(
                                            key: const Key(
                                              'use_default_scheduler',
                                            ),
                                            onPressed: _busy
                                                ? null
                                                : _useDefaultScheduler,
                                            child: Text(
                                              strings.readerUseFastestScheduler,
                                            ),
                                          ),
                                        if (_codecRuntimeRefused &&
                                            _caps == null &&
                                            !_preparing)
                                          OutlinedButton(
                                            key: const Key(
                                              'use_default_decoder',
                                            ),
                                            onPressed: _busy
                                                ? null
                                                : _useDefaultDecoder,
                                            child: Text(
                                              strings.readerUseDefaultDecoder,
                                            ),
                                          ),
                                        if (_firstSharedDownload)
                                          TextButton(
                                            onPressed: _busy
                                                ? null
                                                : _changeSharedFolder,
                                            child: Text(
                                              strings.readerUseFolder,
                                            ),
                                          ),
                                        if (_missingCachedModel)
                                          TextButton(
                                            onPressed: _busy
                                                ? null
                                                : _openSettings,
                                            child: Text(
                                              strings.readerChooseModel,
                                            ),
                                          ),
                                      ],
                                    ),
                                  ],
                                ),
                              ),
                            ),
                            const SizedBox(height: 16),
                            DecoratedBox(
                              key: const Key('book_block'),
                              decoration: BoxDecoration(
                                border: Border.all(
                                  color: colors.outlineVariant,
                                ),
                                borderRadius: BorderRadius.circular(16),
                              ),
                              child: Padding(
                                padding: const EdgeInsets.all(12),
                                child: Column(
                                  crossAxisAlignment:
                                      CrossAxisAlignment.stretch,
                                  children: [
                                    LayoutBuilder(
                                      builder: (context, constraints) {
                                        final focus = IconButton(
                                          key: const Key('enter_focus'),
                                          tooltip: strings.readerFocus,
                                          onPressed: _hasReadableText
                                              ? () => setState(
                                                  () => _focusMode = true,
                                                )
                                              : null,
                                          icon: const Icon(Icons.fullscreen),
                                        );
                                        final title = Text(
                                          _importedBook == null
                                              ? strings.readerReadAloud
                                              : _importedBook!.title.isEmpty
                                              ? strings.readerYourBook
                                              : _importedBook!.title,
                                          style: type.titleLarge,
                                          maxLines: 2,
                                          overflow: TextOverflow.ellipsis,
                                        );
                                        if (!Platform.isWindows &&
                                            !Platform.isAndroid &&
                                            widget.androidEpubImport == null) {
                                          return Row(
                                            children: [
                                              Expanded(child: title),
                                              focus,
                                            ],
                                          );
                                        }
                                        final openBook = Tooltip(
                                          message: strings.readerOpenEpub,
                                          child: FilledButton.tonalIcon(
                                            onPressed: _busy ? null : _openEpub,
                                            icon: const Icon(
                                              Icons.book_outlined,
                                            ),
                                            label: Text(
                                              _importedBook == null
                                                  ? strings.readerOpenBook
                                                  : strings.readerChangeBook,
                                            ),
                                          ),
                                        );
                                        if (constraints.maxWidth /
                                                MediaQuery.textScalerOf(context)
                                                    .scale(1) <
                                            300) {
                                          return Column(
                                            crossAxisAlignment:
                                                CrossAxisAlignment.start,
                                            children: [
                                              title,
                                              Wrap(
                                                crossAxisAlignment:
                                                    WrapCrossAlignment.center,
                                                children: [openBook, focus],
                                              ),
                                            ],
                                          );
                                        }
                                        return Row(
                                          children: [
                                            Expanded(child: title),
                                            openBook,
                                            focus,
                                          ],
                                        );
                                      },
                                    ),
                                    // Without an open book it is in the menu.
                                    if (_exportOffered && _importedBook != null)
                                      OutlinedButton.icon(
                                        key: const Key('export_book'),
                                        onPressed:
                                            !_busy &&
                                                _caps?['cancellable'] == true
                                            ? _exportOfflineBook
                                            : null,
                                        icon: const Icon(
                                          Icons.download_outlined,
                                        ),
                                        label: Text(
                                          strings.readerExportAudiobook,
                                        ),
                                      ),
                                    if (_pendingExport != null &&
                                        _offlineExport == null &&
                                        (_exportsAsAndroid ||
                                            widget.pendingExportForTesting !=
                                                null))
                                      OutlinedButton.icon(
                                        key: const Key('continue_export'),
                                        onPressed:
                                            !_busy &&
                                                _caps?['cancellable'] == true
                                            ? () => unawaited(
                                                _continueAndroidExport(),
                                              )
                                            : null,
                                        icon: const Icon(
                                          Icons.play_arrow_outlined,
                                        ),
                                        label: Text(
                                          strings.readerContinueExport(
                                            _pendingExport!.title.isEmpty
                                                ? strings.readerExportAudiobook
                                                : _pendingExport!.title,
                                          ),
                                        ),
                                      ),
                                    const SizedBox(height: 12),
                                    if (_importedBook != null &&
                                        _importedBook!.chapterOffsets.length ==
                                            _importedBook!
                                                .chapterTitles
                                                .length) ...[
                                      _chapterBar(_importedBook!),
                                      if (identical(
                                            _importedBook,
                                            _audioBook,
                                          ) &&
                                          _chapterAudio.isNotEmpty)
                                        Padding(
                                          padding: const EdgeInsets.only(
                                            top: 4,
                                          ),
                                          child: Text(
                                            strings.readerChaptersWithAudio(
                                              _chapterAudio.length,
                                              _importedBook!
                                                  .chapterTitles
                                                  .length,
                                            ),
                                            key: const Key('chapters_audio'),
                                            style: Theme.of(context)
                                                .textTheme
                                                .bodySmall,
                                          ),
                                        ),
                                      if (_importedBook!.chapterTitles.length >
                                          1)
                                        SwitchListTile(
                                          key: const Key('read_to_end'),
                                          contentPadding: EdgeInsets.zero,
                                          title: Text(strings.readerReadToEnd),
                                          subtitle: Text(
                                            _readToEnd
                                                ? strings.readerAllChaptersHint(
                                                    bookKeepBytes ~/ 1000000000,
                                                  )
                                                : strings.readerThisChapterHint,
                                          ),
                                          value: _readToEnd,
                                          onChanged: _busy
                                              ? null
                                              : (value) => setState(
                                                  () => _readToEnd = value,
                                                ),
                                        ),
                                      Wrap(
                                        key: const Key(
                                          'chapter_follow_controls',
                                        ),
                                        spacing: 12,
                                        crossAxisAlignment:
                                            WrapCrossAlignment.center,
                                        children: [
                                          if (_followingGeneration &&
                                              _follower != null &&
                                              _follower!.valid &&
                                              _followReading)
                                            Text(
                                              strings.readerFollowGenerated,
                                              key: const Key(
                                                'generation_follow_label',
                                              ),
                                              style: Theme.of(context)
                                                  .textTheme
                                                  .bodySmall,
                                            ),
                                          if (_followingHandoff &&
                                              _follower != null &&
                                              _follower!.valid &&
                                              _followReading)
                                            Text(
                                              strings.readerFollowOutput,
                                              key: const Key(
                                                'handoff_follow_label',
                                              ),
                                              style: Theme.of(context)
                                                  .textTheme
                                                  .bodySmall,
                                            ),
                                          if (_follower != null &&
                                              !_followReading &&
                                              _follower!.valid &&
                                              !_follower!.suspended)
                                            TextButton.icon(
                                              key: const Key(
                                                'resume_following',
                                              ),
                                              onPressed: _resumeFollowing,
                                              icon: const Icon(
                                                Icons.my_location,
                                              ),
                                              label: Text(
                                                strings.readerFollowReading,
                                              ),
                                            ),
                                          // A read aloud goes along with the
                                          // chapter; a render stays at its own.
                                          if (_busy &&
                                              _silentRead &&
                                              _laterNow == null &&
                                              _control != null &&
                                              _cancellable &&
                                              _chapter != _activeStartChapter)
                                            TextButton.icon(
                                              key: const Key(
                                                'read_selected_chapter',
                                              ),
                                              onPressed:
                                                  _gate.stopRequested ||
                                                      _gate.terminal
                                                  ? null
                                                  : _restartAtChapter,
                                              icon: const Icon(
                                                Icons.play_arrow,
                                              ),
                                              label: Text(
                                                strings.readerFromChapter,
                                              ),
                                            ),
                                        ],
                                      ),
                                      const SizedBox(height: 8),
                                      Container(
                                        key: const Key('text_block'),
                                        height: _textBlockHeight(context),
                                        padding: const EdgeInsets.all(16),
                                        decoration: BoxDecoration(
                                          color: Theme.of(context)
                                              .colorScheme
                                              .surfaceContainerLow,
                                          borderRadius: BorderRadius.circular(
                                            16,
                                          ),
                                        ),
                                        child: _chapterView(_importedBook!),
                                      ),
                                    ] else
                                      ConstrainedBox(
                                        key: const Key('text_block'),
                                        constraints: BoxConstraints(
                                          maxHeight: _playerCollapsed
                                              ? _typedTextRoom
                                              : double.infinity,
                                        ),
                                        child: KeyedSubtree(
                                          key: _textInput,
                                          child: TextField(
                                            key: const Key('text'),
                                            controller: _text,
                                            // The passage remains reading content when editing is locked.
                                            style: TextStyle(
                                              color: colors.onSurface,
                                            ),
                                            minLines: 4,
                                            maxLines: _playerCollapsed
                                                ? null
                                                : 12,
                                            textAlignVertical:
                                                TextAlignVertical.top,
                                            keyboardType:
                                                TextInputType.multiline,
                                            enabled: !_locked,
                                            onChanged: (_) => setState(() {
                                              _importedBook = null;
                                            }),
                                            decoration: InputDecoration(
                                              labelText: strings.readerText,
                                              labelStyle: TextStyle(
                                                color: colors.onSurfaceVariant,
                                              ),
                                              filled: true,
                                              fillColor: colors
                                                  .surfaceContainerHighest,
                                              alignLabelWithHint: true,
                                              border:
                                                  const OutlineInputBorder(),
                                            ),
                                          ),
                                        ),
                                      ),
                                    LayoutBuilder(
                                      builder: (context, constraints) {
                                        final count = Text(
                                          _importedBook == null
                                              ? strings.readerCharacters(
                                                  _countedCharacters,
                                                )
                                              : _readToEnd
                                              ? strings.readerChapterCharacters(
                                                  _countedCharacters,
                                                )
                                              : strings
                                                    .readerCurrentChapterCharacters(
                                                      _countedCharacters,
                                                    ),
                                          key: const Key('char_count'),
                                          style: Theme.of(context)
                                              .textTheme
                                              .bodySmall,
                                        );
                                        final actions = [
                                          if (_importedBook != null)
                                            TextButton(
                                              key: const Key('close_book'),
                                              onPressed: _locked
                                                  ? null
                                                  : _clearText,
                                              child: Text(
                                                strings.readerCloseBook,
                                              ),
                                            )
                                          else ...[
                                            TextButton(
                                              onPressed: _locked
                                                  ? null
                                                  : _pasteText,
                                              child: Text(strings.readerPaste),
                                            ),
                                            if (_later != null)
                                              IconButton(
                                                key: const Key('render_later'),
                                                tooltip: strings.queueAdd,
                                                onPressed:
                                                    _caps != null &&
                                                        _countedReadable &&
                                                        _language.stop == null
                                                    ? _addLater
                                                    : null,
                                                icon: const Icon(
                                                  Icons.playlist_add,
                                                ),
                                              ),
                                            TextButton(
                                              onPressed:
                                                  _locked || _text.text.isEmpty
                                                  ? null
                                                  : _clearText,
                                              child: Text(strings.readerClear),
                                            ),
                                          ],
                                        ];
                                        if (constraints.maxWidth /
                                                MediaQuery.textScalerOf(context)
                                                    .scale(1) <
                                            300) {
                                          return Column(
                                            crossAxisAlignment:
                                                CrossAxisAlignment.start,
                                            children: [
                                              count,
                                              Wrap(children: actions),
                                            ],
                                          );
                                        }
                                        return Row(
                                          children: [
                                            Expanded(child: count),
                                            ...actions,
                                          ],
                                        );
                                      },
                                    ),
                                  ],
                                ),
                              ),
                            ),
                            if (_later case final later?
                                when later.passages.isNotEmpty) ...[
                              const SizedBox(height: 8),
                              RenderQueueCard(
                                queue: later,
                                model: _laterModel,
                                running: _laterRunning,
                                message: (error) =>
                                    _readerMessage(strings, error),
                                onStart: _caps == null ? null : _runLater,
                                onStop: _laterStop ? null : _stopLater,
                              ),
                            ],
                            const SizedBox(height: 8),
                            Card.outlined(
                              key: const Key('advanced_panel'),
                              margin: EdgeInsets.zero,
                              color: colors.surfaceContainerLow,
                              clipBehavior: Clip.antiAlias,
                              child: ExpansionTile(
                                key: const Key('advanced_controls'),
                                showTrailingIcon: false,
                                leading: const Icon(Icons.tune),
                                shape: const Border(),
                                collapsedShape: const Border(),
                                childrenPadding: const EdgeInsets.fromLTRB(
                                  16,
                                  0,
                                  16,
                                  16,
                                ),
                                initiallyExpanded: _frameSelected,
                                title: Text(strings.readerAdvanced),
                                subtitle: Text(strings.readerSteeringStreaming),
                                children: [
                                  if (_presetsAvailable ||
                                      _steeringPreset != null)
                                    DropdownButtonFormField<String>(
                                      key: const Key('steering_preset'),
                                      initialValue: _steeringPreset ?? '',
                                      isExpanded: true,
                                      itemHeight: null,
                                      selectedItemBuilder: (context) => [
                                        Align(
                                          alignment: Alignment.centerLeft,
                                          child: Text(
                                            strings.readerManualSteering,
                                            maxLines: 1,
                                            overflow: TextOverflow.ellipsis,
                                          ),
                                        ),
                                        Align(
                                          alignment: Alignment.centerLeft,
                                          child: Text(strings.readerAngry),
                                        ),
                                        Align(
                                          alignment: Alignment.centerLeft,
                                          child: Text(strings.readerFearful),
                                        ),
                                        Align(
                                          alignment: Alignment.centerLeft,
                                          child: Text(strings.readerSad),
                                        ),
                                      ],
                                      decoration: InputDecoration(
                                        labelText: strings.readerEmotion,
                                        helperText: strings.readerEmotionHint,
                                        helperMaxLines: 3,
                                      ),
                                      items: [
                                        DropdownMenuItem(
                                          value: '',
                                          child: Text(
                                            strings.readerManualSteering,
                                          ),
                                        ),
                                        DropdownMenuItem(
                                          value: 'angry',
                                          child: Text(strings.readerAngry),
                                        ),
                                        DropdownMenuItem(
                                          value: 'fear',
                                          child: Text(strings.readerFearful),
                                        ),
                                        DropdownMenuItem(
                                          value: 'sad',
                                          child: Text(strings.readerSad),
                                        ),
                                      ],
                                      onChanged: _busy
                                          ? null
                                          : (value) => setState(() {
                                              _steeringPreset =
                                                  value == null || value.isEmpty
                                                  ? null
                                                  : value;
                                            }),
                                    ),
                                  TextField(
                                    key: const Key('steering'),
                                    controller: _steering,
                                    enabled:
                                        !_busy &&
                                        steeringAvailable &&
                                        _steeringPreset == null,
                                    decoration: InputDecoration(
                                      labelText: strings.readerSteeringUrl,
                                      helperText: strings.readerSteeringUrlHint,
                                      helperMaxLines: 2,
                                    ),
                                  ),
                                  if (_adaptiveTrial)
                                    Text(strings.readerAdaptiveNoFollow),
                                  if (supportsAllFrameStreaming(_schema, _caps))
                                    DropdownButtonFormField<String>(
                                      key: const Key('stream_unit'),
                                      isExpanded: true,
                                      itemHeight: null,
                                      initialValue: _streamSelected,
                                      decoration: InputDecoration(
                                        labelText: strings.readerStreamingMode,
                                      ),
                                      items: [
                                        DropdownMenuItem(
                                          value: 'chunk',
                                          child: Text(
                                            strings.readerCompleteChunks,
                                          ),
                                        ),
                                        DropdownMenuItem(
                                          value: 'frame',
                                          child: Text(strings.readerFirstFrame),
                                        ),
                                        DropdownMenuItem(
                                          value: 'frame_all',
                                          child: Text(strings.readerAllFrames),
                                        ),
                                      ],
                                      onChanged: _busy || _savingStreamChoice
                                          ? null
                                          : (value) {
                                              if (value != null)
                                                _chooseStreamUnit(value);
                                            },
                                    ),
                                  if (!supportsAllFrameStreaming(
                                    _schema,
                                    _caps,
                                  ))
                                    SwitchListTile(
                                      key: const Key('frame_streaming'),
                                      title: Text(strings.readerStartSooner),
                                      subtitle: Text(
                                        strings.readerStartSoonerHint,
                                      ),
                                      value: _frameSelected,
                                      onChanged:
                                          !_busy &&
                                              !_savingStreamChoice &&
                                              _caps != null &&
                                              (supportsFrameStreaming(
                                                    _schema,
                                                    _caps,
                                                  ) ||
                                                  _frameSelected)
                                          ? (value) => _chooseStreamUnit(
                                              value ? 'frame' : 'chunk',
                                            )
                                          : null,
                                    ),
                                  if (_caps != null &&
                                      !supportsFrameStreaming(_schema, _caps))
                                    Text(
                                      strings.readerEarlierPlaybackUnavailable,
                                    ),
                                ],
                              ),
                            ),
                            if (_pendingCount != null && _pendingCount! > 0)
                              TextButton(
                                onPressed: _locked ? null : _openReads,
                                child: Text(
                                  strings.readerPendingCount(_pendingCount!),
                                ),
                              ),
                            if (_epubImporting &&
                                (Platform.isAndroid ||
                                    widget.androidEpubImport != null))
                              TextButton(
                                onPressed: () => _cancelEpubImport(),
                                child: Text(strings.readerStopEpubImport),
                              ),
                            if (_pendingError != null)
                              Text(
                                _readerMessage(strings, _pendingError!),
                                key: const Key('pending_error'),
                                style: TextStyle(
                                  color: Theme.of(context).colorScheme.error,
                                ),
                              ),
                          ],
                        ),
                      ),
                    );
                  },
                ),
              ),
            ),
          );
    return const bool.fromEnvironment('GGTTS_DIAGNOSTICS') &&
            (Platform.isLinux ||
                Platform.isWindows ||
                (Platform.isAndroid && kDebugMode))
        ? RepaintBoundary(key: _diagnosticBoundary, child: page)
        : page;
  }
}

/// What installing `model` downloads: its required files and, on a build
/// whose catalog lists them, its optional ones (the codec's LiteRT export),
/// which a new install fetches too.
int _publishedInstallBytes(PublishedModel model) =>
    model.sizeBytes +
    (model.files ?? const <PublishedModelFile>[])
        .where((f) => f.optional)
        .fold<int>(0, (sum, f) => sum + f.sizeBytes);

/// A loaded engine's `capabilities.codec_runtimes`: the decoder runtimes it
/// runs. An engine that states none runs its own, ggml.
List<String> codecRuntimesOf(Map<String, Object?> caps) {
  final listed = caps['codec_runtimes'];
  if (listed is! List) return const ['ggml'];
  return listed.whereType<String>().toList();
}

/// The decoder runtime the loaded engine runs: the part of the statement's
/// `backend` after `+` (`ggml-cpu+litert-gpu-fp16`), `ggml` for a backend
/// without one, and the requested runtime (or `ggml`) when the statement names
/// no backend. An unset `load.codec_runtime` is the fastest that loaded (#800),
/// so only the engine can say which.
String activeCodecRuntimeOf(Map<String, Object?> caps, Object? requested) {
  final backend = caps['backend'];
  if (backend is String) {
    final plus = backend.indexOf('+');
    return plus < 0 ? 'ggml' : backend.substring(plus + 1);
  }
  return requested is String ? requested : 'ggml';
}

/// Whether a failed preparation was the engine refusing the decoder runtime
/// or its LiteRT file, which falling back to ggml would clear.
bool isCodecRuntimeRefusal(Object error) =>
    error is GgttsException &&
    (error.key == 'load.codec_runtime' || error.key == 'load.codec_litert');

/// The engine's refusal as shown: its own message, naming the option.
String codecRuntimeRefusalMessage(GgttsException error) {
  final key = error.key ?? 'load.codec_runtime';
  final message = error.message.contains(key)
      ? error.message
      : '$key: ${error.message}';
  return 'The decoder runtime was refused. $message';
}

/// The saved settings with the default decoder: no runtime and no LiteRT file.
Map<String, Object?> withDefaultDecoder(Map<String, Object?> saved) {
  final doc = Map<String, Object?>.from(saved);
  final load = Map<String, Object?>.from((doc['load'] as Map?) ?? {});
  load.remove('codec_runtime');
  load.remove('codec_litert');
  doc['load'] = load;
  return doc;
}

/// A load or read refused for its `render.scheduler` (for example `batched`
/// with a voice that speculates).
bool isSchedulerRefusal(Object error) =>
    error is GgttsException && error.key == 'render.scheduler';

/// The engine's refusal, naming the option, and the way back to the default.
String schedulerRefusalMessage(GgttsException error) =>
    'render.scheduler: ${error.message} Choose "Fastest available" for the scheduler in settings, or use the button below.';

/// The voice the read page shows after the model is prepared again (for
/// example after Save settings). A voice the reader picked on the page,
/// Model default included, is kept while the prepared model still lists it
/// and the saved settings' voice has not changed since the last preparation.
/// Otherwise the saved settings' voice is used, as on first start.
@visibleForTesting
String? keptSpeaker({
  required bool picked,
  required String? current,
  required String? saved,
  required String? savedBefore,
  required List<String> names,
}) {
  final savedNow = saved != null && saved.isNotEmpty ? saved : null;
  if (picked &&
      savedNow == savedBefore &&
      (current == null || names.contains(current))) {
    return current;
  }
  return savedNow;
}

/// Names a pinned voice (#1308). It owns its text controller, which the
/// dialog's closing animation still reads after the name is returned.
class PinNameDialog extends StatefulWidget {
  const PinNameDialog({super.key, required this.title, required this.initial});
  final String title, initial;

  @override
  State<PinNameDialog> createState() => _PinNameDialogState();
}

class _PinNameDialogState extends State<PinNameDialog> {
  late final _name = TextEditingController(text: widget.initial);

  @override
  void dispose() {
    _name.dispose();
    super.dispose();
  }

  void _save() {
    final name = _name.text.trim();
    if (name.isNotEmpty) Navigator.of(context).pop(name);
  }

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    return AlertDialog(
      title: Text(widget.title),
      content: TextField(
        key: const Key('pin_name'),
        controller: _name,
        autofocus: true,
        decoration: InputDecoration(labelText: strings.readerPinName),
        onSubmitted: (_) => _save(),
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(),
          child: Text(MaterialLocalizations.of(context).cancelButtonLabel),
        ),
        FilledButton(
          key: const Key('pin_save'),
          onPressed: _save,
          child: Text(strings.readerPinSave),
        ),
      ],
    );
  }
}
