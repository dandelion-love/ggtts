import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/settings_store.dart';
import 'package:ggtts_app/voice_reference_store.dart';
import 'package:ggtts_app/voice_references.dart';

/// #1314: the voice selector lists every voice the loaded model can use, from
/// its capabilities and options schema alone.

class Settings extends SettingsStore {
  Settings() : super(File('/unused'));
  Map<String, Object?> document = {'load': <String, Object?>{}};
  @override
  Future<Map<String, Object?>> load() async => document;
  @override
  Future<void> save(Map<String, Object?> value) async => document = value;
}

class Clips extends VoiceStore {
  Clips(this.entries) : super(Directory('.'));
  final List<VoiceReference> entries;
  @override
  Future<List<VoiceReference>> list() async => entries;
}

/// A schema that takes a speaker and a read seed, as every engine's does.
const schema = {
  'properties': {
    'load': {
      'properties': {'speaker': <String, Object?>{}},
    },
    'render': {
      'properties': {'seed_salt': <String, Object?>{}},
    },
  },
};

/// The capabilities each binding states (`ggtts_core::engines`): Qwen3-TTS has
/// speakers and references, Kitten-TTS 2 speakers only, VoxCPM2 references
/// only. The selector is never told an engine's name.
const caps = <String, Map<String, Object?>>{
  'qwen3-tts': {
    'family': 'qwen3-tts',
    'speaker_names': ['hk_voice_343', 'hk_voice_777'],
    'reference': {'transcript': 'required', 'sample_rate': 24000},
  },
  'kitten-tts-2': {
    'family': 'kitten-tts-2',
    'speaker_names': ['expr-voice-2-f', 'expr-voice-3-m'],
  },
  'voxcpm2': {
    'family': 'voxcpm',
    'reference': {'transcript': 'optional', 'sample_rate': 16000},
  },
};

Future<void> openPage(WidgetTester t, String model, Directory dir) async {
  final clip = File('${dir.path}/harbour.wav')..writeAsBytesSync([0]);
  await t.pumpWidget(
    MaterialApp(
      home: ReadPage(
        collapseModelWhenReady: false,
        loadSettings: Settings().load,
        openSettingsStore: () async => Settings(),
        openVoiceStore: () async => Clips([
          VoiceReference(
            'Harbour clip',
            '',
            VoiceSample(clip.path, const Duration(seconds: 5)),
          ),
        ]),
        prepare: (document) async => {
          'schema': schema,
          'capabilities': caps[model]!,
        },
      ),
    ),
  );
  await t.pumpAndSettle();
}

Future<void> openMenu(WidgetTester t) async {
  final menu = find.byKey(const Key('voice'));
  await t.ensureVisible(menu);
  await t.tap(menu);
  await t.pumpAndSettle();
}

/// The menu's entries, as the reader reads them, in order.
List<String> entries(WidgetTester t) => [
  for (final item in t.widgetList<DropdownMenuItem<String>>(
    find.byWidgetPredicate((w) => w is DropdownMenuItem<String>).hitTestable(),
  ))
    if (item.key != const Key('manage_voices'))
      t
          .widgetList<Text>(
            find.descendant(
              of: find.byWidget(item),
              matching: find.byType(Text),
            ),
          )
          .map((w) => w.data)
          .join(),
];

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  late Directory dir;
  setUp(() => dir = Directory.systemTemp.createTempSync('ggtts-1314-'));
  tearDown(() {
    try {
      dir.deleteSync(recursive: true);
    } on FileSystemException {
      // Windows may still hold the record open; the temp folder is left.
    }
  });

  testWidgets('Qwen3-TTS lists its speakers and the saved clips', (t) async {
    await openPage(t, 'qwen3-tts', dir);
    await openMenu(t);
    expect(entries(t), [
      'Model default',
      'hk_voice_343',
      'hk_voice_777',
      'Harbour clip',
    ]);
  });

  testWidgets('Kitten-TTS 2 lists its speakers and no clips', (t) async {
    await openPage(t, 'kitten-tts-2', dir);
    await openMenu(t);
    expect(entries(t), ['Model default', 'expr-voice-2-f', 'expr-voice-3-m']);
  });

  testWidgets(
    'VoxCPM2 lists its generated voice with the seed and the saved clips, '
    'and a clip chosen there is prepared and read',
    (t) async {
      await openPage(t, 'voxcpm2', dir);
      await openMenu(t);
      expect(entries(t), ['Generated · default variation', 'Harbour clip']);
      await t.tapAt(Offset.zero);
      await t.pumpAndSettle();

      // Roll: the generated voice names the read's new seed.
      await t.ensureVisible(find.byKey(const Key('roll_seed')));
      await t.tap(find.byKey(const Key('roll_seed')));
      await t.pumpAndSettle();
      final seed = int.parse(
        RegExp(r'\d+').firstMatch(
          t.widget<Text>(find.byKey(const Key('read_seed'))).data!,
        )![0]!,
      );
      await t.ensureVisible(find.byKey(const Key('voice')));
      await t.pumpAndSettle();
      expect(
        find.text('Generated · variation $seed').hitTestable(),
        findsOneWidget,
      );
      await openMenu(t);
      expect(entries(t), ['Generated · variation $seed', 'Harbour clip']);

      // A clip chosen from the menu is prepared, as Manage voices prepares it
      // for an engine that clones from the clip, and becomes the voice.
      await t.runAsync(() async {
        await t.tap(find.byKey(const Key('clip_voice_0')).last);
        for (
          var i = 0;
          i < 200 && find.text('Harbour clip').hitTestable().evaluate().isEmpty;
          i++
        ) {
          await Future<void>.delayed(const Duration(milliseconds: 10));
          await t.pump();
        }
      });
      await t.pumpAndSettle();
      await t.ensureVisible(find.byKey(const Key('voice')));
      await t.pumpAndSettle();
      expect(find.text('Harbour clip').hitTestable(), findsOneWidget);
      expect(File('${dir.path}/harbour.wav.voice.json').existsSync(), isTrue);
      await openMenu(t);
      // The clip in use is listed once, as the choice.
      expect(entries(t), ['Harbour clip', 'Generated · variation $seed']);

      // The generated voice can be chosen again.
      await t.tap(find.byKey(const Key('default_voice')).last);
      await t.pumpAndSettle();
      await t.ensureVisible(find.byKey(const Key('voice')));
      await t.pumpAndSettle();
      expect(
        find.text('Generated · variation $seed').hitTestable(),
        findsOneWidget,
      );
    },
  );

  test('the choices come from the capabilities, never the engine name', () {
    final named = voiceChoicesOf({
      'family': 'voxcpm',
      'speaker_names': ['a'],
    }, seedAvailable: true);
    expect(named.speakers, ['a']);
    expect((named.clips, named.generated), (false, false));
    final none = voiceChoicesOf({
      'family': 'qwen3-tts',
      'reference': <String, Object?>{},
    }, seedAvailable: true);
    expect((none.clips, none.generated), (true, true));
    expect(voiceChoicesOf({}, seedAvailable: false).generated, isFalse);
    expect(voiceChoicesOf(null, seedAvailable: true).generated, isFalse);
  });
}
