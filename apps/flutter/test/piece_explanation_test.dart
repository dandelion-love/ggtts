import 'dart:convert';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/piece_explanation.dart';
import 'package:ggtts_app/read_timing.dart';

import 'read_timing_fixture.dart';

void main() {
  test('a partial plan, overlap or gap cannot verify a source range', () {
    Map span(int start, int end) => {
      'source_span': {'start_char': start, 'end_char': end},
    };
    expect(verifiedPieceCoverage([span(0, 2), span(2, 5)], 5), isTrue);
    expect(verifiedPieceCoverage([span(0, 2), span(3, 5)], 5), isFalse);
    expect(verifiedPieceCoverage([span(0, 2), span(1, 5)], 5), isFalse);
    expect(verifiedPieceCoverage([span(0, 2)], 5), isFalse);
    expect(verifiedPieceCoverage([span(0, 2)], null), isFalse);
  });

  test('preserves legacy wire keys and both callback controls', () {
    for (final delay in [0, 100]) {
      final trace = annotatedTwoPieceTrace.replaceAll(
        '11981',
        '${11981 + delay}',
      );
      final snapshot = const ReadTimingReducer()
          .reduce(ReadTimingTrace.parseJsonLines(trace))
          .toJson();
      final last = (snapshot['pieces'] as List).last as Map;
      expect((last['stages'] as Map).keys, unorderedEquals(['delivery']));
      final fields = explainTimingPiece(snapshot, 1, verifiedSpan: false);
      expect(fields['Estimated shortage'], '${857 + delay} ms');
      expect(fields['Piece ready'], 'Unknown');
      expect(fields['Callback'], 'Unknown');
      expect(fields['Playback head'], 'Unknown');
    }
  });

  Map<String, String> control({
    int decode = 20,
    int wait = 5,
    int pending = 20,
    bool observed = true,
  }) {
    final snapshot = <String, Object?>{
      'pieces': [
        {
          'piece_id': '1',
          'order': 1,
          'sample_rate': 1000,
          'source_span': {'start_char': 2, 'end_char': 6},
          'ranges': [
            {'kind': 'retained', 'start': 0, 'end': 800},
            {'kind': 'extra_hold', 'start': 800, 'end': 1300},
          ],
          'stages': {
            'decode': {
              'offset_ms': 100,
              'duration_ms': decode,
              'status': 'observed',
            },
            'ordered_wait': {
              'offset_ms': 100 + decode,
              'duration_ms': wait,
              'status': 'observed',
            },
            'piece_ready': {
              'offset_ms': 100 + decode + wait,
              'status': 'observed',
            },
          },
        },
      ],
      'output_observations': [
        {'order': 0, 'piece_id': '0', 'cursor_frames': 9000},
        {
          'order': 1,
          'piece_id': '1',
          'paused': false,
          'fifo_pending_frames': 0,
          'written_frames': 800,
          'accepted_frames': 800,
          'cursor_frames': observed ? 800 - pending : null,
          'track_pending_frames': observed ? pending : null,
        },
        {'order': null, 'piece_id': null, 'cursor_frames': 9001},
      ],
      'input': 'private sentinel',
    };
    return explainTimingPiece(
      jsonDecode(jsonEncode(snapshot)),
      0,
      verifiedSpan: true,
    );
  }

  test('decode delay and ordered waiting move different boundaries', () {
    final base = control();
    expect(base['Piece ready'], '125 ms');
    expect(base['Extra hold'], '500 ms');
    expect(base.values, contains('[2, 6)'));
    expect(jsonEncode(base), isNot(contains('sentinel')));
    final slow = control(decode: 120);
    expect(slow['Decode'], '100–220 ms (120 ms)');
    expect(slow['Ordered wait'], '220–225 ms (5 ms)');
    final blocked = control(wait: 105);
    expect(blocked['Decode'], base['Decode']);
    expect(blocked['Ordered wait'], '120–225 ms (105 ms)');
    expect(blocked['Piece ready'], slow['Piece ready']);
    expect(blocked['Output queue'], base['Output queue']);
  });

  test('empty queue is an observation, missing cursors stay unknown', () {
    final base = control(),
        empty = control(pending: 0),
        unknown = control(observed: false);
    expect(base['Output queue'], 'Audio queued');
    expect(empty['Output queue'], 'Empty at observation');
    expect(empty['Playback head'], '800 frames');
    expect(empty['Piece ready'], base['Piece ready']);
    expect(unknown['Output queue'], 'Unknown');
    expect(unknown['Playback head'], 'Unknown');
    expect(unknown['Written to track'], '800 frames');
  });
}
