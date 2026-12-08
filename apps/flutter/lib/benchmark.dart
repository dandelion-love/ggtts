import 'dart:convert';
import 'dart:io';

import 'package:crypto/crypto.dart';

/// A versioned, original passage. Changing the text requires a new ID.
const benchmarkPassageId = 'cantonese-story-1';
const benchmarkPassage =
    '\u5f9e\u524d\u6709\u4e00\u96bb\u5c0f\u72d0\u72f8\uff0c\u4f62\u6bcf\u671d\u90fd\u6703\u5230\u68ee\u6797\u6563\u6b65\u3002'
    '\u6709\u4e00\u65e5\uff0c\u4f62\u898b\u5230\u4e00\u96bb\u5c0f\u9ce5\u4f01\u55ba\u6a39\u4e0a\u5531\u6b4c\u3002'
    '\u72d0\u72f8\u505c\u4f4e\u8173\u6b65\uff0c\u975c\u975c\u5730\u807d\u4f4f\u3002\u5c0f\u9ce5\u5531\u5b8c\u4e4b\u5f8c\uff0c'
    '\u4f62\u54cb\u4e00\u9f4a\u6cbf\u4f4f\u5c0f\u6eaa\u884c\uff0c\u53c8\u898b\u5230\u5f88\u591a\u6f02\u4eae\u7684\u82b1\u3002'
    '\u592a\u967d\u6f38\u6f38\u843d\u5c71\uff0c\u4f62\u54cb\u7d04\u5b9a\u807d\u65e5\u518d\u51fa\u4f86\u898b\u9762\u3002';

String get benchmarkPassageSha256 =>
    sha256.convert(utf8.encode(benchmarkPassage)).toString();

/// A run records failures as well as successes. Wall times include output
/// backpressure and callbacks; software handoff is not audible latency.
Map<String, Object?> benchmarkRun({
  required int index,
  required bool warmup,
  required bool completed,
  required int? readyMs,
  required int? firstOutputMs,
  required int? renderWallUs,
  required int? audioMs,
  required int? readWallMs,
  required bool? modelReused,
  required bool truncated,
  String? error,
}) => {
  'index': index,
  'warmup': warmup,
  'status': completed ? 'complete' : 'incomplete',
  'model_reused': modelReused,
  'model_ready_ms': readyMs,
  'first_software_output_ms': firstOutputMs,
  'render_wall_us': renderWallUs,
  'delivered_audio_ms': audioMs,
  'read_through_drain_ms': readWallMs,
  'render_wall_rtf':
      completed &&
          !truncated &&
          audioMs != null &&
          audioMs > 0 &&
          renderWallUs != null
      ? renderWallUs / (audioMs * 1000)
      : null,
  'audio_duration_truncated': truncated,
  if (error != null) 'error': 'Read did not complete; see the app error.',
};

/// Median over measured, complete runs with the named numeric value.
double? benchmarkMedian(List<Map<String, Object?>> runs, String key) {
  final values =
      runs
          .where((run) => run['warmup'] == false && run['status'] == 'complete')
          .map((run) => run[key])
          .whereType<num>()
          .map((value) => value.toDouble())
          .toList()
        ..sort();
  if (values.isEmpty) return null;
  final mid = values.length ~/ 2;
  return values.length.isOdd
      ? values[mid]
      : (values[mid - 1] + values[mid]) / 2;
}

/// Hash a manually selected local file without including its path in a report.
/// Content URIs and inaccessible files return null rather than an assumed pin.
Future<String?> benchmarkLocalFileSha256(Object? value) async {
  if (value is! String || value.isEmpty || value.startsWith('content:'))
    return null;
  try {
    return (await sha256.bind(File(value).openRead()).first).toString();
  } catch (_) {
    return null;
  }
}

/// Export only known typed controls; arbitrary strings can contain user text,
/// local paths or tokens. Omitted settings mean the report is not a complete
/// reconstruction of a custom configuration.
Map<String, Object?> benchmarkSafeDocument(Map<String, Object?> document) {
  const numeric = {
    'seed',
    'chunk_ceiling',
    'first_chunk_ceiling',
    'top_k',
    'top_p',
    'temperature',
    'repetition_penalty',
    'max_new_tokens',
  };
  const flags = {'split_at_sentence_end'};
  const choices = {
    'scheduler': {'auto', 'sequential', 'overlapped', 'batched'},
    'stream_unit': {'chunk', 'frame', 'frame_all'},
  };
  final raw = document['render'];
  final controls = <String, Object?>{};
  var omitted = false;
  if (raw is Map) {
    for (final entry in raw.entries) {
      final key = entry.key, value = entry.value;
      if (key is String &&
          ((numeric.contains(key) && value is num) ||
              (flags.contains(key) && value is bool) ||
              (choices[key]?.contains(value) ?? false))) {
        controls[key] = value;
      } else {
        omitted = true;
      }
    }
  }
  final output = document['output'];
  final stream = output is Map ? output['stream'] : null;
  return {
    'render': controls,
    'output': {if (stream == 'raw' || stream == 'levelled') 'stream': stream},
    'other_options_omitted':
        omitted || (output is Map && output.keys.any((k) => k != 'stream')),
  };
}
