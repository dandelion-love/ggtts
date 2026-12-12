import 'dart:convert';
import 'dart:io';

import '../lib/read_timing.dart';
import 'sha256.dart';

/// Offline replay: the same pure Dart reducer used by the Flutter timeline.
/// Usage: dart tool/replay_read_timing.dart --bundle DIR --out DIR
Future<void> main(List<String> args) async {
  try {
    final options = _arguments(args);
    final bundle = Directory(options['bundle']!);
    final out = Directory(options['out']!);
    final manifestFile = File('${bundle.path}/manifest.json');
    final manifestBytes = await manifestFile.readAsBytes();
    final manifest = _object(
      jsonDecode(utf8.decode(manifestBytes)),
      'manifest',
    );
    if (manifest['format'] != 'ggtts-read-timing-bundle/1') {
      throw const FormatException('unsupported bundle format');
    }
    _allowKeys(manifest, const {
      'format',
      'profile_id',
      'texts_source_sha256',
      'catalog_file',
      'payloads',
      'runs',
      'reads',
    }, 'bundle manifest');
    final payloads = _object(manifest['payloads'], 'payloads');
    _validateRuns(manifest['runs']);
    await _verifyPayloads(bundle, payloads);
    await _verifyBundleInventory(bundle, payloads.keys.toSet());
    final catalogFile = _safeFile(bundle, manifest['catalog_file']);
    final catalog = _object(
      jsonDecode(await catalogFile.readAsString()),
      'catalog',
    );
    if (catalog['profile_id'] != manifest['profile_id'] ||
        catalog['source_sha256'] != manifest['texts_source_sha256']) {
      throw const FormatException('catalog and manifest fixture pins differ');
    }
    if (catalog['format'] != 'ggtts-public-fixture-catalog/1') {
      throw const FormatException('unsupported fixture catalog');
    }
    final fixtures = _object(catalog['fixtures'], 'catalog fixtures');
    _validateCatalog(catalog, fixtures);
    final reads = manifest['reads'];
    _validateReadIndex(reads, fixtures, manifest['runs']);
    if (reads is! List || reads.isEmpty)
      throw const FormatException('bundle has no indexed reads');
    if (await out.exists() && !(await out.list().isEmpty)) {
      throw const FormatException('output directory must be empty');
    }
    await out.create(recursive: true);
    final replayed = <Map<String, Object?>>[];
    final seen = <String>{};
    final clocks = <String>{};
    for (final value in reads) {
      final row = _object(value, 'read index entry');
      final device = _safeId(row['device'], 'device');
      final attempt = _safeId(row['attempt'], 'attempt');
      final fixture = _safeId(row['fixture_id'], 'fixture_id');
      final key = '$device/$attempt/$fixture';
      if (!seen.add(key)) throw FormatException('duplicate read: $key');
      if (!fixtures.containsKey(fixture))
        throw FormatException('unknown fixture id: $fixture');
      if (options['device'] != null && options['device'] != device) continue;
      if (options['attempt'] != null && options['attempt'] != attempt) continue;
      if (options['fixture'] != null && options['fixture'] != fixture) continue;
      final traceName = row['trace_file'];
      if (traceName == null) {
        if (row['completion'] == 'completed')
          throw FormatException('completed read has no trace: $key');
        replayed.add({
          ...row,
          'replay_status': 'unavailable',
          'clip_context_status': 'unavailable',
          'snapshot': null,
        });
        continue;
      }
      final traceFile = _safeFile(bundle, traceName);
      if (!payloads.containsKey(traceName))
        throw FormatException('trace not hashed in manifest: $traceName');
      final trace = ReadTimingTrace.parseJsonLines(
        await traceFile.readAsString(),
      );
      _validateTracePrivacy(trace);
      clocks.add(trace.origin);
      if ((row['completion'] == 'completed') !=
          (trace.endStatus == 'completed')) {
        throw const FormatException('completion mismatch');
      }
      if (trace.readId != row['read_id'])
        throw FormatException('read_id mismatch for $key');
      final legacyRtf = (row['legacy_rtf'] as num?)?.toDouble();
      final expected = _object(
        row['timing_snapshot'],
        'app timing_snapshot for $key',
      );
      final appClockMs = _validateSnapshotPrivacy(expected, key);
      final actualWithAppClock = const ReadTimingReducer().reduce(
        trace,
        legacyRtf: legacyRtf,
        appClockMs: appClockMs,
      );
      if (_canonical(actualWithAppClock.toJson()) != _canonical(expected)) {
        throw FormatException('app and offline snapshot differ for $key');
      }
      final snapshot = actualWithAppClock.toJson();
      final context = _clipContext(fixtures[fixture], snapshot);
      replayed.add({
        ...row,
        ...context,
        'replay_status': 'verified',
        'snapshot': snapshot,
      });
      final relativeStem = _readOutputStem(device, attempt, fixture);
      final detailDir = Directory('${out.path}/reads/$device/$attempt')
        ..createSync(recursive: true);
      await File('${detailDir.path}/$fixture.json').writeAsString(
        const JsonEncoder.withIndent('  ')
                .convert({...row, ...context, 'snapshot': snapshot}) +
            '\n',
      );
      await File('${detailDir.path}/$fixture.svg').writeAsString(_svg(row, snapshot));
      await File('${detailDir.path}/$fixture.html')
          .writeAsString(_detailHtml({...row, ...context}, snapshot));
      row['detail_path'] = relativeStem;
      replayed.last['detail_path'] = relativeStem;
    }
    if (clocks.length > 1)
      throw FormatException('incompatible clock origins: ${clocks.join(', ')}');
    if (options['device'] != null ||
        options['attempt'] != null ||
        options['fixture'] != null) {
      if (replayed.isEmpty)
        throw const FormatException('selector matched no read');
    } else {
      final expectedFixtures = fixtures.keys.toSet();
      final groups = <String, Set<String>>{};
      for (final row in reads.cast<Map>()) {
        final group = '${row['device']}/${row['attempt']}';
        groups
            .putIfAbsent(group, () => <String>{})
            .add(row['fixture_id'] as String);
      }
      for (final entry in groups.entries) {
        if (entry.value.length != expectedFixtures.length ||
            !entry.value.containsAll(expectedFixtures)) {
          throw FormatException('incomplete fixture index for ${entry.key}');
        }
      }
    }
    final summary = _summary(replayed);
    await File(
      '${out.path}/device-summary.json',
    ).writeAsString(const JsonEncoder.withIndent('  ').convert(summary) + '\n');
    final outliers = _outliers(replayed);
    await File('${out.path}/outlier-index.json').writeAsString(
      const JsonEncoder.withIndent('  ').convert(outliers) + '\n',
    );
    await File('${out.path}/index.html')
        .writeAsString(_html(replayed, summary));
    await _writeOutputManifest(out, manifestBytes, options);
    stdout.writeln(
      'Replayed ${replayed.length} indexed reads into ${out.path}',
    );
  } on Object catch (error) {
    stderr.writeln('replay_read_timing: $error');
    exitCode = 1;
  }
}

Map<String, String> _arguments(List<String> args) {
  final result = <String, String>{};
  for (var i = 0; i < args.length; i += 2) {
    if (i + 1 >= args.length ||
        !const {
          '--bundle',
          '--out',
          '--device',
          '--attempt',
          '--fixture',
        }.contains(args[i])) {
      throw const FormatException(
        'usage: --bundle DIR --out DIR [--device ID --attempt ID --fixture ID]',
      );
    }
    result[args[i].substring(2)] = args[i + 1];
  }
  if (result['bundle'] == null || result['out'] == null)
    throw const FormatException('bundle and out are required');
  return result;
}

Future<void> _writeOutputManifest(
  Directory out,
  List<int> inputManifest,
  Map<String, String> options,
) async {
  final outputs = <String, Object?>{};
  await for (final entity in out.list(recursive: true, followLinks: false)) {
    if (entity is! File) continue;
    final relative = entity.path
        .substring(out.path.length + 1)
        .replaceAll('\\', '/');
    outputs[relative] = sha256Hex(await entity.readAsBytes());
  }
  final sortedOutputs = Map<String, Object?>.fromEntries(
    outputs.entries.toList()..sort((a, b) => a.key.compareTo(b.key)),
  );
  final report = {
    'format': 'ggtts-read-timing-replay-output/1',
    'input_manifest_sha256': sha256Hex(inputManifest),
    'selection': {
      for (final key in ['device', 'attempt', 'fixture'])
        if (options[key] != null) key: options[key],
    },
    'payloads': sortedOutputs,
  };
  await File('${out.path}/replay-manifest.json')
      .writeAsString(const JsonEncoder.withIndent('  ').convert(report) + '\n');
}

void _validateTracePrivacy(ReadTimingTrace trace) {
  const common = {'format', 'ev', 'read_id'};
  const eventKeys = {
    'read_start': {...common, 'origin', 'offset_ms'},
    'piece_plan': {
      ...common,
      'piece_id',
      'order',
      'chars',
      'planned_arrival',
      'source_span',
    },
    'piece_stage': {
      ...common,
      'piece_id',
      'order',
      'stage',
      'status',
      'offset_ms',
      'duration_ms',
    },
    'piece_delivery': {
      ...common,
      'piece_id',
      'order',
      'offset_ms',
      'frames',
      'stop',
      'decoded_samples',
      'decoded_sample_rate',
      'trim_lead_samples',
      'trim_tail_samples',
      'sample_rate',
      'delivered_samples',
      'ranges',
    },
    'read_end': {
      ...common,
      'status',
      'delivered_samples',
      'generation_ms',
    },
  };
  for (final event in trace.events) {
    final kind = event['ev'];
    final allowed = eventKeys[kind];
    if (allowed == null) throw const FormatException('unknown native event schema');
    _allowKeys(event, allowed, 'native $kind event');
    if (kind == 'piece_plan') {
      if (event['planned_arrival'] is! Map) {
        throw const FormatException('invalid planned_arrival object');
      }
      _allowKeys(
        event['planned_arrival'] as Map,
        const {'kind', 'offset_ms'},
        'planned_arrival',
      );
      if (event['source_span'] is Map) {
        _allowKeys(event['source_span'] as Map, const {'start_char', 'end_char'}, 'source_span');
      }
    } else if (kind == 'piece_delivery') {
      final ranges = event['ranges'];
      if (ranges is! List) throw const FormatException('invalid native ranges');
      for (final range in ranges) {
        if (range is! Map) throw const FormatException('invalid native range');
        _allowKeys(range, const {'kind', 'start', 'end'}, 'native range');
      }
    }
  }
}

void _allowKeys(Map value, Set<String> allowed, String label) {
  final unexpected = value.keys.map((key) => key.toString()).toSet().difference(allowed);
  if (unexpected.isNotEmpty) {
    throw FormatException('$label contains unsupported fields: ${unexpected.join(', ')}');
  }
}

Map<String, int?> _validateSnapshotPrivacy(Map<String, Object?> snapshot, String label) {
  const fields = {
    'format', 'read_id', 'clock_origin', 'completion', 'presentation',
    'generation_ms', 'retained_audio_ms', 'retained_rtf', 'legacy_rtf',
    'estimated_retained_sample_ms', 'pieces', 'app_clock_origin', 'app_clock_ms',
  };
  _allowKeys(snapshot, fields, 'snapshot for $label');
  const required = {
    'format', 'read_id', 'clock_origin', 'completion', 'presentation',
    'generation_ms', 'retained_audio_ms', 'retained_rtf', 'legacy_rtf',
    'estimated_retained_sample_ms', 'pieces',
  };
  if (!snapshot.keys.toSet().containsAll(required)) {
    throw FormatException('snapshot for $label is missing required fields');
  }
  final hasClock = snapshot.containsKey('app_clock_ms') || snapshot.containsKey('app_clock_origin');
  var appClockMs = const <String, int?>{};
  if (hasClock) {
    if (snapshot['app_clock_origin'] != 'read_tap' || snapshot['app_clock_ms'] is! Map) {
      throw FormatException('invalid app clock metadata for $label');
    }
    final clock = snapshot['app_clock_ms'] as Map;
    const clockKeys = {'tap', 'model_ready', 'first_software_callback'};
    _allowKeys(clock, clockKeys, 'app clock for $label');
    if (!clock.keys.toSet().containsAll(clockKeys)) {
      throw FormatException('app clock for $label is incomplete');
    }
    for (final entry in clock.entries) {
      if (entry.value != null && entry.value is! int) {
        throw FormatException('invalid app clock value for $label');
      }
    }
    appClockMs = Map<String, int?>.from(clock);
  }
  if (snapshot['pieces'] is! List) throw FormatException('snapshot pieces are invalid for $label');
  for (final value in snapshot['pieces'] as List) {
    if (value is! Map) throw FormatException('snapshot piece is invalid for $label');
    _allowKeys(value, const {
      'piece_id', 'order', 'characters', 'source_span', 'planned_arrival', 'stages',
      'frames', 'stop', 'sample_rate', 'delivered_samples', 'ranges', 'deadline_ms',
      'estimated_arrival_ms', 'reserve_ms', 'shortage_ms', 'retained_ms',
      'delivered_audio_ms', 'decoded_samples', 'decoded_sample_rate',
      'trim_lead_samples', 'trim_tail_samples',
    }, 'snapshot piece for $label');
    if (value['source_span'] is Map) {
      _allowKeys(value['source_span'] as Map, const {'start_char', 'end_char'}, 'snapshot source_span');
    }
    if (value['planned_arrival'] is Map) {
      _allowKeys(value['planned_arrival'] as Map, const {'status', 'offset_ms', 'duration_ms'}, 'snapshot planned_arrival');
    }
    if (value['stages'] is! Map) throw FormatException('snapshot stages are invalid for $label');
    for (final stage in (value['stages'] as Map).entries) {
      if (!const {'generate', 'decode', 'judge', 'trim', 'ordered_wait', 'row_completion', 'delivery'}.contains(stage.key)) {
        throw FormatException('unknown snapshot stage for $label');
      }
      if (stage.value is! Map) throw FormatException('snapshot stage is invalid for $label');
      _allowKeys(stage.value as Map, const {'status', 'offset_ms', 'duration_ms'}, 'snapshot stage');
    }
    if (value['ranges'] is! List) throw FormatException('snapshot ranges are invalid for $label');
    for (final range in value['ranges'] as List) {
      if (range is! Map) throw FormatException('snapshot range is invalid for $label');
      _allowKeys(range, const {'kind', 'start', 'end'}, 'snapshot range');
    }
  }
  return appClockMs;
}

void _validateCatalog(
  Map<String, Object?> catalog,
  Map<String, Object?> fixtures,
) {
  _allowKeys(catalog, const {'format', 'profile_id', 'source_sha256', 'fixtures'}, 'catalog');
  if (catalog['source_sha256'] is! String ||
      !RegExp(r'^[0-9a-f]{64}$').hasMatch(catalog['source_sha256'] as String)) {
    throw const FormatException('catalog has no pinned public-source digest');
  }
  for (final entry in fixtures.entries) {
    final fixture = _object(entry.value, 'fixture ${entry.key}');
    _allowKeys(fixture, const {
      'language', 'kind', 'source', 'nominal_size', 'actual_length', 'text',
      'text_sha256', 'span_index', 'planned_spans',
    }, 'fixture ${entry.key}');
    final text = fixture['text'];
    if (text is! String ||
        fixture['language'] != 'zh-HK' ||
        fixture['kind'] != 'public_cantonese_read' ||
        fixture['span_index'] != 'unicode_scalar_end_exclusive_identity' ||
        fixture['actual_length'] != text.runes.length ||
        fixture['text_sha256'] != sha256Hex(utf8.encode(text))) {
      throw FormatException(
        'invalid pinned public fixture context: ${entry.key}',
      );
    }
  }
}

Map<String, Object?> _clipContext(
  Object? fixtureValue,
  Map<String, Object?> snapshot,
) {
  final fixture = fixtureValue is Map ? fixtureValue : const {};
  final text = fixture['text'];
  final pieces =
      (snapshot['pieces'] as List? ?? const []).whereType<Map>().toList()
        ..sort((a, b) => (a['order'] as int).compareTo(b['order'] as int));
  final spans = <Map>[];
  var cursor = 0;
  var valid = text is String && pieces.isNotEmpty;
  for (final piece in pieces) {
    final span = piece['source_span'];
    if (span is! Map ||
        span['start_char'] is! int ||
        span['end_char'] is! int ||
        span['start_char'] != cursor ||
        span['end_char'] <= cursor ||
        span['end_char'] > (text is String ? text.runes.length : 0)) {
      valid = false;
      break;
    }
    spans.add({
      'piece_id': piece['piece_id'],
      'start_char': span['start_char'],
      'end_char': span['end_char'],
    });
    cursor = span['end_char'] as int;
  }
  valid = valid && text is String && cursor == text.runes.length;
  return {
    'clip_context_status': valid ? 'verified' : 'highlight_unavailable',
    'fixture_context': fixture,
    'verified_planned_spans': valid ? spans : null,
  };
}

void _validateRuns(Object? value) {
  if (value is! List || value.isEmpty) {
    throw const FormatException('bundle has no run metadata');
  }
  const required = {
    'device',
    'attempt',
    'device_model',
    'app_revision',
    'native_revision',
    'native_artifact_sha256',
    'decoder',
    'model_identity',
    'seed',
    'settings_sha256',
    'profile_sha256',
    'clock_units',
    'thermal',
    'timeouts',
    'run_completion',
    'gate_status',
    'gate_passed',
    'metadata_complete',
    'metadata_missing',
    'voice_identity',
  };
  const allowed = {...required, 'report_unavailable'};
  const timeoutKeys = {
    'whole_run_base_limit_seconds',
    'whole_run_limit_seconds',
    'cool_down_per_flow_limit_seconds',
  };
  for (final item in value) {
    final run = _object(item, 'run metadata');
    _allowKeys(run, allowed, 'run metadata');
    final missingKeys = required.difference(run.keys.toSet());
    if (missingKeys.isNotEmpty) {
      throw FormatException(
        'run metadata is missing: ${missingKeys.join(', ')}',
      );
    }
    _safeId(run['device'], 'run device');
    _safeId(run['attempt'], 'run attempt');
    final model = run['device_model'];
    if (model is! String || !RegExp(r'^[A-Za-z0-9][A-Za-z0-9 ._()+-]{0,63}$').hasMatch(model)) {
      throw const FormatException('invalid device model metadata');
    }
    for (final key in ['app_revision', 'native_revision']) {
      final revision = run[key];
      if (revision != null && (revision is! String || !RegExp(r'^[0-9a-f]{7,64}$').hasMatch(revision))) {
        throw FormatException('invalid $key metadata');
      }
    }
    for (final key in ['decoder', 'model_identity', 'voice_identity']) {
      final identity = run[key];
      if (identity != null) _safeId(identity, key);
    }
    final artifacts = run['native_artifact_sha256'];
    if (artifacts is! Map) throw const FormatException('native artifact digests must be an object');
    for (final entry in artifacts.entries) {
      if (entry.key is! String || !RegExp(r'^[A-Za-z0-9_.+-]+$').hasMatch(entry.key as String) ||
          entry.value is! String || !RegExp(r'^[0-9a-f]{64}$').hasMatch(entry.value as String)) {
        throw const FormatException('invalid native artifact digest metadata');
      }
    }
    for (final key in ['settings_sha256', 'profile_sha256']) {
      final hash = run[key];
      if (hash != null && (hash is! String || !RegExp(r'^[0-9a-f]{64}$').hasMatch(hash))) {
        throw FormatException('invalid $key metadata');
      }
    }
    final seed = run['seed'];
    if (seed != null) {
      if (seed is! Map) throw const FormatException('invalid story seed metadata');
      _allowKeys(seed, const {'kind', 'value', 'source'}, 'story seed metadata');
      final seedValue = seed['value'];
      final unknownExactSeed = seed['source'] == 'unknown_exact_seed_is_not_story_salt';
      if (seed['kind'] != 'story_seed_salt' ||
          (unknownExactSeed ? seedValue != null :
            (seedValue != '' && (seedValue is! String || !RegExp(r'^[0-9a-f]{64}$').hasMatch(seedValue)))) ||
          !const {'render_document', 'render_document_sha256', 'core_default_empty_salt', 'unknown_exact_seed_is_not_story_salt'}.contains(seed['source'])) {
        throw const FormatException('invalid or unredacted story seed metadata');
      }
    }
    final clockUnits = _object(run['clock_units'], 'clock units');
    _allowKeys(clockUnits, const {'event_offset', 'sample_ranges'}, 'clock units');
    if (clockUnits['event_offset'] != 'ms since read_start' ||
        clockUnits['sample_ranges'] != 'samples at declared sample_rate') {
      throw const FormatException('unsupported clock units');
    }
    final timeouts = _object(run['timeouts'], 'timeouts');
    _allowKeys(timeouts, timeoutKeys, 'timeouts');
    final thermal = run['thermal'];
    if (thermal != null) {
      final readings = _object(thermal, 'thermal metadata');
      _allowKeys(readings, const {'start', 'end', 'warning'}, 'thermal metadata');
      if (readings['warning'] != null && readings['warning'] is! bool) {
        throw const FormatException('invalid thermal warning metadata');
      }
      for (final side in readings.values.whereType<Map>()) {
        _allowKeys(side, const {'battery_c', 'status'}, 'thermal reading');
      }
    }
    if (run['run_completion'] is! String || !const {'completed', 'incomplete'}.contains(run['run_completion']) ||
        run['metadata_complete'] is! bool || run['gate_passed'] is! bool && run['gate_passed'] != null ||
        run['gate_status'] != null && !const {'pass', 'fail'}.contains(run['gate_status']) ||
        run['metadata_missing'] is! List || (run['report_unavailable'] != null && run['report_unavailable'] is! bool)) {
      throw const FormatException('invalid run verdict metadata');
    }
    if (run['run_completion'] == 'completed' &&
        run['metadata_complete'] != true) {
      throw FormatException(
        'completed run has incomplete metadata: ${run['device']}/${run['attempt']}',
      );
    }
  }
}

Map<String, Object?> _object(Object? value, String label) {
  if (value is! Map) throw FormatException('$label must be an object');
  return Map<String, Object?>.from(value);
}

Future<void> _verifyPayloads(
  Directory bundle,
  Map<String, Object?> payloads,
) async {
  for (final entry in payloads.entries) {
    final file = _safeFile(bundle, entry.key);
    final expected = entry.value;
    if (expected is! String || !RegExp(r'^[0-9a-f]{64}$').hasMatch(expected)) {
      throw FormatException('invalid sha256 for ${entry.key}');
    }
    final digest = sha256Hex(await file.readAsBytes());
    if (digest != expected)
      throw FormatException('sha256 mismatch: ${entry.key}');
  }
}

Future<void> _verifyBundleInventory(
  Directory bundle,
  Set<String> payloads,
) async {
  final expected = {...payloads, 'manifest.json'};
  await for (final entity in bundle.list(recursive: true, followLinks: false)) {
    if (await FileSystemEntity.type(entity.path, followLinks: false) ==
        FileSystemEntityType.link) {
      throw FormatException('bundle contains a symbolic link: ${entity.path}');
    }
    if (entity is! File) continue;
    final relative = entity.path
        .substring(bundle.path.length + 1)
        .replaceAll('\\', '/');
    if (!expected.contains(relative))
      throw FormatException('unlisted bundle payload: $relative');
  }
}

File _safeFile(Directory base, Object? name) {
  if (name is! String ||
      name.isEmpty ||
      name.contains('\\') ||
      name.startsWith('/') ||
      name.split('/').contains('..')) {
    throw FormatException('unsafe bundle path: $name');
  }
  return File('${base.path}/$name');
}

String _safeId(Object? value, String label) {
  if (value is! String ||
      !RegExp(r'^[A-Za-z0-9][A-Za-z0-9._-]*$').hasMatch(value) ||
      value.contains('..')) {
    throw FormatException('invalid $label');
  }
  return value;
}

String _readOutputStem(String device, String attempt, String fixture) =>
    'reads/$device/$attempt/$fixture';

String _canonical(Object? value) => jsonEncode(_sort(value));
Object? _sort(Object? value) {
  if (value is Map) {
    final keys = value.keys.map((key) => key.toString()).toList()..sort();
    return {for (final key in keys) key: _sort(value[key])};
  }
  if (value is List) return value.map(_sort).toList();
  return value;
}

Map<String, Object?> _summary(List<Map<String, Object?>> reads) {
  final byDevice = <String, List<Map<String, Object?>>>{};
  for (final read in reads) {
    byDevice.putIfAbsent(read['device'] as String, () => []).add(read);
  }
  return {
    'format': 'ggtts-read-timing-device-summary/1',
    'devices': {
      for (final entry in byDevice.entries)
        entry.key: {
          'indexed_reads': entry.value.length,
          'completed': entry.value
              .where((r) => r['completion'] == 'completed')
              .length,
          'unavailable': entry.value
              .where((r) => r['replay_status'] == 'unavailable')
              .length,
          'max_shortage_ms': _maxShortage(entry.value),
        },
    },
  };
}

int? _maxShortage(List<Map<String, Object?>> reads) {
  var maximum = 0;
  var found = false;
  for (final read in reads) {
    final snapshot = read['snapshot'];
    if (snapshot is! Map) continue;
    for (final piece in (snapshot['pieces'] as List? ?? const [])) {
      if (piece is Map && piece['shortage_ms'] is int) {
        maximum = piece['shortage_ms'] as int > maximum
            ? piece['shortage_ms'] as int
            : maximum;
        found = true;
      }
    }
  }
  return found ? maximum : null;
}

List<Map<String, Object?>> _outliers(List<Map<String, Object?>> reads) {
  final values = <Map<String, Object?>>[];
  for (final read in reads) {
    final snapshot = read['snapshot'];
    if (snapshot is! Map) continue;
    for (final piece in (snapshot['pieces'] as List? ?? const [])) {
      if (piece is Map &&
          piece['shortage_ms'] is int &&
          (piece['shortage_ms'] as int) > 0) {
        values.add({
          'device': read['device'],
          'attempt': read['attempt'],
          'fixture_id': read['fixture_id'],
          'read_id': read['read_id'],
          'piece_id': piece['piece_id'],
          'deadline_ms': piece['deadline_ms'],
          'arrival_ms': piece['estimated_arrival_ms'],
          'shortage_ms': piece['shortage_ms'],
        });
      }
    }
  }
  values.sort(
    (a, b) => (b['shortage_ms'] as int).compareTo(a['shortage_ms'] as int),
  );
  return values;
}

String _svg(Map<String, Object?> read, Map<String, Object?> snapshot) {
  final pieces = (snapshot['pieces'] as List? ?? const [])
      .whereType<Map>()
      .toList();
  var maxTime = pieces.fold<int>(1, (m, p) {
    final a = p['deadline_ms'] as int? ?? 0;
    final b = p['estimated_arrival_ms'] as int? ?? 0;
    return (a > b ? a : b) > m ? (a > b ? a : b) : m;
  });
  final retainedSampleMs = snapshot['estimated_retained_sample_ms'] as int?;
  if (retainedSampleMs != null && retainedSampleMs > maxTime) {
    maxTime = retainedSampleMs;
  }
  const width = 900.0, left = 210.0, right = 20.0, top = 50.0, rowHeight = 44.0;
  final scale = (width - left - right) / maxTime;
  final height = top + pieces.length * rowHeight + 30;
  final out = StringBuffer(
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 $width $height" role="img" aria-label="Read timing intervals">',
  );
  out.write(
    '<text x="10" y="24">Device ${read['device']} · attempt ${read['attempt']} · fixture ${read['fixture_id']}</text>',
  );
  if (retainedSampleMs != null) {
    out.write(
      '<text x="10" y="42">Estimated retained sample: $retainedSampleMs ms</text>',
    );
  }
  for (var i = 0; i < pieces.length; i++) {
    final p = pieces[i];
    final y = top + i * rowHeight;
    final deadline = p['deadline_ms'] as int?;
    final arrival = p['estimated_arrival_ms'] as int?;
    final shortage = p['shortage_ms'] as int?;
    out.write('<text x="8" y="${y + 16}">piece ${_xml(p['piece_id'])}</text>');
    if (deadline != null) {
      final x = left + deadline * scale;
      out.write(
        '<line x1="$x" y1="$y" x2="$x" y2="${y + 28}" stroke="#255ea8" stroke-width="3"/><text x="${x + 3}" y="${y + 12}">deadline ${deadline} ms</text>',
      );
    }
    if (shortage != null) {
      out.write('<text x="210" y="${y + 30}">shortage ${shortage} ms</text>');
    }
    if (arrival != null) {
      final x = left + arrival * scale;
      out.write(
        '<circle cx="$x" cy="${y + 22}" r="5" fill="#bd4b00"/><text x="${x + 5}" y="${y + 38}">arrival ${arrival} ms</text>',
      );
    }
  }
  return '${out.toString()}</svg>\n';
}

String _detailHtml(Map<String, Object?> read, Map<String, Object?> snapshot) {
  final svgName = '${read['fixture_id']}.svg';
  final pieces = (snapshot['pieces'] as List? ?? const []).whereType<Map>();
  String ms(Object? value) => value is num ? '$value ms' : 'unknown';
  final out = StringBuffer(
    '<!doctype html><meta charset="utf-8"><title>Read timing detail</title><h1>Read timing detail</h1>',
  );
  out.write(
    '<p>Device ${_xml(read['device'])} · attempt ${_xml(read['attempt'])} · fixture ${_xml(read['fixture_id'])}</p>',
  );
  out.write(
    '<p>Language: ${_xml(read['fixture_context'] is Map ? (read['fixture_context'] as Map)['language'] ?? 'unknown' : 'unknown')} · kind: ${_xml(read['fixture_context'] is Map ? (read['fixture_context'] as Map)['kind'] ?? 'unknown' : 'unknown')} · model: ${_xml(read['model_identity'] ?? 'unknown')} · voice: ${_xml(read['voice_identity'] ?? 'unknown')} · decoder: ${_xml(read['decoder'] ?? 'unknown')} · app revision: ${_xml(read['app_revision'] ?? 'unknown')} · native revision: ${_xml(read['native_revision'] ?? 'unknown')} · actual length: ${read['fixture_context'] is Map ? _xml((read['fixture_context'] as Map)['actual_length'] ?? 'unknown') : 'unknown'} scalars</p>',
  );
  out.write(
    '<p>Run verdict: ${_xml(read['run_gate_status'] ?? 'unknown')} · read verdict: ${_xml(read['completion'] ?? 'unknown')} · clip context: ${_xml(read['clip_context_status'] ?? 'unavailable')} · missing values are shown as unknown.</p>',
  );
  final context = read['fixture_context'];
  if (context is Map && context['text'] is String) {
    final passage = context['text'] as String;
    final spanList = read['verified_planned_spans'];
    if (spanList is List && spanList.isNotEmpty) {
      out.write(
        '<label for="piece-select">Highlight piece: </label><select id="piece-select"><option value="all">All planned spans</option>',
      );
      for (var i = 0; i < spanList.length; i++) {
        final span = spanList[i] as Map;
        out.write('<option value="$i">${_xml(span['piece_id'])}</option>');
      }
      out.write('</select><pre class="passage">');
      final runes = passage.runes.toList();
      var cursor = 0;
      for (var i = 0; i < spanList.length; i++) {
        final span = spanList[i] as Map;
        final start = span['start_char'] as int;
        final end = span['end_char'] as int;
        out.write(_xml(String.fromCharCodes(runes.sublist(cursor, start))));
        out.write(
          '<mark data-piece="$i">${_xml(String.fromCharCodes(runes.sublist(start, end)))}</mark>',
        );
        cursor = end;
      }
      out.write(_xml(String.fromCharCodes(runes.sublist(cursor))));
      out.write(
        '</pre><script>const s=document.querySelector("#piece-select");s.addEventListener("change",()=>document.querySelectorAll("mark").forEach(m=>m.classList.toggle("active",s.value==="all"||s.value===m.dataset.piece)));</script><style>mark{background:#ddd}mark.active{background:#ffcc66}.passage{white-space:pre-wrap;font:1.1rem/1.8 sans-serif}</style>',
      );
    } else {
      out.write(
        '<p>Highlight unavailable: native source spans do not verify full passage coverage.</p><pre class="passage">${_xml(passage)}</pre><style>.passage{white-space:pre-wrap;font:1.1rem/1.8 sans-serif}</style>',
      );
    }
  } else {
    out.write('<p>Public fixture passage unavailable.</p>');
  }
  out.write(
    '<p>Read completion: ${_xml(read['completion'])}. Run gate: ${_xml(read['run_gate_status'])}. Clock origin: ${_xml(snapshot['clock_origin'])}. Presentation: ${_xml(snapshot['presentation'])}.</p>',
  );
  out.write(
    '<p>Generation: ${ms(snapshot['generation_ms'])} · retained audio: ${ms(snapshot['retained_audio_ms'])} · retained RTF: ${snapshot['retained_rtf'] ?? 'unknown'} · legacy RTF: ${snapshot['legacy_rtf'] ?? 'unknown'} · earliest retained sample estimate: ${ms(snapshot['estimated_retained_sample_ms'])}</p>',
  );
  out.write(
    '<img src="$svgName" alt="Per-piece timing chart; values are listed in the table below">',
  );
  out.write(
    '<table><thead><tr><th>Piece</th><th>Deadline</th><th>Arrival</th><th>Reserve</th><th>Shortage</th><th>Delivered</th><th>Retained</th><th>Delivery status</th></tr></thead><tbody>',
  );
  for (final piece in pieces) {
    final stages = piece['stages'] is Map ? piece['stages'] as Map : const {};
    final delivery = stages['delivery'] is Map
        ? stages['delivery'] as Map
        : const {};
    out.write(
      '<tr><th>${_xml(piece['piece_id'])}</th><td>${ms(piece['deadline_ms'])}</td><td>${ms(piece['estimated_arrival_ms'])}</td><td>${ms(piece['reserve_ms'])}</td><td>${ms(piece['shortage_ms'])}</td><td>${ms(piece['delivered_audio_ms'])}</td><td>${ms(piece['retained_ms'])}</td><td>${_xml(delivery['status'] ?? 'unknown')}</td></tr>',
    );
  }
  out.write('</tbody></table>');
  return out.toString();
}

String _html(List<Map<String, Object?>> reads, Map<String, Object?> summary) {
  final buffer = StringBuffer(
    '<!doctype html><meta charset="utf-8"><title>Read timing replay</title><h1>Read timing replay</h1><p>Estimated playback and observed events are distinguished in the report; presentation remains unknown unless the source recorded it. Run verdict and read completion are separate. A native piece shortage is not a legacy callback-summary gap.</p><table><thead><tr><th>Device</th><th>Attempt</th><th>Fixture</th><th>Read completion</th><th>Run gate</th><th>Clip context</th><th>Replay</th><th>Model</th><th>Voice</th><th>Decoder</th><th>Retained RTF</th><th>Details</th></tr></thead><tbody>',
  );
  for (final read in reads) {
    final snapshot = read['snapshot'] as Map?;
    final stem = read['detail_path'] as String?;
    buffer.write(
      '<tr><td>${_xml(read['device'])}</td><td>${_xml(read['attempt'])}</td><td>${_xml(read['fixture_id'])}</td><td>${_xml(read['completion'])}</td><td>${_xml(read['run_gate_status'])}</td><td>${_xml(read['clip_context_status'] ?? 'unavailable')}</td><td>${_xml(read['replay_status'])}</td><td>${_xml(read['model_identity'] ?? 'unknown')}</td><td>${_xml(read['voice_identity'] ?? 'unknown')}</td><td>${_xml(read['decoder'] ?? 'unknown')}</td><td>${snapshot?['retained_rtf'] ?? 'unknown'}</td><td>${read['replay_status'] == 'verified' ? '<a href="$stem.html">details</a> · <a href="$stem.json">JSON</a>' : 'unavailable'}</td></tr>',
    );
  }
  return '${buffer.toString()}</tbody></table>';
}

String _xml(Object? value) => (value?.toString() ?? '')
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;');

void _validateReadIndex(
  Object? rowsValue,
  Map<String, Object?> fixtures,
  Object? runsValue,
) {
  if (rowsValue is! List || rowsValue.isEmpty) {
    throw const FormatException('bundle has no indexed reads');
  }
  if (runsValue is! List)
    throw const FormatException('bundle runs are invalid');
  final expected = fixtures.keys.toSet();
  final groups = <String, Set<String>>{};
  final runKeys = <String>{};
  final runByKey = <String, Map<String, Object?>>{};
  final completeRuns = <String>{};
  for (final item in runsValue) {
    final run = _object(item, 'run metadata');
    final key =
        '${_safeId(run['device'], 'device')}/${_safeId(run['attempt'], 'attempt')}';
    if (!runKeys.add(key)) throw FormatException('duplicate run: $key');
    runByKey[key] = run;
    if (run['run_completion'] == 'completed') completeRuns.add(key);
  }
  for (final item in rowsValue) {
    final row = _object(item, 'read index entry');
    _allowKeys(row, const {
      'device', 'attempt', 'fixture_id', 'completion', 'legacy_rtf', 'run_gate_status',
      'trace_status', 'model_identity', 'voice_identity', 'decoder', 'app_revision',
      'native_revision', 'native_artifact_sha256', 'timing_snapshot', 'read_id',
      'trace_file', 'planned_spans', 'span_coverage', 'replay_status',
    }, 'read index entry');
    final device = _safeId(row['device'], 'device');
    final attempt = _safeId(row['attempt'], 'attempt');
    final fixture = _safeId(row['fixture_id'], 'fixture_id');
    if (!expected.contains(fixture))
      throw FormatException('unknown fixture id: $fixture');
    final key = '$device/$attempt';
    final run = runByKey[key]!;
    for (final field in const [
      'run_gate_status', 'model_identity', 'voice_identity', 'decoder',
      'app_revision', 'native_revision', 'native_artifact_sha256',
    ]) {
      final runField = field == 'run_gate_status' ? 'gate_status' : field;
      if (_canonical(row[field]) != _canonical(run[runField])) {
        throw FormatException('read metadata differs from run metadata: $key/$fixture/$field');
      }
    }
    if (!const {'missing', 'completed', 'incomplete'}.contains(row['completion']) ||
        !const {'captured', 'invalid', 'unavailable', 'not_recorded'}.contains(row['trace_status']) ||
        !const {'pending', 'unavailable'}.contains(row['replay_status']) ||
        row['run_gate_status'] != null && !const {'pass', 'fail'}.contains(row['run_gate_status'])) {
      throw FormatException('invalid read verdict metadata: $key/$fixture');
    }
    final rtf = row['legacy_rtf'];
    if (rtf != null && (rtf is! num || rtf is bool || !rtf.isFinite)) {
      throw FormatException('invalid legacy RTF metadata: $key/$fixture');
    }
    if (row['timing_snapshot'] != null) {
      _validateSnapshotPrivacy(_object(row['timing_snapshot'], 'read snapshot'), '$key/$fixture');
    }
    if (row['planned_spans'] != null) {
      final spans = row['planned_spans'];
      if (spans is! List) throw FormatException('invalid planned spans: $key/$fixture');
      for (final span in spans) {
        if (span is! Map) throw FormatException('invalid planned span: $key/$fixture');
        _allowKeys(span, const {'piece_id', 'start_char', 'end_char'}, 'planned span');
      }
    }
    groups.putIfAbsent(key, () => <String>{}).add(fixture);
    if (row['completion'] == 'completed' && row['trace_file'] == null) {
      throw FormatException('completed read has no trace: $key/$fixture');
    }
    if (row['trace_file'] != null) _safeFile(Directory('.'), row['trace_file']);
    if (completeRuns.contains(key) &&
        (row['completion'] != 'completed' || row['trace_file'] == null)) {
      throw FormatException('completed run has incomplete read history: $key');
    }
  }
  if (runKeys.length != groups.length || !runKeys.containsAll(groups.keys)) {
    throw const FormatException('run metadata and read index disagree');
  }
  for (final entry in groups.entries) {
    if (entry.value.length != expected.length ||
        !entry.value.containsAll(expected)) {
      throw FormatException('incomplete fixture index for ${entry.key}');
    }
  }
}
