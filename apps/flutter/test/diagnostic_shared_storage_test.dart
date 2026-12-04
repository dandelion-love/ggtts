import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/diagnostic_shared_storage.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  const channel = MethodChannel('test/storage-probe');
  final messenger =
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
  const token = '11111111-1111-1111-1111-111111111111';
  tearDown(() => messenger.setMockMethodCallHandler(channel, null));

  test(
    'probe creates, verifies, opens, releases and deletes only its document',
    () async {
      final calls = <String>[];
      messenger.setMockMethodCallHandler(channel, (call) async {
        calls.add(call.method);
        switch (call.method) {
          case 'begin':
            return token;
          case 'commit':
            return 'content://provider/document/probe';
          case 'openLease':
            return {
              'token': token,
              'paths': {'model': '/proc/self/fd/7'},
            };
          case 'deleteDiagnosticDocument':
            expect(
              (call.arguments as Map)['uri'],
              'content://provider/document/probe',
            );
            return null;
          default:
            return null;
        }
      });
      expect(
        await diagnosticSharedStorageProbe(
          chooseFolder: () async => Uri.parse('content://provider/tree/test'),
          channel: channel,
        ),
        isTrue,
      );
      expect(calls, [
        'begin',
        'write',
        'commit',
        'openLease',
        'claimLease',
        'releaseLease',
        'deleteDiagnosticDocument',
      ]);
    },
  );

  test('cancelled folder picker does not touch the provider', () async {
    messenger.setMockMethodCallHandler(
      channel,
      (_) async => fail('unexpected provider call'),
    );
    expect(
      await diagnosticSharedStorageProbe(
        chooseFolder: () async => null,
        channel: channel,
      ),
      isFalse,
    );
  });

  test('a failed lease still deletes the probe document', () async {
    final calls = <String>[];
    messenger.setMockMethodCallHandler(channel, (call) async {
      calls.add(call.method);
      switch (call.method) {
        case 'begin':
          return token;
        case 'commit':
          return 'content://provider/document/probe';
        case 'openLease':
          throw PlatformException(code: 'provider');
        default:
          return null;
      }
    });
    await expectLater(
      diagnosticSharedStorageProbe(
        chooseFolder: () async => Uri.parse('content://provider/tree/test'),
        channel: channel,
      ),
      throwsA(isA<PlatformException>()),
    );
    expect(calls.last, 'deleteDiagnosticDocument');
  });
}
