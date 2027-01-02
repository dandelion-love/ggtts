import 'dart:async';
import 'dart:io';

import 'package:flutter/foundation.dart' show kIsWeb;
import 'package:flutter/services.dart';

import 'l10n/app_localizations.dart';

/// Where a read is, as its notification shows it.
enum ReadPhase { preparing, playing, paused }

/// Audio that plays on after the listener leaves the reader (#1516): on
/// Android, a foreground service with a media notification and a media
/// session (`ReadPlaybackService`). Elsewhere nothing stops the sound, and
/// this does nothing.
///
/// One [ReadPlaybackTurn] runs at a time. A new one replaces the last, whose
/// later calls are then ignored, so a finished read's player never ends the
/// notice of the read that follows it.
class ReadPlaybackNotice {
  ReadPlaybackNotice({
    this.channel = const MethodChannel('ggtts/read_playback'),
    bool? enabled,
  }) : enabled = enabled ?? (!kIsWeb && Platform.isAndroid);

  /// The app's one notice.
  static final instance = ReadPlaybackNotice();

  final MethodChannel channel;
  final bool enabled;
  ReadPlaybackTurn? _turn;

  /// Starts the notice, in [strings]' language. [title] is a book's name; a
  /// text has none, and its words are not shown on the lock screen.
  ///
  /// [onPlay], [onPause] and [onStop] are presses on the notification, the
  /// lock screen or a headset.
  ReadPlaybackTurn begin(
    AppLocalizations strings, {
    String title = '',
    ReadPhase phase = ReadPhase.preparing,
    bool pausable = true,
    required void Function() onPlay,
    required void Function() onPause,
    required void Function() onStop,
  }) {
    final turn = ReadPlaybackTurn._(this, strings, onPlay, onPause, onStop);
    _turn = turn;
    if (enabled) {
      channel.setMethodCallHandler((call) async {
        final now = _turn;
        switch (call.method) {
          case 'play':
            now?._onPlay();
          case 'pause':
            now?._onPause();
          case 'stop':
            now?._onStop();
        }
      });
    }
    _say('start', {
      'title': title.trim().isEmpty ? strings.readerPlaybackYourText : title,
      'text': _words(strings, phase),
      'phase': phase.name,
      'pausable': pausable,
      'channel': strings.readerPlaybackChannel,
      'pause': strings.readerPause,
      'resume': strings.readerResume,
      'stop': strings.readerStop,
    });
    return turn;
  }

  /// Whether this screen now makes sound that has no notice, a benchmark or a
  /// voice preview: it ends when the screen is left, whatever another screen
  /// of the app plays (#1528).
  void alone(bool on) => _say('alone', {'on': on});

  static String _words(AppLocalizations strings, ReadPhase phase) =>
      switch (phase) {
        ReadPhase.preparing => strings.readerPlaybackPreparing,
        ReadPhase.playing => strings.readerPlaybackChannel,
        ReadPhase.paused => strings.readerPlaybackPaused,
      };

  /// Sent in order and never waited for: a read does not depend on it.
  void _say(String method, [Map<String, Object?>? arguments]) {
    if (!enabled) return;
    unawaited(
      channel
          .invokeMethod<void>(method, arguments)
          .catchError((Object _) {}, test: _expected),
    );
  }

  /// No service, or Android refused it: the read goes on in the reader, and
  /// ends when the listener leaves, as it did before.
  static bool _expected(Object error) =>
      error is PlatformException || error is MissingPluginException;
}

/// One read's notice, from [ReadPlaybackNotice.begin] to [end].
class ReadPlaybackTurn {
  ReadPlaybackTurn._(
    this._notice,
    this._strings,
    this._onPlay,
    this._onPause,
    this._onStop,
  );

  final ReadPlaybackNotice _notice;
  final AppLocalizations _strings;
  void Function() _onPlay, _onPause, _onStop;

  bool get _current => identical(_notice._turn, this);

  /// Shows [phase]. [pausable] is false for audio that can only be stopped.
  void show(ReadPhase phase, {bool pausable = true}) {
    if (!_current) return;
    _notice._say('phase', {
      'text': ReadPlaybackNotice._words(_strings, phase),
      'phase': phase.name,
      'pausable': pausable,
    });
  }

  /// Keeps the notice while the reading goes on with another chapter, whose
  /// own turn then takes its place. Ending this one first would not do: with
  /// the app off screen, Android lets no new service start (#1521).
  void handOver({required void Function() onStop}) {
    _onPlay = _onPause = () {};
    _onStop = onStop;
    show(ReadPhase.preparing);
  }

  /// The audio ended, however it ended.
  void end() {
    if (!_current) return;
    _notice._turn = null;
    _notice._say('stop');
  }
}

/// Notices that a recording no longer plays. The file player pauses by itself
/// when another app takes the sound and tells the reader nothing, so without
/// this its notice would say that it plays, and keep the phone awake, for as
/// long as the other app goes on. A gap shorter than [limit], such as a spoken
/// direction, passes: the player goes on by itself.
class PlaybackStallWatch {
  PlaybackStallWatch({
    required this.position,
    required this.onStalled,
    this.every = const Duration(seconds: 2),
    this.limit = const Duration(seconds: 10),
  });

  /// Asked of the player: its stream of positions stands still while the app
  /// draws no frames.
  final Future<Duration?> Function() position;
  final void Function() onStalled;
  final Duration every, limit;
  Timer? _timer;
  Duration? _last;
  Duration _still = Duration.zero;

  void start() {
    if (_timer != null) return;
    _last = null;
    _still = Duration.zero;
    _timer = Timer.periodic(every, (timer) async {
      Duration? now;
      try {
        now = await position();
      } catch (_) {
        // A player that cannot answer does not move either.
      }
      if (!identical(timer, _timer)) return;
      if (now != null && now != _last) {
        _last = now;
        _still = Duration.zero;
        return;
      }
      _still += every;
      if (_still < limit) return;
      stop();
      onStalled();
    });
  }

  void stop() {
    _timer?.cancel();
    _timer = null;
  }
}
