/// Both views require complete, contiguous Unicode-scalar coverage. A valid
/// partial plan does not verify the selection against the whole passage.
bool verifiedPieceCoverage(Iterable<Map> pieces, int? length) {
  if (length == null || pieces.isEmpty) return false;
  var cursor = 0;
  for (final piece in pieces) {
    final span = piece['source_span'];
    if (span is! Map || span['start_char'] != cursor) return false;
    final end = span['end_char'];
    if (end is! int || end <= cursor || end > length) return false;
    cursor = end;
  }
  return cursor == length;
}

// Shared by the Advanced panel and static replay. Accept only a validated
// snapshot and an ordinal. No passage, model path or raw exception is copied.
Map<String, String> explainTimingPiece(
  Map<String, Object?> snapshot,
  int index, {
  required bool verifiedSpan,
  String notApplicable = 'Not applicable',
  String Function(String)? durationLabel,
  String Function(String)? estimateLabel,
  String Function(String)? frameLabel,
}) {
  const unknown = 'Unknown';
  final piece = (snapshot['pieces'] as List)[index] as Map;
  final stages = piece['stages'] as Map;
  String ms(Object? n) => n is int ? '$n ms' : unknown;
  String interval(String name) {
    final stage = stages[name] as Map?;
    if (stage == null || stage['status'] == 'unsupported') return unknown;
    if (stage['status'] == 'not_applicable') return notApplicable;
    final start = stage['offset_ms'], length = stage['duration_ms'];
    final value = start is int && length is int
        ? '$start–${start + length} ms ($length ms)'
        : start is int
        ? ms(start)
        : length is int
        ? durationLabel?.call(ms(length)) ?? '${ms(length)} duration'
        : unknown;
    return stage['status'] == 'estimated'
        ? estimateLabel?.call(value) ?? '$value (estimated)'
        : value;
  }

  final span = verifiedSpan ? piece['source_span'] as Map? : null;
  final rate = piece['sample_rate'];
  final ranges = piece['ranges'] as List;
  String duration(String kind) {
    if (rate is! int || rate <= 0 || ranges.isEmpty) return unknown;
    var samples = 0;
    for (final range in ranges.whereType<Map>()) {
      if (range['kind'] == kind) {
        samples += (range['end'] as int) - (range['start'] as int);
      }
    }
    return ms((samples * 1000 / rate).round());
  }

  final observations = (snapshot['output_observations'] as List? ?? const [])
      .whereType<Map>()
      .where(
        (o) =>
            o['piece_id'] == piece['piece_id'] && o['order'] == piece['order'],
      );
  final output = observations.length == 1 ? observations.single : null;
  String frames(String key) {
    final n = output?[key];
    return n is int ? frameLabel?.call(n.toString()) ?? '$n frames' : unknown;
  }

  final fifo = output?['fifo_pending_frames'];
  final track = output?['track_pending_frames'];
  final idle = output?['paused'];
  final queue = fifo is! int || track is! int || idle is! bool
      ? unknown
      : idle
      ? 'Paused'
      : fifo + track == 0
      ? 'Empty at observation'
      : 'Audio queued';
  return {
    'Source range (zero-based, end excluded)': span == null
        ? unknown
        : '[${span['start_char']}, ${span['end_char']})',
    'Planned arrival (estimated)': ms(
      (piece['planned_arrival'] as Map?)?['offset_ms'],
    ),
    'Estimated deadline': ms(piece['deadline_ms']),
    'Estimated shortage': ms(piece['shortage_ms']),
    'Audio delivered': ms(piece['delivered_audio_ms']),
    'Generation': interval('generate'),
    'Row complete': interval('row_completion'),
    'Decode': interval('decode'),
    'Ordered wait': interval('ordered_wait'),
    'Judge': interval('judge'),
    'Piece ready': interval('piece_ready'),
    'Callback': interval('callback'),
    'Punctuation': duration('normal_punctuation'),
    'Extra hold': duration('extra_hold'),
    'Since first PCM callback': ms(output?['elapsed_ms']),
    'Accepted by FIFO': frames('accepted_frames'),
    'Written to track': frames('written_frames'),
    'Playback head': frames('cursor_frames'),
    'Pending in FIFO': frames('fifo_pending_frames'),
    'Pending on track': frames('track_pending_frames'),
    'Output queue': queue,
  };
}
