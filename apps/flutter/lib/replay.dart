import 'dart:convert';
import 'dart:io';

import 'saved_reads.dart';

/// The key under which a finished read's audio is replayed instead of rendered
/// again: the text, the load document (which model files, which voice) and the
/// render document (speed, quality, steering, seed), as canonical JSON.
///
/// * A model file the app reads through an Android shared-folder lease appears
///   in the load document as `/proc/self/fd/N`, which names a descriptor, not a
///   file. It is replaced by the file's pinned SHA-256 from [pins] (keyed by the
///   load role: `model`, `codec`, `codec_litert`, `voice`). A descriptor with no
///   pin gives no key, so that read always renders.
/// * Any other local path is kept with the file's size and modification time,
///   so replacing the file at the same path renders anew.
/// * `load.offline` is left out: it decides whether the engine may download,
///   not what it renders, and the app flips it between preparing and reading.
/// * Playback-only options are excluded. Adaptive planning is included because
///   its chunk boundaries can change the generated audio.
/// * The engine build ([engineBuild], the library's `"<version> <commit>"`) is
///   included, so after an update that changes how audio is rendered the read
///   renders afresh rather than replaying the old engine's audio. An unknown
///   build gives no key. Keys made before the build was part of them (version
///   1) never match a version 2 key, so those reads are no longer replayed;
///   unsaved ones expire through [pruneCompleted].
///
/// Returns null when the read must render.
Future<String?> replayKey({
  required String text,
  required Map<String, Object?> options,
  required String? engineBuild,
  Map<String, String> pins = const {},
}) async {
  if (engineBuild == null || engineBuild.trim().isEmpty) return null;
  final loadDocument = options['load_document'];
  final renderDocument = options['render_document'];
  if (loadDocument is! Map || renderDocument is! Map) return null;
  final load = Map<String, Object?>.from(
    jsonDecode(jsonEncode(loadDocument)) as Map,
  );
  final inner = load['load'];
  if (inner is Map) {
    final files = Map<String, Object?>.from(inner);
    files.remove('offline');
    for (final role in const ['model', 'codec', 'codec_litert', 'voice']) {
      final value = files[role];
      if (value is! String || value.isEmpty) continue;
      if (_descriptor.hasMatch(value)) {
        final pin = pins[role];
        if (pin == null || !_sha256.hasMatch(pin)) return null;
        files[role] = 'sha256:$pin';
      } else if (_localPath(value)) {
        final stat = await FileStat.stat(value);
        if (stat.type == FileSystemEntityType.notFound) return null;
        files[role] =
            '$value#size=${stat.size}'
            '&modified=${stat.modified.toUtc().microsecondsSinceEpoch}';
      }
    }
    load['load'] = files;
  }
  return _canonical({
    'version': 2,
    'engine_build': engineBuild,
    'text': text,
    'load_document': load,
    'render_document': renderDocument,
    if (options['planning_policy'] != null)
      'planning_policy': options['planning_policy'],
  });
}

final _descriptor = RegExp(r'^/proc/self/fd/[0-9]+$');
final _sha256 = RegExp(r'^[0-9a-f]{64}$');

bool _localPath(String value) =>
    !value.contains('://') &&
    (value.startsWith('/') ||
        value.startsWith(r'\\') ||
        RegExp(r'^[A-Za-z]:[\\/]').hasMatch(value));

String _canonical(Object? value) => jsonEncode(_sorted(value));

Object? _sorted(Object? value) {
  if (value is Map) {
    final keys = value.keys.map((k) => k.toString()).toList()..sort();
    return {for (final k in keys) k: _sorted(value[k])};
  }
  if (value is List) return value.map(_sorted).toList();
  return value;
}

/// A saved audio file has no playback-to-text evidence. Preserve an active
/// book follower by rendering again until replay can restore that evidence.
bool mayReplayRead({
  required bool renderAgain,
  required bool observeEvidence,
  required bool followsBook,
}) => !renderAgain && !observeEvidence && !followsBook;

/// The options key a read's stage stores its replay key under.
const replayKeyOption = 'replay_key';

/// The token identifies the completed player. Only pending audio can be
/// published or discarded through the reader.
typedef ReplayMatch = ({String token, String audioPath, bool pending});

/// Compare original completion times across both stores. A pending match
/// wins a tie so the latest unsaved take remains available to save.
Future<ReplayMatch?> findReplay(SavedReads library, String key) async {
  PendingReadInfo? best;
  for (final read in await library.completedPending()) {
    if (read.invalid || read.options[replayKeyOption] != key) continue;
    if (best == null || read.completedAt.isAfter(best.completedAt)) {
      best = read;
    }
  }
  final saved = await library.newestSavedMatch(
    replayKeyOption,
    key,
    newerThan: best?.completedAt,
  );
  if (saved != null) {
    return (token: saved.id, audioPath: saved.audioPath, pending: false);
  }
  if (best == null) return null;
  return (token: best.token, audioPath: best.audioPath, pending: true);
}

/// How many completed, unsaved reads the device keeps for replay.
const replayKeep = 20;

/// How much unsaved audio the open book may keep, in bytes: about ten hours.
/// The reader shows it beside **Read to end of book** (#1521).
const bookKeepBytes = 1000000000;

/// Keep only the newest [keep] completed, unsaved reads (and never [protect]),
/// so the audio kept for replay is bounded. The recordings of the open [book]
/// do not count there: they have [bookLimit] bytes, and the oldest go first.
/// Saved reads are never touched. Returns the tokens removed.
Future<List<String>> pruneCompleted(
  SavedReads library, {
  int keep = replayKeep,
  String? protect,
  Set<String> book = const {},
  int bookLimit = bookKeepBytes,
}) async {
  final reads = (await library.completedPending()).toList()
    ..sort((a, b) => b.completedAt.compareTo(a.completedAt));
  final removed = <String>[];
  var kept = 0, bookBytes = 0;
  for (final read in reads) {
    if (book.contains(read.token)) {
      try {
        bookBytes += await File(read.audioPath).length();
      } catch (_) {
        // A recording that cannot be read takes no room to speak of.
      }
      if (read.token == protect || bookBytes <= bookLimit) continue;
      await library.discardPending(read.token);
      removed.add(read.token);
      continue;
    }
    if (read.token == protect || kept < keep) {
      if (read.token != protect) kept++;
      continue;
    }
    await library.discardPending(read.token);
    removed.add(read.token);
  }
  return removed;
}
