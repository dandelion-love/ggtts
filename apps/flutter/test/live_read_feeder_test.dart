import 'dart:async';
import 'dart:io';
import 'dart:isolate';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/flac.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/live_read_feeder.dart';
import 'package:ggtts_app/pcm_queue.dart';
import 'package:ggtts_app/playback_session.dart';

/// The read's audio: sample i of the stream, distinct enough to place.
double wave(int i) => ((i * 37) % 2001 - 1000) / 1100;

/// What the listener hears for stream sample i: quantized as the file is.
double heard(int i) => Float32List.fromList([
  (wave(i).clamp(-1.0, 1.0) * 32767).round() / 32767,
])[0];

Float32List piece(int from, int count) =>
    Float32List.fromList([for (var i = from; i < from + count; i++) wave(i)]);

/// An output with a bounded queue, a producer rule and a play head.
class FakeOutput implements LiveFeedOutput {
  FakeOutput({this.capacity = 1 << 30});
  final int capacity;
  int producer = 0, played = 0, takes = 0, total = 0;
  bool paused = false, stopped = false, failFlush = false;

  /// The state a failed flush leaves: see [LiveReadFeeder.move].
  int failedState = -1;
  final queue = <double>[];
  final heardSamples = <double>[];

  /// The read's own push, as the worker makes it.
  int push(Float32List samples) => pushAs(0, samples) < 0 ? -10 : 0;

  int start = 0;
  @override
  int startFrames() => start;

  /// The most one push takes; more fails the output, as on Android.
  int maxWrite = 1 << 30;
  @override
  int stop() {
    stopped = true;
    return 0;
  }

  @override
  int takeProducer() {
    if (stopped) return -1;
    takes++;
    return ++producer;
  }

  @override
  int flush() {
    if (failFlush) {
      if (failedState == 2) {
        queue.clear(); // dropped, but the output did not restart
        total = played;
        paused = true;
      }
      return -1;
    }
    queue.clear();
    total = played;
    return played;
  }

  @override
  int state() => failFlush && failedState < 0
      ? failedState
      : (stopped ? 3 : (paused ? 2 : 1));

  @override
  int pushed() => total;

  @override
  bool drained() => stopped || queue.isEmpty;

  @override
  int progress() {
    progressReads++;
    return played;
  }

  /// Fresh position reads, which on Android ask the device.
  int progressReads = 0;
  @override
  int lastProgress() => played;

  @override
  int pushAs(int from, Float32List samples) {
    if (stopped) return -3;
    if (samples.length > maxWrite) throw StateError('write over $maxWrite');
    if (from != producer) return producerReplaced;
    if (paused) return -2;
    final n = (capacity - queue.length).clamp(0, samples.length);
    queue.addAll(samples.sublist(0, n));
    total += n;
    return n;
  }

  void play(int n) {
    final count = n.clamp(0, queue.length);
    heardSamples.addAll(queue.sublist(0, count));
    queue.removeRange(0, count);
    played += count;
  }
}

void main() {
  late Directory dir;
  late File flac;
  late FlacWriter writer;
  late FakeOutput output;
  late LiveReadFeeder feeder;
  var generated = 0;

  /// The worker's order: write the piece, then give it to the feeder.
  void generate(int count) {
    final samples = piece(generated, count);
    writer.append(Pcm(samples, 24000));
    feeder.piece(samples);
    generated += count;
  }

  setUp(() {
    dir = Directory.systemTemp.createTempSync('ggtts-feeder-');
    flac = File('${dir.path}/audio.flac');
    writer = FlacWriter(flac);
    output = FakeOutput();
    feeder = LiveReadFeeder(output, LiveFeedFile.flac(flac));
    generated = 0;
  });
  tearDown(() {
    feeder.close();
    writer.close();
    dir.deleteSync(recursive: true);
  });

  test(
    'until a move the feeder pushes nothing and the read keeps the output',
    () {
      generate(10000);
      expect(feeder.pump(), FeedState.idle);
      expect(output.takes, 0);
      expect(output.push(piece(0, 4)), 0);
    },
  );

  group('#1397: an output that starts only once enough is queued', () {
    test('AC9: at the end of a finished read, silence pads a short tail up '
        'to the start threshold, once', () {
      output.start = 3000;
      generate(8192);
      feeder.end();
      feeder.move(8192 - 1000);
      expect(feeder.pump(), FeedState.done);
      expect(output.queue, hasLength(3000));
      expect(output.queue.take(1000), [
        for (var i = 8192 - 1000; i < 8192; i++) heard(i),
      ]);
      expect(output.queue.skip(1000), everyElement(0.0));
      expect(feeder.pump(), FeedState.done);
      expect(output.queue, hasLength(3000), reason: 'padded once');
    });

    test('a threshold larger than one write is padded in pieces the output '
        'takes', () {
      output
        ..start = 24000
        ..maxWrite = 2048;
      generate(8192);
      feeder.end();
      feeder.move(8192);
      expect(feeder.pump(), FeedState.done);
      expect(output.queue, hasLength(24000));
      expect(output.queue, everyElement(0.0));
    });

    test('a second move to the end is padded again', () {
      output.start = 3000;
      generate(8192);
      feeder.end();
      feeder.move(8192 - 1000);
      expect(feeder.pump(), FeedState.done);
      output.play(3000);
      feeder.move(8192 - 500);
      expect(feeder.pump(), FeedState.done);
      expect(output.queue, hasLength(3000));
      expect(output.queue.take(500), [
        for (var i = 8192 - 500; i < 8192; i++) heard(i),
      ]);
    });

    test('where playback is: counted from the move, never past the last '
        'sample made, and without asking the device', () {
      generate(4 * 4096);
      output.played = 100; // the read's own audio, before a move
      expect(feeder.hearing(), 100, reason: 'before a move');
      feeder.move(5000);
      feeder.pump();
      output.play(300);
      final reads = output.progressReads;
      expect(feeder.hearing(), 5300);
      expect(output.progressReads, reads, reason: 'asked the device');
      // During the silence that pads the end, the read is at its end.
      output.start = 3000;
      feeder.end();
      feeder.move(generated - 1000);
      feeder.pump();
      output.play(2500);
      expect(feeder.hearing(), generated);
    });

    test('the ready end is in whole frames until the read ends', () {
      generate(3 * 4096 + 1500);
      expect(feeder.limit, 3 * 4096);
      feeder.end();
      expect(feeder.limit, generated);
    });

    test('an output that has played since the move gets no pad', () {
      output.start = 3000;
      generate(8192);
      feeder.move(0);
      feeder.pump();
      output.play(8192 - 1000);
      feeder.end();
      expect(feeder.pump(), FeedState.done);
      expect(output.queue, hasLength(1000));
    });

    test('a threshold of 0 needs no pad', () {
      generate(8192);
      feeder.end();
      feeder.move(8192 - 1000);
      feeder.pump();
      expect(output.queue, hasLength(1000));
    });

    test('AC10: caught up with less than the threshold queued is waiting to '
        'start, whatever the threshold', () {
      generate(4 * 4096);
      expect(feeder.waitingToStart(unknown: 0), isFalse, reason: 'no move');
      feeder.move(0);
      feeder.pump();
      output.start = 24000; // a 1 s buffer
      expect(feeder.waitingToStart(unknown: 0), isTrue);
      output.start = 4 * 4096; // exactly what is queued: it starts
      expect(feeder.waitingToStart(unknown: 0), isFalse);
      output.start = -1;
      expect(feeder.waitingToStart(unknown: 24000), isTrue);
      expect(feeder.waitingToStart(unknown: 100), isFalse);
    });
  });

  group('AC2: a move plays from any sample in whole frames', () {
    test(
      'from a sample inside the file, then on through the unwritten tail',
      () {
        generate(3 * 4096 + 1500);
        final moved = feeder.move(5000)!;
        expect(moved.sample, 5000);
        expect(feeder.pump(), FeedState.waiting);
        output.play(1 << 20);
        expect(output.heardSamples, [
          for (var i = 5000; i < generated; i++) heard(i),
        ]);
      },
    );

    test('forward stops at the newest whole frame', () {
      generate(3 * 4096 + 1500);
      expect(feeder.move(1 << 30)!.sample, 3 * 4096);
      expect(feeder.move(-5)!.sample, 0);
      feeder.end();
      expect(
        feeder.move(1 << 30)!.sample,
        generated,
        reason: 'once the read ends, its end is reachable',
      );
    });

    test('the read cannot push once a move took the output', () {
      generate(8192);
      expect(output.push(piece(0, 10)), 0);
      feeder.move(100);
      expect(output.push(piece(0, 10)), producerReplaced);
      expect(output.takes, 1);
      feeder.move(200);
      expect(output.takes, 1, reason: 'a second move keeps the producer');
    });

    test('a second move drops what the first queued', () {
      generate(4 * 4096);
      feeder.move(0);
      feeder.pump();
      output.play(1000);
      final second = feeder.move(9000)!;
      expect(second.outputFrames, 1000);
      feeder.pump();
      output.play(3);
      expect(output.heardSamples.skip(1000), [
        heard(9000),
        heard(9001),
        heard(9002),
      ]);
      expect(feeder.listening(1003), 9003);
    });

    test('a refused take leaves the read as it was', () {
      generate(8192);
      output.stopped = true;
      expect(feeder.move(10), isNull);
      expect(feeder.active, isFalse);
      expect(feeder.pump(), FeedState.idle);
    });

    test('a flush that fails the output ends the feed', () {
      generate(8192);
      output.failFlush = true;
      expect(feeder.move(10), isNull);
      expect(feeder.pump(), FeedState.done);
      expect(feeder.move(10), isNull);
    });

    test('a desktop flush that dropped nothing carries on after the queue', () {
      generate(8192);
      output.push(piece(0, 5000)); // the read's own audio, still queued
      output.failFlush = true;
      output.failedState = 1;
      expect(feeder.move(10), isNull);
      expect(feeder.position, 5000);
      feeder.pump();
      output.play(1 << 20);
      expect(output.heardSamples.skip(5000), [
        for (var i = 5000; i < 8192; i++) heard(i),
      ]);
    });

    test('a desktop flush that dropped but did not restart still moves', () {
      generate(8192);
      output.push(piece(0, 5000));
      output.play(1200);
      output.failFlush = true;
      output.failedState = 2;
      final moved = feeder.move(300)!;
      expect(moved.sample, 300);
      expect(moved.outputFrames, 1200);
      output.paused = false;
      output.failFlush = false;
      feeder.pump();
      output.play(2);
      expect(output.heardSamples.skip(1200), [heard(300), heard(301)]);
    });

    test('a full or paused output is waited for, then resumed', () {
      feeder.close();
      output = FakeOutput(capacity: 3000);
      feeder = LiveReadFeeder(output, LiveFeedFile.flac(flac));
      generate(8192);
      feeder.move(0);
      expect(feeder.pump(), FeedState.full);
      output.play(3000);
      output.paused = true;
      expect(feeder.pump(), FeedState.paused);
      output.paused = false;
      expect(feeder.pump(), FeedState.full);
      output.play(1 << 20);
      expect(feeder.pump(), FeedState.waiting, reason: 'the last 2192 fit');
      output.play(1 << 20);
      expect(output.heardSamples, [for (var i = 0; i < 8192; i++) heard(i)]);
    });

    test('a stopped output ends the feed', () {
      generate(8192);
      feeder.move(0);
      output.stopped = true;
      expect(feeder.pump(), FeedState.done);
    });
  });

  test('a stalled output cannot hold the end of a read', () {
    final watch = EndWatch(limit: const Duration(seconds: 30));
    expect(watch.stalled(1, 100, Duration.zero), isFalse);
    expect(watch.stalled(1, 100, const Duration(seconds: 29)), isFalse);
    expect(watch.stalled(1, 100, const Duration(seconds: 30)), isTrue);
    expect(
      watch.stalled(1, 101, const Duration(seconds: 31)),
      isFalse,
      reason: 'progress restarts the wait',
    );
    expect(
      watch.stalled(2, 101, const Duration(seconds: 90)),
      isFalse,
      reason: 'a pause is not a stall',
    );
    expect(watch.stalled(1, 101, const Duration(seconds: 119)), isFalse);
    expect(watch.stalled(1, 101, const Duration(seconds: 120)), isTrue);
  });

  test('the read ends once the output has played everything, moved or not', () {
    generate(5000);
    output.push(piece(0, 5000));
    feeder.end();
    expect(feeder.finished, isFalse, reason: 'the read\'s own audio is queued');
    expect(feeder.move(4096)!.sample, 4096, reason: 'moves stay possible');
    feeder.pump();
    expect(feeder.finished, isFalse);
    output.play(1 << 20);
    expect(feeder.finished, isTrue);
  });

  test('paused at the end, the read waits so a move back still plays', () {
    generate(8192);
    feeder.end();
    output.paused = true;
    expect(feeder.move(1 << 40)!.sample, 8192, reason: 'the end of the read');
    feeder.pump();
    expect(output.queue, isEmpty);
    expect(feeder.finished, isFalse, reason: 'paused, nothing is decided yet');
    expect(feeder.move(1000)!.sample, 1000);
    output.paused = false;
    feeder.pump();
    output.play(3);
    expect(output.heardSamples, [heard(1000), heard(1001), heard(1002)]);
    expect(feeder.finished, isFalse);
    for (var i = 0; i < 100 && !feeder.finished; i++) {
      feeder.pump();
      output.play(1 << 20);
    }
    expect(feeder.finished, isTrue);
    expect(output.heardSamples.last, heard(8191));
  });

  test(
    'AC4: caught up, each new piece plays at once, before its frame fills',
    () {
      generate(4096 + 100);
      feeder.move(4096);
      expect(feeder.pump(), FeedState.waiting);
      output.play(1 << 20);
      expect(output.heardSamples, hasLength(100));
      // A slow engine: small pieces, far apart. None waits for the writer.
      for (var k = 0; k < 5; k++) {
        generate(37);
        expect(feeder.pump(), FeedState.waiting);
        expect(output.queue, hasLength(37), reason: 'piece $k is queued whole');
        output.play(1 << 20);
      }
      feeder.end();
      expect(feeder.pump(), FeedState.done);
      expect(output.heardSamples, [
        for (var i = 4096; i < generated; i++) heard(i),
      ]);
    },
  );

  test('AC5: what the feeder holds does not grow with the read', () {
    var most = 0;
    feeder.move(0);
    for (var k = 0; k < 40; k++) {
      generate(3000 + k * 211); // 40 pieces of uneven length
      most = most > feeder.heldSamples ? most : feeder.heldSamples;
      feeder.pump();
      output.play(1 << 20);
    }
    expect(generated, greaterThan(20 * 4096));
    expect(most, lessThan(4096));
    // ignore: avoid_print
    print(
      'AC5: ${(generated / 24000).toStringAsFixed(1)} s over 40 pieces, '
      'at most $most unwritten samples held',
    );
  });

  test('AC3: moving never changes the file the read writes', () {
    final moves = [0, 9000, 300, 1 << 30, 4100];
    for (final k in [0, 1, 2, 3, 4, 5, 6, 7]) {
      generate(2500 + k * 997);
      if (k < moves.length) feeder.move(moves[k]);
      feeder.pump();
      output.play(5000);
    }
    writer.finish();
    final moved = flac.readAsBytesSync();

    final still = File('${dir.path}/still.flac');
    final again = FlacWriter(still);
    var at = 0;
    for (final k in [0, 1, 2, 3, 4, 5, 6, 7]) {
      again.append(Pcm(piece(at, 2500 + k * 997), 24000));
      at += 2500 + k * 997;
    }
    again.finish();
    expect(moved, still.readAsBytesSync());
  });

  test('the feeder isolate takes moves and hands back at the end', () async {
    final events = ReceivePort();
    final client = await LiveFeederClient.spawn(
      audio: 1,
      path: flac.path,
      attach: _portAttach(events.sendPort),
    );
    try {
      final samples = piece(0, 9000);
      writer.append(Pcm(samples, 24000));
      client.piece(samples);
      final reply = ReceivePort();
      client.commands.send({'move': 4000, 'reply': reply.sendPort});
      final moved = await reply.first as Map;
      expect(moved, {
        'sample': 4000,
        'outputFrames': 0,
        'ended': false,
        'generated': 9000,
      });
      expect((await client.end()).taken, isTrue);
      final pushed = <double>[];
      final messages = StreamIterator(events);
      while (pushed.length < 5000 && await messages.moveNext()) {
        pushed.addAll(messages.current as List<double>);
      }
      expect(pushed, [for (var i = 4000; i < 9000; i++) heard(i)]);
    } finally {
      await client.close();
      events.close();
    }
  });
}

/// Goes to the feeder isolate, so it may capture nothing but the port.
ReadPlayback Function(int) _portAttach(SendPort pushes) =>
    (_) => _PortOutput(pushes);

/// A desktop-like output inside the feeder isolate; reports each push.
class _PortOutput
    implements
        ReadPlayback,
        ProducerHandover,
        FlushablePlayback,
        PlaybackHandoffSource {
  @override
  bool get supportsHandoff => true;
  @override
  int handedOffFrames() => 0;
  _PortOutput(this._pushes);
  final SendPort _pushes;
  int _producer = 0;
  @override
  bool get supportsHandover => true;
  @override
  bool get supportsFlush => true;
  @override
  int takeProducer() => ++_producer;
  @override
  int flush() => 0;
  @override
  int pushAs(int producer, Float32List samples) {
    if (producer != _producer) return producerReplaced;
    _pushes.send(samples.toList());
    return samples.length;
  }

  @override
  bool get usesPresentationTracking => false;
  @override
  int init({required int sampleRate}) => 0;
  @override
  int state() => 1;
  @override
  int release() => 0;
  @override
  int queuedFrames() => 0;
  @override
  int submitted() => 0;
  @override
  int head() => 0;
  @override
  int push(Float32List samples) => 0;
}
