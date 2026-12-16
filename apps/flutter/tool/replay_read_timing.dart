import 'dart:convert';
import 'dart:io';

import '../lib/output_timing.dart';
import '../lib/read_timing.dart';
import '../lib/piece_explanation.dart';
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
    await _validateCatalog(catalog, fixtures);
    final reads = manifest['reads'];
    _validateReadIndex(reads, fixtures, manifest['runs'], payloads.keys.toSet());
    final runMetadata = <String, Map<String, Object?>>{
      for (final value in (manifest['runs'] as List).cast<Map>())
        '${value['device']}/${value['attempt']}': Map<String, Object?>.from(value),
    };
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
      final explanations = [
        for (var i = 0; i < actualWithAppClock.pieces.length; i++)
          explainTimingPiece(snapshot, i, verifiedSpan: context['clip_context_status'] == 'verified'),
      ];
      final displayRead = {
        'piece_explanations': explanations,
        ...row,
        'device_model': runMetadata['$device/$attempt']?['device_model'],
        ...context,
      };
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
                .convert({...row, ...context, 'snapshot': snapshot, 'piece_explanations': explanations}) +
            '\n',
      );
      await File('${detailDir.path}/$fixture.svg').writeAsString(_svg(displayRead, snapshot));
      await File('${detailDir.path}/$fixture.html')
          .writeAsString(_detailHtml(displayRead, snapshot));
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
        .writeAsString(_html(replayed, summary, runMetadata));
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
  for (final key in ['device', 'attempt']) {
    final value = result[key];
    if (value != null && !RegExp(r'^[a-z0-9]+(?:-[a-z0-9]+)*$').hasMatch(value)) {
      throw FormatException('invalid $key selector');
    }
  }
  final fixture = result['fixture'];
  if (fixture != null && !RegExp(r'^hk-[0-9]{3}-[a-c]$').hasMatch(fixture)) {
    throw const FormatException('invalid fixture selector');
  }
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
    'output_observation': {...common, ...outputTimingFields},
    'read_end': {
      ...common,
      'status',
      'delivered_samples',
      'generation_ms',
    },
  };
  _requirePattern(trace.readId, RegExp(r'^r[0-9]{1,9}$'), 'native read_id');
  for (final event in trace.events) {
    final kind = event['ev'];
    final allowed = eventKeys[kind];
    if (allowed == null) throw const FormatException('unknown native event schema');
    _allowKeys(event, allowed, 'native $kind event');
    _requirePattern(event['read_id'], RegExp(r'^r[0-9]{1,9}$'), 'native event read_id');
      if (event['read_id'] != trace.readId) throw const FormatException('native event read_id mismatch');
    if (kind == 'read_start') {
      if (event['origin'] != 'read_start' || _requireInt(event['offset_ms'], 'read_start offset') != 0) {
        throw const FormatException('invalid native read_start values');
      }
    } else if (kind == 'piece_plan') {
      _requirePattern(event['piece_id'], RegExp(r'^(0|[1-9][0-9]{0,8})$'), 'native piece_id');
      _requireInt(event['order'], 'piece order');
      _requireInt(event['chars'], 'piece characters', minimum: 1);
      final planned = event['planned_arrival'];
      if (planned is! Map) throw const FormatException('invalid planned_arrival object');
      _allowKeys(planned, const {'kind', 'offset_ms'}, 'planned_arrival');
      if (planned['kind'] == 'unsupported') {
        if (planned.length != 1) throw const FormatException('unsupported planned arrival has values');
      } else if (planned['kind'] == 'estimated') {
        _requireInt(planned['offset_ms'], 'planned arrival offset');
      } else {
        throw const FormatException('invalid planned arrival kind');
      }
      if (event['source_span'] is Map) {
        final span = event['source_span'] as Map;
        _allowKeys(span, const {'start_char', 'end_char'}, 'source_span');
        final start = _requireInt(span['start_char'], 'source span start');
        final end = _requireInt(span['end_char'], 'source span end', minimum: 1);
        if (end <= start) throw const FormatException('invalid source span bounds');
      } else if (event.containsKey('source_span')) {
        throw const FormatException('source_span must be an object');
      }
    } else if (kind == 'piece_stage') {
      _requirePattern(event['piece_id'], RegExp(r'^(0|[1-9][0-9]{0,8})$'), 'native piece_id');
      _requireInt(event['order'], 'piece order');
      if (!const {'generate', 'decode', 'judge', 'trim', 'ordered_wait', 'row_completion', 'piece_ready', 'callback', 'delivery'}.contains(event['stage']) ||
          !const {'observed', 'estimated', 'unsupported', 'not_applicable'}.contains(event['status'])) {
        throw const FormatException('invalid native stage or status');
      }
      final hasOffset = event.containsKey('offset_ms');
      final hasDuration = event.containsKey('duration_ms');
      if (hasOffset) _requireInt(event['offset_ms'], 'stage offset');
      if (hasDuration) _requireInt(event['duration_ms'], 'stage duration');
      if (const {'unsupported', 'not_applicable'}.contains(event['status'])) {
        if (hasOffset || hasDuration) throw const FormatException('unsupported stage has values');
      } else if (!hasOffset && !hasDuration) {
        throw const FormatException('measured stage has no value');
      }
    } else if (kind == 'piece_delivery') {
      _requirePattern(event['piece_id'], RegExp(r'^(0|[1-9][0-9]{0,8})$'), 'native piece_id');
      _requireInt(event['order'], 'piece order');
      for (final field in ['offset_ms', 'frames', 'sample_rate', 'delivered_samples']) {
        _requireInt(event[field], 'delivery $field', minimum: field == 'sample_rate' ? 1 : 0);
      }
      for (final field in ['decoded_samples', 'trim_lead_samples', 'trim_tail_samples']) {
        if (event[field] != null) _requireInt(event[field], 'delivery $field');
      }
      if (event['decoded_sample_rate'] != null) {
        _requireInt(event['decoded_sample_rate'], 'decoded sample rate', minimum: 1);
      }
      if (!const {'eos', 'cancelled', 'failed', 'truncated'}.contains(event['stop'])) {
        throw const FormatException('invalid native stop reason');
      }
      final ranges = event['ranges'];
      if (ranges is! List) throw const FormatException('invalid native ranges');
      var cursor = 0;
      for (final range in ranges) {
        if (range is! Map) throw const FormatException('invalid native range');
        _allowKeys(range, const {'kind', 'start', 'end'}, 'native range');
        if (!const {'lead', 'retained', 'normal_punctuation', 'extra_hold'}.contains(range['kind'])) {
          throw const FormatException('invalid native range kind');
        }
        final start = _requireInt(range['start'], 'range start');
        final end = _requireInt(range['end'], 'range end');
        if (start != cursor || end <= start) throw const FormatException('invalid native range bounds');
        cursor = end;
      }
      if (cursor != event['delivered_samples']) throw const FormatException('ranges do not cover delivery');
    } else if (kind == 'read_end') {
      if (!const {'completed', 'cancelled', 'failed'}.contains(event['status'])) {
        throw const FormatException('invalid native terminal status');
      }
      if (event['delivered_samples'] != null) _requireInt(event['delivered_samples'], 'read delivered samples');
      if (event['generation_ms'] != null) _requireInt(event['generation_ms'], 'read generation duration');
    }
  }
  if (trace.events.isEmpty || trace.events.first['ev'] != 'read_start' || trace.events.last['ev'] != 'read_end') {
    throw const FormatException('native trace is missing a read boundary');
  }
}

void _allowKeys(Map value, Set<String> allowed, String label) {
  final unexpected = value.keys.map((key) => key.toString()).toSet().difference(allowed);
  if (unexpected.isNotEmpty) {
    throw FormatException('$label contains unsupported fields: ${unexpected.join(', ')}');
  }
}

void _requirePattern(Object? value, RegExp pattern, String label) {
  if (value is! String || !pattern.hasMatch(value)) throw FormatException('invalid $label');
}

int _requireInt(Object? value, String label, {int minimum = 0, int maximum = 0x7fffffffffffffff}) {
  if (value is! int || value < minimum || value > maximum) throw FormatException('invalid $label');
  return value;
}

void _optionalInt(Object? value, String label, {int minimum = 0, int maximum = 0x7fffffffffffffff}) {
  if (value != null) _requireInt(value, label, minimum: minimum, maximum: maximum);
}

void _optionalNumber(Object? value, String label, {double minimum = 0, double maximum = 1e12}) {
  if (value != null && (value is! num || !value.isFinite || value < minimum || value > maximum)) {
    throw FormatException('invalid $label');
  }
}

Map<String, int?> _validateSnapshotPrivacy(Map<String, Object?> snapshot, String label) {
  const fields = {
    'format', 'read_id', 'clock_origin', 'completion', 'presentation',
    'generation_ms', 'retained_audio_ms', 'retained_rtf', 'legacy_rtf',
    'estimated_retained_sample_ms', 'pieces', 'app_clock_origin', 'app_clock_ms', 'output_observations',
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
  if (snapshot['format'] != 'ggtts-read-timeline/1' ||
      snapshot['clock_origin'] != 'read_start' ||
      snapshot['presentation'] != 'unknown' ||
      !const {'completed', 'cancelled', 'failed', 'incomplete'}.contains(snapshot['completion'])) {
    throw FormatException('invalid snapshot identity or verdict for $label');
  }
  _requirePattern(snapshot['read_id'], RegExp(r'^r[0-9]{1,9}$'), 'snapshot read_id');
  for (final key in ['generation_ms', 'retained_audio_ms', 'estimated_retained_sample_ms']) {
    _optionalInt(snapshot[key], 'snapshot $key');
  }
  for (final key in ['retained_rtf', 'legacy_rtf']) {
    _optionalNumber(snapshot[key], 'snapshot $key', maximum: 1e6);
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
      _optionalInt(entry.value, 'app clock ${entry.key}');
    }
    if (clock['tap'] != 0) throw FormatException('app clock tap must be zero for $label');
    appClockMs = Map<String, int?>.from(clock);
  }
  if (snapshot.containsKey('output_observations')) {
    final output = snapshot['output_observations'];
    if (output is! List) throw FormatException('invalid output observations for $label');
    for (final observation in output) {
      if (observation is! Map) throw FormatException('invalid output observation for $label');
      _allowKeys(observation, outputTimingFields, 'output observation for $label');
      OutputTimingObservation.fromJson(Map<String, Object?>.from(observation));
    }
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
    _requirePattern(value['piece_id'], RegExp(r'^(0|[1-9][0-9]{0,8})$'), 'snapshot piece_id');
    _requireInt(value['order'], 'snapshot piece order');
    _requireInt(value['characters'], 'snapshot piece characters', minimum: 1);
    if (value['source_span'] is Map) {
      final span = value['source_span'] as Map;
      _allowKeys(span, const {'start_char', 'end_char'}, 'snapshot source_span');
      final start = _requireInt(span['start_char'], 'snapshot span start');
      final end = _requireInt(span['end_char'], 'snapshot span end', minimum: 1);
      if (end <= start) throw const FormatException('invalid snapshot span bounds');
    } else if (value.containsKey('source_span')) {
      throw const FormatException('snapshot source_span must be an object');
    }
    if (value['planned_arrival'] is Map) {
      final arrival = value['planned_arrival'] as Map;
      _allowKeys(arrival, const {'status', 'offset_ms', 'duration_ms'}, 'snapshot planned_arrival');
      if (arrival['status'] == 'unsupported') {
        if (arrival.length != 1) throw const FormatException('unsupported snapshot arrival has values');
      } else if (arrival['status'] == 'estimated') {
        _requireInt(arrival['offset_ms'], 'snapshot planned arrival offset');
        _optionalInt(arrival['duration_ms'], 'snapshot planned arrival duration');
      } else {
        throw const FormatException('invalid snapshot planned arrival status');
      }
    } else if (value.containsKey('planned_arrival')) {
      throw const FormatException('snapshot planned_arrival must be an object');
    }
    if (value['stages'] is! Map) throw FormatException('snapshot stages are invalid for $label');
    for (final stage in (value['stages'] as Map).entries) {
      if (!const {'generate', 'decode', 'judge', 'trim', 'ordered_wait', 'row_completion', 'piece_ready', 'callback', 'delivery'}.contains(stage.key)) {
        throw FormatException('unknown snapshot stage for $label');
      }
      if (stage.value is! Map) throw FormatException('snapshot stage is invalid for $label');
      final stageValue = stage.value as Map;
      _allowKeys(stageValue, const {'status', 'offset_ms', 'duration_ms'}, 'snapshot stage');
      if (!const {'observed', 'estimated', 'unsupported', 'not_applicable'}.contains(stageValue['status'])) {
        throw const FormatException('invalid snapshot stage status');
      }
      if (const {'unsupported', 'not_applicable'}.contains(stageValue['status'])) {
        if (stageValue.length != 1) throw const FormatException('unsupported snapshot stage has values');
      } else {
        if (stageValue.containsKey('offset_ms')) _requireInt(stageValue['offset_ms'], 'snapshot stage offset');
        if (stageValue.containsKey('duration_ms')) _requireInt(stageValue['duration_ms'], 'snapshot stage duration');
        if (!stageValue.containsKey('offset_ms') && !stageValue.containsKey('duration_ms')) {
          throw const FormatException('snapshot stage has no measurement');
        }
      }
    }
    if (value['ranges'] is! List) throw FormatException('snapshot ranges are invalid for $label');
    for (final range in value['ranges'] as List) {
      if (range is! Map) throw FormatException('snapshot range is invalid for $label');
      _allowKeys(range, const {'kind', 'start', 'end'}, 'snapshot range');
      if (!const {'lead', 'retained', 'normal_punctuation', 'extra_hold'}.contains(range['kind'])) {
        throw const FormatException('invalid snapshot range kind');
      }
      final start = _requireInt(range['start'], 'snapshot range start');
      final end = _requireInt(range['end'], 'snapshot range end');
      if (end < start) throw const FormatException('invalid snapshot range bounds');
    }
    for (final key in ['frames', 'sample_rate', 'delivered_samples', 'decoded_samples', 'decoded_sample_rate', 'trim_lead_samples', 'trim_tail_samples']) {
      if (value.containsKey(key)) _optionalInt(value[key], 'snapshot $key', minimum: key.contains('sample_rate') ? 1 : 0);
    }
    if (value['stop'] != null && !const {'eos', 'cancelled', 'failed', 'truncated'}.contains(value['stop'])) {
      throw const FormatException('invalid snapshot stop reason');
    }
    for (final key in ['deadline_ms', 'estimated_arrival_ms', 'reserve_ms', 'shortage_ms', 'retained_ms', 'delivered_audio_ms']) {
      _optionalNumber(value[key], 'snapshot $key');
    }
  }
  return appClockMs;
}

Future<void> _validateCatalog(
  Map<String, Object?> catalog,
  Map<String, Object?> fixtures,
) async {
  _allowKeys(catalog, const {'format', 'profile_id', 'source_sha256', 'fixtures'}, 'catalog');
  if (catalog['format'] != 'ggtts-public-fixture-catalog/1' || catalog['profile_id'] != 'live-read-1' ||
      catalog['source_sha256'] is! String ||
      !RegExp(r'^[0-9a-f]{64}$').hasMatch(catalog['source_sha256'] as String)) {
    throw const FormatException('catalog has no pinned public-source digest');
  }
  final appRoot = File.fromUri(Platform.script).parent.parent.path;
  final profileBytes = await File('$appRoot/assets/benchmark/live-read-1.json').readAsBytes();
  final profile = _object(jsonDecode(utf8.decode(profileBytes)), 'pinned profile');
  final repositoryRoot = Directory(appRoot).parent.parent.path;
  if (profile['texts_source'] != 'crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json') {
    throw const FormatException('unsupported public fixture source');
  }
  final publicSourcePath = '${profile['texts_source']}';
  final publicSourceBytes = await File('$repositoryRoot/$publicSourcePath').readAsBytes();
  if (profile['id'] != catalog['profile_id'] || profile['texts_sha256'] != catalog['source_sha256'] ||
      sha256Hex(publicSourceBytes) != catalog['source_sha256']) {
    throw const FormatException('catalog does not match the bundled pinned profile');
  }
  final publicRows = (jsonDecode(utf8.decode(publicSourceBytes)) as List).whereType<Map>().toList();
  final sourceById = {for (final row in publicRows) row['id']: row};
  if (fixtures.isEmpty || !sourceById.keys.toSet().containsAll(fixtures.keys)) {
    throw const FormatException('catalog contains fixture IDs outside the bundled profile');
  }
  for (final entry in fixtures.entries) {
    if (!RegExp(r'^hk-[0-9]{3}-[a-c]$').hasMatch(entry.key)) throw const FormatException('invalid public fixture ID');
    final fixture = _object(entry.value, 'fixture ${entry.key}');
    _allowKeys(fixture, const {
      'language', 'kind', 'source', 'nominal_size', 'actual_length', 'text',
      'text_sha256', 'span_index', 'planned_spans',
    }, 'fixture ${entry.key}');
    final text = fixture['text'];
    final pinned = sourceById[entry.key];
    if (text is! String ||
        pinned is! Map || text != pinned['text'] || fixture['nominal_size'] != pinned['target'] ||
        fixture['language'] != 'zh-HK' ||
        fixture['kind'] != 'public_cantonese_read' ||
        fixture['source'] != 'crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json#${entry.key}' ||
        fixture['span_index'] != 'unicode_scalar_end_exclusive_identity' ||
        fixture['actual_length'] is! int || fixture['actual_length'] != text.runes.length ||
        fixture['nominal_size'] is! int || (fixture['nominal_size'] as int) <= 0 ||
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
  final valid = verifiedPieceCoverage(pieces, text is String ? text.runes.length : null);
  final spans = valid ? [
    for (final piece in pieces)
      {'piece_id': piece['piece_id'], ...piece['source_span'] as Map},
  ] : null;
  return {
    'clip_context_status': valid ? 'verified' : 'highlight_unavailable',
    'fixture_context': fixture,
    'verified_planned_spans': spans,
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
    'host_commit',
    'native_revision',
    'native_revision_source',
    'native_revision_relation',
    'native_build_sha256',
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
    _requirePattern(run['device'], RegExp(r'^[a-z0-9]+(?:-[a-z0-9]+)*$'), 'run device');
    _requirePattern(run['attempt'], RegExp(r'^[a-z0-9]+(?:-[a-z0-9]+)*$'), 'run attempt');
    final model = run['device_model'];
    if (model is! String || !RegExp(r'^(?:SM-[A-Z0-9]{2,16}|[A-Z0-9][A-Z0-9._-]{1,31})$').hasMatch(model)) {
      throw const FormatException('invalid device model metadata');
    }
    for (final key in ['app_revision', 'host_commit', 'native_revision']) {
      final revision = run[key];
      if (revision != null && (revision is! String || !RegExp(r'^[0-9a-f]{40}$').hasMatch(revision))) {
        throw FormatException('invalid $key metadata');
      }
    }
    if (run['decoder'] != null && !const {'ggml', 'litert-cpu', 'litert-gpu', 'litert-gpu-fp16'}.contains(run['decoder'])) {
      throw const FormatException('invalid decoder identity');
    }
    if (run['model_identity'] != null) {
      _requirePattern(run['model_identity'], RegExp(r'^[a-z0-9][a-z0-9._-]{0,127}$'), 'model identity');
    }
    if (run['voice_identity'] != null && !const {'hk_voice_343', 'hk_voice_777'}.contains(run['voice_identity'])) {
      throw const FormatException('invalid voice identity');
    }
    if (!const {'explicit', 'host_commit_assumption', 'unknown'}.contains(run['native_revision_source'])) {
      throw const FormatException('invalid native revision source');
    }
    if ((run['native_revision'] == null) != (run['native_revision_source'] == 'unknown')) {
      throw const FormatException('native revision source disagrees with revision');
    }
    final expectedRelation = run['native_revision'] == null || run['host_commit'] == null
        ? 'unknown'
        : run['native_revision_source'] == 'host_commit_assumption'
        ? 'assumed_host_commit'
        : run['native_revision'] == run['host_commit']
        ? 'matches_host_commit'
        : 'differs_from_host_commit';
    if (run['native_revision_relation'] != expectedRelation) {
      throw const FormatException('native revision relationship is inconsistent');
    }
    final artifacts = run['native_artifact_sha256'];
    if (artifacts is! Map) throw const FormatException('native artifact digests must be an object');
    for (final entry in artifacts.entries) {
      if (entry.key is! String || !RegExp(r'^[A-Za-z0-9_.+-]+\.so$').hasMatch(entry.key as String) ||
          entry.value is! String || !RegExp(r'^[0-9a-f]{64}$').hasMatch(entry.value as String)) {
        throw const FormatException('invalid native artifact digest metadata');
      }
    }
    final nativeBuild = run['native_build_sha256'];
    if (nativeBuild != null && (nativeBuild is! String || !RegExp(r'^[0-9a-f]{64}$').hasMatch(nativeBuild))) {
      throw const FormatException('invalid native build SHA-256');
    }
    if (artifacts['libggtts_ffi.so'] != nativeBuild) {
      throw const FormatException('native build SHA-256 does not match libggtts_ffi.so');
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
    for (final entry in timeouts.entries) {
      _optionalNumber(entry.value, 'timeout ${entry.key}', maximum: 86400);
    }
    final thermal = run['thermal'];
    if (thermal != null) {
      final readings = _object(thermal, 'thermal metadata');
      _allowKeys(readings, const {'start', 'end', 'warning'}, 'thermal metadata');
      if (readings['warning'] != null && readings['warning'] is! bool) {
        throw const FormatException('invalid thermal warning metadata');
      }
      for (final side in readings.values.whereType<Map>()) {
        _allowKeys(side, const {'battery_c', 'status'}, 'thermal reading');
        _optionalNumber(side['battery_c'], 'thermal battery temperature', minimum: -40, maximum: 150);
        _optionalInt(side['status'], 'thermal status', maximum: 6);
      }
    }
    final missing = run['metadata_missing'];
    const missingFields = {
      'device_model', 'app_revision', 'host_commit', 'native_revision', 'native_build_sha256',
      'native_artifact_sha256', 'decoder', 'model_identity', 'seed', 'settings_sha256',
      'profile_sha256', 'thermal', 'timeouts',
    };
    if (missing is! List || missing.any((field) => !missingFields.contains(field)) || missing.toSet().length != missing.length ||
        run['metadata_complete'] != missing.isEmpty ||
        run['run_completion'] is! String || !const {'completed', 'incomplete'}.contains(run['run_completion']) ||
        run['metadata_complete'] is! bool || run['gate_passed'] is! bool && run['gate_passed'] != null ||
        run['gate_status'] != null && !const {'pass', 'fail', 'incomplete'}.contains(run['gate_status']) ||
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
      !RegExp(r'^[a-z0-9]+(?:-[a-z0-9]+)*$').hasMatch(value)) {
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
  final maxObserved = pieces.fold<int>(
    snapshot['estimated_retained_sample_ms'] as int? ?? 1,
    (m, p) {
    final a = p['deadline_ms'] as int? ?? 0;
    final b = p['estimated_arrival_ms'] as int? ?? 0;
    return (a > b ? a : b) > m ? (a > b ? a : b) : m;
  });
  const width = 1200.0;
  const plotLeft = 580.0, plotRight = 1160.0, rowTop = 115.0, rowHeight = 54.0;
  final axisMax = (((maxObserved * 1.1) / 5000).ceil().clamp(1, 1000000) * 5000).toDouble();
  final scale = (plotRight - plotLeft) / axisMax;
  final height = rowTop + pieces.length * rowHeight + 40;
  final model = read['device_model'] == null ? '' : ' · ${read['device_model']}';
  final out = StringBuffer(
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 $width $height" role="img" aria-labelledby="chart-title chart-desc"><title id="chart-title">Per-piece read timing</title><desc id="chart-desc">Times are milliseconds since read start. Deadline is a vertical tick and arrival is a circle. The numeric columns give exact values.</desc><defs><pattern id="reserve-hatch" width="8" height="8" patternUnits="userSpaceOnUse" patternTransform="rotate(45)"><rect width="8" height="8" fill="#e4f3ee"/><line x1="0" y1="0" x2="0" y2="8" stroke="#34775f" stroke-width="2"/></pattern><pattern id="shortage-hatch" width="8" height="8" patternUnits="userSpaceOnUse"><rect width="8" height="8" fill="#fff0ea"/><path d="M0 0L8 8M8 0L0 8" stroke="#a53b20" stroke-width="1.5"/></pattern></defs><style>text{font-family:system-ui,sans-serif;fill:#182331}.title{font-size:18px;font-weight:700}.muted{fill:#526174;font-size:12px}.head{font-size:12px;font-weight:700;fill:#34465b}.value{font-size:13px;font-variant-numeric:tabular-nums}.piece{font-size:13px;font-weight:650}.native{font-size:11px;fill:#526174}.grid{stroke:#d6dde6;stroke-width:1}.axis{stroke:#526174;stroke-width:1.4}.deadline{stroke:#245b9a;stroke-width:3}.arrival{fill:#b74600;stroke:#fff;stroke-width:1.5}.rowline{stroke:#d6dde6;stroke-width:1}.lane{stroke:#aeb9c7;stroke-width:2}.legend{font-size:11px}.reserve{fill:url(#reserve-hatch);stroke:#34775f}.shortage{fill:url(#shortage-hatch);stroke:#a53b20}.unknown{font-size:12px;fill:#526174;font-style:italic}</style>',
  );
  out.write('<text class="title" x="18" y="27">Read timing · ${_xml(_deviceName(read['device']))}$model</text>');
  out.write('<text class="muted" x="18" y="48">Attempt ${_xml(_humanize(read['attempt']))} · ${_xml(_fixtureName(read))} · run ${_xml(read['run_gate_status'] ?? 'unknown')} · read ${_xml(read['completion'] ?? 'unknown')}</text>');
  out.write('<text class="muted" x="18" y="68">Times are ms since read start · earliest retained sample estimate: ${_ms(snapshot['estimated_retained_sample_ms'])}</text>');
  out.write('<text class="head" x="18" y="94">Piece</text><text class="head" x="245" y="94" text-anchor="end">Deadline (ms)</text><text class="head" x="365" y="94" text-anchor="end">Arrival (ms)</text><text class="head" x="500" y="94" text-anchor="end">Shortage (ms)</text>');
  out.write('<text class="head" x="$plotLeft" y="20">Timeline lane · scaled to $axisMax ms</text>');
  out.write('<line class="deadline" x1="580" y1="38" x2="580" y2="54"/><text class="legend" x="587" y="50">deadline</text><circle class="arrival" cx="665" cy="46" r="5"/><text class="legend" x="675" y="50">arrival</text><rect class="reserve" x="730" y="38" width="22" height="14"/><text class="legend" x="758" y="50">reserve · arrival before deadline</text><rect class="shortage" x="940" y="38" width="22" height="14"/><text class="legend" x="968" y="50">shortage · arrival after deadline</text>');
  for (var tick = 0; tick <= 4; tick++) {
    final value = (axisMax * tick / 4).round();
    final x = plotLeft + value * scale;
    out.write('<line class="grid" x1="$x" y1="82" x2="$x" y2="${height - 24}"/><text class="muted" x="$x" y="76" text-anchor="middle">$value</text>');
  }
  out.write('<line class="axis" x1="$plotLeft" y1="82" x2="$plotRight" y2="82"/>');
  for (var i = 0; i < pieces.length; i++) {
    final p = pieces[i];
    final y = rowTop + i * rowHeight;
    final deadline = p['deadline_ms'] as int?;
    final arrival = p['estimated_arrival_ms'] as int?;
    final shortage = p['shortage_ms'] as int?;
    final reserve = p['reserve_ms'] as int?;
    out.write('<line class="rowline" x1="18" y1="${y + rowHeight - 1}" x2="$plotRight" y2="${y + rowHeight - 1}"/>');
    out.write('<text class="piece" x="18" y="${y + 20}">Piece ${i + 1}</text><text class="native" x="18" y="${y + 38}">native ${_xml(p['piece_id'])}</text>');
    out.write('<text class="value" x="245" y="${y + 27}" text-anchor="end">${_ms(deadline)}</text><text class="value" x="365" y="${y + 27}" text-anchor="end">${_ms(arrival)}</text><text class="value" x="500" y="${y + 27}" text-anchor="end">${_ms(shortage)}</text>');
    out.write('<line class="lane" x1="$plotLeft" y1="${y + 25}" x2="$plotRight" y2="${y + 25}"/>');
    if (deadline != null && arrival != null) {
      final dX = plotLeft + deadline * scale;
      final aX = plotLeft + arrival * scale;
      final leftX = dX < aX ? dX : aX;
      final widthX = (dX - aX).abs().clamp(2.0, plotRight - plotLeft);
      final kind = reserve != null && reserve > 0 ? 'reserve' : shortage != null && shortage > 0 ? 'shortage' : null;
      if (kind != null) out.write('<rect class="$kind" x="$leftX" y="${y + 18}" width="$widthX" height="14" rx="2"/>');
    }
    if (deadline != null) {
      final x = plotLeft + deadline * scale;
      out.write('<line class="deadline" x1="$x" y1="${y + 10}" x2="$x" y2="${y + 40}"/>');
    }
    if (arrival != null) {
      final x = plotLeft + arrival * scale;
      out.write('<circle class="arrival" cx="$x" cy="${y + 25}" r="6"/>');
    }
    if (deadline == null && arrival == null) out.write('<text class="unknown" x="${plotLeft + 8}" y="${y + 29}">No timing values recorded</text>');
  }
  return '${out.toString()}</svg>\n';
}

String _detailHtml(Map<String, Object?> read, Map<String, Object?> snapshot) {
  final svgName = '${read['fixture_id']}.svg';
  final pieces = (snapshot['pieces'] as List? ?? const []).whereType<Map>();
  final fixture = read['fixture_context'] is Map ? read['fixture_context'] as Map : const {};
  String ms(Object? value) => _ms(value);
  final out = StringBuffer(
    '<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>${_xml(_fixtureName(read))} · Read timing</title>${_reportCss()}</head><body><nav><a href="../../../index.html">← Replay overview</a><a href="${read['fixture_id']}.json">Read JSON</a><a href="../../../outlier-index.json">Outlier index</a></nav><h1>${_xml(_fixtureName(read))}</h1>',
  );
  out.write('<p class="lede">${_xml(_deviceName(read['device']))}${read['device_model'] == null ? '' : ' · ${_xml(read['device_model'])}'} · attempt ${_xml(_humanize(read['attempt']))} · read ${_xml(read['completion'] ?? 'unknown')} · run gate ${_xml(read['run_gate_status'] ?? 'unknown')}</p>');
  out.write('<div class="cards"><div class="card"><span class="muted">Public fixture</span><strong>${_xml(read['fixture_id'])}</strong><span>${_xml(fixture['language'] ?? 'unknown')} · ${_xml(fixture['kind'] ?? 'unknown')}</span></div><div class="card"><span class="muted">Text length</span><strong>${_xml(fixture['actual_length'] ?? 'unknown')} Unicode scalars</strong><span>Nominal size ${_xml(fixture['nominal_size'] ?? 'unknown')}</span></div><div class="card"><span class="muted">Model · voice</span><strong>${_xml(read['model_identity'] ?? 'unknown')}</strong><span>${_xml(read['voice_identity'] ?? 'unknown')}</span></div><div class="card"><span class="muted">Decoder</span><strong>${_xml(read['decoder'] ?? 'unknown')}</strong><span>Attempt ${_xml(_humanize(read['attempt']))}</span></div></div>');
  out.write('<p class="muted">App revision ${_xml(read['app_revision'] ?? 'unknown')} · native revision ${_xml(read['native_revision'] ?? 'unknown')} · compiled FFI SHA-256 ${_xml(read['native_build_sha256'] ?? 'unknown')} · absent values remain unknown.</p>');
  final context = read['fixture_context'];
  if (context is Map && context['text'] is String) {
    final passage = context['text'] as String;
    final spanList = read['verified_planned_spans'];
    if (spanList is List && spanList.isNotEmpty) {
      out.write(
        '<label for="piece-select">Highlight piece: </label><select class="piece-select" id="piece-select"><option value="all">All planned spans</option>',
      );
      for (var i = 0; i < spanList.length; i++) {
        final span = spanList[i] as Map;
        out.write('<option value="$i">Piece ${i + 1} (native ${_xml(span['piece_id'])})</option>');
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
        '</pre><script>const s=document.querySelector("#piece-select");s.addEventListener("change",()=>document.querySelectorAll("mark").forEach(m=>m.classList.toggle("active",s.value==="all"||s.value===m.dataset.piece)));</script>',
      );
    } else {
      out.write(
        '<p class="lede">Highlight unavailable: native source spans do not verify full passage coverage.</p><pre class="passage">${_xml(passage)}</pre>',
      );
    }
  } else {
    out.write('<p>Public fixture passage unavailable.</p>');
  }
  final explanations = read['piece_explanations'] as List;
  if (explanations.isNotEmpty) {
    if (read['verified_planned_spans'] == null) {
      out.write('<label for="piece-select">Inspect piece </label><select id="piece-select"><option value="all">All pieces</option>');
      for (var i = 0; i < explanations.length; i++) {
        out.write('<option value="$i">Piece ${i + 1}</option>');
      }
      out.write('</select>');
    }
    out.write('<h2>Piece timing and output</h2><p>Intervals can overlap. Output uses a separate clock. The playback head cannot confirm what was audible.</p>');
    for (var i = 0; i < explanations.length; i++) {
      out.write('<details data-explanation="$i"><summary>Piece ${i + 1}</summary><table><tbody>');
      for (final field in (explanations[i] as Map).entries) {
        out.write('<tr><th>${_xml(field.key)}</th><td>${_xml(field.value)}</td></tr>');
      }
      out.write('</tbody></table></details>');
    }
    out.write('''<script>
      document.getElementById("piece-select").addEventListener("change", e => {
        const value = e.target.value;
        document.querySelectorAll("[data-explanation]").forEach(row => {
          row.hidden = value !== "all" && value !== row.dataset.explanation;
          row.open = value === row.dataset.explanation;
        });
      });
    </script>''');
  }
  out.write(
    '<h2>Read measurements</h2><p class="muted">Read completion ${_xml(read['completion'])} · run gate ${_xml(read['run_gate_status'])} · clock origin ${_xml(snapshot['clock_origin'])} · presentation ${_xml(snapshot['presentation'])}</p>',
  );
  out.write(
    '<div class="cards"><div class="card"><span class="muted">Generation</span><strong>${ms(snapshot['generation_ms'])}</strong></div><div class="card"><span class="muted">Retained audio</span><strong>${ms(snapshot['retained_audio_ms'])}</strong></div><div class="card"><span class="muted">Retained RTF</span><strong>${_rtf(snapshot['retained_rtf'])}</strong></div><div class="card"><span class="muted">Legacy RTF</span><strong>${_rtf(snapshot['legacy_rtf'])}</strong></div></div>',
  );
  out.write('<h2>Piece timing</h2><img class="chart" src="$svgName" alt="Piece deadlines and arrivals; exact values are listed in the table">');
  out.write('<div class="table-wrap"><table><thead><tr><th>Piece</th><th>Deadline (ms)</th><th>Arrival (ms)</th><th>Reserve (ms)</th><th>Shortage (ms)</th><th>Delivered audio (ms)</th><th>Retained audio (ms)</th><th>Delivery status</th></tr></thead><tbody>');
  for (var i = 0; i < pieces.length; i++) {
    final piece = pieces.elementAt(i);
    final stages = piece['stages'] is Map ? piece['stages'] as Map : const {};
    final delivery = stages['delivery'] is Map
        ? stages['delivery'] as Map
        : const {};
    out.write(
      '<tr><th>Piece ${i + 1}<br><span class="muted">native ${_xml(piece['piece_id'])}</span></th><td>${ms(piece['deadline_ms'])}</td><td>${ms(piece['estimated_arrival_ms'])}</td><td>${ms(piece['reserve_ms'])}</td><td>${ms(piece['shortage_ms'])}</td><td>${ms(piece['delivered_audio_ms'])}</td><td>${ms(piece['retained_ms'])}</td><td>${_xml(delivery['status'] ?? 'unknown')}</td></tr>',
    );
  }
  out.write('</tbody></table></div><footer class="footer"><a href="../../../index.html">Back to replay overview</a> · <a href="$svgName">Open SVG</a> · <a href="${read['fixture_id']}.json">Read JSON</a></footer></body></html>');
  return out.toString();
}

String _html(
  List<Map<String, Object?>> reads,
  Map<String, Object?> summary,
  Map<String, Map<String, Object?>> runMetadata,
) {
  final buffer = StringBuffer(
    '<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Read timing replay</title>${_reportCss()}</head><body><h1>Read timing replay</h1><p class="lede">Offline replay of captured per-read timing. Run gate and read completion are separate. Native piece shortage and legacy callback gap are separate measurements. Unknown values remain explicit.</p><nav><a href="device-summary.json">Device summary JSON</a><a href="outlier-index.json">Outlier JSON</a></nav><div class="table-wrap"><table><thead><tr><th>Device</th><th>Attempt</th><th>Public fixture</th><th>Read / run verdict</th><th>Trace replay</th><th>Model · voice · decoder</th><th>Retained RTF</th><th>Files</th></tr></thead><tbody>',
  );
  for (final read in reads) {
    final snapshot = read['snapshot'] as Map?;
    final stem = read['detail_path'] as String?;
    final run = runMetadata['${read['device']}/${read['attempt']}'];
    final context = read['fixture_context'] is Map
        ? read['fixture_context'] as Map
        : const {};
    final deviceLabel = '${_deviceName(read['device'])}${run?['device_model'] == null ? '' : ' · ${run!['device_model']}'}';
    buffer.write(
      '<tr><td>${_xml(deviceLabel)}</td><td>${_xml(_humanize(read['attempt']))}</td><td><strong>${_xml(read['fixture_id'])}</strong><br><span class="muted">${_xml(context['language'] ?? 'unknown')} · ${_xml(context['kind'] ?? 'unknown')} · ${_xml(context['actual_length'] ?? 'unknown')} scalars</span></td><td><span class="status">Read ${_xml(read['completion'])}</span><br><span class="muted">Run gate ${_xml(read['run_gate_status'] ?? 'unknown')}</span></td><td>${_xml(read['replay_status'])}<br><span class="muted">${_xml(read['trace_status'] ?? 'unknown')}</span></td><td>${_xml(read['model_identity'] ?? 'unknown')}<br><span class="muted">${_xml(read['voice_identity'] ?? 'unknown')} · ${_xml(read['decoder'] ?? 'unknown')}</span></td><td>${_xml(snapshot?['retained_rtf'] ?? 'unknown')}</td><td>${read['replay_status'] == 'verified' ? '<a href="$stem.html">Details</a> · <a href="$stem.json">JSON</a> · <a href="$stem.svg">SVG</a>' : 'Unavailable'}</td></tr>',
    );
  }
  return '${buffer.toString()}</tbody></table></div><footer class="footer">Plot times use milliseconds since the recorded read clock origin. Exact deadline and arrival values appear in each read detail.</footer></body></html>';
}

String _reportCss() => '''
<style>
:root{color-scheme:light;--ink:#182331;--muted:#526174;--line:#d6dde6;--wash:#f4f7fa;--blue:#245b9a}
*{box-sizing:border-box}body{margin:0 auto;padding:24px;max-width:1440px;color:var(--ink);background:#fff;font:15px/1.5 system-ui,-apple-system,"Segoe UI",sans-serif}
h1{font-size:1.65rem;line-height:1.2;margin:0 0 8px}h2{font-size:1.1rem;margin:24px 0 10px}p{max-width:90ch;color:#34465b}a{color:#164f91;text-underline-offset:2px}nav{display:flex;gap:16px;flex-wrap:wrap;margin:14px 0 20px}.lede{padding:14px 16px;border-left:4px solid var(--blue);background:var(--wash);border-radius:4px}.cards{display:grid;grid-template-columns:repeat(auto-fit,minmax(180px,1fr));gap:12px;margin:16px 0}.card{padding:12px 14px;border:1px solid var(--line);border-radius:8px;background:#fff}.card strong{display:block;font-size:1.05rem}.muted{color:var(--muted)}.table-wrap{overflow-x:auto;border:1px solid var(--line);border-radius:8px}table{width:100%;border-collapse:collapse;min-width:930px;font-variant-numeric:tabular-nums}th,td{padding:9px 11px;border-bottom:1px solid var(--line);text-align:left;vertical-align:top}thead th{position:sticky;top:0;background:#eef3f8;color:#34465b;font-size:.82rem;letter-spacing:.02em}tbody tr:nth-child(even){background:#fafbfd}tbody tr:hover{background:#f0f6fb}.status{font-weight:650}.passage{white-space:pre-wrap;overflow-wrap:anywhere;font:1.08rem/1.85 system-ui,sans-serif;padding:18px;border:1px solid var(--line);border-radius:8px;background:#fff}.piece-select{padding:7px 9px;font:inherit}mark{background:#e8edf2;border-radius:2px}mark.active{background:#ffd27a}.chart{display:block;width:100%;height:auto;margin:16px 0;border:1px solid var(--line);border-radius:8px;background:#fff}.footer{margin-top:24px;padding-top:12px;border-top:1px solid var(--line);font-size:.9rem}
@media(max-width:700px){body{padding:14px}h1{font-size:1.4rem}.cards{grid-template-columns:repeat(2,minmax(0,1fr))}.passage{font-size:1rem;padding:12px}}
</style>
''';

String _ms(Object? value) => value is num ? '$value ms' : 'unknown';

String _rtf(Object? value) => value is num ? value.toStringAsFixed(3) : 'unknown';

String _deviceName(Object? value) => 'Device ${_humanize(value)}';

String _humanize(Object? value) => (value?.toString() ?? 'unknown')
    .split('-')
    .map((word) => word.isEmpty ? word : '${word[0].toUpperCase()}${word.substring(1)}')
    .join(' ');

String _fixtureName(Map<String, Object?> read) {
  final fixture = read['fixture_context'] is Map
      ? read['fixture_context'] as Map
      : const {};
  final id = read['fixture_id']?.toString() ?? 'unknown fixture';
  final nominal = fixture['nominal_size'];
  return '$id${nominal == null ? '' : ' · $nominal nominal characters'}';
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
  Set<String> payloadNames,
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
  final expectedPayloads = <String>{'catalog.json'};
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
      'host_commit', 'native_build_sha256',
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
      'host_commit', 'native_build_sha256',
    ]) {
      final runField = field == 'run_gate_status' ? 'gate_status' : field;
      if (_canonical(row[field]) != _canonical(run[runField])) {
        throw FormatException('read metadata differs from run metadata: $key/$fixture/$field');
      }
    }
    if (!const {'missing', 'completed', 'incomplete'}.contains(row['completion']) ||
        !const {'captured', 'invalid', 'unavailable', 'not_recorded'}.contains(row['trace_status']) ||
        !const {'pending', 'unavailable'}.contains(row['replay_status']) ||
        row['run_gate_status'] != null && !const {'pass', 'fail', 'incomplete'}.contains(row['run_gate_status'])) {
      throw FormatException('invalid read verdict metadata: $key/$fixture');
    }
    final rtf = row['legacy_rtf'];
    if (rtf != null && (rtf is! num || rtf is bool || !rtf.isFinite)) {
      throw FormatException('invalid legacy RTF metadata: $key/$fixture');
    }
    if (row['timing_snapshot'] != null) {
      final snapshot = _object(row['timing_snapshot'], 'read snapshot');
      _validateSnapshotPrivacy(snapshot, '$key/$fixture');
      if (row['read_id'] != snapshot['read_id']) throw FormatException('snapshot read ID differs from read index: $key/$fixture');
    }
    if (row['planned_spans'] != null) {
      final spans = row['planned_spans'];
      if (spans is! List) throw FormatException('invalid planned spans: $key/$fixture');
      for (final span in spans) {
        if (span is! Map) throw FormatException('invalid planned span: $key/$fixture');
        _allowKeys(span, const {'piece_id', 'start_char', 'end_char'}, 'planned span');
        _requirePattern(span['piece_id'], RegExp(r'^(0|[1-9][0-9]{0,8})$'), 'indexed piece_id');
        final start = _requireInt(span['start_char'], 'indexed source span start');
        final end = _requireInt(span['end_char'], 'indexed source span end', minimum: 1);
        if (end <= start) throw FormatException('invalid indexed source span: $key/$fixture');
      }
    }
    if (row['read_id'] != null) _requirePattern(row['read_id'], RegExp(r'^r[0-9]{1,9}$'), 'indexed read_id');
    if (row['span_coverage'] != null && !const {'present', 'unavailable'}.contains(row['span_coverage'])) {
      throw FormatException('invalid span coverage: $key/$fixture');
    }
    groups.putIfAbsent(key, () => <String>{}).add(fixture);
    if (row['completion'] == 'completed' && row['trace_file'] == null) {
      throw FormatException('completed read has no trace: $key/$fixture');
    }
    if (row['trace_file'] != null) {
      final tracePath = 'traces/$device/$attempt/$fixture.jsonl';
      if (row['trace_file'] != tracePath) throw FormatException('non-canonical trace path: $key/$fixture');
      _safeFile(Directory('.'), row['trace_file']);
      expectedPayloads.add(tracePath);
    }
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
  if (expectedPayloads.length != payloadNames.length || !expectedPayloads.containsAll(payloadNames)) {
    throw const FormatException('bundle contains unreferenced or missing payloads');
  }
}
