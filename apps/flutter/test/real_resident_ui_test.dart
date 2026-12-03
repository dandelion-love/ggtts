import 'dart:convert';
import 'dart:io';
import 'dart:isolate';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/settings_store.dart';
import 'package:ggtts_app/shared_engine_session.dart';

import 'real_shared_engine_session_test.dart' show SilentReadPlayback;
import 'shared_engine_session_test.dart' show CountingApi;

class VoiceGuardApi extends CountingApi {
  VoiceGuardApi() : super(GgttsModelApi(Ggtts(openGgtts())));
  @override
  int load(
    Map<String, Object?> doc,
    void Function(String) notice,
    int? token, {
    required bool withProgress,
  }) {
    final speaker = (doc['load'] as Map)['speaker'];
    if (loads >= 2 || (loads == 1 && (speaker is! String || speaker.isEmpty))) {
      throw StateError('unexpected model reload');
    }
    debugPrint('resident-ui-smoke: model load ${loads + 1}');
    return super.load(doc, notice, token, withProgress: withProgress);
  }

  // Advertise a synthetic frame capability to exercise UI-to-resident routing
  // against older real native builds; native frame semantics are not tested here.
  @override
  Map<String, Object?> schema() {
    final value = super.schema();
    final properties = value['properties'] as Map;
    final render = properties['render'] as Map;
    (render['properties'] as Map)['stream_unit'] = <String, Object?>{};
    return value;
  }

  @override
  Map<String, Object?> capabilities(int handle) => {
    ...super.capabilities(handle),
    'stream_units': ['chunk', 'frame'],
  };

  @override
  void render(
    int handle,
    String text,
    Map<String, Object?> options,
    bool Function(Pcm) onPiece,
    int? token,
  ) {
    final expectedLoads = renders < 2 ? 1 : 2;
    if (loads != expectedLoads) {
      throw StateError('wrong model load count for voice');
    }
    final render = Map<String, Object?>.from(options['render'] as Map);
    final expectedUnit = renders == 0 ? 'frame' : 'chunk';
    if (render['stream_unit'] != expectedUnit) {
      throw StateError(
        'wrong resident render document: expected $expectedUnit',
      );
    }
    // The isolated native binary predates frame streaming. The routing check
    // above is real; strip the synthetic key before calling this older engine.
    render.remove('stream_unit');
    super.render(handle, text, {...options, 'render': render}, onPiece, token);
  }
}

void _silentResident(SendPort startup) => residentEngineWorker(
  startup,
  makeApi: VoiceGuardApi.new,
  attachAudio: (_) => SilentReadPlayback(),
);

void _silentControl(SendPort startup) {
  final cancellation = CancellationApi(openGgtts());
  final token = cancellation.create();
  final commands = ReceivePort();
  startup.send({'port': commands.sendPort, 'audio': 0, 'token': token});
  commands.listen((dynamic raw) {
    final command = raw as Map;
    final reply = command['reply'] as SendPort;
    if (command['op'] == 'stop') cancellation.signal(token);
    if (command['op'] == 'close') {
      cancellation.free(token);
      reply.send(null);
      commands.close();
      return;
    }
    reply.send(null);
  });
}

void main() {
  final env = Platform.environment;
  final enabled =
      env['GGTTS_REAL_SESSION'] == '1' &&
      env['GGTTS_LIB'] != null &&
      env['GGTTS_CACHE_DIR'] != null;
  testWidgets(
    'offline UI prepare and two reads share one real model load',
    (tester) async {
      final directory = Directory.systemTemp.createTempSync(
        'ggtts-resident-ui-',
      );
      File('${directory.path}/options.json').writeAsStringSync(
        jsonEncode({
          'load': {
            'cache_dir': env['GGTTS_CACHE_DIR'],
            'threads': 2,
            'max_frames': 120,
          },
        }),
      );
      Future<void> waitText(String value) async {
        final deadline = Stopwatch()..start();
        while (deadline.elapsed < const Duration(seconds: 60)) {
          await tester.pump();
          if (find.text(value).evaluate().isNotEmpty) return;
          final errors = find.byKey(const Key('error'));
          if (errors.evaluate().isNotEmpty) {
            fail(
              'Reader error while waiting for $value: ${tester.widget<Text>(errors).data}',
            );
          }
          await tester.runAsync(
            () => Future<void>.delayed(const Duration(milliseconds: 100)),
          );
        }
        fail('Timed out waiting for $value');
      }

      Future<void> waitDiscardEnabled() async {
        final deadline = Stopwatch()..start();
        while (deadline.elapsed < const Duration(seconds: 60)) {
          final button = find.widgetWithText(TextButton, 'Discard read');
          if (button.evaluate().isNotEmpty &&
              tester.widget<TextButton>(button).onPressed != null) {
            return;
          }
          await tester.runAsync(
            () => Future<void>.delayed(const Duration(milliseconds: 100)),
          );
          await tester.pump();
        }
        fail('Discard read did not become enabled');
      }

      Future<void> waitSpeakEnabled() async {
        final deadline = Stopwatch()..start();
        while (deadline.elapsed < const Duration(seconds: 30)) {
          final target = find.widgetWithText(FilledButton, 'Speak');
          if (target.evaluate().isNotEmpty &&
              tester.widget<FilledButton>(target).onPressed != null)
            return;
          await tester.runAsync(
            () => Future<void>.delayed(const Duration(milliseconds: 100)),
          );
          await tester.pump();
        }
        fail('Speak did not become enabled');
      }

      Future<void> tap(String value) async {
        if (value == 'Speak') await waitSpeakEnabled();
        final target = find.text(value);
        await tester.ensureVisible(target);
        await tester.tap(target);
        await tester.pump();
      }

      try {
        final prepareClock = Stopwatch()..start();
        await tester.pumpWidget(
          MaterialApp(
            home: ReadPage(
              openSettingsStore: () async =>
                  SettingsStore(File('${directory.path}/options.json')),
              residentEntry: _silentResident,
              controlEntry: _silentControl,
              readDirectory: () async => directory,
              loadSettings: () async => {
                'load': {
                  'cache_dir': env['GGTTS_CACHE_DIR'],
                  'threads': 2,
                  'max_frames': 120,
                },
              },
            ),
          ),
        );
        await tester.ensureVisible(find.byKey(const Key('text')));
        await tester.enterText(find.byKey(const Key('text')), '你好。');
        await waitText('Model ready.');
        debugPrint(
          'resident-ui-smoke: offline prepare_ms=${prepareClock.elapsedMilliseconds}',
        );
        await tester.ensureVisible(find.byKey(const Key('advanced_controls')));
        await tester.tap(find.byKey(const Key('advanced_controls')));
        await tester.pumpAndSettle();
        for (var i = 0; i < 2; i++) {
          await waitSpeakEnabled();
          final selector = find.byKey(const Key('stream_unit'));
          await tester.ensureVisible(selector);
          await tester.tap(selector);
          await tester.pumpAndSettle();
          await tester.tap(
            find.text(i == 0 ? 'First chunk by frame' : 'Complete chunks').last,
          );
          await tester.pumpAndSettle();
          await waitSpeakEnabled();
          final readClock = Stopwatch()..start();
          await tap('Speak');
          await waitText('Ready to save');
          debugPrint(
            'resident-ui-smoke: read=${i + 1} elapsed_ms=${readClock.elapsedMilliseconds} includes silent fake playback drain',
          );
          await waitDiscardEnabled();
          await tap('Discard read');
          await waitText('Read discarded.');
        }
        await waitSpeakEnabled();
        await tap('Model default');
        await tester.pumpAndSettle();
        final namedVoice = tester
            .widgetList<DropdownMenuItem<String>>(
              find.byType(DropdownMenuItem<String>),
            )
            .map((item) => item.value)
            .whereType<String>()
            .firstWhere((value) => value.isNotEmpty);
        await tester.tap(find.text(namedVoice).last);
        await tester.pump();
        await tap('Speak');
        await waitText('Ready to save');
        await waitDiscardEnabled();
        await tap('Discard read');
        await waitText('Read discarded.');
      } finally {
        // Dispose requests Stop and asynchronous close. The test cannot await
        // the widget's close acknowledgement, so retain its temporary files
        // rather than racing deletion or masking a primary failure.
        await tester.pumpWidget(const SizedBox());
        debugPrint('Resident test retained temporary read files');
      }
    },
    timeout: const Timeout(Duration(minutes: 5)),
    skip: !enabled,
  );
}
