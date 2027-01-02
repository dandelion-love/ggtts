import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/replay.dart';
import 'package:ggtts_app/saved_reads.dart';

final pin = 'a' * 64;
final otherPin = 'b' * 64;

Map<String, Object?> options({
  String model = '/proc/self/fd/41',
  String speaker = 'hk_voice_343',
  Object? seed,
  bool offline = true,
  int prebuffer = 600,
  String? language,
  String? readLanguage,
}) => {
  'load_document': {
    'load': {
      'model': model,
      'codec': '/proc/self/fd/42',
      'speaker': speaker,
      'offline': offline,
      'engine': 'qwen3-tts',
      'language': ?language,
    },
  },
  'render_document': {
    'render': {'speed': 1.0, 'seed': ?seed, 'read_language': ?readLanguage},
  },
  'playback_prebuffer_ms': prebuffer,
};

const build = '1.1.0 e9620224';

Future<String?> key(
  String text,
  Map<String, Object?> o, [
  Map<String, String>? p,
  String? engineBuild = build,
]) => replayKey(
  text: text,
  options: o,
  engineBuild: engineBuild,
  pins: p ?? {'model': pin, 'codec': otherPin},
);

/// A stage as the render worker leaves it: pending.json, audio.flac and,
/// only for a whole read, the ready marker.
Future<String> stage(
  Directory root,
  String token,
  Map<String, Object?> options, {
  bool ready = true,
  DateTime? at,
}) async {
  final dir = Directory('${root.path}/.$token.tmp')
    ..createSync(recursive: true);
  File('${dir.path}/pending.json').writeAsStringSync(
    jsonEncode({'version': 1, 'id': token, 'text': 't', 'options': options}),
  );
  File('${dir.path}/audio.flac').writeAsBytesSync([0x66, 0x4c, 0x61, 0x43]);
  if (ready) {
    final marker = File('${dir.path}/ready')..writeAsStringSync('ready');
    if (at != null) marker.setLastModifiedSync(at);
  }
  return token;
}

String token(int n) => n.toRadixString(16).padLeft(32, '0');

void main() {
  test('replay preserves active book following and evidence requests', () {
    expect(
      mayReplayRead(
        renderAgain: false,
        observeEvidence: false,
        followsBook: false,
      ),
      isTrue,
    );
    expect(
      mayReplayRead(
        renderAgain: false,
        observeEvidence: false,
        followsBook: true,
      ),
      isFalse,
    );
    expect(
      mayReplayRead(
        renderAgain: false,
        observeEvidence: true,
        followsBook: false,
      ),
      isFalse,
    );
    expect(
      mayReplayRead(
        renderAgain: true,
        observeEvidence: false,
        followsBook: false,
      ),
      isFalse,
    );
  });

  group('replayKey', () {
    test('a key from a different engine build does not replay', () async {
      final root = Directory.systemTemp.createTempSync('replay_build');
      addTearDown(() => root.deleteSync(recursive: true));
      final library = SavedReads(root);
      final before = await key('text', options(), null, '1.1.0 e9620224');
      final after = await key('text', options(), null, '1.1.1 0123abcd');
      expect(before, isNotNull);
      expect(after, isNot(before));
      await stage(root, token(1), {replayKeyOption: before});
      expect((await findReplay(library, before!))?.token, token(1));
      expect(await findReplay(library, after!), isNull);
    });

    test('an unknown engine build gives no key, so the read renders', () async {
      expect(await key('text', options(), null, null), isNull);
      expect(await key('text', options(), null, '  '), isNull);
    });

    test('a key made before the build was keyed never matches', () async {
      final current = jsonDecode((await key('text', options()))!) as Map;
      expect(current['version'], 2);
      expect(current['engine_build'], build);
      final legacy = Map.of(current)
        ..['version'] = 1
        ..remove('engine_build');
      expect(jsonEncode(legacy), isNot(jsonEncode(current)));
    });

    test('adaptive planning changes the replay identity', () async {
      final normal = options();
      final adaptive = options()
        ..['planning_policy'] = {
          'kind': 'adaptive-v1',
          'opening_ceiling': 0,
          'wait_ms': 7000,
        };
      final other = options()
        ..['planning_policy'] = {
          'kind': 'adaptive-v1',
          'opening_ceiling': 0,
          'wait_ms': 5000,
        };
      expect(await key('text', adaptive), await key('text', adaptive));
      expect(await key('text', adaptive), isNot(await key('text', normal)));
      expect(await key('text', adaptive), isNot(await key('text', other)));
    });

    test('the same text and options give the same key', () async {
      expect(await key('一', options()), await key('一', options()));
    });

    test('a descriptor path is named by its pinned SHA-256', () async {
      final k = (await key('一', options()))!;
      expect(k, contains('sha256:$pin'));
      expect(k, isNot(contains('/proc/self/fd')));
      // The same files leased again under other descriptors replay.
      expect(
        await key('一', options(model: '/proc/self/fd/77')),
        await key('一', options()),
      );
    });

    test('another language renders anew', () async {
      final keys = [
        for (final language in [null, 'zh', 'yue', 'cmn'])
          await key('一', options(language: language)),
      ];
      expect(keys, everyElement(isNotNull));
      expect(keys.toSet(), hasLength(keys.length));
      expect(await key('一', options(language: 'yue')), keys[2]);
    });

    test("another language of the read's own renders anew", () async {
      final keys = [
        for (final language in [null, 'yue', 'cmn'])
          await key('一', options(readLanguage: language)),
      ];
      expect(keys, everyElement(isNotNull));
      expect(keys.toSet(), hasLength(keys.length));
    });

    test('another model file renders anew', () async {
      expect(
        await key('一', options(), {'model': otherPin, 'codec': otherPin}),
        isNot(await key('一', options())),
      );
    });

    test('a descriptor without a pin gives no key', () async {
      expect(await key('一', options(), {'codec': otherPin}), isNull);
      expect(await key('一', options(), const {}), isNull);
    });

    test('text, voice and render settings are in the key', () async {
      final base = await key('一', options());
      expect(await key('二', options()), isNot(base));
      expect(await key('一', options(speaker: 'hk_voice_777')), isNot(base));
      expect(await key('一', options(seed: 7)), isNot(base));
    });

    test('offline and playback-only options are not', () async {
      final base = await key('一', options());
      expect(await key('一', options(offline: false)), base);
      expect(await key('一', options(prebuffer: 2000)), base);
    });

    test('a local file is named by path, size and modification time', () async {
      final dir = Directory.systemTemp.createTempSync('replay_key');
      addTearDown(() => dir.deleteSync(recursive: true));
      final file = File('${dir.path}/model.gguf')..writeAsStringSync('one');
      file.setLastModifiedSync(DateTime.utc(2026, 1, 1));
      final o = options(model: file.path);
      final first = await key('一', o);
      expect(first, isNotNull);
      file.writeAsStringSync('another');
      file.setLastModifiedSync(DateTime.utc(2026, 1, 2));
      expect(await key('一', o), isNot(first));
      file.deleteSync();
      expect(await key('一', o), isNull);
    });
  });

  group('findReplay', () {
    late Directory root;
    late SavedReads library;
    setUp(() {
      root = Directory.systemTemp.createTempSync('replay_find');
      library = SavedReads(root);
    });
    tearDown(() => root.deleteSync(recursive: true));

    test('finds the newest whole read with the key', () async {
      await stage(root, token(1), {
        replayKeyOption: 'k',
      }, at: DateTime.utc(2026, 1, 1));
      await stage(root, token(2), {
        replayKeyOption: 'k',
      }, at: DateTime.utc(2026, 1, 3));
      await stage(root, token(3), {
        replayKeyOption: 'other',
      }, at: DateTime.utc(2026, 1, 4));
      final found = await findReplay(library, 'k');
      expect(found?.token, token(2));
      expect(found!.audioPath, endsWith('audio.flac'));
    });

    test('a saved match survives reopening the library', () async {
      final id = await stage(root, token(1), {replayKeyOption: 'k'});
      final saved = await library.publish(id);
      final reopened = SavedReads(root);
      expect((await findReplay(reopened, 'k'))?.audioPath, saved.audioPath);
      expect(await findReplay(reopened, 'different'), isNull);
      expect(await reopened.completedPending(), isEmpty);
    });

    test('completion order wins across pending and saved reads', () async {
      for (var i = 1; i <= 3; i++) {
        await stage(root, token(i), {
          replayKeyOption: 'k',
        }, at: DateTime.utc(2026, 1, i));
      }
      await library.publish(token(1));
      expect((await findReplay(library, 'k'))?.token, token(3));
      final newest = await library.publish(token(3));
      expect((await findReplay(library, 'k'))?.audioPath, newest.audioPath);
      await library.publish(token(2));
      expect((await findReplay(library, 'k'))?.audioPath, newest.audioPath);
    });

    test(
      'missing audio and invalid saved metadata cannot mask a valid match',
      () async {
        for (var i = 1; i <= 3; i++) {
          await stage(root, token(i), {
            replayKeyOption: 'k',
          }, at: DateTime.utc(2026, 1, i));
          await library.publish(token(i));
        }
        File('${root.path}/${token(3)}/audio.flac').deleteSync();
        File('${root.path}/${token(2)}/read.json').writeAsStringSync('broken');
        expect((await findReplay(library, 'k'))?.token, token(1));
        await library.delete(
          (await library.list()).firstWhere((r) => r.id == token(1)),
        );
        expect(await findReplay(library, 'k'), isNull);
      },
    );

    test('a tie keeps the pending take available to save', () async {
      final at = DateTime.utc(2026, 1, 2);
      await stage(root, token(1), {replayKeyOption: 'k'}, at: at);
      await library.publish(token(1));
      await stage(root, token(2), {replayKeyOption: 'k'}, at: at);
      final match = await findReplay(library, 'k');
      expect(match?.token, token(2));
      expect(match?.pending, isTrue);
    });

    test('a saved read without a valid ready marker is skipped', () async {
      await stage(root, token(1), {replayKeyOption: 'k'});
      await library.publish(token(1));
      File('${root.path}/${token(1)}/ready').writeAsStringSync('incomplete');
      expect(await findReplay(library, 'k'), isNull);
    });

    test('never a stage that did not finish', () async {
      await stage(root, token(1), {replayKeyOption: 'k'}, ready: false);
      expect(await findReplay(library, 'k'), isNull);
    });

    test('never a stage written before keys existed', () async {
      await stage(root, token(1), {});
      expect(await findReplay(library, 'k'), isNull);
    });
  });

  group('pruneCompleted', () {
    late Directory root;
    late SavedReads library;
    setUp(() {
      root = Directory.systemTemp.createTempSync('replay_prune');
      library = SavedReads(root);
    });
    tearDown(() => root.deleteSync(recursive: true));

    test('keeps the newest, the protected one and every saved read', () async {
      for (var i = 1; i <= 5; i++) {
        await stage(root, token(i), {}, at: DateTime.utc(2026, 1, i));
      }
      await stage(root, token(9), {}, ready: false);
      Directory('${root.path}/${token(8)}').createSync();
      final removed = await pruneCompleted(library, keep: 2, protect: token(1));
      expect(removed.toSet(), {token(2), token(3)});
      final left = (await library.completedPending())
          .map((r) => r.token)
          .toSet();
      expect(left, {token(1), token(4), token(5)});
      expect(Directory('${root.path}/.${token(9)}.tmp').existsSync(), isTrue);
      expect(Directory('${root.path}/${token(8)}').existsSync(), isTrue);
    });

    test('#1521 AC4: the open book keeps its chapters within its own limit, '
        'and the oldest go first', () async {
      for (var i = 1; i <= 6; i++) {
        await stage(root, token(i), {}, at: DateTime.utc(2026, 1, i));
      }
      final sizes = [
        for (final read in await library.completedPending())
          File(read.audioPath).lengthSync(),
      ];
      final one = sizes.reduce((a, b) => a > b ? a : b);
      expect(one, greaterThan(0));
      final book = {for (var i = 1; i <= 5; i++) token(i)};
      // Within the limit none of them goes, however few other reads are kept.
      expect(await pruneCompleted(library, keep: 1, book: book), isEmpty);
      // Room for three: the two oldest go.
      final removed = await pruneCompleted(
        library,
        keep: 1,
        book: book,
        bookLimit: one * 3,
      );
      expect(removed.toSet(), {token(1), token(2)});
      expect((await library.completedPending()).map((r) => r.token).toSet(), {
        token(3),
        token(4),
        token(5),
        token(6),
      });
    });
  });
}
