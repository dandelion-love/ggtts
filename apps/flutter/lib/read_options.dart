import 'dart:convert';

/// Playback is owned by the output sink, not the render binding. Validate the
/// shared document value before removing it from documents sent to the engine.
int playbackPrebufferMs(Map<String, Object?> saved) {
  final output = saved['output'];
  if (output is! Map || !output.containsKey('playback_prebuffer_ms')) return 0;
  final value = output['playback_prebuffer_ms'];
  if (value is! int || value < 0 || value > 20000) {
    throw const FormatException(
      'output.playback_prebuffer_ms must be an integer from 0 to 20000.',
    );
  }
  return value;
}

/// The reader owns the adaptive software policy; model calls must never see it.
/// A positive value is an upper bound on a software gate wait, not startup latency.
int? adaptiveBufferWait(Map<String, Object?> saved) {
  final output = saved['output'];
  if (output is! Map || !output.containsKey('adaptive_buffer_ms')) return null;
  final value = output['adaptive_buffer_ms'];
  if (value is! int || value < 0 || value > 20000) {
    throw FormatException(
      'Adaptive buffer wait must be an integer from 0 to 20000 ms.',
    );
  }
  final fixed = output['playback_prebuffer_ms'];
  if (value > 0 && fixed is num && fixed > 0) {
    throw UnsupportedError(
      'Adaptive buffering cannot be combined with fixed playback prebuffer.',
    );
  }
  return value;
}

/// Whether shared adaptive playback is chosen when nothing is saved. Off: on a
/// Galaxy Z Fold5 the default planning reached a story's first audio in 2.5 s
/// at RTF 0.60, against 10.2 s at RTF 0.73 with shared adaptive planning.
/// Opt in with a positive `output.adaptive_buffer_ms`.
const bool sharedAdaptiveIsDefault = false;

/// Select the shared adaptive policy only when it is the default ([enabled])
/// and no explicit output policy or unsupported stream mode takes precedence.
bool useSharedAdaptiveByDefault({
  required Map<String, Object?> settings,
  required bool nativeAvailable,
  required bool cancellable,
  required bool frameStreaming,
  bool enabled = sharedAdaptiveIsDefault,
}) {
  if (!enabled) return false;
  final output = settings['output'];
  if (output is Map && output.containsKey('adaptive_buffer_ms')) return false;
  final render = settings['render'];
  final observe = settings['observe'];
  if (render is Map && render['seed'] != null) return false;
  if (observe is Map && observe.isNotEmpty) return false;
  return nativeAvailable &&
      cancellable &&
      !frameStreaming &&
      supportsAllFrameOutput(settings) &&
      playbackPrebufferMs(settings) == 0;
}

/// A saved value, including explicit zero, wins over a diagnostic override.
int effectivePlaybackPrebufferMs(
  Map<String, Object?> saved, {
  int trialMs = 0,
}) {
  final value = playbackPrebufferMs(saved);
  final output = saved['output'];
  if (output is Map && output.containsKey('playback_prebuffer_ms'))
    return value;
  if (trialMs < 0 || trialMs > 20000) {
    throw const FormatException(
      'Trial playback prebuffer must be from 0 to 20000.',
    );
  }
  return trialMs;
}

/// Combine saved options with the explicit action's cache, offline and voice choices.
Map<String, Object?> composeLoadDocument(
  Map<String, Object?> saved,
  String? cacheDir, {
  bool offline = true,
  String? speaker,
}) {
  playbackPrebufferMs(saved);
  final doc = Map<String, Object?>.from(jsonDecode(jsonEncode(saved)) as Map);
  final load = Map<String, Object?>.from((doc['load'] as Map?) ?? {});
  if (cacheDir != null) load.putIfAbsent('cache_dir', () => cacheDir);
  // Threads are the device profile's (load.profile, resolved in the library) unless the person set them.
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
    // The language is each read's own (#1391): in a load it would load the model
    // again at a change, and reach the voice handed to Android's text-to-speech.
    loadRender.remove('read_language');
    // So is the scheduler (#1563): every read of the app sends its own, and the
    // engine refuses one that it does not run at the read. The voice handed to
    // Android's text-to-speech gets it from systemEngineVoice.
    loadRender.remove('scheduler');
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
    for (final key in [
      'stream',
      'stream_raw',
      'stream_level_seconds',
      'playback_prebuffer_ms',
      'adaptive_buffer_ms',
    ]) {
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
/// How long Roll's preview of a voice is, in seconds (`render.max_read_s`).
const previewSeconds = 5.0;

Map<String, Object?> renderOptions({
  Map<String, Object?> saved = const {},
  String? steering,
  String? steeringPreset,
  bool? frameStreaming,
  String? streamUnit,
  bool supportsStreamUnit = true,
  int? readSeed,
  String? instruction,
  String? readLanguage,
}) {
  playbackPrebufferMs(saved);
  final snapshot = Map<String, Object?>.from(
    jsonDecode(jsonEncode(saved)) as Map,
  );
  final render = Map<String, Object?>.from((snapshot['render'] as Map?) ?? {});
  final output = Map<String, Object?>.from((snapshot['output'] as Map?) ?? {});
  output.remove('playback_prebuffer_ms');
  output.remove('adaptive_buffer_ms');
  if (steering != null && steering.trim().isNotEmpty) {
    render['steer'] = steering.trim();
  }
  // The read's seed (#1307): render.seed_salt, from which every chunk's seed
  // is derived. A seed N is the salt "N"; none keeps the saved salt, if any.
  if (readSeed != null) {
    if (readSeed < 0) throw ArgumentError.value(readSeed, 'readSeed');
    render['seed_salt'] = readSeedSalt(readSeed);
  }
  // The voice description (#1372): render.instruction on every chunk. An
  // empty one is none, and leaves a saved instruction, if any, as it was.
  final described = instruction?.trim();
  if (described != null && described.isNotEmpty) {
    render['instruction'] = described;
  }
  // The read's language (#1391): the reader's control is its only source, so a
  // value written into the settings by hand is never read or exported with.
  render.remove('read_language');
  if (readLanguage != null) render['read_language'] = readLanguage;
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
  final chosenUnit =
      streamUnit ??
      (frameStreaming == null ? null : (frameStreaming ? 'frame' : 'chunk'));
  if (!supportsStreamUnit &&
      (chosenUnit == 'chunk' ||
          (chosenUnit == null && render['stream_unit'] == 'chunk'))) {
    // An older engine has no stream_unit key: its only mode is the default.
    render.remove('stream_unit');
  } else if (chosenUnit != null) {
    render['stream_unit'] = chosenUnit;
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

/// Whether the loaded model takes a voice description (#1372): its
/// capabilities say it takes `render.instruction` and the options schema has
/// the key. Never decided from the engine's name.
bool takesDescription(
  Map<String, Object?>? schema,
  Map<String, Object?>? caps,
) =>
    schema != null &&
    caps != null &&
    caps['instruction'] == true &&
    hasSchemaOption(schema, 'render', 'instruction');

/// The `render.seed_salt` value of read seed [seed]: its decimal digits.
String readSeedSalt(int seed) => '$seed';

/// A read's render document as a book export takes it (#1350), on every
/// front end that exports. A book derives each chunk's seed from its seed root
/// and the chunk's place in the book, and refuses `render.seed_salt`, so the
/// read's seed moves to `book.seed_root`: Roll and Pin choose the audiobook's
/// draw as they choose the read's. A read with no seed keeps the book's
/// default root. The seed picks the draw, so the exported narrator follows it;
/// it is not the narrator heard in the reader, which comes from the reader's
/// own chunking.
Map<String, Object?> bookRenderDocument(Map<String, Object?> document) {
  final out = Map<String, Object?>.from(document);
  final render = Map<String, Object?>.from((out['render'] as Map?) ?? {});
  final salt = render.remove('seed_salt');
  out['render'] = render;
  if (salt is String && salt.isNotEmpty) {
    out['book'] = {
      ...Map<String, Object?>.from((out['book'] as Map?) ?? {}),
      'seed_root': salt,
    };
  }
  return out;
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

bool supportsAllFrameStreaming(
  Map<String, Object?>? schema,
  Map<String, Object?>? caps,
) {
  final properties = schema?['properties'];
  final render = properties is Map ? properties['render'] : null;
  final fields = render is Map ? render['properties'] : null;
  final unit = fields is Map ? fields['stream_unit'] : null;
  return unit is Map &&
      unit['enum'] is List &&
      (unit['enum'] as List).contains('frame_all') &&
      caps?['stream_units'] is List &&
      (caps!['stream_units'] as List).contains('frame_all');
}

bool supportsAllFrameOutput(Map<String, Object?> settings) {
  final output = settings['output'];
  if (output is! Map) return true;
  return output['stream_raw'] == true ||
      output['stream'] == 'raw' ||
      (!output.containsKey('stream') &&
          !output.containsKey('stream_raw') &&
          !output.containsKey('stream_level_seconds'));
}

bool hasSchemaOption(Map<String, Object?> schema, String section, String name) {
  final sections = schema['properties'];
  if (sections is! Map) return false;
  final group = sections[section];
  if (group is! Map) return false;
  final properties = group['properties'];
  return properties is Map && properties.containsKey(name);
}

/// The model engines the library registers, from its options schema: the
/// `model` list of `load.engine`'s `x-ggtts-engines`, in its order. The app
/// keeps no engine list of its own, so an engine added to the library shows
/// here without a change to the app.
List<String> modelEnginesOf(Map<String, Object?>? schema) {
  Object? at = schema;
  for (final key in const [
    'properties',
    'load',
    'properties',
    'engine',
    'x-ggtts-engines',
    'model',
  ]) {
    if (at is! Map) return const [];
    at = at[key];
  }
  return at is List ? at.whereType<String>().toList() : const [];
}

/// What an engine is called on screen: its product name where the app has one,
/// else the name the library gives it.
String engineLabel(String engine) =>
    const {
      'qwen3-tts': 'Qwen3-TTS',
      'kitten-tts-2': 'Kitten-TTS 2',
      'voxcpm': 'VoxCPM',
    }[engine] ??
    engine;

/// What a flow engine's solver takes: `capabilities.flow`, the range of
/// `load.flow_steps` and `load.flow_guidance` and the model's own values.
typedef FlowRange = ({
  int minSteps,
  int maxSteps,
  double minGuidance,
  double maxGuidance,
  int defaultSteps,
  double defaultGuidance,
});

/// The loaded engine's flow range, or null for an engine that declares no
/// flow (or a statement this app cannot read): its settings are then hidden.
FlowRange? flowOf(Map<String, Object?>? caps) {
  final flow = caps?['flow'];
  if (flow is! Map) return null;
  final steps = flow['steps'], guidance = flow['guidance'];
  final ownSteps = flow['default_steps'],
      ownGuidance = flow['default_guidance'];
  if (steps is! List ||
      steps.length != 2 ||
      steps.any((v) => v is! int) ||
      guidance is! List ||
      guidance.length != 2 ||
      guidance.any((v) => v is! num) ||
      ownSteps is! int ||
      ownGuidance is! num) {
    return null;
  }
  return (
    minSteps: steps[0] as int,
    maxSteps: steps[1] as int,
    minGuidance: (guidance[0] as num).toDouble(),
    maxGuidance: (guidance[1] as num).toDouble(),
    defaultSteps: ownSteps,
    defaultGuidance: ownGuidance.toDouble(),
  );
}

/// The schedulers an engine's options schema lists for `render.scheduler`, in
/// its order, without `auto`. Unset is `auto`: the engine picks the fastest
/// scheduler it supports for the read (#828).
List<String> schedulersOf(Map<String, Object?>? schema) {
  final properties = schema?['properties'];
  final render = properties is Map ? properties['render'] : null;
  final fields = render is Map ? render['properties'] : null;
  final scheduler = fields is Map ? fields['scheduler'] : null;
  final names = scheduler is Map ? scheduler['enum'] : null;
  if (names is! List) return const [];
  return [
    for (final name in names)
      if (name is String && name != 'auto') name,
  ];
}

/// The saved settings with `render.scheduler` set, or removed when [scheduler]
/// is null (unset is the engine's own choice). Other render keys are kept, and
/// an empty render map is dropped.
Map<String, Object?> withScheduler(
  Map<String, Object?> saved,
  String? scheduler,
) {
  final doc = Map<String, Object?>.from(jsonDecode(jsonEncode(saved)) as Map);
  final render = Map<String, Object?>.from((doc['render'] as Map?) ?? {});
  if (scheduler == null || scheduler == 'auto') {
    render.remove('scheduler');
  } else {
    render['scheduler'] = scheduler;
  }
  if (render.isEmpty) {
    doc.remove('render');
  } else {
    doc['render'] = render;
  }
  return doc;
}
