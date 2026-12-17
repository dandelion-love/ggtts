import 'dart:convert';
import 'dart:io';
import 'dart:isolate';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/main.dart' show renderWithSession;
import 'package:ggtts_app/output_timing.dart';
import 'package:ggtts_app/playback_session.dart';
import 'package:ggtts_app/read_timing.dart';
import 'package:ggtts_app/shared_engine_session.dart';

import 'session_evidence_test.dart' show EvidenceApi, PresentedPlayback;

const _rate = 24000;
const _pieces = [
  [1.0, 2.0],
  [3.0, 4.0, 5.0],
];

String _event(String kind, Map<String, Object?> fields) => jsonEncode({
  'format': readTimingFormat,
  'read_id': 'r1',
  'ev': kind,
  ...fields,
});

class _Api extends EvidenceApi implements TimingModelApi {
  @override
  bool get supportsReadTiming => true;

  @override
  Map<String, Object?> capabilities(int handle) => {'cancellable': true};

  @override
  void render(
    int handle,
    String text,
    Map<String, Object?> options,
    bool Function(Pcm) onPiece,
    int? token,
  ) {
    for (final samples in _pieces) {
      if (!onPiece(Pcm(Float32List.fromList(samples), _rate))) break;
    }
  }

  @override
  void renderWithTiming(
    int handle,
    String text,
    Map<String, Object?> options,
    bool Function(Pcm) onPiece,
    int? token,
    void Function(String) onTiming,
  ) {
    final events = [
      _event('read_start', {'origin': 'read_start', 'offset_ms': 0}),
    ];
    var sum = 0;
    var complete = false;
    try {
      for (final (i, samples) in _pieces.indexed) {
        final id = {'order': i, 'piece_id': '$i'};
        events.add(
          _event('piece_stage', {
            ...id,
            'stage': 'delivery',
            'status': 'observed',
            'offset_ms': i,
          }),
        );
        sum += samples.length;
        if (!onPiece(Pcm(Float32List.fromList(samples), _rate))) return;
        events.add(
          _event('piece_plan', {
            ...id,
            'chars': 1,
            'planned_arrival': {'kind': 'unsupported'},
          }),
        );
        events.add(
          _event('piece_delivery', {
            ...id,
            'offset_ms': i,
            'frames': 1,
            'stop': 'eos',
            'sample_rate': _rate,
            'decoded_samples': samples.length,
            'decoded_sample_rate': _rate,
            'trim_lead_samples': 0,
            'trim_tail_samples': 0,
            'delivered_samples': samples.length,
            'ranges': [
              {'kind': 'retained', 'start': 0, 'end': samples.length},
            ],
          }),
        );
      }
      complete = true;
    } finally {
      for (final e in events) {
        onTiming(e);
      }
      onTiming(
        _event('read_end', {
          'status': complete ? 'completed' : 'cancelled',
          'delivered_samples': sum,
        }),
      );
    }
  }
}

class _Playback extends PresentedPlayback
    implements PlaybackOutputTimingSource {
  _Playback(this.stop);
  final bool stop;
  final samples = <double>[];
  var attempts = 0;
  var observations = 0;
  var drained = false;

  @override
  bool get supportsOutputTiming => true;

  @override
  int push(Float32List pcm) {
    if (++attempts == 1)
      return -1; // backpressure, then retry the identical PCM
    if (stop && pcm.first == 3) return -3;
    samples.addAll(pcm);
    return super.push(pcm);
  }

  @override
  int head() {
    drained = true;
    return frames;
  }

  @override
  PlaybackOutputSnapshot? outputTiming() {
    observations++;
    if (stop && attempts >= 3) return null;
    final queued = drained ? 0 : 1;
    return PlaybackOutputSnapshot(
      epoch: 0,
      acceptedFrames: frames,
      writtenFrames: frames - queued,
      fifoPendingFrames: queued,
      cursorFrames: drained ? frames : null,
      paused: false,
    );
  }
}

Future<(_Playback, List<Map>)> _run({
  required bool capture,
  required bool stop,
}) async {
  final root = await Directory.systemTemp.createTemp('ggtts-output-timing-');
  final port = ReceivePort();
  final playback = _Playback(stop);
  final session = SharedEngineSession(_Api());
  final messages = <Map>[];
  final listener = port.listen((event) {
    if (event is Map) messages.add(event);
  });
  try {
    await renderWithSession(
      {
        'port': port.sendPort,
        'audio': 1,
        'library': root.path,
        'text': 'private fixture',
        'load': {'load': {}},
        'render': {
          'output': {'stream': 'raw'},
        },
        'options': <String, Object?>{},
        'cancellable': true,
        'token': 7,
        'captureReadTiming': capture,
      },
      session,
      attachAudio: (_) => playback,
    );
    await Future<void>.delayed(Duration.zero);
    return (playback, messages);
  } finally {
    await session.close();
    await listener.cancel();
    port.close();
    await root.delete(recursive: true);
  }
}

void main() {
  test(
    'Android output observation preserves ordered PCM, backpressure and Stop',
    () async {
      for (final stop in [false, true]) {
        final (plain, unfollowed) = await _run(capture: false, stop: stop);
        final (traced, messages) = await _run(capture: true, stop: stop);
        expect(plain.observations, 0);
        expect(traced.samples, plain.samples);
        expect(traced.attempts, plain.attempts);
        final outcome = stop ? 'stopped' : 'done';
        expect(unfollowed.last[outcome], true);
        expect(messages.last[outcome], true);
        final jsonl = messages
            .map((m) => m['readTimingEvent'])
            .whereType<String>()
            .join('\n');
        expect(jsonl, isNot(contains('private fixture')));
        final trace = ReadTimingTrace.parseJsonLines(jsonl);
        expect(trace.outputObservations.map((e) => e.pieceId), [
          '0',
          '1',
          null,
        ]);
        final first = trace.outputObservations.first;
        expect(first.pieceAcceptedFrames, 2);
        expect(first.snapshot!.acceptedFrames, 2);
        expect(first.snapshot!.writtenFrames, 1);
        expect(first.snapshot!.fifoPendingFrames, 1);
        expect(first.snapshot!.cursorFrames, isNull);
        expect(first.snapshot!.trackPendingFrames, isNull);
        if (stop) {
          expect(trace.endStatus, 'cancelled');
          expect(trace.outputObservations[1].snapshot, isNull);
          expect(trace.outputObservations.last.snapshot, isNull);
        } else {
          expect(trace.endStatus, 'completed');
          expect(trace.outputObservations[1].pieceAcceptedFrames, 3);
          final finalSnapshot = trace.outputObservations.last.snapshot!;
          expect(finalSnapshot.cursorFrames, 5);
          expect(finalSnapshot.trackPendingFrames, 0);
          final projected = const ReadTimingReducer().reduce(trace);
          expect(projected.presentation, 'unknown');
          expect(projected.toJson()['output_observations'], hasLength(3));
        }
      }
    },
  );

  test('stale output epochs do not overwrite the newest data', () {
    final joined = <String>[
      _event('read_start', {'origin': 'read_start', 'offset_ms': 0}),
    ];
    for (final order in [0, 1, 2]) {
      joined.add(
        _event('piece_stage', {
          'order': order,
          'piece_id': '$order',
          'stage': 'delivery',
          'status': 'observed',
          'offset_ms': order,
        }),
      );
    }
    for (final (order, epoch) in [3, 2, 3].indexed) {
      joined.add(
        _event(
          'output_observation',
          OutputTimingObservation(
            order: order,
            callbackStartMs: order,
            elapsedMs: order,
            sampleRate: _rate,
            pieceSamples: 1,
            pieceAcceptedStartFrame: order,
            snapshot: PlaybackOutputSnapshot(
              epoch: epoch,
              acceptedFrames: order + 1,
              writtenFrames: 1,
              fifoPendingFrames: order,
              cursorFrames: order == 0 ? 1 : 0,
              paused: false,
            ),
          ).toJson(),
        ),
      );
    }
    joined.add(
      _event('read_end', {'status': 'cancelled', 'delivered_samples': 3}),
    );
    final trace = ReadTimingTrace.parseJsonLines(joined.join('\n'));
    expect(trace.outputObservations.map((e) => e.order), [0]);
    expect(trace.outputObservations.single.snapshot!.cursorFrames, 1);
  });
}
