import 'dart:convert';
import 'dart:io';

import 'package:crypto/crypto.dart';
import 'package:ggtts_app/read_timing.dart';

Future<void> main() async {
  final events = _events();
  final traceText = _jsonl(events);
  final trace = ReadTimingTrace.parseJsonLines(traceText);
  final expected = const ReadTimingReducer()
      .reduce(trace, legacyRtf: 0.73)
      .toJson();
  final temp = await Directory.systemTemp.createTemp('ggtts-timing-replay-');
  try {
    final bundle = Directory('${temp.path}/bundle')..createSync();
    final out = Directory('${temp.path}/out');
    final catalog = {
      'format': 'ggtts-public-fixture-catalog/1',
      'profile_id': 'test-profile',
      'source_sha256': 'a' * 64,
      'fixtures': {
        'hk-100-b': {
          'language': 'zh-HK',
          'kind': 'public_cantonese_read',
          'source': 'public-fixture#hk-100-b',
          'nominal_size': 98,
          'actual_length': 98,
          'planned_spans': null,
        },
      },
    };
    final catalogBytes = utf8.encode(
      '${const JsonEncoder.withIndent('  ').convert(catalog)}\n',
    );
    final traceBytes = utf8.encode(traceText);
    await File('${bundle.path}/catalog.json').writeAsBytes(catalogBytes);
    await File('${bundle.path}/gate.jsonl').writeAsBytes(traceBytes);
    final manifest = _manifest(catalogBytes, traceBytes, expected);
    await _writeJson(File('${bundle.path}/manifest.json'), manifest);

    final cli = File('apps/flutter/tool/replay_read_timing.dart').absolute.path;
    final first = await _run(cli, bundle, out);
    if (first.exitCode != 0)
      throw StateError('no-op replay failed: ${first.stderr}');
    final report = jsonDecode(
      await File('${out.path}/fold5-gate1-hk-100-b.json').readAsString(),
    ) as Map;
    final pieces = report['snapshot']['pieces'] as List;
    final gap = pieces[1] as Map;
    _expect(gap['deadline_ms'] == 11124, 'deadline: ${gap['deadline_ms']}');
    _expect(
      gap['estimated_arrival_ms'] == 11981,
      'arrival: ${gap['estimated_arrival_ms']}',
    );
    _expect(gap['shortage_ms'] == 857, 'shortage: ${gap['shortage_ms']}');
    final svg = await File('${out.path}/fold5-gate1-hk-100-b.svg')
        .readAsString();
    _expect(svg.contains('deadline 11124 ms'), 'SVG omits deadline');
    _expect(svg.contains('arrival 11981 ms'), 'SVG omits arrival');
    _expect(svg.contains('shortage 857 ms'), 'SVG omits shortage');
    _expect(
      report['snapshot']['presentation'] == 'unknown',
      'fabricated presentation',
    );
    final detail = await File('${out.path}/fold5-gate1-hk-100-b.html')
        .readAsString();
    _expect(
      detail.contains('Deadline') && detail.contains('11124 ms'),
      'detail table omits deadline',
    );
    _expect(
      detail.contains('11981 ms') && detail.contains('857 ms'),
      'detail table omits arrival or shortage',
    );
    _expect(
      detail.contains('Run gate: fail'),
      'detail report conflates run gate and read completion',
    );
    final outputManifest = jsonDecode(
      await File('${out.path}/replay-manifest.json').readAsString(),
    ) as Map;
    final outputPayloads = outputManifest['payloads'] as Map;
    _expect(
      outputPayloads.containsKey('fold5-gate1-hk-100-b.svg'),
      'output manifest omits SVG',
    );
    _expect(
      outputPayloads.containsKey('index.html'),
      'output manifest omits overview',
    );
    _expect(
      outputPayloads['fold5-gate1-hk-100-b.svg'] ==
          sha256.convert(utf8.encode(svg)).toString(),
      'output manifest has the wrong SVG hash',
    );
    final secondOut = Directory('${temp.path}/out-noop');
    final second = await _run(cli, bundle, secondOut);
    if (second.exitCode != 0) throw StateError('second no-op replay failed');
    final report2 = await File('${secondOut.path}/fold5-gate1-hk-100-b.json')
        .readAsString();
    _expect(
      report2 ==
          await File('${out.path}/fold5-gate1-hk-100-b.json').readAsString(),
      'no-op changed the JSON report',
    );
    _expect(
      await File('${secondOut.path}/replay-manifest.json').readAsString() ==
          await File('${out.path}/replay-manifest.json').readAsString(),
      'no-op changed the replay manifest',
    );

    // Plant +100 ms at the second arrival and refresh the payload hash. The app
    // snapshot stays pinned, so replay must reject the moved plotted boundary.
    final delayed = _events()
      ..[7] = {..._events()[7], 'offset_ms': 12081}
      ..[8] = {..._events()[8], 'offset_ms': 12081};
    final delayedBytes = utf8.encode(_jsonl(delayed));
    await File('${bundle.path}/gate.jsonl').writeAsBytes(delayedBytes);
    final changed = _manifest(catalogBytes, delayedBytes, expected);
    await _writeJson(File('${bundle.path}/manifest.json'), changed);
    final planted = await _run(
      cli,
      bundle,
      Directory('${temp.path}/out-planted'),
    );
    _expect(
      planted.exitCode != 0,
      'planted boundary change passed after refreshing hash',
    );
    _expect(
      planted.stderr.toString().contains('app and offline snapshot differ'),
      'unexpected planted failure',
    );

    // A lead-only plant moves estimated retained-sample estimate by 3 s while preserving the
    // callback time, retained duration and retained RTF.
    final base = _events();
    final withLead = _events();
    withLead[4] = {
      ...withLead[4],
      'delivered_samples': 6660,
      'ranges': [
        {'kind': 'lead', 'start': 0, 'end': 3000},
        {'kind': 'retained', 'start': 3000, 'end': 6660},
      ],
    };
    withLead[9] = {...withLead[9], 'delivered_samples': 6677};

    final baseSnapshot = const ReadTimingReducer().reduce(
      ReadTimingTrace.parseJsonLines(_jsonl(base)),
      legacyRtf: 0.73,
    );
    final leadSnapshot = const ReadTimingReducer().reduce(
      ReadTimingTrace.parseJsonLines(_jsonl(withLead)),
      legacyRtf: 0.73,
    );
    _expect(
      leadSnapshot.estimatedRetainedSampleMs ==
          baseSnapshot.estimatedRetainedSampleMs! + 3000,
      'lead did not move retained-sample estimate by 3 s',
    );
    _expect(
      leadSnapshot.retainedAudioMs == baseSnapshot.retainedAudioMs,
      'lead changed retained audio',
    );
    _expect(
      leadSnapshot.retainedRtf == baseSnapshot.retainedRtf,
      'lead changed retained RTF',
    );
    stdout.writeln(
      'timing replay fixture passed: 857 ms, no-op, hash-refreshed delay rejection, lead onset',
    );
  } finally {
    await temp.delete(recursive: true);
  }
}

List<Map<String, Object?>> _events() => [
  {
    'format': 'ggtts-read-timing/1',
    'ev': 'read_start',
    'read_id': 'r0',
    'origin': 'render_start',
    'offset_ms': 0,
  },
  {
    'format': 'ggtts-read-timing/1',
    'ev': 'piece_plan',
    'read_id': 'r0',
    'piece_id': 'p0',
    'order': 0,
    'chars': 81,
    'planned_arrival': {'kind': 'unsupported'},
  },
  {
    'format': 'ggtts-read-timing/1',
    'ev': 'piece_stage',
    'read_id': 'r0',
    'piece_id': 'p0',
    'stage': 'generate',
    'status': 'observed',
    'duration_ms': 100,
  },
  {
    'format': 'ggtts-read-timing/1',
    'ev': 'piece_stage',
    'read_id': 'r0',
    'piece_id': 'p0',
    'stage': 'delivery',
    'status': 'observed',
    'offset_ms': 7464,
  },
  {
    'format': 'ggtts-read-timing/1',
    'ev': 'piece_delivery',
    'read_id': 'r0',
    'piece_id': 'p0',
    'order': 0,
    'offset_ms': 7464,
    'frames': 1,
    'stop': 'eos',
    'sample_rate': 1000,
    'delivered_samples': 3660,
    'ranges': [
      {'kind': 'lead', 'start': 0, 'end': 0},
      {'kind': 'retained', 'start': 0, 'end': 3660},
    ],
  },
  {
    'format': 'ggtts-read-timing/1',
    'ev': 'piece_plan',
    'read_id': 'r0',
    'piece_id': 'p1',
    'order': 1,
    'chars': 17,
    'planned_arrival': {'kind': 'unsupported'},
  },
  {
    'format': 'ggtts-read-timing/1',
    'ev': 'piece_stage',
    'read_id': 'r0',
    'piece_id': 'p1',
    'stage': 'generate',
    'status': 'observed',
    'duration_ms': 20,
  },
  {
    'format': 'ggtts-read-timing/1',
    'ev': 'piece_stage',
    'read_id': 'r0',
    'piece_id': 'p1',
    'stage': 'delivery',
    'status': 'observed',
    'offset_ms': 11981,
  },
  {
    'format': 'ggtts-read-timing/1',
    'ev': 'piece_delivery',
    'read_id': 'r0',
    'piece_id': 'p1',
    'order': 1,
    'offset_ms': 11981,
    'frames': 1,
    'stop': 'eos',
    'sample_rate': 1000,
    'delivered_samples': 17,
    'ranges': [
      {'kind': 'retained', 'start': 0, 'end': 17},
    ],
  },
  {
    'format': 'ggtts-read-timing/1',
    'ev': 'read_end',
    'read_id': 'r0',
    'status': 'completed',
    'delivered_samples': 3677,
  },
];

String _jsonl(List<Map<String, Object?>> events) =>
    '${events.map(jsonEncode).join('\n')}\n';

Map<String, Object?> _manifest(
  List<int> catalog,
  List<int> trace,
  Map<String, Object?> snapshot,
) => {
  'format': 'ggtts-read-timing-bundle/1',
  'profile_id': 'test-profile',
  'catalog_file': 'catalog.json',
  'payloads': {
    'catalog.json': sha256.convert(catalog).toString(),
    'gate.jsonl': sha256.convert(trace).toString(),
  },
  'runs': [
    {
      'device': 'fold5',
      'attempt': 'gate1',
      'device_model': 'fixture',
      'app_revision': 'app-rev',
      'native_revision': 'native-rev',
      'native_artifact_sha256': {'libggtts_ffi.so': 'b' * 64},
      'decoder': 'fixture-decoder',
      'model_identity': 'fixture-model',
      'seed': 'not_set',
      'settings_sha256': 'c' * 64,
      'profile_sha256': 'd' * 64,
      'clock_units': {
        'event_offset': 'ms since read_start',
        'sample_ranges': 'samples at declared sample_rate',
      },
      'thermal': {'status': 'fixture'},
      'timeouts': {'whole_run_limit_seconds': 1},
      'run_completion': 'completed',
      'metadata_complete': true,
      'metadata_missing': [],
      'gate_status': 'fail',
      'gate_passed': false,
    },
  ],
  'reads': [
    {
      'device': 'fold5',
      'attempt': 'gate1',
      'fixture_id': 'hk-100-b',
      'read_id': 'r0',
      'trace_file': 'gate.jsonl',
      'completion': 'completed',
      'legacy_rtf': 0.73,
      'run_gate_status': 'fail',
      'timing_snapshot': snapshot,
    },
  ],
};

Future<void> _writeJson(File file, Object value) => file.writeAsString(
  const JsonEncoder.withIndent('  ').convert(value) + '\n',
);

Future<ProcessResult> _run(String cli, Directory bundle, Directory out) {
  final packages =
      Platform.environment['GGTTS_TEST_PACKAGES'] ??
      '.dart_tool/package_config.json';
  return Process.run(Platform.resolvedExecutable, [
    '--packages=$packages',
    cli,
    '--bundle',
    bundle.path,
    '--out',
    out.path,
  ], workingDirectory: Directory('apps/flutter').absolute.path);
}

void _expect(bool condition, String message) {
  if (!condition) throw StateError(message);
}
