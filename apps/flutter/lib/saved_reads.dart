import 'dart:convert';
import 'dart:io';
import 'dart:isolate';
import 'dart:math';

import 'flac.dart';
import 'ggtts.dart';

class SavedRead {
  SavedRead({
    required this.id,
    required this.text,
    required this.options,
    required this.audioPath,
    required this.missing,
    required this.savedAt,
    this.problem,
  });
  final String id, text, audioPath;
  final Map<String, Object?> options;
  final bool missing;
  final DateTime savedAt;

  /// A metadata failure; invalid entries can still be explicitly removed.
  final String? problem;
  bool get invalid => problem != null;
}

/// A completed stage recoverable after the rendering isolate or app exits.
class PendingReadInfo {
  PendingReadInfo({
    required this.token,
    required this.text,
    required this.options,
    this.problem,
    this.audioPath = '',
    DateTime? completedAt,
  }) : completedAt =
           completedAt ?? DateTime.fromMillisecondsSinceEpoch(0, isUtc: true);
  final String token, text;
  final Map<String, Object?> options;
  final String? problem;

  /// The stage's whole-read FLAC.
  final String audioPath;

  /// When the read finished (its ready marker was written).
  final DateTime completedAt;
  bool get invalid => problem != null;
}

/// An app-private library; callers supply a durable application directory.
class SavedReads {
  SavedReads(this.root);
  final Directory root;
  static final _idPattern = RegExp(r'^[0-9a-f]{32}$');
  String _path(String name) => '${root.path}${Platform.pathSeparator}$name';
  String _audio(String id) => '${_path(id)}${Platform.pathSeparator}audio.flac';

  /// Create a hidden staging directory; it is not a saved read until save().
  Future<PendingRead> begin({
    required String text,
    required Map<String, Object?> options,
  }) async {
    final optionsJson = jsonEncode(options); // snapshot before the first await
    final random = Random.secure();
    final id = List.generate(
      16,
      (_) => random.nextInt(256).toRadixString(16).padLeft(2, '0'),
    ).join();
    await root.create(recursive: true);
    final staging = Directory(_path('.$id.tmp'));
    if (await staging.exists() || await Directory(_path(id)).exists()) {
      throw FileSystemException('saved-read ID collision', id);
    }
    await staging.create();
    try {
      await File('${staging.path}${Platform.pathSeparator}pending.json')
          .writeAsString(
            jsonEncode({
              'version': 1,
              'id': id,
              'text': text,
              'options': jsonDecode(optionsJson),
            }),
            flush: true,
          );
      return PendingRead._(staging, id);
    } catch (_) {
      await staging.delete(recursive: true);
      rethrow;
    }
  }

  static Future<FileSystemEntityType> _type(String path) =>
      FileSystemEntity.type(path, followLinks: false);

  Future<void> _requireDirectory(String path) async {
    if (await _type(path) != FileSystemEntityType.directory) {
      throw FileSystemException('expected a real directory', path);
    }
  }

  Future<bool> _regularFile(String path) async =>
      await _type(path) == FileSystemEntityType.file;

  Future<bool> _ready(String path) async {
    if (!await _regularFile(path)) return false;
    try {
      return await File(path).readAsString() == 'ready';
    } on FileSystemException {
      return false;
    } on FormatException {
      return false;
    }
  }

  Future<Map<String, dynamic>> _metadata(String path, String id) async {
    if (!await _regularFile(path)) {
      throw FormatException('metadata unavailable');
    }
    final value = jsonDecode(await File(path).readAsString());
    if (value is! Map<String, dynamic> ||
        value['version'] != 1 ||
        value['id'] != id ||
        value['text'] is! String ||
        value['options'] is! Map<String, dynamic>) {
      throw FormatException('invalid metadata');
    }
    return value;
  }

  /// Completed stages only. Never removes or assumes ownership of live stages.
  Future<List<PendingReadInfo>> completedPending() async {
    if (!await root.exists()) return [];
    final result = <PendingReadInfo>[];
    final pattern = RegExp(r'^\.([0-9a-f]{32})\.tmp$');
    await for (final entity in root.list(followLinks: false)) {
      if (entity is! Directory) continue;
      final name = entity.uri.pathSegments.where((s) => s.isNotEmpty).last;
      final match = pattern.firstMatch(name);
      if (match == null) continue;
      final token = match.group(1)!;
      if (!await _ready('${entity.path}${Platform.pathSeparator}ready')) {
        continue;
      }
      try {
        final metadata = await _metadata(
          '${entity.path}${Platform.pathSeparator}pending.json',
          token,
        );
        if (!await _regularFile(
          '${entity.path}${Platform.pathSeparator}audio.flac',
        )) {
          throw FormatException('pending audio unavailable');
        }
        result.add(
          PendingReadInfo(
            token: token,
            text: metadata['text'] as String,
            options: (metadata['options'] as Map).cast<String, Object?>(),
            audioPath: '${entity.path}${Platform.pathSeparator}audio.flac',
            completedAt: (await FileStat.stat(
              '${entity.path}${Platform.pathSeparator}ready',
            )).modified.toUtc(),
          ),
        );
      } catch (e) {
        result.add(
          PendingReadInfo(
            token: token,
            text: '',
            options: {},
            problem: e.toString(),
          ),
        );
      }
    }
    return result;
  }

  /// Publish a completed worker's token only after the user selects Save.
  Future<SavedRead> publish(String token) async {
    if (!_idPattern.hasMatch(token)) {
      throw ArgumentError('invalid pending-read token');
    }
    final staging = Directory(_path('.$token.tmp'));
    if (await _type(staging.path) == FileSystemEntityType.notFound) {
      throw StateError('pending read is not complete');
    }
    await _requireDirectory(staging.path);
    if (!await _ready('${staging.path}${Platform.pathSeparator}ready')) {
      throw StateError('pending read is not complete');
    }
    final metadata = await _metadata(
      '${staging.path}${Platform.pathSeparator}pending.json',
      token,
    );
    if (!await _regularFile(
      '${staging.path}${Platform.pathSeparator}audio.flac',
    )) {
      throw FormatException('pending audio unavailable');
    }
    final outputMetadata = '${staging.path}${Platform.pathSeparator}read.json';
    if (await _type(outputMetadata) != FileSystemEntityType.notFound &&
        !await _regularFile(outputMetadata)) {
      throw FileSystemException('unsafe metadata path', outputMetadata);
    }
    final savedAt = DateTime.now().toUtc();
    final options = (metadata['options'] as Map).cast<String, Object?>();
    final text = metadata['text'] as String;
    await File('${staging.path}${Platform.pathSeparator}read.json')
        .writeAsString(
          jsonEncode({
            'version': 1,
            'id': token,
            'text': text,
            'options': options,
            'saved_at': savedAt.toIso8601String(),
          }),
          flush: true,
        );
    if (await _type(_path(token)) != FileSystemEntityType.notFound) {
      throw StateError('saved-read ID collision');
    }
    await staging.rename(_path(token));
    return SavedRead(
      id: token,
      text: text,
      options: options,
      audioPath: _audio(token),
      missing: false,
      savedAt: savedAt,
    );
  }

  /// Discard a completed staging token; never follows a caller-supplied path.
  Future<void> discardPending(String token) async {
    if (!_idPattern.hasMatch(token)) {
      throw ArgumentError('invalid pending-read token');
    }
    final staging = Directory(_path('.$token.tmp'));
    final type = await _type(staging.path);
    if (type == FileSystemEntityType.notFound) return;
    await _requireDirectory(staging.path);
    await staging.delete(recursive: true);
  }

  /// Save renames the entire stage, preserving the original ready marker.
  /// Skip older files before reading potentially large text and option maps.
  Future<({String id, String audioPath})?> newestSavedMatch(
    String option,
    String value, {
    DateTime? newerThan,
  }) async {
    if (!await root.exists()) return null;
    ({String id, String audioPath})? best;
    await for (final entity in root.list(followLinks: false)) {
      if (entity is! Directory) continue;
      final id = entity.uri.pathSegments.where((s) => s.isNotEmpty).last;
      if (!_idPattern.hasMatch(id)) continue;
      final marker = '${entity.path}${Platform.pathSeparator}ready';
      try {
        if (!await _regularFile(marker)) continue;
        final completed = (await FileStat.stat(marker)).modified.toUtc();
        if (newerThan != null && !completed.isAfter(newerThan)) continue;
        final metadata = await _metadata(
          '${entity.path}${Platform.pathSeparator}read.json',
          id,
        );
        final savedAt = metadata['saved_at'];
        if (savedAt is! String ||
            DateTime.tryParse(savedAt) == null ||
            metadata['options'][option] != value ||
            !await _ready(marker) ||
            !await _regularFile(_audio(id))) {
          continue;
        }
        best = (id: id, audioPath: _audio(id));
        newerThan = completed;
      } on FileSystemException {
        // A removed or unreadable entry cannot disqualify other matches.
        continue;
      } on FormatException {
        continue;
      }
    }
    return best;
  }

  Future<List<SavedRead>> list() async {
    if (!await root.exists()) return [];
    final reads = <SavedRead>[];
    await for (final entity in root.list(followLinks: false)) {
      if (entity is! Directory) continue;
      final id = entity.uri.pathSegments.where((s) => s.isNotEmpty).last;
      if (!_idPattern.hasMatch(id)) continue;
      final path = _audio(id);
      final missing = !await _regularFile(path);
      try {
        final metadata = await _metadata(
          '${entity.path}${Platform.pathSeparator}read.json',
          id,
        );
        final savedAt = DateTime.parse(metadata['saved_at'] as String);
        reads.add(
          SavedRead(
            id: id,
            text: metadata['text'] as String,
            options: (metadata['options'] as Map).cast<String, Object?>(),
            audioPath: path,
            missing: missing,
            savedAt: savedAt,
          ),
        );
      } catch (e) {
        reads.add(
          SavedRead(
            id: id,
            text: '',
            options: {},
            audioPath: path,
            missing: missing,
            savedAt: DateTime.fromMillisecondsSinceEpoch(0, isUtc: true),
            problem: e.toString(),
          ),
        );
      }
    }
    reads.sort((a, b) => b.savedAt.compareTo(a.savedAt));
    return reads;
  }

  /// Rewrites saved and completed reads written before the FLAC layout fix
  /// in the layout Android plays (#895), samples unchanged. Files already in
  /// that layout, or not this app's stream, are left alone; a file that fails
  /// keeps its original and is tried again on the next call. Returns how many
  /// files were rewritten.
  Future<int> upgradeAudioLayout() async {
    final paths = [
      for (final read in await list())
        if (!read.missing) read.audioPath,
      for (final read in await completedPending())
        if (read.audioPath.isNotEmpty) read.audioPath,
    ];
    var upgraded = 0;
    for (final path in paths) {
      try {
        if (!await flacLayoutMayNeedUpgrade(File(path))) continue;
        // Off the UI isolate: a long read is tens of megabytes to check.
        if (await Isolate.run(() => upgradeFlacLayout(File(path))) ==
            FlacUpgrade.upgraded) {
          upgraded++;
        }
      } catch (_) {
        // The original stays; the next opening tries again.
      }
    }
    return upgraded;
  }

  Future<void> delete(SavedRead read) async {
    if (!_idPattern.hasMatch(read.id)) {
      throw ArgumentError('invalid saved-read ID');
    }
    final dir = Directory(_path(read.id));
    final type = await _type(dir.path);
    if (type == FileSystemEntityType.notFound) return;
    await _requireDirectory(dir.path);
    await dir.delete(recursive: true);
  }
}

class PendingRead {
  PendingRead._(this._staging, this._id)
    : _writer = FlacWriter(
        File('${_staging.path}${Platform.pathSeparator}audio.flac'),
      );
  final Directory _staging;
  final String _id;
  final FlacWriter _writer;
  bool _finished = false, _done = false;

  /// Where this read's narrator is kept beside its FLAC (`anchor.wav`): the
  /// engine writes the one the read sets there (`render.anchor_out`), and a
  /// read given a narrator keeps a copy of it there ([keepGivenAnchor]). It
  /// moves with the stage when the read is saved.
  String get anchorPath =>
      '${_staging.path}${Platform.pathSeparator}anchor.wav';

  /// Keep a copy of the narrator this read was given, so Render again and a
  /// pin find it beside the read's audio like one the read set itself.
  Future<void> keepGivenAnchor(String clip) => File(clip).copy(anchorPath);

  /// The staging FLAC, which a move reads back while it grows (#1396).
  String get audioPath => '${_staging.path}${Platform.pathSeparator}audio.flac';

  /// Write synchronously from the render callback on the worker isolate.
  void append(Pcm piece) {
    if (_finished || _done) throw StateError('read is not accepting audio');
    _writer.append(piece);
  }

  /// Close the file and return a sendable token for the UI isolate.
  String finish() {
    if (_finished || _done) throw StateError('read is already finished');
    _writer.finish();
    final marker = File('${_staging.path}${Platform.pathSeparator}ready');
    final temporary = File(
      '${_staging.path}${Platform.pathSeparator}.ready.tmp',
    );
    temporary.writeAsStringSync('ready', flush: true);
    temporary.renameSync(marker.path);
    _finished = true;
    return _id;
  }

  Future<void> discard() async {
    if (_done) return;
    _writer.close();
    if (await _staging.exists()) await _staging.delete(recursive: true);
    _done = true;
  }
}
