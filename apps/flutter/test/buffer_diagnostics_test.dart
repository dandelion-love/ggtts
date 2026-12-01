import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/buffer_diagnostics.dart';
import 'package:ggtts_app/queue_monitor.dart';

void main() {
  test('decodes coherent frame totals and identifies saturation', () {
    final sample = BufferDiagnostics.tryParse([3, 2, 500, 200, 4])!;
    expect(
      [
        sample.entries,
        sample.releases,
        sample.gatedFrames,
        sample.missingFrames,
      ],
      [3, 2, 500, 200],
    );
    expect(sample.label, contains('at least 500 gated-silence frames'));
    expect(sample.label, contains('Not hardware or audible underruns'));
    expect(BufferDiagnostics.tryParse([-1, 0, 0, 0, 0]), isNull);
    expect(BufferDiagnostics.tryParse([1, 2]), isNull);
    expect(BufferDiagnostics.tryParse([1, 2, 3, 4, 16]), isNull);
  });
  test('diagnostic reader failure is safely reported unavailable', () {
    expect(
      readBufferDiagnosticsSafely(() => throw StateError('unavailable')),
      isNull,
    );
    expect(readBufferDiagnosticsSafely(() => [1, 2, 3, 4, 0]), [1, 2, 3, 4, 0]);
  });
}
