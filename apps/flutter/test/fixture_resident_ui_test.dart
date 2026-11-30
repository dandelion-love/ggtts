import 'dart:io';
import 'dart:isolate';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/shared_engine_session.dart';

import 'real_shared_engine_session_test.dart' show SilentReadPlayback;

class DelayedFixtureApi extends GgttsModelApi {
  DelayedFixtureApi() : super(Ggtts(openGgtts()));
  int renders = 0;
  @override
  Map<String, Object?> capabilities(int handle) => {
    ...super.capabilities(handle),
    'cancellable': true,
  };
  @override
  void render(
    int handle,
    String text,
    Map<String, Object?> options,
    bool Function(Pcm) onPiece,
    int? token,
  ) {
    final first = renders++ == 0;
    if (first) sleep(const Duration(seconds: 1));
    super.render(handle, text, options, onPiece, token);
    if (first) throw StateError('blocked render ignored cancellation');
  }
}

void _fixtureResident(SendPort startup) => residentEngineWorker(
  startup,
  makeApi: DelayedFixtureApi.new,
  attachAudio: (_) => SilentReadPlayback(),
);

void _fixtureControl(SendPort startup) {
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
      Platform.environment['GGTTS_SESSION_FIXTURE'] == '1' &&
      Platform.environment['GGTTS_LIB'] != null;
  testWidgets('resident UI stops a blocked load and retries', (tester) async {
    Future<void> waitText(String value) async {
      for (var i = 0; i < 200; i++) {
        await tester.pump();
        if (find.text(value).evaluate().isNotEmpty) return;
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 20)),
        );
      }
      fail('Timed out waiting for $value');
    }

    await tester.pumpWidget(
      MaterialApp(
        home: ReadPage(
          residentEntry: _fixtureResident,
          controlEntry: _fixtureControl,
          loadSettings: () async => {},
        ),
      ),
    );
    await tester.tap(find.text('Prepare model'));
    await waitText('Downloading: 1 of 2 MB (50%), 1.0 MB/s');
    await tester.tap(find.text('Stop preparation'));
    await waitText('Model preparation stopped.');
    expect(find.text('Model ready.'), findsNothing);
    await tester.tap(find.text('Prepare model'));
    await waitText('Model ready.');
    await tester.pumpWidget(const SizedBox());
  }, skip: !enabled);

  testWidgets('resident UI stops before native render and retries', (tester) async {
    final directory = Directory.systemTemp.createTempSync('ggtts-fixture-ui-');
    Future<void> waitText(String value) async {
      for (var i = 0; i < 500; i++) {
        await tester.pump();
        if (find.text(value).evaluate().isNotEmpty) return;
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 20)),
        );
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
      await tester.pumpWidget(
        MaterialApp(
          home: ReadPage(
            residentEntry: _fixtureResident,
            controlEntry: _fixtureControl,
            readDirectory: () async => directory,
            loadSettings: () async => {},
          ),
        ),
      );
      await tap('Allow downloads if needed');
      await tap('Prepare model');
      await waitText('Model ready.');
      await tap('Speak');
      await waitText('Generating first audio…');
      await tap('Stop');
      await waitText('Read stopped.');
      await tap('Speak');
      await waitText('Audio submitted. Save the read or discard it.');
      await tester.pumpWidget(const SizedBox());
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 100)),
      );
    } finally {
      directory.deleteSync(recursive: true);
    }
  }, skip: !enabled);
}
