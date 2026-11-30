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
}
