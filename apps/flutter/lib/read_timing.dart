/// Flutter-free reader for the versioned native read timing stream.
///
/// Keep this file free of Flutter imports: the app and the offline replay tool
/// use the same parser, reducer and JSON representation.
library;

import 'dart:convert';

import 'output_timing.dart';

const readTimingFormat = 'ggtts-read-timing/1';
const readTimingSnapshotFormat = 'ggtts-read-timeline/1';
const readTimingAppCallbackFormat = 'ggtts-app-callback-timing/1';
const readTimingAppClockOrigin = 'app_read_tap_receive';

class ReadTimingFormatException implements Exception {
  const ReadTimingFormatException(this.message);
  final String message;
  @override
  String toString() => 'ReadTimingFormatException: $message';
}

/// A validated native trace. Parsing preserves declared unknowns and refuses
/// malformed or mixed-version input instead of filling missing measurements.
class ReadTimingTrace {
  ReadTimingTrace._(
    this.readId,
    this.origin,
    this.events,
    this.endStatus,
    this.endSamples,
    this.endGenerationMs,
    this.outputObservations,
  );

  final String readId;
  final String origin;
  final List<Map<String, Object?>> events;
  final String? endStatus;
  final int? endSamples;
  final int? endGenerationMs;
  final List<OutputTimingObservation> outputObservations;

  static ReadTimingTrace parseJsonLines(String source) {
    final events = <Map<String, Object?>>[];
    for (final line in const LineSplitter().convert(source)) {
      if (line.trim().isEmpty) continue;
      final Object? decoded;
      try {
        decoded = jsonDecode(line);
      } on FormatException catch (e) {
        throw ReadTimingFormatException('invalid JSONL event: ${e.message}');
      }
      if (decoded is! Map<String, dynamic>) {
        throw const ReadTimingFormatException('each event must be an object');
      }
      final event = Map<String, Object?>.from(decoded);
      if (event['format'] != readTimingFormat || event['read_id'] is! String) {
        throw const ReadTimingFormatException('unsupported format or read_id');
      }
      events.add(Map.unmodifiable(event));
    }
    if (events.isEmpty || events.first['ev'] != 'read_start') {
      throw const ReadTimingFormatException('trace must begin with read_start');
    }
    final readId = events.first['read_id'] as String;
    final origin = events.first['origin'];
    if (readId.isEmpty ||
        origin is! String ||
        origin != 'read_start' ||
        events.first['offset_ms'] != 0) {
      throw const ReadTimingFormatException('invalid read_start origin');
    }
    String? endStatus;
    int? endSamples;
    int? endGenerationMs;
    final pieces = <String>{};
    final output = <OutputTimingObservation>[];
    int? outputEpoch, outputCursor;
    var lastOutputOrder = -1;
    var outputClosed = false;
    for (final event in events.skip(1)) {
      if (event['read_id'] != readId) {
        throw const ReadTimingFormatException('mixed read_id values');
      }
      final ev = event['ev'];
      if (ev == 'piece_plan' || ev == 'piece_stage' || ev == 'piece_delivery') {
        final id = event['piece_id'];
        if (id is! String || id.isEmpty) {
          throw const ReadTimingFormatException('piece event has no piece_id');
        }
        pieces.add(id);
      } else if (ev == 'output_observation') {
        final OutputTimingObservation observation;
        try {
          observation = OutputTimingObservation.fromJson(event);
        } on FormatException catch (error) {
          throw ReadTimingFormatException(error.message);
        }
        final order = observation.order;
        if (outputClosed ||
            (order != null &&
                (order <= lastOutputOrder ||
                    !pieces.contains(observation.pieceId)))) {
          throw const ReadTimingFormatException(
            'output event has no ordered piece',
          );
        }
        final snapshot = observation.snapshot;
        final epoch = snapshot?.epoch;
        final cursor = snapshot?.cursorFrames;
        if ((epoch != null && outputEpoch != null && epoch < outputEpoch) ||
            (output.isNotEmpty &&
                observation.elapsedMs < output.last.elapsedMs) ||
            (cursor != null &&
                epoch == outputEpoch &&
                outputCursor != null &&
                cursor < outputCursor)) {
          continue; // A stale observation cannot describe the current output epoch.
        }
        if (epoch != null && epoch != outputEpoch) outputCursor = null;
        if (epoch != null) outputEpoch = epoch;
        if (cursor != null) outputCursor = cursor;
        if (order == null) {
          outputClosed = true;
        } else {
          lastOutputOrder = order;
        }
        output.add(observation);
      } else if (ev == 'read_end') {
        if (endStatus != null ||
            !const {
              'completed',
              'cancelled',
              'failed',
            }.contains(event['status'])) {
          throw const ReadTimingFormatException(
            'invalid or duplicate read_end',
          );
        }
        endStatus = event['status'] as String;
        if (!event.containsKey('delivered_samples')) {
          throw const ReadTimingFormatException(
            'read_end is missing delivered_samples',
          );
        }
        if (event['delivered_samples'] != null) {
          endSamples = _nonNegativeInt(
            event['delivered_samples'],
            'read delivered samples',
          );
        }
        if (event['generation_ms'] != null) {
          endGenerationMs = _nonNegativeInt(
            event['generation_ms'],
            'read generation duration',
          );
        }
      } else {
        throw ReadTimingFormatException('unknown event type: $ev');
      }
    }
    if (endStatus != null && events.last['ev'] != 'read_end') {
      throw const ReadTimingFormatException('events follow read_end');
    }
    return ReadTimingTrace._(
      readId,
      origin,
      List.unmodifiable(events),
      endStatus,
      endSamples,
      endGenerationMs,
      List.unmodifiable(output),
    );
  }
}

class ReadTimingStage {
  const ReadTimingStage(this.status, {this.offsetMs, this.durationMs});
  final String status;
  final int? offsetMs;
  final int? durationMs;
  Map<String, Object?> toJson() => {
    'status': status,
    if (offsetMs != null) 'offset_ms': offsetMs,
    if (durationMs != null) 'duration_ms': durationMs,
  };
}

class ReadTimingPiece {
  const ReadTimingPiece({
    required this.pieceId,
    required this.order,
    this.characters,
    this.sourceStartChar,
    this.sourceEndChar,
    required this.plannedArrival,
    required this.stages,
    required this.sampleRate,
    required this.deliveredSamples,
    required this.ranges,
    this.frames,
    this.stop,
    this.deadlineMs,
    this.estimatedArrivalMs,
    this.reserveMs,
    this.shortageMs,
    this.retainedMs,
    this.deliveredAudioMs,
    this.decodedSamples,
    this.decodedSampleRate,
    this.trimLeadSamples,
    this.trimTailSamples,
  });
  final String pieceId;
  final int order;
  final int? characters;
  final int? sourceStartChar, sourceEndChar;
  final ReadTimingStage plannedArrival;
  final Map<String, ReadTimingStage> stages;
  final int? sampleRate, deliveredSamples, frames;
  final String? stop;
  final List<Map<String, Object?>> ranges;
  final int? deadlineMs, estimatedArrivalMs, reserveMs, shortageMs, retainedMs;
  final int? deliveredAudioMs;
  final int? decodedSamples,
      decodedSampleRate,
      trimLeadSamples,
      trimTailSamples;

  Map<String, Object?> toJson() => {
    'piece_id': pieceId,
    'order': order,
    if (characters != null) 'characters': characters,
    if (sourceStartChar != null && sourceEndChar != null)
      'source_span': {'start_char': sourceStartChar, 'end_char': sourceEndChar},
    'planned_arrival': plannedArrival.toJson(),
    'stages': {for (final e in stages.entries) e.key: e.value.toJson()},
    if (frames != null) 'frames': frames,
    if (stop != null) 'stop': stop,
    if (sampleRate != null) 'sample_rate': sampleRate,
    if (deliveredSamples != null) 'delivered_samples': deliveredSamples,
    'ranges': ranges,
    if (deadlineMs != null) 'deadline_ms': deadlineMs,
    if (estimatedArrivalMs != null) 'estimated_arrival_ms': estimatedArrivalMs,
    if (reserveMs != null) 'reserve_ms': reserveMs,
    if (shortageMs != null) 'shortage_ms': shortageMs,
    if (retainedMs != null) 'retained_ms': retainedMs,
    if (deliveredAudioMs != null) 'delivered_audio_ms': deliveredAudioMs,
    if (decodedSamples != null) 'decoded_samples': decodedSamples,
    if (decodedSampleRate != null) 'decoded_sample_rate': decodedSampleRate,
    if (trimLeadSamples != null) 'trim_lead_samples': trimLeadSamples,
    if (trimTailSamples != null) 'trim_tail_samples': trimTailSamples,
  };
}

/// Canonical derived values shared by the live Flutter view and offline CLI.
/// Text and audio are intentionally not representable in this type.
class ReadTimingSnapshot {
  const ReadTimingSnapshot({
    required this.readId,
    required this.clockOrigin,
    required this.pieces,
    required this.completion,
    required this.presentation,
    this.generationMs,
    this.retainedAudioMs,
    this.retainedRtf,
    this.legacyRtf,
    this.estimatedRetainedSampleMs,
    this.appClockMs = const {},
    this.outputObservations = const [],
  });
  final String readId, clockOrigin, completion, presentation;
  final List<ReadTimingPiece> pieces;
  final int? generationMs, retainedAudioMs;
  final double? retainedRtf, legacyRtf;
  final int? estimatedRetainedSampleMs;
  final Map<String, int?> appClockMs;
  final List<OutputTimingObservation> outputObservations;

  Map<String, Object?> toJson() => {
    'format': readTimingSnapshotFormat,
    'read_id': readId,
    'clock_origin': clockOrigin,
    'completion': completion,
    'presentation': presentation,
    'generation_ms': generationMs,
    'retained_audio_ms': retainedAudioMs,
    'retained_rtf': retainedRtf,
    'legacy_rtf': legacyRtf,
    'estimated_retained_sample_ms': estimatedRetainedSampleMs,
    if (appClockMs.isNotEmpty) ...{
      'app_clock_origin': 'read_tap',
      'app_clock_ms': appClockMs,
    },
    'pieces': pieces.map((p) => p.toJson()).toList(growable: false),
    if (outputObservations.isNotEmpty)
      'output_observations': outputObservations
          .map((row) => row.toJson())
          .toList(growable: false),
  };
  String toJsonString() => jsonEncode(toJson());
}

/// One piece's shared timeline interval. Times remain null when an arrival or
/// predecessor cursor is unknown; this DTO is independent of either clock.
class ReadTimingInterval {
  const ReadTimingInterval({
    required this.order,
    required this.arrivalMs,
    required this.deadlineMs,
    required this.outputStartMs,
    required this.outputEndMs,
    required this.outputDurationMs,
    required this.reserveMs,
    required this.shortageMs,
  });

  final int order;
  final int? arrivalMs, deadlineMs, reserveMs, shortageMs;
  final double? outputDurationMs;
  final double? outputStartMs, outputEndMs;
}

/// The versioned interval calculation used by native traces and app callback
/// observations. Inputs carry their own clock provenance; values are never
/// combined across origins.
class ReadTimingIntervalReducer {
  const ReadTimingIntervalReducer();

  static const format = 'ggtts-read-intervals/1';

  List<ReadTimingInterval> reduce({
    required String format,
    required String clockOrigin,
    required List<ReadTimingPiece> pieces,
  }) {
    if (format != ReadTimingIntervalReducer.format) {
      throw const ReadTimingFormatException(
        'unsupported read timing interval format',
      );
    }
    if (clockOrigin.isEmpty) {
      throw const ReadTimingFormatException('missing interval clock origin');
    }
    double? cursor = 0;
    final result = <ReadTimingInterval>[];
    for (var i = 0; i < pieces.length; i++) {
      final piece = pieces[i];
      final arrival = piece.estimatedArrivalMs;
      final deadline = i == 0 ? null : cursor?.round();
      final duration =
          piece.deliveredSamples != null &&
              piece.sampleRate != null &&
              piece.sampleRate! > 0
          ? piece.deliveredSamples! * 1000 / piece.sampleRate!
          : piece.deliveredAudioMs?.toDouble();
      final outputStart = arrival == null
          ? null
          : i == 0
          ? arrival.toDouble()
          : cursor == null
          ? null
          : arrival > cursor
          ? arrival.toDouble()
          : cursor;
      final outputEnd = outputStart == null || duration == null
          ? null
          : outputStart + duration;
      final reserve = arrival == null || deadline == null
          ? null
          : (deadline - arrival).clamp(0, 0x7fffffff);
      final shortage = arrival == null || deadline == null
          ? null
          : (arrival - deadline).clamp(0, 0x7fffffff);
      if (arrival == null || duration == null || (i > 0 && cursor == null)) {
        cursor = null;
      } else {
        cursor = outputEnd;
      }
      result.add(
        ReadTimingInterval(
          order: piece.order,
          arrivalMs: arrival,
          deadlineMs: deadline,
          outputStartMs: outputStart,
          outputEndMs: outputEnd,
          outputDurationMs: duration,
          reserveMs: reserve,
          shortageMs: shortage,
        ),
      );
    }
    return List.unmodifiable(result);
  }
}

class ReadTimingAppCallback {
  const ReadTimingAppCallback({
    required this.receivedAtMs,
    required this.audioMs,
  });

  final int? receivedAtMs;
  final int audioMs;
}

class ReadTimingReducer {
  const ReadTimingReducer();

  ReadTimingSnapshot reduceAppCallbacks({
    required String format,
    required String readId,
    required List<ReadTimingAppCallback> callbacks,
    Map<String, int?> appClockMs = const {},
  }) {
    if (format != readTimingAppCallbackFormat) {
      throw const ReadTimingFormatException(
        'unsupported app callback timing format',
      );
    }
    if (readId.isEmpty || readId.length > 128) {
      throw const ReadTimingFormatException('invalid app callback read_id');
    }
    var lastReceivedAt = -1;
    final pieces = <ReadTimingPiece>[];
    for (var i = 0; i < callbacks.length; i++) {
      final callback = callbacks[i];
      final receivedAt = callback.receivedAtMs;
      if (callback.audioMs < 0 ||
          (receivedAt != null &&
              (receivedAt < 0 || receivedAt < lastReceivedAt))) {
        throw const ReadTimingFormatException(
          'invalid or unordered app callback timing',
        );
      }
      if (receivedAt != null) lastReceivedAt = receivedAt;
      pieces.add(
        ReadTimingPiece(
          pieceId: 'app-$i',
          order: i,
          plannedArrival: const ReadTimingStage('unsupported'),
          stages: const {},
          sampleRate: null,
          deliveredSamples: null,
          ranges: const [],
          estimatedArrivalMs: receivedAt,
          deliveredAudioMs: callback.audioMs,
        ),
      );
    }
    final intervals = const ReadTimingIntervalReducer().reduce(
      format: ReadTimingIntervalReducer.format,
      clockOrigin: readTimingAppClockOrigin,
      pieces: pieces,
    );
    return ReadTimingSnapshot(
      readId: readId,
      clockOrigin: readTimingAppClockOrigin,
      completion: 'incomplete',
      presentation: 'unknown',
      appClockMs: Map.unmodifiable(appClockMs),
      pieces: List.unmodifiable([
        for (var i = 0; i < pieces.length; i++)
          _applyInterval(pieces[i], intervals[i]),
      ]),
    );
  }

  ReadTimingSnapshot reduce(
    ReadTimingTrace trace, {
    double? legacyRtf,
    Map<String, int?> appClockMs = const {},
  }) {
    final plans = <String, Map<String, Object?>>{};
    final stages = <String, Map<String, ReadTimingStage>>{};
    final deliveries = <String, Map<String, Object?>>{};
    final orders = <String, int>{};
    final characterCounts = <String, int>{};
    final sourceSpans = <String, List<int>>{};
    for (final e in trace.events.skip(1)) {
      final kind = e['ev'];
      if (kind == 'piece_plan') {
        final id = e['piece_id'] as String;
        if (plans.containsKey(id))
          throw const ReadTimingFormatException('duplicate piece_plan');
        final order = _nonNegativeInt(e['order'], 'piece order');
        orders[id] = order;
        characterCounts[id] = _nonNegativeInt(e['chars'], 'piece characters');
        final rawSpan = e['source_span'];
        if (e.containsKey('source_span') && rawSpan == null) {
          throw const ReadTimingFormatException('source_span cannot be null');
        }
        if (rawSpan != null) {
          if (rawSpan is! Map) {
            throw const ReadTimingFormatException(
              'source_span must be an object',
            );
          }
          final start = _nonNegativeInt(rawSpan['start_char'], 'span start');
          final end = _nonNegativeInt(rawSpan['end_char'], 'span end');
          // Source spans cover full planned text including punctuation;
          // `chars` is the pipeline's spoken-character count and may differ.
          if (end <= start) {
            throw const ReadTimingFormatException(
              'source span length mismatch',
            );
          }
          sourceSpans[id] = [start, end];
        }
        plans[id] = _stageMap(e['planned_arrival'], 'planned_arrival');
      } else if (kind == 'piece_stage') {
        final id = e['piece_id'] as String;
        if (e['order'] != null) {
          final stageOrder = _nonNegativeInt(e['order'], 'stage order');
          if (orders.containsKey(id) && orders[id] != stageOrder) {
            throw const ReadTimingFormatException('piece order changed');
          }
          orders[id] = stageOrder;
        }
        final stage = e['stage'];
        if (!const {
          'generate',
          'decode',
          'judge',
          'trim',
          'row_completion',
          'ordered_wait',
          'piece_ready',
          'callback',
          'delivery',
        }.contains(stage))
          throw const ReadTimingFormatException('unknown stage');
        final byStage = stages.putIfAbsent(id, () => {});
        if (byStage.containsKey(stage))
          throw const ReadTimingFormatException('duplicate piece stage');
        byStage[stage as String] = _parseStage(
          e['status'],
          e['offset_ms'],
          e['duration_ms'],
        );
      } else if (kind == 'piece_delivery') {
        final id = e['piece_id'] as String;
        if (deliveries.containsKey(id))
          throw const ReadTimingFormatException('duplicate piece_delivery');
        final deliveryOrder = _nonNegativeInt(e['order'], 'delivery order');
        if (orders.containsKey(id) && orders[id] != deliveryOrder) {
          throw const ReadTimingFormatException('piece order changed');
        }
        orders[id] = deliveryOrder;
        _nonNegativeInt(e['offset_ms'], 'delivery offset');
        if (e['frames'] != null) _nonNegativeInt(e['frames'], 'frames');
        _nonNegativeInt(e['decoded_samples'], 'decoded samples');
        if (_nonNegativeInt(e['decoded_sample_rate'], 'decoded sample rate') ==
                0 ||
            _nonNegativeInt(e['sample_rate'], 'sample rate') == 0) {
          throw const ReadTimingFormatException('sample rate must be positive');
        }
        _nonNegativeInt(e['trim_lead_samples'], 'trim lead samples');
        _nonNegativeInt(e['trim_tail_samples'], 'trim tail samples');
        _nonNegativeInt(e['delivered_samples'], 'delivered samples');
        if (!const {'eos', 'cap', 'abort', null}.contains(e['stop'])) {
          throw const ReadTimingFormatException('invalid stop reason');
        }
        if (e['ranges'] is! List) {
          throw const ReadTimingFormatException(
            'delivery ranges must be a list',
          );
        }
        deliveries[id] = e;
      }
    }
    final ids = {...plans.keys, ...stages.keys, ...deliveries.keys};
    final pieceOrders = <int>{};
    final pieces = <ReadTimingPiece>[];
    for (final id in ids) {
      final order = orders[id];
      final plan = plans[id] ?? const <String, Object?>{'kind': 'unsupported'};
      if (order == null ||
          (trace.endStatus == 'completed' && !plans.containsKey(id)) ||
          !pieceOrders.add(order)) {
        throw const ReadTimingFormatException(
          'piece events do not join to a unique plan',
        );
      }
      final d = deliveries[id];
      final retainedSamples = _retainedSamples(d);
      final rate = d?['sample_rate'] as int?;
      final retainedMs = rate == null || rate <= 0 || retainedSamples == null
          ? null
          : (retainedSamples * 1000 / rate).round();
      final deliveredSamples = d?['delivered_samples'] as int?;
      final deliveredAudioMs =
          rate == null || rate <= 0 || deliveredSamples == null
          ? null
          : (deliveredSamples * 1000 / rate).round();
      // Keep the exact set of reported stages. Synthesizing unsupported rows
      // changes the canonical v1.0.10 snapshot and breaks strict replay.
      // The presentation layer labels absent measurements as unknown.
      final pieceStages = stages[id] ?? const <String, ReadTimingStage>{};
      final arrival = pieceStages['delivery']?.offsetMs;
      pieces.add(
        ReadTimingPiece(
          pieceId: id,
          order: order,
          characters: characterCounts[id],
          sourceStartChar: sourceSpans[id]?[0],
          sourceEndChar: sourceSpans[id]?[1],
          plannedArrival: ReadTimingStage(
            plan['kind'] as String,
            offsetMs: plan['offset_ms'] as int?,
          ),
          stages: Map.unmodifiable(pieceStages),
          frames: d?['frames'] as int?,
          stop: d?['stop'] as String?,
          sampleRate: rate,
          deliveredSamples: d?['delivered_samples'] as int?,
          ranges: (d?['ranges'] as List? ?? const [])
              .whereType<Map>()
              .map((r) => Map<String, Object?>.from(r))
              .toList(growable: false),
          estimatedArrivalMs: arrival ?? d?['offset_ms'] as int?,
          retainedMs: retainedMs,
          deliveredAudioMs: deliveredAudioMs,
          decodedSamples: d?['decoded_samples'] as int?,
          decodedSampleRate: d?['decoded_sample_rate'] as int?,
          trimLeadSamples: d?['trim_lead_samples'] as int?,
          trimTailSamples: d?['trim_tail_samples'] as int?,
        ),
      );
    }
    pieces.sort((a, b) => a.order.compareTo(b.order));
    if (trace.endStatus == 'completed' &&
        (deliveries.length != pieces.length || plans.length != pieces.length)) {
      throw const ReadTimingFormatException(
        'completed read is missing plan or delivery events',
      );
    }
    if (trace.endStatus == 'completed' &&
        sourceSpans.isNotEmpty &&
        sourceSpans.length != pieces.length) {
      throw const ReadTimingFormatException('source spans are partial');
    }
    if (trace.endStatus == 'completed' && sourceSpans.isNotEmpty) {
      var cursor = 0;
      for (final p in pieces) {
        if (p.sourceStartChar == null ||
            p.sourceStartChar! < cursor ||
            p.sourceEndChar == null) {
          throw const ReadTimingFormatException(
            'source spans overlap or are unordered',
          );
        }
        cursor = p.sourceEndChar!;
      }
    }
    final intervals = const ReadTimingIntervalReducer().reduce(
      format: ReadTimingIntervalReducer.format,
      clockOrigin: trace.origin,
      pieces: pieces,
    );
    var generationTotal = 0;
    var generationKnown = pieces.isNotEmpty;
    double retainedTotalMs = 0;
    var allRetainedKnown = true;
    double? firstRetainedSampleMs;
    final reduced = <ReadTimingPiece>[];
    for (var i = 0; i < pieces.length; i++) {
      final p = pieces[i];
      final retained = p.retainedMs;
      final interval = intervals[i];
      final outputStart = interval.outputStartMs;
      if (firstRetainedSampleMs == null &&
          outputStart != null &&
          p.sampleRate != null &&
          p.sampleRate! > 0) {
        final retainedStart = _firstRetainedSample(deliveries[p.pieceId]);
        if (retainedStart != null) {
          firstRetainedSampleMs =
              outputStart + retainedStart * 1000 / p.sampleRate!;
        }
      }
      if (retained == null)
        allRetainedKnown = false;
      else if (p.sampleRate != null && p.sampleRate! > 0) {
        retainedTotalMs +=
            _rangeSamples(deliveries[p.pieceId], 'retained')! *
            1000 /
            p.sampleRate!;
      }
      final gen = p.stages['generate'];
      if (gen?.durationMs == null) {
        generationKnown = false;
      } else {
        generationTotal += gen!.durationMs!;
      }
      reduced.add(_applyInterval(p, interval));
    }
    final generation =
        trace.endGenerationMs ?? (generationKnown ? generationTotal : null);
    final retainedAudio = allRetainedKnown ? retainedTotalMs.round() : null;
    if (trace.endStatus == 'completed' && trace.endSamples != null) {
      final delivered = pieces.fold<int>(
        0,
        (sum, p) => sum + (p.deliveredSamples ?? 0),
      );
      if (pieces.any((p) => p.deliveredSamples == null) ||
          delivered != trace.endSamples) {
        throw const ReadTimingFormatException(
          'read_end sample total does not match pieces',
        );
      }
    }
    if (trace.endStatus == 'completed' && trace.endSamples == null) {
      throw const ReadTimingFormatException(
        'completed read has no delivered sample total',
      );
    }
    return ReadTimingSnapshot(
      readId: trace.readId,
      clockOrigin: trace.origin,
      outputObservations: trace.outputObservations,
      pieces: List.unmodifiable(reduced),
      completion: trace.endStatus ?? 'incomplete',
      presentation: 'unknown',
      generationMs: generation,
      retainedAudioMs: retainedAudio,
      retainedRtf:
          generation == null || retainedAudio == null || retainedAudio == 0
          ? null
          : generation / retainedAudio,
      legacyRtf: legacyRtf,
      estimatedRetainedSampleMs: firstRetainedSampleMs?.round(),
      appClockMs: Map.unmodifiable(appClockMs),
    );
  }
}

ReadTimingPiece _applyInterval(
  ReadTimingPiece piece,
  ReadTimingInterval interval,
) => ReadTimingPiece(
  pieceId: piece.pieceId,
  order: piece.order,
  characters: piece.characters,
  sourceStartChar: piece.sourceStartChar,
  sourceEndChar: piece.sourceEndChar,
  plannedArrival: piece.plannedArrival,
  stages: piece.stages,
  sampleRate: piece.sampleRate,
  deliveredSamples: piece.deliveredSamples,
  ranges: piece.ranges,
  frames: piece.frames,
  stop: piece.stop,
  deadlineMs: interval.deadlineMs,
  estimatedArrivalMs: interval.arrivalMs,
  reserveMs: interval.reserveMs,
  shortageMs: interval.shortageMs,
  retainedMs: piece.retainedMs,
  deliveredAudioMs: piece.deliveredAudioMs,
  decodedSamples: piece.decodedSamples,
  decodedSampleRate: piece.decodedSampleRate,
  trimLeadSamples: piece.trimLeadSamples,
  trimTailSamples: piece.trimTailSamples,
);

Map<String, Object?> _stageMap(Object? value, String name) {
  if (value is! Map)
    throw ReadTimingFormatException('$name must be a status object');
  final map = Map<String, Object?>.from(value);
  final status = map['kind'];
  if (!const {'estimated', 'unsupported'}.contains(status) ||
      map.keys.any((key) => !const {'kind', 'offset_ms'}.contains(key))) {
    throw ReadTimingFormatException('invalid $name status');
  }
  if (status == 'unsupported' && map.length != 1) {
    throw ReadTimingFormatException('unsupported $name has a value');
  }
  if (status == 'estimated') _nonNegativeInt(map['offset_ms'], '$name offset');
  return map;
}

ReadTimingStage _parseStage(Object? status, Object? offset, Object? duration) {
  if (!const {
    'observed',
    'estimated',
    'unsupported',
    'not_applicable',
  }.contains(status)) {
    throw const ReadTimingFormatException('invalid stage status');
  }
  if (status == 'unsupported' || status == 'not_applicable') {
    if (offset != null || duration != null)
      throw const ReadTimingFormatException('unsupported stage has a value');
    return ReadTimingStage(status as String);
  }
  final ms = offset == null ? null : _nonNegativeInt(offset, 'stage offset');
  final dur = duration == null
      ? null
      : _nonNegativeInt(duration, 'stage duration');
  if (status == 'estimated' && ms == null) {
    throw const ReadTimingFormatException('estimated stage has no offset');
  }
  if (ms == null && dur == null) {
    throw const ReadTimingFormatException('measured stage has no value');
  }
  return ReadTimingStage(status as String, offsetMs: ms, durationMs: dur);
}

int _nonNegativeInt(Object? value, String label) {
  if (value is! int || value < 0)
    throw ReadTimingFormatException('invalid $label');
  return value;
}

int? _retainedSamples(Map<String, Object?>? delivery) {
  if (delivery == null) return null;
  final samples = delivery['delivered_samples'];
  final ranges = delivery['ranges'];
  if (samples is! int || samples < 0 || ranges is! List) return null;
  var cursor = 0, retained = 0;
  for (final item in ranges) {
    if (item is! Map) return null;
    final start = item['start'], end = item['end'], kind = item['kind'];
    if (start is! int ||
        end is! int ||
        start != cursor ||
        end <= start ||
        !const {
          'lead',
          'retained',
          'normal_punctuation',
          'extra_hold',
        }.contains(kind)) {
      throw const ReadTimingFormatException(
        'invalid or non-contiguous sample ranges',
      );
    }
    if (kind == 'retained') retained += end - start;
    cursor = end;
  }
  if (cursor != samples)
    throw const ReadTimingFormatException(
      'sample ranges do not cover delivered output',
    );
  return retained;
}

int? _rangeSamples(Map<String, Object?>? delivery, String kind) {
  if (delivery == null || delivery['ranges'] is! List) return null;
  var total = 0;
  for (final range in delivery['ranges'] as List) {
    if (range is! Map) return null;
    if (range['kind'] != kind) continue;
    final start = range['start'], end = range['end'];
    if (start is! int || end is! int || end < start) return null;
    total += end - start;
  }
  return total;
}

int? _firstRetainedSample(Map<String, Object?>? delivery) {
  if (delivery == null || delivery['ranges'] is! List) return null;
  for (final range in delivery['ranges'] as List) {
    if (range is! Map) return null;
    if (range['kind'] != 'retained') continue;
    final start = range['start'], end = range['end'];
    if (start is! int || end is! int || end <= start) continue;
    return start;
  }
  return null;
}
