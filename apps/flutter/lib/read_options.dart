import 'dart:convert';
import 'dart:io';

/// Combine saved options with the explicit action's cache, offline and voice choices.
Map<String, Object?> composeLoadDocument(
  Map<String, Object?> saved,
  String? cacheDir, {
  bool offline = true,
  String? speaker,
  bool? isAndroid,
}) {
  final doc = Map<String, Object?>.from(jsonDecode(jsonEncode(saved)) as Map);
  final load = Map<String, Object?>.from((doc['load'] as Map?) ?? {});
  if (cacheDir != null) load.putIfAbsent('cache_dir', () => cacheDir);
  if (isAndroid ?? Platform.isAndroid) {
    load.putIfAbsent('threads', () => 4);
  }
  load['offline'] = offline;
  if (speaker != null && speaker.isNotEmpty) load['speaker'] = speaker;
  doc['load'] = load;
  // These are per-render or require model capabilities, which are not yet known.
  // Keep every other key for the native load validator to accept or refuse.
  final render = doc['render'];
  if (render is Map) {
    final loadRender = Map<String, Object?>.from(render);
    loadRender.remove('seed');
    loadRender.remove('stream_unit');
    if (loadRender.isEmpty) {
      doc.remove('render');
    } else {
      doc['render'] = loadRender;
    }
  }
  final observe = doc['observe'];
  if (observe is Map) {
    final loadObserve = Map<String, Object?>.from(observe);
    loadObserve.remove('trace');
    loadObserve.remove('trace_level');
    if (loadObserve.isEmpty) {
      doc.remove('observe');
    } else {
      doc['observe'] = loadObserve;
    }
  }
  final output = doc['output'];
  if (output is Map) {
    final loadOutput = Map<String, Object?>.from(output);
    for (final key in ['stream', 'stream_raw', 'stream_level_seconds']) {
      loadOutput.remove(key);
    }
    if (loadOutput.isEmpty) {
      doc.remove('output');
    } else {
      doc['output'] = loadOutput;
    }
  }
  return doc;
}

Map<String, Object?> loadOptions(
  String cacheDir, {
  bool offline = true,
  String? speaker,
}) => composeLoadDocument({}, cacheDir, offline: offline, speaker: speaker);

/// Carry the caller's shared render and output options without mutating settings.
Map<String, Object?> renderOptions({
  Map<String, Object?> saved = const {},
  String? steering,
  String? steeringPreset,
  bool? frameStreaming,
  bool supportsStreamUnit = true,
}) {
  final snapshot = Map<String, Object?>.from(
    jsonDecode(jsonEncode(saved)) as Map,
  );
  final render = Map<String, Object?>.from((snapshot['render'] as Map?) ?? {});
  final output = Map<String, Object?>.from((snapshot['output'] as Map?) ?? {});
  if (steering != null && steering.trim().isNotEmpty) {
    render['steer'] = steering.trim();
  }
  if (steeringPreset != null) {
    const hashes = {
      'angry':
          'e3dbf5fb02262d2061e55eefb2ba8c0bc04b24ee3db1a496714cb2c2a370334b',
      'fear':
          '42f864c52d0fe00573780d22263ab7ca653ba72692349be1575b779bf5762b74',
      'sad': '6dd269f6f60195fe6b93313d2cd49e4d0d35ee8996a84a999e7bfb18fa7bc260',
    };
    final hash = hashes[steeringPreset];
    if (hash == null) {
      throw ArgumentError.value(steeringPreset, 'steeringPreset');
    }
    render['steer'] =
        'hf://jmtl/hk-cantonese-cc0-qwen3-tts-emotion-steering@v0.1.1/presets/$steeringPreset.safetensors#sha256=$hash';
    render['steer_scale'] = 0.1875;
    render['steer_layers'] = [21, 22, 23, 24, 25];
    render.remove('steer_scales');
  }
  if (!supportsStreamUnit &&
      (frameStreaming == false ||
          (frameStreaming == null && render['stream_unit'] == 'chunk'))) {
    // An older engine has no stream_unit key: its only mode is the default.
    render.remove('stream_unit');
  } else if (frameStreaming != null) {
    render['stream_unit'] = frameStreaming ? 'frame' : 'chunk';
  }
  if (!output.containsKey('stream') &&
      !output.containsKey('stream_raw') &&
      !output.containsKey('stream_level_seconds')) {
    output['stream'] = 'raw';
  }
  snapshot.remove('load');
  snapshot['render'] = render;
  snapshot['output'] = output;
  return snapshot;
}

bool supportsFrameStreaming(
  Map<String, Object?>? schema,
  Map<String, Object?>? caps,
) =>
    schema != null &&
    caps != null &&
    hasSchemaOption(schema, 'render', 'stream_unit') &&
    caps['stream_units'] is List &&
    (caps['stream_units'] as List).contains('frame');

bool hasSchemaOption(Map<String, Object?> schema, String section, String name) {
  final sections = schema['properties'];
  if (sections is! Map) return false;
  final group = sections[section];
  if (group is! Map) return false;
  final properties = group['properties'];
  return properties is Map && properties.containsKey(name);
}
