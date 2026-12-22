import 'dart:convert';
import 'dart:io';

import 'package:flutter/services.dart';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/voice_reference_store.dart';
import 'package:ggtts_app/voice_references.dart';

import 'read_control_integration_test.dart' show Harness;

class MemoryStore extends VoiceStore {
  MemoryStore() : super(Directory('.'));
  final entries = <VoiceReference>[];
  @override
  Future<List<VoiceReference>> list() async => List.of(entries);
  @override
  Future<void> save(VoiceReference p) async {
    entries.add(p);
  }

  @override
  Future<void> remove(VoiceReference p) async {
    entries.remove(p);
  }
}

class FakeSound extends ReferenceAudio {
  int picks = 0, plays = 0;
  bool allow = true;
  bool playFails = false;
  @override
  Future<bool> start() async => allow;
  @override
  Future<VoiceSample> stop() async =>
      const VoiceSample('take.wav', Duration(milliseconds: 6200));
  @override
  Future<VoiceSample?> pick() async =>
      VoiceSample('file${++picks}.flac', const Duration(milliseconds: 5400));
  @override
  Future<void> play(VoiceSample s, void Function() done) async {
    plays++;
    // ReferenceAudio.play's answer when the phone's player refuses the clip.
    if (playFails) throw const FormatException('preview');
  }
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  late MemoryStore store;
  late FakeSound sound;

  Future<void> show(
    WidgetTester t, {
    double width = 390,
    bool transcriptRequired = true,
  }) async {
    store = MemoryStore();
    sound = FakeSound();
    t.view.physicalSize = Size(width, 820);
    t.view.devicePixelRatio = 1;
    addTearDown(t.view.resetPhysicalSize);
    addTearDown(t.view.resetDevicePixelRatio);
    await t.pumpWidget(
      MaterialApp(
        home: VoiceReferencesPage(
          store: store,
          sound: () => sound,
          transcriptRequired: transcriptRequired,
        ),
      ),
    );
    await t.pumpAndSettle();
  }

  testWidgets('Use selects the prepared voice and default clears it', (
    t,
  ) async {
    final worker = ResidentWorkerClient();
    var releases = 0;
    final library = MemoryStore();
    library.entries.add(
      const VoiceReference(
        'Local voice',
        'Spoken text',
        VoiceSample('private.wav', Duration(seconds: 5)),
      ),
    );
    const channel = MethodChannel('ggtts/voice');
    final messenger =
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(channel, (call) async {
      expect(call.method, 'prepare');
      expect(call.arguments, {
        'path': 'private.wav',
        'transcript': 'Spoken text',
      });
      return 'private/icl-v1.json';
    });
    addTearDown(() => messenger.setMockMethodCallHandler(channel, null));
    final harness = await Harness.start(
      t,
      resident: worker,
      sharedDocument: (document, offline) async {
        worker.adoptModelLease(() async {
          releases++;
        });
        return {
          'load': {
            'model': '/proc/self/fd/17',
            'codec': '/proc/self/fd/18',
            'codec_litert': '/proc/self/fd/19',
            'engine': 'qwen3-tts',
          },
        };
      },
      openVoiceStore: () async => library,
    );
    await t.pumpAndSettle();
    final menu = find.byKey(const Key('voice'));
    await t.ensureVisible(menu);
    await t.tap(menu);
    await t.pumpAndSettle();
    await t.tap(find.text('Add or manage voices…').last);
    await t.pumpAndSettle();
    await t.tap(find.text('Use'));
    await t.pumpAndSettle();
    expect(find.text('Local voice'), findsOneWidget);
    expect(releases, 0, reason: 'Use must keep the prepared model files open');
    await harness.speak();
    await harness.waitFor('worker');
    final request = harness.events.whereType<Map>().firstWhere(
      (event) => event['kind'] == 'render_request',
    );
    final load = (request['load'] as Map)['load'] as Map;
    expect(load['voice'], 'private/icl-v1.json');
    expect(load['model'], '/proc/self/fd/17');
    expect(load['codec'], '/proc/self/fd/18');
    expect(load['codec_litert'], '/proc/self/fd/19');
    expect(releases, 0);
    harness.worker!.send('stopped');
    await harness.waitText('Read stopped.');
    await harness.waitSpeakReady();
    await t.ensureVisible(menu);
    await t.tap(menu);
    await t.pumpAndSettle();
    await t.tap(find.text('Model default').last);
    await t.pumpAndSettle();
    expect(find.text('Local voice'), findsNothing);
    expect(find.text('Model default'), findsOneWidget);
    expect(releases, 0);
    await harness.close();
    expect(releases, 1);
  });

  for (final hasSpeakers in [true, false]) {
    testWidgets(
      'Manage voices preserves reader selection, speakers: $hasSpeakers',
      (t) async {
        final library = MemoryStore();
        await t.pumpWidget(
          MaterialApp(
            home: ReadPage(
              collapseModelWhenReady: false,
              openVoiceStore: () async => library,
              loadSettings: () async => {},
              prepare: (_) async => {
                'schema': {
                  'properties': {
                    'load': {
                      'properties': {'speaker': {}},
                    },
                  },
                },
                'capabilities': {
                  'speaker_names': hasSpeakers
                      ? ['speaker A', 'speaker B']
                      : <String>[],
                },
              },
            ),
          ),
        );
        await t.pumpAndSettle();
        final menu = find.byKey(const Key('voice'));
        await t.ensureVisible(menu);
        if (hasSpeakers) {
          await t.tap(menu);
          await t.pumpAndSettle();
          await t.tap(find.text('speaker B').last);
          await t.pumpAndSettle();
        }
        await t.tap(menu);
        await t.pumpAndSettle();
        await t.tap(find.text('Add or manage voices…').last);
        await t.pumpAndSettle();
        expect(find.byType(VoiceReferencesPage), findsOneWidget);
        await t.pageBack();
        await t.pumpAndSettle();
        expect(
          find.text(hasSpeakers ? 'speaker B' : 'Model default'),
          findsOneWidget,
        );
        expect(t.takeException(), isNull);
      },
    );
  }

  Future<void> tap(WidgetTester t, String s) async {
    final f = find.text(s);
    await t.ensureVisible(f);
    await t.pumpAndSettle();
    await t.tap(f);
    await t.pumpAndSettle();
  }

  testWidgets('Guided recording, review, playback, save and delete', (t) async {
    await show(t);
    await tap(t, 'Record a voice');
    await tap(t, 'Another sentence');
    expect(find.text(referencePrompts[1]), findsOneWidget);
    await t.tap(find.byTooltip('Start recording'));
    await t.pump(const Duration(milliseconds: 500));
    await t.tap(find.byTooltip('Stop recording'));
    await t.pumpAndSettle();
    await tap(t, 'Continue');
    await t.tap(find.byTooltip('Play recording'));
    await t.pumpAndSettle();
    expect(sound.plays, 1);
    await t.tap(find.byTooltip('Stop playback'));
    await t.pumpAndSettle();
    await t.enterText(find.byType(TextField).first, 'Evening voice');
    FocusManager.instance.primaryFocus?.unfocus();
    await t.tap(find.byType(Checkbox));
    await t.pumpAndSettle();
    await tap(t, 'Save reference');
    expect(store.entries.single.transcript, referencePrompts[1]);
    await t.pump(const Duration(seconds: 5));
    await t.pumpAndSettle();
    await tap(t, 'Evening voice');
    await t.tap(find.byTooltip('Play recording'));
    await t.pumpAndSettle();
    expect(sound.plays, 2);
    await t.tap(find.byTooltip('Stop playback'));
    await t.pumpAndSettle();
    await tap(t, 'Delete reference');
    await tap(t, 'Delete');
    expect(store.entries, isEmpty);
  });
  testWidgets('Import, replace audio and correct transcript', (t) async {
    await show(t);
    await tap(t, 'Import a recording');
    await t.enterText(find.byType(TextField), referencePrompts[2]);
    FocusManager.instance.primaryFocus?.unfocus();
    await t.pumpAndSettle();
    await tap(t, 'Choose audio file');
    await tap(t, 'Replace recording');
    await tap(t, 'Continue');
    await t.enterText(find.byType(TextField).first, 'Morning');
    await t.tap(find.byType(Checkbox));
    await t.pumpAndSettle();
    await t.enterText(find.byType(TextField).last, 'Corrected');
    await t.pumpAndSettle();
    expect(t.widget<Checkbox>(find.byType(Checkbox)).value, false);
    await t.tap(find.byType(Checkbox));
    await t.pumpAndSettle();
    await tap(t, 'Save reference');
    expect(store.entries.single.sample.path, 'file2.flac');
    expect(store.entries.single.transcript, 'Corrected');
  });
  testWidgets('A clip the phone cannot preview still imports (#1257)', (
    t,
  ) async {
    await show(t);
    sound.playFails = true;
    await tap(t, 'Import a recording');
    await t.enterText(find.byType(TextField), referencePrompts[2]);
    FocusManager.instance.primaryFocus?.unfocus();
    await t.pumpAndSettle();
    await tap(t, 'Choose audio file');
    await t.tap(find.byTooltip('Play recording').first);
    await t.pumpAndSettle();
    expect(sound.plays, 1);
    expect(
      find.text(
        'This phone cannot play this file, but it is imported and the model '
        'can still read it.',
      ),
      findsOneWidget,
    );
    await t.scrollUntilVisible(
      find.text('Continue'),
      200,
      scrollable: find.byType(Scrollable).first,
    );
    await tap(t, 'Continue');
    await t.enterText(find.byType(TextField).first, 'Morning');
    await t.tap(find.byType(Checkbox));
    await t.pumpAndSettle();
    await tap(t, 'Save reference');
    expect(store.entries.single.sample.path, 'file1.flac');
  });
  testWidgets('An empty transcript cannot advance after importing a clip', (
    t,
  ) async {
    await show(t);
    await tap(t, 'Import a recording');
    await tap(t, 'Choose audio file');
    await t.scrollUntilVisible(
      find.text('Continue'),
      200,
      scrollable: find.byType(Scrollable).first,
    );
    await tap(t, 'Continue');
    expect(find.text('Review voice'), findsNothing);
    expect(store.entries, isEmpty);
  });
  testWidgets(
    'A model that needs no transcript lets a clip go on without one',
    (t) async {
      await show(t, transcriptRequired: false);
      await tap(t, 'Import a recording');
      await tap(t, 'Choose audio file');
      expect(find.textContaining('Optional for this model'), findsOneWidget);
      await t.scrollUntilVisible(
        find.text('Continue'),
        200,
        scrollable: find.byType(Scrollable).first,
      );
      await tap(t, 'Continue');
      expect(find.text('Review voice'), findsOneWidget);
    },
  );
  test(
    'What a saved reference is to an engine that clones from a clip',
    () async {
      // Only an engine that says a transcript is optional goes without one.
      expect(referenceNeedsTranscript(null), isTrue);
      expect(referenceNeedsTranscript({'reference': null}), isTrue);
      expect(
        referenceNeedsTranscript({
          'reference': {'transcript': 'required'},
        }),
        isTrue,
      );
      expect(
        referenceNeedsTranscript({
          'reference': {'transcript': 'optional'},
        }),
        isFalse,
      );
      // The family is given only by an engine that declares references.
      expect(
        referenceFamilyOf({'family': 'voxcpm', 'reference': null}),
        isNull,
      );
      expect(
        referenceFamilyOf({
          'family': 'voxcpm',
          'reference': {'transcript': 'optional'},
        }),
        'voxcpm',
      );
      // The record names the clip beside it, and the transcript when there is one.
      final dir = Directory.systemTemp.createTempSync('ggtts-clip-voice-');
      addTearDown(() => dir.delete(recursive: true));
      final clip = File('${dir.path}/audio.wav')..writeAsStringSync('RIFF');
      VoiceReference saved(String transcript, [String? path]) => VoiceReference(
        'Me',
        transcript,
        VoiceSample(path ?? clip.path, const Duration(seconds: 6)),
      );
      final record = await writeClipVoiceRecord(saved(' 你好 '));
      expect(File(record).parent.path, dir.path);
      expect(jsonDecode(File(record).readAsStringSync()), {
        'format': 'ggtts-voxcpm-voice-v1',
        'clip': 'audio.wav',
        'transcript': '你好',
      });
      await writeClipVoiceRecord(saved(''));
      expect(jsonDecode(File(record).readAsStringSync()), {
        'format': 'ggtts-voxcpm-voice-v1',
        'clip': 'audio.wav',
      });
      // Two references in one folder: each record names its own clip.
      final other = File('${dir.path}/other.flac')..writeAsStringSync('fLaC');
      final second = await writeClipVoiceRecord(saved('二', other.path));
      expect(second, isNot(record));
      expect(jsonDecode(File(second).readAsStringSync())['clip'], 'other.flac');
      expect(jsonDecode(File(record).readAsStringSync())['clip'], 'audio.wav');
      // A compressed clip is not one such an engine reads.
      expect(
        () => writeClipVoiceRecord(saved('你好', '${dir.path}/audio.m4a')),
        throwsFormatException,
      );
    },
  );
  testWidgets('Small phone and denied microphone', (t) async {
    await show(t, width: 320);
    sound.allow = false;
    await tap(t, 'Record a voice');
    await t.tap(find.byTooltip('Start recording'));
    await t.pumpAndSettle();
    expect(find.textContaining('Allow microphone'), findsOneWidget);
    expect(store.entries, isEmpty);
  });
  test('A new clip is recorded at the rate the loaded engine reads', () {
    // No engine, or one that states no rate: the rate saved references have.
    expect(defaultReferenceRate, 24000);
    expect(ReferenceAudio().sampleRate, 24000);
    expect(referenceRateOf(null), 24000);
    expect(referenceRateOf({'reference': null}), 24000);
    expect(
      referenceRateOf({
        'reference': {'transcript': 'optional', 'sample_rate': null},
      }),
      24000,
    );
    // An engine's own rate is taken as stated.
    for (final rate in [16000, 24000, 44100]) {
      final stated = referenceRateOf({
        'reference': {'transcript': 'required', 'sample_rate': rate},
      });
      expect(stated, rate);
      expect(ReferenceAudio(sampleRate: stated).sampleRate, rate);
    }
    // A rate no recorder takes is not passed on.
    for (final bad in [0, 4000, 400000, '24000', 24000.5]) {
      expect(
        referenceRateOf({
          'reference': {'sample_rate': bad},
        }),
        24000,
      );
    }
  });

  test(
    'Private library persists a copy and preserves the imported original',
    () async {
      final d = await Directory.systemTemp.createTemp();
      try {
        final db = VoiceStore(await Directory('${d.path}/voices').create());
        final input = await File('${d.path}/test.wav').writeAsBytes([1, 2, 3]);
        await db.save(
          VoiceReference(
            'a',
            'b',
            VoiceSample(input.path, const Duration(seconds: 5)),
          ),
        );
        final saved = (await db.list()).single;
        expect(await File(saved.sample.path).readAsBytes(), [1, 2, 3]);
        await db.remove(saved);
        expect(await db.list(), isEmpty);
        expect(await input.exists(), true);
      } finally {
        await d.delete(recursive: true);
      }
    },
  );
}
