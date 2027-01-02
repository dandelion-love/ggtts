import 'app_strings.dart';

import 'dart:io';

import 'package:audioplayers/audioplayers.dart';
import 'package:material_ui/material_ui.dart';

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
  }) : files = files ?? ReadFiles.platform,
       feedback = feedback ?? ReadFeedback.platform;
  final SavedReads library;

  /// Share and Save to Music, where the system has them.
  final ReadFiles? files;

  /// The offline feedback page, where the system has it.
  final ReadFeedback? feedback;
  @override
  State<SavedReadsPage> createState() => _SavedReadsPageState();
}

class _SavedReadsPageState extends State<SavedReadsPage> {
  AudioPlayer? _player;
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
      if (count > 0 && mounted) setState(_refresh);
    }, onError: (_) {});
  }

  void _refresh() {
    _contents = (() async => (
      await widget.library.list(),
      await widget.library.completedPending(),
    ))();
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

  Future<void> _play(SavedRead read) async {
    await _action(() async {
      await _upgraded;
      if (!await File(read.audioPath).exists()) return;
      await (_player ??= AudioPlayer()).play(DeviceFileSource(read.audioPath));
    });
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
  void dispose() {
    _player?.dispose();
    super.dispose();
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
        return Column(
          children: [
            if (_error != null)
              Text(
                _error!,
                style: TextStyle(color: Theme.of(context).colorScheme.error),
              ),
            if (_notice case final notice?)
              Semantics(liveRegion: true, child: Text(notice)),
            if (reads.isEmpty && pending.isEmpty)
              Text(appStrings(context).viewEmpty)
            else
              Expanded(
                child: ListView(
                  children: [
                    if (pending.isNotEmpty) ...[
                      ListTile(
                        title: Text(appStrings(context).viewRecoverable),
                      ),
                      for (final read in pending)
                        ListTile(
                          key: ValueKey('pending-${read.token}'),
                          title: Text(
                            read.invalid
                                ? appStrings(context).viewInvalidPending
                                : read.text,
                            maxLines: 2,
                            overflow: TextOverflow.ellipsis,
                          ),
                          subtitle: read.invalid
                              ? Text(
                                  appStrings(
                                    context,
                                  ).viewRecoverError((read.problem).toString()),
                                )
                              : switch (recordedReadLanguage(read.options)) {
                                  final language? => Text(
                                    appStrings(context)
                                        .readerLanguageName(language),
                                  ),
                                  null => null,
                                },
                          leading: IconButton(
                            tooltip: appStrings(context).viewRecover,
                            onPressed: _busy || read.invalid
                                ? null
                                : () => _action(() async {
                                    await widget.library.publish(read.token);
                                  }),
                            icon: const Icon(Icons.save),
                          ),
                          trailing: IconButton(
                            tooltip: appStrings(context).viewDiscard,
                            onPressed: _busy
                                ? null
                                : () => _action(
                                    () => widget.library.discardPending(
                                      read.token,
                                    ),
                                  ),
                            icon: const Icon(Icons.delete),
                          ),
                        ),
                    ],
                    if (reads.isNotEmpty) ...[
                      // The page's title says it, unless others are above.
                      if (pending.isNotEmpty)
                        ListTile(title: Text(appStrings(context).viewSaved)),
                      for (final read in reads)
                        ListTile(
                          key: ValueKey('saved-${read.id}'),
                          title: Text(
                            read.invalid
                                ? appStrings(context).viewInvalidRead
                                : read.text,
                            maxLines: 2,
                            overflow: TextOverflow.ellipsis,
                          ),
                          subtitle: Text(
                            read.invalid
                                ? appStrings(context)
                                      .viewMetaError((read.problem).toString())
                                : read.missing
                                ? appStrings(context).viewMissingAudio
                                : _made(appStrings(context), read),
                          ),
                          leading: IconButton(
                            tooltip: appStrings(context).viewPlay,
                            onPressed: _busy || read.missing || read.invalid
                                ? null
                                : () => _play(read),
                            icon: const Icon(Icons.play_arrow),
                          ),
                          trailing: Row(
                            mainAxisSize: MainAxisSize.min,
                            children: [
                              if (widget.files case final files?
                                  when !read.missing && !read.invalid)
                                PopupMenuButton<void>(
                                  tooltip: appStrings(context).viewMore,
                                  enabled: !_busy,
                                  itemBuilder: (context) => [
                                    PopupMenuItem(
                                      onTap: () => _share(files, read),
                                      child: Text(
                                        appStrings(context).viewShare,
                                      ),
                                    ),
                                    if (_music)
                                      PopupMenuItem(
                                        onTap: () => _saveToMusic(files, read),
                                        child: Text(
                                          appStrings(context).viewSaveToMusic,
                                        ),
                                      ),
                                    if (widget.feedback case final feedback?)
                                      PopupMenuItem(
                                        onTap: () =>
                                            _giveFeedback(feedback, read),
                                        child: Text(
                                          appStrings(context).viewGiveFeedback,
                                        ),
                                      ),
                                    if (ReadFeedback.fileOf(read).existsSync())
                                      PopupMenuItem(
                                        onTap: () =>
                                            _shareFeedback(files, read),
                                        child: Text(
                                          appStrings(context).viewShareFeedback,
                                        ),
                                      ),
                                  ],
                                ),
                              IconButton(
                                tooltip: read.invalid
                                    ? appStrings(context).viewRemoveInvalid
                                    : read.missing
                                    ? appStrings(context).viewRemoveMissing
                                    : appStrings(context).viewDelete,
                                onPressed: _busy
                                    ? null
                                    : () => _action(() => _delete(read)),
                                icon: const Icon(Icons.delete),
                              ),
                            ],
                          ),
                        ),
                    ],
                  ],
                ),
              ),
          ],
        );
      },
    ),
  );
}

/// A failure in the reader's own words.
class _Told implements Exception {
  _Told(this.message);
  final String message;
  @override
  String toString() => message;
}
