import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/live_read_feeder.dart';
import 'package:ggtts_app/live_seek.dart';

const rate = 24000;
int seconds(num s) => (s * rate).round();

/// A feeder with [limit] samples ready, playing at [sample].
class FakeFeeder {
  int sample = 0, limit = 0;
  bool ended = false, refuse = false;
  final moves = <int>[];
  Completer<void>? hold;

  Future<LiveWhere?> where() async =>
      LiveWhere(sample: sample, limit: limit, ended: ended, rate: rate);

  Future<LiveMove?> move(int target) async {
    moves.add(target);
    await hold?.future;
    if (refuse) return null;
    sample = target.clamp(0, limit);
    return LiveMove(sample, 0, generationEnded: ended, generated: limit);
  }
}

Future<LiveSeek> started(FakeFeeder feeder) async {
  final seek = LiveSeek(where: feeder.where, move: feeder.move);
  await seek.poll();
  return seek;
}

Future<void> settle() => Future<void>.delayed(Duration.zero);

void main() {
  test(
    'AC1: back and forward move by 10 s, held to 0:00 and the ready end',
    () async {
      final feeder = FakeFeeder()
        ..sample = seconds(5)
        ..limit = seconds(12);
      final seek = await started(feeder);
      seek.forward();
      await settle();
      expect(feeder.moves, [
        seconds(12),
      ], reason: 'forward stops at the ready end');
      seek.back();
      await settle();
      seek.back();
      await settle();
      expect(feeder.moves.skip(1), [seconds(2), 0]);
      seek.back();
      await settle();
      expect(feeder.moves.last, 0);
      expect(seek.shown, 0);
    },
  );

  test('AC1: quick skips add up from where the last one lands', () async {
    final feeder = FakeFeeder()
      ..sample = seconds(1)
      ..limit = seconds(60);
    final seek = await started(feeder);
    feeder.hold = Completer<void>();
    seek.forward();
    seek.forward();
    seek.forward();
    expect(seek.shown, seconds(31), reason: 'the thumb shows the last target');
    feeder.hold!.complete();
    feeder.hold = null;
    await settle();
    await settle();
    expect(feeder.moves.first, seconds(11));
    expect(feeder.moves.last, seconds(31));
    expect(feeder.sample, seconds(31));
  });

  test(
    'AC1: a drag moves only the thumb, and makes one move on release',
    () async {
      final feeder = FakeFeeder()
        ..sample = seconds(2)
        ..limit = seconds(30);
      final seek = await started(feeder);
      for (var s = 3; s <= 20; s++) {
        seek.seeking(seconds(s));
      }
      expect(feeder.moves, isEmpty);
      expect(seek.shown, seconds(20));
      seek.seek(seconds(20));
      await settle();
      expect(feeder.moves, [seconds(20)]);
      expect(seek.movesMade, 1);
    },
  );

  test(
    'AC1: a release past the ready end lands where the feeder clamps it',
    () async {
      final feeder = FakeFeeder()
        ..sample = seconds(2)
        ..limit = seconds(8);
      final seek = await started(feeder);
      seek.seek(seconds(20));
      await settle();
      expect(seek.shown, seconds(8));
    },
  );

  test('AC1: a refused move returns the thumb to where playback is', () async {
    final feeder = FakeFeeder()
      ..sample = seconds(4)
      ..limit = seconds(30)
      ..refuse = true;
    final seek = await started(feeder);
    seek.seek(seconds(25));
    await settle();
    expect(seek.shown, seconds(4));
  });

  test(
    'a position asked for before a move cannot pull the thumb back',
    () async {
      final feeder = FakeFeeder()
        ..sample = seconds(1)
        ..limit = seconds(30);
      final seek = await started(feeder);
      final pending = Completer<LiveWhere?>();
      var asks = 0;
      final racing = LiveSeek(
        where: () => ++asks == 1 ? feeder.where() : pending.future,
        move: feeder.move,
      );
      await racing.poll();
      final inFlight = racing.poll();
      racing.seek(seconds(20));
      await settle();
      pending.complete(
        LiveWhere(
          sample: seconds(1),
          limit: seconds(30),
          ended: false,
          rate: rate,
        ),
      );
      await inFlight;
      expect(racing.shown, seconds(20));
      expect(seek.shown, seconds(1));
    },
  );

  test('AC2: the ready end grows with each piece, and the slider end is the '
      'planned length until generation ends', () async {
    final feeder = FakeFeeder()
      ..sample = 0
      ..limit = seconds(4);
    final seek = await started(feeder)
      ..plan(2, 10);
    expect(seek.readyEnd, seconds(4));
    expect(seek.end, seconds(20));
    feeder.limit = seconds(8);
    await seek.poll();
    seek.plan(4, 10);
    expect(seek.readyEnd, seconds(8));
    expect(seek.end, seconds(20));
    feeder
      ..limit = seconds(19)
      ..ended = true;
    await seek.poll();
    seek.plan(10, 10);
    expect(seek.readyEnd, seconds(19));
    expect(seek.end, seconds(19), reason: 'once ended, the end is the read');
  });

  test('AC2: with no plan, the slider ends at the ready end', () async {
    final feeder = FakeFeeder()..limit = seconds(6);
    final seek = await started(feeder)
      ..plan(3, null);
    expect(seek.end, seconds(6));
  });

  test('the feeder reply parses, and anything else is no position', () {
    expect(LiveWhere.fromReply({'refused': true}), isNull);
    final at = LiveWhere.fromReply({
      'sample': 5,
      'limit': 9,
      'ended': true,
      'rate': rate,
    })!;
    expect((at.sample, at.limit, at.ended, at.rate), (5, 9, true, rate));
  });
}
