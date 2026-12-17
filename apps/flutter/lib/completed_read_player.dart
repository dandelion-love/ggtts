import 'dart:async';
import 'dart:io';

import 'package:audioplayers/audioplayers.dart';
import 'package:material_ui/material_ui.dart';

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

class CompletedReadPlayerState extends State<CompletedReadPlayer> {
  CompletedReadAudio? _audio;
  StreamSubscription<Duration>? _positions;
  StreamSubscription<void>? _completions;
  Future<void>? _operation;
  Duration _position = Duration.zero;
  Duration _duration = Duration.zero;
  double? _dragMs;
  bool _playing = false;
  bool _ended = false;
  bool _closing = false;
  String? _error;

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
          _position = _duration;
        });
      }
    }, onError: (Object error) => _outputFailed(audio));
    final duration = await audio.open(widget.path);
    if (duration == null || duration <= Duration.zero) {
      throw const FormatException('Completed audio has no duration');
    }
    _duration = duration;
  }

  void _outputFailed(CompletedReadAudio audio) {
    if (!mounted || _closing || !identical(_audio, audio)) return;
    setState(() {
      _playing = false;
      _error = 'Completed audio could not play.';
    });
  }

  void _run(Future<void> Function() action) {
    if (_closing || _operation != null) return;
    _operation =
        Future<void>.sync(() async {
          try {
            _error = null;
            await action();
          } catch (_) {
            _playing = false;
            _error = 'Completed audio could not play.';
            try {
              await _releaseAudio();
            } catch (_) {
              // Preserve the useful user-facing error if cleanup also fails.
            }
          }
        }).whenComplete(() {
          _operation = null;
          if (mounted && !_closing) setState(() {});
        });
    if (mounted) setState(() {});
  }

  Future<void> _togglePlay() async {
    await _open();
    final audio = _audio;
    if (audio == null || _closing) return;
    if (_playing) {
      _playing = false;
      await audio.pause();
      return;
    }
    if (_ended) await _seek(Duration.zero);
    _playing = true;
    await audio.resume();
  }

  Future<void> _seek(Duration position) async {
    await _open();
    final audio = _audio;
    if (audio == null || _closing) return;
    await audio.seek(position);
    _position = position;
    _ended = false;
  }

  Future<void> _releaseAudio() async {
    final audio = _audio;
    _audio = null;
    await _positions?.cancel();
    await _completions?.cancel();
    _positions = null;
    _completions = null;
    await audio?.dispose();
  }

  /// Retire the file before live playback, or before moving/deleting its stage.
  Future<void> interrupt() async {
    if (_closing) return;
    _closing = true;
    try {
      await _operation;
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

  String _time(Duration value) =>
      '${value.inMinutes}:${(value.inSeconds % 60).toString().padLeft(2, '0')}';

  @override
  Widget build(BuildContext context) {
    final enabled = widget.enabled && !_closing && _operation == null;
    final maxMs = _duration.inMilliseconds.toDouble();
    final shownMs = (_dragMs ?? _position.inMilliseconds.toDouble()).clamp(
      0.0,
      maxMs,
    );
    final elapsed = _time(Duration(milliseconds: shownMs.round()));
    final total = maxMs == 0 ? 'Unavailable' : _time(_duration);
    final playLabel = _playing
        ? 'Pause completed read'
        : _position > Duration.zero && !_ended
        ? 'Resume completed read'
        : 'Play completed read';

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
                  tooltip: 'Restart completed read',
                  onPressed: enabled && maxMs > 0
                      ? () => _run(() => _seek(Duration.zero))
                      : null,
                  icon: const Icon(Icons.replay),
                ),
                Expanded(
                  child: Text(
                    '$elapsed / $total',
                    semanticsLabel: 'Elapsed $elapsed, total $total',
                  ),
                ),
              ],
            ),
            Semantics(
              label: 'Seek completed read',
              child: Slider(
                value: shownMs,
                max: maxMs > 0 ? maxMs : 1,
                semanticFormatterCallback: (value) =>
                    _time(Duration(milliseconds: value.round())),
                onChanged: enabled && maxMs > 0
                    ? (value) => setState(() => _dragMs = value)
                    : null,
                onChangeEnd: enabled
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
              Semantics(liveRegion: true, child: Text(_error!)),
          ],
        ),
      ),
    );
  }
}
