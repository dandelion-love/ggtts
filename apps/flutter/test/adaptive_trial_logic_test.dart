import 'dart:async';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/adaptive_trial_logic.dart';
import 'package:ggtts_app/ggtts.dart';

class _Producer implements AdaptiveProducerPort {
  final events = <String>[];
  @override
  void generationStart() => events.add('start');
  @override
  void generationEnd(int frames) => events.add('end:$frames');
  @override
  void push(Float32List samples) => events.add('push:${samples.length}');
  @override
  void sentenceEnd(int end) => events.add('sentence:$end');
}

void main() {
  test('adaptive failure logs identify the stage without leaking messages', () {
    const path = '/sentinel/private/example.txt';
    const text = 'sentinel private read text';
    const message = '$path: $text';
    final cases = [
      (
        AdaptiveFailureStage.drain,
        TimeoutException(message),
        'cause=timeout code=drain_timeout',
      ),
      (
        AdaptiveFailureStage.consumer,
        GgttsException(-3, message, key: path),
        'cause=native code=ggtts_-3',
      ),
      (
        AdaptiveFailureStage.monitor,
        StateError(message),
        'cause=invalid_state code=invalid_state',
      ),
      (
        AdaptiveFailureStage.read,
        Exception(message),
        'cause=unexpected code=unknown',
      ),
    ];
    for (final (stage, error, expected) in cases) {
      final record = adaptiveFailureLog(stage, error);
      expect(
        record,
        'ggtts-read event=adaptive_failure stage=${stage.name} $expected',
      );
      expect(record, isNot(contains(path)));
      expect(record, isNot(contains(text)));
    }
  });

  test(
    'track progress waits for completed submissions and rejects invalid epochs',
    () {
      final p = SoftwareProgress();
      expect(p.observeTrack(head: 7, submitted: 10, revision: 1), isNull);
      p.submittedThrough(4);
      expect(p.observeTrack(head: 7, submitted: 10, revision: 1), 4);
      p.submittedThrough(10);
      expect(p.observeTrack(head: 7, submitted: 10, revision: 1), 7);
      expect(
        () => p.observeTrack(head: 6, submitted: 10, revision: 1),
        throwsStateError,
      );
      expect(
        () => p.observeTrack(head: 8, submitted: 10, revision: 2),
        throwsStateError,
      );
      expect(
        () => p.observeTrack(head: 11, submitted: 10, revision: 1),
        throwsStateError,
      );
      expect(p.observeTrack(head: 10, submitted: 10, revision: 1), 10);
    },
  );

  test('adaptive frame bounds derive from actual rate and explicit wait', () {
    for (final rate in [16000, 24000, 48000]) {
      final c = adaptiveConfigFor(rate, 5000);
      expect(c['rate'], rate);
      expect(c['capacity'], rate * 20);
      expect(c['min'], rate * 5 ~/ 4);
      expect(c['initial'], rate * 5 ~/ 2);
      expect(c['horizon'], rate * 5);
      expect(c['waitMs'], 5000);
      expect(c['rateStaleMs']! >= c['rateWindowMs']!, isTrue);
    }
    final tiny = adaptiveConfigFor(16000, 1);
    expect(tiny['capacity'], 64);
    expect(tiny['min'], 4);
    expect(adaptiveConfigFor(48000, 20000)['capacity'], 3840000);
    expect(() => adaptiveConfigFor(768000, 20000), throwsUnsupportedError);
    expect(() => adaptiveConfigFor(0, 5000), throwsUnsupportedError);
    expect(() => adaptiveConfigFor(24000, 0), throwsUnsupportedError);
    expect(() => adaptiveConfigFor(768001, 5000), throwsUnsupportedError);
  });

  test('generation clock excludes callback work and boundaries are exact', () {
    final port = _Producer();
    final p = AdaptiveTrialProducer(port, expectedRate: 24000);
    p.generationStart();
    final pcm = Pcm(Float32List(3), 24000);
    p.eventEntry(pcm.samples.length);
    p.beginPiece(pcm);
    p.pushPiece(pcm);
    p.eventExit();
    p.eventEntry(0);
    p.boundary(
      const PlannedAudioBoundary(
        0,
        'x',
        3,
        sentenceEnd: false,
        paragraphEnd: true,
        inputEnd: true,
      ),
    );
    p.eventExit();
    p.eventEntry(0);
    p.boundary(
      const PlannedAudioBoundary(
        1,
        'x',
        3,
        sentenceEnd: true,
        paragraphEnd: false,
        inputEnd: false,
      ),
    );
    p.eventExit();
    p.renderReturned();
    expect(port.events, [
      'start',
      'end:3',
      'push:3',
      'start',
      'end:0',
      'start',
      'end:0',
      'sentence:3',
      'start',
      'end:0',
    ]);
  });
  test(
    'rate accounts for every delivered PCM frame including zero-valued gaps',
    () {
      final port = _Producer();
      final p = AdaptiveTrialProducer(port, expectedRate: 24000);
      p.generationStart();
      final chunk = Pcm(Float32List.fromList([0.2, 0.3, 0.4, 0, 0]), 24000);
      p.eventEntry(chunk.samples.length);
      p.beginPiece(chunk);
      p.pushPiece(chunk);
      p.eventExit();
      p.eventEntry(0);
      p.boundary(
        const PlannedAudioBoundary(
          0,
          'x',
          5,
          sentenceEnd: true,
          paragraphEnd: true,
          inputEnd: true,
        ),
      );
      p.eventExit();
      p.renderReturned();
      expect(port.events, [
        'start',
        'end:5',
        'push:5',
        'start',
        'end:0',
        'sentence:5',
        'start',
        'end:0',
      ]);
    },
  );
  test('unexpected sample rate is refused before pushing', () {
    final port = _Producer();
    final p = AdaptiveTrialProducer(port, expectedRate: 24000);
    p.generationStart();
    expect(
      () => p.beginPiece(Pcm(Float32List(1), 16000)),
      throwsUnsupportedError,
    );
    expect(port.events, ['start']);
    p.renderReturned();
  });
  test('stale and unknown rates remain distinct from measured zero', () {
    expect(adaptiveRateLabel(null, false), 'unknown');
    expect(adaptiveRateLabel(0, false), '0.00×');
    expect(adaptiveRateLabel(400000, true), 'stale (no recent PCM)');
  });
  test('software acknowledgment stays bounded and ignores racy snapshots', () {
    final p = SoftwareProgress();
    p.submittedThrough(10);
    expect(p.observeQueued(11), isNull);
    expect(p.observeQueued(7), 3);
    expect(p.observeQueued(8), isNull);
    expect(p.observeQueued(0), 10);
    expect(() => p.observeQueued(-1), throwsStateError);
    expect(() => p.submittedThrough(9), throwsStateError);
  });
}
