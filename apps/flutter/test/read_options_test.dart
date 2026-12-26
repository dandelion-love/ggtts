import 'dart:convert';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/read_options.dart';

void main() {
  test('shared adaptive playback is not the default', () {
    expect(sharedAdaptiveIsDefault, isFalse);
    expect(
      useSharedAdaptiveByDefault(
        settings: {},
        nativeAvailable: true,
        cancellable: true,
        frameStreaming: false,
      ),
      isFalse,
    );
  });

  // Guards the precedence rules for a later re-enable of the adaptive default.
  test('adaptive default, when enabled, respects explicit output and compatibility', () {
    bool choose(
      Map<String, Object?> settings, {
      bool native = true,
      bool cancellable = true,
      bool frame = false,
    }) => useSharedAdaptiveByDefault(
      settings: settings,
      nativeAvailable: native,
      cancellable: cancellable,
      frameStreaming: frame,
      enabled: true,
    );
    expect(choose({}), isTrue);
    expect(choose({}, native: false), isFalse);
    expect(choose({}, cancellable: false), isFalse);
    expect(choose({}, frame: true), isFalse);
    expect(
      choose({
        'render': {'seed': 42},
      }),
      isFalse,
    );
    expect(
      choose({
        'observe': {'trace': 'trace.jsonl'},
      }),
      isFalse,
    );
    expect(
      choose({
        'output': {'adaptive_buffer_ms': 0},
      }),
      isFalse,
    );
    expect(
      choose({
        'output': {'adaptive_buffer_ms': 5000},
      }),
      isFalse,
    );
    expect(
      choose({
        'output': {'playback_prebuffer_ms': 3000},
      }),
      isFalse,
    );
  });

  test('playback policy is validated and routed only to the sink', () {
    final saved = <String, Object?>{
      'output': {'playback_prebuffer_ms': 1200, 'stream': 'raw'},
    };
    expect(playbackPrebufferMs(saved), 1200);
    expect(composeLoadDocument(saved, '/cache').containsKey('output'), isFalse);
    expect(renderOptions(saved: saved)['output'], {'stream': 'raw'});
    expect((saved['output'] as Map)['playback_prebuffer_ms'], 1200);
    expect(playbackPrebufferMs({}), 0);
    expect(effectivePlaybackPrebufferMs({}, trialMs: 1000), 1000);
    expect(
      effectivePlaybackPrebufferMs({
        'output': {'playback_prebuffer_ms': 0},
      }, trialMs: 1000),
      0,
    );
    expect(
      () => effectivePlaybackPrebufferMs({}, trialMs: 20001),
      throwsFormatException,
    );
    for (final invalid in [null, -1, 20001, 1.5, '1000']) {
      final doc = <String, Object?>{
        'output': {'playback_prebuffer_ms': invalid},
      };
      expect(() => composeLoadDocument(doc, '/cache'), throwsFormatException);
      expect(() => renderOptions(saved: doc), throwsFormatException);
    }
  });
  test('desktop default leaves cache selection to the engine', () {
    final defaults = composeLoadDocument({}, null);
    expect((defaults['load'] as Map).containsKey('cache_dir'), isFalse);
    final saved = composeLoadDocument({
      'load': {'cache_dir': '/chosen'},
    }, null);
    expect((saved['load'] as Map)['cache_dir'], '/chosen');
    final isolated = composeLoadDocument({}, '/isolated');
    expect((isolated['load'] as Map)['cache_dir'], '/isolated');
  });
  test(
    'published emotion presets supply their recommended steering settings',
    () {
      final saved = <String, Object?>{
        'render': {
          'steer': 'old',
          'steer_scales': [1, 2],
        },
      };
      final result = renderOptions(saved: saved, steeringPreset: 'fear');
      final render = result['render'] as Map;
      expect(
        render['steer'],
        'hf://jmtl/hk-cantonese-cc0-qwen3-tts-emotion-steering@v0.1.1/presets/fear.safetensors#sha256=42f864c52d0fe00573780d22263ab7ca653ba72692349be1575b779bf5762b74',
      );
      expect(render['steer_scale'], 0.1875);
      expect(render['steer_layers'], [21, 22, 23, 24, 25]);
      expect(render.containsKey('steer_scales'), isFalse);
      expect((saved['render'] as Map)['steer'], 'old');
      expect(
        () => renderOptions(steeringPreset: 'unknown'),
        throwsArgumentError,
      );
    },
  );
  test('each published preset has its expected content hash', () {
    const hashes = {
      'angry':
          'e3dbf5fb02262d2061e55eefb2ba8c0bc04b24ee3db1a496714cb2c2a370334b',
      'fear':
          '42f864c52d0fe00573780d22263ab7ca653ba72692349be1575b779bf5762b74',
      'sad': '6dd269f6f60195fe6b93313d2cd49e4d0d35ee8996a84a999e7bfb18fa7bc260',
    };
    for (final entry in hashes.entries) {
      final render = renderOptions(steeringPreset: entry.key)['render'] as Map;
      expect(
        render['steer'],
        endsWith('/${entry.key}.safetensors#sha256=${entry.value}'),
      );
    }
  });
  test(
    'adaptive policy is retained separately and never sent to model calls',
    () {
      final saved = <String, Object?>{
        'output': {'adaptive_buffer_ms': 5000, 'stream': 'raw'},
      };
      expect(adaptiveBufferWait(saved), 5000);
      expect(
        (composeLoadDocument(saved, '/cache')['output'] as Map?)?.containsKey(
              'adaptive_buffer_ms',
            ) ??
            false,
        isFalse,
      );
      expect(
        (renderOptions(saved: saved)['output'] as Map).containsKey(
          'adaptive_buffer_ms',
        ),
        isFalse,
      );
      expect((saved['output'] as Map)['adaptive_buffer_ms'], 5000);
      expect(
        adaptiveBufferWait({
          'output': {'adaptive_buffer_ms': 0, 'playback_prebuffer_ms': 2},
        }),
        0,
      );
      expect(
        () => adaptiveBufferWait({
          'output': {'adaptive_buffer_ms': 1, 'playback_prebuffer_ms': 2},
        }),
        throwsUnsupportedError,
      );
      expect(
        () => adaptiveBufferWait({
          'output': {'adaptive_buffer_ms': 20001},
        }),
        throwsFormatException,
      );
    },
  );

  test('all-frame requires schema enum, model capability and raw output', () {
    Map<String, Object?> schema(List<String> values) => {
      'properties': {
        'render': {
          'properties': {
            'stream_unit': {'enum': values},
          },
        },
      },
    };
    final cap = <String, Object?>{
      'stream_units': ['chunk', 'frame', 'frame_all'],
    };
    expect(
      supportsAllFrameStreaming(schema(['chunk', 'frame', 'frame_all']), cap),
      isTrue,
    );
    expect(supportsAllFrameStreaming(schema(['chunk', 'frame']), cap), isFalse);
    expect(
      supportsAllFrameStreaming(schema(['chunk', 'frame', 'frame_all']), {
        'stream_units': ['chunk', 'frame'],
      }),
      isFalse,
    );
    expect(
      supportsAllFrameStreaming({
        'properties': {
          'render': {
            'properties': {'stream_unit': {}},
          },
        },
      }, cap),
      isFalse,
    );
    expect(supportsAllFrameOutput({}), isTrue);
    expect(
      supportsAllFrameOutput({
        'output': {'stream': 'levelled'},
      }),
      isFalse,
    );
    expect(
      supportsAllFrameOutput({
        'output': {'stream': 'raw'},
      }),
      isTrue,
    );
    expect(
      (renderOptions(
            saved: {
              'render': {'seed': 42},
            },
            streamUnit: 'frame_all',
          )['render']
          as Map)['stream_unit'],
      'frame_all',
    );
  });
  test('render retains saved options and applies only explicit choices', () {
    final saved = <String, Object?>{
      'load': {'threads': 4},
      'observe': {'trace': '/tmp/trace'},
      'render': {'seed': 42, 'stream_unit': 'frame', 'steer': 'saved'},
      'output': {'stream': 'levelled', 'stream_level_seconds': 2},
    };
    final result = renderOptions(
      saved: saved,
      steering: ' ',
      frameStreaming: false,
    );
    expect(result['render'], {
      'seed': 42,
      'stream_unit': 'chunk',
      'steer': 'saved',
    });
    expect(result['output'], {'stream': 'levelled', 'stream_level_seconds': 2});
    expect((saved['render'] as Map)['stream_unit'], 'frame');
    expect(result.containsKey('load'), isFalse);
    expect(result['observe'], {'trace': '/tmp/trace'});
    expect(
      (renderOptions(
            saved: {
              'render': {'seed': 5},
            },
          )['output']
          as Map)['stream'],
      'raw',
    );
  });
  test('load routes per-render options without hiding unknown options', () {
    final saved = <String, Object?>{
      'load': {'engine': 'fake'},
      'render': {'stream_unit': 'frame', 'seed': 7, 'redraw': 2},
      'output': {
        'stream': 'levelled',
        'stream_level_seconds': 2,
        'unknown': true,
      },
      'observe': {'trace': '/tmp/trace', 'unknown': true},
    };
    final doc = composeLoadDocument(saved, '/cache');
    expect(doc['render'], {'redraw': 2});
    expect(doc['output'], {'unknown': true});
    expect(doc['observe'], {'unknown': true});
    expect((saved['render'] as Map)['stream_unit'], 'frame');
    expect(
      renderOptions(
        saved: {
          'output': {'stream_level_seconds': 2},
        },
      )['output'],
      {'stream_level_seconds': 2},
    );
  });
  test('frame requires both schema and loaded model capability', () {
    final schema = <String, Object?>{
      'properties': {
        'render': {
          'properties': {'stream_unit': {}},
        },
      },
    };
    expect(
      supportsFrameStreaming(schema, {
        'stream_units': ['chunk', 'frame'],
      }),
      isTrue,
    );
    expect(
      supportsFrameStreaming(schema, {
        'stream_units': ['chunk'],
      }),
      isFalse,
    );
    expect(
      supportsFrameStreaming({}, {
        'stream_units': ['frame'],
      }),
      isFalse,
    );
    expect(supportsFrameStreaming(schema, {}), isFalse);
  });
  test('model preparation is explicit and selected speaker reaches the load document', () {
    expect((loadOptions('/cache')['load'] as Map)['offline'], true);
    final load =
        loadOptions('/cache', offline: false, speaker: 'voice')['load'] as Map;
    expect(load['offline'], false);
    expect(load['speaker'], 'voice');
  });
  test(
    'threads are left to the device profile and explicit values are kept',
    () {
      final defaultDoc = composeLoadDocument({}, '/cache');
      expect((defaultDoc['load'] as Map).containsKey('threads'), isFalse);
      final saved = <String, Object?>{
        'load': <String, Object?>{'threads': 7},
      };
      final explicit = composeLoadDocument(saved, '/cache');
      expect((explicit['load'] as Map)['threads'], 7);
      expect((saved['load'] as Map)['threads'], 7);
    },
  );

  test('render sends a shared streaming document and omits blank steering', () {
    expect(renderOptions()['output'], {'stream': 'raw'});
    expect(
      (renderOptions(steering: '  ')['render'] as Map).containsKey('steer'),
      false,
    );
    expect(
      (renderOptions(steering: ' preset.safetensors ')['render']
          as Map)['steer'],
      'preset.safetensors',
    );
  });
  test('controls depend on the actual schema', () {
    final schema = <String, Object?>{
      'properties': {
        'load': {
          'properties': {'speaker': {}},
        },
      },
    };
    expect(hasSchemaOption(schema, 'load', 'speaker'), true);
    expect(hasSchemaOption(schema, 'render', 'steer'), false);
    expect(hasSchemaOption({}, 'load', 'speaker'), false);
  });

  test('a book export takes the read seed as its seed root, and nothing '
      'else changes', () {
    final read = {
      'render': {'seed_salt': '51', 'chunk_ceiling': 45},
      'output': {'stream': 'raw'},
    };
    expect(bookRenderDocument(read), {
      'render': {'chunk_ceiling': 45},
      'output': {'stream': 'raw'},
      'book': {'seed_root': '51'},
    });
    expect(
      read['render'],
      containsPair('seed_salt', '51'),
      reason: 'the read document is not changed',
    );
    expect(
      bookRenderDocument({
        'render': {'chunk_ceiling': 45},
      }),
      {
        'render': {'chunk_ceiling': 45},
      },
      reason: 'no read seed keeps the book default root',
    );
    expect(
      bookRenderDocument({
        'render': {'seed_salt': '9'},
        'book': {'include_skippable': true},
      })['book'],
      {'include_skippable': true, 'seed_root': '9'},
    );
  });

  // #1391: the bytes are those of the version before a read had a language.
  test('with no reading language the documents are what they were', () {
    for (final (saved, load, read) in <(Map<String, Object?>, String, String)>[
      (
        {},
        '{"load":{"cache_dir":"/cache","offline":true,"speaker":"hk_voice_777"}}',
        '{"render":{"seed_salt":"42","stream_unit":"chunk"},"output":{"stream":"raw"}}',
      ),
      (
        {
          'load': {'language': 'en', 'threads': 4},
        },
        '{"load":{"language":"en","threads":4,"cache_dir":"/cache","offline":true,"speaker":"hk_voice_777"}}',
        '{"render":{"seed_salt":"42","stream_unit":"chunk"},"output":{"stream":"raw"}}',
      ),
      (
        {
          'load': {'model': 'hk-cantonese-1.7b', 'language': 'auto'},
          'render': {
            'instruction': 'calm',
            'scheduler': 'auto',
            'stream_unit': 'frame',
          },
          'output': {'stream': 'levelled', 'playback_prebuffer_ms': 600},
        },
        '{"load":{"model":"hk-cantonese-1.7b","language":"auto","cache_dir":"/cache","offline":true,"speaker":"hk_voice_777"},"render":{"instruction":"calm","scheduler":"auto"}}',
        '{"render":{"instruction":"calm","scheduler":"auto","stream_unit":"chunk","seed_salt":"42"},"output":{"stream":"levelled"}}',
      ),
    ]) {
      expect(
        jsonEncode(
          composeLoadDocument(saved, '/cache', speaker: 'hk_voice_777'),
        ),
        load,
      );
      expect(
        jsonEncode(
          renderOptions(saved: saved, readSeed: 42, streamUnit: 'chunk'),
        ),
        read,
      );
    }
  });

  test('a saved render.read_language reaches neither the load document, nor a '
      'read, nor an export', () {
    final saved = <String, Object?>{
      'load': {'language': 'en'},
      'render': {'read_language': 'cmn', 'temperature': 0.7},
    };
    expect(composeLoadDocument(saved, null)['render'], {'temperature': 0.7});
    expect(
      composeLoadDocument({
        'render': {'read_language': 'cmn'},
      }, null).containsKey('render'),
      isFalse,
    );
    final read = renderOptions(saved: saved, readSeed: 42);
    expect(read['render'], {'temperature': 0.7, 'seed_salt': '42'});
    expect(bookRenderDocument(read)['render'], {'temperature': 0.7});
    // The reader's own choice is the only source, and only of the read.
    expect(renderOptions(saved: saved, readLanguage: 'yue')['render'], {
      'temperature': 0.7,
      'read_language': 'yue',
    });
    expect(saved['render'], containsPair('read_language', 'cmn'));
  });
}
