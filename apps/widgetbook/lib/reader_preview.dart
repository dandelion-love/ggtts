import 'dart:async';
import 'dart:io';

import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/app_strings.dart';
import 'package:ggtts_app/completed_read_player.dart';
import 'package:ggtts_app/read_progress.dart';
import 'package:ggtts_app/reader_dock.dart';

import 'preview_audio.dart';
import 'preview_frame.dart';

part 'reader.g.dart';

enum _ReadPhase { input, preparing, active, stopping, stopped, completed }

enum _ReadMode { speak, render }

class ReaderPreview extends StatefulWidget {
  const ReaderPreview({super.key, required this.scenario});

  final ReaderScenario scenario;

  @override
  State<ReaderPreview> createState() => _ReaderPreviewState();
}

class _ReaderPreviewState extends State<ReaderPreview> {
  static const _passage =
      'The ferry crossed the harbour as the lights came on.';
  static const _hkPassage = '渡輪駛過維港，兩岸嘅燈慢慢亮起。';
  static const _pieces = 4;

  final _text = TextEditingController();
  final _player = GlobalKey<CompletedReadPlayerState>();
  Directory? _fixtureDir;
  String? _fixturePath;
  Timer? _timer;
  _ReadPhase _phase = _ReadPhase.input;
  _ReadMode _mode = _ReadMode.speak;
  int _piece = 0;
  bool _paused = false;
  bool _failNextPlayback = false;
  bool _retiringPlayer = false;

  /// The finished read is in Saved reads.
  bool _kept = false;
  Locale? _locale;

  bool get _busy => switch (_phase) {
    _ReadPhase.preparing || _ReadPhase.active || _ReadPhase.stopping => true,
    _ => _retiringPlayer,
  };

  bool get _silent => _mode == _ReadMode.render;

  String get _sample => _locale?.languageCode == 'zh' ? _hkPassage : _passage;

  @override
  void initState() {
    super.initState();
    switch (widget.scenario) {
      case ReaderScenario.input:
        break;
      case ReaderScenario.speak:
        _begin(_ReadMode.speak);
      case ReaderScenario.render:
        _begin(_ReadMode.render);
      case ReaderScenario.completedSpeak:
        _complete();
      case ReaderScenario.completedRender:
        _mode = _ReadMode.render;
        _complete();
      case ReaderScenario.stop:
        _phase = _ReadPhase.active;
      case ReaderScenario.playbackError:
        _failNextPlayback = true;
        _complete();
    }
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final firstLocale = _locale == null;
    _locale = Localizations.localeOf(context);
    if (firstLocale && widget.scenario != ReaderScenario.input) {
      _text.text = _sample;
    }
  }

  void _complete() {
    // The production widget checks that a readable file exists before it
    // creates the injected backend. The backend never reads these bytes.
    final dir = _fixtureDir ??= Directory.systemTemp.createTempSync(
      'ggtts-widgetbook-',
    );
    _fixturePath ??= (File(
      '${dir.path}/preview.fixture',
    )..writeAsBytesSync(previewClip)).path;
    _phase = _ReadPhase.completed;
    _kept = false;
  }

  Future<void> _start(_ReadMode mode) async {
    if (_busy) return;
    if (_player.currentState case final player?) {
      setState(() => _retiringPlayer = true);
      await player.interrupt();
      if (!mounted) return;
      _retiringPlayer = false;
    }
    setState(() => _begin(mode));
  }

  void _begin(_ReadMode mode) {
    _timer?.cancel();
    _mode = mode;
    _piece = 0;
    _paused = false;
    _phase = _ReadPhase.preparing;
    _timer = Timer(const Duration(milliseconds: 900), () {
      setState(() => _phase = _ReadPhase.active);
      _runPieces();
    });
  }

  void _runPieces() {
    _timer = Timer.periodic(const Duration(milliseconds: 1500), (timer) {
      setState(() {
        _piece += 1;
        if (_piece == _pieces) {
          timer.cancel();
          _complete();
        }
      });
    });
  }

  void _togglePause() {
    setState(() => _paused = !_paused);
    if (_paused) {
      _timer?.cancel();
    } else {
      _runPieces();
    }
  }

  void _stop() {
    _timer?.cancel();
    setState(() => _phase = _ReadPhase.stopping);
    _timer = Timer(const Duration(milliseconds: 600), () {
      setState(() => _phase = _ReadPhase.stopped);
    });
  }

  void _keep() => setState(() => _kept = true);

  Future<void> _discard() async {
    await _player.currentState?.interrupt();
    if (mounted) setState(() => _phase = _ReadPhase.input);
  }

  CompletedReadAudio _createAudio() {
    final fail = _failNextPlayback;
    _failNextPlayback = false;
    return PreviewAudio(failOpen: fail);
  }

  @override
  void dispose() {
    _timer?.cancel();
    _text.dispose();
    _fixtureDir?.deleteSync(recursive: true);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    final theme = Theme.of(context);
    final colors = theme.colorScheme;
    final status = switch (_phase) {
      _ReadPhase.input => null,
      _ReadPhase.preparing =>
        _silent ? strings.readerPreparingRender : strings.readerFirstAudio,
      _ReadPhase.active when _paused => strings.readerPaused,
      _ReadPhase.active when _silent => strings.readerRenderPiece(
        _piece + 1,
        _pieces,
      ),
      _ReadPhase.active => strings.readerReadingStatus,
      _ReadPhase.stopping => strings.readerStopping,
      _ReadPhase.stopped => strings.readerReadStopped,
      _ReadPhase.completed when _kept => strings.readerReadSaved,
      _ReadPhase.completed =>
        _silent ? strings.readerRenderComplete : strings.readerReadyToSave,
    };
    final done = _phase == _ReadPhase.completed;
    // It folds the app's play area to one row, which has no story.
    final fold = FoldPlayerButton(onPressed: () {});
    final canStart = !_busy && _text.text.trim().isNotEmpty;
    final hk = _locale?.languageCode == 'zh';
    return PreviewFrame(
      hint: switch (widget.scenario) {
        ReaderScenario.stop =>
          hk
              ? '按「停止」，再選擇「朗讀」或「生成錄音」。'
              : 'Select Stop, then start Speak or Render again.',
        ReaderScenario.playbackError =>
          hk ? '首次播放會模擬失敗。再按「播放」重試。' : 'The first playback attempt simulates a failure. Select Play again to retry.',
        _ => null,
      },
      child: Scaffold(
      backgroundColor: colors.surface,
      appBar: previewAppBar(),
      body: SingleChildScrollView(
        padding: const EdgeInsets.all(16),
        child: Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 960),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                TextField(
                  controller: _text,
                  enabled: !_busy,
                  minLines: 4,
                  maxLines: 12,
                  keyboardType: TextInputType.multiline,
                  style: TextStyle(color: colors.onSurface),
                  onChanged: (_) => setState(() {}),
                  decoration: InputDecoration(
                    labelText: strings.readerText,
                    labelStyle: TextStyle(color: colors.onSurfaceVariant),
                    filled: true,
                    fillColor: colors.surfaceContainerHighest,
                    alignLabelWithHint: true,
                    border: const OutlineInputBorder(),
                  ),
                ),
                Wrap(
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    Text(
                      strings.readerCharacters(_text.text.characters.length),
                      style: theme.textTheme.bodySmall,
                    ),
                    TextButton(
                      onPressed: _busy
                          ? null
                          : () => setState(() => _text.text = _sample),
                      child: Text(hk ? '使用示例文字' : 'Use sample text'),
                    ),
                    TextButton(
                      onPressed: _busy || _text.text.isEmpty
                          ? null
                          : () => setState(_text.clear),
                      child: Text(strings.readerClear),
                    ),
                  ],
                ),
              ],
            ),
          ),
        ),
      ),
      bottomNavigationBar: ReaderDock(
        child: SingleChildScrollView(
          padding: const EdgeInsets.fromLTRB(16, 16, 16, 12),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              ReaderActivity(
                buttons: _busy && !_retiringPlayer
                    ? null
                    : ReaderPlayButtons(
                        playLeads: done,
                        onSpeak: canStart
                            ? () => _start(_ReadMode.speak)
                            : null,
                        onRender: canStart
                            ? () => _start(_ReadMode.render)
                            : null,
                      ),
                row: status != null,
                fold: done ? null : fold,
                children: [
                  if (_busy && !_retiringPlayer)
                    ReadControls(
                      onStop: _phase == _ReadPhase.stopping ? null : _stop,
                      heard: !_silent,
                      paused: _paused,
                      onPause: _phase == _ReadPhase.active
                          ? _togglePause
                          : null,
                    ),
                  if (done && !_kept)
                    KeepReadButtons(onSave: _keep, onDiscard: _discard),
                  if (status != null) ReaderStatus(status, busy: _busy),
                ],
              ),
              if (done)
                CompletedReadPlayer(
                  key: _player,
                  path: _fixturePath!,
                  enabled: !_busy,
                  createAudio: _createAudio,
                  trailing: [fold],
                ),
              if (_phase == _ReadPhase.active && !_silent && _piece > 0) ...[
                const SizedBox(height: 10),
                Text(readProgress(_piece, _pieces, null, null, strings: strings)),
              ] else if (_busy && !_retiringPlayer && !_paused)
                ReaderProgressBar(
                  share: _silent && _phase == _ReadPhase.active
                      ? _piece / _pieces
                      : null,
                  label: _silent
                      ? strings.readerRenderingAudio
                      : strings.readerWorking,
                ),
            ],
          ),
        ),
      ),
      ),
    );
  }
}
