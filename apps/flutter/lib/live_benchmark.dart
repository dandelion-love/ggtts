import 'dart:convert';
import 'dart:math' as math;

import 'l10n/app_localizations.dart';
import 'l10n/app_localizations_en.dart';
import 'playback_timeline.dart';
import 'delivery_estimate.dart';
import 'read_timing.dart';

/// The live-read benchmark (#1017): one versioned profile, read through the
/// app's normal live read, scored on what a listener hears.
const liveBenchmarkProfileAsset = 'assets/benchmark/live-read-1.json';
const liveBenchmarkProfileSchema = 'ggtts-benchmark-profile/1';
const liveBenchmarkReportFormat = 'ggtts-live-benchmark/1';

class LiveBenchmarkText {
  const LiveBenchmarkText(this.id, this.size, this.text);
  final String id;
  final int size;
  final String text;
}

class LiveBenchmarkProfile {
  const LiveBenchmarkProfile({
    required this.id,
    required this.textsSha256,
    required this.textsSource,
    required this.modelId,
    required this.warmup,
    required this.order,
    required this.render,
  });

  final String id;
  final String textsSha256;
  final String textsSource;
  final String modelId;
  final LiveBenchmarkText warmup;

  /// The measured reads, in the order they are read.
  final List<LiveBenchmarkText> order;

  /// Render settings the profile reads with; empty means the release defaults.
  final Map<String, Object?> render;

  static LiveBenchmarkProfile parse(String json) {
    final data = jsonDecode(json);
    if (data is! Map || data['schema'] != liveBenchmarkProfileSchema) {
      throw const FormatException('Not a ggtts-benchmark-profile/1 file');
    }
    final texts = <String, LiveBenchmarkText>{};
    for (final t in data['texts'] as List) {
      final m = t as Map;
      final id = m['id'] as String;
      if (texts.containsKey(id)) throw FormatException('Text $id twice');
      texts[id] = LiveBenchmarkText(id, m['size'] as int, m['text'] as String);
    }
    LiveBenchmarkText pick(Object? id) =>
        texts[id] ?? (throw FormatException('Unknown text $id'));
    final order = [for (final id in data['order'] as List) pick(id)];
    if (order.length != texts.length || order.toSet().length != texts.length) {
      throw const FormatException('The order must name every text once');
    }
    return LiveBenchmarkProfile(
      id: data['id'] as String,
      textsSha256: data['texts_sha256'] as String,
      textsSource: data['texts_source'] as String,
      modelId: (data['model'] as Map)['id'] as String,
      warmup: pick(data['warmup']),
      order: List.unmodifiable(order),
      render: Map<String, Object?>.unmodifiable(data['render'] as Map),
    );
  }
}

/// Returns the bundled source only when both stable profile pins match a
/// saved report. A reused fixture ID alone must never substitute new text.
LiveBenchmarkProfile? profileForLiveReport(
  LiveBenchmarkProfile? profile,
  Map<String, Object?> report,
) =>
    profile != null &&
        report['profile_id'] == profile.id &&
        report['texts_sha256'] == profile.textsSha256
    ? profile
    : null;

/// One measured read, from its delivery timings: the same numbers the read
/// chart draws. Silence is unplanned waiting after first audio (planned holds
/// at punctuation are not silence); RTF is generation time over audio.
class LiveRead {
  const LiveRead({
    required this.id,
    required this.size,
    required this.completed,
    this.audioMs,
    this.firstAudioMs,
    this.silenceMs,
    this.longestGapMs,
    this.rtf,
    this.timingTraceJsonl,
    this.timingSnapshot,
    this.attempt,
    this.timingUnavailableReason,
  });

  factory LiveRead.of(
    LiveBenchmarkText text,
    List<DeliveryTiming> deliveries, {
    required bool completed,
    String? timingTraceJsonl,
    Map<String, int?> appClockMs = const {},
    int? attempt,
    String? timingUnavailableReason,
  }) {
    if (!completed || deliveries.isEmpty) {
      return LiveRead(
        id: text.id,
        size: text.size,
        completed: false,
        timingTraceJsonl: timingTraceJsonl,
        timingSnapshot: _snapshot(timingTraceJsonl, null, appClockMs),
        attempt: attempt,
        timingUnavailableReason: timingUnavailableReason,
      );
    }
    final model = DeliveryEstimate.of(deliveries);
    final generation = deliveries.fold<int>(0, (a, d) => a + d.waitMs);
    final audio = model.audioMs;
    final rtf = _canonicalRtf(audio > 0 ? generation / audio : null);
    return LiveRead(
      id: text.id,
      size: text.size,
      completed: true,
      audioMs: audio,
      firstAudioMs: model.firstAudioMs,
      silenceMs: model.waitMs,
      longestGapMs: model.pieces.fold<int>(0, (a, p) => math.max(a, p.waitMs)),
      rtf: rtf,
      timingTraceJsonl: timingTraceJsonl,
      timingSnapshot: _snapshot(timingTraceJsonl, rtf, appClockMs),
      attempt: attempt,
      timingUnavailableReason: timingUnavailableReason,
    );
  }

  final String id;
  final int size;
  final bool completed;
  final int? audioMs, firstAudioMs, silenceMs, longestGapMs;
  final double? rtf;
  final String? timingTraceJsonl;
  final Map<String, Object?>? timingSnapshot;
  final int? attempt;
  final String? timingUnavailableReason;
  String get timingTraceStatus => timingTraceJsonl == null
      ? 'unavailable'
      : timingSnapshot == null
      ? 'invalid'
      : 'captured';

  Map<String, Object?> toJson() => {
    'id': id,
    if (attempt != null) 'attempt': attempt,
    'size': size,
    'completed': completed,
    'audio_ms': audioMs,
    'first_audio_ms': firstAudioMs,
    'silence_ms': silenceMs,
    'longest_gap_ms': longestGapMs,
    'rtf': rtf,
    'timing_trace_status': timingTraceStatus,
    if (timingUnavailableReason != null)
      'timing_unavailable_reason': timingUnavailableReason,
    if (timingTraceJsonl != null) 'timing_trace_jsonl': timingTraceJsonl,
    if (timingSnapshot != null) 'timing_snapshot': timingSnapshot,
  };

  static LiveRead fromJson(Map m) => LiveRead(
    id: m['id'] as String,
    size: m['size'] as int,
    completed: m['completed'] as bool,
    audioMs: m['audio_ms'] as int?,
    firstAudioMs: m['first_audio_ms'] as int?,
    silenceMs: m['silence_ms'] as int?,
    longestGapMs: m['longest_gap_ms'] as int?,
    rtf: _canonicalRtf((m['rtf'] as num?)?.toDouble()),
    timingTraceJsonl: m['timing_trace_jsonl'] as String?,
    timingSnapshot: m['timing_snapshot'] is Map
        ? Map<String, Object?>.from(m['timing_snapshot'] as Map)
        : null,
    attempt: m['attempt'] as int?,
    timingUnavailableReason: m['timing_unavailable_reason'] as String?,
  );
}

double? _canonicalRtf(double? value) =>
    value == null ? null : double.parse(value.toStringAsFixed(3));

/// Rebuild and verify a saved trace before opening it. This uses the same
/// rounded RTF precision carried in the report row and catches stale snapshots.
ReadTimingSnapshot readTimingSnapshotFromSavedRead(LiveRead read) {
  final jsonl = read.timingTraceJsonl;
  final saved = read.timingSnapshot;
  if (jsonl == null || saved == null) {
    throw const ReadTimingFormatException('saved read has no timing trace');
  }
  final savedAppClock = saved['app_clock_ms'];
  final snapshot = const ReadTimingReducer().reduce(
    ReadTimingTrace.parseJsonLines(jsonl),
    legacyRtf: read.rtf,
    appClockMs: savedAppClock is Map
        ? Map<String, int?>.from(savedAppClock)
        : const {},
  );
  final expected = Map<String, Object?>.from(saved);
  if (expected['legacy_rtf'] is num) {
    expected['legacy_rtf'] = _canonicalRtf(
      (expected['legacy_rtf'] as num).toDouble(),
    );
  }
  if (jsonEncode(snapshot.toJson()) != jsonEncode(expected)) {
    throw const ReadTimingFormatException(
      'saved timing snapshot does not match its trace',
    );
  }
  return snapshot;
}

Map<String, Object?>? _snapshot(
  String? jsonl,
  double? legacyRtf,
  Map<String, int?> appClockMs,
) {
  if (jsonl == null || jsonl.trim().isEmpty) return null;
  try {
    return const ReadTimingReducer()
        .reduce(
          ReadTimingTrace.parseJsonLines(jsonl),
          legacyRtf: legacyRtf,
          appClockMs: appClockMs,
        )
        .toJson();
  } on ReadTimingFormatException {
    return null;
  }
}

double? _median(Iterable<num?> values) {
  final v = values.whereType<num>().map((x) => x.toDouble()).toList()..sort();
  if (v.isEmpty) return null;
  final mid = v.length ~/ 2;
  return v.length.isOdd ? v[mid] : (v[mid - 1] + v[mid]) / 2;
}

/// Per size, the medians the details view lists: silence (median and worst
/// longest gap, median and worst total), RTF, first audio.
List<LiveSizeScore> liveSizeScores(List<LiveRead> reads) {
  final bySize = <int, List<LiveRead>>{};
  for (final r in reads) {
    bySize.putIfAbsent(r.size, () => []).add(r);
  }
  return [
    for (final size in bySize.keys.toList()..sort())
      LiveSizeScore.of(size, bySize[size]!),
  ];
}

class LiveSizeScore {
  const LiveSizeScore({
    required this.size,
    required this.reads,
    this.longestGapMedianMs,
    this.longestGapWorstMs,
    this.silenceMedianMs,
    this.silenceWorstMs,
    this.rtfMedian,
    this.firstAudioMedianMs,
  });

  factory LiveSizeScore.of(int size, List<LiveRead> reads) {
    final done = reads.where((r) => r.completed).toList();
    int? worst(Iterable<int?> v) {
      final x = v.whereType<int>();
      return x.isEmpty ? null : x.reduce(math.max);
    }

    int? round(double? v) => v?.round();
    return LiveSizeScore(
      size: size,
      reads: reads.length,
      longestGapMedianMs: round(_median(done.map((r) => r.longestGapMs))),
      longestGapWorstMs: worst(done.map((r) => r.longestGapMs)),
      silenceMedianMs: round(_median(done.map((r) => r.silenceMs))),
      silenceWorstMs: worst(done.map((r) => r.silenceMs)),
      rtfMedian: _median(done.map((r) => r.rtf)),
      firstAudioMedianMs: round(_median(done.map((r) => r.firstAudioMs))),
    );
  }

  final int size, reads;
  final int? longestGapMedianMs, longestGapWorstMs;
  final int? silenceMedianMs, silenceWorstMs, firstAudioMedianMs;
  final double? rtfMedian;

  Map<String, Object?> toJson() => {
    'size': size,
    'reads': reads,
    'longest_gap_median_ms': longestGapMedianMs,
    'longest_gap_worst_ms': longestGapWorstMs,
    'silence_median_ms': silenceMedianMs,
    'silence_worst_ms': silenceWorstMs,
    'rtf_median': rtfMedian == null
        ? null
        : double.parse(rtfMedian!.toStringAsFixed(3)),
    'first_audio_median_ms': firstAudioMedianMs,
  };
}

/// Thermal readings the report records: battery temperature in C and Android's
/// thermal status (0 none ... 6 shutdown), where the phone gives them.
class ThermalReading {
  const ThermalReading({this.batteryC, this.status});
  final double? batteryC;
  final int? status;

  /// Android's THERMAL_STATUS_MODERATE (2) or worse: the phone is throttling.
  bool get warning => (status ?? 0) >= 2;

  static ThermalReading fromMap(Map? m) => ThermalReading(
    batteryC: (m?['battery_c'] as num?)?.toDouble(),
    status: m?['status'] as int?,
  );

  Map<String, Object?> toJson() => {'battery_c': batteryC, 'status': status};
}

String _sec(int? ms) => ms == null ? '-' : (ms / 1000).toStringAsFixed(1);

/// Translate known capture reasons at presentation, preserving report data.
String liveTraceReason(
  AppLocalizations text,
  String reason,
) => switch (reason) {
  "Boundary streaming owns this read; timing trace unavailable." =>
    text.readerTraceBoundary,
  "Evidence streaming owns this read; timing trace unavailable." =>
    text.readerTraceEvidence,
  "Timing capture requires a cancellable render. Plan progress remains available." =>
    text.readerTraceNeedsCancelProgress,
  "Frame streaming is unsupported by the timing observer; using the normal frame renderer." =>
    text.readerTraceFrame,
  "Timing capture requires a cancellable render; using the normal renderer." =>
    text.readerTraceNeedsCancel,
  "Timing observer unavailable; using the normal renderer." =>
    text.readerTraceObserverUnavailable,
  _ => reason,
};

/// The details view's text for a `ggtts-live-benchmark/1` report.
String liveBenchmarkDetails(
  Map<String, Object?> report, {
  AppLocalizations? strings,
}) {
  final text = strings ?? AppLocalizationsEn();
  final device = report['device'];
  final thermal = report['thermal'];
  final reads = [
    for (final r in (report['reads'] as List? ?? const []))
      LiveRead.fromJson(r as Map),
  ];
  String temp(Object? m) {
    final t = ThermalReading.fromMap(m is Map ? m : null);
    final value = text.readerBenchmarkThermalValue(
      t.batteryC?.toStringAsFixed(1) ?? '-',
    );
    final status = t.status;
    return status == null
        ? value
        : text.readerBenchmarkThermalStatus(value, status);
  }

  String traceStatus(Object? status) => switch (status) {
    null => text.readerTraceNotRecorded,
    'captured' => text.readerTraceCaptured,
    'unavailable' => text.readerBenchmarkUnavailable,
    'invalid' => text.readerTraceInvalidShort,
    'complete' => text.readerTraceComplete,
    'incomplete' => text.readerTraceIncomplete,
    'partial' => text.readerTracePartial,
    _ => '$status',
  };

  String trace(LiveRead read) {
    final status = traceStatus(read.timingTraceStatus);
    final reason = read.timingUnavailableReason;
    return reason == null
        ? status
        : '$status · ${liveTraceReason(text, reason)}';
  }

  final model = device is Map ? device['model'] : null;
  final chip = device is Map ? device['soc_model'] : null;
  final lines = <String>[
    text.readerBenchmarkReportProfile(
      '${report['profile_id']}',
      '${report['profile_schema']}',
    ),
    text.readerBenchmarkReportDevice(
      '${model ?? text.readerBenchmarkUnknownDevice}${chip == null ? '' : ' · $chip'}',
    ),
    text.readerBenchmarkReportApp('${report['app_revision']}'),
    text.readerBenchmarkReportTraces(
      traceStatus(report['timing_trace_status']),
    ),
    if (thermal is Map) ...[
      text.readerBenchmarkThermalRange(
        temp(thermal['start']),
        temp(thermal['end']),
      ),
      text.readerBenchmarkThermalWarning(
        thermal['warning'] == true
            ? text.readerBenchmarkYes
            : text.readerBenchmarkNo,
      ),
    ],
    text.readerBenchmarkCompleted(
      reads.where((r) => r.completed).length,
      reads.length,
    ),
    '',
    text.readerBenchmarkTimingLimits,
    text.readerBenchmarkSizeLegend,
    for (final s in liveSizeScores(reads))
      '${s.size}: ${_sec(s.longestGapMedianMs)} [${_sec(s.longestGapWorstMs)}] · '
          '${_sec(s.silenceMedianMs)} [${_sec(s.silenceWorstMs)}] · '
          '${s.rtfMedian?.toStringAsFixed(2) ?? '-'} · ${_sec(s.firstAudioMedianMs)}',
    '',
    text.readerBenchmarkReadLegend,
    for (final r in reads)
      r.completed
          ? text.readerBenchmarkReadCompleted(
              r.id,
              _sec(r.longestGapMs),
              _sec(r.silenceMs),
              r.rtf?.toStringAsFixed(2) ?? '-',
              _sec(r.firstAudioMs),
              trace(r),
            )
          : text.readerBenchmarkReadFailed(r.id, trace(r)),
  ];
  return lines.join('\n');
}
