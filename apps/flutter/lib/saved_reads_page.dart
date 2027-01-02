import 'dart:async';
import 'dart:io';

import 'package:material_ui/material_ui.dart';

import 'app_strings.dart';
import 'completed_read_player.dart';
import 'flac.dart';
import 'l10n/app_localizations.dart';
import 'read_feedback.dart';
import 'read_files.dart';
import 'read_language.dart';
import 'saved_reads.dart';

class SavedReadsPage extends StatefulWidget {
  SavedReadsPage({
    super.key,
    required this.library,
    ReadFiles? files,
    ReadFeedback? feedback,
    this.createAudio,
  }) : files = files ?? ReadFiles.platform,
       feedback = feedback ?? ReadFeedback.platform;
  final SavedReads library;

  /// Share and Save to Music, where the system has them.
  final ReadFiles? files;

  /// The offline feedback page, where the system has it.
  final ReadFeedback? feedback;

  /// Plays a read, in place of the system's player.
  final CompletedReadAudio Function()? createAudio;
  @override
  State<SavedReadsPage> createState() => _SavedReadsPageState();
}

class _SavedReadsPageState extends State<SavedReadsPage> {
  /// The read whose card has the player, and that player.
  String? _playing;
  var _player = GlobalKey<CompletedReadPlayerState>();
  bool _starting = false;

  /// How long each recording is, by the read's ID. Null where its file is empty
  /// or damaged, and absent until it was looked at.
  final _lengths = <String, Duration?>{};
  late Future<(List<SavedRead>, List<PendingReadInfo>)> _contents;
  String? _error, _notice;
  bool _busy = false, _music = false;

  /// Reads saved before the FLAC layout fix are rewritten when the page
  /// opens, so they play (#895). Play waits for it; the list refreshes when a
  /// file was rewritten.
  late final Future<void> _upgraded;

  @override
  void initState() {
    super.initState();
    _refresh();
    widget.files?.canSaveToMusic().then((can) {
      if (mounted) setState(() => _music = can);
    }, onError: (_) {});
    _upgraded = widget.library.upgradeAudioLayout().then((count) {
      if (count > 0 && mounted) {
        _lengths.clear();
        setState(_refresh);
      }
    }, onError: (_) {});
  }

  void _refresh() {
    _contents = (() async => (
      await widget.library.list(),
      await widget.library.completedPending(),
    ))();
    _contents.then((contents) {
      final (reads, pending) = contents;
      unawaited(
        _measure({
          for (final read in reads)
            if (!read.missing && !read.invalid) read.id: read.audioPath,
          for (final read in pending)
            if (!read.invalid && read.audioPath.isNotEmpty)
              read.token: read.audioPath,
        }),
      );
    }, onError: (_) {});
  }

  /// The list is shown first: the lengths come as the files are looked at.
  Future<void> _measure(Map<String, String> paths) async {
    final ids = [
      for (final id in paths.keys)
        if (!_lengths.containsKey(id)) id,
    ];
    // A few files at a time: a library may hold hundreds.
    for (var i = 0; i < ids.length; i += 16) {
      final some = ids.skip(i).take(16).toList();
      final found = await Future.wait([
        for (final id in some) readFlacDuration(File(paths[id]!)),
      ]);
      if (!mounted) return;
      setState(() => _lengths.addAll(Map.fromIterables(some, found)));
    }
  }

  /// Ends the sound of the read that plays, before its file goes or another
  /// page plays it.
  Future<void> _quiet() async {
    try {
      await _player.currentState?.interrupt();
    } catch (_) {
      if (mounted) throw _Told(appStrings(context).playerCleanupError);
    }
  }

  Future<void> _action(Future<void> Function() action) async {
    if (_busy) return;
    setState(() {
      _busy = true;
      _error = _notice = null;
    });
    try {
      await action();
      if (mounted) setState(_refresh);
    } catch (error) {
      if (mounted) setState(() => _error = error.toString());
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  /// Gives [read] the player and starts it. One read sounds at a time.
  Future<void> _play(SavedRead read) async {
    if (_busy || _starting) return;
    _starting = true;
    try {
      // An old file is rewritten first, which can take a while: until then no
      // other button can be pressed.
      setState(() => _busy = true);
      try {
        await _upgraded;
        await _quiet();
      } finally {
        if (mounted) setState(() => _busy = false);
      }
      if (!mounted) return;
      setState(() {
        _error = _notice = null;
        _playing = read.id;
        _player = GlobalKey<CompletedReadPlayerState>();
      });
      WidgetsBinding.instance.addPostFrameCallback(
        (_) => _player.currentState?.play(),
      );
    } catch (error) {
      if (mounted) setState(() => _error = error.toString());
    } finally {
      _starting = false;
    }
  }

  Future<void> _share(ReadFiles files, SavedRead read) => _action(() async {
    final strings = appStrings(context);
    await _upgraded;
    try {
      await files.share(read);
    } catch (_) {
      throw _Told(strings.viewShareFailed);
    }
  });

  Future<void> _giveFeedback(ReadFeedback feedback, SavedRead read) =>
      _action(() async {
        final strings = appStrings(context);
        await _upgraded;
        await _quiet();
        try {
          if (await feedback.open(read)) _notice = strings.viewFeedbackSaved;
        } on FeedbackNotesTooLong {
          throw _Told(strings.viewFeedbackNotesTooLong);
        } on ReadTooLongForFeedback {
          throw _Told(strings.viewFeedbackTooLong);
        } catch (_) {
          throw _Told(strings.viewFeedbackFailed);
        }
      });

  Future<void> _delete(SavedRead read) async {
    if (read.id == _playing) {
      await _quiet();
      _playing = null;
    }
    try {
      await widget.feedback?.forget(read);
    } catch (_) {
      // An unreadable entry has no draft that can be found.
    }
    await widget.library.delete(read);
  }

  Future<void> _shareFeedback(ReadFiles files, SavedRead read) =>
      _action(() async {
        final strings = appStrings(context);
        try {
          await files.shareFeedback(read, ReadFeedback.fileOf(read).path);
        } catch (_) {
          throw _Told(strings.viewShareFailed);
        }
      });

  Future<void> _saveToMusic(ReadFiles files, SavedRead read) =>
      _action(() async {
        final strings = appStrings(context);
        await _upgraded;
        try {
          final name = await files.saveToMusic(read);
          _notice = strings.viewSavedToMusic(name);
        } catch (_) {
          throw _Told(strings.viewMusicFailed);
        }
      });

  /// The language [read] was made in, where it says so, and when it was saved.
  String _made(AppLocalizations strings, SavedRead read) {
    final at = read.savedAt.toLocal();
    final format = MaterialLocalizations.of(context);
    return [
      if (recordedReadLanguage(read.options) case final language?)
        strings.readerLanguageName(language),
      format.formatShortDate(at),
      format.formatTimeOfDay(
        TimeOfDay.fromDateTime(at),
        alwaysUse24HourFormat: true,
      ),
    ].join(' · ');
  }

  @override
  Widget build(BuildContext context) => Scaffold(
    appBar: AppBar(title: Text(appStrings(context).viewSaved)),
    body: FutureBuilder<(List<SavedRead>, List<PendingReadInfo>)>(
      future: _contents,
      builder: (context, snapshot) {
        if (snapshot.hasError) {
          return Center(
            child: Text(
              appStrings(context).viewLoadError((snapshot.error).toString()),
            ),
          );
        }
        if (!snapshot.hasData) {
          return const Center(child: CircularProgressIndicator());
        }
        final (reads, pending) = snapshot.data!;
        final strings = appStrings(context);
        final colors = Theme.of(context).colorScheme;
        Widget said(String text, [Color? color]) => Padding(
          padding: const EdgeInsets.fromLTRB(16, 8, 16, 0),
          child: Semantics(
            liveRegion: true,
            child: Text(text, style: TextStyle(color: color)),
          ),
        );
        return Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            if (_error case final error?) said(error, colors.error),
            if (_notice case final notice?) said(notice),
            Expanded(
              child: reads.isEmpty && pending.isEmpty
                  ? const _NoReads()
                  : SavedReadsList(
                      reads: reads,
                      pending: pending,
                      lengths: _lengths,
                      enabled: !_busy,
                      made: (read) => _made(strings, read),
                      playing: _playing,
                      player: (read) => CompletedReadPlayer(
                        key: _player,
                        path: read.audioPath,
                        enabled: !_busy,
                        createAudio: widget.createAudio,
                        // The file went, or was damaged, after the list came.
                        onLost: () {
                          if (!mounted || _playing != read.id) return;
                          setState(() {
                            _lengths[read.id] = null;
                            _playing = null;
                          });
                        },
                      ),
                      onPlay: _play,
                      onDelete: (read) => _action(() => _delete(read)),
                      onRecover: (read) => _action(() async {
                        await widget.library.publish(read.token);
                      }),
                      onDiscard: (read) => _action(
                        () => widget.library.discardPending(read.token),
                      ),
                      options: _options,
                    ),
            ),
          ],
        );
      },
    ),
  );

  /// What can be done with [read] outside ggtts, where the system has it.
  Widget? _options(SavedRead read) {
    final files = widget.files;
    if (files == null || read.missing || read.invalid) return null;
    final strings = appStrings(context);
    return PopupMenuButton<void>(
      tooltip: strings.viewMore,
      enabled: !_busy,
      itemBuilder: (context) => [
        PopupMenuItem(
          onTap: () => _share(files, read),
          child: Text(strings.viewShare),
        ),
        if (_music)
          PopupMenuItem(
            onTap: () => _saveToMusic(files, read),
            child: Text(strings.viewSaveToMusic),
          ),
        if (widget.feedback case final feedback?)
          PopupMenuItem(
            onTap: () => _giveFeedback(feedback, read),
            child: Text(strings.viewGiveFeedback),
          ),
        if (ReadFeedback.fileOf(read).existsSync())
          PopupMenuItem(
            onTap: () => _shareFeedback(files, read),
            child: Text(strings.viewShareFeedback),
          ),
      ],
    );
  }
}

/// The page before anything is saved.
class _NoReads extends StatelessWidget {
  const _NoReads();

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    final theme = Theme.of(context);
    return Center(
      child: SingleChildScrollView(
        padding: const EdgeInsets.all(32),
        child: Column(
          key: const Key('no_reads'),
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(
              Icons.library_music_outlined,
              size: 48,
              color: theme.colorScheme.onSurfaceVariant,
            ),
            const SizedBox(height: 16),
            Text(
              strings.viewEmpty,
              textAlign: TextAlign.center,
              style: theme.textTheme.titleMedium,
            ),
            const SizedBox(height: 8),
            Text(
              strings.viewEmptyHint,
              textAlign: TextAlign.center,
              style: theme.textTheme.bodyMedium,
            ),
          ],
        ),
      ),
    );
  }
}

/// Saved and recoverable reads, each a card. The one in [playing] has the
/// player in place of its play button.
class SavedReadsList extends StatelessWidget {
  const SavedReadsList({
    super.key,
    required this.reads,
    required this.pending,
    required this.lengths,
    required this.made,
    required this.player,
    required this.onPlay,
    required this.onDelete,
    required this.onRecover,
    required this.onDiscard,
    required this.options,
    this.playing,
    this.enabled = true,
  });

  final List<SavedRead> reads;
  final List<PendingReadInfo> pending;

  /// By a read's ID: null for a recording that is empty or damaged, and absent
  /// while it is not known.
  final Map<String, Duration?> lengths;

  /// The language and date of a read.
  final String Function(SavedRead read) made;
  final String? playing;
  final Widget Function(SavedRead read) player;
  final bool enabled;
  final void Function(SavedRead read) onPlay, onDelete;
  final void Function(PendingReadInfo read) onRecover, onDiscard;

  /// The menu of a read, or null where it has none.
  final Widget? Function(SavedRead read) options;

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    Widget heading(String text) => Padding(
      padding: const EdgeInsets.fromLTRB(4, 8, 4, 8),
      child: Text(text, style: Theme.of(context).textTheme.titleMedium),
    );
    return Align(
      alignment: Alignment.topCenter,
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 720),
        child: ListView(
          padding: const EdgeInsets.all(12),
          children: [
            if (pending.isNotEmpty) ...[
              heading(strings.viewRecoverable),
              for (final read in pending) _pending(context, read),
              // The page's title says it, unless others are above.
              if (reads.isNotEmpty) heading(strings.viewSaved),
            ],
            for (final read in reads) _saved(context, read),
          ],
        ),
      ),
    );
  }

  /// With the 48 dp button and the gap after it, text starts at 72.
  static const _tilePadding = EdgeInsetsDirectional.fromSTEB(8, 0, 4, 0);

  Widget _card(
    BuildContext context, {
    required String id,
    required Widget tile,
    Key? key,
    Widget? player,
    bool broken = false,
  }) {
    final strings = appStrings(context);
    final theme = Theme.of(context);
    final length = lengths[id];
    final damaged = !broken && lengths.containsKey(id) && length == null;
    return Card.filled(
      key: key ?? ValueKey('card-$id'),
      margin: const EdgeInsets.only(bottom: 8),
      clipBehavior: Clip.antiAlias,
      color: player == null
          ? theme.colorScheme.surfaceContainer
          : theme.colorScheme.secondaryContainer,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          tile,
          if (player != null)
            Padding(
              padding: const EdgeInsets.fromLTRB(4, 0, 4, 4),
              child: _KeptAlive(child: player),
            )
          else if (damaged || length != null)
            Padding(
              // Under the text, beside the play button.
              padding: const EdgeInsetsDirectional.fromSTEB(72, 0, 16, 12),
              child: Text(
                damaged
                    ? strings.viewDamagedAudio
                    : strings.viewReadLength(playerClock(strings, length!)),
                key: ValueKey('length-$id'),
                style: theme.textTheme.bodySmall?.copyWith(
                  color: damaged
                      ? theme.colorScheme.error
                      : theme.colorScheme.onSurfaceVariant,
                ),
              ),
            ),
        ],
      ),
    );
  }

  Widget _pending(BuildContext context, PendingReadInfo read) {
    final strings = appStrings(context);
    return _card(
      context,
      id: read.token,
      // Another one than the saved read's: recovered, it is another card.
      key: ValueKey('pending-card-${read.token}'),
      broken: read.invalid,
      tile: ListTile(
        key: ValueKey('pending-${read.token}'),
        contentPadding: _tilePadding,
        title: Text(
          read.invalid ? strings.viewInvalidPending : read.text,
          maxLines: 2,
          overflow: TextOverflow.ellipsis,
        ),
        subtitle: read.invalid
            ? Text(strings.viewRecoverError((read.problem).toString()))
            : switch (recordedReadLanguage(read.options)) {
                final language? => Text(strings.readerLanguageName(language)),
                null => null,
              },
        leading: IconButton(
          tooltip: strings.viewRecover,
          onPressed: !enabled || read.invalid ? null : () => onRecover(read),
          icon: const Icon(Icons.save),
        ),
        trailing: IconButton(
          tooltip: strings.viewDiscard,
          onPressed: enabled ? () => onDiscard(read) : null,
          icon: const Icon(Icons.delete),
        ),
      ),
    );
  }

  Widget _saved(BuildContext context, SavedRead read) {
    final strings = appStrings(context);
    final active = read.id == playing && !read.missing && !read.invalid;
    final damaged = lengths.containsKey(read.id) && lengths[read.id] == null;
    return _card(
      context,
      id: read.id,
      broken: read.missing || read.invalid,
      player: active ? player(read) : null,
      tile: ListTile(
        key: ValueKey('saved-${read.id}'),
        contentPadding: active
            ? const EdgeInsetsDirectional.fromSTEB(16, 0, 4, 0)
            : _tilePadding,
        title: Text(
          read.invalid ? strings.viewInvalidRead : read.text,
          maxLines: 2,
          overflow: TextOverflow.ellipsis,
        ),
        subtitle: Text(
          read.invalid
              ? strings.viewMetaError((read.problem).toString())
              : read.missing
              ? strings.viewMissingAudio
              : made(read),
        ),
        leading: active
            ? null
            : IconButton(
                tooltip: strings.viewPlay,
                onPressed:
                    !enabled || read.missing || read.invalid || damaged
                    ? null
                    : () => onPlay(read),
                icon: const Icon(Icons.play_arrow),
              ),
        trailing: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            ?options(read),
            IconButton(
              tooltip: read.invalid
                  ? strings.viewRemoveInvalid
                  : read.missing
                  ? strings.viewRemoveMissing
                  : strings.viewDelete,
              onPressed: enabled ? () => onDelete(read) : null,
              icon: const Icon(Icons.delete),
            ),
          ],
        ),
      ),
    );
  }
}

/// Keeps the player, and its sound, while its card is scrolled out of sight.
class _KeptAlive extends StatefulWidget {
  const _KeptAlive({required this.child});
  final Widget child;

  @override
  State<_KeptAlive> createState() => _KeptAliveState();
}

class _KeptAliveState extends State<_KeptAlive>
    with AutomaticKeepAliveClientMixin {
  @override
  bool get wantKeepAlive => true;

  @override
  Widget build(BuildContext context) {
    super.build(context);
    return widget.child;
  }
}

/// A failure in the reader's own words.
class _Told implements Exception {
  _Told(this.message);
  final String message;
  @override
  String toString() => message;
}
