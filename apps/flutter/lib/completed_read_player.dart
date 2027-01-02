import 'dart:async';
import 'dart:io';

import 'package:audioplayers/audioplayers.dart';
import 'package:material_ui/material_ui.dart';

import 'app_strings.dart';
import 'flac.dart';
import 'l10n/app_localizations.dart';
import 'read_language_view.dart';
import 'read_playback_notice.dart';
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

  /// Where the recording is now, asked rather than waited for.
  Future<Duration?> position();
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
  Future<Duration?> position() => _player.getCurrentPosition();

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

/// How far one skip moves.
const playerSkip = Duration(seconds: 10);

/// A player time, as m:ss.
String playerClock(AppLocalizations strings, Duration value) =>
    strings.playerTime(
      value.inMinutes,
      (value.inSeconds % 60).toString().padLeft(2, '0'),
    );

/// The one compact player row (#1388): back 10 s, play or pause, forward 10 s,
/// a position slider and the time, then [trailing]. The completed-read player
/// draws it, in the reader's play area and in focus mode, and the reader draws
/// it for a read that is still being made. A control that cannot work is
/// disabled rather than left out, so the row keeps its shape.
class CompactPlayerRow extends StatelessWidget {
  const CompactPlayerRow({
    super.key,
    required this.playing,
    required this.playTooltip,
    required this.onPlay,
    required this.onBack,
    required this.onForward,
    required this.position,
    required this.max,
    required this.positionLabel,
    required this.time,
    this.timeSemantics,
    this.positionText,
    this.onSeeking,
    this.onSeek,
    this.trailing = const [],
    this.sliderKey,
    this.ready,
    this.message,
    this.leads = true,
  });

  final bool playing;
  final String playTooltip;

  /// What is said where the position would be, while there is none: the row
  /// keeps its size.
  final String? message;

  /// Whether Play is the one thing to do here. Where it is not, it steps back.
  final bool leads;
  final VoidCallback? onPlay;
  final VoidCallback? onBack;
  final VoidCallback? onForward;

  /// Slider value and maximum, in milliseconds or any other unit.
  final double position;
  final double max;
  final String positionLabel;
  final String Function(double value)? positionText;
  final ValueChanged<double>? onSeeking;
  final ValueChanged<double>? onSeek;

  /// Where a read still being made is ready to: drawn as the slider's
  /// secondary track (#1397). Null for a completed read.
  final double? ready;
  final String time;
  final String? timeSemantics;
  final List<Widget> trailing;

  /// Keeps the slider, and a drag in progress, when a width change moves it
  /// between the one-line and two-line shapes. The caller owns it.
  final GlobalKey? sliderKey;

  /// The least usable track the slider keeps (fine enough to drag a long
  /// read), and the slider's own insets around that track.
  static const minTrack = 120.0, trackInsets = 48.0;

  /// Controls after the time that a row may carry (Stop or Save read, Discard
  /// read, and expand). The shape reserves room for them whether or not they
  /// are shown.
  static const reservedTrailing = 4;

  /// The widest time the row shows, reserved so it never changes shape.
  static const widestTime = '00:00:00';

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    final top = max > 0 ? max : 1.0;
    final buttons = [
      IconButton(
        key: const Key('player_back'),
        tooltip: strings.playerBack,
        onPressed: onBack,
        icon: const Icon(Icons.replay_10),
      ),
      // The one thing to do with a read: it is filled, the rest is not.
      (leads ? IconButton.filled : IconButton.filledTonal)(
        key: const Key('player_play'),
        tooltip: playTooltip,
        onPressed: onPlay,
        icon: Icon(playing ? Icons.pause : Icons.play_arrow),
      ),
      IconButton(
        key: const Key('player_forward'),
        tooltip: strings.playerForward,
        onPressed: onForward,
        icon: const Icon(Icons.forward_10),
      ),
    ];
    final style = Theme.of(context).textTheme.bodySmall;
    final message = this.message;
    final slider = Expanded(
      child: Stack(
        alignment: AlignmentDirectional.centerStart,
        children: [
          Visibility.maintain(
            visible: message == null,
            child: Semantics(
              key: sliderKey,
              label: positionLabel,
              child: Slider(
                key: const Key('player_position'),
                value: position.clamp(0.0, top),
                max: top,
                secondaryTrackValue: ready?.clamp(0.0, top),
                semanticFormatterCallback: positionText,
                onChanged: onSeeking,
                onChangeEnd: onSeek,
              ),
            ),
          ),
          if (message != null)
            Padding(
              padding: const EdgeInsetsDirectional.only(start: 12),
              child: Semantics(
                liveRegion: true,
                child: Text(
                  message,
                  key: const Key('player_message'),
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: style,
                ),
              ),
            ),
        ],
      ),
    );
    return LayoutBuilder(
      builder: (context, constraints) {
        // The shape depends only on the width and the text size, never on the
        // time shown or the state of the read: a change of shape rebuilds the
        // slider, and a drag under the finger would be lost. The time gets the
        // width of the widest one it can show, so the track never resizes.
        final painter = TextPainter(
          text: TextSpan(
            text: strings.playerTimeDisplay(widestTime, widestTime),
            style: style,
          ),
          textDirection: Directionality.of(context),
          textScaler: MediaQuery.textScalerOf(context),
          maxLines: 1,
        )..layout();
        final timeWidth = painter.width.ceilToDouble() + 4;
        final timeHeight = painter.height.ceilToDouble();
        painter.dispose();
        final timeText = SizedBox(
          width: timeWidth,
          height: timeHeight,
          child: Text(
            time,
            key: const Key('player_time'),
            semanticsLabel: timeSemantics,
            maxLines: 1,
            softWrap: false,
            overflow: TextOverflow.fade,
            textAlign: TextAlign.end,
            style: style,
          ),
        );
        final oneLine =
            constraints.maxWidth >=
            48.0 * (buttons.length + reservedTrailing) +
                minTrack +
                trackInsets +
                timeWidth;
        if (oneLine) {
          return Row(
            key: const Key('compact_player'),
            children: [...buttons, slider, timeText, ...trailing],
          );
        }
        // A phone: the position takes a second line, and every control keeps
        // its place and its 48 dp. With very large text the time takes a
        // third line, so the track keeps its usable width.
        final timeBeside =
            constraints.maxWidth >= minTrack + trackInsets + timeWidth + 8;
        return Column(
          key: const Key('compact_player'),
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.end,
          children: [
            Row(children: [...buttons, const Spacer(), ...trailing]),
            if (timeBeside)
              Row(children: [slider, timeText, const SizedBox(width: 8)])
            else ...[
              Row(children: [slider]),
              Padding(
                padding: const EdgeInsets.only(right: 8),
                child: SizedBox(
                  height: timeHeight,
                  child: Text(
                    time,
                    key: const Key('player_time'),
                    semanticsLabel: timeSemantics,
                    style: style,
                  ),
                ),
              ),
            ],
          ],
        );
      },
    );
  }
}

/// Transport for a completed file, independent of the synthesis session.
/// Give a new key when the path changes.
class CompletedReadPlayer extends StatefulWidget {
  CompletedReadPlayer({
    super.key,
    required this.path,
    required this.enabled,
    CompletedReadAudio Function()? createAudio,
    this.trailing = const [],
    this.language,
    this.onEnded,
    this.onLost,
    this.leads = true,
    ReadPlaybackNotice? notice,
  }) : createAudio = createAudio ?? _FileAudio.new,
       notice = notice ?? ReadPlaybackNotice.instance;

  final String path;
  final bool enabled;
  final CompletedReadAudio Function() createAudio;

  /// Keeps the recording playing after the listener leaves the app (#1516).
  final ReadPlaybackNotice notice;

  /// Controls after the time, such as the play area's expand button.
  final List<Widget> trailing;

  /// The language the read was made in (#1391), or null when it names none.
  final String? language;

  /// The recording played to its end. True where the reading goes on with
  /// another chapter, which then takes over the notice it is given (#1521).
  final bool Function(ReadPlaybackTurn? turn)? onEnded;

  /// The recording did not play, and its file is gone, empty or no audio:
  /// another Play would fail too.
  final VoidCallback? onLost;

  /// Whether Play is the page's first choice.
  final bool leads;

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
  final _sliderKey = GlobalKey();
  bool _playing = false;

  /// Whether the recording is sounding now.
  bool get playing => _playing;
  ReadPlaybackTurn? _turn;
  late final _stall = PlaybackStallWatch(
    position: () async => _audio?.position(),
    onStalled: () {
      if (_playing) _run(_togglePlay);
    },
  );

  /// Brings the notification in line with the recording: one starts with the
  /// first Play, stays through a pause, and ends with the recording.
  void _syncNotice() {
    // Only where a notice runs: elsewhere a paused player costs nothing.
    if (_playing && !_closing && mounted && widget.notice.enabled) {
      _stall.start();
    } else {
      _stall.stop();
    }
    if (_playing && !_closing && mounted) {
      final turn = _turn;
      if (turn != null) {
        turn.show(ReadPhase.playing);
        return;
      }
      _turn = widget.notice.begin(
        appStrings(context),
        phase: ReadPhase.playing,
        onPlay: () {
          if (!_playing) _run(_togglePlay);
        },
        onPause: () {
          if (_playing) _run(_togglePlay);
        },
        onStop: () => unawaited(interrupt().catchError((Object _) {})),
      );
    } else if (_audio == null || _ended || _closing || !mounted) {
      _turn?.end();
      _turn = null;
    } else {
      _turn?.show(ReadPhase.paused);
    }
  }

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
        if (widget.onEnded?.call(_turn) ?? false) _turn = null;
        _syncNotice();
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
    // A waiting drag or skip belongs to the playback that failed.
    _seekTo = null;
    _skipTo = null;
    _playing = false;
    _ended = false;
    _position = Duration.zero;
    _duration = Duration.zero;
    _dragMs = null;
    _error = _PlayerFailure.playback;
    _stall.stop();
    _turn?.end();
    _turn = null;
  }

  Future<void> _releaseAfterFailure() async {
    try {
      await _releaseAudio();
    } catch (_) {
      // Retirement already recorded that it could not safely stop.
      return;
    }
    await _durationProbe;
    final lost = _metadataDuration == null || !await _readableAudio(widget.path);
    if (lost && mounted && !_closing) widget.onLost?.call();
  }

  void _track(Future<void> operation) {
    late final Future<void> tracked;
    tracked = operation.whenComplete(() {
      if (!identical(_operation, tracked)) return;
      _operation = null;
      if (mounted && !_closing) setState(() {});
      // A skip or drag released while another operation ran (a pause, say)
      // waited for it, and goes now.
      if (!mounted || _closing || _cleanupFailed) return;
      final seekTo = _seekTo;
      if (seekTo != null) {
        _seekTo = null;
        _run(() => _seek(seekTo.at, atEnd: seekTo.atEnd));
      } else if (_skipTo != null) {
        _run(_drainSkips);
      }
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

  bool _starting = false;

  /// Whether the recording sounds, or is about to after [play].
  bool get sounding => _playing || _starting;

  /// Starts the recording, unless it is sounding already. Ends once it sounds,
  /// or could not.
  Future<void> play() async {
    if (sounding || _closing || _cleanupFailed || _operation != null) return;
    _starting = true;
    _run(() async {
      try {
        await _togglePlay();
      } finally {
        _starting = false;
      }
    });
    await _operation;
  }

  Future<void> _togglePlay() async {
    await _open();
    final audio = _audio;
    if (audio == null || _closing || identical(_failedAudio, audio)) return;
    if (_playing) {
      // Shown now: Resume appears as the pause is asked for.
      if (mounted) setState(() => _playing = false);
      _syncNotice();
      await audio.pause();
      return;
    }
    if (_ended) await _seek(Duration.zero);
    if (_closing || identical(_failedAudio, audio)) return;
    _playing = true;
    _syncNotice();
    await audio.resume();
  }

  Future<void> _seek(Duration position, {bool atEnd = false}) async {
    await _open();
    final audio = _audio;
    if (audio == null || _closing || identical(_failedAudio, audio)) return;
    await audio.seek(position);
    if (_closing || identical(_failedAudio, audio)) return;
    _position = position;
    // A drag to the very end leaves the read ended, as playing to the end
    // does: the next Play starts again from 0:00.
    final total = _totalDuration;
    _ended = atEnd || (total > Duration.zero && position >= total);
  }

  /// Where pending skips will land. Quick taps add up: each one moves from
  /// where the last one will land, not from where playback has got to yet.
  Duration? _skipTo;

  /// Back or forward by [delta], held to the read: past the end goes to the
  /// end and pauses there, before the start goes to 0:00.
  /// While another operation runs, such as a pause just tapped, a skip
  /// waits for it rather than being dropped: the controls stay live.
  void _queueSkip(Duration delta) {
    if (_closing || _cleanupFailed) return;
    final total = _totalDuration;
    if (total <= Duration.zero) return;
    final from = _skipTo ?? _seekTo?.at ?? (_ended ? total : _position);
    var target = from + delta;
    if (target < Duration.zero) target = Duration.zero;
    if (target > total) target = total;
    setState(() {
      _seekTo = null;
      _skipTo = target;
    });
    if (_operation == null) _run(_drainSkips);
  }

  /// A drag released while another operation ran: it plays from here once
  /// that operation ends (#1397).
  ({Duration at, bool atEnd})? _seekTo;

  void _queueSeek(Duration at, {required bool atEnd}) {
    if (_closing || _cleanupFailed) return;
    if (_operation == null) {
      _run(() => _seek(at, atEnd: atEnd));
      return;
    }
    if (_skipTo != null) {
      // Skips are draining: the drag replaces where they land.
      setState(() => _skipTo = at);
      return;
    }
    setState(() => _seekTo = (at: at, atEnd: atEnd));
  }

  Future<void> _drainSkips() async {
    try {
      while (_skipTo != null && !_closing) {
        final target = _skipTo!;
        await _moveTo(target);
        if (_skipTo == target) _skipTo = null;
      }
    } finally {
      _skipTo = null;
    }
  }

  Future<void> _moveTo(Duration target) async {
    if (target >= _totalDuration) {
      await _open();
      final audio = _audio;
      if (audio == null || _closing || identical(_failedAudio, audio)) return;
      if (_playing) {
        _playing = false;
        await audio.pause();
      }
      _position = _totalDuration;
      _ended = true;
      _syncNotice();
      return;
    }
    await _seek(target);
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
    _stall.stop();
    _turn?.end();
    _turn = null;
    // A waiting drag or skip must not move the next Play.
    _seekTo = null;
    _skipTo = null;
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
    _stall.stop();
    _turn?.end();
    _turn = null;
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

  String _time(AppLocalizations strings, Duration value) =>
      playerClock(strings, value);

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    final enabled =
        widget.enabled && !_closing && !_cleanupFailed && _operation == null;
    // Skips and drags stay live during an operation and wait for it.
    final canSkip = widget.enabled && !_closing && !_cleanupFailed;
    final maxMs = _totalDuration.inMilliseconds.toDouble();
    final shownMs =
        (_skipTo?.inMilliseconds.toDouble() ??
                _seekTo?.at.inMilliseconds.toDouble() ??
                _dragMs ??
                _position.inMilliseconds.toDouble())
            .clamp(0.0, maxMs);
    final elapsed = _time(strings, Duration(milliseconds: shownMs.round()));
    final total = maxMs == 0
        ? strings.playerUnavailable
        : _time(strings, _totalDuration);
    final playLabel = _playing
        ? strings.playerPause
        : _position > Duration.zero && !_ended
        ? strings.playerResume
        : strings.playerPlay;

    final canMove = canSkip && maxMs > 0;
    // A slider disabled mid-drag never reports the drag's end: forget it, so
    // the shown time follows playback again.
    if (!canMove) _dragMs = null;
    final canSkipNow = canSkip && maxMs > 0;
    return Column(
      key: const Key('completed_player'),
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (widget.language case final language?) ReadInLanguage(language),
        CompactPlayerRow(
          playing: _playing,
          playTooltip: playLabel,
          onPlay: !enabled
              ? null
              : _playing
              ? () => _run(_togglePlay)
              : play,
          onBack: canSkipNow ? () => _queueSkip(-playerSkip) : null,
          onForward: canSkipNow ? () => _queueSkip(playerSkip) : null,
          position: shownMs,
          max: maxMs,
          positionLabel: strings.playerSeek,
          positionText: (value) =>
              _time(strings, Duration(milliseconds: value.round())),
          onSeeking: canMove
              ? (value) => setState(() => _dragMs = value)
              : null,
          onSeek: canMove
              ? (value) {
                  _dragMs = null;
                  // A release at the slider's end is the end, even where the
                  // player's own length is a little longer than the header's.
                  _queueSeek(
                    Duration(milliseconds: value.round()),
                    atEnd: value >= maxMs,
                  );
                }
              : null,
          time: strings.playerTimeDisplay(elapsed, total),
          timeSemantics: strings.playerTimeSemantics(elapsed, total),
          trailing: widget.trailing,
          sliderKey: _sliderKey,
          leads: widget.leads,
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
    );
  }
}
