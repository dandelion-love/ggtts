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
