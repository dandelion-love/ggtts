import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/read_timing.dart';

const fixture = '''
{"format":"ggtts-read-timing/1","ev":"read_start","read_id":"r0","origin":"read_start","offset_ms":0}
{"format":"ggtts-read-timing/1","ev":"piece_plan","read_id":"r0","piece_id":"p0","order":0,"chars":18,"planned_arrival":{"kind":"unsupported"}}
{"format":"ggtts-read-timing/1","ev":"piece_plan","read_id":"r0","piece_id":"p1","order":1,"chars":5,"planned_arrival":{"kind":"unsupported"}}
{"format":"ggtts-read-timing/1","ev":"piece_stage","read_id":"r0","piece_id":"p0","stage":"delivery","status":"observed","offset_ms":7464}
{"format":"ggtts-read-timing/1","ev":"piece_stage","read_id":"r0","piece_id":"p1","stage":"delivery","status":"observed","offset_ms":11981}
{"format":"ggtts-read-timing/1","ev":"piece_delivery","read_id":"r0","piece_id":"p0","order":0,"offset_ms":7464,"frames":8,"stop":"eos","decoded_samples":3660,"decoded_sample_rate":1000,"trim_lead_samples":0,"trim_tail_samples":0,"sample_rate":1000,"delivered_samples":3660,"ranges":[{"kind":"retained","start":0,"end":3660}]}
{"format":"ggtts-read-timing/1","ev":"piece_delivery","read_id":"r0","piece_id":"p1","order":1,"offset_ms":11981,"frames":4,"stop":"eos","decoded_samples":857,"decoded_sample_rate":1000,"trim_lead_samples":0,"trim_tail_samples":0,"sample_rate":1000,"delivered_samples":857,"ranges":[{"kind":"retained","start":0,"end":857}]}
{"format":"ggtts-read-timing/1","ev":"read_end","read_id":"r0","status":"completed","delivered_samples":4517}
''';

void main() {
  test(
    'accepts the native successful event order and explicit unsupported stages',
    () {
      const native = '''
{"format":"ggtts-read-timing/1","ev":"read_start","read_id":"r42","origin":"read_start","offset_ms":0}
{"format":"ggtts-read-timing/1","ev":"piece_stage","read_id":"r42","piece_id":"0","order":0,"stage":"delivery","status":"observed","offset_ms":610}
{"format":"ggtts-read-timing/1","ev":"piece_plan","read_id":"r42","piece_id":"0","order":0,"chars":10,"source_span":{"start_char":0,"end_char":12},"planned_arrival":{"kind":"estimated","offset_ms":550}}
{"format":"ggtts-read-timing/1","ev":"piece_stage","read_id":"r42","piece_id":"0","order":0,"stage":"row_completion","status":"unsupported"}
{"format":"ggtts-read-timing/1","ev":"piece_stage","read_id":"r42","piece_id":"0","order":0,"stage":"generate","status":"observed","duration_ms":500}
{"format":"ggtts-read-timing/1","ev":"piece_stage","read_id":"r42","piece_id":"0","order":0,"stage":"decode","status":"observed","duration_ms":30}
{"format":"ggtts-read-timing/1","ev":"piece_stage","read_id":"r42","piece_id":"0","order":0,"stage":"judge","status":"observed","duration_ms":2}
{"format":"ggtts-read-timing/1","ev":"piece_stage","read_id":"r42","piece_id":"0","order":0,"stage":"trim","status":"not_applicable"}
{"format":"ggtts-read-timing/1","ev":"piece_stage","read_id":"r42","piece_id":"0","order":0,"stage":"ordered_wait","status":"unsupported"}
{"format":"ggtts-read-timing/1","ev":"piece_delivery","read_id":"r42","piece_id":"0","order":0,"offset_ms":610,"frames":18,"stop":"eos","decoded_samples":25000,"decoded_sample_rate":24000,"trim_lead_samples":100,"trim_tail_samples":200,"sample_rate":24000,"delivered_samples":25300,"ranges":[{"kind":"lead","start":0,"end":500},{"kind":"retained","start":500,"end":25000},{"kind":"normal_punctuation","start":25000,"end":25300}]}
{"format":"ggtts-read-timing/1","ev":"read_end","read_id":"r42","status":"completed","delivered_samples":25300}
''';
      final result = const ReadTimingReducer().reduce(
        ReadTimingTrace.parseJsonLines(native),
      );
      final piece = result.pieces.single;
      expect(result.completion, 'completed');
      expect(piece.plannedArrival.offsetMs, 550);
      expect(piece.stages['row_completion']?.status, 'unsupported');
      expect(piece.stages['judge']?.durationMs, 2);
      expect(piece.stages['trim']?.status, 'not_applicable');
      expect(piece.characters, 10);
      expect(piece.sourceStartChar, 0);
      expect(piece.sourceEndChar, 12);
      expect(piece.decodedSamples, 25000);
      expect(piece.trimLeadSamples, 100);
      expect(piece.trimTailSamples, 200);
      expect(result.estimatedRetainedSampleMs, 631);
    },
  );

  test('parses and serializes a text-free canonical snapshot', () {
    final trace = ReadTimingTrace.parseJsonLines(fixture);
    final result = const ReadTimingReducer().reduce(trace, legacyRtf: 0.72);
    expect(result.readId, 'r0');
    expect(result.completion, 'completed');
    expect(result.presentation, 'unknown');
    expect(result.pieces.map((p) => p.pieceId), ['p0', 'p1']);
    expect(result.pieces.first.deadlineMs, isNull);
    expect(result.pieces.last.deadlineMs, 11124);
    expect(result.pieces.last.shortageMs, 857);
    expect(result.toJson()['legacy_rtf'], 0.72);
    expect(result.toJsonString(), isNot(contains('唔')));
  });

  test('a 100 ms arrival shift moves only the plotted shortage boundary', () {
    final before = const ReadTimingReducer().reduce(
      ReadTimingTrace.parseJsonLines(fixture),
    );
    final shifted = const ReadTimingReducer().reduce(
      ReadTimingTrace.parseJsonLines(fixture.replaceAll('11981', '12081')),
    );
    expect(before.pieces.last.shortageMs, 857);
    expect(shifted.pieces.last.shortageMs, 957);
    expect(shifted.pieces.last.deadlineMs, before.pieces.last.deadlineMs);
  });

  test(
    'lead samples predict speech onset without changing delivered duration',
    () {
      final startedAtFour = fixture
          .replaceAll('7464', '4000')
          .replaceAll('3660', '7000')
          .replaceAll('4517', '7857')
          .replaceFirst(
            '{"kind":"retained","start":0,"end":7000}',
            '{"kind":"lead","start":0,"end":3000},{"kind":"retained","start":3000,"end":7000}',
          );
      final result = const ReadTimingReducer().reduce(
        ReadTimingTrace.parseJsonLines(startedAtFour),
      );
      expect(result.estimatedRetainedSampleMs, 7000);
      expect(result.pieces.first.deliveredAudioMs, 7000);
    },
  );

  test('skips lead-only pieces and offsets onset by queued audio', () {
    final queuedLeadOnly = fixture
        .replaceFirst('"offset_ms":11981', '"offset_ms":9000')
        .replaceFirst('"offset_ms":11981', '"offset_ms":9000')
        .replaceFirst('"offset_ms":11981', '"offset_ms":9000')
        .replaceFirst('"offset_ms":11981', '"offset_ms":9000')
        .replaceFirst(
          '"kind":"retained","start":0,"end":3660',
          '"kind":"lead","start":0,"end":3660',
        )
        .replaceFirst(
          '"kind":"retained","start":0,"end":857',
          '"kind":"lead","start":0,"end":50},{"kind":"retained","start":50,"end":857',
        );
    final result = const ReadTimingReducer().reduce(
      ReadTimingTrace.parseJsonLines(queuedLeadOnly),
    );
    expect(result.pieces.first.retainedMs, 0);
    expect(result.estimatedRetainedSampleMs, 11174);
  });

  test(
    'first retained sample remains unknown if output cursor is unresolved',
    () {
      const partial = '''
{"format":"ggtts-read-timing/1","ev":"read_start","read_id":"partial","origin":"read_start","offset_ms":0}
{"format":"ggtts-read-timing/1","ev":"piece_plan","read_id":"partial","piece_id":"lead","order":0,"chars":1,"planned_arrival":{"kind":"unsupported"}}
{"format":"ggtts-read-timing/1","ev":"piece_stage","read_id":"partial","piece_id":"lead","order":0,"stage":"delivery","status":"unsupported"}
{"format":"ggtts-read-timing/1","ev":"piece_plan","read_id":"partial","piece_id":"speech","order":1,"chars":1,"planned_arrival":{"kind":"unsupported"}}
{"format":"ggtts-read-timing/1","ev":"piece_stage","read_id":"partial","piece_id":"speech","order":1,"stage":"delivery","status":"observed","offset_ms":500}
{"format":"ggtts-read-timing/1","ev":"piece_delivery","read_id":"partial","piece_id":"speech","order":1,"offset_ms":500,"frames":1,"stop":"eos","decoded_samples":100,"decoded_sample_rate":1000,"trim_lead_samples":0,"trim_tail_samples":0,"sample_rate":1000,"delivered_samples":100,"ranges":[{"kind":"retained","start":0,"end":100}]}
{"format":"ggtts-read-timing/1","ev":"read_end","read_id":"partial","status":"cancelled","delivered_samples":100}
''';
      final result = const ReadTimingReducer().reduce(
        ReadTimingTrace.parseJsonLines(partial),
      );
      expect(result.estimatedRetainedSampleMs, isNull);
    },
  );

  test(
    'first retained sample is unknown when all delivered pieces are lead',
    () {
      final allLead = fixture
          .replaceFirst(
            '"kind":"retained","start":0,"end":3660',
            '"kind":"lead","start":0,"end":3660',
          )
          .replaceFirst(
            '"kind":"retained","start":0,"end":857',
            '"kind":"lead","start":0,"end":857',
          );
      final result = const ReadTimingReducer().reduce(
        ReadTimingTrace.parseJsonLines(allLead),
      );
      expect(result.estimatedRetainedSampleMs, isNull);
    },
  );

  test('versioned app callbacks reduce through the shared interval model', () {
    final snapshot = const ReadTimingReducer().reduceAppCallbacks(
      format: readTimingAppCallbackFormat,
      readId: 'app-8',
      callbacks: const [
        ReadTimingAppCallback(receivedAtMs: 500, audioMs: 1000),
        ReadTimingAppCallback(receivedAtMs: 1300, audioMs: 800),
      ],
    );
    expect(snapshot.clockOrigin, readTimingAppClockOrigin);
    expect(snapshot.completion, 'incomplete');
    expect(snapshot.generationMs, isNull);
    expect(snapshot.pieces.first.stages, isEmpty);
    expect(snapshot.pieces.first.deadlineMs, isNull);
    expect(snapshot.pieces.first.estimatedArrivalMs, 500);
    expect(snapshot.pieces.last.deadlineMs, 1500);
    expect(snapshot.pieces.last.shortageMs, 0);
    expect(snapshot.pieces.last.deliveredAudioMs, 800);
  });

  test('app interval reducer preserves unknown arrival and predecessor', () {
    final firstArrivalUnknown = const ReadTimingReducer().reduceAppCallbacks(
      format: readTimingAppCallbackFormat,
      readId: 'app-first-unknown',
      callbacks: const [
        ReadTimingAppCallback(receivedAtMs: null, audioMs: 1000),
      ],
    );
    expect(firstArrivalUnknown.pieces.single.deadlineMs, isNull);
    expect(firstArrivalUnknown.pieces.single.estimatedArrivalMs, isNull);

    final predecessorUnknown = const ReadTimingReducer().reduceAppCallbacks(
      format: readTimingAppCallbackFormat,
      readId: 'app-gap',
      callbacks: const [
        ReadTimingAppCallback(receivedAtMs: null, audioMs: 1000),
        ReadTimingAppCallback(receivedAtMs: 1200, audioMs: 1000),
      ],
    );
    expect(predecessorUnknown.pieces.last.deadlineMs, isNull);
    expect(predecessorUnknown.pieces.last.shortageMs, isNull);
  });

  test('interval reducer rejects an unknown version', () {
    expect(
      () => const ReadTimingIntervalReducer().reduce(
        format: 'ggtts-read-intervals/2',
        clockOrigin: 'read_start',
        pieces: const [],
      ),
      throwsA(isA<ReadTimingFormatException>()),
    );
  });

  test('preserves unsupported timing rather than reporting zero', () {
    final source = fixture.replaceFirst(
      '"stage":"delivery","status":"observed","offset_ms":11981',
      '"stage":"delivery","status":"unsupported"',
    );
    final result = const ReadTimingReducer().reduce(
      ReadTimingTrace.parseJsonLines(source),
    );
    expect(result.pieces.last.stages['delivery']?.status, 'unsupported');
    expect(result.generationMs, isNull);
    // The separately observed piece_delivery event remains valid evidence.
    expect(result.pieces.last.estimatedArrivalMs, 11981);
  });

  test(
    'uses read-level generation wall time when batching prevents attribution',
    () {
      final batched = fixture.replaceFirst(
        '{"format":"ggtts-read-timing/1","ev":"read_end","read_id":"r0","status":"completed","delivered_samples":4517}',
        '{"format":"ggtts-read-timing/1","ev":"piece_stage","read_id":"r0","piece_id":"p0","order":0,"stage":"generate","status":"unsupported"}\n'
            '{"format":"ggtts-read-timing/1","ev":"piece_stage","read_id":"r0","piece_id":"p1","order":1,"stage":"generate","status":"unsupported"}\n'
            '{"format":"ggtts-read-timing/1","ev":"read_end","read_id":"r0","status":"completed","delivered_samples":4517,"generation_ms":2376}',
      );
      final snapshot = const ReadTimingReducer().reduce(
        ReadTimingTrace.parseJsonLines(batched),
      );
      expect(
        snapshot.pieces.every(
          (piece) => piece.stages['generate']?.status == 'unsupported',
        ),
        isTrue,
      );
      expect(snapshot.generationMs, 2376);
      expect(snapshot.toJson()['generation_ms'], 2376);
      expect(snapshot.retainedRtf, closeTo(2376 / 4517, 1e-9));
    },
  );

  test(
    'keeps cancelled delivery evidence without inventing a plan or audio',
    () {
      const partial = '''
{"format":"ggtts-read-timing/1","ev":"read_start","read_id":"partial-1","origin":"read_start","offset_ms":0}
{"format":"ggtts-read-timing/1","ev":"piece_stage","read_id":"partial-1","piece_id":"piece-7","order":0,"stage":"delivery","status":"observed","offset_ms":120}
{"format":"ggtts-read-timing/1","ev":"read_end","read_id":"partial-1","status":"cancelled","delivered_samples":4}
''';
      final read = const ReadTimingReducer().reduce(
        ReadTimingTrace.parseJsonLines(partial),
      );
      expect(read.completion, 'cancelled');
      expect(read.pieces, hasLength(1));
      expect(read.pieces.single.estimatedArrivalMs, 120);
      expect(read.pieces.single.plannedArrival.status, 'unsupported');
      expect(read.pieces.single.retainedMs, isNull);
      expect(read.pieces.single.shortageMs, isNull);
    },
  );

  test('rejects missing or double-counted sample ranges', () {
    final broken = fixture.replaceFirst(
      '"kind":"retained","start":0,"end":3660',
      '"kind":"retained","start":1,"end":3660',
    );
    expect(
      () => const ReadTimingReducer().reduce(
        ReadTimingTrace.parseJsonLines(broken),
      ),
      throwsA(isA<ReadTimingFormatException>()),
    );
  });

  test('rejects mixed read ids and unsupported versions', () {
    expect(
      () => ReadTimingTrace.parseJsonLines(
        fixture.replaceFirst(
          '"read_id":"r0","piece_id":"p0"',
          '"read_id":"r1","piece_id":"p0"',
        ),
      ),
      throwsA(isA<ReadTimingFormatException>()),
    );
    expect(
      () => ReadTimingTrace.parseJsonLines(
        fixture.replaceFirst('ggtts-read-timing/1', 'ggtts-read-timing/2'),
      ),
      throwsA(isA<ReadTimingFormatException>()),
    );
  });
}
