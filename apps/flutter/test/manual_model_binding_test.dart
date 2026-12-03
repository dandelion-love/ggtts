import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/android_shared_model_storage.dart';
import 'package:ggtts_app/manual_model_binding.dart';

class FakeLease implements SharedModelLeaseHandle {
  FakeLease(this.paths);
  @override
  final Map<String, String> paths;
  @override
  Map<String, SharedModelPin> get pins => const {};
  bool released = false;
  @override
  Future<void> release() async {
    released = true;
  }
}

void main() {
  final model = Uri.parse('content://provider/document/model');
  test(
    'binds the selected documents without changing saved settings',
    () async {
      final settings = <String, Object?>{
        'load': {'model': model.toString(), 'codec': '/local/codec'},
      };
      final lease = FakeLease({'model': '/proc/self/fd/7'});
      Future<void> Function()? held;
      final bound = await bindManualModelLease(
        document: settings,
        selected: {'model': model},
        lease: lease,
        adopt: (release) => held = release,
      );
      expect((bound['load'] as Map)['model'], '/proc/self/fd/7');
      expect((bound['load'] as Map)['codec'], '/local/codec');
      expect((settings['load'] as Map)['model'], model.toString());
      expect(lease.released, isFalse);
      await held!();
      expect(lease.released, isTrue);
    },
  );

  test('a changed selection or failed adoption releases the lease', () async {
    for (final changed in [true, false]) {
      final lease = FakeLease({'model': '/proc/self/fd/7'});
      await expectLater(
        bindManualModelLease(
          document: {
            'load': {
              'model': changed
                  ? 'content://provider/document/other'
                  : model.toString(),
            },
          },
          selected: {'model': model},
          lease: lease,
          adopt: (_) => throw StateError('busy'),
        ),
        throwsStateError,
      );
      expect(lease.released, isTrue);
    }
  });

  test(
    'a provider document without a lease is never sent to the engine',
    () async {
      final lease = FakeLease({'model': '/proc/self/fd/7'});
      await expectLater(
        bindManualModelLease(
          document: {
            'load': {
              'model': model.toString(),
              'voice': 'content://provider/document/voice',
            },
          },
          selected: {'model': model},
          lease: lease,
          adopt: (_) {},
        ),
        throwsStateError,
      );
      expect(lease.released, isTrue);
    },
  );
}
