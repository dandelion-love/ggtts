import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/shared_engine_session.dart';

import 'shared_engine_session_test.dart' show CountingApi;

void main() {
  final env = Platform.environment;
  final enabled =
      env['GGTTS_REAL_SESSION'] == '1' &&
      env['GGTTS_LIB'] != null &&
      env['GGTTS_CACHE_DIR'] != null;
  test(
    'real Qwen stops in flight then renders on the same handle',
    () {
      final api = CountingApi(GgttsModelApi(Ggtts(openGgtts())));
      final cancellation = CancellationApi(openGgtts());
      final handle = api.load(
        {
          'load': {
            'offline': true,
            'cache_dir': env['GGTTS_CACHE_DIR'],
            'threads': 2,
            'max_frames': 120,
          },
        },
        (_) {},
        null,
        withProgress: false,
      );
      final stoppedToken = cancellation.create();
      final retryToken = cancellation.create();
      var cancelledPieces = 0;
      var retryPieces = 0;
      var retrySamples = 0;
      var cancelledAfterReturn = false;
      final baseline = <double>[];
      final retry = <double>[];
      final options = <String, Object?>{
        'render': {'seed': 42},
      };
      try {
        api.render(handle, '你好。', options, (pcm) {
          baseline.addAll(pcm.samples);
          return true;
        }, null);
        expect(baseline, isNotEmpty);
        expect(
          () => api.render(handle, '你好。今天天氣很好。我們一起去公園散步。', options, (pcm) {
            if (cancelledAfterReturn) fail('stopped callback escaped its read');
            cancelledPieces++;
            if (cancelledPieces == 1) cancellation.signal(stoppedToken);
            return true;
          }, stoppedToken),
          throwsA(isA<GgttsException>().having((e) => e.code, 'code', -5)),
        );
        cancelledAfterReturn = true;
        expect(cancelledPieces, 1);
        api.render(handle, '你好。', options, (pcm) {
          retryPieces++;
          retrySamples += pcm.samples.length;
          retry.addAll(pcm.samples);
          return true;
        }, retryToken);
        expect(cancelledPieces, 1);
        expect(retryPieces, greaterThan(0));
        expect(retrySamples, greaterThan(0));
        expect(
          retry,
          orderedEquals(baseline),
          reason: 'retry output must match the same seeded text before Stop',
        );
        expect(api.loads, 1);
        expect(api.frees, 0);
        print(
          'stop-retry: loads=${api.loads} frees=${api.frees} '
          'stopped_pieces=$cancelledPieces retry_pieces=$retryPieces '
          'retry_samples=$retrySamples',
        );
      } finally {
        cancellation.free(stoppedToken);
        cancellation.free(retryToken);
        api.free(handle);
      }
      expect(api.frees, 1);
    },
    timeout: const Timeout(Duration(minutes: 4)),
    skip: enabled ? false : 'Requires isolated real Qwen configuration',
  );
}
