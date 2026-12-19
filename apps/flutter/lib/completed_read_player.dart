import 'dart:async';
import 'dart:io';

import 'package:audioplayers/audioplayers.dart';
import 'package:material_ui/material_ui.dart';

import 'app_strings.dart';
import 'flac.dart';
import 'l10n/app_localizations.dart';
import 'saved_reads.dart';

Future<bool> _readableAudio(String path) async =>
    path.isNotEmpty &&
    await FileSystemEntity.type(path, followLinks: false) ==
        FileSystemEntityType.file &&
    await File(path).length() > 0;

/// Only a verified ready stage from the originating request can be selected.
Future<String?> completedReadAudioPath({
  required String token,
  required Future<List<PendingReadInfo>> Function() completed,
  required bool Function() isCurrent,
}) async {
  for (final read in await completed()) {
    if (read.token == token && !read.invalid) {
      return await _readableAudio(read.audioPath) && isCurrent()
          ? read.audioPath
          : null;
    }
  }
  return null;
}

abstract interface class CompletedReadAudio {
  Stream<Duration> get positions;
  Stream<void> get completions;
  Future<Duration?> open(String path);
  Future<void> resume();
  Future<void> pause();
  Future<void> seek(Duration position);
  Future<void> dispose();
}

class _FileAudio implements CompletedReadAudio {
  final _player = AudioPlayer();

  @override
  Stream<Duration> get positions => _player.onPositionChanged;
  @override
  Stream<void> get completions => _player.onPlayerComplete;

  @override
  Future<Duration?> open(String path) async {
    await _player.setReleaseMode(ReleaseMode.stop);
    await _player.setSourceDeviceFile(path);
    return _player.getDuration();
  }

  @override
  Future<void> resume() => _player.resume();
  @override
  Future<void> pause() => _player.pause();
  @override
  Future<void> seek(Duration position) => _player.seek(position);
  @override
  Future<void> dispose() => _player.dispose();
}

/// Transport for a completed file, independent of the synthesis session.
/// Give a new key when the path changes.
class CompletedReadPlayer extends StatefulWidget {
  const CompletedReadPlayer({
    super.key,
    required this.path,
    required this.enabled,
    this.createAudio = _FileAudio.new,
  });

  final String path;
  final bool enabled;
  final CompletedReadAudio Function() createAudio;

  @override
  State<CompletedReadPlayer> createState() => CompletedReadPlayerState();
}

enum _PlayerFailure { playback, cleanup }

class CompletedReadPlayerState extends State<CompletedReadPlayer> {
  static const _cleanupError =
      'Completed playback could not stop. Restart the app before playing again.';
  CompletedReadAudio? _audio;
  CompletedReadAudio? _failedAudio;
  StreamSubscription<Duration>? _positions;
  StreamSubscription<void>? _completions;
  Future<void>? _operation;
  Future<void>? _interruption;
  Duration _position = Duration.zero;
  Duration _duration = Duration.zero;
  Duration? _metadataDuration;
  late final Future<void> _durationProbe;

  Duration get _totalDuration => _duration > Duration.zero
      ? _duration
      : _metadataDuration ?? Duration.zero;
  double? _dragMs;
  bool _playing = false;
  bool _ended = false;
  bool _closing = false;
  bool _cleanupFailed = false;
  _PlayerFailure? _error;

  @override
  void initState() {
    super.initState();
    _durationProbe = _probeDuration();
  }

  Future<void> _probeDuration() async {
    final duration = await readFlacDuration(File(widget.path));
    if (!mounted || duration == null) return;
    _metadataDuration = duration;
    if (!_closing) setState(() {});
  }

  Future<void> _open() async {
    if (!await _readableAudio(widget.path)) {
      throw const FileSystemException('Completed audio is unavailable');
    }
    if (_closing || _audio != null) return;
    final audio = _audio = widget.createAudio();
    _positions = audio.positions.listen((position) {
      if (mounted && !_closing && identical(_audio, audio) && _playing) {
        setState(() => _position = position);
      }
    }, onError: (Object error) => _outputFailed(audio));
    _completions = audio.completions.listen((_) {
      if (mounted && !_closing && identical(_audio, audio) && _playing) {
        setState(() {
          _playing = false;
          _ended = true;
          _position = _totalDuration;
        });
      }
    }, onError: (Object error) => _outputFailed(audio));
    final duration = await audio.open(widget.path);
    if (duration != null && duration > Duration.zero) {
      if (!identical(_failedAudio, audio)) _duration = duration;
    } else {
      await _durationProbe;
      if (_totalDuration <= Duration.zero) {
        throw const FormatException('Completed audio has no duration');
      }
    }
  }

  void _outputFailed(CompletedReadAudio audio) {
    if (!mounted ||
        _closing ||
        !identical(_audio, audio) ||
        identical(_failedAudio, audio)) {
      return;
    }
    _failedAudio = audio;
    final previous = _operation;
    _track(
      Future<void>.microtask(() async {
        await previous;
        if (identical(_audio, audio)) await _releaseAfterFailure();
      }),
    );
    setState(_resetAfterFailure);
  }

  void _resetAfterFailure() {
    _playing = false;
    _ended = false;
    _position = Duration.zero;
    _duration = Duration.zero;
    _dragMs = null;
    _error = _PlayerFailure.playback;
  }

  Future<void> _releaseAfterFailure() async {
    try {
      await _releaseAudio();
    } catch (_) {
      // Retirement already recorded that it could not safely stop.
    }
  }

  void _track(Future<void> operation) {
    late final Future<void> tracked;
    tracked = operation.whenComplete(() {
      if (!identical(_operation, tracked)) return;
      _operation = null;
      if (mounted && !_closing) setState(() {});
    });
    _operation = tracked;
  }

  void _run(Future<void> Function() action) {
    if (_closing || _cleanupFailed || _operation != null) return;
    _track(
      Future<void>.microtask(() async {
        if (_closing) return;
        try {
          _error = null;
          await action();
        } catch (_) {
          _resetAfterFailure();
          await _releaseAfterFailure();
        }
      }),
    );
    if (mounted) setState(() {});
  }

  Future<void> _togglePlay() async {
    await _open();
    final audio = _audio;
    if (audio == null || _closing || identical(_failedAudio, audio)) return;
    if (_playing) {
      _playing = false;
      await audio.pause();
      return;
    }
    if (_ended) await _seek(Duration.zero);
    if (_closing || identical(_failedAudio, audio)) return;
    _playing = true;
    await audio.resume();
  }

  Future<void> _seek(Duration position) async {
    await _open();
    final audio = _audio;
    if (audio == null || _closing || identical(_failedAudio, audio)) return;
    await audio.seek(position);
    if (_closing || identical(_failedAudio, audio)) return;
    _position = position;
    _ended = false;
  }

  Future<void> _releaseAudio() async {
    final audio = _audio;
    _audio = null;
    _failedAudio = null;
    try {
      try {
        await Future.wait<void>([
          if (_positions != null) _positions!.cancel(),
          if (_completions != null) _completions!.cancel(),
        ]);
      } finally {
        _positions = null;
        _completions = null;
        await audio?.dispose();
      }
    } catch (_) {
      _cleanupFailed = true;
      _error = _PlayerFailure.cleanup;
      throw StateError(_cleanupError);
    }
  }

  /// Retire the file before live playback, or before moving/deleting its stage.
  Future<void> interrupt() =>
      _interruption ??= _interrupt().whenComplete(() => _interruption = null);

  Future<void> _interrupt() async {
    _closing = true;
    try {
      await _operation;
      // Close the metadata file before the caller moves or deletes the stage.
      await _durationProbe;
      if (_cleanupFailed) throw StateError(_cleanupError);
      await _releaseAudio();
      _playing = false;
      _ended = false;
      _position = Duration.zero;
      _dragMs = null;
    } finally {
      if (mounted) {
        _closing = false;
        setState(() {});
      }
    }
  }

  @override
  void dispose() {
    if (!_closing) {
      _closing = true;
      unawaited(
        Future<void>.sync(() async {
          try {
            await _operation;
            await _releaseAudio();
          } catch (_) {
            // A disposed route has no playback UI to update.
          }
        }),
      );
    }
    super.dispose();
  }

  String _time(AppLocalizations strings, Duration value) => strings.playerTime(
    value.inMinutes,
    (value.inSeconds % 60).toString().padLeft(2, '0'),
  );

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    final enabled =
        widget.enabled && !_closing && !_cleanupFailed && _operation == null;
    final maxMs = _totalDuration.inMilliseconds.toDouble();
    final shownMs = (_dragMs ?? _position.inMilliseconds.toDouble()).clamp(
      0.0,
      maxMs,
    );
    final elapsed = _time(strings, Duration(milliseconds: shownMs.round()));
    final total = maxMs == 0
        ? strings.playerUnavailable
        : _time(strings, _totalDuration);
    final playLabel = _playing
        ? strings.playerPause
        : _position > Duration.zero && !_ended
        ? strings.playerResume
        : strings.playerPlay;

    return Card(
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 6),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Row(
              children: [
                IconButton(
                  tooltip: playLabel,
                  onPressed: enabled ? () => _run(_togglePlay) : null,
                  icon: Icon(_playing ? Icons.pause : Icons.play_arrow),
                ),
                IconButton(
                  tooltip: strings.playerRestart,
                  onPressed: enabled && maxMs > 0
                      ? () => _run(() => _seek(Duration.zero))
                      : null,
                  icon: const Icon(Icons.replay),
                ),
                Expanded(
                  child: Text(
                    strings.playerTimeDisplay(elapsed, total),
                    semanticsLabel: strings.playerTimeSemantics(elapsed, total),
                  ),
                ),
              ],
            ),
            Semantics(
              label: strings.playerSeek,
              child: Slider(
                value: shownMs,
                max: maxMs > 0 ? maxMs : 1,
                semanticFormatterCallback: (value) =>
                    _time(strings, Duration(milliseconds: value.round())),
                onChanged: enabled && maxMs > 0
                    ? (value) => setState(() => _dragMs = value)
                    : null,
                onChangeEnd: enabled && maxMs > 0
                    ? (value) {
                        _dragMs = null;
                        _run(
                          () => _seek(Duration(milliseconds: value.round())),
                        );
                      }
                    : null,
              ),
            ),
            if (_error != null)
              Semantics(
                liveRegion: true,
                child: Text(
                  _error == _PlayerFailure.cleanup
                      ? strings.playerCleanupError
                      : strings.playerError,
                ),
              ),
          ],
        ),
      ),
    );
  }
}
