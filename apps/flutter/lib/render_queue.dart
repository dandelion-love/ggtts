import 'dart:convert';
import 'dart:io';
import 'dart:math';

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import 'app_strings.dart';
import 'saved_reads.dart';

/// The saved read option that names the queued passage a read was made for.
const renderLaterOption = 'render_later';

/// A passage queued to be rendered, with what its read is made with. The model
/// files are not here: they are opened when its turn comes, and [model] says
/// which ones it was queued for.
@immutable
class RenderLater {
  const RenderLater({
    required this.id,
    required this.text,
    required this.model,
    required this.render,
    this.speaker,
    this.clone,
    this.anchor,
    this.send,
    this.shown,
    this.error,
  });

  final String id, text, model;

  /// The read's `render` document.
  final Map<String, Object?> render;

  /// The model's own voice, a voice made on the phone, and the pinned
  /// narrator, where there is one.
  final String? speaker, clone, anchor;

  /// The reading language, as `ReadLanguage.send` and `ReadLanguage.shown`.
  final String? send, shown;

  /// Why it could not be rendered, or null while it waits.
  final String? error;

  RenderLater _with(String? error) => RenderLater(
    id: id,
    text: text,
    model: model,
    render: render,
    speaker: speaker,
    clone: clone,
    anchor: anchor,
    send: send,
    shown: shown,
    error: error,
  );

  Map<String, Object?> _toJson() => {
    'id': id,
    'text': text,
    'model': model,
    'render': render,
    'speaker': ?speaker,
    'clone': ?clone,
    'anchor': ?anchor,
    'send': ?send,
    'shown': ?shown,
    'error': ?error,
  };

  static RenderLater _fromJson(Map<String, Object?> json) => RenderLater(
    id: json['id'] as String,
    text: json['text'] as String,
    model: json['model'] as String,
    render: (json['render'] as Map).cast<String, Object?>(),
    speaker: json['speaker'] as String?,
    clone: json['clone'] as String?,
    anchor: json['anchor'] as String?,
    send: json['send'] as String?,
    shown: json['shown'] as String?,
    error: json['error'] as String?,
  );
}

/// Passages waiting to be rendered (#1545), in a small file, so they are still
/// there after the app is closed or killed. A passage leaves the file only
/// after its read is in Saved reads; [settle] finds one that was saved just
/// before the app was killed, so none is rendered or saved twice.
class RenderQueue extends ChangeNotifier {
  RenderQueue(this.file);
  final File file;

  List<RenderLater> _passages = const [];
  Future<void> _turn = Future.value();

  /// The passage being rendered now. The list that is open follows it.
  String? get current => _current;
  String? _current;
  set current(String? id) {
    _current = id;
    notifyListeners();
  }

  List<RenderLater> get passages => _passages;
  Iterable<RenderLater> get waiting => _passages.where((p) => p.error == null);

  static String newId() {
    final random = Random.secure();
    return [
      for (var i = 0; i < 16; i++)
        random.nextInt(256).toRadixString(16).padLeft(2, '0'),
    ].join();
  }

  /// Reads the file, which another reader screen may have changed.
  Future<void> load() => _change(null);

  Future<void> add(RenderLater passage) => _change((all) => [...all, passage]);

  Future<void> remove(String id) =>
      _change((all) => [...all.where((p) => p.id != id)]);

  Future<void> fail(String id, String error) => _change(
    (all) => [for (final p in all) p.id == id ? p._with(error) : p],
  );

  /// Lets the passages that failed be tried again.
  Future<void> retry() =>
      _change((all) => [for (final p in all) p._with(null)]);

  /// The next passage for [model].
  RenderLater? next(String model) =>
      waiting.where((p) => p.model == model).firstOrNull;

  /// Whether [passage] has its read already, from before the app was killed: it
  /// is saved if it was not yet, and leaves the queue.
  Future<bool> settle(RenderLater passage, SavedReads library) async {
    final saved = (await library.list()).any(
      (read) => read.options[renderLaterOption] == passage.id,
    );
    if (!saved) {
      final made = (await library.completedPending())
          .where((read) => read.options[renderLaterOption] == passage.id)
          .firstOrNull;
      if (made == null) return false;
      await library.publish(made.token);
    }
    await remove(passage.id);
    return true;
  }

  /// Applies [change] to what the file holds now, one change after the other
  /// here and, by a lock file, in every reader screen: each has a queue of its
  /// own, and none may write over another's passage.
  Future<void> _change(
    List<RenderLater> Function(List<RenderLater> all)? change,
  ) {
    final turn = _turn.catchError((Object _) {}).then((_) async {
      if (change == null) {
        // The file is only ever replaced as a whole, so reading needs no lock.
        _passages = List.unmodifiable(await _read());
        notifyListeners();
        return;
      }
      await file.parent.create(recursive: true);
      final lock = File('${file.path}.lock');
      await _take(lock);
      try {
        final all = change(await _read());
        final temporary = File('${file.path}.tmp');
        await temporary.writeAsString(
          jsonEncode({
            'version': 1,
            'passages': [for (final p in all) p._toJson()],
          }),
          flush: true,
        );
        await temporary.rename(file.path);
        _passages = List.unmodifiable(all);
      } finally {
        try {
          await lock.delete();
        } on FileSystemException {
          // Taken for a killed app's, after a very slow write.
        }
      }
      notifyListeners();
    });
    _turn = turn;
    return turn;
  }

  /// A change takes milliseconds, so a lock this old is from a killed app.
  static const _stale = Duration(seconds: 10);

  static Future<void> _take(File lock) async {
    final waited = Stopwatch()..start();
    while (true) {
      try {
        await lock.create(exclusive: true);
        return;
      } on FileSystemException {
        // Longer than any lock is kept: the folder cannot be written to.
        if (waited.elapsed > _stale * 2) rethrow;
        final since = await lock.stat();
        if (since.type != FileSystemEntityType.notFound &&
            DateTime.now().difference(since.modified) > _stale) {
          try {
            await lock.delete();
          } on FileSystemException {
            // Another screen was first.
          }
        }
        await Future<void>.delayed(const Duration(milliseconds: 20));
      }
    }
  }

  /// One that cannot be read is put aside, not written over.
  Future<List<RenderLater>> _read() async {
    if (!await file.exists()) return const [];
    try {
      final document = jsonDecode(await file.readAsString());
      if (document is! Map || document['version'] != 1) {
        throw const FormatException('not a render queue');
      }
      return [
        for (final row in document['passages'] as List)
          RenderLater._fromJson((row as Map).cast<String, Object?>()),
      ];
    } on FileSystemException {
      rethrow;
    } catch (_) {
      await file.rename('${file.path}.unreadable');
      return const [];
    }
  }
}

/// The queue on the reader page: how many wait, Start or Stop, and the list.
class RenderQueueCard extends StatelessWidget {
  const RenderQueueCard({
    super.key,
    required this.queue,
    required this.model,
    required this.running,
    required this.message,
    this.onStart,
    this.onStop,
  });
  final RenderQueue queue;

  /// The reader's model: a passage queued for another waits for it.
  final String model;

  final bool running;

  /// A failure in the reader's words.
  final String Function(String error) message;
  final VoidCallback? onStart, onStop;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: queue,
    builder: (context, _) {
      final strings = appStrings(context);
      final failed = queue.passages.length - queue.waiting.length;
      final other = queue.waiting.where((p) => p.model != model).length;
      return Card.outlined(
        margin: EdgeInsets.zero,
        child: ListTile(
          key: const Key('render_queue'),
          onTap: () => _open(context),
          leading: const Icon(Icons.queue_music),
          title: Text(strings.queueTitle(queue.passages.length)),
          subtitle: failed == 0 && other == 0
              ? null
              : Text(
                  [
                    if (failed > 0) strings.queueFailed(failed),
                    if (other > 0) strings.queueOtherModel(other),
                  ].join(' '),
                ),
          trailing: running
              ? TextButton(onPressed: onStop, child: Text(strings.readerStop))
              : TextButton(
                  onPressed: onStart,
                  child: Text(strings.queueStart),
                ),
        ),
      );
    },
  );

  void _open(BuildContext context) => showDialog<void>(
    context: context,
    builder: (context) => ListenableBuilder(
      listenable: queue,
      builder: (context, _) {
        final strings = appStrings(context);
        return AlertDialog(
          title: Text(strings.queueTitle(queue.passages.length)),
          content: SizedBox(
            width: 480,
            child: ListView(
              shrinkWrap: true,
              children: [
                for (final passage in queue.passages)
                  ListTile(
                    key: ValueKey('queued-${passage.id}'),
                    contentPadding: EdgeInsets.zero,
                    title: Text(
                      passage.text,
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                    ),
                    subtitle: switch (passage) {
                      _ when passage.id == queue.current => Text(
                        strings.queueRendering,
                      ),
                      RenderLater(:final error?) => Text(message(error)),
                      _ when passage.model != model => Text(
                        strings.queueWaitsForModel,
                      ),
                      _ => null,
                    },
                    trailing: IconButton(
                      tooltip: strings.queueRemove,
                      onPressed: passage.id == queue.current
                          ? null
                          : () => queue.remove(passage.id),
                      icon: const Icon(Icons.close),
                    ),
                  ),
              ],
            ),
          ),
          actions: [
            TextButton(
              onPressed: () => Navigator.pop(context),
              child: Text(strings.queueClose),
            ),
          ],
        );
      },
    ),
  );
}
