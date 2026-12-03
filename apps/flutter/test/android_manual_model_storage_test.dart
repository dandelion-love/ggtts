import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/android_manual_model_storage.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  const channel = MethodChannel('test/manual-model');
  final messenger =
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
  const token = '11111111-1111-1111-1111-111111111111';
  tearDown(() => messenger.setMockMethodCallHandler(channel, null));

  test(
    'claims the selected document descriptors until explicitly released',
    () async {
      final calls = <String>[];
      messenger.setMockMethodCallHandler(channel, (call) async {
        calls.add(call.method);
        if (call.method == 'openManualLease') {
          expect((call.arguments as Map)['files'], [
            {'role': 'model', 'uri': 'content://provider/document/model'},
            {'role': 'codec', 'uri': 'content://other/document/codec'},
          ]);
          return {
            'token': token,
            'paths': {'model': '/proc/self/fd/7', 'codec': '/proc/self/fd/8'},
          };
        }
        return null;
      });
      final lease = await AndroidManualModelLease.open(
        channel: channel,
        files: {
          'model': Uri.parse('content://provider/document/model'),
          'codec': Uri.parse('content://other/document/codec'),
        },
      );
      expect(lease.paths['model'], '/proc/self/fd/7');
      expect(calls, ['openManualLease', 'claimManualLease']);
      await lease.release();
      await lease.release();
      expect(calls, [
        'openManualLease',
        'claimManualLease',
        'releaseManualLease',
      ]);
    },
  );

  test('rejects invalid descriptors and releases an unclaimed lease', () async {
    final calls = <String>[];
    messenger.setMockMethodCallHandler(channel, (call) async {
      calls.add(call.method);
      if (call.method == 'openManualLease') {
        return {
          'token': token,
          'paths': {'model': '/tmp/not-a-descriptor'},
        };
      }
      return null;
    });
    await expectLater(
      AndroidManualModelLease.open(
        channel: channel,
        files: {'model': Uri.parse('content://provider/document/model')},
      ),
      throwsFormatException,
    );
    expect(calls, ['openManualLease', 'releaseManualLease']);
    await expectLater(
      AndroidManualModelLease.open(
        channel: channel,
        files: {'model': Uri.parse('file:///tmp/model')},
      ),
      throwsArgumentError,
    );
  });
}
