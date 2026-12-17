import 'dart:convert';
import 'dart:typed_data';

import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/output_timing.dart';
import 'package:ggtts_app/pcm_queue.dart';
import 'package:ggtts_app/playback_session.dart';
import 'package:ggtts_app/read_timing.dart';
import 'package:integration_test/integration_test.dart';

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('AudioTrack reports passive output progress for identical PCM', (
    tester,
  ) async {
    const rate = 24000;
    const framesPerPiece = 12000;
    const total = 2 * framesPerPiece;
    final silence = Float32List(framesPerPiece);

    for (final observe in [false, true]) {
      final audio = PlaybackSession.reserve();
      expect(audio, isNotNull);
      final output = audio!;
      final lines = <String>[];
      final recorder = observe
          ? OutputTimingRecorder(output.outputTiming)
          : null;
      String event(String kind, Map<String, Object?> fields) => jsonEncode({
        'format': readTimingFormat,
        'ev': kind,
        'read_id': 'r1',
        ...fields,
      });
      try {
        expect(output.usesPresentationTracking, isTrue);
        expect(output.init(sampleRate: rate), 0);
        final queue = PcmQueue(output.push);
        final fixtureClock = Stopwatch()..start();
        final deliveryOffsets = <int>[];
        for (var i = 0; i < 2; i++) {
          if (recorder != null)
            deliveryOffsets.add(fixtureClock.elapsedMilliseconds);
          if (recorder == null) {
            queue.add(silence);
          } else {
            recorder.piece(rate, framesPerPiece, () => queue.add(silence));
          }
        }
        await tester.runAsync(() async {
          final deadline = Stopwatch()..start();
          while (output.head() < total &&
              deadline.elapsed < const Duration(seconds: 6)) {
            await Future<void>.delayed(const Duration(milliseconds: 30));
          }
        });
        expect(output.submitted(), total);
        expect(output.head(), total);
        if (recorder != null) {
          recorder.nativeEvent(
            event('read_start', {'origin': 'read_start', 'offset_ms': 0}),
            lines.add,
          );
          for (var i = 0; i < 2; i++) {
            final id = {'order': i, 'piece_id': '$i'};
            recorder.nativeEvent(
              event('piece_plan', {
                ...id,
                'chars': 1,
                'planned_arrival': {'kind': 'unsupported'},
              }),
              lines.add,
            );
            recorder.nativeEvent(
              event('piece_stage', {
                ...id,
                'stage': 'delivery',
                'status': 'observed',
                'offset_ms': deliveryOffsets[i],
              }),
              lines.add,
            );
            recorder.nativeEvent(
              event('piece_delivery', {
                ...id,
                'offset_ms': deliveryOffsets[i],
                'frames': 1,
                'stop': 'eos',
                'decoded_samples': framesPerPiece,
                'decoded_sample_rate': rate,
                'trim_lead_samples': 0,
                'trim_tail_samples': 0,
                'sample_rate': rate,
                'delivered_samples': framesPerPiece,
                'ranges': [
                  {'kind': 'retained', 'start': 0, 'end': framesPerPiece},
                ],
              }),
              lines.add,
            );
          }
          recorder.nativeEvent(
            event('read_end', {
              'status': 'completed',
              'delivered_samples': total,
            }),
            lines.add,
          );
          recorder.finish(readTimingFormat, lines.add);
          final trace = ReadTimingTrace.parseJsonLines(lines.join('\n'));
          expect(trace.outputObservations.map((row) => row.pieceId), [
            '0',
            '1',
            null,
          ]);
          expect(
            trace.outputObservations.first.pieceAcceptedFrames,
            framesPerPiece,
          );
          expect(
            trace.outputObservations[1].pieceAcceptedFrames,
            framesPerPiece,
          );
          final drained = trace.outputObservations.last.snapshot!;
          expect(drained.acceptedFrames, total);
          expect(drained.writtenFrames, total);
          expect(drained.fifoPendingFrames, 0);
          expect(
            const ReadTimingReducer().reduce(trace).presentation,
            'unknown',
          );
          for (final line in lines) {
            debugPrint('ggtts-output-fixture $line');
          }
        }
      } finally {
        expect(output.release(), 0);
      }
    }
    debugPrint('ggtts-output-fixture PASS');
  });
}
