import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/queue_observation.dart';

void main() {
  test('software queued seconds track queue rise and fall', () {
    var frames = 0;
    QueueObservation sample() => observeSoftwareQueue(
      readState: () => 1,
      readQueuedFrames: () => frames,
      sampleRate: 24000,
      supportsQueue: true,
    );
    expect(sample().queuedSeconds, 0);
    frames = 72000;
    expect(sample().queuedSeconds, 3);
    frames = 12000;
    expect(sample().queuedSeconds, 0.5);
  });
  test('starting, paused, stopped and unavailable never query frames', () {
    for (final entry in {
      0: QueueObservationState.starting,
      2: QueueObservationState.paused,
      3: QueueObservationState.stopped,
      -1: QueueObservationState.unavailable,
    }.entries) {
      final value = observeSoftwareQueue(
        readState: () => entry.key,
        readQueuedFrames: () => fail('inactive queue queried'),
        sampleRate: 24000,
        supportsQueue: true,
      );
      expect(value.state, entry.value);
      expect(value.queuedSeconds, isNull);
    }
  });
  test('invalid sample rates, negative frames, and unsupported queue are unavailable', () {
    for (final rate in [null, 0, -1]) {
      expect(
        observeSoftwareQueue(
          readState: () => 1,
          readQueuedFrames: () => 1,
          sampleRate: rate,
          supportsQueue: true,
        ).state,
        QueueObservationState.unavailable,
      );
    }
    expect(
      observeSoftwareQueue(
        readState: () => 1,
        readQueuedFrames: () => fail('unsupported queue queried'),
        sampleRate: 24000,
        supportsQueue: false,
      ).state,
      QueueObservationState.unavailable,
    );
    expect(
      observeSoftwareQueue(
        readState: () => 1,
        readQueuedFrames: () => -1,
        sampleRate: 24000,
        supportsQueue: true,
      ).state,
      QueueObservationState.unavailable,
    );
  });
  test('a state transition supersedes stale queued frames', () {
    for (final entry in {
      2: QueueObservationState.paused,
      3: QueueObservationState.stopped,
      -1: QueueObservationState.unavailable,
    }.entries) {
      var calls = 0;
      final value = observeSoftwareQueue(
        readState: () => calls++ == 0 ? 1 : entry.key,
        readQueuedFrames: () => 100000,
        sampleRate: 24000,
        supportsQueue: true,
      );
      expect(value.state, entry.value);
      expect(value.queuedSeconds, isNull);
    }
  });
  test('unexpected states and probe exceptions report error', () {
    expect(
      observeSoftwareQueue(
        readState: () => 9,
        readQueuedFrames: () => 0,
        sampleRate: 24000,
        supportsQueue: true,
      ).state,
      QueueObservationState.error,
    );
    expect(
      observeSoftwareQueue(
        readState: () => throw StateError('probe failed'),
        readQueuedFrames: () => 0,
        sampleRate: 24000,
        supportsQueue: true,
      ).state,
      QueueObservationState.error,
    );
  });
}
