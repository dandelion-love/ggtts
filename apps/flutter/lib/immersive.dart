import 'dart:convert';
import 'dart:io';
import 'dart:math';

import 'package:audioplayers/audioplayers.dart';
import 'package:crypto/crypto.dart';
import 'package:material_ui/material_ui.dart';

import 'immersive_audio.dart';
import 'immersive_director.dart';
import 'system_engine.dart';

class Immersive extends StatefulWidget {
  const Immersive({
    super.key,
    required this.source,
    required this.start,
    required this.text,
    required this.root,
    required this.voices,
    required this.generated,
    required this.document,
    required this.engine,
  });
  final String source, text;
  final int start;
  final Directory root;
  final List<String> voices;
  final bool generated;
  final Map<String, Object?>? document;
  final SystemEngine engine;
  @override
  State<Immersive> createState() => _ImmersiveState();
}

class _ImmersiveState extends State<Immersive> {
  late final cues = splitCues(widget.text);
  late final file = File(
    '${widget.root.path}/immersive-${sha256.convert(utf8.encode(widget.source))}.json',
  );
  late final cancel = File('${file.path}.cancel');
  final controller = TextEditingController();
  AudioPlayer? player;
  Map memory = {}, voices = {}, approved = {};
  List<String> cast = [];
  int index = 0, pause = 0;
  String role = narrator,
      scene = unknown,
      voice = '',
      status = 'Opening…',
      evidence = '';
  bool busy = true, rendering = false;
  String? model;
  String get fallback => widget.voices.first;
  Cue get cue => cues[index];
  @override
  void initState() {
    super.initState();
    voice = fallback;
    index = max(0, cues.indexWhere((c) => c.dialogue));
    open();
  }

  Future<void> open() async {
    try {
      if (await file.exists()) memory = jsonDecode(await file.readAsString());
      cast = List<String>.from(
        memory['cast'] ?? (widget.text == demo ? ['小雲', '阿海'] : []),
      );
      controller.text = cast.join('、');
      voices = memory['voices'] ?? {};
      voices.removeWhere((k, v) => !widget.voices.contains(v));
      approved = memory['${widget.start}'] ?? {};
      // Emulator fixture: supply a reviewed cast after the real engine loads.
      if (widget.text == demo && widget.document != null) {
        if (!widget.voices.contains('hk_voice_777') ||
            !widget.voices.contains('hk_voice_343')) {
          throw StateError('Both Cantonese speakers are required');
        }
        voices = {'小雲': 'hk_voice_777', '阿海': 'hk_voice_343'};
        for (var i = 0; i < cues.length; i++) {
          approved['${cues[i].start}'] = {
            'role': cast[i % 2], 'scene': unknown, 'pause': [180, 120, 0][i],
          };
        }
        await save();
      }
      select(index);
      status = 'Unreviewed lines use the narrator.';
      busy = false;
    } catch (e) {
      status = 'Cannot read saved directions. $e';
      busy = false;
    }
    if (mounted) setState(() {});
  }

  Future<void> save() async {
    final tmp = File('${file.path}.tmp');
    await tmp.writeAsString(
      jsonEncode({
        ...memory,
        'cast': cast,
        'voices': voices,
        '${widget.start}': approved,
      }),
      flush: true,
    );
    await tmp.rename(file.path);
  }

  String voiceFor(String who) =>
      voices[who] ??
      widget.voices[(cast.indexOf(who) + 1) % widget.voices.length];
  void select(int i) {
    index = i;
    final saved = approved['${cue.start}'];
    role = saved?['role'] ?? narrator;
    scene = saved?['scene'] ?? unknown;
    pause = saved?['pause'] ?? 0;
    voice = voiceFor(role);
    evidence = '';
  }

  Future<void> run(String message, Future<void> Function() work) async {
    if (busy) return;
    setState(() {
      busy = true;
      status = message;
    });
    try {
      await player?.stop();
      await work();
    } catch (e) {
      status = e.toString();
    } finally {
      if (mounted) {
        setState(() {
          busy = false;
          rendering = false;
        });
      }
    }
  }

  void updateCast() {
    final names = controller.text
        .split(RegExp(r'[,，、\s]+'))
        .where((s) => s.isNotEmpty)
        .toSet()
        .toList();
    if (names.length < 2 ||
        names.length > 4 ||
        names.any((n) => n.length > 20 || n == narrator || n == unknown)) {
      throw StateError('Enter 2–4 distinct character names.');
    }
    cast = names;
  }

  Future<void> suggest() async {
    updateCast();
    await save();
    model ??= await prepareDirector(widget.root);
    final prefix = widget.source.substring(0, widget.start + cue.start);
    final context = prefix.characters.takeLast(200).toString();
    final watch = Stopwatch()..start();
    final result = await direct(
      model!,
      context,
      cue.text.substring(1, cue.text.length - 1),
      cast,
    );
    final prior = cues.take(index).where((c) => c.dialogue).lastOrNull;
    final last = approved['${prior?.start}'];
    final explicit = attributed(prefix, cast, last?['role']);
    final proposed = explicit ?? result.speaker.label;
    role = cast.contains(proposed) ? proposed : narrator;
    voice = voiceFor(role);
    scene = result.scene.label;
    final carry =
        scene == unknown &&
        last != null &&
        last['scene'] != unknown &&
        !RegExp('離開|走出|轉眼|翌日|次日|來到|嚟到|行入').hasMatch(
          prefix.substring(widget.start + prior!.start + prior.text.length),
        );
    if (carry) scene = last['scene'];
    pause = 0;
    String describe(Evidence e) => '${e.label} ${(100 * e.score).round()}%';
    evidence =
        'd1 · ${describe(result.speaker)} · ${describe(result.scene)} · ${watch.elapsedMilliseconds} ms${explicit == null ? "" : "\nAttribution → $explicit"}${carry ? "\nPrevious scene → $scene" : ""}';
    status = 'Draft only. Check voice and pause before applying.';
  }

  Future<void> apply() async {
    final old = voices[role], before = approved['${cue.start}'];
    voices[role] = voice;
    approved['${cue.start}'] = {'role': role, 'scene': scene, 'pause': pause};
    try {
      await save();
    } catch (_) {
      if (old == null) {
        voices.remove(role);
      } else {
        voices[role] = old;
      }
      if (before == null) {
        approved.remove('${cue.start}');
      } else {
        approved['${cue.start}'] = before;
      }
      rethrow;
    }
    status = 'Saved. $role uses $voice throughout this book.';
  }

  Future<void> audio(bool preview) async {
    if (!await widget.engine.readStarted()) {
      throw StateError('System speech is busy.');
    }
    try {
      if (await cancel.exists()) await cancel.delete();
      setState(() => rendering = true);
      final parts = preview
          ? [(text: cue.text, voice: voice, pause: pause)]
          : plan(cues, approved, voices, fallback);
      final path = await synthesize(
        parts,
        widget.document!,
        '${widget.root.path}/reads',
        widget.generated,
        preview,
        cancel.path,
      );
      status = preview ? 'Playing draft' : 'Chapter saved in Saved reads.';
      player ??= AudioPlayer();
      await player!.play(DeviceFileSource(path));
    } finally {
      await widget.engine.readEnded();
    }
  }

  @override
  void dispose() {
    controller.dispose();
    player?.dispose();
    super.dispose();
  }

  Widget pick(
    String title,
    String selected,
    Iterable<String> values,
    ValueChanged<String> change,
  ) => DropdownButtonFormField<String>(
    key: ValueKey('$title-$index-$selected'),
    initialValue: selected,
    isExpanded: true,
    decoration: InputDecoration(labelText: title),
    items: [
      for (final v in values.toSet())
        DropdownMenuItem(
          value: v,
          child: Text(v, overflow: TextOverflow.ellipsis),
        ),
    ],
    onChanged: busy ? null : (v) => setState(() => change(v!)),
  );
  Widget review() => ListView(
    padding: const EdgeInsets.all(16),
    children: [
      Text(
        'CANTONESE  /  d1 600M     ·     ${approved.length} reviewed',
        style: Theme.of(context).textTheme.labelMedium,
      ),
      Text(
        cue.text,
        maxLines: 3,
        overflow: TextOverflow.ellipsis,
        style: Theme.of(context).textTheme.titleMedium,
      ),
      TextField(
        controller: controller,
        enabled: !busy,
        decoration: const InputDecoration(
          labelText: 'Cast · 2–4 names',
          hintText: '小雲、阿海',
        ),
        onSubmitted: (_) => run('Saving…', () async {
          updateCast();
          await save();
          status = 'Cast saved.';
        }),
      ),
      Wrap(
        spacing: 8,
        children: [
          OutlinedButton(
            onPressed: busy || !cue.dialogue
                ? null
                : () => run('Scoring locally…', suggest),
            child: const Text('Ask director'),
          ),
          TextButton(
            onPressed: busy || !cues.skip(index + 1).any((c) => c.dialogue)
                ? null
                : () => setState(
                    () => select(cues.indexWhere((c) => c.dialogue, index + 1)),
                  ),
            child: const Text('Next quote'),
          ),
        ],
      ),
      if (evidence.isNotEmpty) Text(evidence),
      pick('Speaker', role, [narrator, ...cast, role], (v) {
        role = v;
        voice = voiceFor(v);
      }),
      pick('Book voice for $role', voice, widget.voices, (v) => voice = v),
      pick('Scene · notes only', scene, scenes, (v) => scene = v),
      pick('Pause after line (ms)', '$pause', const [
        '0',
        '150',
        '300',
        '600',
        '900',
      ], (v) => pause = int.parse(v)),
      const SizedBox(height: 12),
      if (widget.document == null)
        const Text(
          'For audio, load a Cantonese model in the reader and choose a non-cloned voice.',
        ),
      Wrap(
        spacing: 8,
        children: [
          FilledButton(
            onPressed: busy ? null : () => run('Saving…', apply),
            child: const Text('Apply direction'),
          ),
          OutlinedButton(
            onPressed: busy || widget.document == null
                ? null
                : () => run('Preparing preview…', () => audio(true)),
            child: const Text('Speak draft'),
          ),
          OutlinedButton(
            onPressed: busy || widget.document == null
                ? null
                : () => run('Rendering approved voices…', () => audio(false)),
            child: const Text('Render chapter'),
          ),
          TextButton(
            onPressed: rendering
                ? () => cancel.writeAsString('stop')
                : busy
                ? null
                : () => player?.stop(),
            child: Text(rendering ? 'Cancel' : 'Stop'),
          ),
        ],
      ),
      if (busy) const LinearProgressIndicator(),
      Text(status),
    ],
  );
  @override
  Widget build(BuildContext context) {
    final list = ListView.builder(
      itemCount: cues.length,
      itemBuilder: (_, i) {
        final c = cues[i], saved = approved['${c.start}'];
        return ListTile(
          selected: i == index,
          selectedTileColor: Theme.of(context).colorScheme.secondaryContainer,
          title: Text(c.text),
          subtitle: Text(
            saved == null
                ? (c.dialogue ? 'Dialogue · unreviewed' : narrator)
                : "${saved['role']} · ${saved['scene']} · ${saved['pause']} ms",
          ),
          onTap: busy ? null : () => setState(() => select(i)),
        );
      },
    );
    return PopScope(
      canPop: !busy,
      child: Scaffold(
        appBar: AppBar(title: const Text('Immersive audiobook')),
        body: SafeArea(
          child: LayoutBuilder(
            builder: (_, box) => box.maxWidth >= 640
                ? Row(
                    children: [
                      Expanded(child: list),
                      const VerticalDivider(width: 1),
                      Expanded(child: review()),
                    ],
                  )
                : Column(
                    children: [
                      SizedBox(height: box.maxHeight * .3, child: list),
                      const Divider(height: 1),
                      Expanded(child: review()),
                    ],
                  ),
          ),
        ),
      ),
    );
  }
}
