import 'dart:io';

import 'package:flutter/services.dart';

/// Load the Flutter SDK's Roboto as the `Roboto` family, so layout in a test
/// measures text the way a phone does. The default test font draws every glyph
/// as a square of the font size, which hides width-dependent layout faults.
Future<void> loadRoboto() async {
  final file = _sdkFont('roboto-regular.ttf');
  final loader = FontLoader('Roboto')
    ..addFont(Future.value(ByteData.sublistView(await file.readAsBytes())));
  await loader.load();
}

File _sdkFont(String name) {
  final roots = <String>[
    if (Platform.environment['FLUTTER_ROOT'] case final root?) root,
  ];
  var dir = File(Platform.resolvedExecutable).parent;
  for (var i = 0; i < 12; i++) {
    roots.add(dir.path);
    if (dir.parent.path == dir.path) break;
    dir = dir.parent;
  }
  // The name's case differs between the SDK's cache on Windows and on Linux,
  // so the folder is listed and the name matched without case.
  final seen = <String>[];
  for (final root in roots) {
    for (final relative in [
      'bin/cache/artifacts/material_fonts',
      'cache/artifacts/material_fonts',
      'artifacts/material_fonts',
      'material_fonts',
    ]) {
      final dir = Directory('$root/$relative');
      if (!dir.existsSync()) continue;
      for (final entry in dir.listSync().whereType<File>()) {
        final base = entry.uri.pathSegments.last;
        if (base.toLowerCase() == name) return entry;
        seen.add(base);
      }
    }
  }
  throw StateError(
    'Roboto not found in the Flutter SDK (tried $roots; material_fonts '
    'held ${seen.isEmpty ? 'nothing' : seen.join(', ')}). '
    'Run `flutter precache --universal` to fetch the material fonts.',
  );
}
