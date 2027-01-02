import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/l10n/app_localizations.dart';
import 'package:ggtts_app/read_playback_notice.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  const channel = MethodChannel('ggtts/read_playback');
  final messenger =
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
  tearDown(() => messenger.setMockMethodCallHandler(channel, null));

  List<MethodCall> record() {
    final calls = <MethodCall>[];
    messenger.setMockMethodCallHandler(channel, (call) async {
      calls.add(call);
      return null;
    });
    return calls;
  }

  /// What Android sends for a press outside the reader.
  Future<void> press(String method) => messenger.handlePlatformMessage(
    channel.name,
    channel.codec.encodeMethodCall(MethodCall(method)),
    (_) {},
  );

  final english = lookupAppLocalizations(const Locale('en'));
  final hongKong = lookupAppLocalizations(
    const Locale.fromSubtags(
      languageCode: 'zh',
      scriptCode: 'Hant',
      countryCode: 'HK',
    ),
  );

  ReadPlaybackTurn begin(
    ReadPlaybackNotice notice,
    List<String> presses, {
    AppLocalizations? strings,
    String title = '',
    String name = '',
  }) => notice.begin(
    strings ?? english,
    title: title,
    onPlay: () => presses.add('${name}play'),
    onPause: () => presses.add('${name}pause'),
    onStop: () => presses.add('${name}stop'),
  );

  test('a read shows its phases and ends its service', () async {
    final calls = record();
    final notice = ReadPlaybackNotice(enabled: true);
    final turn = begin(notice, [], title: 'A book');
    turn.show(ReadPhase.playing);
    turn.show(ReadPhase.paused);
    turn.end();
    turn.end();
    turn.show(ReadPhase.playing);
    await pumpEventQueue();
    expect(calls.map((c) => c.method), ['start', 'phase', 'phase', 'stop']);
    expect(calls.first.arguments, {
      'title': 'A book',
      'text': 'Getting ready…',
      'phase': 'preparing',
      'pausable': true,
      'channel': 'Reading aloud',
      'pause': 'Pause',
      'resume': 'Resume',
      'stop': 'Stop',
    });
    expect(calls[2].arguments, {
      'text': 'Paused',
      'phase': 'paused',
      'pausable': true,
    });
  });

  test('the notice is in Hong Kong Chinese, and a text has no title', () async {
    final calls = record();
    begin(ReadPlaybackNotice(enabled: true), [], strings: hongKong).end();
    await pumpEventQueue();
    final start = (calls.first.arguments as Map).cast<String, Object?>();
    expect(start['title'], '你的文字');
    expect(start['channel'], '朗讀');
    expect(start['stop'], '停止');
  });

  test('a press reaches the read that runs now, and no ended one', () async {
    final calls = record();
    final presses = <String>[];
    final notice = ReadPlaybackNotice(enabled: true);
    final first = begin(notice, presses, name: 'first ');
    await press('pause');
    await press('play');
    final second = begin(notice, presses, name: 'second ');
    await press('stop');
    first.end();
    await press('pause');
    second.end();
    await press('stop');
    await pumpEventQueue();
    expect(presses, [
      'first pause',
      'first play',
      'second stop',
      'second pause',
    ]);
    expect(calls.map((c) => c.method), [
      'start',
      'start',
      'stop',
    ], reason: 'the first read must not end the second one\'s service');
  });

  test('#1521: a reading that goes on keeps its service, and Stop between '
      'two chapters ends it', () async {
    final calls = record();
    final presses = <String>[];
    final notice = ReadPlaybackNotice(enabled: true);
    final first = begin(notice, presses, name: 'first ');
    first.show(ReadPhase.playing);
    first.handOver(onStop: () => presses.add('between'));
    await press('pause');
    await press('stop');
    final second = begin(notice, presses, name: 'second ');
    first.end();
    await press('stop');
    second.end();
    await pumpEventQueue();
    expect(presses, ['between', 'second stop']);
    expect(calls.map((c) => c.method), [
      'start',
      'phase',
      'phase',
      'start',
      'stop',
    ]);
    expect((calls[2].arguments as Map)['phase'], 'preparing');
  });

  test('#1528: a screen says when its sound has no service', () async {
    final calls = record();
    ReadPlaybackNotice(enabled: true)
      ..alone(true)
      ..alone(false);
    await pumpEventQueue();
    expect(calls.map((c) => (c.method, (c.arguments as Map)['on'])), [
      ('alone', true),
      ('alone', false),
    ]);
  });

  test('a refused service does not stop the read', () async {
    messenger.setMockMethodCallHandler(
      channel,
      (_) async => throw PlatformException(code: 'notification'),
    );
    final turn = begin(ReadPlaybackNotice(enabled: true), []);
    turn.show(ReadPhase.playing);
    turn.end();
    await pumpEventQueue();
  });

  testWidgets('a recording that stands still is noticed, a short gap is not', (
    tester,
  ) async {
    var at = Duration.zero;
    var stalls = 0;
    final watch = PlaybackStallWatch(
      position: () async => at,
      onStalled: () => stalls++,
    );
    watch.start();
    for (var i = 0; i < 20; i++) {
      at += const Duration(seconds: 2);
      await tester.pump(const Duration(seconds: 2));
    }
    await tester.pump(const Duration(seconds: 8));
    expect(stalls, 0, reason: 'eight seconds of silence pass');
    at += const Duration(seconds: 1);
    await tester.pump(const Duration(seconds: 2));
    await tester.pump(const Duration(seconds: 8));
    expect(stalls, 0, reason: 'the count starts again after it moved');
    await tester.pump(const Duration(seconds: 2));
    expect(stalls, 1);
    await tester.pump(const Duration(seconds: 60));
    expect(stalls, 1, reason: 'said once');
    watch.start();
    watch.stop();
    await tester.pump(const Duration(seconds: 60));
    expect(stalls, 1);
  });

  test('nothing is sent where the system needs no service', () async {
    final calls = record();
    final turn = begin(ReadPlaybackNotice(enabled: false), []);
    turn.show(ReadPhase.playing);
    turn.end();
    await pumpEventQueue();
    expect(calls, isEmpty);
  });
}
