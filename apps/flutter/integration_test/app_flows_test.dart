// The app's common reads, run on a connected phone with the real engine, the
// real models and the app's default settings. tool/device_flows.py drives it
// (`flutter test` on the device, plus the system pickers through adb) and
// collects the report this file writes; see integration_test/README.md.
//
// Each flow writes one entry to <app support>/ui-flows/report.json as it
// ends, passed or failed, so a run that dies part way still says how far it
// got. A failed flow also writes an app-only PNG of the screen beside it.
import 'dart:convert';
import 'dart:io';
import 'dart:isolate';
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:material_ui/material_ui.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:path_provider/path_provider.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/android_epub_import.dart';
import 'package:ggtts_app/android_epub_inspection.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/saved_reads.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/flac.dart';
import 'package:ggtts_app/live_read_feeder.dart';
import 'package:ggtts_app/voice_reference_store.dart';

import 'clip_fixtures.dart';
import 'flow_display_settings.dart';
import 'replay_check.dart';

// Texts come from the runner, which reads them from the repository's public
// fixtures and pushes them as JSON to this app's external files folder
// (FLOW_TEXTS_FILE names the file); this file holds no copy of them. A file, not
// a dart-define: Flutter hands every define to Gradle on its command line, and
// the size ladder made that line too long for Windows.
const _textsFile = String.fromEnvironment('FLOW_TEXTS_FILE');
Map<String, Object?> _texts = const {};

/// Reads the runner's texts once, before any flow.
Future<void> _loadTexts() async {
  if (_textsFile.isEmpty) return;
  final dir = await getExternalStorageDirectory();
  if (dir == null) {
    throw StateError(
      'FLOW_TEXTS_FILE is set but there is no external files folder',
    );
  }
  final file = File('${dir.path}/$_textsFile');
  _texts = (jsonDecode(await file.readAsString()) as Map)
      .cast<String, Object?>();
}

String _text(String key) {
  final v = _texts[key];
  if (v is! String || v.isEmpty) {
    throw StateError(
      'the flow texts have no $key: run through tool/device_flows.py',
    );
  }
  return v;
}

String get shortText => _text('short');
String get storyStart => _text('story_start');
String get storyText => _text('story');
String get longText => _text('long');
int get longCeiling => (_texts['long_ceiling'] as int?) ?? 120;
String get epubName => (_texts['epub'] as String?) ?? '';

/// The clip-size ladder (tool/device_flows.py's ladder()): every text of the
/// clip-size fixture, three per size, in the order the runner shuffled them,
/// each with the label its read is reported under.
List<({int size, String label, String text})> get sizeLadder {
  final rungs = _texts['ladder'];
  if (rungs is! List || rungs.isEmpty) {
    throw StateError(
      'FLOW_TEXTS has no ladder: run through tool/device_flows.py',
    );
  }
  return [
    for (final r in rungs.cast<Map>())
      (
        size: r['size'] as int,
        label: (r['label'] as String?) ?? 'size ${r['size']}',
        text: r['text'] as String,
      ),
  ];
}

const runId = String.fromEnvironment('FLOW_RUN_ID', defaultValue: 'local');
const calibrationSizes = String.fromEnvironment('FLOW_SIZES');
const calibrationRender = String.fromEnvironment('FLOW_RENDER');
const onlyFlows = String.fromEnvironment('FLOW_ONLY');
// device_flows.py --cool-to: wait for the host's signal before each flow, so
// every flow starts on a cool phone.
const coolGate = bool.fromEnvironment('FLOW_COOL_GATE');
const coolWaitLimit = Duration(minutes: 50);
const offlineEpub = String.fromEnvironment('FLOW_OFFLINE_EPUB');
const offlineOutput = String.fromEnvironment('FLOW_OFFLINE_OUTPUT');
const compareAdaptive = bool.fromEnvironment('FLOW_COMPARE_ADAPTIVE');
const compareBaseline = bool.fromEnvironment('FLOW_COMPARE_BASELINE');
const compareCeiling = int.fromEnvironment('FLOW_COMPARE_CEILING');
const compareScheduler = String.fromEnvironment('FLOW_COMPARE_SCHEDULER');
const compareWait = int.fromEnvironment(
  'FLOW_COMPARE_WAIT_MS',
  defaultValue: 3000,
);

bool selected(String name) {
  // The export flows require host-supplied paths and are opt-in.
  if ((name == 'offline-export' || name == 'offline-cancel-resume') &&
      (offlineEpub.isEmpty || offlineOutput.isEmpty)) {
    return false;
  }
  // The live-read profile takes about half an hour, and the move and
  // screenshot flows check one change each: run only when named.
  if (const {
    'live-benchmark',
    'live-move',
    'live-move-end',
    'live-controls',
    'compact-player-shots',
    'plain-read-save',
    'live-stop-at-end',
    'live-leave-app',
    'pause-while-generating',
  }.contains(name)) {
    return onlyFlows.split(',').contains(name);
  }
  return onlyFlows.isEmpty || onlyFlows.split(',').contains(name);
}

/// What one flow saw. Lines are the app's own text, as a person reads them.
class FlowRecord {
  FlowRecord(this.name);
  final String name;
  final watch = Stopwatch()..start();
  final reads = <Map<String, Object?>>[];
  final notes = <String>[];
  bool? passed;
  String? error;
  String? screenshot;

  /// Screenshots a passing flow keeps (the live benchmark's details view).
  final screenshots = <String>[];

  Map<String, Object?> toJson() => {
    'name': name,
    'passed': passed,
    'seconds': watch.elapsedMilliseconds / 1000,
    'reads': reads,
    'notes': notes,
    'error': error,
    'screenshot': screenshot,
    'screenshots': screenshots,
  };
}

Future<Directory> reportDir() async {
  final dir = Directory('${(await readAppSupportDirectory()).path}/ui-flows');
  await dir.create(recursive: true);
  return dir;
}

Future<void> writeRecord(FlowRecord record) async {
  final file = File('${(await reportDir()).path}/report.json');
  Map<String, Object?> report = {'run_id': runId, 'flows': <Object?>[]};
  if (await file.exists()) {
    final old = jsonDecode(await file.readAsString()) as Map<String, Object?>;
    if (old['run_id'] == runId) report = old;
  }
  final flows =
      (report['flows'] as List)
          .where((f) => (f as Map)['name'] != record.name)
          .toList()
        ..add(record.toJson());
  report['flows'] = flows;
  await file.writeAsString(
    const JsonEncoder.withIndent('  ').convert(report),
    flush: true,
  );
  // Also on the test log, so a run whose report cannot be pulled still shows it.
  // ignore: avoid_print
  print('ggtts-flow ${jsonEncode(record.toJson())}');
}

class Driver {
  Driver(this.tester, this.record);
  final WidgetTester tester;
  final FlowRecord record;
  final boundary = GlobalKey();

  Future<void> start() async {
    await tester.pumpWidget(
      RepaintBoundary(
        key: boundary,
        child: offlineEpub.isEmpty
            ? const ReadApp(openDisplaySettings: flowDisplaySettings)
            : MaterialApp(
                locale: const Locale('en'),
                home: ReadPage(
                  offlineBookPicker: () async => offlineEpub,
                  epubPicker: () async => offlineEpub,
                  androidEpubImport: Platform.isAndroid
                      ? () => AndroidEpubImport(
                          pick: () async {
                            try {
                              final cache = await getTemporaryDirectory();
                              final dir = await cache.createTemp(
                                'ggtts-ui-epub-',
                              );
                              final snapshot = await File(offlineEpub)
                                  .copy('${dir.path}/fixture.epub');
                              return {
                                'handle': dir.path,
                                'path': snapshot.path,
                              };
                            } catch (error) {
                              debugPrint('ggtts fixture copy failed: $error');
                              rethrow;
                            }
                          },
                          inspector: () => AndroidEpubInspection.withCallbacks(
                            CancellationApi(openGgtts()),
                            (path, token) async {
                              try {
                                return await Isolate.run(
                                  () => inspectEpubNative(path, token),
                                );
                              } catch (error) {
                                debugPrint(
                                  'ggtts fixture inspection failed: $error',
                                );
                                rethrow;
                              }
                            },
                          ),
                          release: (handle) async {
                            await Directory(handle).delete(recursive: true);
                            return true;
                          },
                          cancelPicker: () async {},
                        )
                      : null,
                  offlineSavePicker: () async => offlineOutput,
                ),
              ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 500));
  }

  Future<void> pump([int ms = 200]) => tester.pump(Duration(milliseconds: ms));

  bool shown(Finder f) => f.evaluate().isNotEmpty;

  /// A button labelled [label] that can be pressed now.
  Finder enabled(String label) => find.byWidgetPredicate(
    (w) =>
        w is ButtonStyleButton &&
        w.onPressed != null &&
        find
            .descendant(of: find.byWidget(w), matching: find.text(label))
            .evaluate()
            .isNotEmpty,
  );

  Future<void> openDetails() async {
    if (!shown(find.byKey(const Key('read_timing'))) &&
        shown(find.text('Details'))) {
      await tester.tap(find.text('Details').first);
    }
  }

  String? text(Finder f) {
    final e = f.evaluate();
    if (e.isEmpty) return null;
    final w = e.first.widget;
    if (w is Text) return w.data ?? w.textSpan?.toPlainText();
    final t = find.descendant(of: f, matching: find.byType(Text)).evaluate();
    return t.isEmpty ? null : ((t.first.widget as Text).data);
  }

  String statusLine() =>
      text(find.byKey(const Key('status'))) ?? '(no status line)';

  String? errorLine() => text(find.byKey(const Key('error')));

  /// Waits for any of [finders]; returns the index of the first shown. Fails
  /// at once when the app shows an error card, naming its text.
  Future<int> waitAny(
    List<Finder> finders,
    Duration limit, {
    String what = 'control',
    bool errorFails = true,
    Future<void> Function()? onTick,
  }) async {
    final clock = Stopwatch()..start();
    while (true) {
      for (var i = 0; i < finders.length; i++) {
        if (shown(finders[i])) return i;
      }
      if (errorFails && shown(find.byKey(const Key('error')))) {
        throw StateError(
          'App error while waiting for $what: ${statusLine()} / ${errorLine()}',
        );
      }
      if (clock.elapsed > limit) {
        throw StateError(
          'Timed out after ${limit.inSeconds} s waiting for $what; status: ${statusLine()}',
        );
      }
      if (onTick != null) await onTick();
      await pump();
    }
  }

  /// Open the model card when it is one line: once a model is ready the card
  /// collapses, and the voice and the other model controls show only inside
  /// it. It stays open for the rest of the page's life.
  Future<void> openModelCard() async {
    final expand = find.byKey(const Key('model_expand'));
    if (expand.evaluate().isEmpty) return;
    await tester.ensureVisible(expand.first);
    await pump(100);
    await tester.tap(expand.first);
    await pump(300);
  }

  /// The decoder is among the model card's technical details.
  Future<String?> decoder() async {
    final line = find.byKey(const Key('active_codec_runtime'));
    if (line.evaluate().isEmpty) {
      await tap(find.byKey(const Key('model_details')));
    }
    return text(line);
  }

  Future<void> tap(Finder f) async {
    // A control inside the collapsed model card is found once it is opened.
    if (f.evaluate().isEmpty) await openModelCard();
    await tester.ensureVisible(f.first);
    await pump(100);
    await tester.tap(f.first);
    await pump(100);
  }

  /// The model is ready, from the cache or the shared folder. Never downloads.
  Future<void> ready({Duration limit = const Duration(minutes: 3)}) async {
    await waitAny([find.text('Speak')], limit, what: 'the prepared model');
    await waitAny(
      [
        enabled('Speak'),
        find.text('Download model'),
        find.text('Download missing model files'),
      ],
      limit,
      what: 'Speak to be enabled',
    ).then((i) {
      if (i != 0) {
        throw StateError(
          'The model is not installed on this phone: run the fresh-install flow first',
        );
      }
    });
  }

  /// Types [value] into the text box, waiting for the box to be enabled: a
  /// discarded read shows "Read discarded." while the app is still busy, and a
  /// disabled box ignores the typing. Fails if the box does not then hold
  /// [value], so a read never speaks the previous text under a new label.
  Future<void> enterText(String value) async {
    final box = find.byKey(const Key('text'));
    final clock = Stopwatch()..start();
    while (!(tester.widget<TextField>(box).enabled ?? true)) {
      if (clock.elapsed > const Duration(seconds: 30)) {
        throw StateError('the text box stayed disabled for 30 s');
      }
      await pump();
    }
    await tester.ensureVisible(box);
    await pump();
    await tester.tap(box);
    await pump();
    await tester.enterText(box, value);
    await pump();
    final field = tester.widget<TextField>(box);
    if (field.controller != null && field.controller!.text != value) {
      // After a read, the device's text input can drop the typed value: set
      // it as typing would, then check it below.
      field.controller!.value = TextEditingValue(
        text: value,
        selection: TextSelection.collapsed(offset: value.length),
      );
      field.onChanged?.call(value);
      await pump();
    }
    final held = tester.widget<TextField>(box).controller?.text;
    if (held != value) {
      throw StateError(
        'the text box holds ${held?.length ?? 0} characters, not the ${value.length} typed',
      );
    }
  }

  /// Speaks the text in the box and waits for the read to end. Returns what
  /// the read showed: how it ended, the timing panel's lines, and the number
  /// of times the output buffer ran empty after the first audio.
  Future<Map<String, Object?>> speak(
    String label, {
    Duration limit = const Duration(minutes: 10),
    Future<void> Function()? whilePlaying,
    String button = 'Speak',
    bool captureTimingTrace = false,
    bool observeAdaptiveRtf = false,
    bool observeReplayHandoff = false,
  }) async {
    final timingDirectory = Directory(
      '${(await readAppSupportDirectory()).path}/playback-diagnostics',
    );
    final timingFilesBefore = await timingDirectory.exists()
        ? timingDirectory
              .listSync()
              .whereType<File>()
              .map((f) => f.path)
              .toSet()
        : <String>{};
    if (captureTimingTrace) {
      final diagnostics = find.byKey(const Key('playback_diagnostics'));
      if (!shown(diagnostics)) {
        final title = find.text('Advanced sound controls');
        FocusManager.instance.primaryFocus?.unfocus();
        await pump(200);
        final scrollable = find
            .ancestor(of: title, matching: find.byType(Scrollable))
            .first;
        await tester.scrollUntilVisible(title, 240, scrollable: scrollable);
        await pump();
        if (!shown(diagnostics)) {
          await tap(title);
          await waitAny(
            [diagnostics],
            const Duration(seconds: 5),
            what: 'playback diagnostics control',
          );
        }
      }
      if (!shown(diagnostics)) {
        throw StateError('Advanced playback diagnostics is unavailable');
      }
      await tester.ensureVisible(diagnostics);
      await pump();
      if (!tester.widget<SwitchListTile>(diagnostics).value) {
        await tap(diagnostics);
      }
    }
    final observation = observeReplayHandoff
        ? tester.state(find.byType(ReadPage)) as ReplayHandoffObservation
        : null;
    // A timed read must render so it reports an RTF; only a flow that checks
    // replay itself lets Speak replay saved audio.
    (tester.state(
          find.byType(ReadPage),
        ) as ReplayHandoffObservation).renderEveryReadForTesting =
        !observeReplayHandoff;
    final previousReadId = observation?.readIdForTesting;
    final clock = Stopwatch()..start();
    // On the phone's clock, so tool/device_flows.py can match the engine's own
    // log (logcat) to this read: its gaps and per-frame step times.
    final startedEpochMs = DateTime.now().millisecondsSinceEpoch;
    await tap(find.text(button));
    var uiEmptyTransitions = 0;
    var empty = false;
    var heard = false;
    double? firstAudioWall;
    Duration? replayHandoff;
    String? adaptiveRtf;
    final adaptiveStatus = find.descendant(
      of: find.byKey(const Key('adaptive_buffer_status')),
      matching: find.byType(Text),
    );
    final recentRtf = RegExp(
      r'Generation: RTF [0-9]+\.[0-9]+ \(slowest of last 3 windows\)',
    );
    void tick() {
      if (observation != null && previousReadId != null) {
        replayHandoff ??= currentReplayHandoff(
          previousReadId,
          observation.replayHandoffForTesting,
        );
      }
      if (observeAdaptiveRtf) {
        final line = text(adaptiveStatus);
        if (line != null && recentRtf.hasMatch(line)) adaptiveRtf = line;
      }
      final timing = text(find.byKey(const Key('read_timing'))) ?? '';
      if (!heard && timing.startsWith('First audio')) {
        heard = true;
        firstAudioWall = clock.elapsedMilliseconds / 1000;
      }
      final nowEmpty = shown(find.text('Buffer empty'));
      if (heard && nowEmpty && !empty) uiEmptyTransitions++;
      empty = nowEmpty;
    }

    if (whilePlaying != null) {
      await waitAny(
        [find.textContaining('First audio handed to output')],
        limit,
        what: 'first audio',
        onTick: openDetails,
      );
      tick();
      await whilePlaying();
    }
    final end = await waitAny(
      [
        // Save read shows, disabled, from the start of a read: only an
        // enabled one means the read finished.
        enabled('Save read'),
        // A replay of a read already saved ends without offering Save read.
        find.text('Replay complete.'),
        find.text('Read stopped.'),
        find.byKey(const Key('error')),
      ],
      limit,
      what: 'the end of read "$label"',
      errorFails: false,
      onTick: () async {
        // The timing panel only draws while Details is open.
        await openDetails();
        tick();
      },
    );
    // Let the final timing lines settle.
    await pump(500);
    await openDetails();
    await pump();
    final timing = text(find.byKey(const Key('read_timing')));
    final rtf = text(find.byKey(const Key('real_time_summary')));
    final firstAudio = RegExp(r'First audio handed to output after ([0-9.]+) s')
        .firstMatch(timing ?? '');
    String? timingTraceJsonl;
    if (captureTimingTrace) {
      final traceWait = Stopwatch()..start();
      while (traceWait.elapsed < const Duration(seconds: 10)) {
        if (await timingDirectory.exists()) {
          final candidates = timingDirectory
              .listSync()
              .whereType<File>()
              .where((f) => !timingFilesBefore.contains(f.path))
              .toList();
          if (candidates.length == 1) {
            timingTraceJsonl = await candidates.single.readAsString();
            break;
          }
        }
        await pump(100);
      }
    }
    final read = <String, Object?>{
      'label': label,
      'characters': text(find.byKey(const Key('char_count'))),
      'ended': ['completed', 'completed', 'stopped', 'failed'][end],
      'status': statusLine(),
      'error': end == 3 ? errorLine() : null,
      'rtf_line': rtf,
      if (observeAdaptiveRtf) 'adaptive_rtf_during_read': adaptiveRtf,
      if (observeAdaptiveRtf) 'adaptive_status_at_end': text(adaptiveStatus),
      'software_output_counters': text(
        find.textContaining('Software callbacks:'),
      ),
      'timing_line': timing,
      'first_audio_s': replayHandoff != null
          ? replayHandoff!.inMicroseconds / 1000000
          : firstAudio == null
          ? null
          : double.parse(firstAudio.group(1)!),
      'first_audio_wall_s': firstAudioWall,
      'replay_handoff_ms': replayHandoff?.inMilliseconds,
      'ui_empty_transitions': uiEmptyTransitions,
      'decoder': text(find.byKey(const Key('active_codec_runtime'))),
      'wall_s': clock.elapsedMilliseconds / 1000,
      'started_epoch_ms': startedEpochMs,
      'ended_epoch_ms': DateTime.now().millisecondsSinceEpoch,
      if (captureTimingTrace)
        'timing_trace_status': timingTraceJsonl == null
            ? 'unavailable'
            : 'captured',
      if (timingTraceJsonl != null) 'timing_trace_jsonl': timingTraceJsonl,
    };
    record.reads.add(read);
    if (captureTimingTrace &&
        shown(find.byKey(const Key('playback_diagnostics')))) {
      final diagnostics = find.byKey(const Key('playback_diagnostics'));
      await tester.ensureVisible(diagnostics);
      await pump();
      if (tester.widget<SwitchListTile>(diagnostics).value) {
        await tap(diagnostics);
      }
    }
    return read;
  }

  /// Fails unless [read] played to the end.
  void mustComplete(Map<String, Object?> read) {
    if (read['ended'] != 'completed') {
      throw StateError(
        'Read "${read['label']}" ${read['ended']}: ${read['status']} ${read['error'] ?? ''}',
      );
    }
    if (read['rtf_line'] == null) {
      throw StateError('Read "${read['label']}" completed with no RTF line');
    }
  }

  Future<void> discard() async {
    if (shown(enabled('Discard read'))) {
      await tap(enabled('Discard read'));
      await waitAny([
        find.text('Read discarded.'),
      ], const Duration(seconds: 30));
    }
  }

  Future<String> screenshot(String name) async {
    await pump();
    final ro = boundary.currentContext?.findRenderObject();
    if (ro is! RenderRepaintBoundary) return '(no screen)';
    final image = await ro.toImage(pixelRatio: 1);
    final bytes = await image.toByteData(format: ui.ImageByteFormat.png);
    image.dispose();
    final file = File('${(await reportDir()).path}/$name.png');
    await file.writeAsBytes(bytes!.buffer.asUint8List(), flush: true);
    return file.uri.pathSegments.last;
  }
}

/// With [coolGate]: names the flow in ui-flows/cool-wait.txt and waits for
/// the host to write ui-flows/cool-go.txt once the phone has cooled.
Future<void> waitForCoolDown(String name) async {
  final dir = await reportDir();
  final wait = File('${dir.path}/cool-wait.txt');
  final go = File('${dir.path}/cool-go.txt');
  if (await go.exists()) await go.delete();
  await wait.writeAsString(name, flush: true);
  final until = DateTime.now().add(coolWaitLimit);
  while (!await go.exists()) {
    if (DateTime.now().isAfter(until)) {
      throw StateError('no cool-down signal from the host for $name');
    }
    await Future<void>.delayed(const Duration(seconds: 2));
  }
  await go.delete();
  if (await wait.exists()) await wait.delete();
}

/// Asks the host to take the app out of the foreground for [seconds] (Home,
/// then back): writes ui-flows/leave-app.txt and waits for
/// ui-flows/left-app.txt. Home neither sleeps nor locks the phone.
Future<void> leaveAppFor(int seconds) async {
  final dir = await reportDir();
  final away = File('${dir.path}/leave-app.txt');
  final back = File('${dir.path}/left-app.txt');
  if (await back.exists()) await back.delete();
  await away.writeAsString('$seconds', flush: true);
  final until = DateTime.now().add(Duration(seconds: seconds + 60));
  while (!await back.exists()) {
    if (DateTime.now().isAfter(until)) {
      throw StateError('no return from the host after leaving the app');
    }
    await Future<void>.delayed(const Duration(milliseconds: 500));
  }
  await back.delete();
}

/// Runs [body] as one recorded flow: the entry is written whatever happens,
/// with a screenshot when it fails, and the failure still fails the test.
void flow(
  String name,
  Future<void> Function(Driver d) body, {
  Duration timeout = const Duration(minutes: 20),
  Map<String, Object?> Function(Map<String, Object?>)? settings,
}) {
  testWidgets(name, (tester) async {
    if (!selected(name)) {
      markTestSkipped('not selected');
      return;
    }
    if (coolGate) await tester.runAsync(() => waitForCoolDown(name));
    final record = FlowRecord(name);
    final d = Driver(tester, record);
    try {
      if (settings == null) {
        await d.start();
        await body(d);
      } else {
        await withSettings(settings, () async {
          await d.start();
          await body(d);
        });
      }
      record.passed = true;
    } catch (error) {
      record.passed = false;
      record.error = error.toString();
      try {
        record.screenshot = await d.screenshot('$name-failed');
      } catch (e) {
        record.notes.add('screenshot failed: $e');
      }
      rethrow;
    } finally {
      await writeRecord(record);
      // Leave nothing pending for the next flow.
      try {
        await d.discard();
      } catch (_) {}
      // The app holds one model lease per process. Unmount this flow's reader
      // and wait for its worker to release the lease, or the next flow's
      // reader is refused the model.
      try {
        await tester.pumpWidget(const SizedBox());
        await tester.runAsync(
          () => ResidentWorkerClient.settleForTesting().timeout(
            const Duration(seconds: 60),
          ),
        );
      } catch (e) {
        record.notes.add('reader cleanup failed: $e');
        await writeRecord(record);
      }
    }
  }, timeout: Timeout(coolGate ? timeout + coolWaitLimit : timeout));
}

/// The prepared Kitten-TTS 2 voice the runner pushed to the external files
/// folder (FLOW_KITTEN_VOICE names it), or null when the runner had none.
Future<String?> kittenVoicePath() async {
  const name = String.fromEnvironment('FLOW_KITTEN_VOICE');
  if (name.isEmpty) return null;
  final dir = await getExternalStorageDirectory();
  final file = File('${dir?.path}/$name');
  return await file.exists() ? file.path : null;
}

/// Settings that choose [model] (and [voice], a prepared voice file or clip
/// record) for the next load, with no speaker or decoder override left over.
Map<String, Object?> chooseRelease(
  Map<String, Object?> s,
  PublishedModel model, {
  String? voice,
}) {
  final load = Map<String, Object?>.from((s['load'] as Map?) ?? {});
  load
    ..remove('speaker')
    ..remove('voice')
    ..remove('codec')
    ..remove('codec_litert')
    ..remove('codec_runtime')
    ..['model'] = model.id;
  if (model.engine == 'qwen3-tts') {
    load.remove('engine');
  } else {
    load['engine'] = model.engine;
  }
  if (voice != null) load['voice'] = voice;
  return {...s, 'load': load};
}

/// Starts the reader on [model], whose settings are already chosen: downloads
/// it into the picked model folder when it is not there, waits for the load,
/// and checks the page loaded [model]'s engine.
Future<void> openRelease(Driver d, PublishedModel model) async {
  // The flow already runs a reader on the old settings. Starting another
  // in its place would keep its state, model and all: unmount it, wait for
  // its worker to give up the model, then start one that reads the settings.
  // The old reader first settles: a preparation still running when it is
  // unmounted opens its model lease after the worker settled, and the new
  // reader's lease is then refused (IllegalStateException on Android).
  await d.waitAny(
    [
      find.text('Download model'),
      find.text('Download missing model files'),
      d.enabled('Speak'),
      find.text('Retry preparation'),
    ],
    const Duration(minutes: 10),
    what: 'the previous reader to settle',
    errorFails: false,
  );
  await d.discard();
  await d.tester.pumpWidget(const SizedBox());
  await d.tester.runAsync(
    () => ResidentWorkerClient.settleForTesting().timeout(
      const Duration(seconds: 60),
    ),
  );
  await d.start();
  final i = await d.waitAny(
    [
      find.text('Download model'),
      find.text('Download missing model files'),
      d.enabled('Speak'),
      find.text('Retry preparation'),
    ],
    const Duration(minutes: 3),
    what: 'the ${model.id} model state',
    errorFails: false,
  );
  if (i == 3) throw StateError(await preparationFailure(d, model));
  if (i < 2) {
    await d.tap(
      find.text(i == 0 ? 'Download model' : 'Download missing model files'),
    );
    d.record.notes.add('${model.id}: download started');
  }
  await d.ready(limit: const Duration(minutes: 40));
  final family = (d.tester.state(
    find.byType(ReadPage),
  ) as ReplayHandoffObservation).loadedFamilyForTesting;
  if (family != model.engine) {
    throw StateError(
      'loaded engine $family, not ${model.engine}: the settings did not '
      'choose ${model.id}',
    );
  }
}

/// Chooses [model] on the Settings page and saves, as a person switches
/// models: unlike [chooseRelease], the saved voice is left as it was.
Future<void> switchInSettings(Driver d, PublishedModel model) async {
  await d.tap(find.byTooltip('Settings'));
  final key = switch (model.id) {
    'hk-cantonese-1.7b' => 'published',
    'hk-cantonese-0.6b' => 'compact',
    final id => id,
  };
  final tile = find.byKey(Key('model_source_$key'));
  await d.waitAny([find.text('Save settings')], const Duration(seconds: 30));
  if (tile.evaluate().isEmpty) {
    await d.tester.scrollUntilVisible(
      tile,
      200,
      scrollable: find.byType(Scrollable).first,
    );
  } else {
    await d.tester.ensureVisible(tile);
  }
  await d.tap(tile);
  await d.tap(find.text('Save settings'));
  await d.ready(limit: const Duration(minutes: 40));
  final family = (d.tester.state(
    find.byType(ReadPage),
  ) as ReplayHandoffObservation).loadedFamilyForTesting;
  if (family != model.engine) {
    throw StateError('Settings chose ${model.id}, but $family loaded');
  }
}

/// What a failed preparation says, technical details included, so a red run
/// names its cause rather than only "Model preparation failed".
Future<String> preparationFailure(Driver d, PublishedModel model) async {
  List<String> texts() => find
      .byType(Text)
      .evaluate()
      .map((e) => (e.widget as Text).data)
      .whereType<String>()
      .toList();
  final before = texts().toSet();
  final details = find.text('Technical details');
  if (details.evaluate().isNotEmpty) {
    await d.tester.tap(details.first);
    await d.tester.pumpAndSettle(const Duration(milliseconds: 100));
  }
  final added = [
    ...texts().where((t) => !before.contains(t)),
    ...find
        .byType(SelectableText)
        .evaluate()
        .map((e) => (e.widget as SelectableText).data)
        .whereType<String>(),
  ];
  final shown = before.where(
    (t) => t.contains('failed') || t.contains('unavailable'),
  );
  return '${model.id} preparation failed: ${[...shown, ...added].join(' | ')}';
}

/// The text the voice field shows.
String shownVoice(Driver d) => find
    .descendant(of: find.byKey(const Key('voice')), matching: find.byType(Text))
    .evaluate()
    .map((e) => (e.widget as Text).data)
    .whereType<String>()
    .join(' / ');

/// The names the voice menu lists, read by opening the menu and closing it
/// with no choice, as a tap outside it does: the reader sees no pick at all,
/// so a clip voice it set aside stays set aside.
Future<List<String>> voiceMenuUnpicked(
  Driver d, {
  void Function()? whileOpen,
}) async {
  await d.openModelCard();
  final before = shownVoice(d);
  await d.tap(find.byKey(const Key('voice')));
  await d.pump(500);
  whileOpen?.call();
  final items = find.descendant(
    of: find.byType(Scrollable).last,
    matching: find.byType(Text),
  );
  final names = items
      .evaluate()
      .map((e) => (e.widget as Text).data)
      .whereType<String>()
      .toSet()
      .toList();
  Navigator.of(d.tester.element(items.first)).pop();
  await d.pump(500);
  if (shownVoice(d) != before) {
    throw StateError(
      'Closing the voice menu changed "$before" to "${shownVoice(d)}"',
    );
  }
  return names;
}

/// The names the voice menu lists, read by opening it and closing it on the
/// voice already shown, so the selection is unchanged.
Future<List<String>> voiceMenu(Driver d) async {
  await d.openModelCard();
  final before = shownVoice(d);
  await d.tap(find.byKey(const Key('voice')));
  await d.pump(500);
  final names = find
      .descendant(of: find.byType(Scrollable).last, matching: find.byType(Text))
      .evaluate()
      .map((e) => (e.widget as Text).data)
      .whereType<String>()
      .toSet()
      .toList();
  final current = names.where((n) => before.contains(n)).toList();
  if (current.isEmpty) {
    throw StateError('The voice menu ($names) has no "$before"');
  }
  await d.tap(find.text(current.first).last);
  await d.pump(500);
  if (shownVoice(d) != before) {
    throw StateError(
      'Closing the voice menu changed "$before" to '
      '"${shownVoice(d)}"',
    );
  }
  return names;
}

/// Reads the short line, reads it again from the saved audio, and saves it.
/// Returns the saved audio file.
Future<File> readReplaySave(Driver d, String label) async {
  await d.enterText(shortText);
  var rendered = await d.speak(label, observeReplayHandoff: true);
  if (rendered['replay_handoff_ms'] != null) {
    // A read of this text saved by an earlier run replayed, and a replay of
    // saved audio never offers Save read: render it anew.
    rendered = await d.speak(
      '$label, rendered anew',
      observeReplayHandoff: true,
      button: 'Render again',
    );
  }
  d.mustComplete(rendered);
  if (rendered['replay_handoff_ms'] != null) {
    throw StateError('$label: the first read replayed saved audio');
  }
  final again = await d.speak(
    '$label, again',
    observeReplayHandoff: true,
    limit: const Duration(minutes: 3),
  );
  if (again['ended'] != 'completed') {
    throw StateError('The replay ${again['ended']}: ${again['status']}');
  }
  requireReplayHandoff(again['replay_handoff_ms'] as int?);
  await d.tap(find.text('Save read'));
  await d.waitAny(
    [find.text('Read saved.')],
    const Duration(seconds: 30),
    what: '$label: the read to be saved',
  );
  final saved = await d.tester.runAsync(() async {
    final dir = Directory('${(await readAppSupportDirectory()).path}/reads');
    final flacs =
        dir
            .listSync(recursive: true)
            .whereType<File>()
            .where((f) => f.path.endsWith('.flac'))
            .toList()
          ..sort(
            (a, b) => b.lastModifiedSync().compareTo(a.lastModifiedSync()),
          );
    if (flacs.isEmpty) return null;
    final length = await readFlacDuration(flacs.first);
    return length == null || length.inMilliseconds <= 0 ? null : flacs.first;
  });
  if (saved == null) throw StateError('$label: no saved audio after Save read');
  d.record.notes.add(
    '$label: first audio ${rendered['first_audio_s']} s, saved ${saved.path}',
  );
  return saved;
}

/// One release of the every-engine flow: settings, download, load, voice
/// list, read, replay, save.
Future<void> everyEngineRead(Driver d, PublishedModel model) async {
  String? voice;
  if (model.requiresVoice) {
    voice = await d.tester.runAsync<String?>(kittenVoicePath);
    if (voice == null) {
      throw StateError(
        '${model.id} needs a prepared voice: run tool/device_flows.py with '
        '--kitten-voice',
      );
    }
  }
  await withSettings((s) => chooseRelease(s, model, voice: voice), () async {
    await openRelease(d, model);
    final voices = await voiceMenu(d);
    d.record.notes.add('${model.id} voices: ${voices.join(', ')}');
    final speaker = model.defaultSpeaker;
    if (speaker != null && !voices.contains(speaker)) {
      throw StateError(
        '${model.id} does not list its default speaker $speaker',
      );
    }
    if (!voices.contains('Add or manage voices…') &&
        model.engine != 'qwen3-tts') {
      throw StateError('${model.id} offers no clip voices: $voices');
    }
    await readReplaySave(d, '${model.id} short line');
  });
}

/// The folder the runner's picker helper opens, where it picks a clip named
/// ggtts-uiflows-clip.*.
const clipFolder = '/sdcard/Documents/ggtts-uiflows';

/// Imports [bytes] as a clip named [name] through the voice references page
/// and the system picker, uses it, and checks the voice field shows it.
Future<void> importClip(
  Driver d,
  String name,
  String ext,
  Uint8List bytes,
) async {
  final file = File('$clipFolder/ggtts-uiflows-clip.$ext');
  await d.tester.runAsync(() => file.writeAsBytes(bytes, flush: true));
  try {
    await d.tap(find.byKey(const Key('voice')));
    await d.pump(500);
    await d.tap(find.text('Add or manage voices…').last);
    await d.waitAny(
      [find.text('Voice cloning')],
      const Duration(seconds: 20),
      what: 'the voice references page',
    );
    // The keyboard from the last typed text shrinks the page, and clips saved
    // by earlier runs fill what is left, so the list may not have built the
    // import option at all: close the keyboard, then scroll to the option.
    FocusManager.instance.primaryFocus?.unfocus();
    await d.pump(1000);
    final importOption = find.text('Import a recording');
    await d.tester.scrollUntilVisible(
      importOption,
      200,
      scrollable: find.byType(Scrollable).last,
    );
    await d.pump(500);
    await d.tap(importOption);
    await d.waitAny(
      [find.text('Choose audio file')],
      const Duration(seconds: 20),
      what: 'the import page',
    );
    await d.tap(find.text('Choose audio file'));
    // The runner's picker helper chooses the clip in the system picker.
    final picked = await d.waitAny(
      [d.enabled('Continue'), find.textContaining('Could not')],
      const Duration(minutes: 2),
      what: 'the $ext clip to be imported',
    );
    if (picked == 1) {
      final said = find
          .textContaining('Could not')
          .evaluate()
          .map((e) => (e.widget as Text).data)
          .join(' ');
      throw StateError('The $ext clip was refused on import: $said');
    }
    await d.tap(find.text('Continue'));
    await d.waitAny(
      [find.text('Voice name')],
      const Duration(seconds: 20),
      what: 'the review step',
    );
    final field = find.ancestor(
      of: find.text('Voice name'),
      matching: find.byType(TextField),
    );
    await d.tester.enterText(field, name);
    FocusManager.instance.primaryFocus?.unfocus();
    await d.pump(500);
    // The review step is a lazy list: below the fold its widgets are not
    // built until scrolled to.
    Future<void> reach(Finder target) async {
      if (target.evaluate().isEmpty) {
        await d.tester.scrollUntilVisible(
          target,
          200,
          scrollable: find
              .descendant(
                of: find
                    .ancestor(
                      of: find.text('Voice name'),
                      matching: find.byType(ListView),
                    )
                    .first,
                matching: find.byType(Scrollable),
              )
              .first,
        );
      } else {
        await d.tester.ensureVisible(target);
      }
      await d.pump();
    }

    await reach(find.byType(CheckboxListTile));
    await d.tap(find.byType(CheckboxListTile));
    await reach(find.text('Save reference'));
    await d.tap(find.text('Save reference'));
    final row = find.ancestor(
      of: find.text(name),
      matching: find.byType(ListTile),
    );
    await d.waitAny(
      [row],
      const Duration(seconds: 30),
      what: 'the saved $name',
    );
    await d.tap(find.descendant(of: row, matching: find.text('Use')));
    final clock = Stopwatch()..start();
    while (d.shown(find.text('Saved references'))) {
      if (clock.elapsed > const Duration(minutes: 2)) {
        throw StateError('The references page stayed open after Use');
      }
      await d.tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 300)),
      );
      await d.pump();
    }
    await d.ready(limit: const Duration(minutes: 5));
    if (!shownVoice(d).contains(name)) {
      throw StateError('After Use the voice field shows "${shownVoice(d)}"');
    }
  } finally {
    await d.tester.runAsync(() async {
      if (await file.exists()) await file.delete();
    });
  }
}

Future<File> settingsFile() async =>
    File('${(await readAppSupportDirectory()).path}/options.json');

/// Runs [body] with the app's settings file changed by [edit], and puts the
/// file back as it was afterwards.
Future<void> withSettings(
  Map<String, Object?> Function(Map<String, Object?>) edit,
  Future<void> Function() body,
) async {
  final file = await settingsFile();
  final before = await file.exists() ? await file.readAsString() : null;
  final current = before == null
      ? <String, Object?>{}
      : (jsonDecode(before) as Map).cast<String, Object?>();
  await file.writeAsString(jsonEncode(edit(current)), flush: true);
  try {
    await body();
  } finally {
    if (before == null) {
      if (await file.exists()) await file.delete();
    } else {
      await file.writeAsString(before, flush: true);
    }
  }
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(_loadTexts);

  // A fresh install has no model: Download model opens the system folder
  // picker (the runner chooses the test folder in it), installs the default
  // model there, and the first read plays to the end.
  flow('fresh-install', (d) async {
    final i = await d.waitAny(
      [
        find.text('Download model'),
        find.text('Download missing model files'),
        find.text('Model ready.'),
      ],
      const Duration(minutes: 2),
      what: 'the first-run model state',
      errorFails: false,
    );
    if (i == 2) {
      throw StateError(
        'The model is already installed: this is not a fresh install (run with --fresh)',
      );
    }
    await d.tap(
      find.text(i == 0 ? 'Download model' : 'Download missing model files'),
    );
    d.record.notes.add('download started');
    final clock = Stopwatch()..start();
    await d.ready(limit: const Duration(minutes: 40));
    d.record.notes.add(
      'model ready ${clock.elapsed.inSeconds} s after Download model',
    );
    await d.enterText(shortText);
    d.mustComplete(await d.speak('short line'));
  }, timeout: const Duration(minutes: 50));

  flow('short-line', (d) async {
    await d.ready();
    await d.enterText(shortText);
    d.mustComplete(await d.speak('short line'));
  });

  // Exercises the user-facing benchmark, including the reader, audio output,
  // incremental report and device metadata. It never enters the engine directly.
  flow('ui-benchmark', (d) async {
    try {
      await d.ready();
    } catch (error) {
      if (d.shown(find.text('Technical details'))) {
        await d.tap(find.text('Technical details'));
        final details = find
            .byType(SelectableText)
            .evaluate()
            .map((e) => (e.widget as SelectableText).data)
            .whereType<String>()
            .join('; ');
        throw StateError('$error; details: $details');
      }
      rethrow;
    }
    final dir = Directory(
      '${(await readAppSupportDirectory()).path}/benchmarks',
    );
    final before = await dir.exists()
        ? dir.listSync().map((f) => f.path).toSet()
        : <String>{};
    await d.tap(find.byKey(const Key('reader_menu')));
    await d.pump(400);
    await d.tap(find.text('Benchmark current model'));
    await d.tap(find.text('3 runs'));
    await d.waitAny(
      [find.text('Benchmark report')],
      const Duration(minutes: 20),
      what: 'benchmark report',
    );
    final files = dir
        .listSync()
        .whereType<File>()
        .where((f) => f.path.endsWith('.json') && !before.contains(f.path))
        .toList();
    if (files.length != 1) {
      throw StateError(
        'Expected one new benchmark report, got ${files.length}',
      );
    }
    final report = jsonDecode(await files.single.readAsString()) as Map;
    final runs = report['runs'] as List;
    if (report['format'] != 'ggtts-app-benchmark/1' ||
        runs.length != 4 ||
        runs.any(
          (run) =>
              run['status'] != 'complete' || run['render_wall_rtf'] == null,
        ) ||
        (Platform.isAndroid && report['device'] == null)) {
      throw StateError('Benchmark report is incomplete: ${jsonEncode(report)}');
    }
    d.record.notes.add('benchmark ${jsonEncode(report)}');
    await d.tap(find.text('Close'));
  }, timeout: const Duration(minutes: 25));

  // The live-read benchmark profile (#1017), opt-in: the app's own run of
  // assets/benchmark/live-read-1.json, its report kept in the notes and its
  // details view kept as screenshots, a page at a time.
  flow('live-benchmark', (d) async {
    await d.ready();
    final dir = Directory(
      '${(await readAppSupportDirectory()).path}/benchmarks',
    );
    final before = await dir.exists()
        ? dir.listSync().map((f) => f.path).toSet()
        : <String>{};
    await d.tap(find.byKey(const Key('reader_menu')));
    await d.pump(400);
    await d.tap(find.text('Benchmark current model'));
    await d.tap(find.text('Live-read profile'));
    await d.waitAny(
      [find.byKey(const ValueKey('live-benchmark-details'))],
      const Duration(minutes: 75),
      what: 'live benchmark details',
    );
    final files = dir
        .listSync()
        .whereType<File>()
        .where(
          (f) =>
              f.path.contains('/live-') &&
              f.path.endsWith('.json') &&
              !before.contains(f.path),
        )
        .toList();
    if (files.length != 1) {
      throw StateError(
        'Expected one new live benchmark report, got ${files.length}',
      );
    }
    final report = jsonDecode(await files.single.readAsString()) as Map;
    d.record.notes.add('live ${jsonEncode(report)}');
    final details = find.byKey(const ValueKey('live-benchmark-details'));
    final scroll = find.descendant(
      of: details,
      matching: find.byType(Scrollable),
    );
    for (var page = 1; page <= 8; page++) {
      d.record.screenshots.add(await d.screenshot('live-details-$page'));
      final position = d.tester.state<ScrollableState>(scroll.first).position;
      if (position.pixels >= position.maxScrollExtent) break;
      position.jumpTo(
        (position.pixels + position.viewportDimension * 0.9).clamp(
          0,
          position.maxScrollExtent,
        ),
      );
      await d.pump(300);
    }
    final reads = report['reads'] as List;
    if (report['format'] != 'ggtts-live-benchmark/1' ||
        reads.length != 24 ||
        reads.any((r) => (r as Map)['completed'] != true) ||
        reads.any((r) => (r as Map)['timing_trace_status'] != 'captured')) {
      throw StateError('Live benchmark incomplete: ${jsonEncode(report)}');
    }
    await d.tap(find.byTooltip('Close'));
  }, timeout: const Duration(minutes: 80));

  // v1.0.0's stopped release: this passage gave a chunk past the default
  // LiteRT decoder's largest signature on a Galaxy Tab S9 and the read failed.
  flow('story-154', (d) async {
    await d.ready();
    await d.enterText(storyStart);
    d.mustComplete(
      await d.speak('story start', limit: const Duration(minutes: 8)),
    );
  });

  flow(
    'story-46s',
    (d) async {
      await d.ready();
      if (compareAdaptive || compareBaseline) {
        d.record.notes.add(
          'comparison adaptive=$compareAdaptive ceiling=$compareCeiling wait=$compareWait scheduler=$compareScheduler',
        );
      }
      await d.enterText(storyText);
      d.mustComplete(
        await d.speak('whole story', limit: const Duration(minutes: 12)),
      );
    },
    settings: compareAdaptive || compareBaseline
        ? (s) {
            final render =
                Map<String, Object?>.from((s['render'] as Map?) ?? {})
                  ..remove('first_chunk_ceiling')
                  ..['split_at_sentence_end'] = true
                  ..['stream_unit'] = 'chunk';
            if (compareScheduler.isNotEmpty) {
              render['scheduler'] = compareScheduler;
            }
            if (compareAdaptive) render['first_chunk_ceiling'] = 12;
            if (compareCeiling > 0) render['chunk_ceiling'] = compareCeiling;
            final output =
                Map<String, Object?>.from((s['output'] as Map?) ?? {})
                  ..remove('playback_prebuffer_ms')
                  ..remove('adaptive_buffer_ms');
            if (compareAdaptive) output['adaptive_buffer_ms'] = compareWait;
            return {...s, 'render': render, 'output': output};
          }
        : null,
  );

  flow(
    'story-adaptive',
    (d) async {
      await d.ready();
      await d.enterText(storyText);
      final read = await d.speak(
        'whole adaptive story (10 s)',
        limit: const Duration(minutes: 12),
        observeAdaptiveRtf: true,
      );
      d.mustComplete(read);
      if (read['adaptive_rtf_during_read'] == null) {
        throw StateError(
          'Adaptive story completed without a recent generation RTF',
        );
      }
      d.record.screenshots.add(await d.screenshot('adaptive-story-completed'));
    },
    settings: (s) {
      final render = Map<String, Object?>.from((s['render'] as Map?) ?? {})
        ..['scheduler'] = 'auto'
        ..['stream_unit'] = 'chunk'
        ..['first_chunk_ceiling'] = 12
        ..['split_at_sentence_end'] = true;
      final output = Map<String, Object?>.from((s['output'] as Map?) ?? {})
        ..remove('playback_prebuffer_ms')
        ..['adaptive_buffer_ms'] = 10000;
      return {...s, 'render': render, 'output': output};
    },
  );

  // Chunks of about 20 s each: a chunk ceiling well past the default 45
  // characters makes every chunk longer than the 192-frame (16 s) signature,
  // rather than leaving it to a slow draw.
  flow(
    'long-chunks',
    (d) async {
      await d.ready();
      await d.enterText(longText);
      final read = await d.speak(
        'long chunks (ceiling $longCeiling)',
        limit: const Duration(minutes: 15),
      );
      d.mustComplete(read);
      final audio = RegExp(r'for ([0-9.]+) s of audio')
          .firstMatch('${read['rtf_line']}');
      d.record.notes.add('audio ${audio?.group(1)} s');
    },
    timeout: const Duration(minutes: 25),
    settings: (s) {
      final render = Map<String, Object?>.from(
        (s['render'] as Map?)?.cast<String, Object?>() ?? {},
      )..['chunk_ceiling'] = longCeiling;
      return {...s, 'render': render};
    },
  );

  // Every text of the clip-size fixture, three at each size from 15 to 240
  // characters, in a shuffled order, at the app's default settings. Each
  // read's RTF and first audio go into the report under its label ("size 60
  // hk-060-b"); tool/device_flows.py holds each size's median under its RTF
  // bar and measures the silence after first audio, and the release gate
  // checks both again.
  flow(
    'size-ladder',
    (d) async {
      await d.ready();
      final sizes = calibrationSizes.split(',');
      for (final rung in sizeLadder) {
        if (calibrationSizes.isNotEmpty && !sizes.contains('${rung.size}')) {
          continue;
        }
        await d.enterText(rung.text);
        final read = await d.speak(
          rung.label,
          limit: const Duration(minutes: 12),
        );
        d.mustComplete(read);
        if ('${read['timing_line']}'.contains('replayed')) {
          throw StateError(
            '${rung.label} replayed saved audio: ${read['timing_line']}',
          );
        }
        d.record.notes.add(
          '${rung.label}: ${read['rtf_line']}, '
          'first audio ${read['first_audio_s']} s',
        );
        await d.discard();
      }
    },
    timeout: const Duration(minutes: 75),
    settings: calibrationRender.isEmpty
        ? null
        : (s) {
            final render = Map<String, Object?>.from(
              (s['render'] as Map?) ?? {},
            );
            render['live_plan'] = calibrationRender == 'on';
            return {...s, 'render': render};
          },
  );

  // A finished read spoken again plays its saved audio: no load, no render,
  // first audio under 1 s. Render again renders it anew.
  flow('replay', (d) async {
    await d.ready();
    await d.enterText(storyStart);
    final rendered = await d.speak(
      'story start, rendered',
      observeReplayHandoff: true,
      limit: const Duration(minutes: 8),
    );
    d.mustComplete(rendered);
    if (rendered['replay_handoff_ms'] != null) {
      throw StateError('The first read replayed: ${rendered['timing_line']}');
    }
    final again = await d.speak(
      'story start, spoken again',
      observeReplayHandoff: true,
      limit: const Duration(minutes: 3),
    );
    if (again['ended'] != 'completed') {
      throw StateError('The replay ${again['ended']}: ${again['status']}');
    }
    final first = requireReplayHandoff(again['replay_handoff_ms'] as int?);
    d.record.notes.add(
      'rendered first audio ${rendered['first_audio_s']} s, '
      'replayed first audio ${first.inMilliseconds} ms',
    );
    final forced = await d.speak(
      'story start, render again',
      observeReplayHandoff: true,
      button: 'Render again',
      limit: const Duration(minutes: 8),
    );
    d.mustComplete(forced);
    if (forced['replay_handoff_ms'] != null) {
      throw StateError('Render again replayed: ${forced['timing_line']}');
    }
  }, timeout: const Duration(minutes: 25));

  // Every release in the engine's own model catalog, one after another: chosen
  // in the settings, downloaded into the picker-chosen model folder when it is
  // not there yet, loaded from it, read, read again from the saved audio, and
  // saved (#1259). The list comes from the catalog, so a new engine or release
  // is covered without editing this flow. A release that needs a prepared voice
  // (Kitten-TTS 2) reads with the one the runner pushed (--kitten-voice).
  flow('every-engine', (d) async {
    final models = await d.tester.runAsync(loadPublishedModels) ?? const [];
    if (models.isEmpty) throw StateError('The model catalog is empty');
    final engines = models.map((m) => m.engine).toSet();
    d.record.notes.add(
      'catalog: ${models.map((m) => '${m.id} (${m.engine})').join(', ')}',
    );
    final failures = <String>[];
    for (final model in models) {
      final label = '${model.id} (${model.engine})';
      try {
        await everyEngineRead(d, model);
        d.record.notes.add('$label: read, replayed and saved');
      } catch (error) {
        failures.add('$label: $error');
        d.record.notes.add('$label FAILED: $error');
        try {
          d.record.notes.add(
            'screenshot ${await d.screenshot('every-engine-${model.id}')}',
          );
        } catch (_) {}
      }
    }
    d.record.notes.add('engines: ${engines.join(', ')}');
    if (failures.isNotEmpty) {
      throw StateError(
        '${failures.length} of ${models.length} releases failed: '
        '${failures.join('; ')}',
      );
    }
  }, timeout: const Duration(minutes: 240));

  // A clip imported as WAV and as FLAC through the voice references page and
  // the system picker, used, and read with (#1257, #1259). The clip is the
  // flow's own read with the first clip engine's default voice, so no outside
  // recording is needed. The FLAC states unknown frame sizes, which Android's
  // MediaPlayer refuses: the import must still succeed.
  flow('clip-import', (d) async {
    final models = await d.tester.runAsync(loadPublishedModels) ?? const [];
    final model = models.firstWhere(
      (m) => m.engine != 'qwen3-tts' && !m.requiresVoice,
      orElse: () => throw StateError('The catalog has no clip engine'),
    );
    // Clips this flow saved on earlier runs would pile up in the voice list
    // and push its rows and the import option off the page: start without.
    await d.tester.runAsync(() async {
      final store = await VoiceStore.open();
      for (final old in await store.list()) {
        if (old.name.startsWith('Flow clip ')) await store.remove(old);
      }
    });
    await withSettings((s) => chooseRelease(s, model), () async {
      await openRelease(d, model);
      final saved = await readReplaySave(d, '${model.id} clip source');
      final flac = await d.tester.runAsync(() => saved.readAsBytes());
      final source = savedFlacPcm(flac!);
      final clips = {
        'wav': wavOf(source.rate, source.pcm),
        'flac': variableBlockFlac(source.rate, source.pcm),
      };
      final imported = <String>[];
      for (final MapEntry(key: ext, value: bytes) in clips.entries) {
        final name = 'Flow clip $ext ${DateTime.now().millisecondsSinceEpoch}';
        imported.add(name);
        await importClip(d, name, ext, bytes);
        d.mustComplete(await d.speak('$ext clip short line'));
        d.record.notes.add('$ext clip: imported as "$name" and read');
      }
      // A prepared clip voice belongs to its own engine. Switch to Qwen3-TTS
      // through Settings with the clip still chosen, as a person would: the
      // prepared voice is set aside and the page says why, and back on [model]
      // the clip is chosen again. The saved clips themselves are not tied to
      // an engine: a model that declares references lists them, and choosing
      // one prepares it for that model (#1314), so Qwen3-TTS offers both.
      final clipVoice = shownVoice(d);
      final qwen = models.firstWhere(
        (m) => m.id == 'hk-cantonese-0.6b',
        orElse: () => models.firstWhere(
          (m) => m.engine == 'qwen3-tts' && !m.requiresVoice,
          orElse: () => throw StateError('The catalog has no Qwen3-TTS'),
        ),
      );
      await switchInSettings(d, qwen);
      // Read the list without choosing: a choice here, even of the voice
      // already shown, would drop the clip voice for good.
      final disabled = <String>[];
      var clipItems = 0;
      final qwenVoices = await voiceMenuUnpicked(
        d,
        whileOpen: () {
          for (final item in d.tester.widgetList<DropdownMenuItem<String>>(
            find.byWidgetPredicate(
              (w) =>
                  w is DropdownMenuItem<String> &&
                  w.key is ValueKey<String> &&
                  (w.key! as ValueKey<String>).value.startsWith('clip_voice_'),
            ),
          )) {
            clipItems++;
            if (!item.enabled) disabled.add('${item.key}');
          }
        },
      );
      d.record.notes.add(
        'after switching to ${qwen.id}: ${qwenVoices.join(', ')}',
      );
      final missing = imported.where((n) => !qwenVoices.contains(n)).toList();
      if (missing.isNotEmpty) {
        throw StateError(
          '${qwen.id} does not list the saved clip voices ${missing.join(', ')}',
        );
      }
      // The check below must have seen the clip items, or it proves nothing.
      if (clipItems < imported.length) {
        throw StateError(
          '${qwen.id}\'s voice menu showed $clipItems clip voice items, '
          'fewer than the ${imported.length} imported',
        );
      }
      if (disabled.isNotEmpty) {
        throw StateError(
          '${qwen.id} lists clip voices it will not let you choose: ${disabled.join(', ')}',
        );
      }
      if (shownVoice(d).contains(clipVoice)) {
        throw StateError('${qwen.id} kept the clip voice "$clipVoice" chosen');
      }
      if (find
          .textContaining('so this model reads with its default voice')
          .evaluate()
          .isEmpty) {
        throw StateError(
          'Switching to ${qwen.id} did not say the clip voice was set aside',
        );
      }
      await switchInSettings(d, model);
      if (!shownVoice(d).contains(clipVoice)) {
        throw StateError(
          'Back on ${model.id} the voice is "${shownVoice(d)}", not "$clipVoice"',
        );
      }
      d.record.notes.add('back on ${model.id}: "$clipVoice" chosen again');
    });
  }, timeout: const Duration(minutes: 60));

  // Moves inside a live read (#1396): back, a move while paused, many moves
  // while playing, forward to the newest frame, and into the last 50 ms once
  // generation has ended. The read must still end on its own.
  flow('live-move', (d) async {
    await d.ready();
    await d.enterText(storyText);
    final page = d.tester.state(find.byType(ReadPage)) as LiveReadMoves;
    final moves = <Map<String, Object?>>[];
    LiveMove? last;
    final clock = Stopwatch()..start();
    Future<LiveMove?> move(String what, int target) async {
      final moved = await d.tester.runAsync(() => page.moveLiveRead(target));
      final before = moved == null
          ? null
          : last == null
          ? moved.outputFrames
          : last!.sample + (moved.outputFrames - last!.outputFrames);
      moves.add({
        'what': what,
        'at_s': clock.elapsedMilliseconds / 1000,
        'target': target,
        'before': before,
        'after': moved?.sample,
        'output_frames': moved?.outputFrames,
        'generated': moved?.generated,
        'generation_ended': moved?.generationEnded,
      });
      if (moved != null) last = moved;
      return moved;
    }

    Future<void> wait(int ms) => d.tester.runAsync(
      () => Future<void>.delayed(Duration(milliseconds: ms)),
    );
    Future<void> togglePause(String tooltip) async {
      var control = find.byTooltip(tooltip);
      if (!d.shown(control)) control = find.text(tooltip);
      if (!d.shown(control)) {
        throw StateError('No "$tooltip" control during the read');
      }
      await d.tap(control.first);
    }

    const rate = 24000;
    const block = 4096;
    var flushes = 0;
    Map<String, Object?>? read;
    try {
      read = await d.speak(
        'live move',
        whilePlaying: () async {
          await wait(3000);
          if (await move('back to 1 s', rate) == null) {
            throw StateError('The live read refused its first move');
          }
          flushes++;
          await wait(1500);
          await togglePause('Pause');
          await wait(1000);
          if (await move('while paused, to 2 s', 2 * rate) == null) {
            throw StateError('A move while paused was refused');
          }
          flushes++;
          await wait(1000);
          await togglePause('Resume');
          await wait(2000);
          for (var i = 0; i < 20; i++) {
            if (await move('repeat ${i + 1}', last!.sample + rate ~/ 4) !=
                null) {
              flushes++;
            }
            await wait(300);
          }
          // Forward past the newest frame while generation runs: it must
          // land on a whole frame, at or before what was generated.
          final forward = await move('forward past the newest frame', 1 << 40);
          if (forward == null) throw StateError('The forward move was refused');
          flushes++;
          if (!forward.generationEnded &&
              (forward.sample % block != 0 ||
                  forward.sample > forward.generated)) {
            throw StateError(
              'Forward landed at ${forward.sample}, not the newest whole '
              'frame of ${forward.generated} generated',
            );
          }
          // Then back a little, and keep playing (moving each 3 s to where it
          // plays) until generation ends.
          var now = await move(
            'back 5 s',
            forward.sample - 5 * rate < 0 ? 0 : forward.sample - 5 * rate,
          );
          flushes++;
          final waitEnd = Stopwatch()..start();
          while (now == null || !now.generationEnded) {
            if (waitEnd.elapsed > const Duration(minutes: 5)) {
              throw StateError('Generation did not end within 5 minutes');
            }
            await wait(3000);
            now = await move(
              'following, waiting for the end',
              (last?.sample ?? 0) + 3 * rate,
            );
            flushes++;
          }
          final end = now.generated;
          final tail = await move('into the last 50 ms', end - rate ~/ 20);
          if (tail == null) throw StateError('The move to the end was refused');
          flushes++;
        },
      );
    } finally {
      d.record.notes.add('live-move flushes while playing: $flushes');
      d.record.notes.add('live-move moves: ${jsonEncode(moves)}');
      if (read != null) {
        d.record.notes.add(
          'live-move read ended: ${read['ended']} after '
          '${clock.elapsedMilliseconds / 1000} s',
        );
      }
    }
    d.mustComplete(read);
  });

  // Once generation has ended, a move to the exact end with nothing left to
  // play, then in a second read a move with 300 samples left (#1397 AC9).
  // An Android track waits for its start threshold after a move, so the end
  // is padded with silence; each read must complete with its audio kept.
  flow('live-move-end', (d) async {
    await d.ready();
    await d.enterText(storyText);
    final page = d.tester.state(find.byType(ReadPage)) as LiveReadMoves;
    const rate = 24000;
    Future<void> wait(int ms) => d.tester.runAsync(
      () => Future<void>.delayed(Duration(milliseconds: ms)),
    );
    final notes = <String>[];
    try {
      for (final left in [0, 300]) {
        LiveMove? last;
        final read = await d.speak(
          'live move end $left',
          whilePlaying: () async {
            // Follow where it plays, a move every 3 s, until generation ends.
            final waitEnd = Stopwatch()..start();
            while (last == null || !last!.generationEnded) {
              if (waitEnd.elapsed > const Duration(minutes: 5)) {
                throw StateError('Generation did not end within 5 minutes');
              }
              await wait(3000);
              final now = await d.tester.runAsync(
                () => page.moveLiveRead((last?.sample ?? 0) + 3 * rate),
              );
              if (now != null) last = now;
            }
            final end = last!.generated;
            final moved = await d.tester.runAsync(
              () => page.moveLiveRead(end - left),
            );
            if (moved == null) {
              throw StateError('The move to $left before the end was refused');
            }
            notes.add(
              '$left left: moved to ${moved.sample} of $end, output frame '
              '${moved.outputFrames}',
            );
          },
        );
        notes.add('$left left: ${read['ended']}, ${read['status']}');
        d.mustComplete(read);
        if ('${read['status']}'.contains('stopped before the end')) {
          throw StateError('The read lost its end: ${read['status']}');
        }
        await d.discard();
      }
    } finally {
      d.record.notes.add('live-move-end: ${notes.join('; ')}');
    }
  });

  // The live read's own Back, Forward and slider (#1397), pressed and dragged
  // as a listener would, with the time shown checked after each. Then a book
  // chapter with default settings (chunk mode, no adaptive buffer), where the
  // highlighted sentence must go back with Back and on with Forward.
  flow('live-controls', (d) async {
    await d.ready();
    await d.enterText(storyText);
    final row = find.byKey(const Key('compact_player'));
    Finder inRow(String key) =>
        find.descendant(of: row, matching: find.byKey(Key(key)));
    bool on(String key) =>
        d.shown(inRow(key)) &&
        d.tester.widget<IconButton>(inRow(key)).onPressed != null;
    String time() => d.shown(inRow('player_time'))
        ? d.tester.widget<Text>(inRow('player_time')).data ?? ''
        : '';
    // The time reads "shown / ready", each m:ss.
    final clockPattern = RegExp(r'^(\d+):(\d\d) / (\d+):(\d\d)$');
    (int, int)? clock() {
      final m = clockPattern.firstMatch(time().trim());
      if (m == null) return null;
      return (
        int.parse(m[1]!) * 60 + int.parse(m[2]!),
        int.parse(m[3]!) * 60 + int.parse(m[4]!),
      );
    }

    final steps = <String>[];
    Future<void> until(
      bool Function() ok,
      String what, {
      int seconds = 20,
    }) async {
      final wait = Stopwatch()..start();
      while (!ok()) {
        if (wait.elapsed > Duration(seconds: seconds)) {
          throw StateError('$what: not within $seconds s (time ${time()})');
        }
        await d.pump(200);
      }
    }

    try {
      final read = await d.speak(
        'live controls',
        whilePlaying: () async {
          await d.tap(find.byKey(const Key('player_collapse')));
          await until(
            () => on('player_forward') && clock() != null,
            'Back and Forward turning on during the read',
            seconds: 30,
          );
          steps.add('on: ${time()}');
          await until(() => clock()!.$1 >= 12, '12 s played', seconds: 60);
          // Back 10 s.
          final (before, _) = clock()!;
          await d.tap(inRow('player_back'));
          await until(
            () => clock()!.$1 <= before - 8,
            'Back moving the time shown back about 10 s',
          );
          steps.add('back from ${before}s: ${time()}');
          // Forward 10 s, once 10 s is ready ahead. It must land within
          // about 2 s of the target in 3 s, which playback alone cannot.
          await until(
            () => clock()!.$2 >= clock()!.$1 + 12,
            '10 s ready ahead of the time shown',
            seconds: 60,
          );
          final (from, _) = clock()!;
          final want = from + 10;
          await d.tap(inRow('player_forward'));
          await until(
            () => (clock()!.$1 - want).abs() <= 2,
            'Forward moving the time shown to about ${want}s',
            seconds: 3,
          );
          steps.add('forward from ${from}s: ${time()}');
          // A real drag on the slider, from three quarters of its width to
          // near its start, released where the thumb shows: well back from
          // where it plays, which is past 12 s.
          final slider = inRow('player_position');
          final box = d.tester.getRect(slider);
          final dragFrom = clock()!.$1;
          final gesture = await d.tester.startGesture(
            Offset(box.left + box.width * 0.75, box.center.dy),
          );
          await d.pump(100);
          for (var i = 1; i <= 10; i++) {
            await gesture.moveTo(
              Offset(box.left + box.width * (0.75 - 0.07 * i), box.center.dy),
            );
            await d.pump(50);
          }
          final held = clock()!.$1;
          await gesture.up();
          // The drag goes far enough that playback could not get there by
          // itself, and lands where its thumb showed within 3 s.
          if ((held - dragFrom).abs() < 5) {
            throw StateError(
              'The drag went to ${held}s, under 5 s from ${dragFrom}s',
            );
          }
          await until(
            () => (clock()!.$1 - held).abs() <= 2,
            'the drag landing where its thumb showed (${held}s)',
            seconds: 3,
          );
          steps.add('drag released at ${held}s: ${time()}');
          await d.tap(find.byKey(const Key('player_expand')));
        },
      );
      d.mustComplete(read);

      // The book part: the runner pushes the two-chapter story EPUB and
      // answers the picker.
      await d.tap(find.byTooltip('Open EPUB'));
      await d.waitAny(
        [find.byKey(const Key('chapter'))],
        const Duration(minutes: 2),
        what: 'the opened book',
      );
      final active = find.byKey(const Key('active_spoken_text'));
      String? sentence() {
        if (!d.shown(active)) return null;
        final span = d.tester.widget<SelectableText>(active.first).textSpan;
        final parts = span?.children;
        if (parts == null || parts.length < 2) return null;
        return (parts[1] as TextSpan).text;
      }

      // The sentences in the order the highlight reached them.
      final heard = <String>[];
      void note() {
        final now = sentence();
        if (now != null && now.trim().isNotEmpty && !heard.contains(now)) {
          heard.add(now);
        }
      }

      Future<void> following(bool Function() ok, String what) async {
        final wait = Stopwatch()..start();
        while (!ok()) {
          if (wait.elapsed > const Duration(seconds: 20)) {
            throw StateError(
              '$what: not within 20 s (time ${time()}, highlight '
              '"${sentence()}", heard ${heard.length} sentences)',
            );
          }
          note();
          await d.pump(200);
        }
      }

      final book = await d.speak(
        'live controls book',
        whilePlaying: () async {
          await d.tap(find.byKey(const Key('player_collapse')));
          await following(
            () => sentence() != null && on('player_back') && clock() != null,
            'the highlight and Back during the chapter',
          );
          steps.add('book on: ${time()} "${sentence()}"');
          await following(
            () => clock()!.$1 >= 12 && heard.length >= 3,
            '12 s and three sentences played',
          );
          final at = heard.indexOf(sentence()!);
          await d.tap(inRow('player_back'));
          await following(() {
            final now = sentence();
            return now != null &&
                heard.contains(now) &&
                heard.indexOf(now) < at;
          }, 'Back moving the highlight to an earlier sentence');
          final back = heard.indexOf(sentence()!);
          steps.add('book back: ${time()} sentence ${at + 1} -> ${back + 1}');
          await d.tap(inRow('player_forward'));
          await following(() {
            final now = sentence();
            return now != null &&
                heard.indexOf(now) != back &&
                (heard.indexOf(now) > back || !heard.contains(now));
          }, 'Forward moving the highlight on');
          steps.add('book forward: ${time()} "${sentence()}"');
          await d.tap(find.byKey(const Key('player_expand')));
          await d.tap(find.text('Stop'));
        },
      );
      if (book['ended'] != 'stopped') {
        throw StateError('The chapter read ended ${book['ended']}');
      }
    } finally {
      d.record.notes.add('live-controls: ${steps.join('; ')}');
      final expand = find.byKey(const Key('player_expand'));
      if (d.shown(expand)) await d.tap(expand);
    }
  });

  // A read with no move plays to its end and is saved (#1396).
  flow('plain-read-save', (d) async {
    await d.ready();
    await d.enterText(storyText);
    final read = await d.speak('plain read', limit: const Duration(minutes: 8));
    d.mustComplete(read);
    await d.tap(find.text('Save read'));
    await d.waitAny(
      [find.text('Read saved.')],
      const Duration(seconds: 30),
      what: 'the plain read to be saved',
    );
    d.record.notes.add('plain read: completed and saved');
  });

  // Moves the live read to where it plays, every 3 s, until generation has
  // ended; returns the last move.
  Future<LiveMove> followToGenerationEnd(
    Driver d,
    LiveReadMoves page,
    List<Map<String, Object?>> moves,
  ) async {
    LiveMove? now;
    var at = 0;
    final waitEnd = Stopwatch()..start();
    while (now == null || !now.generationEnded) {
      if (waitEnd.elapsed > const Duration(minutes: 5)) {
        throw StateError('Generation did not end within 5 minutes');
      }
      await d.tester.runAsync(
        () => Future<void>.delayed(const Duration(seconds: 3)),
      );
      final moved = await d.tester.runAsync(
        () => page.moveLiveRead(at + 3 * 24000),
      );
      if (moved != null) {
        now = moved;
        at = moved.sample;
      }
      moves.add({
        'target': at,
        'after': moved?.sample,
        'ended': moved?.generationEnded,
      });
    }
    return now;
  }

  Future<void> tapControl(Driver d, String tooltip) async {
    var control = find.byTooltip(tooltip);
    if (!d.shown(control)) control = find.text(tooltip);
    if (!d.shown(control)) {
      throw StateError('No "$tooltip" control during the read');
    }
    await d.tap(control.first);
  }

  // Stop in the last seconds of a read that has had moves ends it as
  // stopped, not failed (#1396).
  flow('live-stop-at-end', (d) async {
    await d.ready();
    await d.enterText(storyText);
    final page = d.tester.state(find.byType(ReadPage)) as LiveReadMoves;
    final moves = <Map<String, Object?>>[];
    Map<String, Object?>? read;
    try {
      read = await d.speak(
        'stop at the end',
        whilePlaying: () async {
          final end = await followToGenerationEnd(d, page, moves);
          final tail = await d.tester.runAsync(
            () => page.moveLiveRead(end.generated - 3 * 24000),
          );
          if (tail == null) throw StateError('The move to the end was refused');
          moves.add({
            'target': end.generated - 3 * 24000,
            'after': tail.sample,
          });
          await d.tester.runAsync(
            () => Future<void>.delayed(const Duration(seconds: 1)),
          );
          await tapControl(d, 'Stop');
        },
      );
    } finally {
      d.record.notes.add('stop at the end moves: ${jsonEncode(moves)}');
      if (read != null) {
        d.record.notes.add(
          'stop at the end: ${read['ended']}: ${read['status']} '
          '${read['error'] ?? ''}',
        );
      }
    }
    if (read['ended'] != 'stopped') {
      throw StateError(
        'Stop in the last audio ended the read ${read['ended']}: '
        '${read['status']} ${read['error'] ?? ''}',
      );
    }
  });

  // Leaving the app (Home, then back) after a move: the read ends early,
  // stopped or with the app's "left the screen" notice, never completed and
  // never otherwise failed (#1396, #1397). How soon it ends depends on the
  // engine's next piece, which the engine log times.
  flow('live-leave-app', (d) async {
    await d.ready();
    await d.enterText(storyText);
    final page = d.tester.state(find.byType(ReadPage)) as LiveReadMoves;
    final clock = Stopwatch()..start();
    Map<String, Object?>? read;
    double? returned;
    try {
      read = await d.speak(
        'leave the app after a move',
        limit: const Duration(minutes: 6),
        whilePlaying: () async {
          await d.tester.runAsync(
            () => Future<void>.delayed(const Duration(seconds: 3)),
          );
          final moved = await d.tester.runAsync(() => page.moveLiveRead(24000));
          if (moved == null) throw StateError('The move was refused');
          await d.tester.runAsync(() => leaveAppFor(8));
          returned = clock.elapsedMilliseconds / 1000;
        },
      );
    } finally {
      if (read != null) {
        d.record.notes.add(
          'leave the app: back at $returned s; read ${read['ended']} at '
          '${clock.elapsedMilliseconds / 1000} s: ${read['status']} '
          '${read['error'] ?? ''}',
        );
      }
    }
    // Leaving the screen interrupts the output, so the read must end early:
    // stopped, or with the app's left-the-screen notice. A read that
    // completed played on, or generated the rest for nobody. The host also
    // checks the engine made fewer pieces than planned (#1397).
    final leftScreen = '${read['error']}'.contains('left the screen');
    if (read['ended'] == 'completed' ||
        (read['ended'] == 'failed' && !leftScreen)) {
      throw StateError(
        'Leaving the app ended the read ${read['ended']}: ${read['status']} '
        '${read['error'] ?? ''}',
      );
    }
  }, timeout: const Duration(minutes: 10));

  // A pause of 60 s while the read still generates, then a resume: the read
  // completes.
  flow('pause-while-generating', (d) async {
    await d.ready();
    await d.enterText(storyText);
    Map<String, Object?>? read;
    try {
      read = await d.speak(
        'pause 60 s while generating',
        limit: const Duration(minutes: 8),
        whilePlaying: () async {
          await d.tester.runAsync(
            () => Future<void>.delayed(const Duration(seconds: 2)),
          );
          await tapControl(d, 'Pause');
          await d.tester.runAsync(
            () => Future<void>.delayed(const Duration(seconds: 60)),
          );
          await tapControl(d, 'Resume');
        },
      );
    } finally {
      if (read != null) {
        d.record.notes.add(
          'pause 60 s: ${read['ended']}: ${read['status']} '
          '${read['error'] ?? ''}',
        );
      }
    }
    d.mustComplete(read);
  }, timeout: const Duration(minutes: 12));

  // Screenshots of the collapsed play area for the compact player's layout
  // criterion: the unfolded screen as it is and a 360 dp view of it, each at
  // text scales 1.0 and 1.3, idle and during a read. The view size and text
  // scale are the test binding's, so no phone setting changes. Records the
  // smallest row button and the text block's share of the view.
  flow('compact-player-shots', (d) async {
    await d.ready();
    await d.enterText(storyText);
    final view = d.tester.view;
    final dispatcher = d.tester.platformDispatcher;
    final fullSize = view.physicalSize;
    if (!d.shown(find.byKey(const Key('player_expand')))) {
      final collapse = find.byKey(const Key('player_collapse'));
      if (!d.shown(collapse)) {
        throw StateError('No collapse control on the play area');
      }
      await d.tap(collapse);
      await d.waitAny(
        [find.byKey(const Key('player_expand'))],
        const Duration(seconds: 10),
        what: 'the collapsed row',
      );
    }
    Future<void> closeKeyboard() async {
      FocusManager.instance.primaryFocus?.unfocus();
      final wait = Stopwatch()..start();
      while (view.viewInsets.bottom > 0 &&
          wait.elapsed < const Duration(seconds: 5)) {
        await d.pump(200);
      }
      await d.pump(300);
    }

    Future<void> shoot(String name) async {
      await d.pump(500);
      final overflow = d.tester.takeException();
      final logical = view.physicalSize / view.devicePixelRatio;
      final buttons = find.descendant(
        of: find.byKey(const Key('compact_player')),
        matching: find.byType(IconButton),
      );
      var smallest = double.infinity;
      for (final e in buttons.evaluate()) {
        final size = (e.renderObject as RenderBox).size;
        smallest = [
          smallest,
          size.width,
          size.height,
        ].reduce((a, b) => a < b ? a : b);
      }
      final field = find.byType(TextField);
      final textShare = d.shown(field)
          ? d.tester.getSize(field.first).height / logical.height
          : null;
      d.record.screenshots.add(await d.screenshot(name));
      d.record.notes.add(
        'shot $name: view ${logical.width.round()}x${logical.height.round()} dp, '
        'smallest row button ${smallest.isFinite ? smallest.toStringAsFixed(1) : 'none'} dp, '
        'text block ${textShare == null ? 'not shown' : '${(textShare * 100).toStringAsFixed(1)}%'} of the view, '
        'overflow ${overflow ?? 'none'}',
      );
    }

    Future<void> sizes(String phase) async {
      for (final narrow in [false, true]) {
        view.physicalSize = narrow
            ? Size(360 * view.devicePixelRatio, fullSize.height)
            : fullSize;
        for (final scale in [1.0, 1.3]) {
          dispatcher.textScaleFactorTestValue = scale;
          await shoot(
            'compact-$phase-${narrow ? '360dp' : 'unfolded'}-x$scale',
          );
        }
      }
      view.resetPhysicalSize();
      dispatcher.clearTextScaleFactorTestValue();
      await d.pump();
    }

    try {
      await closeKeyboard();
      await sizes('idle');
      // Speak is on the full play area: expand, start, then collapse.
      await d.tap(find.byKey(const Key('player_expand')));
      final read = await d.speak(
        'compact shots',
        whilePlaying: () async {
          await d.tap(find.byKey(const Key('player_collapse')));
          await closeKeyboard();
          await sizes('reading');
          // The end of a read is read off the full play area.
          await d.tap(find.byKey(const Key('player_expand')));
        },
      );
      d.mustComplete(read);
    } finally {
      view.resetPhysicalSize();
      dispatcher.clearTextScaleFactorTestValue();
      await d.pump();
      final expand = find.byKey(const Key('player_expand'));
      if (d.shown(expand)) await d.tap(expand);
    }
  });

  flow('stop-and-speak-again', (d) async {
    await d.ready();
    await d.enterText(storyText);
    final stopped = await d.speak(
      'stopped story',
      whilePlaying: () async {
        for (var i = 0; i < 15; i++) {
          await d.pump();
        }
        await d.tap(find.text('Stop'));
      },
    );
    if (stopped['ended'] != 'stopped') {
      throw StateError(
        'Stop did not stop the read: ended ${stopped['ended']}, ${stopped['status']}',
      );
    }
    final rtf = '${stopped['rtf_line']}';
    if (!rtf.contains('so far')) {
      throw StateError('The stopped read\'s RTF line is not partial: $rtf');
    }
    await d.waitAny([find.text('Speak')], const Duration(seconds: 30));
    await d.enterText(shortText);
    var again = await d.speak('speak again', observeReplayHandoff: true);
    if (again['replay_handoff_ms'] != null) {
      // An earlier flow (every-engine) saved this line, so it replayed. The
      // flow checks that the engine renders after a stop: render it anew.
      again = await d.speak(
        'speak again, rendered anew',
        observeReplayHandoff: true,
        button: 'Render again',
      );
    }
    d.mustComplete(again);
    if (again['replay_handoff_ms'] != null) {
      throw StateError('speak again replayed saved audio instead of rendering');
    }
  });

  // Another voice on the page and the ggml decoder in Settings: the next
  // read is prepared and rendered with both, as its saved options show.
  flow('voice-and-decoder', (d) async {
    await d.ready();
    await d.tap(find.byKey(const Key('voice')));
    await d.pump(500);
    final items = find.descendant(
      of: find.byType(Scrollable).last,
      matching: find.byType(Text),
    );
    final names = items
        .evaluate()
        .map((e) => (e.widget as Text).data)
        .whereType<String>()
        .where((n) => n != 'Model default')
        .toSet()
        .toList();
    if (names.length < 2) {
      throw StateError('Fewer than two voices to choose from: $names');
    }
    final voice = names[1];
    await d.tap(find.text(voice).last);
    await d.pump(500);
    String shown() => find
        .descendant(
          of: find.byKey(const Key('voice')),
          matching: find.byType(Text),
        )
        .evaluate()
        .map((e) => (e.widget as Text).data)
        .whereType<String>()
        .join(' / ');
    if (!shown().contains(voice)) {
      throw StateError(
        'After choosing $voice the voice field shows "${shown()}"',
      );
    }
    d.record.notes.add('voice $voice');
    await withSettings((s) => s, () async {
      await d.tap(find.byTooltip('Settings'));
      await d.waitAny([
        find.byKey(const Key('codec_runtime')),
      ], const Duration(seconds: 30));
      await d.tap(find.byKey(const Key('codec_runtime')));
      await d.pump(500);
      await d.tap(find.text('ggml').last);
      await d.tap(find.text('Save settings'));
      await d.ready();
      final decoder = await d.decoder();
      if (decoder != 'Decoder: ggml') {
        throw StateError('After choosing ggml the page shows "$decoder"');
      }
      if (!shown().contains(voice)) {
        throw StateError(
          'Saving settings reset the voice: $voice became "${shown()}" (#877)',
        );
      }
      await d.enterText(shortText);
      d.mustComplete(await d.speak('$voice on ggml'));
      final pending = await SavedReads(
        Directory('${(await readAppSupportDirectory()).path}/reads'),
      ).completedPending();
      if (pending.isEmpty) throw StateError('The read left no pending read');
      final load =
          ((pending.last.options['load_document'] as Map?)?['load'] as Map?) ??
          {};
      d.record.notes.add(
        'read options: speaker ${load['speaker']}, codec_runtime ${load['codec_runtime']}',
      );
      if (load['speaker'] != voice) {
        throw StateError(
          'The read used speaker ${load['speaker']}, not $voice',
        );
      }
      if (load['codec_runtime'] != 'ggml') {
        throw StateError(
          'The read used codec_runtime ${load['codec_runtime']}, not ggml',
        );
      }
    });
  });

  // Uses the real Windows UI and native model, substituting only the OS pickers.
  flow('offline-export', (d) async {
    if (offlineEpub.isEmpty || offlineOutput.isEmpty) {
      throw StateError(
        'FLOW_OFFLINE_EPUB and FLOW_OFFLINE_OUTPUT are required',
      );
    }
    await d.ready();
    await d.tap(find.byKey(const Key('export_book')));
    await d.waitAny(
      [find.text('Audiobook exported.')],
      const Duration(minutes: 20),
      what: 'offline export',
    );
    final output = File(offlineOutput);
    if (!await output.exists() || await output.length() == 0) {
      throw StateError('Offline export did not create audio');
    }
    d.record.notes.add('exported ${await output.length()} bytes');
  });

  flow('offline-cancel-resume', (d) async {
    if (offlineEpub.isEmpty || offlineOutput.isEmpty) {
      throw StateError(
        'FLOW_OFFLINE_EPUB and FLOW_OFFLINE_OUTPUT are required',
      );
    }
    await d.ready();
    await d.tap(find.byKey(const Key('export_book')));
    await d.waitAny(
      [find.text('Stop export')],
      const Duration(minutes: 2),
      what: 'export cancellation control',
    );
    final work = Directory('$offlineOutput.ggtts-work');
    final watch = Stopwatch()..start();
    while (!await work.exists() ||
        !work
            .listSync(recursive: true)
            .any(
              (f) =>
                  f is File &&
                  f.uri.pathSegments.last.startsWith('chunk-') &&
                  f.path.endsWith('.flac'),
            )) {
      if (watch.elapsed > const Duration(minutes: 5)) {
        throw StateError('No completed chunk was saved before timeout');
      }
      if (d.shown(find.byKey(const Key('error')))) {
        throw StateError('Export failed: ${d.errorLine()}');
      }
      if (!d.shown(find.text('Stop export'))) {
        throw StateError('Export finished before cancellation could be tested');
      }
      await d.pump();
    }
    await d.tap(find.text('Stop export'));
    await d.waitAny(
      [find.text('Export stopped. Progress is kept for resuming.')],
      const Duration(minutes: 2),
      what: 'cancelled export',
    );
    if (await File(offlineOutput).exists()) {
      throw StateError('Cancelled export published an output');
    }
    await d.tap(find.byKey(const Key('export_book')));
    await d.waitAny(
      [find.text('Audiobook exported.')],
      const Duration(minutes: 20),
      what: 'resumed export',
    );
    if (!await File(offlineOutput).exists()) {
      throw StateError('Resumed export did not publish audio');
    }
    d.record.notes.add('cancelled after a completed chunk and resumed');
  });

  // The runner pushes a small EPUB made from the public story fixture into
  // the test folder and picks it in the system document picker.
  flow(
    'epub-chapter',
    (d) async {
      await d.ready();
      await d.tap(find.byTooltip('Open EPUB'));
      try {
        await d.waitAny(
          [find.byKey(const Key('chapter'))],
          const Duration(minutes: 2),
          what: 'the opened book ($epubName)',
        );
      } catch (error) {
        if (d.shown(find.text('Show technical details'))) {
          await d.tap(find.text('Show technical details'));
          final detail = find.byType(SelectableText);
          if (d.shown(detail)) {
            d.record.notes.add(
              'EPUB import: ${d.tester.widget<SelectableText>(detail.last).data}',
            );
          }
        }
        rethrow;
      }
      d.record.notes.add('chapter ${d.text(find.byKey(const Key('chapter')))}');
      final read = await d.speak(
        'chapter 1 start',
        whilePlaying: () async {
          if (Platform.isWindows ||
              (Platform.isAndroid && offlineEpub.isNotEmpty)) {
            await d.waitAny(
              [find.byKey(const Key('active_spoken_text'))],
              const Duration(seconds: 30),
              what: 'active EPUB text following',
            );
            d.record.notes.add('active EPUB text followed');
          } else {
            for (var i = 0; i < 25; i++) {
              await d.pump();
            }
          }
          await d.tap(find.text('Stop'));
        },
      );
      if (read['ended'] != 'stopped' || read['first_audio_s'] == null) {
        throw StateError(
          'The chapter did not start playing: ${read['ended']}, ${read['status']}',
        );
      }
    },
    // Android follows the text with default settings too (live-controls
    // checks that); this flow reads with shared adaptive playback, so the
    // highlighting is checked on that path as well.
    settings: Platform.isAndroid
        ? (s) {
            final output = Map<String, Object?>.from(
              (s['output'] as Map?)?.cast<String, Object?>() ?? {},
            )..['adaptive_buffer_ms'] = compareWait;
            return {...s, 'output': output};
          }
        : null,
  );
}
