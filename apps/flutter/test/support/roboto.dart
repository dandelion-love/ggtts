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
  for (final root in roots) {
    for (final relative in [
      'bin/cache/artifacts/material_fonts/$name',
      'cache/artifacts/material_fonts/$name',
      'artifacts/material_fonts/$name',
      'material_fonts/$name',
    ]) {
      final file = File('$root/$relative');
      if (file.existsSync()) return file;
    }
  }
  throw StateError(
    'Roboto not found in the Flutter SDK (tried $roots). '
    'Run `flutter precache --universal` to fetch the material fonts.',
  );
}
