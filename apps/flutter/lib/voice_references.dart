import 'dart:async';

import 'package:clock/clock.dart';
import 'package:flutter/services.dart';

import 'package:material_ui/material_ui.dart';

import 'app_strings.dart';
import 'pinned_voices.dart';
import 'voice_reference_store.dart';

const _gap = SizedBox(height: 16);
const _space = SizedBox(height: 20);
const referencePrompts = [
  '今日天氣咁好，不如我哋一齊去海邊行吓啦。',
  '我啱啱沖咗杯咖啡，你想唔想試吓？',
  '聽朝九點鐘，我喺地鐵站出口等你。',
];
String _seconds(Duration d) =>
    '${(d.inMilliseconds / 1000).toStringAsFixed(1)} s';

/// What the voice selector offers for a loaded model, from its capabilities
/// and options schema alone, never its engine name (#1314): its built-in
/// speakers (`capabilities.speaker_names`), the saved clip voices when it
/// declares references (`capabilities.reference`), and, for a model with no
/// speakers that takes a read seed, its generated voice.
({List<String> speakers, bool clips, bool generated}) voiceChoicesOf(
  Map<String, Object?>? caps, {
  required bool seedAvailable,
}) {
  final speakers =
      (caps?['speaker_names'] as List?)?.whereType<String>().toList() ??
      <String>[];
  return (
    speakers: speakers,
    clips: caps?['reference'] is Map,
    generated: caps != null && speakers.isEmpty && seedAvailable,
  );
}

/// Prepare a saved reference for the loaded engine, as Manage voices does:
/// [prepare] for an engine that clones from the clip itself, else the
/// platform's Qwen3-TTS encoder. Returns the prepared voice's path.
Future<String> prepareVoiceReference(
  VoiceReference item,
  Future<String?> Function(VoiceReference)? prepare,
) async {
  final path = prepare != null
      ? await prepare(item)
      : await const MethodChannel('ggtts/voice').invokeMethod<String>(
          'prepare',
          {'path': item.sample.path, 'transcript': item.transcript},
        );
  if (path == null || path.isEmpty) {
    throw StateError('Missing prepared voice');
  }
  return path;
}

/// The reader and its interactive catalog share the same menu and selection rules.
class ReaderVoicePicker extends StatelessWidget {
  const ReaderVoicePicker({
    super.key,
    this.speaker,
    this.cloneName,
    required this.voiceOptions,
    required this.speakerAvailable,
    required this.busy,
    required this.onManage,
    required this.onSpeaker,
    this.pinned = const [],
    this.pinnedChoice,
    this.onPinned,
    this.clips = const [],
    this.onClip,
    this.generated = false,
    this.generatedSeed,
  });

  static const _cloneChoice = '\u0000icl';
  static const _pinPrefix = '\u0000pin:';
  static const _clipPrefix = '\u0000clip:';
  final String? speaker, cloneName;
  final List<String> voiceOptions;
  final bool speakerAvailable, busy;
  final VoidCallback onManage;
  final ValueChanged<String> onSpeaker;

  /// The loaded model's pinned voices (#1308), listed after its speakers.
  final List<PinnedVoice> pinned;
  final PinnedVoice? pinnedChoice;
  final ValueChanged<PinnedVoice>? onPinned;

  /// The saved clip voices the loaded model can clone from (#1314), listed
  /// after its speakers; the one in use is the clone choice instead.
  final List<VoiceReference> clips;
  final ValueChanged<VoiceReference>? onClip;

  /// Whether the model reads with a voice its seed makes, and no speaker:
  /// the empty choice is then "Generated · seed N", with [generatedSeed].
  final bool generated;
  final int? generatedSeed;

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    final defaultLabel = !generated
        ? strings.readerModelDefault
        : generatedSeed == null
        ? strings.readerGeneratedDefault
        : strings.readerGeneratedSeed(generatedSeed!);
    final listed = [
      for (final (i, clip) in clips.indexed)
        if (clip.name != cloneName) (i, clip),
    ];
    final colors = Theme.of(context).colorScheme;
    final type = Theme.of(context).textTheme;
    return DropdownButtonFormField<String>(
      key: const Key('voice'),
      initialValue: pinned.contains(pinnedChoice)
          ? '$_pinPrefix${pinned.indexOf(pinnedChoice!)}'
          : cloneName != null
          ? _cloneChoice
          : speaker ?? '',
      isExpanded: true,
      itemHeight: null,
      decoration: InputDecoration(
        labelText: strings.readerVoice,
        labelStyle: TextStyle(color: colors.onSurfaceVariant),
        filled: true,
        fillColor: colors.surface,
        border: const OutlineInputBorder(),
        isDense: true,
      ),
      selectedItemBuilder: (context) => [
        if (cloneName != null)
          Align(
            alignment: Alignment.centerLeft,
            child: Text(cloneName!, overflow: TextOverflow.ellipsis),
          ),
        for (final name in voiceOptions)
          Align(
            alignment: Alignment.centerLeft,
            child: Text(
              name.isEmpty ? defaultLabel : name,
              style: TextStyle(color: colors.onSurface),
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
            ),
          ),
        for (final (_, clip) in listed)
          Align(
            alignment: Alignment.centerLeft,
            child: Text(
              clip.name,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
            ),
          ),
        for (final pin in pinned)
          Align(
            alignment: Alignment.centerLeft,
            child: Text(
              strings.readerPinnedVoice(pin.name),
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
            ),
          ),
        const SizedBox.shrink(),
      ],
      items: [
        if (cloneName != null)
          DropdownMenuItem<String>(
            value: _cloneChoice,
            child: Text(cloneName!, overflow: TextOverflow.ellipsis),
          ),
        for (final name in voiceOptions)
          DropdownMenuItem<String>(
            key: name.isEmpty ? const Key('default_voice') : null,
            value: name,
            enabled:
                speakerAvailable ||
                (name.isEmpty && (cloneName != null || generated)),
            child: Text(name.isEmpty ? defaultLabel : name),
          ),
        for (final (i, clip) in listed)
          DropdownMenuItem<String>(
            key: Key('clip_voice_$i'),
            value: '$_clipPrefix$i',
            enabled: onClip != null,
            child: Row(
              children: [
                Icon(Icons.mic_none, size: 18, color: colors.onSurfaceVariant),
                const SizedBox(width: 8),
                Expanded(
                  child: Text(clip.name, overflow: TextOverflow.ellipsis),
                ),
              ],
            ),
          ),
        for (final (i, pin) in pinned.indexed)
          DropdownMenuItem<String>(
            key: Key('pinned_voice_$i'),
            value: '$_pinPrefix$i',
            child: Text(
              strings.readerPinnedVoice(pin.name),
              overflow: TextOverflow.ellipsis,
            ),
          ),
        // null is an action, distinct from the empty model-default speaker.
        DropdownMenuItem<String>(
          key: const Key('manage_voices'),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              const Divider(height: 12),
              Padding(
                padding: const EdgeInsets.symmetric(vertical: 10),
                child: Row(
                  children: [
                    Icon(Icons.add_circle_outline, color: colors.primary),
                    const SizedBox(width: 10),
                    Expanded(
                      child: Text(
                        strings.referenceManage,
                        style: type.titleSmall?.copyWith(color: colors.primary),
                      ),
                    ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ],
      onChanged: busy
          ? null
          : (value) {
              if (value == null) {
                onManage();
              } else if (value.startsWith(_clipPrefix)) {
                final i = int.parse(value.substring(_clipPrefix.length));
                onClip?.call(clips[i]);
              } else if (value.startsWith(_pinPrefix)) {
                final i = int.parse(value.substring(_pinPrefix.length));
                onPinned?.call(pinned[i]);
              } else if (value != _cloneChoice) {
                onSpeaker(value);
              }
            },
    );
  }
}

typedef PreparedVoice = ({String name, String path});

class VoiceReferencesPage extends StatefulWidget {
  const VoiceReferencesPage({
    super.key,
    required this.store,
    required this.sound,
    this.prepareVoice,
    this.startGuided,
    this.initialDraft,
    this.transcriptRequired = true,
  });

  /// Whether a new reference must say what is spoken in its clip: false for
  /// an engine that clones from a clip alone.
  final bool transcriptRequired;
  final Future<String?> Function(VoiceReference)? prepareVoice;
  final bool? startGuided;
  final VoiceReference? initialDraft;
  final VoiceStore store;
  final ReferenceAudio Function() sound;
  @override
  State<VoiceReferencesPage> createState() => _LibraryState();
}

class _LibraryState extends State<VoiceReferencesPage> {
  List<VoiceReference> items = [];
  VoiceReference? preparing;

  Future<void> use(VoiceReference item) async {
    if (preparing != null) return;
    setState(() => preparing = item);
    try {
      final path = await prepareVoiceReference(item, widget.prepareVoice);
      if (mounted) Navigator.of(context).pop((name: item.name, path: path));
    } catch (_) {
      if (!mounted) return;
      setState(() => preparing = null);
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(content: Text(appStrings(context).referencePrepareFailed)),
      );
    }
  }

  @override
  void initState() {
    super.initState();
    refresh();
    final guided = widget.startGuided;
    if (guided != null) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) open(guided, null, widget.initialDraft);
      });
    }
  }

  Future<void> refresh() async {
    try {
      final all = await widget.store.list();
      if (mounted) setState(() => items = all);
    } catch (_) {
      if (!mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(content: Text(appStrings(context).referenceError)),
      );
    }
  }

  Future<void> open(
    bool guided, [
    VoiceReference? existing,
    VoiceReference? draft,
  ]) async {
    if (preparing != null) return;
    final sound = widget.sound();
    final result = await Navigator.of(context).push<String>(
      MaterialPageRoute(
        builder: (_) => ReferenceEditor(
          guided: guided,
          existing: existing,
          draft: draft,
          store: widget.store,
          sound: sound,
          transcriptRequired: widget.transcriptRequired,
        ),
      ),
    );
    if (result == null || !mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(result)));
    await refresh();
  }

  @override
  Widget build(BuildContext context) {
    final c = Theme.of(context).colorScheme, t = Theme.of(context).textTheme;
    Widget option(IconData icon, String title, String sub, bool guided) =>
        Card.filled(
          margin: EdgeInsets.zero,
          color: c.surfaceContainer,
          clipBehavior: Clip.antiAlias,
          child: ListTile(
            contentPadding: const EdgeInsets.symmetric(
              vertical: 11,
              horizontal: 16,
            ),
            leading: CircleAvatar(
              backgroundColor: c.secondaryContainer,
              foregroundColor: c.onSecondaryContainer,
              child: Icon(icon),
            ),
            title: Text(title, style: t.titleMedium),
            subtitle: Text(sub),
            trailing: const Icon(Icons.chevron_right_rounded),
            onTap: () => open(guided),
          ),
        );
    return Scaffold(
      appBar: AppBar(
        backgroundColor: c.surfaceContainer,
        title: Text(appStrings(context).referenceLibrary),
        centerTitle: false,
      ),
      body: SafeArea(
        child: Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 560),
            child: ListView(
              padding: const EdgeInsets.fromLTRB(16, 16, 16, 32),
              children: [
                if (items.isNotEmpty) ...[
                  Text(
                    appStrings(context).referenceSaved,
                    style: t.titleMedium,
                  ),
                  for (final p in items)
                    ListTile(
                      contentPadding: EdgeInsets.zero,
                      leading: const Icon(Icons.graphic_eq_rounded),
                      title: Text(p.name),
                      subtitle: Text(
                        '${_seconds(p.sample.length)} · ${appStrings(context).referenceOnly}',
                      ),
                      trailing: preparing == p
                          ? const SizedBox.square(
                              dimension: 24,
                              child: CircularProgressIndicator(),
                            )
                          : TextButton(
                              onPressed: preparing == null
                                  ? () => use(p)
                                  : null,
                              child: Text(appStrings(context).referenceUse),
                            ),
                      onTap: () => open(false, p),
                    ),
                ] else ...[
                  Text(appStrings(context).referenceAdd, style: t.titleLarge),
                  const SizedBox(height: 8),
                  Text(appStrings(context).referenceIntro, style: t.bodyLarge),
                ],
                _gap,
                option(
                  Icons.mic_rounded,
                  appStrings(context).referenceRecord,
                  appStrings(context).referenceReadPrompt,
                  true,
                ),
                const SizedBox(height: 10),
                option(
                  Icons.audio_file_outlined,
                  appStrings(context).referenceImport,
                  appStrings(context).referenceImportHint,
                  false,
                ),
                _gap,
                Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Icon(
                      Icons.lock_outline_rounded,
                      size: 19,
                      color: c.onSurfaceVariant,
                    ),
                    const SizedBox(width: 10),
                    Expanded(
                      child: Text(
                        appStrings(context).referencePrivacy,
                        style: t.bodyMedium?.copyWith(
                          color: c.onSurfaceVariant,
                        ),
                      ),
                    ),
                  ],
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class ReferenceEditor extends StatefulWidget {
  final bool guided;
  final VoiceReference? existing, draft;
  final VoiceStore store;
  final ReferenceAudio sound;
  const ReferenceEditor({
    super.key,
    required this.guided,
    required this.store,
    required this.sound,
    this.existing,
    this.draft,
    this.transcriptRequired = true,
  });
  final bool transcriptRequired;
  @override
  State<ReferenceEditor> createState() => _SetupState();
}

class _SetupState extends State<ReferenceEditor> with WidgetsBindingObserver {
  late final words = TextEditingController(
    text:
        widget.draft?.transcript ??
        widget.existing?.transcript ??
        (widget.guided ? referencePrompts.first : ''),
  );
  final name = TextEditingController();
  late VoiceSample? sample = widget.draft?.sample ?? widget.existing?.sample;
  bool busy = false,
      playing = false,
      recording = false,
      review = false,
      confirmed = false;
  String? error;
  int promptIndex = 0;
  // From package:clock, so that a test's own time moves it too.
  final watch = clock.stopwatch();
  Timer? timer;
  @override
  void initState() {
    super.initState();
    review = widget.draft != null;
    WidgetsBinding.instance.addObserver(this);
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    if (state == AppLifecycleState.paused && !busy) {
      if (recording) {
        toggleMic();
      } else if (playing) {
        listen();
      }
    }
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    timer?.cancel();
    words.dispose();
    name.dispose();
    unawaited(widget.sound.close());
    super.dispose();
  }

  Future<void> guard(Future<void> Function() action) async {
    if (busy || !mounted) return;
    setState(() {
      busy = true;
      error = null;
    });
    try {
      await action();
    } on FormatException catch (e) {
      if (!mounted) return;
      error = switch (e.message) {
        'format' => appStrings(context).referenceUnsupported,
        'size' => appStrings(context).referenceTooLarge,
        'preview' => appStrings(context).referencePreviewUnavailable,
        'invalid:wav' => appStrings(context).referenceInvalidHeader('WAV'),
        'invalid:flac' => appStrings(context).referenceInvalidHeader('FLAC'),
        _ => appStrings(context).referenceInvalid,
      };
    } catch (_) {
      if (!mounted) return;
      error = appStrings(context).referenceError;
    } finally {
      if (mounted) setState(() => busy = false);
    }
  }

  Future<void> quiet() async {
    await widget.sound.silence();
    playing = false;
  }

  void listen() => guard(() async {
    if (playing) {
      await quiet();
      return;
    }
    playing = true;
    try {
      await widget.sound.play(sample!, () {
        if (mounted) setState(() => playing = false);
      });
    } catch (_) {
      playing = false;
      rethrow;
    }
  });
  void toggleMic() => guard(() async {
    if (recording) {
      timer?.cancel();
      watch.stop();
      recording = false;
      sample = await widget.sound.stop();
      confirmed = false;
    } else {
      await quiet();
      if (!await widget.sound.start()) {
        if (!mounted) return;
        error = appStrings(context).referencePermission;
        return;
      }
      if (!mounted) return;
      recording = true;
      watch
        ..reset()
        ..start();
      timer = Timer.periodic(const Duration(milliseconds: 100), (_) {
        if (watch.elapsed.inSeconds >= 30) {
          toggleMic();
        } else if (mounted) {
          setState(() {});
        }
      });
    }
  });
  void pick() => guard(() async {
    await quiet();
    final s = await widget.sound.pick();
    if (s != null) {
      sample = s;
      confirmed = false;
    }
  });
  void save() => guard(() async {
    await quiet();
    final p = VoiceReference(name.text.trim(), words.text.trim(), sample!);
    await widget.store.save(p);
    if (mounted) Navigator.pop(context, appStrings(context).referenceSuccess);
  });
  void remove() => guard(() async {
    await quiet();
    if (!mounted) return;
    final yes = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: Text(appStrings(context).referenceAskDelete),
        content: Text(appStrings(context).referenceDeleteInfo),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(ctx, false),
            child: Text(appStrings(context).referenceCancel),
          ),
          TextButton(
            onPressed: () => Navigator.pop(ctx, true),
            child: Text(appStrings(context).referenceDelete),
          ),
        ],
      ),
    );
    if (yes == true) {
      await widget.store.remove(widget.existing!);
      if (mounted) Navigator.pop(context, appStrings(context).referenceDeleted);
    }
  });
  void back() {
    if (review) {
      setState(() {
        review = false;
        confirmed = false;
        error = null;
      });
    } else {
      Navigator.of(context).pop();
    }
  }

  @override
  Widget build(BuildContext context) {
    final c = Theme.of(context).colorScheme, t = Theme.of(context).textTheme;
    final existing = widget.existing;
    final canContinue =
        sample != null &&
        (!widget.transcriptRequired || words.text.trim().isNotEmpty) &&
        !recording &&
        !busy;
    final title =
        existing?.name ??
        (review
            ? appStrings(context).referenceReview
            : widget.guided
            ? appStrings(context).referenceRecord
            : appStrings(context).referenceImport);
    final transcript = TextField(
      controller: words,
      minLines: 3,
      maxLines: 6,
      onChanged: (_) => setState(() => confirmed = false),
      decoration: InputDecoration(
        border: const OutlineInputBorder(),
        labelText: appStrings(context).referenceTranscript,
        alignLabelWithHint: true,
        hintText: appStrings(context).referenceType,
        helperText: widget.transcriptRequired
            ? appStrings(context).referenceCheck
            : appStrings(context).referenceTranscriptOptional,
        helperMaxLines: 2,
      ),
    );
    final player = Card.filled(
      margin: EdgeInsets.zero,
      color: c.surfaceContainer,
      child: ListTile(
        contentPadding: const EdgeInsets.fromLTRB(10, 6, 18, 6),
        leading: IconButton.filled(
          tooltip: playing
              ? appStrings(context).referenceStop
              : appStrings(context).referencePlay,
          onPressed: busy ? null : listen,
          icon: Icon(
            playing ? Icons.stop_rounded : Icons.play_arrow_rounded,
            color: c.onPrimary,
          ),
        ),
        title: Text(
          playing
              ? appStrings(context).referencePlaying
              : appStrings(context).referenceAudio,
        ),
        trailing: Text(sample == null ? '' : _seconds(sample!.length)),
      ),
    );
    return PopScope(
      canPop: !busy && !recording && !review,
      onPopInvokedWithResult: (didPop, _) {
        if (!didPop && !busy && !recording && review) back();
      },
      child: Scaffold(
        appBar: AppBar(
          backgroundColor: c.surfaceContainer,
          title: Text(title),
          leading: BackButton(onPressed: busy || recording ? null : back),
          automaticallyImplyLeading: false,
        ),
        body: SafeArea(
          child: Center(
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 560),
              child: ListView(
                padding: const EdgeInsets.fromLTRB(16, 16, 16, 32),
                children: [
                  if (existing == null) ...[
                    LinearProgressIndicator(
                      value: review ? 1 : .5,
                      borderRadius: BorderRadius.circular(8),
                      minHeight: 6,
                    ),
                    _gap,
                    Text(
                      review
                          ? appStrings(context).referenceStepTwo
                          : appStrings(context).referenceStepOne,
                      style: t.labelLarge?.copyWith(color: c.primary),
                    ),
                    _space,
                  ],
                  if (existing != null) ...[
                    player,
                    _space,
                    Text(
                      appStrings(context).referenceTranscript,
                      style: t.titleMedium,
                    ),
                    _gap,
                    SelectableText(existing.transcript, style: t.titleLarge),
                    _space,
                    Text(appStrings(context).referenceUnavailable),
                    _space,
                    OutlinedButton.icon(
                      onPressed: busy ? null : remove,
                      icon: const Icon(Icons.delete_outline),
                      label: Text(appStrings(context).referenceRemove),
                    ),
                  ] else if (review) ...[
                    player,
                    _gap,
                    TextField(
                      controller: name,
                      textCapitalization: TextCapitalization.words,
                      onChanged: (_) => setState(() {}),
                      decoration: InputDecoration(
                        border: const OutlineInputBorder(),
                        labelText: appStrings(context).referenceName,
                        hintText: appStrings(context).referenceNameHint,
                      ),
                    ),
                    _space,
                    transcript,
                    _gap,
                    CheckboxListTile(
                      contentPadding: EdgeInsets.zero,
                      controlAffinity: ListTileControlAffinity.leading,
                      value: confirmed,
                      onChanged: (v) => setState(() => confirmed = v ?? false),
                      title: Text(appStrings(context).referenceConsent),
                    ),
                    _gap,
                    Text(
                      appStrings(context).referenceSaveHint,
                      style: t.bodyMedium?.copyWith(color: c.onSurfaceVariant),
                    ),
                  ] else if (widget.guided) ...[
                    Text(
                      appStrings(context).referenceRead,
                      style: t.titleLarge,
                    ),
                    const SizedBox(height: 8),
                    Text(appStrings(context).referenceQuiet),
                    _space,
                    Card.filled(
                      margin: EdgeInsets.zero,
                      color: c.surfaceContainer,
                      child: Padding(
                        padding: const EdgeInsets.fromLTRB(16, 16, 16, 8),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              words.text,
                              locale: const Locale.fromSubtags(
                                languageCode: 'zh',
                                scriptCode: 'Hant',
                                countryCode: 'HK',
                              ),
                              style: t.headlineSmall?.copyWith(
                                height: 1.55,
                                color: c.onSurface,
                              ),
                            ),
                            const SizedBox(height: 8),
                            if (sample == null && !recording)
                              TextButton.icon(
                                onPressed: busy
                                    ? null
                                    : () => setState(() {
                                        promptIndex =
                                            (promptIndex + 1) %
                                            referencePrompts.length;
                                        words.text =
                                            referencePrompts[promptIndex];
                                      }),
                                icon: const Icon(Icons.refresh),
                                label: Text(
                                  appStrings(context).referenceAnother,
                                ),
                              ),
                          ],
                        ),
                      ),
                    ),
                    _gap,
                    if (sample != null && !recording) ...[player, _gap],
                    if (recording) ...[
                      Center(
                        child: Text(
                          _seconds(watch.elapsed),
                          style: t.titleLarge,
                        ),
                      ),
                      _gap,
                      LinearProgressIndicator(
                        value: (watch.elapsedMilliseconds / 30000).clamp(0, 1),
                        color: c.error,
                      ),
                      _gap,
                    ],
                    Center(
                      child: IconButton.filled(
                        tooltip: recording
                            ? appStrings(context).referenceFinish
                            : sample == null
                            ? appStrings(context).referenceBegin
                            : appStrings(context).referenceRetry,
                        style: IconButton.styleFrom(
                          fixedSize: const Size.square(82),
                          backgroundColor: recording ? c.error : c.primary,
                          foregroundColor: recording ? c.onError : c.onPrimary,
                        ),
                        onPressed: busy ? null : toggleMic,
                        icon: Icon(
                          recording ? Icons.stop_rounded : Icons.mic_rounded,
                          size: 36,
                        ),
                      ),
                    ),
                    const SizedBox(height: 10),
                    Center(
                      child: Text(
                        recording
                            ? appStrings(context).referenceLimit
                            : sample == null
                            ? appStrings(context).referenceTap
                            : appStrings(context).referenceRetry,
                        style: t.titleSmall,
                      ),
                    ),
                  ] else ...[
                    Text(
                      appStrings(context).referenceSaid,
                      style: t.titleLarge,
                    ),
                    const SizedBox(height: 8),
                    Text(appStrings(context).referenceLanguage),
                    _space,
                    transcript,
                    _space,
                    if (sample != null) ...[player, _gap],
                    OutlinedButton.icon(
                      onPressed: busy ? null : pick,
                      icon: const Icon(Icons.folder_open_rounded),
                      label: Text(
                        sample == null
                            ? appStrings(context).referenceChoose
                            : appStrings(context).referenceReplace,
                      ),
                    ),
                    const SizedBox(height: 10),
                    Text(
                      appStrings(context).referenceFormats,
                      textAlign: TextAlign.center,
                      style: t.bodySmall,
                    ),
                    _space,
                    Row(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Icon(Icons.tips_and_updates_outlined, color: c.primary),
                        const SizedBox(width: 12),
                        Expanded(child: Text(appStrings(context).referenceTip)),
                      ],
                    ),
                  ],
                  if (sample != null &&
                      !recording &&
                      existing == null &&
                      (sample!.length.inMilliseconds < 2000 ||
                          sample!.length.inSeconds > 15)) ...[
                    _gap,
                    Text(appStrings(context).referenceLength),
                  ],
                  if (error != null) ...[
                    _gap,
                    Semantics(
                      liveRegion: true,
                      child: Text(error!, style: TextStyle(color: c.error)),
                    ),
                  ],
                  if (existing == null && !recording) ...[
                    _space,
                    FilledButton.icon(
                      onPressed: !canContinue
                          ? null
                          : review
                          ? (confirmed && name.text.trim().isNotEmpty
                                ? save
                                : null)
                          : () => guard(() async {
                              await quiet();
                              review = true;
                            }),
                      icon: Icon(
                        review
                            ? Icons.save_outlined
                            : Icons.arrow_forward_rounded,
                      ),
                      label: Text(
                        review
                            ? appStrings(context).referenceSave
                            : appStrings(context).referenceContinue,
                      ),
                    ),
                  ],
                  if (busy && existing == null) ...[
                    _gap,
                    const Center(child: CircularProgressIndicator()),
                  ],
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// The clip voice a load leaves selected (#1258). A clip voice is prepared for
/// one engine family ([cloneEngine]), so a load of another family sets it aside
/// and the reader falls back to the model's default voice; a later load of the
/// family it was prepared for selects it again, unless the reader chose another
/// voice in between (which clears [parked]). An unknown [loadedFamily] keeps the
/// selection as it is.
typedef CloneSelection = ({
  PreparedVoice? clone,
  String cloneEngine,
  PreparedVoice? parked,

  /// The clip voice set aside by this load, for the one-line notice.
  PreparedVoice? setAside,

  /// The clip voice this load selected again.
  PreparedVoice? restored,
});

CloneSelection cloneAfterLoad({
  required PreparedVoice? clone,
  required String cloneEngine,
  required PreparedVoice? parked,
  required String? loadedFamily,
}) {
  if (loadedFamily == null) {
    return (
      clone: clone,
      cloneEngine: cloneEngine,
      parked: parked,
      setAside: null,
      restored: null,
    );
  }
  if (clone != null && cloneEngine != loadedFamily) {
    return (
      clone: null,
      cloneEngine: cloneEngine,
      parked: clone,
      setAside: clone,
      restored: null,
    );
  }
  if (clone == null && parked != null && cloneEngine == loadedFamily) {
    return (
      clone: parked,
      cloneEngine: cloneEngine,
      parked: null,
      setAside: null,
      restored: parked,
    );
  }
  return (
    clone: clone,
    cloneEngine: cloneEngine,
    parked: parked,
    setAside: null,
    restored: null,
  );
}
