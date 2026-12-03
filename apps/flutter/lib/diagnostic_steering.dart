import 'dart:io';
import 'dart:isolate';

import 'package:crypto/crypto.dart';
import 'package:path_provider/path_provider.dart';

import 'ggtts.dart';

/// A debug diagnostic using a fresh app-private directory, never a model folder.
Future<bool> diagnosticSteeringPrefetch() async {
  final parent = await getTemporaryDirectory();
  final directory = await parent.createTemp('ggtts-preset-probe-');
  final cachePath = directory.path;
  try {
    return await Isolate.run(() async {
      const uri =
          'hf://jmtl/hk-cantonese-cc0-qwen3-tts-emotion-steering@v0.1.1/presets/angry.safetensors#sha256=e3dbf5fb02262d2061e55eefb2ba8c0bc04b24ee3db1a496714cb2c2a370334b';
      const digest =
          'e3dbf5fb02262d2061e55eefb2ba8c0bc04b24ee3db1a496714cb2c2a370334b';
      final engine = Ggtts(openGgtts());
      if (!engine.supportsSteerPrefetch) return false;
      final online = engine.prefetchSteer(uri, cacheDir: cachePath);
      final offline = engine.prefetchSteer(
        uri,
        cacheDir: cachePath,
        offline: true,
      );
      if (online != offline ||
          !online.startsWith('$cachePath${Platform.pathSeparator}')) {
        return false;
      }
      final file = File(online);
      if (await file.length() != 41360) return false;
      return (await sha256.bind(file.openRead()).first).toString() == digest;
    });
  } finally {
    await directory.delete(recursive: true);
  }
}
