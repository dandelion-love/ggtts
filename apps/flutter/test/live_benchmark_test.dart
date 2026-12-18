import 'package:ggtts_app/delivery_estimate.dart';

import 'dart:convert';
import 'dart:io';

import 'package:crypto/crypto.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/live_benchmark.dart';
import 'package:ggtts_app/l10n/app_localizations_zh.dart';
import 'package:ggtts_app/playback_timeline.dart';

import 'package:ggtts_app/read_timing.dart';

import 'read_timing_fixture.dart';

void main() {
  final profileJson = File(liveBenchmarkProfileAsset).readAsStringSync();

  test('localized benchmark view leaves stable machine report data', () {
    final report = <String, Object?>{
      'profile_id': 'live-read-1',
      'profile_schema': 'ggtts-benchmark-profile/1',
      'device': {'model': 'SM-X710', 'soc_model': 'SM8550'},
      'app_revision': 'test-rev',
      'timing_trace_status': 'incomplete',
      'thermal': {
        'start': {'battery_c': 29.2, 'status': 0},
        'end': {'battery_c': 31.4, 'status': 1},
        'warning': false,
      },
    };
    final original = jsonEncode(report);
    final localized = liveBenchmarkDetails(
      report,
      strings: AppLocalizationsZhHantHk(),
    );
    expect(localized, contains('裝置 SM-X710 · SM8550'));
    expect(localized, contains('計時記錄：未完成'));
    expect(localized, contains('開始時 29.2 °C，熱狀態 0'));
    expect(jsonEncode(report), original);
    expect(liveBenchmarkDetails(report), contains('Timing traces: incomplete'));
  });

  test('the shipped profile reads every fixture text once, in its order', () {
    final profile = LiveBenchmarkProfile.parse(profileJson);
    expect(profile.id, 'live-read-1');
    expect(profile.modelId, 'hk-cantonese-1.7b');
    expect(profile.order, hasLength(24));
    expect(profile.order.map((t) => t.size).toSet(), {
      15,
      20,
      25,
      30,
      60,
      100,
      150,
      240,
    });
    expect(profile.render, isEmpty);
    // The same fixture device_flows.py checks it against (load_profile).
    final fixture = File(
      '../../crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json',
    ).readAsBytesSync();
    expect(profile.textsSha256, sha256.convert(fixture).toString());
    final items = {
      for (final i in jsonDecode(utf8.decode(fixture)) as List)
        (i as Map)['id']: i,
    };
    for (final t in profile.order) {
      expect(t.text, items[t.id]!['text']);
      expect(t.size, items[t.id]!['target']);
    }
  });

  test('a profile that skips or repeats a text is refused', () {
    final data = jsonDecode(profileJson) as Map;
    final order = List.of(data['order'] as List);
    data['order'] = [...order.skip(1), order[1]];
    expect(
      () => LiveBenchmarkProfile.parse(jsonEncode(data)),
      throwsFormatException,
    );
  });

  test('saved reports reopen only against the matching pinned text source', () {
    final profile = LiveBenchmarkProfile.parse(profileJson);
    expect(
      profileForLiveReport(profile, {
        'profile_id': profile.id,
        'texts_sha256': profile.textsSha256,
      }),
      same(profile),
    );
    expect(
      profileForLiveReport(profile, {
        'profile_id': profile.id,
        'texts_sha256': 'different-source-with-same-fixture-ids',
      }),
      isNull,
    );
  });

  test('a read is scored as the read chart draws it', () {
    const text = LiveBenchmarkText('hk-030-a', 30, 'x');
    // Pieces of 4 s, 3 s and 3 s arriving at 2 s, 7 s and 8 s: the second
    // waits 1 s after the first ends at 6 s; the third plays on at 10 s.
    final read = LiveRead.of(text, const [
      DeliveryTiming(2000, 4000),
      DeliveryTiming(5000, 3000),
      DeliveryTiming(1000, 3000),
    ], completed: true);
    expect(read.firstAudioMs, 2000);
    expect(read.silenceMs, 1000);
    expect(read.longestGapMs, 1000);
    expect(read.audioMs, 10000);
    expect(read.rtf, closeTo(0.8, 1e-9));
    expect(
      LiveRead.fromJson(jsonDecode(jsonEncode(read.toJson()))).silenceMs,
      1000,
    );
  });

  test('a saved read with repeating RTF reopens after report round-trip', () {
    const trace = '''
{"format":"ggtts-read-timing/1","ev":"read_start","read_id":"repeat-rtf","origin":"read_start","offset_ms":0}
{"format":"ggtts-read-timing/1","ev":"piece_plan","read_id":"repeat-rtf","piece_id":"0","order":0,"chars":1,"planned_arrival":{"kind":"estimated","offset_ms":3}}
{"format":"ggtts-read-timing/1","ev":"piece_stage","read_id":"repeat-rtf","piece_id":"0","order":0,"stage":"generate","status":"observed","duration_ms":1}
{"format":"ggtts-read-timing/1","ev":"piece_delivery","read_id":"repeat-rtf","piece_id":"0","order":0,"offset_ms":3,"frames":1,"stop":"eos","decoded_samples":3,"decoded_sample_rate":1000,"trim_lead_samples":0,"trim_tail_samples":0,"sample_rate":1000,"delivered_samples":3,"ranges":[{"kind":"retained","start":0,"end":3}]}
{"format":"ggtts-read-timing/1","ev":"read_end","read_id":"repeat-rtf","status":"completed","delivered_samples":3}
''';
    final text = const LiveBenchmarkText('hk-015-a', 15, 'fixture');
    final original = LiveRead.of(
      text,
      const [DeliveryTiming(1, 3)],
      completed: true,
      timingTraceJsonl: trace,
      attempt: 1,
    );
    expect(original.rtf, 0.333);
    final saved = LiveRead.fromJson(
      jsonDecode(jsonEncode(original.toJson())) as Map,
    );
    expect(saved.timingTraceStatus, 'captured');
    expect(
      readTimingSnapshotFromSavedRead(saved).toJson(),
      original.timingSnapshot,
    );
    final oldPrecisionJson = Map<String, Object?>.from(saved.toJson());
    oldPrecisionJson['timing_snapshot'] = {
      ...saved.timingSnapshot!,
      'legacy_rtf': 1 / 3,
    };
    final oldPrecision = LiveRead.fromJson(oldPrecisionJson);
    expect(readTimingSnapshotFromSavedRead(oldPrecision).legacyRtf, 0.333);
  });

  test('a mismatched saved snapshot is rejected before charting', () {
    final read = LiveRead.of(
      const LiveBenchmarkText('hk-015-a', 15, 'fixture'),
      const [DeliveryTiming(1, 3)],
      completed: true,
      timingTraceJsonl: annotatedTwoPieceTrace,
      attempt: 1,
    );
    expect(readTimingSnapshotFromSavedRead(read).toJson(), read.timingSnapshot);
    final wrong = LiveRead.fromJson({
      ...read.toJson(),
      'timing_snapshot': {...read.timingSnapshot!, 'read_id': 'another-read'},
    });
    expect(
      () => readTimingSnapshotFromSavedRead(wrong),
      throwsA(isA<ReadTimingFormatException>()),
    );
  });
  test('unavailable timing reason survives a saved benchmark row', () {
    final row = LiveRead(
      id: 'hk-015-a',
      size: 15,
      completed: true,
      timingUnavailableReason:
          'Frame streaming is unsupported by the timing observer.',
    );
    final restored = LiveRead.fromJson(
      jsonDecode(jsonEncode(row.toJson())) as Map,
    );
    expect(restored.timingTraceStatus, 'unavailable');
    expect(restored.timingUnavailableReason, contains('Frame streaming'));
    expect(
      liveBenchmarkDetails({
        'profile_id': 'live-read-1',
        'profile_schema': liveBenchmarkProfileSchema,
        'reads': [restored.toJson()],
      }),
      contains('Frame streaming is unsupported'),
    );
  });

  test('a planned hold is not silence, and a failed read has no numbers', () {
    const text = LiveBenchmarkText('hk-030-a', 30, 'x');
    final held = LiveRead.of(text, const [
      DeliveryTiming(1000, 2000),
      DeliveryTiming(2500, 2000, holdMs: 500),
    ], completed: true);
    expect(held.silenceMs, 0);
    final failed = LiveRead.of(text, const [
      DeliveryTiming(1000, 2000),
    ], completed: false);
    expect(failed.completed, isFalse);
    expect(failed.rtf, isNull);
  });

  test('piece message hold is accepted only when verified and in bounds', () {
    expect(
      embeddedHoldAfterMsFromMessage(
        {'embeddedHoldAfterMs': 500}['embeddedHoldAfterMs'],
        2000,
      ),
      500,
    );
    expect(embeddedHoldAfterMsFromMessage(null, 2000), isNull);
    expect(embeddedHoldAfterMsFromMessage(-1, 2000), isNull);
    expect(embeddedHoldAfterMsFromMessage(2001, 2000), isNull);
    expect(embeddedHoldAfterMsFromMessage('500', 2000), isNull);
  });

  test('embedded hold is counted once and late delivery leaves a gap', () {
    const text = LiveBenchmarkText('fixture', 1, 'x');
    final read = LiveRead.of(text, const [
      DeliveryTiming(7464, 3660, embeddedHoldAfterMs: 500),
      DeliveryTiming(4517, 857),
    ], completed: true);
    expect(read.audioMs, 4517);
    expect(read.silenceMs, 857);
    expect(read.longestGapMs, 857);
    final chart = DeliveryEstimate.of(const [
      DeliveryTiming(7464, 3660, embeddedHoldAfterMs: 500),
      DeliveryTiming(4517, 857),
    ]);
    expect(chart.pieces.last.holdMs, 500);
    expect(chart.pieces.last.playStartMs, 11981);
    expect(chart.playEndMs, 12838);
  });

  test('legacy benchmark rows load without fabricated timing evidence', () {
    final old = LiveRead.fromJson({
      'id': 'hk-030-a',
      'size': 30,
      'completed': true,
      'audio_ms': 9000,
      'first_audio_ms': 3000,
      'silence_ms': 0,
      'longest_gap_ms': 0,
      'rtf': 0.8,
    });
    expect(old.timingTraceJsonl, isNull);
    expect(old.timingSnapshot, isNull);
    expect(old.timingTraceStatus, 'unavailable');
    expect(old.toJson()['completed'], isTrue);
  });

  test(
    'the details view names the profile, device, temperatures and reads',
    () {
      final reads = [
        LiveRead(
          id: 'hk-015-a',
          size: 15,
          completed: true,
          audioMs: 3000,
          firstAudioMs: 2500,
          silenceMs: 0,
          longestGapMs: 0,
          rtf: 0.9,
        ),
        LiveRead(
          id: 'hk-015-b',
          size: 15,
          completed: true,
          audioMs: 3000,
          firstAudioMs: 3500,
          silenceMs: 1200,
          longestGapMs: 800,
          rtf: 1.1,
        ),
        const LiveRead(id: 'hk-240-a', size: 240, completed: false),
      ];
      final text = liveBenchmarkDetails({
        'profile_id': 'live-read-1',
        'profile_schema': liveBenchmarkProfileSchema,
        'app_revision': 'abc1234',
        'device': {'model': 'SM-F946W', 'soc_model': 'SM8550'},
        'thermal': {
          'start': {'battery_c': 31.5, 'status': 0},
          'end': {'battery_c': 38.0, 'status': 2},
          'warning': true,
        },
        'reads': [for (final r in reads) r.toJson()],
      });
      expect(
        text.split('\n').first,
        'Profile live-read-1 (ggtts-benchmark-profile/1)',
      );
      expect(text, contains('Device SM-F946W · SM8550'));
      expect(
        text,
        contains(
          'Battery at start 31.5 C, thermal status 0, at end 38.0 C, thermal status 2',
        ),
      );
      expect(text, contains('Thermal warning during the run: yes'));
      expect(text, contains('2 of 3 reads complete'));
      // Named apart from the size ladder's handoff-based first audio.
      expect(
        text,
        contains(
          'First piece: stream start to the first piece (model load excluded).',
        ),
      );
      expect(text, isNot(contains('first audio')));
      // Size 15: gap median 0.4 [0.8], silence 0.6 [1.2], RTF 1.00, first 3.0.
      expect(text, contains('15: 0.4 [0.8] · 0.6 [1.2] · 1.00 · 3.0'));
      expect(text, contains('hk-240-a: did not complete'));
    },
  );
}
