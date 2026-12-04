import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/read_cleanup.dart';
import 'package:ggtts_app/read_worker_outcome.dart';
import 'package:ggtts_app/resident_model.dart';

void main() {
  test(
    'failed attach still closes the model and reports the failure',
    () async {
      var closes = 0;
      final events = <Map<String, Object?>>[];
      await runReadOutcome(
        generate: () async => throw StateError('attach failed'),
        cleanup: () => closeReadResources(
          closeAudio: () {},
          closeModel: () {
            closes++;
          },
        ),
        finish: () => 'unexpected',
        discard: () async {},
        send: events.add,
      );
      expect(closes, 1);
      expect(events.single['error'], contains('attach failed'));
    },
  );

  test(
    'failed audio release still closes model and retains both failures',
    () async {
      var closes = 0;
      await expectLater(
        closeReadResources(
          closeAudio: () => throw StateError('audio release failed'),
          closeModel: () {
            closes++;
            throw StateError('model free failed');
          },
        ),
        throwsA(
          isA<ResidentCleanupFailure>()
              .having(
                (e) => e.toString(),
                'message',
                contains('audio release failed'),
              )
              .having(
                (e) => e.toString(),
                'message',
                contains('model free failed'),
              ),
        ),
      );
      expect(closes, 1);
    },
  );
}
