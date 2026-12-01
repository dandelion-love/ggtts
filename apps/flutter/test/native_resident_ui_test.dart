import 'dart:ffi';
import 'dart:io';
import 'dart:isolate';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/shared_engine_session.dart';

import 'real_shared_engine_session_test.dart' show SilentReadPlayback;

typedef SetNative = Void Function(Int32);
typedef SetDart = void Function(int);
typedef GetNative = Int32 Function();
typedef GetDart = int Function();

// ABI 6 has no progress load: use its ordinary load so this test can reach
// the real blocking cancellable render without modifying the native fixture.
class Abi6TestApi extends GgttsModelApi {
  Abi6TestApi() : super(Ggtts(openGgtts()));
  @override
  int load(
    Map<String, Object?> document,
    void Function(String) notice,
    int? token, {
    required bool withProgress,
  }) => engine.load(document);
}

void _resident(SendPort startup) => residentEngineWorker(
  startup,
  makeApi: Abi6TestApi.new,
  attachAudio: (_) => SilentReadPlayback(),
);
void _control(SendPort startup) {
  final api = CancellationApi(openGgtts());
  final token = api.create();
  final commands = ReceivePort();
  startup.send({'port': commands.sendPort, 'audio': 0, 'token': token});
  commands.listen((dynamic raw) {
    final command = raw as Map;
    final reply = command['reply'] as SendPort;
    if (command['op'] == 'stop') api.signal(token);
    if (command['op'] == 'close') {
      api.free(token);
      reply.send(null);
      commands.close();
      return;
    }
    reply.send(null);
  });
}

void main() {
  final enabled =
      Platform.environment['GGTTS_RESIDENT_NATIVE'] == '1' &&
      Platform.environment['GGTTS_LIB'] != null;
  testWidgets(
    'resident UI stops in-flight native render and retries',
    (tester) async {
      final native = DynamicLibrary.open(Platform.environment['GGTTS_LIB']!);
      final mode = native.lookupFunction<SetNative, SetDart>('fake_mode');
      final stage = native.lookupFunction<GetNative, GetDart>('fake_stage');
      final directory = Directory.systemTemp.createTempSync(
        'ggtts-native-resident-',
      );
      Future<void> tick() async {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 20)),
        );
        await tester.pump();
      }

      Future<void> waitText(String value, {int attempts = 400}) async {
        for (var i = 0; i < attempts; i++) {
          await tester.pump();
          if (find.text(value).evaluate().isNotEmpty) return;
          await tick();
        }
        fail('Timed out waiting for $value');
      }

      Future<void> tap(String value) async {
        final target = find.text(value);
        await tester.ensureVisible(target);
        await tester.tap(target);
        await tester.pump();
      }

      try {
        mode(0);
        await tester.pumpWidget(
          MaterialApp(
            home: ReadPage(
              residentEntry: _resident,
              controlEntry: _control,
              readDirectory: () async => directory,
              loadSettings: () async => {},
            ),
          ),
        );
        await tap('Allow downloads if needed');
        await tap('Prepare model');
        await waitText('Model ready.');
        await tap('Speak');
        for (var i = 0; i < 250 && stage() != 1; i++) {
          await tick();
        }
        expect(
          stage(),
          1,
          reason: 'native render must be in flight before Stop',
        );
        await tap('Stop');
        await waitText('Read stopped.', attempts: 100);
        expect(directory.listSync(), isEmpty);
        mode(1);
        await tap('Speak');
        await waitText('Audio submitted. Save the read or discard it.');
        await tester.pumpWidget(const SizedBox());
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 100)),
        );
      } finally {
        // This isolated fixture allocates tokens sequentially from 1. Signal
        // each possible live token before unmount, even if an assertion fails.
        for (final token in [1, 2, 3]) {
          try {
            CancellationApi(openGgtts()).signal(token);
          } catch (_) {}
        }
        await tester.pumpWidget(const SizedBox());
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(seconds: 1)),
        );
        await tester.pump();
        directory.deleteSync(recursive: true);
      }
    },
    skip: !enabled,
    timeout: const Timeout(Duration(seconds: 40)),
  );
}
