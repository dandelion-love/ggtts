import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

/// The files the platform's audio player is given.
List<String> playedFiles() {
  final files = <String>[];
  final messenger =
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
  const calls = MethodChannel('xyz.luan/audioplayers');
  const global = MethodChannel('xyz.luan/audioplayers.global');
  final events = <String, MockStreamHandlerEventSink>{};
  messenger.setMockMethodCallHandler(global, (_) async => null);
  messenger.setMockStreamHandler(
    const EventChannel('xyz.luan/audioplayers.global/events'),
    MockStreamHandler.inline(onListen: (_, _) {}),
  );
  messenger.setMockMethodCallHandler(calls, (call) async {
    final id = (call.arguments as Map)['playerId'] as String;
    switch (call.method) {
      case 'create':
        messenger.setMockStreamHandler(
          EventChannel('xyz.luan/audioplayers/events/$id'),
          MockStreamHandler.inline(
            onListen: (_, sink) {
              events[id] = sink;
            },
          ),
        );
      case 'setSourceUrl':
        files.add((call.arguments as Map)['url'] as String);
        events[id]?.success({'event': 'audio.onPrepared', 'value': true});
    }
    return null;
  });
  addTearDown(() {
    messenger.setMockMethodCallHandler(calls, null);
    messenger.setMockMethodCallHandler(global, null);
  });
  return files;
}
