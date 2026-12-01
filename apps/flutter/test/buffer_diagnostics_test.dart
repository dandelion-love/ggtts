import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/buffer_diagnostics.dart';
import 'package:ggtts_app/queue_monitor.dart';

void main() {
  test('decodes coherent counters and explains saturation', () {
    final sample = BufferDiagnostics.fromPacked(3 | (2 << 8) | (5 << 16));
    expect(
      [sample.gateEntries, sample.gateReleases, sample.shortfallCallbacks],
      [3, 2, 5],
    );
    expect(sample.label, contains('Not audible underruns'));
    expect(
      BufferDiagnostics.fromPacked(0xffffffff).label,
      contains('at least 65535'),
    );
    expect(() => BufferDiagnostics.fromPacked(-1), throwsArgumentError);
  });
  test('diagnostic reader failure is safely reported unavailable', () {
    expect(
      readBufferDiagnosticsSafely(() => throw StateError('unavailable')),
      isNull,
    );
    expect(readBufferDiagnosticsSafely(() => 42), 42);
  });
}
