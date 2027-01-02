import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/settings_store.dart';
import 'package:ggtts_app/voice_reference_store.dart';
import 'package:ggtts_app/voice_references.dart';

import 'support/reader_menu.dart';

/// Settings whose save switches the model to [engine], as choosing another
/// model in the settings does.
class SwitchingSettings extends SettingsStore {
  SwitchingSettings() : super(File('/unused'));
  Map<String, Object?> document = {
    'load': {'engine': 'voxcpm'},
  };
  String engine = 'voxcpm';
  @override
  Future<Map<String, Object?>> load() async => document;
  @override
  Future<void> save(Map<String, Object?> value) async {
    final load = Map<String, Object?>.from(value['load'] as Map? ?? {});
    load['engine'] = engine;
    document = {...value, 'load': load};
  }
}

class OneVoice extends VoiceStore {
  OneVoice(this.entry) : super(Directory('.'));
  final VoiceReference entry;
  @override
  Future<List<VoiceReference>> list() async => [entry];
}

Map<String, Object?> capsFor(String engine) => {
  'family': engine,
  if (engine == 'voxcpm')
    'reference': {'sample_rate': 16000, 'transcript': 'optional'}
  else
    'speaker_names': ['hk_voice_343', 'hk_voice_777'],
};

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  var switches = 0;

  Future<void> switchTo(
    WidgetTester t,
    SwitchingSettings store,
    String engine,
  ) async {
    store.engine = engine;
    await t.tap(find.byTooltip('Settings'));
    await t.pumpAndSettle();
    for (
      var i = 0;
      i < 100 && find.byKey(const Key('advanced_settings')).evaluate().isEmpty;
      i++
    ) {
      await t.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 10)),
      );
      await t.pump();
    }
    // A real change, so the page saves and the model is prepared again.
    final buffer = find.byWidgetPredicate(
      (w) =>
          w is TextField &&
          w.decoration?.labelText == 'Threads (blank for default)',
    );
    await t.ensureVisible(buffer);
    await t.enterText(buffer, '${1 + ++switches}');
    await t.pumpAndSettle();
    await applySettings(t);
    await t.pumpAndSettle();
  }

  testWidgets(
    'a VoxCPM clip voice is set aside for Qwen3-TTS and offered again (#1258)',
    (t) async {
      final dir = Directory.systemTemp.createTempSync('ggtts-1258-');
      addTearDown(() {
        try {
          dir.deleteSync(recursive: true);
        } on FileSystemException {
          // Windows may still hold the record open; the temp folder is left.
        }
      });
      final clip = File('${dir.path}/me.wav')..writeAsBytesSync([0]);
      final store = SwitchingSettings();
      final families = <String>[];
      await t.pumpWidget(
        MaterialApp(
          home: ReadPage(
            collapseModelWhenReady: false,
            loadSettings: store.load,
            openSettingsStore: () async => store,
            openVoiceStore: () async => OneVoice(
              VoiceReference(
                'My clip',
                '',
                VoiceSample(clip.path, const Duration(seconds: 5)),
              ),
            ),
            prepare: (document) async {
              final engine =
                  (document['load'] as Map)['engine'] as String? ?? 'voxcpm';
              families.add(engine);
              return {
                'schema': <String, Object?>{},
                'capabilities': capsFor(engine),
              };
            },
          ),
        ),
      );
      await t.pumpAndSettle();
      expect(families, ['voxcpm']);

      // On VoxCPM the reader chooses the clip voice.
      final menu = find.byKey(const Key('voice'));
      await t.ensureVisible(menu);
      await t.tap(menu);
      await t.pumpAndSettle();
      await t.tap(find.text('Add or manage voices…').last);
      await t.pumpAndSettle();
      await t.runAsync(() async {
        await t.tap(find.text('Use'));
        for (
          var i = 0;
          i < 200 && find.text('Saved voices').evaluate().isNotEmpty;
          i++
        ) {
          await Future<void>.delayed(const Duration(milliseconds: 10));
          await t.pump();
        }
      });
      await t.pumpAndSettle();
      expect(find.text('My clip'), findsOneWidget);

      // AC1, AC2: Qwen3-TTS cannot use it. The voice list drops it, the
      // model's default voice is selected, and one line says so.
      await switchTo(t, store, 'qwen3-tts');
      expect(families, ['voxcpm', 'qwen3-tts']);
      expect(find.text('My clip'), findsNothing);
      expect(find.text('Model default'), findsOneWidget);
      expect(
        find.text(
          'Model ready. My clip is a VoxCPM voice, so this model reads with '
          'its default voice.',
        ),
        findsOneWidget,
      );

      // AC3: back on VoxCPM the clip voice is selected again.
      await switchTo(t, store, 'voxcpm');
      expect(families, ['voxcpm', 'qwen3-tts', 'voxcpm']);
      expect(find.text('My clip'), findsOneWidget);
      expect(
        find.text('Model ready. Reading with My clip again.'),
        findsOneWidget,
      );
    },
  );

  test('cloneAfterLoad keeps, sets aside and restores by family', () {
    const clip = (name: 'c', path: '/c.voice.json');
    var s = cloneAfterLoad(
      clone: clip,
      cloneEngine: 'voxcpm',
      parked: null,
      loadedFamily: 'voxcpm',
    );
    expect(
      (s.clone, s.parked, s.setAside, s.restored),
      (clip, null, null, null),
    );
    s = cloneAfterLoad(
      clone: clip,
      cloneEngine: 'voxcpm',
      parked: null,
      loadedFamily: 'qwen3-tts',
    );
    expect((s.clone, s.parked, s.setAside), (null, clip, clip));
    s = cloneAfterLoad(
      clone: null,
      cloneEngine: 'voxcpm',
      parked: clip,
      loadedFamily: 'kitten-tts',
    );
    expect((s.clone, s.parked, s.restored), (null, clip, null));
    s = cloneAfterLoad(
      clone: null,
      cloneEngine: 'voxcpm',
      parked: clip,
      loadedFamily: 'voxcpm',
    );
    expect((s.clone, s.parked, s.restored), (clip, null, clip));
    // An engine that does not state its family changes nothing.
    s = cloneAfterLoad(
      clone: clip,
      cloneEngine: 'voxcpm',
      parked: null,
      loadedFamily: null,
    );
    expect((s.clone, s.setAside), (clip, null));
  });
}
