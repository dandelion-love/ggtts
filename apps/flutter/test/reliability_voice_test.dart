import 'dart:io';
import 'dart:isolate';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/voice_reference_store.dart';
import 'package:material_ui/material_ui.dart';

const modelPath = '/proc/self/fd/17';
const codecPath = '/proc/self/fd/18';
const clonePath = 'synthetic/icl-v1.json';
const readerText = 'Read with the selected voice.';

void main() {
  testWidgets('Speak uses a prepared clone with the ready shared files', (
    tester,
  ) async {
    final root = (await tester.runAsync(Directory.systemTemp.createTemp))!;
    final events = ReceivePort();
    final observed = <String>[];
    events.listen((message) => observed.add(message as String));
    final resident = _residentFixture(events.sendPort);
    const channel = MethodChannel('ggtts/voice');
    final messenger =
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(channel, (call) async {
      expect(call.method, 'prepare');
      expect(call.arguments, {
        'path': 'synthetic.wav',
        'transcript': 'Reference text.',
      });
      return clonePath;
    });
    addTearDown(() => messenger.setMockMethodCallHandler(channel, null));

    try {
      await tester.pumpWidget(
        MaterialApp(
          home: ReadPage(
            collapseModelWhenReady: false,
            loadSettings: () async => {},
            openVoiceStore: () async => _VoiceLibrary(root),
            readDirectory: () async => root,
            sharedDocumentOverride: (document, offline) async {
              expect(offline, isTrue);
              return {
                ...document,
                'load': {
                  ...(document['load'] as Map),
                  'engine': 'qwen3-tts',
                  'model': modelPath,
                  'codec': codecPath,
                },
              };
            },
            createPrepareCancellation: _TestCancellation.new,
            residentEntry: resident,
            controlEntry: _playbackFixture,
          ),
        ),
      );
      await _waitFor(
        tester,
        () => find.text('Model ready.').evaluate().isNotEmpty,
      );
      final voiceMenu = find.byKey(const Key('voice'));
      await _tap(tester, voiceMenu);
      await _tap(tester, find.text('Add or manage voices…').last);
      await _tap(tester, find.text('Use'));
      expect(find.text('Local voice'), findsOneWidget);

      await tester.enterText(find.byKey(const Key('text')), readerText);
      await _tap(tester, find.widgetWithText(FilledButton, 'Speak'));
      await _waitFor(
        tester,
        () =>
            find.text('Ready to save').evaluate().isNotEmpty ||
            find.text('Read failed.').evaluate().isNotEmpty,
      );
      expect(
        observed,
        ['ready', 'speak: completed'],
        reason:
            'Speak must read with the clone while the shared files are open.',
      );
      expect(find.text('Ready to save'), findsOneWidget);
    } finally {
      await tester.pumpWidget(const SizedBox.shrink());
      await _waitFor(
        tester,
        () => observed.isEmpty || observed.contains('closed'),
      );
      events.close();
      await tester.runAsync(() => root.delete(recursive: true));
    }
  });
}

class _VoiceLibrary extends VoiceStore {
  _VoiceLibrary(super.root);

  @override
  Future<List<VoiceReference>> list() async => const [
    VoiceReference(
      'Local voice',
      'Reference text.',
      VoiceSample('synthetic.wav', Duration(seconds: 5)),
    ),
  ];
}

class _TestCancellation implements PrepareCancellation {
  @override
  int get token => 1;

  @override
  void signal() {}

  @override
  void close() {}
}

Future<void> _tap(WidgetTester tester, Finder finder) async {
  await tester.ensureVisible(finder);
  await tester.tap(finder);
  await tester.pumpAndSettle();
}

Future<void> _waitFor(WidgetTester tester, bool Function() predicate) async {
  for (var i = 0; i < 100; i++) {
    await tester.pump(const Duration(milliseconds: 20));
    if (predicate()) return;
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 10)),
    );
  }
  fail('Reader did not reach the expected state.');
}

void Function(SendPort) _residentFixture(SendPort events) {
  return (ready) {
    final port = ReceivePort();
    ready.send(port.sendPort);
    var sharedFilesOpen = false;
    port.listen((dynamic raw) {
      final request = raw as Map;
      final reply = request['port'] as SendPort;
      switch (request['op']) {
        case 'prepare':
          final load = (request['document'] as Map)['load'] as Map;
          sharedFilesOpen =
              load['model'] == modelPath && load['codec'] == codecPath;
          if (!sharedFilesOpen) {
            reply.send({
              'error': 'Preparation did not receive the shared files.',
            });
            return;
          }
          events.send('ready');
          reply.send({
            'result': {
              'schema': <String, Object?>{},
              'capabilities': {'cancellable': true},
            },
          });
        case 'invalidate':
          // The client releases its held descriptor lease after this reply.
          sharedFilesOpen = false;
          events.send('invalidated shared files');
          reply.send({'invalidated': true});
        case 'render':
          final load = (request['load'] as Map)['load'] as Map;
          final String? error;
          if (!sharedFilesOpen) {
            error = 'shared files were released before Speak';
          } else if (load['voice'] != clonePath ||
              load['model'] != modelPath ||
              load['codec'] != codecPath ||
              request['text'] != readerText) {
            error = 'Speak did not receive the selected clone, files and text';
          } else {
            error = null;
          }
          events.send('speak: ${error ?? 'completed'}');
          reply.send(
            error == null
                ? {'done': true, 'token': 'synthetic-read'}
                : {'error': error},
          );
        case 'close':
          final ack = ReceivePort();
          reply.send({'closed': true, 'ack': ack.sendPort});
          ack.listen((_) {
            events.send('closed');
            ack.close();
            port.close();
          });
      }
    });
  };
}

void _playbackFixture(SendPort ready) {
  final port = ReceivePort();
  ready.send({'port': port.sendPort, 'audio': 1, 'token': 1});
  port.listen((dynamic raw) {
    final request = raw as Map;
    (request['reply'] as SendPort).send(null);
    if (request['op'] == 'close') port.close();
  });
}
