// Isolated Fold5 provider probe: run only with GGTTS_UI_FLOWS=1 and a
// persisted grant for Documents/ggtts-uiflows. Seed the 919 file with a copy
// of the old pinned decoder, the 920 file with wrong bytes, and the manual file
// with any bytes. The probe deletes only the verified 919 copy. Verify both
// controls remain and remove those test-created controls after the run.
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  testWidgets('isolated retired decoder deletion protects manual files', (
    tester,
  ) async {
    const channel = MethodChannel('ggtts/shared_model_storage');
    const tree =
        'content://com.android.externalstorage.documents/tree/primary%3ADocuments%2Fggtts-uiflows';
    String uri(String name) =>
        '$tree/document/${Uri.encodeComponent('primary:Documents/ggtts-uiflows/$name')}';
    final manual = uri('manual-919-test.tflite');
    await expectLater(
      channel.invokeMethod<bool>('deleteRetiredDecoder', {
        'tree': tree,
        'uri': manual,
      }),
      throwsA(isA<PlatformException>()),
    );
    final wrong = uri(
      'ggtts-ad3573703b39-00000000-0000-4000-8000-000000000920-qwen-codec-12hz-litert-w64-192-fp16-gpufix1.tflite',
    );
    await expectLater(
      channel.invokeMethod<bool>('deleteRetiredDecoder', {
        'tree': tree,
        'uri': wrong,
      }),
      throwsA(isA<PlatformException>()),
    );
    final retired = uri(
      'ggtts-ad3573703b39-00000000-0000-4000-8000-000000000919-qwen-codec-12hz-litert-w64-192-fp16-gpufix1.tflite',
    );
    expect(
      await channel.invokeMethod<bool>('deleteRetiredDecoder', {
        'tree': tree,
        'uri': retired,
      }),
      isTrue,
    );
  });
}
