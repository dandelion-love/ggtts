import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/android_model_binding.dart';
import 'package:ggtts_app/android_shared_model_storage.dart';
import 'package:ggtts_app/verified_model_transfer.dart';

class Lease implements SharedModelLeaseHandle {
  Lease(this.paths, this.label, this.released);
  @override
  final Map<String, String> paths;
  @override
  Map<String, SharedModelPin> get pins => const {};
  final String label;
  final List<String> released;
  @override
  Future<void> release() async {
    released.add(label);
  }
}

void main() {
  final voice = Uri.parse('content://provider/document/voice');
  test(
    'manual voice and published model share a worker-owned lifetime',
    () async {
      final released = <String>[];
      Future<void> Function()? held;
      final bound = await bindAndroidModelDocuments(
        document: {
          'load': {'model': 'published', 'voice': voice.toString()},
        },
        openManual: (files) async {
          expect(files, {'voice': voice});
          return Lease({'voice': '/proc/self/fd/7'}, 'manual', released);
        },
        bindPublished: (document, adopt) async {
          expect((document['load'] as Map)['voice'], '/proc/self/fd/7');
          final model = Lease(
            {'model': '/proc/self/fd/8'},
            'published',
            released,
          );
          adopt(model.release);
          (document['load'] as Map)['model'] = '/proc/self/fd/8';
          return document;
        },
        adopt: (release) => held = release,
        cancelled: () => false,
      );
      expect((bound['load'] as Map)['voice'], '/proc/self/fd/7');
      expect(released, isEmpty);
      await held!();
      expect(released, ['published', 'manual']);
    },
  );

  test(
    'cancellation after opening manual files releases them before returning',
    () async {
      final released = <String>[];
      await expectLater(
        bindAndroidModelDocuments(
          document: {
            'load': {'voice': voice.toString()},
          },
          openManual: (_) async =>
              Lease({'voice': '/proc/self/fd/7'}, 'manual', released),
          bindPublished: (_, _) => throw StateError('must not run'),
          adopt: (_) => fail('must not adopt'),
          cancelled: () => true,
        ),
        throwsA(isA<ModelTransferCancelled>()),
      );
      expect(released, ['manual']);
    },
  );
}
