import 'dart:ffi';
import 'dart:io';
import 'dart:isolate';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/adaptive_trial.dart';
import 'package:ggtts_app/main.dart' show renderWithSession;
import 'package:ggtts_app/playback_session.dart';
import 'package:ggtts_app/shared_engine_session.dart';

typedef _ModeC = Void Function(Int32);
typedef _ModeD = void Function(int);

class _Audio implements ReadPlayback {
  _Audio({this.onPush});
  final void Function()? onPush;
  int pushed = 0;
  @override
  bool get usesPresentationTracking => true;
  @override
  int init({required int sampleRate}) => 0;
  @override
  int state() => 1;
  @override
  int release() => 0;
  @override
  int queuedFrames() => 0;
  @override
  int submitted() => pushed;
  @override
  int head() => pushed;
  @override
  int push(Float32List samples) {
    pushed += samples.length;
    onPush?.call();
    return 0;
  }
}

void main() {
  late Directory temp;
  late String newer, older, missing, noAdaptive;
  setUpAll(() async {
    temp = await Directory.systemTemp.createTemp('ggtts-boundary-reader-');
    Future<String> build(String name, List<String> defs) async {
      final path = '${temp.path}/$name.so';
      final result = await Process.run('gcc', [
        '-std=c11',
        '-D_GNU_SOURCE',
        '-shared',
        '-fPIC',
        ...defs,
        'test/fixtures/boundary_reader_fixture.c',
        '-o',
        path,
      ]);
      expect(result.exitCode, 0, reason: '${result.stdout} ${result.stderr}');
      return path;
    }

    newer = await build('abi9', []);
    older = await build('abi8', ['-DFAKE_ABI=8']);
    missing = await build('missing', ['-DOMIT_BOUNDARY']);
    noAdaptive = await build('abi10-no-adaptive', ['-DFAKE_ABI=10']);
  });
  tearDownAll(() async {
    await temp.delete(recursive: true);
  });

  test('adaptive ABI and missing-symbol detection refuse explicitly', () {
    expect(
      () => AdaptiveTrialApi(DynamicLibrary.open(older)),
      throwsUnsupportedError,
    );
    expect(
      () => AdaptiveTrialApi(DynamicLibrary.open(noAdaptive)),
      throwsUnsupportedError,
    );
  }, skip: !Platform.isLinux);

  test('invalid PCM rate cannot reach the allocation hook', () async {
    final lib = DynamicLibrary.open(newer);
    final bad = lib.lookupFunction<_ModeC, _ModeD>('fake_bad_pcm_rate');
    lib.lookupFunction<_ModeC, _ModeD>('fake_mode')(1);
    bad(1);
    final cancel = CancellationApi(lib);
    final token = cancel.create();
    final session = SharedEngineSession(GgttsModelApi(Ggtts(lib)));
    var called = false;
    try {
      await expectLater(
        session.render(
          {},
          'test',
          {
            'output': {'stream': 'raw'},
          },
          (_) => true,
          cancellationToken: token,
          stopped: () => false,
          onBoundary: (_) => true,
          requireBoundaries: true,
          onBoundaryEventEntry: (_, __) => called = true,
        ),
        throwsA(anything),
      );
      expect(called, isFalse);
    } finally {
      bad(0);
      await session.close();
      cancel.free(token);
    }
  }, skip: !Platform.isLinux);

  test('validated PCM entry exposes rate before piece delivery', () async {
    final lib = DynamicLibrary.open(newer);
    lib.lookupFunction<_ModeC, _ModeD>('fake_mode')(1);
    final cancel = CancellationApi(lib);
    final token = cancel.create();
    final session = SharedEngineSession(GgttsModelApi(Ggtts(lib)));
    final events = <String>[];
    try {
      await session.render(
        {},
        'test',
        {
          'output': {'stream': 'raw'},
        },
        (pcm) {
          events.add('piece:${pcm.rate}:${pcm.samples.length}');
          return true;
        },
        cancellationToken: token,
        stopped: () => false,
        onBoundary: (_) {
          events.add('boundary');
          return true;
        },
        requireBoundaries: true,
        onBoundaryEventEntry: (frames, rate) =>
            events.add('entry:$frames:$rate'),
      );
      expect(events, [
        'entry:4:24000',
        'piece:24000:4',
        'entry:0:null',
        'boundary',
      ]);
    } finally {
      await session.close();
      cancel.free(token);
    }
  }, skip: !Platform.isLinux);

  test(
    'ABI 9 actual reader dispatches copied PCM and ordered markers',
    () async {
      final lib = DynamicLibrary.open(newer);
      lib.lookupFunction<_ModeC, _ModeD>('fake_mode')(1);
      final engine = Ggtts(lib);
      expect(engine.supportsBoundaryEvents, isTrue);
      final cancel = CancellationApi(lib);
      final token = cancel.create();
      final session = SharedEngineSession(GgttsModelApi(engine));
      final dir = await Directory.systemTemp.createTemp('ggtts-boundary-read-');
      final port = ReceivePort();
      final messages = <Map>[];
      final subscription = port.listen((dynamic event) {
        if (event is Map) messages.add(event);
      });
      final audio = _Audio();
      try {
        await renderWithSession(
          {
            'port': port.sendPort,
            'audio': 1,
            'token': token,
            'cancellable': true,
            'boundaryEvents': true,
            'requireBoundaries': true,
            'load': <String, Object?>{},
            'render': {
              'output': {'stream': 'raw'},
            },
            'options': <String, Object?>{},
            'text': 'A sentence.',
            'library': dir.path,
          },
          session,
          attachAudio: (_) => audio,
        );
        await Future<void>.delayed(Duration.zero);
        expect(audio.pushed, 4);
        expect(messages.any((m) => m['boundaryAvailable'] == true), isTrue);
        expect(
          messages.any((m) => m['boundaryPcmProvisional'] == true),
          isTrue,
        );
        final marker =
            messages.singleWhere((m) => m.containsKey('boundary'))['boundary']
                as Map;
        expect(marker['end'], 4);
        expect(marker['sentence'], isTrue);
        expect(marker['input'], isTrue);
        expect(messages.any((m) => m['done'] == true), isTrue);
      } finally {
        await session.close();
        cancel.free(token);
        await subscription.cancel();
        port.close();
        await dir.delete(recursive: true);
      }
    },
    skip: !Platform.isLinux,
  );

  test('Stop during the native callback discards partial output and no boundary follows', () async {
    final lib = DynamicLibrary.open(newer);
    lib.lookupFunction<_ModeC, _ModeD>('fake_mode')(1);
    final cancel = CancellationApi(lib);
    final token = cancel.create();
    final session = SharedEngineSession(GgttsModelApi(Ggtts(lib)));
    final dir = await Directory.systemTemp.createTemp(
      'ggtts-boundary-stopped-',
    );
    final port = ReceivePort();
    final messages = <Map>[];
    final subscription = port.listen((dynamic event) {
      if (event is Map) messages.add(event);
    });
    try {
      await renderWithSession(
        {
          'port': port.sendPort,
          'audio': 1,
          'token': token,
          'cancellable': true,
          'boundaryEvents': true,
          'requireBoundaries': true,
          'load': <String, Object?>{},
          'render': {
            'output': {'stream': 'raw'},
          },
          'options': <String, Object?>{},
          'text': 'A sentence.',
          'library': dir.path,
        },
        session,
        attachAudio: (_) => _Audio(onPush: () => cancel.signal(token)),
      );
      await Future<void>.delayed(Duration.zero);
      expect(messages.any((m) => m['stopped'] == true), isTrue);
      expect(messages.any((m) => m.containsKey('boundary')), isFalse);
      expect(messages.any((m) => m['done'] == true), isFalse);
      expect(await dir.list().toList(), isEmpty);
    } finally {
      await session.close();
      cancel.free(token);
      await subscription.cancel();
      port.close();
      await dir.delete(recursive: true);
    }
  }, skip: !Platform.isLinux);

  test(
    'malformed native completion is surfaced and partial output is discarded',
    () async {
      final lib = DynamicLibrary.open(newer);
      lib.lookupFunction<_ModeC, _ModeD>('fake_mode')(1);
      lib.lookupFunction<_ModeC, _ModeD>('fake_bad_boundary')(1);
      final cancel = CancellationApi(lib);
      final token = cancel.create();
      final session = SharedEngineSession(GgttsModelApi(Ggtts(lib)));
      final dir = await Directory.systemTemp.createTemp(
        'ggtts-boundary-invalid-',
      );
      final port = ReceivePort();
      final messages = <Map>[];
      final subscription = port.listen((dynamic event) {
        if (event is Map) messages.add(event);
      });
      try {
        await renderWithSession(
          {
            'port': port.sendPort,
            'audio': 1,
            'token': token,
            'cancellable': true,
            'boundaryEvents': true,
            'requireBoundaries': true,
            'load': <String, Object?>{},
            'render': {
              'output': {'stream': 'raw'},
            },
            'options': <String, Object?>{},
            'text': 'A sentence.',
            'library': dir.path,
          },
          session,
          attachAudio: (_) => _Audio(),
        );
        await Future<void>.delayed(Duration.zero);
        expect(
          messages.any(
            (m) => '${m['error']}'.contains('Invalid native chunk completion'),
          ),
          isTrue,
        );
        expect(messages.any((m) => m['done'] == true), isFalse);
        expect(await dir.list().toList(), isEmpty);
      } finally {
        lib.lookupFunction<_ModeC, _ModeD>('fake_bad_boundary')(0);
        await session.close();
        cancel.free(token);
        await subscription.cancel();
        port.close();
        await dir.delete(recursive: true);
      }
    },
    skip: !Platform.isLinux,
  );

  test('levelled output falls back unless boundary mode is required', () async {
    final lib = DynamicLibrary.open(newer);
    lib.lookupFunction<_ModeC, _ModeD>('fake_mode')(1);
    final cancel = CancellationApi(lib);
    final token = cancel.create();
    final session = SharedEngineSession(GgttsModelApi(Ggtts(lib)));
    var pieces = 0;
    bool? available;
    try {
      final levelled = {
        'output': {'stream': 'levelled'},
      };
      await session.render(
        {},
        'text',
        levelled,
        (_) {
          pieces++;
          return true;
        },
        cancellationToken: token,
        stopped: () => false,
        onBoundary: (_) => true,
        onBoundaryAvailability: (v) => available = v,
      );
      expect(available, isFalse);
      expect(pieces, 1);
      await expectLater(
        session.render(
          {},
          'text',
          levelled,
          (_) => true,
          cancellationToken: token,
          stopped: () => false,
          onBoundary: (_) => true,
          requireBoundaries: true,
        ),
        throwsA(isA<UnsupportedError>()),
      );
    } finally {
      await session.close();
      cancel.free(token);
    }
  }, skip: !Platform.isLinux);

  for (final label in ['old ABI', 'missing symbol']) {
    test('$label falls back or refuses required boundaries', () async {
      final lib = DynamicLibrary.open(label == 'old ABI' ? older : missing);
      lib.lookupFunction<_ModeC, _ModeD>('fake_mode')(1);
      final engine = Ggtts(lib);
      expect(engine.supportsBoundaryEvents, isFalse);
      final cancel = CancellationApi(lib);
      final token = cancel.create();
      final session = SharedEngineSession(GgttsModelApi(engine));
      var pieces = 0;
      bool? available;
      try {
        await session.render(
          {},
          'text',
          {
            'output': {'stream': 'raw'},
          },
          (pcm) {
            pieces++;
            return true;
          },
          cancellationToken: token,
          stopped: () => false,
          onBoundary: (_) => true,
          onBoundaryAvailability: (v) => available = v,
        );
        expect(available, isFalse);
        expect(pieces, 1);
        await expectLater(
          session.render(
            {},
            'text',
            {
              'output': {'stream': 'raw'},
            },
            (_) => true,
            cancellationToken: token,
            stopped: () => false,
            onBoundary: (_) => true,
            requireBoundaries: true,
          ),
          throwsA(isA<UnsupportedError>()),
        );
      } finally {
        await session.close();
        cancel.free(token);
      }
    }, skip: !Platform.isLinux);
  }
}
