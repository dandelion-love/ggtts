import 'dart:convert';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/android_shared_model_storage.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/read_options.dart';
import 'package:ggtts_app/system_engine.dart';

PublishedModelFile _pin(String role) => PublishedModelFile(
  role: role,
  filename: '$role.gguf',
  url: Uri.parse('https://example.invalid/$role.gguf'),
  sizeBytes: 1,
  sha256: '0' * 64,
  licence: 'test',
);

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('the published voice names shared-folder documents, never descriptor '
      'paths, and drops offline settings', () {
    final document = <String, Object?>{
      'load': {
        'engine': 'auto',
        'model': 'hk-cantonese',
        'speaker': 'hk_voice_343',
        'offline': true,
        'threads': 4,
      },
      'render': {'scheduler': 'auto'},
      'output': {'stream': 'levelled'},
    };
    final files = [
      SharedModelDocument(
        role: 'model',
        uri: Uri.parse('content://tree/document/talker'),
        pin: _pin('talker'),
      ),
      SharedModelDocument(
        role: 'codec',
        uri: Uri.parse('content://tree/document/codec'),
        pin: _pin('codec'),
      ),
    ];
    final voice = systemEngineVoice(
      document,
      engine: 'qwen3-tts',
      files: files,
    );
    final load = voice['load'] as Map;
    expect(load['engine'], 'qwen3-tts');
    expect(load['model'], 'content://tree/document/talker');
    expect(load['codec'], 'content://tree/document/codec');
    expect(load['speaker'], 'hk_voice_343');
    expect(load['threads'], 4);
    expect(load.containsKey('offline'), isFalse);
    expect(voice['render'], {'scheduler': 'auto'});
    expect(voice.containsKey('output'), isFalse);
    expect(jsonEncode(voice), isNot(contains('/proc/')));
    expect((document['load'] as Map)['offline'], isTrue, reason: 'input kept');
  });

  test('the reading language never reaches the voice prepared for Android', () {
    // #1391: the voice is the load document's, which has none of a read's.
    final voice = systemEngineVoice(
      composeLoadDocument({
        'load': {'language': 'en'},
        'render': {'read_language': 'cmn', 'scheduler': 'auto'},
      }, null),
      engine: 'qwen3-tts',
      files: const [],
      scheduler: 'batched',
    );
    // The load document has no scheduler (#1563): it goes with the voice.
    expect(voice['render'], {'scheduler': 'batched'});
    expect(voice['load'], containsPair('language', 'en'));
    expect(jsonEncode(voice), isNot(contains('read_language')));
  });

  test('a descriptor path in the input is dropped, not published', () {
    final voice = systemEngineVoice(
      {
        'load': {'voice': '/proc/self/fd/9', 'model': 'x'},
      },
      engine: 'qwen3-tts',
      files: [
        SharedModelDocument(
          role: 'model',
          uri: Uri.parse('content://t/m'),
          pin: _pin('talker'),
        ),
      ],
    );
    expect((voice['load'] as Map).containsKey('voice'), isFalse);
  });

  test('the read gate answers the platform, and a missing platform side '
      'never blocks a read', () async {
    const channel = MethodChannel('ggtts/system_engine');
    final calls = <String>[];
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(channel, (call) async {
          calls.add(call.method);
          if (call.method == 'readStarted') return false;
          if (call.method == 'publishVoice') {
            final doc = jsonDecode(call.arguments['document'] as String);
            expect(doc['load']['model'], 'content://t/m');
            return true;
          }
          return null;
        });
    final engine = SystemEngine(channel: channel, android: true);
    expect(await engine.readStarted(), isFalse);
    await engine.readEnded();
    await engine.publishVoice({
      'load': {'engine': 'qwen3-tts', 'model': 'content://t/m'},
    });
    expect(calls, ['readStarted', 'readEnded', 'publishVoice']);
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(channel, null);
    expect(await engine.readStarted(), isTrue);
    expect(await SystemEngine(android: false).readStarted(), isTrue);
  });
  test('a staged voice is handed over only when the load commits it, once; '
      'a failed or stopped load discards it', () async {
    final published = <Object?>[];
    final engine = _RecordingEngine(published);
    final handoff = SystemVoiceHandoff();
    final voice = <String, Object?>{
      'load': {'engine': 'qwen3-tts', 'model': 'content://t/m'},
    };
    // A load that fails or is stopped: the next load starts with discard().
    handoff.stage(voice);
    handoff.discard();
    handoff.commit(engine);
    await Future<void>.delayed(Duration.zero);
    expect(published, isEmpty);
    // A load that succeeds commits exactly once.
    handoff.stage(voice);
    handoff.commit(engine);
    handoff.commit(engine);
    await Future<void>.delayed(Duration.zero);
    expect(published, [voice]);
    expect(handoff.staged, isNull);
  });
}

class _RecordingEngine extends SystemEngine {
  _RecordingEngine(this.published) : super(android: false);
  final List<Object?> published;
  @override
  Future<void> publishVoice(Map<String, Object?> document) async =>
      published.add(document);
}
