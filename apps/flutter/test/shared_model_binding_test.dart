import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/android_shared_model_storage.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/main.dart';
import 'package:ggtts_app/shared_model_binding.dart';
import 'package:ggtts_app/retired_decoder_cleanup.dart';

class _Lease implements SharedModelLeaseHandle {
  _Lease(this.paths, this.pins);
  @override
  final Map<String, String> paths;
  @override
  final Map<String, SharedModelPin> pins;
  var released = false;
  var failRelease = false;
  @override
  Future<void> release() async {
    if (failRelease) throw StateError('release failed');
    released = true;
  }
}

void main() {
  setUp(ResidentWorkerClient.resetFenceForTesting);
  tearDown(ResidentWorkerClient.resetFenceForTesting);
  PublishedModelFile file(String role, String digest) => PublishedModelFile(
    role: role,
    filename: '$role.gguf',
    url: Uri.https('example.test', '/$role'),
    sizeBytes: 10,
    sha256: digest * 64,
    licence: 'test',
  );
  PublishedModel model({String? speaker = 'voice_a'}) => PublishedModel(
    id: 'release',
    title: 'Release',
    description: '',
    engine: 'qwen3-tts',
    sizeBytes: 20,
    voices: 1,
    isDefault: false,
    defaultSpeaker: speaker,
    files: [file('talker', 'a'), file('codec', 'b')],
  );
  _Lease lease() => _Lease(
    {'model': '/proc/self/fd/21', 'codec': '/proc/self/fd/22'},
    {
      'model': SharedModelPin(10, 'a' * 64),
      'codec': SharedModelPin(10, 'b' * 64),
    },
  );

  test(
    'binds the exact pinned release without persisting descriptor paths',
    () async {
      final held = lease();
      Future<void> Function()? release;
      final saved = <String, Object?>{
        'load': {'model': 'release', 'offline': true},
        'render': {'seed': 7},
      };
      final bound = await bindSharedModelLease(
        model: model(),
        lease: held,
        document: saved,
        adopt: (callback) => release = callback,
      );
      expect((bound['load'] as Map)['model'], '/proc/self/fd/21');
      expect((bound['load'] as Map)['codec'], '/proc/self/fd/22');
      expect((bound['load'] as Map)['speaker'], 'voice_a');
      expect((bound['load'] as Map)['engine'], 'qwen3-tts');
      expect((saved['load'] as Map)['model'], 'release');
      expect((saved['load'] as Map).containsKey('codec'), isFalse);
      expect(held.released, isFalse);
      await release!();
      expect(held.released, isTrue);
    },
  );

  test('binds the release LiteRT export as load.codec_litert', () async {
    final litert = PublishedModel(
      id: 'release',
      title: 'Release',
      description: '',
      engine: 'qwen3-tts',
      sizeBytes: 30,
      voices: 1,
      isDefault: false,
      defaultSpeaker: 'voice_a',
      files: [
        file('talker', 'a'),
        file('codec', 'b'),
        PublishedModelFile(
          role: 'codec_litert',
          filename: 'codec.tflite',
          url: Uri.https('example.test', '/codec_litert'),
          sizeBytes: 10,
          sha256: 'c' * 64,
          licence: 'test',
          optional: true,
          codecRuntimes: const ['auto', 'litert-gpu-fp16', 'litert-gpu'],
        ),
      ],
    );
    _Lease held() => _Lease(
      {
        'model': '/proc/self/fd/21',
        'codec': '/proc/self/fd/22',
        'codec_litert': '/proc/self/fd/23',
      },
      {
        'model': SharedModelPin(10, 'a' * 64),
        'codec': SharedModelPin(10, 'b' * 64),
        'codec_litert': SharedModelPin(10, 'c' * 64),
      },
    );
    final bound = await bindSharedModelLease(
      model: litert,
      lease: held(),
      document: {
        'load': {'model': 'release'},
      },
      adopt: (_) {},
    );
    expect((bound['load'] as Map)['codec_litert'], '/proc/self/fd/23');
    final read = <String, Object?>{'load': <String, Object?>{}};
    applySharedModelForRead(read, bound);
    expect((read['load'] as Map)['codec_litert'], '/proc/self/fd/23');
    final chosen = await bindSharedModelLease(
      model: litert,
      lease: held(),
      document: {
        'load': {'model': 'release', 'codec_litert': '/chosen.tflite'},
      },
      adopt: (_) {},
    );
    expect((chosen['load'] as Map)['codec_litert'], '/chosen.tflite');
    expect(
      replacementDecoderIsEffective(chosen, held().paths, {
        'codec_litert': 'c' * 64,
      }, 'c' * 64),
      isFalse,
    );
    expect(
      replacementDecoderIsEffective(bound, held().paths, {
        'codec_litert': 'c' * 64,
      }, 'c' * 64),
      isTrue,
    );
    // Installed without the optional export: it still binds, on ggml.
    final without = await bindSharedModelLease(
      model: litert,
      lease: lease(),
      document: {
        'load': {'model': 'release'},
      },
      adopt: (_) {},
    );
    expect((without['load'] as Map).containsKey('codec_litert'), isFalse);
    expect((without['load'] as Map)['codec'], '/proc/self/fd/22');
    // A load naming a runtime the export is not for never gets it: the
    // engine refuses codec_litert beside codec_runtime ggml.
    for (final runtime in ['ggml', 'litert-cpu']) {
      final named = await bindSharedModelLease(
        model: litert,
        lease: held(),
        document: {
          'load': {'model': 'release', 'codec_runtime': runtime},
        },
        adopt: (_) {},
      );
      expect(
        (named['load'] as Map).containsKey('codec_litert'),
        isFalse,
        reason: runtime,
      );
      expect((named['load'] as Map)['codec_runtime'], runtime);
    }
    for (final runtime in ['auto', 'litert-gpu-fp16', 'litert-gpu']) {
      final named = await bindSharedModelLease(
        model: litert,
        lease: held(),
        document: {
          'load': {'model': 'release', 'codec_runtime': runtime},
        },
        adopt: (_) {},
      );
      expect(
        (named['load'] as Map)['codec_litert'],
        '/proc/self/fd/23',
        reason: runtime,
      );
    }
  });

  test('mismatched pins, stale selection, and missing default voice release the lease', () async {
    for (final problem in ['pin', 'selection', 'speaker']) {
      final held = lease();
      if (problem == 'pin') held.pins['model'] = SharedModelPin(10, 'f' * 64);
      await expectLater(
        bindSharedModelLease(
          model: model(speaker: problem == 'speaker' ? null : 'voice_a'),
          lease: held,
          document: {
            'load': {'model': problem == 'selection' ? 'other' : 'release'},
          },
          adopt: (_) => fail('invalid lease was adopted'),
        ),
        throwsStateError,
        reason: problem,
      );
      expect(held.released, isTrue, reason: problem);
    }
  });

  test(
    'failed adoption releases the lease and reports cleanup failure',
    () async {
      final held = lease()..failRelease = true;
      await expectLater(
        bindSharedModelLease(
          model: model(),
          lease: held,
          document: {
            'load': {'model': 'release'},
          },
          adopt: (_) => throw StateError('busy'),
        ),
        throwsA(isA<SharedModelLeaseCleanupFailure>()),
      );
    },
  );

  test('a bound lease is owned by the resident worker until close', () async {
    final held = lease();
    final worker = ResidentWorkerClient();
    await bindSharedModelLease(
      model: model(),
      lease: held,
      document: {
        'load': {'model': 'release'},
      },
      adopt: worker.adoptModelLease,
    );
    expect(held.released, isFalse);
    await worker.close();
    expect(held.released, isTrue);
  });

  test(
    'reads use the held descriptors and retain an explicitly selected voice',
    () {
      final bound = <String, Object?>{
        'load': {
          'model': '/proc/self/fd/7',
          'codec': '/proc/self/fd/8',
          'voice': '/proc/self/fd/9',
          'engine': 'qwen3-tts',
          'speaker': 'default',
        },
      };
      final read = <String, Object?>{
        'load': {'model': 'release', 'speaker': 'chosen', 'threads': 4},
      };
      applySharedModelForRead(read, bound, speaker: 'chosen');
      expect(read['load'], {
        'model': '/proc/self/fd/7',
        'codec': '/proc/self/fd/8',
        'voice': '/proc/self/fd/9',
        'engine': 'qwen3-tts',
        'speaker': 'chosen',
        'threads': 4,
      });
      final defaultRead = <String, Object?>{
        'load': {'model': 'release'},
      };
      applySharedModelForRead(defaultRead, bound);
      expect((defaultRead['load'] as Map)['speaker'], 'default');
      expect((bound['load'] as Map)['model'], '/proc/self/fd/7');
    },
  );

  test('a read takes the prepared offline value unless it steers', () {
    Map<String, Object?> read(bool offline) => {
      'load': <String, Object?>{'offline': offline},
    };
    for (final (prepared, own, want) in [
      (false, true, false),
      (true, true, true),
      (true, false, true),
      (null, true, true),
    ]) {
      final doc = read(own);
      matchPreparedOffline(doc, {'render': <String, Object?>{}}, prepared);
      expect(
        (doc['load'] as Map)['offline'],
        want,
        reason: 'prepared $prepared, read $own',
      );
    }
    // A steering read keeps its own value, so a typed URL never downloads
    // under an online prepare's permission.
    for (final prepared in [true, false]) {
      for (final own in [true, false]) {
        final doc = read(own);
        matchPreparedOffline(doc, {
          'render': {'steer': 'https://example.com/s.gguf'},
        }, prepared);
        expect(
          (doc['load'] as Map)['offline'],
          own,
          reason: 'prepared $prepared, read $own, steering',
        );
      }
    }
  });
}
