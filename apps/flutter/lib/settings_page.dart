import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart' show mapEquals;
import 'package:material_ui/material_ui.dart';

import 'settings_store.dart';
import 'read_options.dart';
import 'model_picker.dart';
import 'model_catalog.dart';

class SettingsPage extends StatefulWidget {
  const SettingsPage({
    super.key,
    required this.store,
    this.devices = const [],
    this.codecRuntimes = const [],
    this.schedulers = const [],
    this.pickFile = pickModelFile,
    this.pickedFilesAreOwned,
    this.loadModels = loadPublishedModels,
    this.settleDocumentGrants = settleModelDocumentGrants,
  });
  final SettingsStore store;
  final List<String> devices;

  /// The loaded engine's `capabilities.codec_runtimes`: the decoder runtimes
  /// offered. Empty until a model has been prepared, when only `ggml` and the
  /// saved choice are offered.
  final List<String> codecRuntimes;

  /// The schedulers the loaded engine's options schema lists for
  /// `render.scheduler`, without `auto` ([schedulersOf]). Empty until a model
  /// has been prepared, when only the default and the saved choice are offered.
  final List<String> schedulers;
  final Future<String?> Function(String) pickFile;
  final Future<List<PublishedModel>> Function() loadModels;
  final Future<void> Function(Set<String>) settleDocumentGrants;

  /// Test seam: Android's picker returns freshly imported app-owned files.
  final bool? pickedFilesAreOwned;
  @override
  State<SettingsPage> createState() => _SettingsPageState();
}

class _SettingsPageState extends State<SettingsPage> {
  Map<String, Object?>? _document;
  final _threads = TextEditingController();
  final _prebuffer = TextEditingController();
  final _adaptiveWait = TextEditingController();
  final _cache = TextEditingController();
  final _model = TextEditingController();
  final _codec = TextEditingController();
  final _voice = TextEditingController();
  final _codecLitert = TextEditingController();
  String? _engine;
  String? _codecRuntime;
  String? _scheduler;
  String? _device;
  String? _error;
  bool _picking = false;
  bool _saving = false;
  List<PublishedModel> _models = const [];
  String _modelQuery = '';
  int _modelLimit = 12;
  String _modelSource = 'manual';
  bool get _publishedSource => _modelSource != 'manual';
  bool _matchesModel(PublishedModel model) =>
      _modelQuery.isEmpty ||
      '${model.title} ${model.description} ${model.engine}'
          .toLowerCase()
          .contains(_modelQuery);
  Iterable<PublishedModel> get _matchingModels => _models.where(_matchesModel);
  Iterable<PublishedModel> get _shownModels =>
      _matchingModels.take(_modelLimit);
  PublishedModel? get _selectedModel => _publishedSource
      ? _models.where((m) => m.id == _modelSource).firstOrNull
      : null;
  String _choiceKey(String id) => switch (id) {
    'hk-cantonese-1.7b' => 'published',
    'hk-cantonese-0.6b' => 'compact',
    _ => id,
  };
  final Set<String> _uncommittedImports = {};
  Set<String> _retainedDocuments = {};
  bool get _ownsPicks => widget.pickedFilesAreOwned ?? Platform.isAndroid;

  Widget _modelChoice(String value, String title, String description) {
    final selected = _modelSource == value;
    final enabled = !_picking && !_saving;
    void select() => setState(() => _modelSource = value);
    return Card(
      color: selected ? Theme.of(context).colorScheme.secondaryContainer : null,
      child: Semantics(
        key: Key('model_source_${_choiceKey(value)}'),
        container: true,
        label: '$title, $description',
        selected: selected,
        button: true,
        enabled: enabled,
        onTap: enabled ? select : null,
        child: ExcludeSemantics(
          child: ListTile(
            title: Text(title),
            subtitle: Text(description),
            trailing: selected
                ? const Icon(Icons.check_circle)
                : const Icon(Icons.circle_outlined),
            onTap: enabled ? select : null,
          ),
        ),
      ),
    );
  }

  void _discardImport(String path) {
    unawaited(() async {
      try {
        final file = File(path);
        await file.delete();
        await file.parent
            .delete(); // only an empty, newly created import directory
      } catch (_) {
        // The selected file remains private; cleanup is best-effort.
      }
    }());
  }

  void _discardUncommitted() {
    for (final path in _uncommittedImports) {
      _discardImport(path);
    }
    _uncommittedImports.clear();
    unawaited(_settleDocumentGrants());
  }

  Future<void> _settleDocumentGrants() async {
    try {
      await widget.settleDocumentGrants(Set.unmodifiable(_retainedDocuments));
    } catch (_) {
      // A failed cleanup must never undo saved settings or revoke an old grant.
    }
  }

  @override
  void initState() {
    super.initState();
    _load();
  }

  Future<void> _load() async {
    try {
      final doc = await widget.store.load();
      final models = await widget.loadModels();
      final load = (doc['load'] as Map?) ?? {};
      _retainedDocuments = [load['model'], load['codec'], load['voice']]
          .whereType<String>()
          .where((value) => value.startsWith('content://'))
          .toSet();
      if (!mounted) return;
      setState(() {
        _document = doc;
        _models = models;
        _device = load['device'] as String?;
        _engine = load['engine'] == 'auto' ? null : load['engine'] as String?;
        _model.text = load['model'] as String? ?? '';
        _codec.text = load['codec'] as String? ?? '';
        _voice.text = load['voice'] as String? ?? '';
        final runtime = load['codec_runtime'];
        _codecRuntime = runtime is String ? runtime : null;
        _codecLitert.text = load['codec_litert'] as String? ?? '';
        final render = doc['render'];
        final scheduler = render is Map ? render['scheduler'] : null;
        _scheduler = scheduler is String && scheduler != 'auto'
            ? scheduler
            : null;
        final matching = models.where(
          (m) =>
              (_model.text.isEmpty ? m.isDefault : m.id == _model.text) &&
              (_engine == null || _engine == m.engine),
        );
        _modelSource =
            _codec.text.isEmpty &&
                matching.isNotEmpty &&
                (_voice.text.isEmpty || matching.first.requiresVoice)
            ? matching.first.id
            : 'manual';
        _threads.text = load['threads']?.toString() ?? '';
        final output = doc['output'];
        _prebuffer.text = output is Map
            ? output['playback_prebuffer_ms']?.toString() ?? ''
            : '';
        _cache.text = load['cache_dir'] as String? ?? '';
        _adaptiveWait.text = output is Map
            ? output['adaptive_buffer_ms']?.toString() ?? ''
            : '';
      });
    } catch (_) {
      if (mounted) {
        setState(
          () => _error = 'Settings could not be opened. Check the settings file and try again.',
        );
      }
    }
  }

  Future<void> _pick(
    String kind,
    TextEditingController controller, {
    bool keepSource = false,
  }) async {
    if (_picking || _saving) return;
    setState(() {
      _picking = true;
      _error = null;
    });
    try {
      final selected = await widget.pickFile(kind);
      if (selected != null) {
        if (_ownsPicks && !selected.startsWith('content://')) {
          _uncommittedImports.add(selected);
        }
        if (mounted) {
          setState(() {
            controller.text = selected;
            if (!keepSource) _modelSource = 'manual';
          });
        } else if (selected.startsWith('content://')) {
          unawaited(_settleDocumentGrants());
        } else if (_uncommittedImports.remove(selected)) {
          _discardImport(selected);
        }
      }
    } catch (_) {
      if (mounted) {
        setState(
          () =>
              _error = 'Could not select or import the file. Please try again.',
        );
      }
    } finally {
      if (mounted) setState(() => _picking = false);
    }
  }

  Widget _fileField(
    String kind,
    String label,
    String key,
    TextEditingController controller, {
    bool keepSource = false,
  }) {
    return Row(
      children: [
        Expanded(
          child: TextField(
            key: Key(key),
            controller: controller,
            onChanged: (_) {
              if (!keepSource && _modelSource != 'manual') {
                setState(() => _modelSource = 'manual');
              }
            },
            decoration: InputDecoration(labelText: label),
          ),
        ),
        IconButton(
          tooltip: 'Choose $kind file',
          onPressed: _picking || _saving
              ? null
              : () => _pick(kind, controller, keepSource: keepSource),
          icon: const Icon(Icons.folder_open),
        ),
      ],
    );
  }

  Widget _deviceField() => DropdownButtonFormField<String>(
    initialValue: _device,
    isExpanded: true,
    decoration: const InputDecoration(labelText: 'Device'),
    items: [
      const DropdownMenuItem(value: null, child: Text('Default')),
      const DropdownMenuItem(value: 'cpu', child: Text('CPU')),
      DropdownMenuItem(
        value: 'cuda',
        enabled: widget.devices.contains('cuda'),
        child: const Text('CUDA'),
      ),
    ],
    onChanged: (value) => setState(() => _device = value),
  );

  Widget _codecRuntimeField() {
    final choices = codecRuntimeChoices(widget.codecRuntimes, _codecRuntime);
    return DropdownButtonFormField<String>(
      key: const Key('codec_runtime'),
      initialValue: _codecRuntime,
      isExpanded: true,
      decoration: InputDecoration(
        labelText: 'Decoder runtime',
        helperText: widget.codecRuntimes.isEmpty
            ? 'Prepare the model to list the runtimes it supports.'
            : null,
      ),
      items: [
        for (final runtime in choices)
          DropdownMenuItem(
            value: runtime == fastestCodecRuntime ? null : runtime,
            child: Text(
              runtime == fastestCodecRuntime
                  ? 'Fastest available (default)'
                  : runtime == 'ggml' || widget.codecRuntimes.contains(runtime)
                  ? runtime
                  : '$runtime (saved)',
            ),
          ),
      ],
      onChanged: (value) => setState(() => _codecRuntime = value),
    );
  }

  Widget _schedulerField() {
    final choices = schedulerChoices(widget.schedulers, _scheduler);
    return DropdownButtonFormField<String>(
      key: const Key('scheduler'),
      initialValue: _scheduler,
      isExpanded: true,
      decoration: InputDecoration(
        labelText: 'Scheduler',
        helperText: widget.schedulers.isEmpty
            ? 'Prepare the model to list the schedulers it supports.'
            : 'How a read draws and decodes its chunks.',
      ),
      items: [
        for (final scheduler in choices)
          DropdownMenuItem(
            value: scheduler == fastestScheduler ? null : scheduler,
            child: Text(
              scheduler == fastestScheduler
                  ? 'Fastest available (default)'
                  : widget.schedulers.contains(scheduler)
                  ? scheduler
                  : '$scheduler (saved)',
            ),
          ),
      ],
      onChanged: (value) => setState(() => _scheduler = value),
    );
  }

  Widget _threadsField() => TextField(
    controller: _threads,
    keyboardType: TextInputType.number,
    decoration: const InputDecoration(labelText: 'Threads (blank for default)'),
  );

  Future<void> _save() async {
    if (_saving || _picking) return;
    setState(() => _saving = true);
    try {
      final doc = Map<String, Object?>.from(_document!);
      final load = Map<String, Object?>.from((doc['load'] as Map?) ?? {});
      final selectedModel = _publishedSource
          ? _models.firstWhere((m) => m.id == _modelSource)
          : null;
      if (selectedModel?.requiresVoice == true && _voice.text.trim().isEmpty) {
        throw const FormatException(
          'Choose a prepared reference voice for this model.',
        );
      }
      if (selectedModel?.engine == 'kitten-tts-2') load.remove('speaker');
      if ((_publishedSource && selectedModel!.engine == 'qwen3-tts') ||
          (!_publishedSource && (_engine == null || _engine == 'auto'))) {
        load.remove('engine');
      } else if (selectedModel != null) {
        load['engine'] = selectedModel.engine;
      } else {
        load['engine'] = _engine;
      }
      for (final entry in {
        'model': _model.text,
        'codec': _codec.text,
        'voice': _voice.text,
      }.entries) {
        if (_publishedSource) {
          if (entry.key == 'model' &&
              (!selectedModel!.isDefault || entry.value.isNotEmpty)) {
            load[entry.key] = selectedModel.id;
          } else if (entry.key == 'voice' &&
              selectedModel?.requiresVoice == true) {
            load[entry.key] = entry.value;
          } else {
            load.remove(entry.key);
          }
          continue;
        }
        if (entry.value.trim().isEmpty) {
          load.remove(entry.key);
        } else {
          load[entry.key] = entry.value;
        }
      }
      if (_device == null) {
        load.remove('device');
      } else {
        load['device'] = _device;
      }
      // Unset is the default: the engine decodes on the fastest runtime that
      // loads, a LiteRT one when a file is given (#800). ggml named takes no
      // LiteRT file: the engine refuses one.
      if (_codecRuntime == null) {
        load.remove('codec_runtime');
        if (_codecLitert.text.trim().isEmpty) {
          load.remove('codec_litert');
        } else {
          load['codec_litert'] = _codecLitert.text.trim();
        }
      } else if (_codecRuntime == 'ggml') {
        load['codec_runtime'] = 'ggml';
        load.remove('codec_litert');
      } else {
        load['codec_runtime'] = _codecRuntime;
        if (_codecLitert.text.trim().isEmpty) {
          load.remove('codec_litert');
        } else {
          load['codec_litert'] = _codecLitert.text.trim();
        }
      }
      if (_threads.text.trim().isEmpty) {
        load.remove('threads');
      } else {
        final value = int.tryParse(_threads.text.trim());
        if (value == null) {
          throw const FormatException('Threads must be a whole number.');
        }
        load['threads'] = value;
      }
      if (_cache.text.trim().isEmpty) {
        load.remove('cache_dir');
      } else {
        load['cache_dir'] = _cache.text.trim();
      }
      final previousLoad = Map<String, Object?>.from(
        (doc['load'] as Map?) ?? {},
      );
      doc['load'] = load;
      final previousRender = Map<String, Object?>.from(
        (doc['render'] as Map?) ?? {},
      );
      final scheduled = withScheduler(doc, _scheduler);
      final render = Map<String, Object?>.from(
        (scheduled['render'] as Map?) ?? {},
      );
      if (render.isEmpty) {
        doc.remove('render');
      } else {
        doc['render'] = render;
      }
      final previousOutput = Map<String, Object?>.from(
        (doc['output'] as Map?) ?? {},
      );
      final output = Map<String, Object?>.from((doc['output'] as Map?) ?? {});
      final waitText = _adaptiveWait.text.trim();
      if (waitText.isEmpty) {
        output.remove('adaptive_buffer_ms');
      } else {
        final wait = int.tryParse(waitText);
        if (wait == null || wait < 0 || wait > 20000) {
          throw const FormatException(
            'Adaptive buffer wait must be a whole number from 0 to 20000 ms.',
          );
        }
        output['adaptive_buffer_ms'] = wait;
      }
      if (_prebuffer.text.trim().isEmpty) {
        output.remove('playback_prebuffer_ms');
      } else {
        final value = int.tryParse(_prebuffer.text.trim());
        if (value == null)
          throw const FormatException(
            'Playback prebuffer must be a whole number.',
          );
        output['playback_prebuffer_ms'] = value;
      }
      if (output.isEmpty) {
        doc.remove('output');
      } else {
        doc['output'] = output;
      }
      playbackPrebufferMs(doc);
      adaptiveBufferWait(doc);
      if (mapEquals(previousLoad, load) &&
          mapEquals(previousOutput, output) &&
          jsonEncode(previousRender) == jsonEncode(render)) {
        _uncommittedImports.removeAll(
          [load['model'], load['codec'], load['voice']].whereType<String>(),
        );
        if (mounted) Navigator.of(context).pop(false);
        return;
      }

      final committedPaths = [
        load['model'],
        load['codec'],
        load['voice'],
      ].whereType<String>().toSet();
      await widget.store.save(doc);
      _uncommittedImports.removeAll(committedPaths);
      _retainedDocuments = committedPaths
          .where((value) => value.startsWith('content://'))
          .toSet();
      await _settleDocumentGrants();
      if (mounted) Navigator.of(context).pop(true);
    } catch (error) {
      if (mounted) {
        setState(
          () => _error = error is FormatException
              ? error.message
              : error is UnsupportedError
              ? error.message
              : 'Settings could not be saved. Check access to the settings folder and try again.',
        );
      }
    } finally {
      _saving = false;
      if (mounted) {
        setState(() {});
      } else {
        _discardUncommitted();
      }
    }
  }

  @override
  void dispose() {
    if (!_saving) _discardUncommitted();
    _threads.dispose();
    _prebuffer.dispose();
    _adaptiveWait.dispose();
    _cache.dispose();
    _model.dispose();
    _codec.dispose();
    _voice.dispose();
    _codecLitert.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => Scaffold(
    appBar: AppBar(title: const Text('Settings')),
    bottomNavigationBar: _document == null
        ? null
        : SafeArea(
            child: DecoratedBox(
              decoration: BoxDecoration(
                color: Theme.of(context).colorScheme.surface,
                border: Border(
                  top: BorderSide(
                    color: Theme.of(context).colorScheme.outlineVariant,
                  ),
                ),
              ),
              child: Center(
                heightFactor: 1,
                child: ConstrainedBox(
                  constraints: const BoxConstraints(maxWidth: 800),
                  child: Padding(
                    padding: const EdgeInsets.fromLTRB(16, 12, 16, 12),
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: [
                        if (_error != null) ...[
                          ConstrainedBox(
                            constraints: const BoxConstraints(maxHeight: 96),
                            child: SingleChildScrollView(
                              child: Semantics(
                                liveRegion: true,
                                child: Text(
                                  _error!,
                                  style: TextStyle(
                                    color: Theme.of(context).colorScheme.error,
                                  ),
                                ),
                              ),
                            ),
                          ),
                          const SizedBox(height: 8),
                        ],
                        Align(
                          alignment: Alignment.centerRight,
                          child: FilledButton(
                            onPressed: _picking || _saving ? null : _save,
                            child: const Text(
                              'Save settings',
                              textAlign: TextAlign.center,
                            ),
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
              ),
            ),
          ),
    body: _document == null
        ? Center(child: Text(_error ?? 'Loading…'))
        : SingleChildScrollView(
            child: Center(
              child: ConstrainedBox(
                constraints: const BoxConstraints(maxWidth: 800),
                child: Padding(
                  padding: const EdgeInsets.all(16),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      Text(
                        'Models',
                        style: Theme.of(context).textTheme.titleLarge,
                      ),
                      const Text(
                        'Choose a published voice model or use your own files.',
                      ),
                      const SizedBox(height: 8),
                      if (_models.length > 6) ...[
                        TextField(
                          key: const Key('model_search'),
                          decoration: const InputDecoration(
                            prefixIcon: Icon(Icons.search),
                            labelText: 'Find a model',
                          ),
                          onChanged: (value) => setState(() {
                            _modelQuery = value.trim().toLowerCase();
                            _modelLimit = 12;
                          }),
                        ),
                        const SizedBox(height: 8),
                      ],
                      if (_selectedModel != null &&
                          !_shownModels.contains(_selectedModel))
                        Text('Selected: ${_selectedModel!.title}'),
                      for (final model in _shownModels)
                        _modelChoice(model.id, model.title, model.details),
                      if (_modelQuery.isNotEmpty && _matchingModels.isEmpty)
                        const Padding(
                          padding: EdgeInsets.symmetric(vertical: 8),
                          child: Text('No matching published models.'),
                        ),
                      if (_matchingModels.length > _modelLimit)
                        Align(
                          alignment: Alignment.centerLeft,
                          child: TextButton(
                            key: const Key('more_models'),
                            onPressed: () => setState(() => _modelLimit += 12),
                            child: const Text('Show more models'),
                          ),
                        ),
                      _modelChoice(
                        'manual',
                        'Manual model files',
                        'Choose your own model, codec and prepared voice',
                      ),
                      if (_selectedModel?.requiresVoice == true) ...[
                        const Text(
                          'Choose a prepared reference voice to use this model.',
                        ),
                        if (_selectedModel?.engine == 'kitten-tts-2')
                          const Text(
                            'Powered by KittenML. Model: Stellon Labs Community License; decoder: MIT.',
                          ),
                        _fileField(
                          'voice',
                          'Prepared voice file path',
                          'published_voice_path',
                          _voice,
                          keepSource: true,
                        ),
                      ],
                      if (_modelSource == 'manual') ...[
                        DropdownButtonFormField<String>(
                          key: const Key('engine'),
                          initialValue: _engine,
                          isExpanded: true,
                          decoration: const InputDecoration(
                            labelText: 'Engine',
                          ),
                          items: [
                            const DropdownMenuItem(
                              value: null,
                              child: Text('Automatic'),
                            ),
                            const DropdownMenuItem(
                              value: 'qwen3-tts',
                              child: Text('Qwen3-TTS'),
                            ),
                            const DropdownMenuItem(
                              value: 'kitten-tts-2',
                              child: Text('Kitten-TTS 2'),
                            ),
                            if (_engine == 'fake')
                              const DropdownMenuItem(
                                value: 'fake',
                                child: Text('Fake test engine (saved)'),
                              ),
                          ],
                          onChanged: (value) => setState(() => _engine = value),
                        ),
                        const Text(
                          'Choose a file or enter an app-readable path. Android keeps selected documents in their original location.',
                        ),
                        _fileField(
                          'model',
                          'Model file path (blank for default)',
                          'model_path',
                          _model,
                        ),
                        _fileField(
                          'codec',
                          'Codec file path (blank for default)',
                          'codec_path',
                          _codec,
                        ),
                        _fileField(
                          'voice',
                          'Prepared voice file path (optional)',
                          'voice_path',
                          _voice,
                        ),
                      ],
                      if (_picking)
                        const Text('Selecting or importing a file…'),
                      const SizedBox(height: 24),
                      Text(
                        'Runtime',
                        style: Theme.of(context).textTheme.titleLarge,
                      ),
                      const Text('Choose how the engine runs.'),
                      LayoutBuilder(
                        builder: (context, constraints) =>
                            constraints.maxWidth >= 560
                            ? Row(
                                children: [
                                  Expanded(child: _deviceField()),
                                  const SizedBox(width: 16),
                                  Expanded(child: _threadsField()),
                                ],
                              )
                            : Column(
                                children: [_deviceField(), _threadsField()],
                              ),
                      ),
                      _codecRuntimeField(),
                      _schedulerField(),
                      if (_codecRuntime != 'ggml')
                        TextField(
                          key: const Key('codec_litert_path'),
                          controller: _codecLitert,
                          decoration: InputDecoration(
                            labelText: 'LiteRT decoder file path',
                            helperText: _codecRuntime == null
                                ? 'Optional. With the decoder exported to LiteRT (.tflite), the fastest LiteRT runtime that loads decodes, GPU fp16 first; without one, ggml.'
                                : 'The codec decoder exported to LiteRT (.tflite), as an app-readable path.',
                          ),
                        ),
                      TextField(
                        key: const Key('adaptive_buffer_ms'),
                        controller: _adaptiveWait,
                        keyboardType: TextInputType.number,
                        decoration: const InputDecoration(
                          labelText:
                              'Adaptive buffer wait (ms; blank or 0 = off)',
                          helperText: 'Optional gate wait, up to 20000 ms.',
                        ),
                      ),
                      TextField(
                        key: const Key('playback_prebuffer_ms'),
                        controller: _prebuffer,
                        keyboardType: TextInputType.number,
                        decoration: const InputDecoration(
                          labelText:
                              'Playback prebuffer in ms (blank or 0: off)',
                          helperText: 'Optional, 0–20000. Requires a compatible output; may increase waiting.',
                        ),
                      ),
                      ExpansionTile(
                        key: const Key('cache_override'),
                        tilePadding: EdgeInsets.zero,
                        initiallyExpanded: _cache.text.trim().isNotEmpty,
                        title: const Text('Engine cache'),
                        subtitle: Text(
                          _cache.text.trim().isEmpty
                              ? 'Standard location'
                              : 'Custom location',
                        ),
                        children: [
                          if (Platform.isAndroid)
                            const Text(
                              'Published models use the shared folder selected when downloading.',
                            ),
                          TextField(
                            controller: _cache,
                            onChanged: (_) => setState(() {}),
                            decoration: const InputDecoration(
                              labelText: 'Cache folder (blank for default)',
                            ),
                          ),
                        ],
                      ),
                    ],
                  ),
                ),
              ),
            ),
          ),
  );
}

/// The settings' name for an unset `load.codec_runtime`: the engine's default,
/// the fastest runtime that loads (#800). It is never saved.
const fastestCodecRuntime = 'fastest';

/// The decoder runtimes the settings offer, in order: [fastestCodecRuntime]
/// (the default), `ggml` (every engine's own), then the engine's
/// `capabilities.codec_runtimes`, then a saved choice the engine did not list,
/// so it stays visible until changed.
List<String> codecRuntimeChoices(List<String> supported, String? saved) => [
  fastestCodecRuntime,
  'ggml',
  for (final runtime in supported)
    if (runtime != 'ggml') runtime,
  if (saved != null && saved != 'ggml' && !supported.contains(saved)) saved,
];

/// The settings' name for an unset `render.scheduler`: the engine's `auto`,
/// the fastest scheduler it supports for the read. It is never saved.
const fastestScheduler = 'fastest';

/// The schedulers the settings offer, in order: [fastestScheduler] (the
/// default), the engine's listed schedulers, then a saved choice the engine did
/// not list, so it stays visible until changed.
List<String> schedulerChoices(List<String> supported, String? saved) => [
  fastestScheduler,
  ...supported,
  if (saved != null && !supported.contains(saved)) saved,
];
