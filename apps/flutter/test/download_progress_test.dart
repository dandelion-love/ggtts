import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/download_progress.dart';

void main() {
  test('accepts bounded per-file progress and refuses malformed notices', () {
    final progress = DownloadProgress.parse(
      'model.gguf: 50 of 100 MB (50%), 1.0 MB/s',
    );
    expect(progress?.percent, 50);
    expect(progress?.completedMb, 50);
    expect(progress?.totalMb, 100);
    expect(progress?.speedMb, 1);
    for (final notice in [
      'downloading https://example.test/model to /private/model',
      'model: 1 of 0 MB (1%), 1.0 MB/s',
      'model: 2 of 1 MB (101%), 1.0 MB/s',
      'model: 50 of 100 MB (50%), NaN MB/s',
    ]) {
      expect(DownloadProgress.parse(notice), isNull);
    }
  });

  test('limits update frequency but shows each file and its completion', () {
    final throttle = DownloadProgressThrottle();
    expect(throttle.shouldShow('model', 1, 100, Duration.zero), isTrue);
    expect(
      throttle.shouldShow('model', 2, 100, const Duration(milliseconds: 100)),
      isFalse,
    );
    expect(
      throttle.shouldShow('model', 30, 100, const Duration(milliseconds: 250)),
      isTrue,
    );
    expect(
      throttle.shouldShow('model', 100, 100, const Duration(milliseconds: 260)),
      isTrue,
    );
    expect(
      throttle.shouldShow('codec', 1, 10, const Duration(milliseconds: 270)),
      isTrue,
    );
    expect(
      throttle.shouldShow('codec', 11, 10, const Duration(milliseconds: 300)),
      isFalse,
    );
  });
}
