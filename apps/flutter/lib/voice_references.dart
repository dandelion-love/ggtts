import 'dart:async';

import 'package:flutter/services.dart';

import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import 'app_strings.dart';
import 'voice_reference_store.dart';

const _gap = SizedBox(height: 16);
const _space = SizedBox(height: 28);
const referencePrompts = [
  '今日天氣咁好，不如我哋一齊去海邊行吓啦。',
  '我啱啱沖咗杯咖啡，你想唔想試吓？',
  '聽朝九點鐘，我喺地鐵站出口等你。',
];
String _seconds(Duration d) =>
    '${(d.inMilliseconds / 1000).toStringAsFixed(1)} s';

class _Wave extends CustomPainter {
  final Color color;
  _Wave(this.color);
  @override
  void paint(Canvas canvas, Size size) {
    final paint = Paint()
      ..strokeWidth = 3.7
      ..strokeCap = StrokeCap.round;
    for (var i = 0; i < 47; i++) {
      final x = i / 46, dx = 4 + x * (size.width - 8);
      final envelope = math.pow(math.sin(x * math.pi), 1.4);
      final h =
          1 +
          size.height *
              .44 *
              envelope *
              (.22 + .78 * math.pow(math.sin(i * .42 + .5), 2)) *
              (.75 + .25 * math.cos(i * 2.49));
      paint.color = color.withValues(alpha: .38 + .62 * math.sin(x * math.pi));
      canvas.drawLine(
        Offset(dx, size.height / 2 - h),
        Offset(dx, size.height / 2 + h),
        paint,
      );
    }
  }

  @override
  bool shouldRepaint(_Wave old) => old.color != color;
}

typedef PreparedVoice = ({String name, String path});

class VoiceReferencesPage extends StatefulWidget {
  const VoiceReferencesPage({
    super.key,
    required this.store,
    required this.sound,
  });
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
      final path = await const MethodChannel('ggtts/voice')
          .invokeMethod<String>('prepare', {
            'path': item.sample.path,
            'transcript': item.transcript,
          });
      if (path == null || path.isEmpty) {
        throw StateError('Missing prepared voice');
      }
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

  Future<void> open(bool guided, [VoiceReference? existing]) async {
    if (preparing != null) return;
    final sound = widget.sound();
    final result = await Navigator.of(context).push<String>(
      MaterialPageRoute(
        builder: (_) => ReferenceEditor(
          guided: guided,
          existing: existing,
          store: widget.store,
          sound: sound,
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
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(22),
          ),
          child: ListTile(
            contentPadding: const EdgeInsets.symmetric(
              vertical: 11,
              horizontal: 16,
            ),
            leading: CircleAvatar(
              backgroundColor: guided ? c.primary : c.secondaryContainer,
              foregroundColor: guided ? c.onPrimary : c.onSecondaryContainer,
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
        title: Text(appStrings(context).referenceLibrary),
        centerTitle: false,
      ),
      body: SafeArea(
        child: Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 560),
            child: ListView(
              padding: const EdgeInsets.fromLTRB(20, 12, 20, 32),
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
                ] else
                  Container(
                    padding: const EdgeInsets.all(24),
                    decoration: BoxDecoration(
                      color: c.primaryContainer,
                      borderRadius: BorderRadius.circular(32),
                    ),
                    child: Column(
                      children: [
                        SizedBox(
                          height: 88,
                          width: 280,
                          child: CustomPaint(painter: _Wave(c.primary)),
                        ),
                        const SizedBox(height: 10),
                        Text(
                          appStrings(context).referenceAdd,
                          style: t.headlineMedium?.copyWith(
                            color: c.onPrimaryContainer,
                            fontWeight: FontWeight.w600,
                          ),
                        ),
                        const SizedBox(height: 8),
                        Text(
                          appStrings(context).referenceIntro,
                          textAlign: TextAlign.center,
                          style: t.bodyLarge?.copyWith(
                            color: c.onPrimaryContainer,
                          ),
                        ),
                      ],
                    ),
                  ),
                _space,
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
  final VoiceReference? existing;
  final VoiceStore store;
  final ReferenceAudio sound;
  const ReferenceEditor({
    super.key,
    required this.guided,
    required this.store,
    required this.sound,
    this.existing,
  });
  @override
  State<ReferenceEditor> createState() => _SetupState();
}

class _SetupState extends State<ReferenceEditor> with WidgetsBindingObserver {
  late final words = TextEditingController(
    text:
        widget.existing?.transcript ??
        (widget.guided ? referencePrompts.first : ''),
  );
  final name = TextEditingController();
  late VoiceSample? sample = widget.existing?.sample;
  bool busy = false,
      playing = false,
      recording = false,
      review = false,
      confirmed = false;
  String? error;
  int promptIndex = 0;
  final watch = Stopwatch();
  Timer? timer;
  @override
  void initState() {
    super.initState();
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
        sample != null && words.text.trim().isNotEmpty && !recording && !busy;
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
        labelText: appStrings(context).referenceTranscript,
        alignLabelWithHint: true,
        hintText: appStrings(context).referenceType,
        helperText: appStrings(context).referenceCheck,
        helperMaxLines: 2,
      ),
    );
    final player = Card.filled(
      margin: EdgeInsets.zero,
      color: c.secondaryContainer,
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
          title: Text(title),
          leading: BackButton(onPressed: busy || recording ? null : back),
          automaticallyImplyLeading: false,
        ),
        body: SafeArea(
          child: Center(
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 560),
              child: ListView(
                padding: const EdgeInsets.fromLTRB(22, 8, 22, 32),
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
                      style: t.headlineMedium,
                    ),
                    const SizedBox(height: 8),
                    Text(appStrings(context).referenceQuiet),
                    _space,
                    Container(
                      decoration: BoxDecoration(
                        color: c.primaryContainer,
                        borderRadius: BorderRadius.circular(24),
                      ),
                      padding: const EdgeInsets.fromLTRB(20, 22, 20, 12),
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
                              color: c.onPrimaryContainer,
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
                              label: Text(appStrings(context).referenceAnother),
                            ),
                        ],
                      ),
                    ),
                    _space,
                    if (sample != null && !recording) ...[player, _gap],
                    if (recording) ...[
                      Center(
                        child: Text(
                          _seconds(watch.elapsed),
                          style: t.headlineMedium,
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
                      style: t.headlineMedium,
                    ),
                    const SizedBox(height: 8),
                    Text(appStrings(context).referenceLanguage),
                    _space,
                    transcript,
                    _space,
                    if (sample != null) ...[player, _gap],
                    OutlinedButton.icon(
                      style: OutlinedButton.styleFrom(
                        minimumSize: const Size(0, 60),
                      ),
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
