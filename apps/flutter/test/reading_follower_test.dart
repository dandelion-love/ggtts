import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/reading_follower.dart';

void main() {
  test('generation following advances on verified produced chunks', () {
    final follower = ReadingFollower('First Second', followGeneration: true);
    expect(
      follower.add(
        chunk: 0,
        text: 'First',
        start: 0,
        speechEnd: 4,
        end: 5,
        rate: 10,
      ),
      isTrue,
    );
    expect((follower.current!.start, follower.current!.end), (0, 5));
    expect(
      follower.add(
        chunk: 1,
        text: 'Second',
        start: 5,
        speechEnd: 9,
        end: 10,
        rate: 10,
      ),
      isTrue,
    );
    expect((follower.current!.start, follower.current!.end), (6, 12));
  });
  test('suspends display and resumes only after a verified route fence', () {
    final follower = ReadingFollower('One Two Three', sourceOffset: 20);
    expect(
      follower.add(
        chunk: 0,
        text: 'One',
        start: 0,
        speechEnd: 4,
        end: 5,
        rate: 10,
      ),
      isTrue,
    );
    expect(
      follower.add(
        chunk: 1,
        text: 'Two',
        start: 5,
        speechEnd: 9,
        end: 10,
        rate: 10,
      ),
      isTrue,
    );
    follower.observe(head: 4, submitted: 4, rate: 10);
    expect(follower.current!.start, 20);
    follower.suspend();
    expect(follower.suspended, isTrue);
    expect(follower.current, isNull);
    follower.observe(head: 9, submitted: 10, rate: 10);
    expect(
      follower.current,
      isNull,
      reason: 'ordinary observations cannot resume following',
    );
    expect(
      follower.recover(head: 6, submitted: 10, rate: 10, fence: 6),
      isFalse,
    );
    expect(
      follower.recover(head: 7, submitted: 10, rate: 10, fence: 6),
      isTrue,
    );
    expect(follower.suspended, isFalse);
    expect((follower.current!.start, follower.current!.end), (24, 27));
    follower.suspend();
    expect(
      follower.add(
        chunk: 2,
        text: 'Three',
        start: 10,
        speechEnd: 14,
        end: 15,
        rate: 10,
      ),
      isTrue,
    );
    expect(
      follower.recover(head: 12, submitted: 15, rate: 10, fence: 10),
      isTrue,
    );
    expect((follower.current!.start, follower.current!.end), (28, 33));
  });

  test('a recovery fence cannot move behind the last submitted frame', () {
    final follower = ReadingFollower('One');
    follower.add(
      chunk: 0,
      text: 'One',
      start: 0,
      speechEnd: 10,
      end: 10,
      rate: 10,
    );
    follower.observe(head: 5, submitted: 10, rate: 10);
    follower.suspend();
    expect(
      follower.recover(head: 9, submitted: 10, rate: 10, fence: 8),
      isFalse,
    );
    expect(follower.valid, isFalse);
    expect(follower.current, isNull);
  });

  test('follows only presented speech, handles gaps and chapter offsets', () {
    final follower = ReadingFollower('One\nTwo', sourceOffset: 100);
    expect(
      follower.add(
        chunk: 0,
        text: 'One',
        start: 0,
        speechEnd: 4,
        end: 6,
        rate: 10,
      ),
      isTrue,
    );
    expect(
      follower.add(
        chunk: 1,
        text: 'Two',
        start: 6,
        speechEnd: 9,
        end: 10,
        rate: 10,
      ),
      isTrue,
    );
    follower.observe(head: 0, submitted: 10, rate: 10);
    expect(follower.current, isNull);
    follower.observe(head: 4, submitted: 10, rate: 10);
    expect((follower.current!.start, follower.current!.end), (100, 103));
    follower.observe(head: 5, submitted: 10, rate: 10);
    expect(follower.current, isNull);
    follower.observe(head: 7, submitted: 10, rate: 10);
    expect((follower.current!.start, follower.current!.end), (104, 107));
    // A paused head can be observed repeatedly without advancing.
    follower.observe(head: 7, submitted: 10, rate: 10);
    expect(follower.current!.start, 104);
    follower.invalidate();
    expect(follower.current, isNull);
  });

  test('waits for evidence that arrives after a valid head observation', () {
    final follower = ReadingFollower('One Two');
    follower.observe(head: 7, submitted: 10, rate: 10);
    expect(
      follower.add(
        chunk: 0,
        text: 'One',
        start: 0,
        speechEnd: 4,
        end: 5,
        rate: 10,
      ),
      isTrue,
    );
    expect(follower.current, isNull);
    expect(
      follower.add(
        chunk: 1,
        text: 'Two',
        start: 5,
        speechEnd: 9,
        end: 10,
        rate: 10,
      ),
      isTrue,
    );
    expect((follower.current!.start, follower.current!.end), (4, 7));
  });

  test('backwards or impossible device observations disable following', () {
    for (final next in [(3, 10), (5, 4), (5, 9)]) {
      final follower = ReadingFollower('One');
      follower.add(
        chunk: 0,
        text: 'One',
        start: 0,
        speechEnd: 10,
        end: 10,
        rate: 10,
      );
      follower.observe(head: 4, submitted: 10, rate: 10);
      follower.observe(head: next.$1, submitted: next.$2, rate: 10);
      expect(follower.valid, isFalse, reason: '$next');
      expect(follower.current, isNull);
    }
  });

  test('a mismatched playback sample rate invalidates the mapping', () {
    final follower = ReadingFollower('One');
    follower.observe(head: 0, submitted: 0, rate: 48000);
    expect(
      follower.add(
        chunk: 0,
        text: 'One',
        start: 0,
        speechEnd: 10,
        end: 10,
        rate: 24000,
      ),
      isFalse,
    );
    expect(follower.valid, isFalse);
  });

  group('#1397 AC3: the highlight follows a move in a live read', () {
    // Three chunks of 10 frames each: speech in the first 8.
    ReadingFollower three({bool keep = true}) {
      final follower = ReadingFollower('One Two Three');
      if (keep) follower.keepPresented();
      for (final (i, word) in ['One', 'Two', 'Three'].indexed) {
        follower.add(
          chunk: i,
          text: word,
          start: i * 10,
          speechEnd: i * 10 + 8,
          end: i * 10 + 10,
          rate: 10,
        );
      }
      return follower;
    }

    String? shown(ReadingFollower f) {
      final range = f.current;
      return range == null
          ? null
          : 'One Two Three'.substring(range.start, range.end);
    }

    test('a move back shows the earlier sentence, and following goes on '
        'from there', () {
      final follower = three();
      follower.observe(head: 25, submitted: 30, rate: 10);
      expect(shown(follower), 'Three');
      // The flush drops what was queued: the output's count stops at 25.
      follower.moveTo(sample: 2, outputFrames: 25);
      expect(shown(follower), 'One');
      // 9 frames played since the move: the last was stream sample 10.
      follower.observe(head: 34, submitted: 53, rate: 10);
      expect(shown(follower), 'Two');
      expect(follower.valid, isTrue);
    });

    test('a head from before the move is dropped, not read as going '
        'backwards', () {
      final follower = three();
      follower.observe(head: 25, submitted: 30, rate: 10);
      follower.moveTo(sample: 2, outputFrames: 25);
      follower.observe(head: 24, submitted: 30, rate: 10);
      expect(follower.valid, isTrue);
      expect(shown(follower), 'One');
      follower.observe(head: 27, submitted: 30, rate: 10);
      expect(shown(follower), 'One');
    });

    test('a move past the text made so far shows nothing until it is made', () {
      final follower = ReadingFollower('One Two Three')..keepPresented();
      follower.add(
        chunk: 0,
        text: 'One',
        start: 0,
        speechEnd: 8,
        end: 10,
        rate: 10,
      );
      follower.observe(head: 5, submitted: 10, rate: 10);
      follower.moveTo(sample: 15, outputFrames: 5);
      expect(shown(follower), isNull);
      follower.add(
        chunk: 1,
        text: 'Two',
        start: 10,
        speechEnd: 18,
        end: 20,
        rate: 10,
      );
      expect(shown(follower), 'Two');
    });

    test('without keeping evidence, a move back has nothing to show', () {
      final follower = three(keep: false);
      follower.observe(head: 25, submitted: 30, rate: 10);
      follower.moveTo(sample: 2, outputFrames: 25);
      // moveTo keeps from now on, but chunk 0 was already discarded.
      expect(shown(follower), isNull);
    });

    test('a route change, then a move, then recovery after the fence', () {
      final follower = three();
      follower.observe(head: 12, submitted: 30, rate: 10);
      follower.suspend();
      follower.moveTo(sample: 20, outputFrames: 12);
      expect(shown(follower), isNull, reason: 'suspended');
      expect(
        follower.recover(head: 14, submitted: 30, rate: 10, fence: 12),
        isTrue,
      );
      expect(shown(follower), 'Three');
    });

    test('a second move counts from the second move, not the first', () {
      final follower = three();
      follower.observe(head: 25, submitted: 30, rate: 10);
      follower.moveTo(sample: 2, outputFrames: 25);
      follower.observe(head: 28, submitted: 40, rate: 10);
      expect(shown(follower), 'One');
      // Forward to stream sample 21, which the output plays from frame 30.
      follower.moveTo(sample: 21, outputFrames: 30);
      expect(shown(follower), 'Three');
      // A head between the two moves is stale now.
      follower.observe(head: 29, submitted: 40, rate: 10);
      expect(follower.valid, isTrue);
      expect(shown(follower), 'Three');
      follower.observe(head: 33, submitted: 40, rate: 10);
      expect(shown(follower), 'Three', reason: 'stream sample 23');
    });

    test('a long read that keeps what it played drops its oldest played '
        'chunks when full, and keeps following', () {
      final words = [for (var i = 0; i < 12; i++) 'w$i'];
      final follower = ReadingFollower(words.join(' '), maxRetained: 4)
        ..keepPresented();
      for (final (i, word) in words.indexed) {
        expect(
          follower.add(
            chunk: i,
            text: word,
            start: i * 10,
            speechEnd: i * 10 + 8,
            end: i * 10 + 10,
            rate: 10,
          ),
          isTrue,
          reason: 'chunk $i',
        );
        follower.observe(head: i * 10 + 5, submitted: i * 10 + 10, rate: 10);
        final range = follower.current!;
        expect(words.join(' ').substring(range.start, range.end), word);
      }
      expect(follower.valid, isTrue);
    });

    test('a generation-following reader ignores moves', () {
      final follower = ReadingFollower('One Two', followGeneration: true);
      follower.add(
        chunk: 0,
        text: 'One',
        start: 0,
        speechEnd: 4,
        end: 5,
        rate: 10,
      );
      follower.moveTo(sample: 0, outputFrames: 100);
      expect(shown(follower), 'One');
    });
  });
}
