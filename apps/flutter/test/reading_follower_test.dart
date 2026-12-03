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
}
