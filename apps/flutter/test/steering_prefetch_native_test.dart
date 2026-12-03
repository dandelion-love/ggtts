import 'dart:ffi';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/ggtts.dart';

void main() {
  final library = Platform.environment['GGTTS_LIB'];
  final enabled =
      Platform.environment['GGTTS_PREFETCH_NATIVE_TEST'] == '1' &&
      library != null;
  test(
    'ABI 11 prefetch reports offline misses through the Dart binding',
    () async {
      final directory = await Directory.systemTemp.createTemp(
        'ggtts-prefetch-binding-',
      );
      try {
        final engine = Ggtts(DynamicLibrary.open(library!));
        expect(engine.abiVersion(), greaterThanOrEqualTo(11));
        expect(
          () => engine.prefetchSteer(
            'hf://jmtl/hk-cantonese-cc0-qwen3-tts-emotion-steering@v0.1.1/presets/sad.safetensors',
            cacheDir: directory.path,
            offline: true,
          ),
          throwsA(
            isA<GgttsException>().having(
              (error) => error.key,
              'key',
              'render.steer',
            ),
          ),
        );
      } finally {
        await directory.delete(recursive: true);
      }
    },
    skip: enabled ? false : 'Requires an ABI 11 native library',
  );
}
