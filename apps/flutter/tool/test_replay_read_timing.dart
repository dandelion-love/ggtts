import 'dart:convert';
import 'dart:io';

import '../lib/read_timing.dart';
import 'sha256.dart';

Future<void> main() async {
  final appRoot = File.fromUri(Platform.script).parent.parent.path;
  _expect(
    sha256Hex(utf8.encode('abc')) ==
        'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad',
    'dependency-free SHA-256 failed its known vector',
  );
  final profile = jsonDecode(
    await File('$appRoot/assets/benchmark/live-read-1.json').readAsString(),
  ) as Map;
  final fixture = (profile['texts'] as List).cast<Map>().firstWhere(
    (e) => e['id'] == 'hk-100-b',
  );
  final passage = fixture['text'] as String;
  final split = passage.runes.length ~/ 2;
  const appClockMs = <String, int?>{
    'tap': 0,
    'model_ready': 34,
    'first_software_callback': 7464,
  };
  final events = _events(passage.runes.length, split);
  final traceText = _jsonl(events);
  final trace = ReadTimingTrace.parseJsonLines(traceText);
  final expected = const ReadTimingReducer()
      .reduce(trace, legacyRtf: 0.73, appClockMs: appClockMs)
      .toJson();
  _expect(
    expected['generation_ms'] == 120,
    'read_end aggregate generation was not preserved',
  );
  final noAggregate = _events(passage.runes.length, split)
    ..removeWhere((event) => event['ev'] == 'read_end');
  noAggregate.add(
    {..._events(passage.runes.length, split).last}..remove('generation_ms'),
  );
  final unknownGeneration = const ReadTimingReducer()
      .reduce(ReadTimingTrace.parseJsonLines(_jsonl(noAggregate)))
      .toJson();
  _expect(
    unknownGeneration['generation_ms'] == null,
    'aggregate generation was synthesized',
  );
  final temp = await Directory.systemTemp.createTemp('ggtts-timing-replay-');
  try {
    final bundle = Directory('${temp.path}/bundle')..createSync();
    final out = Directory('${temp.path}/out');
    final catalog = {
      'format': 'ggtts-public-fixture-catalog/1',
      'profile_id': profile['id'],
      'source_sha256': profile['texts_sha256'],
      'fixtures': {
        'hk-100-b': {
          'language': 'zh-HK',
          'kind': 'public_cantonese_read',
          'source':
              'crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json#hk-100-b',
          'nominal_size': fixture['size'],
          'actual_length': passage.runes.length,
          'text': passage,
          'text_sha256': sha256Hex(utf8.encode(passage)),
          'span_index': 'unicode_scalar_end_exclusive_identity',
          'planned_spans': 'from_native_trace_per_read',
        },
      },
    };
    final catalogBytes = utf8.encode(
      '${const JsonEncoder.withIndent('  ').convert(catalog)}\n',
    );
    final traceBytes = utf8.encode(traceText);
    await File('${bundle.path}/catalog.json').writeAsBytes(catalogBytes);
    await _writeTrace(bundle, traceBytes);
    final manifest = _manifest(catalogBytes, traceBytes, expected);
    await _writeJson(File('${bundle.path}/manifest.json'), manifest);

    final cli = '$appRoot/tool/replay_read_timing.dart';
    final first = await _run(cli, bundle, out);
    if (first.exitCode != 0)
      throw StateError('no-op replay failed: ${first.stderr}');
    final report = jsonDecode(
      await File('${out.path}/reads/fold5/gate1/hk-100-b.json').readAsString(),
    ) as Map;
    final pieces = report['snapshot']['pieces'] as List;
    final gap = pieces[1] as Map;
    _expect(gap['deadline_ms'] == 11124, 'deadline: ${gap['deadline_ms']}');
    _expect(
      gap['estimated_arrival_ms'] == 11981,
      'arrival: ${gap['estimated_arrival_ms']}',
    );
    _expect(gap['shortage_ms'] == 857, 'shortage: ${gap['shortage_ms']}');
    final svg = await File('${out.path}/reads/fold5/gate1/hk-100-b.svg')
        .readAsString();
    _expect(svg.contains('Deadline (ms)') && svg.contains('11124 ms'), 'SVG omits deadline column/value');
    _expect(svg.contains('Arrival (ms)') && svg.contains('11981 ms'), 'SVG omits arrival column/value');
    _expect(svg.contains('Shortage (ms)') && svg.contains('857 ms'), 'SVG omits shortage column/value');
    _expect(
      report['snapshot']['presentation'] == 'unknown',
      'fabricated presentation',
    );
    final detail = await File('${out.path}/reads/fold5/gate1/hk-100-b.html')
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
      detail.contains('run gate fail') && detail.contains('Read completion completed'),
      'detail report conflates run gate and read completion',
    );
    _expect(
      detail.contains('Highlight piece') && detail.contains('<mark'),
      'detail omits selectable native source-span highlight',
    );
    _expect(
      detail.contains('<option value="0">Piece 1 (native 0)</option>') &&
          detail.contains('<option value="1">Piece 2 (native 1)</option>'),
      'highlight selector labels do not match chart numbering and native IDs',
    );
    _expect(
      detail.contains('Retained RTF</span><strong>0.033</strong>') &&
          detail.contains('Legacy RTF</span><strong>0.730</strong>'),
      'HTML RTF cards are not rounded to three decimals',
    );
    _expect(
      (report['snapshot'] as Map)['legacy_rtf'] == expected['legacy_rtf'] &&
          (report['snapshot'] as Map)['retained_rtf'] == expected['retained_rtf'],
      'display rounding changed saved snapshot precision',
    );
    final passageHtml = detail.replaceAll(RegExp(r'</?mark[^>]*>'), '');
    _expect(
      passageHtml.contains(passage),
      'detail omits pinned public passage',
    );
    final outputManifest = jsonDecode(
      await File('${out.path}/replay-manifest.json').readAsString(),
    ) as Map;
    final outputPayloads = outputManifest['payloads'] as Map;
    _expect(
      outputPayloads.containsKey('reads/fold5/gate1/hk-100-b.svg'),
      'output manifest omits SVG',
    );
    _expect(
      outputPayloads.containsKey('index.html'),
      'output manifest omits overview',
    );
    _expect(
      outputPayloads['reads/fold5/gate1/hk-100-b.svg'] == sha256Hex(utf8.encode(svg)),
      'output manifest has the wrong SVG hash',
    );
    final longTrace = _longBoundaryEvents(passage.runes.length);
    final longTraceText = _jsonl(longTrace);
    final longSnapshot = const ReadTimingReducer()
        .reduce(
          ReadTimingTrace.parseJsonLines(longTraceText),
          legacyRtf: 0.73,
          appClockMs: appClockMs,
        )
        .toJson();
    final longBundle = Directory('${temp.path}/bundle-long-boundary')..createSync();
    final longOut = Directory('${temp.path}/out-long-boundary');
    await File('${longBundle.path}/catalog.json').writeAsBytes(catalogBytes);
    await _writeTrace(longBundle, utf8.encode(longTraceText));
    await _writeJson(
      File('${longBundle.path}/manifest.json'),
      _manifest(catalogBytes, utf8.encode(longTraceText), longSnapshot),
    );
    final longReplay = await _run(cli, longBundle, longOut);
    _expect(longReplay.exitCode == 0, 'long boundary replay failed: ${longReplay.stderr}');
    final longSvg = await File('${longOut.path}/reads/fold5/gate1/hk-100-b.svg').readAsString();
    _expect(longSvg.contains('viewBox="0 0 1200.0'), 'SVG viewBox does not include fixed columns');
    _expect(longSvg.contains('Deadline (ms)') && longSvg.contains('Arrival (ms)') && longSvg.contains('Shortage (ms)'), 'SVG numeric columns are missing');
    _expect(longSvg.contains('40000 ms'), 'last deadline numeric value is missing');
    _expect(longSvg.contains('reserve · arrival before deadline') && longSvg.contains('shortage · arrival after deadline'), 'timeline legend is missing semantics');
    _expect(longSvg.contains('reserve-hatch') && longSvg.contains('shortage-hatch'), 'reserve and shortage patterns are missing');
    _expect(longSvg.contains('Piece 5') && longSvg.contains('native 4'), 'display numbering lost the native piece ID');
    final deadlineMarkers = RegExp(r'<line class="deadline" x1="([0-9.]+)" y1="([0-9.]+)"')
        .allMatches(longSvg)
        .where((m) => double.parse(m.group(2)!) > 82)
        .map((m) => double.parse(m.group(1)!))
        .toList();
    _expect(deadlineMarkers.isNotEmpty && deadlineMarkers.every((x) => x >= 580 && x <= 1160), 'a plotted deadline exceeds the lane bounds');
    _expect(deadlineMarkers.last < 1160, 'the final deadline marker touches the SVG edge');
    final longDetail = await File('${longOut.path}/reads/fold5/gate1/hk-100-b.html').readAsString();
    final longIndex = await File('${longOut.path}/index.html').readAsString();
    _expect(longDetail.contains('name="viewport"') && longDetail.contains('overflow-x:auto'), 'detail layout is not responsive');
    _expect(longDetail.contains('Replay overview') && longDetail.contains('Read JSON'), 'detail navigation is missing');
    _expect(longIndex.contains('name="viewport"'), 'overview is not responsive');
    _expect(longIndex.contains('Device Fold5') && longIndex.contains('SM-X710'), 'overview device context is not readable');
    _expect(longIndex.contains('hk-100-b'), 'overview fixture context is not readable');
    final secondOut = Directory('${temp.path}/out-noop');
    final second = await _run(cli, bundle, secondOut);
    if (second.exitCode != 0) throw StateError('second no-op replay failed');
    final report2 = await File('${secondOut.path}/reads/fold5/gate1/hk-100-b.json')
        .readAsString();
    _expect(
      report2 ==
          await File('${out.path}/reads/fold5/gate1/hk-100-b.json').readAsString(),
      'no-op changed the JSON report',
    );
    _expect(
      await File('${secondOut.path}/replay-manifest.json').readAsString() ==
          await File('${out.path}/replay-manifest.json').readAsString(),
      'no-op changed the replay manifest',
    );
    final selectedOut = Directory('${temp.path}/out-selected');
    final selectedRun = await Process.run(Platform.resolvedExecutable, [
      cli,
      '--bundle',
      bundle.path,
      '--out',
      selectedOut.path,
      '--fixture',
      'hk-100-b',
    ]);
    _expect(
      selectedRun.exitCode == 0,
      'selected replay failed: ${selectedRun.stderr}',
    );
    final selectedReceipt = jsonDecode(
      await File('${selectedOut.path}/replay-manifest.json').readAsString(),
    ) as Map;
    _expect(
      (selectedReceipt['selection'] as Map)['fixture'] == 'hk-100-b',
      'replay receipt omitted its selector',
    );
    final selectedVerified = await Process.run(
      _pythonExecutable(),
      [
        '$appRoot/tool/verify_read_timing_replay.py',
        '--dart',
        Platform.resolvedExecutable,
        '--bundle',
        bundle.path,
        '--out',
        selectedOut.path,
      ],
    );
    _expect(
      selectedVerified.exitCode == 0,
      'selected replay did not verify: ${selectedVerified.stderr}',
    );

    // These pairs collided under concatenated `device-attempt-fixture` names.
    final collidingManifest = jsonDecode(jsonEncode(manifest)) as Map<String, Object?>;
    final runs = collidingManifest['runs'] as List;
    final reads = collidingManifest['reads'] as List;
    runs[0] = {...Map<String, Object?>.from(runs.first as Map), 'device': 'fold-5', 'attempt': 'gate'};
    reads[0] = {...Map<String, Object?>.from(reads.first as Map), 'device': 'fold-5', 'attempt': 'gate'};
    (reads.first as Map)['trace_file'] = 'traces/fold-5/gate/hk-100-b.jsonl';
    runs.add({...Map<String, Object?>.from(runs.first as Map), 'device': 'fold', 'attempt': '5-gate'});
    reads.add({...Map<String, Object?>.from(reads.first as Map), 'device': 'fold', 'attempt': '5-gate'});
    (reads.last as Map)['trace_file'] = 'traces/fold/5-gate/hk-100-b.jsonl';
    final collisionBundle = Directory('${temp.path}/bundle-collision')..createSync();
    await File('${collisionBundle.path}/catalog.json').writeAsBytes(catalogBytes);
    await _writeTrace(collisionBundle, traceBytes);
    final firstCollisionTrace = File('${collisionBundle.path}/traces/fold-5/gate/hk-100-b.jsonl');
    await firstCollisionTrace.parent.create(recursive: true);
    await firstCollisionTrace.writeAsBytes(traceBytes);
    (collidingManifest['payloads'] as Map)['traces/fold-5/gate/hk-100-b.jsonl'] = sha256Hex(traceBytes);
    final secondCollisionTrace = File('${collisionBundle.path}/traces/fold/5-gate/hk-100-b.jsonl');
    await secondCollisionTrace.parent.create(recursive: true);
    await secondCollisionTrace.writeAsBytes(traceBytes);
    (collidingManifest['payloads'] as Map)['traces/fold/5-gate/hk-100-b.jsonl'] = sha256Hex(traceBytes);
    (collidingManifest['payloads'] as Map).remove('traces/fold5/gate1/hk-100-b.jsonl');
    await File('${collisionBundle.path}/traces/fold5/gate1/hk-100-b.jsonl').delete();
    await _writeJson(File('${collisionBundle.path}/manifest.json'), collidingManifest);
    final collisionOut = Directory('${temp.path}/out-collision');
    final collisionResult = await _run(cli, collisionBundle, collisionOut);
    _expect(collisionResult.exitCode == 0, 'collision replay failed: ${collisionResult.stderr}');
    final collisionReceipt = jsonDecode(
      await File('${collisionOut.path}/replay-manifest.json').readAsString(),
    ) as Map;
    final collisionOutputs = (collisionReceipt['payloads'] as Map).keys.toSet();
    _expect(
      collisionOutputs.contains('reads/fold-5/gate/hk-100-b.svg') &&
          collisionOutputs.contains('reads/fold/5-gate/hk-100-b.svg'),
      'ambiguous run identities collided in output paths: $collisionOutputs',
    );

    // Unknown fields that could carry private content must fail before replay.
    final privateSnapshotManifest = jsonDecode(jsonEncode(manifest)) as Map<String, Object?>;
    final privateRead = (privateSnapshotManifest['reads'] as List).first as Map;
    (privateRead['timing_snapshot'] as Map)['device_serial'] = 'private';
    final privateSnapshotBundle = Directory('${temp.path}/bundle-private-snapshot')..createSync();
    await File('${privateSnapshotBundle.path}/catalog.json').writeAsBytes(catalogBytes);
    await _writeTrace(privateSnapshotBundle, traceBytes);
    await _writeJson(File('${privateSnapshotBundle.path}/manifest.json'), privateSnapshotManifest);
    final privateSnapshotResult = await _run(
      cli, privateSnapshotBundle, Directory('${temp.path}/out-private-snapshot'),
    );
    _expect(
      privateSnapshotResult.exitCode != 0 &&
          privateSnapshotResult.stderr.toString().contains('unsupported fields'),
      'snapshot privacy allowlist accepted unknown metadata',
    );

    final injectedReadIdManifest = jsonDecode(jsonEncode(manifest)) as Map<String, Object?>;
    final injectedRead = (injectedReadIdManifest['reads'] as List).first as Map;
    injectedRead['read_id'] = 'private passage here';
    (injectedRead['timing_snapshot'] as Map)['read_id'] = 'private passage here';
    final injectedReadIdBundle = Directory('${temp.path}/bundle-injected-read-id')..createSync();
    await File('${injectedReadIdBundle.path}/catalog.json').writeAsBytes(catalogBytes);
    await _writeTrace(injectedReadIdBundle, traceBytes);
    await _writeJson(File('${injectedReadIdBundle.path}/manifest.json'), injectedReadIdManifest);
    final injectedReadIdResult = await _run(
      cli, injectedReadIdBundle, Directory('${temp.path}/out-injected-read-id'),
    );
    _expect(injectedReadIdResult.exitCode != 0, 'free-form read_id was accepted');

    final injectedGateManifest = jsonDecode(jsonEncode(manifest)) as Map<String, Object?>;
    ((injectedGateManifest['runs'] as List).first as Map)['gate_status'] = 'private passage here';
    final injectedGateBundle = Directory('${temp.path}/bundle-injected-gate')..createSync();
    await File('${injectedGateBundle.path}/catalog.json').writeAsBytes(catalogBytes);
    await _writeTrace(injectedGateBundle, traceBytes);
    await _writeJson(File('${injectedGateBundle.path}/manifest.json'), injectedGateManifest);
    final injectedGateResult = await _run(
      cli, injectedGateBundle, Directory('${temp.path}/out-injected-gate'),
    );
    _expect(injectedGateResult.exitCode != 0, 'free-form run gate status was accepted');

    final injectedTrace = _events(passage.runes.length, split);
    final injectedPlan = injectedTrace.indexWhere((event) => event['ev'] == 'piece_plan');
    injectedTrace[injectedPlan] = {...injectedTrace[injectedPlan], 'piece_id': 'private passage here'};
    final injectedTraceBytes = utf8.encode(_jsonl(injectedTrace));
    final injectedTraceManifest = _manifest(catalogBytes, injectedTraceBytes, expected);
    final injectedTraceBundle = Directory('${temp.path}/bundle-injected-trace')..createSync();
    await File('${injectedTraceBundle.path}/catalog.json').writeAsBytes(catalogBytes);
    await _writeTrace(injectedTraceBundle, injectedTraceBytes);
    await _writeJson(File('${injectedTraceBundle.path}/manifest.json'), injectedTraceManifest);
    final injectedTraceResult = await _run(
      cli, injectedTraceBundle, Directory('${temp.path}/out-injected-trace'),
    );
    _expect(injectedTraceResult.exitCode != 0, 'free-form native piece_id was accepted');

    final injectedCatalog = jsonDecode(utf8.decode(catalogBytes)) as Map<String, Object?>;
    final injectedFixture = ((injectedCatalog['fixtures'] as Map)['hk-100-b'] as Map);
    injectedFixture['text'] = 'private audio transcript';
    injectedFixture['actual_length'] = 'private';
    injectedFixture['text_sha256'] = sha256Hex(utf8.encode('private audio transcript'));
    final injectedCatalogBytes = utf8.encode(
      '${const JsonEncoder.withIndent('  ').convert(injectedCatalog)}\n',
    );
    final injectedCatalogManifest = _manifest(catalogBytes, traceBytes, expected);
    injectedCatalogManifest['payloads'] = {
      'catalog.json': sha256Hex(injectedCatalogBytes),
      'traces/fold5/gate1/hk-100-b.jsonl': sha256Hex(traceBytes),
    };
    final injectedCatalogBundle = Directory('${temp.path}/bundle-injected-catalog')..createSync();
    await File('${injectedCatalogBundle.path}/catalog.json').writeAsBytes(injectedCatalogBytes);
    await _writeTrace(injectedCatalogBundle, traceBytes);
    await _writeJson(File('${injectedCatalogBundle.path}/manifest.json'), injectedCatalogManifest);
    final injectedCatalogResult = await _run(
      cli, injectedCatalogBundle, Directory('${temp.path}/out-injected-catalog'),
    );
    _expect(injectedCatalogResult.exitCode != 0, 'arbitrary fixture text passed with refreshed hashes');

    // Plant +100 ms at the second arrival and refresh the payload hash. The app
    // snapshot stays pinned, so replay must reject the moved plotted boundary.
    final delayed = _events(passage.runes.length, split)
      ..[_index(
        _events(passage.runes.length, split),
        'piece_stage',
        '1',
        'delivery',
      )] = {
        ..._event(
          _events(passage.runes.length, split),
          'piece_stage',
          '1',
          'delivery',
        ),
        'offset_ms': 12081,
      }
      ..[_index(
        _events(passage.runes.length, split),
        'piece_delivery',
        '1',
      )] = {
        ..._event(_events(passage.runes.length, split), 'piece_delivery', '1'),
        'offset_ms': 12081,
      };
    final delayedBytes = utf8.encode(_jsonl(delayed));
    await _writeTrace(bundle, delayedBytes);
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

    // Refresh both the trace hash and saved app snapshot. A coherent +100 ms
    // arrival change must replay and move the plotted boundary from 857 to 957.
    final refreshedSnapshot = const ReadTimingReducer()
        .reduce(
          ReadTimingTrace.parseJsonLines(_jsonl(delayed)),
          legacyRtf: 0.73,
          appClockMs: appClockMs,
        )
        .toJson();
    await _writeJson(
      File('${bundle.path}/manifest.json'),
      _manifest(catalogBytes, delayedBytes, refreshedSnapshot),
    );
    final refreshedOut = Directory('${temp.path}/out-refreshed-857');
    final refreshed = await _run(cli, bundle, refreshedOut);
    _expect(
      refreshed.exitCode == 0,
      'coherent 857 to 957 replay failed: ${refreshed.stderr}',
    );
    final refreshedReport = jsonDecode(
      await File('${refreshedOut.path}/reads/fold5/gate1/hk-100-b.json').readAsString(),
    ) as Map;
    final refreshedPieces = refreshedReport['snapshot']['pieces'] as List;
    final refreshedSecondPiece = refreshedPieces[1] as Map;
    _expect(
      refreshedSecondPiece['shortage_ms'] == 957,
      'refreshed numeric report did not move shortage to 957 ms',
    );
    final refreshedSvg = await File(
      '${refreshedOut.path}/reads/fold5/gate1/hk-100-b.svg',
    ).readAsString();
    _expect(
      refreshedSvg.contains('Shortage (ms)') && refreshedSvg.contains('957 ms') && !refreshedSvg.contains('857 ms'),
      'refreshed plot did not move from 857 to 957 ms',
    );
    final refreshedVerified = await Process.run(
      _pythonExecutable(),
      [
        '$appRoot/tool/verify_read_timing_replay.py',
        '--dart', Platform.resolvedExecutable,
        '--bundle', bundle.path,
        '--out', refreshedOut.path,
      ],
    );
    _expect(
      refreshedVerified.exitCode == 0,
      'refreshed 957 ms replay did not verify: ${refreshedVerified.stderr}',
    );

    // The 475 ms per-piece shortage is a different measurement from the
    // v1.0.9 callback summary's 195 ms longest gap. Preserve each as its own
    // quantity; there are no reference arrivals to infer from that summary.
    final measured = _events(passage.runes.length, split);
    _replaceOffset(measured, 'piece_stage', '0', 'delivery', 6729);
    _replaceOffset(measured, 'piece_delivery', '0', null, 6729);
    _replaceOffset(measured, 'piece_stage', '1', 'delivery', 10864);
    _replaceOffset(measured, 'piece_delivery', '1', null, 10864);
    final measuredSnapshot = const ReadTimingReducer()
        .reduce(
          ReadTimingTrace.parseJsonLines(_jsonl(measured)),
          legacyRtf: 0.73,
          appClockMs: appClockMs,
        )
        .toJson();
    final measuredPiece = (measuredSnapshot['pieces'] as List)[1] as Map;
    const legacyLongestGap = 195;
    _expect(
      measuredPiece['shortage_ms'] == 475,
      'gate shortage did not remain 475 ms',
    );
    _expect(
      measuredPiece['shortage_ms'] != legacyLongestGap,
      'mixed native shortage with callback summary',
    );

    // Regenerate both native events and the app snapshot after the +100 ms
    // plant. A coherent replay succeeds and reports a 575 ms shortage.
    final regenerated = measured
      ..[_index(measured, 'piece_stage', '1', 'delivery')] = {
        ..._event(measured, 'piece_stage', '1', 'delivery'),
        'offset_ms': 10964,
      }
      ..[_index(measured, 'piece_delivery', '1')] = {
        ..._event(measured, 'piece_delivery', '1'),
        'offset_ms': 10964,
      };
    final regeneratedText = _jsonl(regenerated);
    final regeneratedBytes = utf8.encode(regeneratedText);
    final regeneratedSnapshot = const ReadTimingReducer()
        .reduce(
          ReadTimingTrace.parseJsonLines(regeneratedText),
          legacyRtf: 0.73,
          appClockMs: appClockMs,
        )
        .toJson();
    await _writeTrace(bundle, regeneratedBytes);
    await _writeJson(
      File('${bundle.path}/manifest.json'),
      _manifest(catalogBytes, regeneratedBytes, regeneratedSnapshot),
    );
    final regeneratedOut = Directory('${temp.path}/out-regenerated');
    final regeneratedResult = await _run(cli, bundle, regeneratedOut);
    if (regeneratedResult.exitCode != 0) {
      throw StateError(
        'coherent +100 ms replay failed: ${regeneratedResult.stderr}',
      );
    }
    final regeneratedSvg = await File(
      '${regeneratedOut.path}/reads/fold5/gate1/hk-100-b.svg',
    ).readAsString();
    _expect(
      regeneratedSvg.contains('Shortage (ms)') && regeneratedSvg.contains('575 ms'),
      'coherent +100 ms replay did not show 575 ms',
    );
    final regeneratedManifest = jsonDecode(
      await File('${regeneratedOut.path}/replay-manifest.json').readAsString(),
    ) as Map;
    _expect(
      (regeneratedManifest['payloads'] as Map)['reads/fold5/gate1/hk-100-b.svg'] ==
          sha256Hex(utf8.encode(regeneratedSvg)),
      'regenerated SVG is not recorded in the verified output artifact manifest',
    );
    final verifier = '$appRoot/tool/verify_read_timing_replay.py';
    final verification = await Process.run(
      _pythonExecutable(),
      [verifier, '--bundle', bundle.path, '--out', regeneratedOut.path],
    );
    _expect(
      verification.exitCode == 0,
      'fresh output receipt failed: ${verification.stderr}',
    );
    final alteredSvg =
        '${regeneratedSvg.replaceFirst('575 ms', '475 ms')}\n';
    _expect(
      (regeneratedManifest['payloads'] as Map)['reads/fold5/gate1/hk-100-b.svg'] !=
          sha256Hex(utf8.encode(alteredSvg)),
      'altered regenerated SVG still matched its verified artifact manifest',
    );
    (regeneratedManifest['payloads'] as Map)['reads/fold5/gate1/hk-100-b.svg'] =
        sha256Hex(utf8.encode(alteredSvg));
    await File('${regeneratedOut.path}/reads/fold5/gate1/hk-100-b.svg')
        .writeAsString(alteredSvg);
    await _writeJson(
      File('${regeneratedOut.path}/replay-manifest.json'),
      regeneratedManifest,
    );
    final alteredVerification = await Process.run(
      _pythonExecutable(),
      [
        verifier,
        '--dart',
        Platform.resolvedExecutable,
        '--bundle',
        bundle.path,
        '--out',
        regeneratedOut.path,
      ],
    );
    _expect(
      alteredVerification.exitCode != 0 &&
          alteredVerification.stderr.toString().contains(
            'differs from regenerated output: reads/fold5/gate1/hk-100-b.svg',
          ),
      'refreshed receipt let an altered SVG pass regeneration verification',
    );

    final missingSpans = regenerated
        .map((event) => Map<String, Object?>.from(event)..remove('source_span'))
        .toList();
    final missingSpansText = _jsonl(missingSpans);
    final missingSpansBytes = utf8.encode(missingSpansText);
    final missingSpansSnapshot = const ReadTimingReducer()
        .reduce(
          ReadTimingTrace.parseJsonLines(missingSpansText),
          legacyRtf: 0.73,
          appClockMs: appClockMs,
        )
        .toJson();
    await _writeTrace(bundle, missingSpansBytes);
    await _writeJson(
      File('${bundle.path}/manifest.json'),
      _manifest(catalogBytes, missingSpansBytes, missingSpansSnapshot),
    );
    final missingSpansOut = Directory('${temp.path}/out-missing-spans');
    final missingSpansResult = await _run(cli, bundle, missingSpansOut);
    if (missingSpansResult.exitCode != 0) {
      throw StateError(
        'missing-span replay failed: ${missingSpansResult.stderr}',
      );
    }
    final missingSpansHtml = await File(
      '${missingSpansOut.path}/reads/fold5/gate1/hk-100-b.html',
    ).readAsString();
    _expect(
      missingSpansHtml.contains('Highlight unavailable') &&
          !missingSpansHtml.contains('<mark'),
      'replay highlighted without verified native spans',
    );

    // A lead-only plant moves estimated retained-sample estimate by 3 s while preserving the
    // callback time, retained duration and retained RTF.
    final base = _events(passage.runes.length, split);
    final withLead = _events(passage.runes.length, split);
    final p0DeliveryIndex = _index(withLead, 'piece_delivery', '0');
    withLead[p0DeliveryIndex] = {
      ...withLead[p0DeliveryIndex],
      'delivered_samples': 6660,
      'ranges': [
        {'kind': 'lead', 'start': 0, 'end': 3000},
        {'kind': 'retained', 'start': 3000, 'end': 6660},
      ],
    };
    final readEndIndex = withLead.indexWhere((e) => e['ev'] == 'read_end');
    withLead[readEndIndex] = {
      ...withLead[readEndIndex],
      'delivered_samples': 6677,
    };

    final baseSnapshot = const ReadTimingReducer().reduce(
      ReadTimingTrace.parseJsonLines(_jsonl(base)),
      legacyRtf: 0.73,
      appClockMs: appClockMs,
    );
    final leadSnapshot = const ReadTimingReducer().reduce(
      ReadTimingTrace.parseJsonLines(_jsonl(withLead)),
      legacyRtf: 0.73,
      appClockMs: appClockMs,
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
      'timing replay fixture passed: 857 => 957, 475 vs callback 195 separated, coherent +100 ms => 575, Unicode highlights, lead onset',
    );
  } finally {
    await temp.delete(recursive: true);
  }
}

List<Map<String, Object?>> _events(int length, int split) => [
  {
    'format': 'ggtts-read-timing/1',
    'ev': 'read_start',
    'read_id': 'r0',
    'origin': 'read_start',
    'offset_ms': 0,
  },
  {
    'format': 'ggtts-read-timing/1',
    'ev': 'piece_plan',
    'read_id': 'r0',
    'piece_id': '0',
    'order': 0,
    'chars': 81,
    'source_span': {'start_char': 0, 'end_char': split},
    'planned_arrival': {'kind': 'unsupported'},
  },
  {
    'format': 'ggtts-read-timing/1',
    'ev': 'piece_stage',
    'read_id': 'r0',
    'piece_id': '0',
    'order': 0,
    'stage': 'generate',
    'status': 'unsupported',
  },
  {
    'format': 'ggtts-read-timing/1',
    'ev': 'piece_stage',
    'read_id': 'r0',
    'piece_id': '0',
    'order': 0,
    'stage': 'delivery',
    'status': 'observed',
    'offset_ms': 7464,
  },
  {
    'format': 'ggtts-read-timing/1',
    'ev': 'piece_delivery',
    'read_id': 'r0',
    'piece_id': '0',
    'order': 0,
    'offset_ms': 7464,
    'frames': 1,
    'stop': 'eos',
    'sample_rate': 1000,
    'decoded_samples': 3660,
    'decoded_sample_rate': 1000,
    'trim_lead_samples': 0,
    'trim_tail_samples': 0,
    'delivered_samples': 3660,
    'ranges': [
      {'kind': 'retained', 'start': 0, 'end': 3660},
    ],
  },
  {
    'format': 'ggtts-read-timing/1',
    'ev': 'piece_plan',
    'read_id': 'r0',
    'piece_id': '1',
    'order': 1,
    'chars': 17,
    'source_span': {'start_char': split, 'end_char': length},
    'planned_arrival': {'kind': 'unsupported'},
  },
  {
    'format': 'ggtts-read-timing/1',
    'ev': 'piece_stage',
    'read_id': 'r0',
    'piece_id': '1',
    'order': 1,
    'stage': 'row_completion',
    'status': 'unsupported',
  },
  {
    'format': 'ggtts-read-timing/1',
    'ev': 'piece_stage',
    'read_id': 'r0',
    'piece_id': '1',
    'order': 1,
    'stage': 'generate',
    'status': 'unsupported',
  },
  {
    'format': 'ggtts-read-timing/1',
    'ev': 'piece_stage',
    'read_id': 'r0',
    'piece_id': '1',
    'order': 1,
    'stage': 'delivery',
    'status': 'observed',
    'offset_ms': 11981,
  },
  {
    'format': 'ggtts-read-timing/1',
    'ev': 'piece_delivery',
    'read_id': 'r0',
    'piece_id': '1',
    'order': 1,
    'offset_ms': 11981,
    'frames': 1,
    'stop': 'eos',
    'sample_rate': 1000,
    'decoded_samples': 17,
    'decoded_sample_rate': 1000,
    'trim_lead_samples': 0,
    'trim_tail_samples': 0,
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
    'generation_ms': 120,
    'delivered_samples': 3677,
  },
];

List<Map<String, Object?>> _longBoundaryEvents(int length) {
  final lengths = [16, 16, 16, 16, length - 64];
  const arrivals = [7000, 9000, 10000, 18000, 39000];
  const samples = [16, 16, 20000, 10000];
  final values = <Map<String, Object?>>[
    {
      'format': 'ggtts-read-timing/1',
      'ev': 'read_start',
      'read_id': 'r0',
      'origin': 'read_start',
      'offset_ms': 0,
    },
  ];
  var sourceOffset = 0;
  var deliveredTotal = 0;
  for (var i = 0; i < lengths.length; i++) {
    final count = i < samples.length ? samples[i] : lengths[i];
    final end = sourceOffset + lengths[i];
    values.add({
      'format': 'ggtts-read-timing/1',
      'ev': 'piece_plan',
      'read_id': 'r0',
      'piece_id': '$i',
      'order': i,
      'chars': lengths[i],
      'source_span': {'start_char': sourceOffset, 'end_char': end},
      'planned_arrival': {'kind': 'unsupported'},
    });
    values.add({
      'format': 'ggtts-read-timing/1',
      'ev': 'piece_stage',
      'read_id': 'r0',
      'piece_id': '$i',
      'order': i,
      'stage': 'delivery',
      'status': 'observed',
      'offset_ms': arrivals[i],
    });
    values.add({
      'format': 'ggtts-read-timing/1',
      'ev': 'piece_delivery',
      'read_id': 'r0',
      'piece_id': '$i',
      'order': i,
      'offset_ms': arrivals[i],
      'frames': 1,
      'stop': 'eos',
      'decoded_samples': count,
      'decoded_sample_rate': 1000,
      'trim_lead_samples': 0,
      'trim_tail_samples': 0,
      'sample_rate': 1000,
      'delivered_samples': count,
      'ranges': [
        {'kind': 'retained', 'start': 0, 'end': count},
      ],
    });
    sourceOffset = end;
    deliveredTotal += count;
  }
  values.add({
    'format': 'ggtts-read-timing/1',
    'ev': 'read_end',
    'read_id': 'r0',
    'status': 'completed',
    'generation_ms': 120,
    'delivered_samples': deliveredTotal,
  });
  return values;
}

String _jsonl(List<Map<String, Object?>> events) =>
    '${events.map(jsonEncode).join('\n')}\n';

int _index(
  List<Map<String, Object?>> events,
  String kind,
  String pieceId, [
  String? stage,
]) => events.indexWhere(
  (event) =>
      event['ev'] == kind &&
      event['piece_id'] == pieceId &&
      (stage == null || event['stage'] == stage),
);

Map<String, Object?> _event(
  List<Map<String, Object?>> events,
  String kind,
  String pieceId, [
  String? stage,
]) => events[_index(events, kind, pieceId, stage)];

void _replaceOffset(
  List<Map<String, Object?>> events,
  String kind,
  String pieceId,
  String? stage,
  int offset,
) {
  final index = _index(events, kind, pieceId, stage);
  events[index] = {...events[index], 'offset_ms': offset};
}

Map<String, Object?> _manifest(
  List<int> catalog,
  List<int> trace,
  Map<String, Object?> snapshot,
) => {
  'format': 'ggtts-read-timing-bundle/1',
  'profile_id': 'live-read-1',
  'texts_source_sha256':
      'd01dee84be929d672285739c36e303abe93cd8bcbe316ba4d3d180a0fca5ddd6',
  'catalog_file': 'catalog.json',
  'payloads': {
    'catalog.json': sha256Hex(catalog),
    'traces/fold5/gate1/hk-100-b.jsonl': sha256Hex(trace),
  },
  'runs': [
    {
      'device': 'fold5',
      'attempt': 'gate1',
      'device_model': 'SM-X710',
      'app_revision': 'a' * 40,
      'host_commit': 'b' * 40,
      'native_revision': 'c' * 40,
      'native_revision_source': 'explicit',
      'native_revision_relation': 'differs_from_host_commit',
      'native_build_sha256': 'b' * 64,
      'native_artifact_sha256': {'libggtts_ffi.so': 'b' * 64},
      'decoder': 'litert-gpu-fp16',
      'model_identity': 'hk-cantonese-1.7b',
      'voice_identity': null,
      'seed': {
        'kind': 'story_seed_salt',
        'value': '',
        'source': 'core_default_empty_salt',
      },
      'settings_sha256': 'c' * 64,
      'profile_sha256': 'd' * 64,
      'clock_units': {
        'event_offset': 'ms since read_start',
        'sample_ranges': 'samples at declared sample_rate',
      },
      'thermal': {'start': null, 'end': null},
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
      'completion': 'completed',
      'legacy_rtf': 0.73,
      'run_gate_status': 'fail',
      'trace_status': 'captured',
      'model_identity': 'hk-cantonese-1.7b',
      'voice_identity': null,
      'decoder': 'litert-gpu-fp16',
      'app_revision': 'a' * 40,
      'native_revision': 'c' * 40,
      'host_commit': 'b' * 40,
      'native_build_sha256': 'b' * 64,
      'native_artifact_sha256': {'libggtts_ffi.so': 'b' * 64},
      'timing_snapshot': snapshot,
      'planned_spans': [],
      'span_coverage': 'unavailable',
      'replay_status': 'pending',
      'read_id': 'r0',
      'trace_file': 'traces/fold5/gate1/hk-100-b.jsonl',
    },
  ],
};

Future<void> _writeJson(File file, Object value) => file.writeAsString(
  const JsonEncoder.withIndent('  ').convert(value) + '\n',
);

Future<void> _writeTrace(Directory bundle, List<int> bytes) async {
  final file = File('${bundle.path}/traces/fold5/gate1/hk-100-b.jsonl');
  await file.parent.create(recursive: true);
  await file.writeAsBytes(bytes);
}

Future<ProcessResult> _run(String cli, Directory bundle, Directory out) {
  return Process.run(Platform.resolvedExecutable, [
    cli,
    '--bundle',
    bundle.path,
    '--out',
    out.path,
  ], workingDirectory: Directory.fromUri(Platform.script).parent.parent.path);
}

String _pythonExecutable() {
  final configured = Platform.environment['PYTHON'];
  if (configured != null && configured.isNotEmpty) return configured;
  return Platform.isWindows ? 'python' : 'python3';
}

void _expect(bool condition, String message) {
  if (!condition) throw StateError(message);
}
