import 'dart:async';
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/model_download_notice.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  const channel = MethodChannel('ggtts/model_download');
  void answer(Future<Object?> Function(MethodCall call)? handler) =>
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(channel, handler);
  tearDown(() => answer(null));

  List<MethodCall> record() {
    final calls = <MethodCall>[];
    answer((call) async {
      calls.add(call);
      return null;
    });
    return calls;
  }

  test(
    'a download starts the service, reports its bytes and stops it',
    () async {
      final calls = record();
      final got = await withModelDownloadNotice(
        const ModelDownloadNotice(),
        'VoxCPM2 2B',
        (notify) async {
          notify(101000000, 1517531200);
          notify(1517531200, 1517531200);
          return 'installed';
        },
      );
      await pumpEventQueue();
      expect(got, 'installed');
      expect(calls.map((c) => c.method), [
        'start',
        'progress',
        'progress',
        'stop',
      ]);
      expect(calls.first.arguments, {'title': 'VoxCPM2 2B'});
      expect(calls[1].arguments, {'received': 101000000, 'total': 1517531200});
    },
  );

  test(
    'the notification category is named in the reader\'s language',
    () async {
      final calls = record();
      await withModelDownloadNotice(
        const ModelDownloadNotice(),
        '下載模型',
        (_) async => null,
        channel: '模型下載',
      );
      expect(calls.first.arguments, {'title': '下載模型', 'channel': '模型下載'});
    },
  );

  test('a failed or cancelled download still stops the service', () async {
    final calls = record();
    await expectLater(
      withModelDownloadNotice(
        const ModelDownloadNotice(),
        'VoxCPM2 2B',
        (_) async =>
            throw const HttpException('Connection closed while receiving data'),
      ),
      throwsA(isA<HttpException>()),
    );
    expect(calls.map((c) => c.method), ['start', 'stop']);
  });

  test('without the platform service, or with it refusing, the download '
      'still runs', () async {
    // No handler: MissingPluginException, as off Android.
    expect(
      await withModelDownloadNotice(const ModelDownloadNotice(), 'x', (
        notify,
      ) async {
        notify(1, 2);
        return 7;
      }),
      7,
    );
    answer((call) async => throw PlatformException(code: 'unavailable'));
    expect(
      await withModelDownloadNotice(const ModelDownloadNotice(), 'x', (
        notify,
      ) async {
        notify(1, 2);
        return 8;
      }),
      8,
    );
  });

  test('an export uses its own channel, with its words under the bar, and '
      'stops however it ends', () async {
    const exportChannel = MethodChannel('ggtts/book_export');
    final calls = <MethodCall>[];
    final downloads = record();
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(exportChannel, (call) async {
          calls.add(call);
          return null;
        });
    addTearDown(
      () => TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(exportChannel, null),
    );
    const notice = ModelDownloadNotice.bookExport;
    await expectLater(
      withModelDownloadNotice(
        notice,
        'The Outing',
        channel: 'Audiobook exports',
        (_) async {
          await notice.progress(1, 3, text: '1 of 3 chapters ready');
          throw StateError('stopped');
        },
      ),
      throwsStateError,
    );
    expect(calls.map((c) => c.method), ['start', 'progress', 'stop']);
    expect(calls.first.arguments, {
      'title': 'The Outing',
      'channel': 'Audiobook exports',
    });
    expect(calls[1].arguments, {
      'received': 1,
      'total': 3,
      'text': '1 of 3 chapters ready',
    });
    expect(downloads, isEmpty, reason: 'the download notice is untouched');
  });

  test('Android ending an export at its daily limit reaches the export, only '
      'while it runs', () async {
    const exportChannel = MethodChannel('ggtts/book_export');
    final messenger =
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(exportChannel, (call) async => null);
    addTearDown(() => messenger.setMockMethodCallHandler(exportChannel, null));
    Future<void> platformSays(String method) => messenger.handlePlatformMessage(
      exportChannel.name,
      exportChannel.codec.encodeMethodCall(MethodCall(method)),
      (_) {},
    );
    const notice = ModelDownloadNotice.bookExport;
    var timeouts = 0;
    final release = Completer<void>();
    final run = withModelDownloadNotice(
      notice,
      'The Outing',
      onTimeout: () {
        timeouts++;
        release.complete();
      },
      (_) => release.future,
    );
    await pumpEventQueue();
    await platformSays('timeout');
    await run;
    expect(timeouts, 1);
    // After the export, a late timeout reaches nothing.
    await platformSays('timeout');
    expect(timeouts, 1);
  });

  test('the paused words travel with the progress', () async {
    const exportChannel = MethodChannel('ggtts/book_export');
    final calls = <MethodCall>[];
    final messenger =
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(exportChannel, (call) async {
      calls.add(call);
      return null;
    });
    addTearDown(() => messenger.setMockMethodCallHandler(exportChannel, null));
    await ModelDownloadNotice.bookExport.progress(
      2,
      5,
      text: '2 of 5 chapters ready',
      paused: 'Paused (2 of 5)',
    );
    expect(calls.single.arguments, {
      'received': 2,
      'total': 5,
      'text': '2 of 5 chapters ready',
      'paused': 'Paused (2 of 5)',
    });
  });
}
