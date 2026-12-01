import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/read_options.dart';

void main() {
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
  test('Android defaults to four threads and preserves explicit values', () {
    final defaultDoc = composeLoadDocument({}, '/cache', isAndroid: true);
    expect((defaultDoc['load'] as Map)['threads'], 4);
    final saved = <String, Object?>{
      'load': <String, Object?>{'threads': 7},
    };
    final explicit = composeLoadDocument(saved, '/cache', isAndroid: true);
    expect((explicit['load'] as Map)['threads'], 7);
    expect((saved['load'] as Map)['threads'], 7);
    final other = composeLoadDocument({}, '/cache', isAndroid: false);
    expect((other['load'] as Map).containsKey('threads'), isFalse);
  });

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
}
