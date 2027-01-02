import 'dart:async';
import 'dart:io';

import 'package:clock/clock.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/app_strings.dart';
import 'package:ggtts_app/app_title.dart';
import 'package:ggtts_app/voice_reference_store.dart';
import 'package:ggtts_app/voice_references.dart';
part 'cloning.g.dart';

const _clip = VoiceSample('demo.wav', Duration(milliseconds: 6200));
const _demo = VoiceReference('Morning', '聽朝九點鐘，我喺地鐵站出口等你。', _clip);

class _Store extends VoiceStore {
  _Store() : super(Directory('.'));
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

class _Audio extends ReferenceAudio {
  _Audio(this.denied);
  final bool denied;
  Timer? timer;
  @override
  Stopwatch stopwatch() => clock.stopwatch();
  @override
  Future<bool> start() async => !denied;
  @override
  Future<VoiceSample> stop() async => _clip;
  @override
  Future<VoiceSample> pick() async => _clip;
  @override
  Future<void> play(VoiceSample s, void Function() done) async {
    timer?.cancel();
    timer = Timer(s.length, done);
  }

  @override
  Future<void> silence() async {
    timer?.cancel();
  }

  @override
  Future<void> close() => silence();
}

class CloningPreview extends StatefulWidget {
  const CloningPreview({super.key, required this.scenario});
  final CloningScenario scenario;
  @override
  State<CloningPreview> createState() => _Preview();
}

class _Preview extends State<CloningPreview> {
  final store = _Store();
  String? selected;
  CloningScenario get scene => widget.scenario;
  @override
  void initState() {
    super.initState();
    if ([
      CloningScenario.saved,
      CloningScenario.missing,
      CloningScenario.reset,
    ].contains(scene)) {
      store.entries.add(_demo);
    }
    if (scene == CloningScenario.reset) selected = _demo.name;
  }

  @override
  Widget build(BuildContext context) {
    final hk = Localizations.localeOf(context).languageCode == 'zh';
    return Material(
      child: SafeArea(
        child: Column(
          children: [
            Padding(
              padding: const EdgeInsets.all(8),
              child: Text(
                hk ? '模擬示範 · 不會錄音或播放聲音' : 'Simulation · No recording or sound',
                style: Theme.of(context).textTheme.labelMedium,
              ),
            ),
            Expanded(
              child: ScaffoldMessenger(
                child: Navigator(
                  onGenerateRoute: (_) =>
                      MaterialPageRoute(builder: (_) => _Picker(owner: this)),
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _Picker extends StatefulWidget {
  const _Picker({required this.owner});
  final _Preview owner;
  @override
  State<_Picker> createState() => _PickerState();
}

class _PickerState extends State<_Picker> {
  @override
  void initState() {
    super.initState();
    if (![
      CloningScenario.picker,
      CloningScenario.reset,
    ].contains(widget.owner.scene)) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) open(true);
      });
    }
  }

  int revision = 0;
  Future<void> open(bool initial) async {
    final o = widget.owner;
    final scene = o.scene;
    final picked = await Navigator.of(context).push<PreparedVoice>(
      MaterialPageRoute(
        builder: (_) => VoiceReferencesPage(
          store: o.store,
          initialDraft: initial && scene == CloningScenario.review
              ? _demo
              : null,
          sound: () => _Audio(scene == CloningScenario.denied),
          startGuided: !initial
              ? null
              : switch (scene) {
                  CloningScenario.guided || CloningScenario.denied => true,
                  CloningScenario.importClip || CloningScenario.review => false,
                  _ => null,
                },
          prepareVoice: (item) async =>
              scene == CloningScenario.missing ? null : 'memory/voice',
        ),
      ),
    );
    if (!mounted) return;
    setState(() {
      revision++;
      if (picked != null) {
        o.selected = picked.name;
      } else if (!o.store.entries.any((p) => p.name == o.selected)) {
        o.selected = null;
      }
    });
  }

  @override
  Widget build(BuildContext context) {
    final t = appStrings(context), o = widget.owner;
    final colors = Theme.of(context).colorScheme;
    return Scaffold(
      appBar: AppBar(
        backgroundColor: colors.surfaceContainer,
        title: const AppTitle(),
      ),
      body: ListView(
        padding: const EdgeInsets.all(16),
        children: [
          Card.filled(
            margin: EdgeInsets.zero,
            color: colors.surfaceContainer,
            child: Padding(
              padding: const EdgeInsets.all(16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Row(
                    children: [
                      CircleAvatar(
                        radius: 20,
                        backgroundColor: colors.secondaryContainer,
                        foregroundColor: colors.onSecondaryContainer,
                        child: const Icon(Icons.check_circle_outline),
                      ),
                      const SizedBox(width: 12),
                      Expanded(
                        child: Text(
                          'Qwen3-TTS',
                          style: Theme.of(context).textTheme.titleMedium,
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: 16),
                  ReaderVoicePicker(
                    key: ValueKey((o.selected, revision)),
                    cloneName: o.selected,
                    voiceOptions: const [''],
                    speakerAvailable: false,
                    busy: false,
                    onManage: () => open(false),
                    onSpeaker: (_) => setState(() => o.selected = null),
                  ),
                ],
              ),
            ),
          ),
          const SizedBox(height: 16),
          Text(t.referenceIntro, style: Theme.of(context).textTheme.bodyLarge),
        ],
      ),
    );
  }
}
