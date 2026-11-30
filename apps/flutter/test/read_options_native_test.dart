import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/read_options.dart';

void main() {
  final enabled =
      Platform.environment['GGTTS_NATIVE_OPTIONS_TEST'] == '1' &&
      Platform.environment['GGTTS_LIB'] != null;
  test('native load accepts partitioned render-only fields', () {
    final api = Ggtts(openGgtts());
    final saved = <String, Object?>{
      'load': {'engine': 'fake'},
      'render': {'seed': 7, 'stream_unit': 'frame'},
      'output': {'stream': 'levelled', 'stream_level_seconds': 2},
    };
    expect(() => api.load(saved), throwsA(isA<GgttsException>()));
    final handle = api.load(composeLoadDocument(saved, 'unused'));
    api.free(handle);
  }, skip: !enabled);
  test(
    'legacy native library accepts explicitly restored default mode',
    () {
      final api = Ggtts(openGgtts());
      expect(
        hasSchemaOption(api.optionsSchema(), 'render', 'stream_unit'),
        isFalse,
      );
      final saved = <String, Object?>{
        'load': {'engine': 'fake'},
        'render': {'stream_unit': 'frame'},
      };
      final handle = api.load(composeLoadDocument(saved, 'unused'));
      try {
        expect(
          () => api.renderStream(
            handle,
            'hello',
            renderOptions(saved: saved, frameStreaming: false),
            (_) => true,
          ),
          throwsA(isA<GgttsException>()),
        );
        var pieces = 0;
        api.renderStream(
          handle,
          'hello',
          renderOptions(
            saved: saved,
            frameStreaming: false,
            supportsStreamUnit: false,
          ),
          (_) {
            pieces++;
            return true;
          },
        );
        expect(pieces, greaterThan(0));
      } finally {
        api.free(handle);
      }
    },
    skip:
        Platform.environment['GGTTS_LEGACY_OPTIONS_TEST'] != '1' ||
        Platform.environment['GGTTS_LIB'] == null,
  );
}
