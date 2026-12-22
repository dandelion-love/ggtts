import 'dart:io';
import 'dart:math';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/pinned_voices.dart';

void main() {
  test(
    'a pinned voice keeps its seed, voice and story id across a restart',
    () async {
      final dir = Directory.systemTemp.createTempSync('ggtts-pins-');
      try {
        final file = File('${dir.path}/pinned_voices.json');
        const pin = PinnedVoice(
          name: 'Calm 343',
          model: 'qwen3-tts-1.7b',
          seed: 51,
          speaker: 'hk_voice_343',
        );
        await FilePinnedVoiceStore(file).save([pin]);
        final back = (await FilePinnedVoiceStore(file).list()).single;
        expect(back.toJson(), pin.toJson());
        expect(back.storyId, 'ggtts-binding');
        expect(File('${file.path}.tmp').existsSync(), isFalse);
      } finally {
        dir.deleteSync(recursive: true);
      }
    },
  );

  test('a record this version cannot use is skipped, not fatal', () async {
    final dir = Directory.systemTemp.createTempSync('ggtts-pins-');
    try {
      final file = File('${dir.path}/pinned_voices.json')
        ..writeAsStringSync(
          '{"voices":[{"name":"ok","model":"m","seed":3},'
          '{"name":"","model":"m","seed":4},{"name":"neg","model":"m","seed":-1},'
          '{"model":"m","seed":5},"junk"]}',
        );
      final pins = await FilePinnedVoiceStore(file).list();
      expect(pins.map((p) => p.name), ['ok']);
      file.writeAsStringSync('not json');
      expect(await FilePinnedVoiceStore(file).list(), isEmpty);
      expect(
        await FilePinnedVoiceStore(File('${dir.path}/absent.json')).list(),
        isEmpty,
      );
    } finally {
      dir.deleteSync(recursive: true);
    }
  });

  test('Roll never repeats the seed it replaces and stays in range', () {
    final random = Random(7);
    var seed = rollSeed(random);
    for (var i = 0; i < 1000; i++) {
      final next = rollSeed(random, current: seed);
      expect(next, isNot(seed));
      expect(next, inInclusiveRange(1, 999999));
      seed = next;
    }
  });

  test('a pin read back from the store equals the pin that was saved', () {
    const pin = PinnedVoice(name: 'a', model: 'm', seed: 1, speaker: 's');
    final back = PinnedVoice.fromJson(pin.toJson())!;
    expect(identical(back, pin), isFalse);
    expect(back, pin);
    expect(back.hashCode, pin.hashCode);
    expect(back.renamed('b'), isNot(pin));
  });

  test('pins are listed for their own model only', () {
    const a = PinnedVoice(name: 'a', model: 'm1', seed: 1);
    const b = PinnedVoice(name: 'b', model: 'm2', seed: 2);
    expect(pinnedFor([a, b], 'm1'), [a]);
    expect(pinnedFor([a, b], null), isEmpty);
  });
}
