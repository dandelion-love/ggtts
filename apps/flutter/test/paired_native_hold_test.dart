import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/live_benchmark.dart';
import 'package:ggtts_app/playback_timeline.dart';
import 'package:ggtts_app/delivery_estimate.dart';
import 'package:ggtts_app/read_timing.dart';

void main() {
  test('native paired holds preserve the same residual in app and replay', () {
    final fixture = jsonDecode(
      File('test/fixtures/paired-native-hold/paired-native-hold.json')
          .readAsStringSync(),
    ) as Map;
    expect(
      fixture['producer_commit'],
      'afbe2b852c034e490ff66501225d45161ba5ad73',
    );
    expect(fixture['unexpected_generation_delay_ms'], 1500);
    final observed = <int>[];
    for (final runValue in fixture['runs'] as List) {
      final run = runValue as Map;
      final events = (run['events'] as List).cast<Map>();
      final pcm = events.where((e) => e['event'] == 'pcm').toList();
      final progress = events
          .where((e) => e['event'] == 'progress' && e['kind'] == 1)
          .toList();
      expect(pcm, hasLength(2));
      expect(progress, hasLength(2));
      final deliveries = <DeliveryTiming>[];
      final trace = <Map<String, Object?>>[
        {
          'format': 'ggtts-read-timing/1',
          'ev': 'read_start',
          'read_id': 'paired',
          'origin': 'read_start',
          'offset_ms': 0,
        },
      ];
      var previousOffset = 0;
      for (var i = 0; i < 2; i++) {
        final piece = pcm[i];
        final notice = progress[i];
        final rate = piece['rate'] as int;
        final offset = piece['offset_ms'] as int;
        final count =
            (piece['sample_end'] as int) - (piece['sample_start'] as int);
        final hold = notice['value'] as int;
        expect(notice['index_or_count'], i);
        expect(notice['rate'], rate);
        final durationMs = (count * 1000 / rate).round();
        deliveries.add(
          DeliveryTiming(
            offset - previousOffset,
            durationMs,
            embeddedHoldAfterMs: (hold * 1000 / rate).round(),
          ),
        );
        previousOffset = offset;
        trace.add({
          'format': 'ggtts-read-timing/1',
          'ev': 'piece_plan',
          'read_id': 'paired',
          'piece_id': '$i',
          'order': i,
          'chars': 1,
          'planned_arrival': {'kind': 'unsupported'},
        });
        final speech = (run['speech'] as List)[i] as Map;
        final speechCount =
            (speech['sample_end'] as int) - (speech['sample_start'] as int);
        final ranges = <Map<String, Object?>>[];
        if (i == 0) {
          final speechEnd =
              ((run['speech'] as List)[0] as Map)['sample_end'] as int;
          final punctuation =
              fixture['ordinary_punctuation_gap_samples'] as int;
          ranges.add({'kind': 'retained', 'start': 0, 'end': speechEnd});
          ranges.add({
            'kind': 'normal_punctuation',
            'start': speechEnd,
            'end': speechEnd + punctuation,
          });
          if (hold > 0)
            ranges.add({
              'kind': 'extra_hold',
              'start': speechEnd + punctuation,
              'end': count,
            });
        } else {
          ranges.add({'kind': 'retained', 'start': 0, 'end': count});
        }
        trace.add({
          'format': 'ggtts-read-timing/1',
          'ev': 'piece_delivery',
          'read_id': 'paired',
          'piece_id': '$i',
          'order': i,
          'offset_ms': offset,
          'sample_rate': rate,
          'delivered_samples': count,
          'decoded_samples': speechCount,
          'decoded_sample_rate': rate,
          'trim_lead_samples': 0,
          'trim_tail_samples': 0,
          'ranges': ranges,
        });
      }
      trace.add({
        'format': 'ggtts-read-timing/1',
        'ev': 'read_end',
        'read_id': 'paired',
        'status': 'completed',
        'delivered_samples': run['sample_count'],
      });
      final replay = const ReadTimingReducer().reduce(
        ReadTimingTrace.parseJsonLines(trace.map(jsonEncode).join('\n')),
      );
      final expected = run['pause_holds'] == true ? 780 : 1280;
      final chart = DeliveryEstimate.of(deliveries);
      final live = LiveRead.of(
        const LiveBenchmarkText('paired', 1, 'x'),
        deliveries,
        completed: true,
      );
      expect(chart.waitMs, expected);
      expect(live.silenceMs, expected);
      expect(replay.pieces.last.shortageMs, expected);
      expect(chart.holdMs, run['pause_holds'] == true ? 500 : 0);
      observed.add(expected);
    }
    expect(observed, [1280, 780]);
  });
}
