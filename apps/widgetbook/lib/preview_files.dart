import 'dart:io';

import 'package:flutter/foundation.dart';

/// A browser has no files. There the stories' few small ones are kept in
/// memory, through the same `dart:io` calls that the app's widgets make.
/// Elsewhere this does nothing.
void usePreviewFiles() {
  if (kIsWeb) IOOverrides.global = PreviewFiles();
}

final class PreviewFiles extends IOOverrides {
  final _files = <String, Uint8List>{};
  var _made = 0;

  @override
  File createFile(String path) => _File(this, path);
  @override
  Directory createDirectory(String path) => _Directory(this, path);
  @override
  Directory getSystemTempDirectory() => _Directory(this, '/preview');
  @override
  Future<FileSystemEntityType> fseGetType(
    String path,
    bool followLinks,
  ) async => fseGetTypeSync(path, followLinks);
  @override
  FileSystemEntityType fseGetTypeSync(String path, bool followLinks) =>
      _files.containsKey(path)
      ? FileSystemEntityType.file
      : FileSystemEntityType.notFound;
}

class _Directory implements Directory {
  _Directory(this._all, this.path);
  final PreviewFiles _all;
  @override
  final String path;

  @override
  Directory createTempSync([String? prefix]) =>
      _Directory(_all, '$path/$prefix${_all._made++}');
  @override
  bool existsSync() => true;
  @override
  void deleteSync({bool recursive = false}) =>
      _all._files.removeWhere((name, _) => name.startsWith('$path/'));
  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

class _File implements File {
  _File(this._all, this.path);
  final PreviewFiles _all;
  @override
  final String path;

  Uint8List get _bytes =>
      _all._files[path] ?? (throw PathNotFoundException(path, const OSError()));

  @override
  Directory get parent =>
      _Directory(_all, path.substring(0, path.lastIndexOf('/')));
  @override
  bool existsSync() => _all._files.containsKey(path);
  @override
  Future<bool> exists() async => existsSync();
  @override
  Future<int> length() async => _bytes.length;
  @override
  void writeAsBytesSync(
    List<int> bytes, {
    FileMode mode = FileMode.write,
    bool flush = false,
  }) => _all._files[path] = Uint8List.fromList(bytes);
  @override
  Future<RandomAccessFile> open({FileMode mode = FileMode.read}) async =>
      _Open(_bytes);
  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

class _Open implements RandomAccessFile {
  _Open(this._bytes);
  final Uint8List _bytes;
  var _at = 0;

  @override
  Future<Uint8List> read(int count) async {
    final end = (_at + count).clamp(0, _bytes.length);
    final part = Uint8List.sublistView(_bytes, _at, end);
    _at = end;
    return part;
  }

  @override
  Future<void> close() async {}
  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}
