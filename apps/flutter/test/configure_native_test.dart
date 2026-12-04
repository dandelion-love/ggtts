import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/ggtts.dart';

/// The ggtts library built by `cargo build -p ggtts-ffi`, or GGTTS_TEST_LIB.
String? builtLibrary() {
  final named = Platform.environment['GGTTS_TEST_LIB'];
  if (named != null && named.isNotEmpty) return named;
  final name = Platform.isWindows
      ? 'ggtts_ffi.dll'
      : Platform.isMacOS
      ? 'libggtts_ffi.dylib'
      : 'libggtts_ffi.so';
  for (final profile in ['debug', 'release']) {
    final path = '../../target/$profile/$name';
    if (File(path).existsSync()) return File(path).absolute.path;
  }
  return null;
}

void main() {
  final library = builtLibrary();
  test(
    'the app\'s configure reaches the library and the library saves its pick',
    () async {
      final cache = await Directory.systemTemp.createTemp('ggtts-configure-');
      addTearDown(() => cache.delete(recursive: true));
      final report = await configureNative({
        'load': {'offline': true, 'cache_dir': cache.path, 'device': 'cpu'},
      }, library: library);
      // Only the library can write these: the saved file, its version, and
      // the platform facts it picked from.
      expect(report['format'], 'ggtts-profile/1');
      expect(report['profile'], isIn(['desktop-cpu', 'android-cpu']));
      expect(report['ggtts'], isA<String>());
      expect(report['facts'], isA<Map>());
      final saved = File(report['saved'] as String);
      expect(saved.parent.absolute.path, cache.absolute.path);
      expect(
        jsonDecode(saved.readAsStringSync())['profile'],
        report['profile'],
      );
    },
    skip: library == null
        ? 'no built ggtts library: run cargo build -p ggtts-ffi, or set GGTTS_TEST_LIB'
        : false,
  );
}
