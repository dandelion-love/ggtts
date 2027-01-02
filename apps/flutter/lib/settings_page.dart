import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart' show mapEquals;
import 'package:material_ui/material_ui.dart';

import 'settings_store.dart';
import 'app_strings.dart';
import 'app_update.dart';
import 'app_update_view.dart';
import 'display_language.dart';
import 'read_options.dart';
import 'model_picker.dart';
import 'model_catalog.dart';
import 'model_labels.dart';
import 'model_update.dart';
import 'licence_page.dart';
import 'listening_page.dart';

/// The reader's tools that Settings opens (#1561): the timing trace of the next
/// reads, and the benchmark, which runs on the reader's page after this one.
typedef ReaderTools = ({
  bool diagnostics,
  ValueChanged<bool> onDiagnostics,
  bool benchmarkReady,
  ValueChanged<bool> onBenchmark,
});

class SettingsPage extends StatefulWidget {
  const SettingsPage({
    super.key,
    required this.store,
    this.devices = const [],
    this.codecRuntimes = const [],
    this.flow,
    this.flowEngine,
    this.schedulers = const [],
    this.engines = const [],
    this.pickFile = pickModelFile,
    this.checkFile = checkPickedModelFile,
    this.pickedFilesAreOwned,
    this.loadModels = loadPublishedModels,
    this.settleDocumentGrants = settleModelDocumentGrants,
    this.standIn,
    this.onChosen,
    this.onDownloadAgreed,
    this.appUpdates,
    this.tools,
  });
  final SettingsStore store;
  final List<String> devices;

  /// The loaded engine's `capabilities.codec_runtimes`: the decoder runtimes
  /// offered. Empty until a model has been prepared, when only `ggml` and the
  /// saved choice are offered.
  final List<String> codecRuntimes;

  /// The loaded engine's `capabilities.flow` ([flowOf]) and its family. Null
  /// for an engine that declares no flow, and before a model has been
  /// prepared: the flow settings are then not shown.
  final FlowRange? flow;
  final String? flowEngine;

  /// The schedulers the loaded engine's options schema lists for
  /// `render.scheduler`, without `auto` ([schedulersOf]). Empty until a model
  /// has been prepared, when only the default and the saved choice are offered.
  final List<String> schedulers;

  /// The model engines the library registers ([modelEnginesOf] its options
  /// schema). Empty when the library could not be read: only Automatic and the
  /// saved choice are then offered.
  final List<String> engines;
  final Future<String?> Function(String) pickFile;

  /// Compares a picked file with the published one of its name.
  final Future<void> Function(String, List<PublishedModel>) checkFile;
  final Future<List<PublishedModel>> Function() loadModels;
  final Future<void> Function(Set<String>) settleDocumentGrants;

  /// The older release in use under the name of a newer one (#1428), which this
  /// page offers as an update. Null: none.
  final ReleaseStandIn? standIn;

  /// Hears that the person chose a release that is an update of another, before
  /// the page closes: that one is then meant, and not the older in its place.
  /// With `update`, they pressed the offer's button.
  final void Function(String id, {required bool update})? onChosen;

  /// Hears, once the choice is stored, which model the question on leaving
  /// named with its download and the person agreed to: that one is not asked
  /// about again.
  final void Function(String id)? onDownloadAgreed;

  /// Updates of the app itself, held by the reader. Null where it has none.
  final AppUpdateController? appUpdates;

  /// Null where the page is not opened from a reader: they are then not shown.
  final ReaderTools? tools;

  /// Test seam: Android's picker returns freshly imported app-owned files.
  final bool? pickedFilesAreOwned;
  @override
  State<SettingsPage> createState() => _SettingsPageState();
}

class _SettingsPageState extends State<SettingsPage> {
  Map<String, Object?>? _document;
  final _threads = TextEditingController();
  final _flowSteps = TextEditingController();
  final _flowGuidance = TextEditingController();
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
  bool _picking = false, _checking = false;
  bool _saving = false;
  bool _savingDisplayLanguage = false;
  bool _displayLanguageError = false;

  Future<void> _setDisplayLanguage(
    DisplayLanguageScope scope,
    DisplayLanguage language,
  ) async {
    if (_savingDisplayLanguage || _saving || _picking) return;
    setState(() {
      _savingDisplayLanguage = true;
      _displayLanguageError = false;
    });
    try {
      await scope.save(language);
    } catch (_) {
      if (mounted) setState(() => _displayLanguageError = true);
    } finally {
      if (mounted) setState(() => _savingDisplayLanguage = false);
    }
  }

  Widget _displayLanguageField(DisplayLanguageScope scope) {
    final strings = appStrings(context);
    return InputDecorator(
      decoration: InputDecoration(
        labelText: strings.settingsDisplayLanguage,
        errorText: _displayLanguageError
            ? strings.settingsLanguageSaveFailed
            : null,
      ),
      child: DropdownButtonHideUnderline(
        child: DropdownButton<DisplayLanguage>(
          key: const Key('display_language'),
          value: scope.selected,
          isExpanded: true,
          items: [
            DropdownMenuItem(
              value: DisplayLanguage.english,
              child: Text(strings.settingsLanguageEnglish),
            ),
            DropdownMenuItem(
              value: DisplayLanguage.hongKong,
              child: Text(strings.settingsLanguageHongKong),
            ),
          ],
          onChanged:
              scope.ready && !_savingDisplayLanguage && !_saving && !_picking
              ? (language) {
                  if (language != null) {
                    unawaited(_setDisplayLanguage(scope, language));
                  }
                }
              : null,
        ),
      ),
    );
  }

  List<PublishedModel> _models = const [];
  String _modelQuery = '';
  int _modelLimit = 12;
  String _modelSource = 'manual';

  /// The choice the page opened with.
  String? _openedWith;

  /// Whether a newer app was known when the page opened: it then comes first.
  /// It does not move while the page is open.
  late final bool _updateFirst = widget.appUpdates?.update != null;

  /// Whether the stored settings have a value of the advanced section.
  bool _advancedSet = false;

  /// The choices that the model has to be loaded again for, as one value, and
  /// what it was on opening. They wait for one decision; the others are kept
  /// as they are made (#1563).
  Object _choices() => jsonEncode([
    _modelSource,
    _engine,
    _device,
    _codecRuntime,
    for (final field in [
      _model,
      _codec,
      _voice,
      _threads,
      _flowSteps,
      _flowGuidance,
      _cache,
      _codecLitert,
    ])
      field.text.trim(),
  ]);
  Object? _openedChoices;
  bool get _reloads => _openedChoices != null && _openedChoices != _choices();

  Future<void> _keeping = Future.value();

  /// The last choice could not be stored, which the page says.
  bool _keepFailed = false;

  /// Back stopped for that once, so the next one leaves.
  bool _stoppedForFailure = false;

  /// Something was stored while the page was open, so the reader looks again.
  bool _kept = false;

  /// Stores the choices that need no reload. One that is not valid is left out,
  /// so the last valid value stays.
  Future<void> _keep() => _keeping = _keeping.then((_) async {
    final stored = _document;
    if (stored == null) return;
    final document = withScheduler(stored, _scheduler);
    final render = document['render'];
    if (render is Map && render.isEmpty) document.remove('render');
    final output = Map<String, Object?>.from(
      (document['output'] as Map?) ?? {},
    );
    for (final (name, field) in [
      ('adaptive_buffer_ms', _adaptiveWait),
      ('playback_prebuffer_ms', _prebuffer),
    ]) {
      final text = field.text.trim();
      if (text.isEmpty) {
        output.remove(name);
      } else if (_milliseconds(text) case final value?) {
        output[name] = value;
      }
    }
    if (output.isEmpty) {
      document.remove('output');
    } else {
      document['output'] = output;
    }
    if (jsonEncode(document) == jsonEncode(stored)) {
      // What could not be stored is as it was again.
      _keepFailed = false;
      return;
    }
    try {
      playbackPrebufferMs(document);
      adaptiveBufferWait(document);
      await widget.store.save(document);
      _document = document;
      _kept = true;
      _keepFailed = _stoppedForFailure = false;
      if (mounted) setState(() => _error = null);
    } catch (error) {
      _keepFailed = true;
      if (mounted) {
        setState(
          () => _error = error is FormatException
              ? error.message
              : appStrings(context).settingsSaveFailed,
        );
      }
    }
  });

  static int? _milliseconds(String text) {
    final value = int.tryParse(text);
    return value == null || value < 0 || value > 20000 ? null : value;
  }

  /// What is wrong with a typed value, or null.
  String? _waitProblem(TextEditingController field, String message) {
    final text = field.text.trim();
    return text.isEmpty || _milliseconds(text) != null ? null : message;
  }

  String? get _threadsProblem {
    final text = _threads.text.trim();
    return text.isEmpty || int.tryParse(text) != null
        ? null
        : appStrings(context).settingsThreadsNumber;
  }

  String? get _flowStepsProblem {
    final flow = widget.flow, text = _flowSteps.text.trim();
    if (flow == null || text.isEmpty) return null;
    final value = int.tryParse(text);
    return value == null || value < flow.minSteps || value > flow.maxSteps
        ? appStrings(context)
              .settingsFlowStepsRange(flow.minSteps, flow.maxSteps)
        : null;
  }

  String? get _flowGuidanceProblem {
    final flow = widget.flow, text = _flowGuidance.text.trim();
    if (flow == null || text.isEmpty) return null;
    final value = double.tryParse(text);
    return value == null || value < flow.minGuidance || value > flow.maxGuidance
        ? appStrings(context).settingsFlowGuidanceRange(
            flow.minGuidance.toString(),
            flow.maxGuidance.toString(),
          )
        : null;
  }

  bool _leaving = false;

  /// A second Back while the first is at work would close the reader as well.
  Future<void> _leave() async {
    if (_leaving) return;
    _leaving = true;
    try {
      await _leaveOnce();
    } finally {
      _leaving = false;
    }
  }

  /// Leaving asks only about choices that the model is loaded again for.
  Future<void> _leaveOnce() async {
    await _keep();
    if (!mounted) return;
    // The page says that the last choice was not stored. The next Back leaves.
    // Whether it failed before Back was pressed does not count: on a desktop a
    // field stores its value when the pointer goes down on the arrow.
    if (_keepFailed && !_stoppedForFailure) {
      _stoppedForFailure = true;
      return;
    }
    if (_saving || !_reloads) {
      // A file chosen again is the one in use: it is not thrown away.
      _uncommittedImports.removeAll([_model.text, _codec.text, _voice.text]);
      Navigator.of(context).pop(_kept);
      return;
    }
    final strings = appStrings(context);
    // One question for the reload and the download (#1563).
    final model = _publishedSource && _modelSource != _openedWith
        ? _models.where((m) => m.id == _modelSource).firstOrNull
        : null;
    final save = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        key: const Key('unsaved_settings'),
        title: Text(strings.settingsUnsaved),
        content: Text(
          model == null
              ? strings.settingsUnsavedHelp
              : strings.settingsUnsavedDownload(
                  model.displayTitle(strings),
                  (publishedInstallBytes(model) / 1000000000)
                      .toStringAsFixed(2),
                ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(context).pop(false),
            child: Text(strings.settingsDiscard),
          ),
          FilledButton(
            // A file still being copied is not there to save yet.
            onPressed: _picking ? null : () => Navigator.of(context).pop(true),
            child: Text(strings.settingsSave),
          ),
        ],
      ),
    );
    if (!mounted || save == null) return;
    if (save) {
      await _save(agreed: model?.id);
    } else {
      Navigator.of(context).pop(_kept);
    }
  }

  late bool _diagnostics = widget.tools?.diagnostics ?? false;

  /// Leaves for the benchmark, unless the person stays or a save fails.
  Future<void> _leaveForBenchmark(ReaderTools tools) async {
    tools.onBenchmark(true);
    await _leave();
    if (mounted && (ModalRoute.of(context)?.isCurrent ?? false)) {
      tools.onBenchmark(false);
    }
  }

  bool get _publishedSource => _modelSource != 'manual';
  bool _matchesModel(PublishedModel model) {
    if (_modelQuery.isEmpty) return true;
    final strings = appStrings(context);
    return [
      model.title,
      if (model.edition == null || model.edition!.listed.isNotEmpty)
        model.description,
      model.engine,
      model.id,
      model.displayTitle(strings),
      ...model.listedLanguages(strings),
    ].join(' ').toLowerCase().contains(_modelQuery);
  }

  /// The published models, one entry for all versions and sizes of a model
  /// (#1486). Each entry is in the order of the catalogue: latest first.
  List<List<PublishedModel>> get _families {
    final families = <String, List<PublishedModel>>{};
    for (final model in _models) {
      final family = model.edition?.family;
      families
          .putIfAbsent(
            family == null ? 'id|${model.id}' : '${model.engine}|$family',
            () => [],
          )
          .add(model);
    }
    return families.values.toList();
  }

  /// The one a person gets who does not look at versions and sizes.
  PublishedModel _leadOf(List<PublishedModel> family) =>
      family.where((model) => model.isDefault).firstOrNull ?? family.first;

  Iterable<List<PublishedModel>> get _matchingFamilies =>
      _families.where((family) => family.any(_matchesModel));
  Iterable<List<PublishedModel>> get _shownFamilies =>
      _matchingFamilies.take(_modelLimit);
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

  /// The release in use and the newer one its name now means, or null.
  ({PublishedModel older, PublishedModel newer})? get _update {
    final older = _models
        .where((model) => model.id == widget.standIn?.older)
        .firstOrNull;
    final newer = _models
        .where((model) => model.id == widget.standIn?.newer)
        .firstOrNull;
    return older == null || newer == null ? null : (older: older, newer: newer);
  }

  /// One line that offers the newer release, with its size, and a button (#1428).
  /// Nothing is downloaded before the button is pressed.
  Widget _updateOffer(PublishedModel older, PublishedModel newer) {
    final strings = appStrings(context);
    final added = [
      for (final code in addedLanguages(newer, older))
        strings.readerLanguageName(code),
    ];
    final language = added.isEmpty
        ? newer.updates?.adds ?? ''
        : added.join(' · ');
    final size = ((newer.updates?.sizeBytes ?? newer.sizeBytes) / 1000000000)
        .toStringAsFixed(2);
    final version = newer.edition?.version;
    return Row(
      key: const Key('model_update'),
      children: [
        Expanded(
          child: Text(
            version == null
                ? strings.settingsModelUpdate(language, size)
                : strings.settingsVersionUpdate(version, language, size),
          ),
        ),
        TextButton(
          key: const Key('model_update_button'),
          onPressed: _picking || _saving
              ? null
              : () {
                  setState(() {
                    if (_modelSource != 'manual') {
                      _modelSource = newer.id;
                      return;
                    }
                    // Files of the person's own beside the release: they stay,
                    // and the name is the newer release's already.
                    if (_model.text.trim().isNotEmpty || !newer.isDefault) {
                      _model.text = newer.id;
                    }
                    if (_engine != newer.engine) _engine = null;
                  });
                  unawaited(_save(update: true));
                },
          child: Text(strings.settingsUpdateModel),
        ),
      ],
    );
  }

  /// One card for a model. It shows the version and size that are selected;
  /// where none is, those it gives: the recommended ones, or in a search the
  /// first that match.
  Widget _publishedChoice(List<PublishedModel> family) {
    final strings = appStrings(context);
    final lead = _leadOf(family);
    final selected = family.where((m) => m.id == _modelSource).firstOrNull;
    final model =
        selected ??
        (_matchesModel(lead) ? lead : family.firstWhere(_matchesModel));
    return _modelChoice(
      model.id,
      model.displayName(strings),
      // The version and size that the selected model has are on the row that
      // changes them.
      pills: model.pills(strings, exact: model != lead && selected == null),
      name: lead.id,
      languages: model.listedLanguages(strings),
      versions: selected != null && family.length > 1
          ? _versionChoice(family, selected)
          : null,
    );
  }

  /// The other versions and sizes of the selected model, closed until asked
  /// for: the recommended ones suit almost everyone.
  Widget _versionChoice(List<PublishedModel> family, PublishedModel selected) {
    final strings = appStrings(context);
    final edition = selected.edition!;
    final versions = {for (final model in family) model.edition!.version};
    final sizes = [
      for (final model in family)
        if (model.edition!.version == edition.version) model,
    ];
    // Another version keeps the size where it has that one.
    PublishedModel of(String version) {
      final models = family.where((m) => m.edition!.version == version);
      return models.where((m) => m.edition!.bits == edition.bits).firstOrNull ??
          models.first;
    }

    return ExpansionTile(
      key: const Key('model_versions'),
      shape: const Border(),
      dense: true,
      minTileHeight: 48,
      title: Text(
        strings.settingsModelVersions,
        style: Theme.of(context).textTheme.bodyMedium,
      ),
      subtitle: Text(
        '${edition.version} · ${strings.modelPrecision(edition.bits)}',
      ),
      children: [
        if (versions.length > 1) ...[
          _optionHeading(strings.settingsModelVersion),
          for (final version in versions)
            _optionRow(
              Key('model_version_$version'),
              version == versions.first
                  ? strings.settingsLatestVersion(version)
                  : version,
              version != versions.first &&
                      of(version).languages?.missing.contains('cmn') == true
                  ? strings.modelPrevious
                  : null,
              of(version).id,
              selected: version == edition.version,
            ),
        ],
        if (sizes.length > 1) ...[
          _optionHeading(strings.settingsModelSize),
          for (final model in sizes)
            _optionRow(
              Key('model_bits_${model.edition!.bits}'),
              strings.modelPrecision(model.edition!.bits),
              [
                '${(model.sizeBytes / 1000000000).toStringAsFixed(2)} GB',
                if (model.isDefault)
                  strings.modelRecommended
                else if (model.edition!.bits > sizes.first.edition!.bits)
                  strings.modelLarger,
              ].join(' · '),
              model.id,
              selected: model == selected,
            ),
        ],
        if (selected.listedLanguages(strings) case final languages
            when languages.isNotEmpty) ...[
          _optionHeading(strings.modelListedHeading),
          Align(
            alignment: AlignmentDirectional.centerStart,
            child: Padding(
              padding: const EdgeInsets.fromLTRB(16, 4, 16, 0),
              child: Text(languages.join(' · ')),
            ),
          ),
        ],
        const SizedBox(height: 8),
      ],
    );
  }

  Widget _optionHeading(String text) => Align(
    alignment: AlignmentDirectional.centerStart,
    child: Padding(
      padding: const EdgeInsets.fromLTRB(16, 8, 16, 0),
      child: Text(text, style: Theme.of(context).textTheme.labelMedium),
    ),
  );

  Widget _optionRow(
    Key key,
    String title,
    String? details,
    String id, {
    required bool selected,
  }) => Semantics(
    selected: selected,
    inMutuallyExclusiveGroup: true,
    child: ListTile(
      key: key,
      dense: true,
      minTileHeight: 48,
      leading: Icon(
        selected ? Icons.radio_button_checked : Icons.radio_button_unchecked,
      ),
      title: Text(title),
      subtitle: details == null ? null : Text(details),
      onTap: _picking || _saving
          ? null
          : () => setState(() => _modelSource = id),
    ),
  );

  /// [name] is what the card is called where it stands for several releases.
  Widget _modelChoice(
    String value,
    String title, {
    String? description,
    List<String> pills = const [],
    String? name,
    List<String> languages = const [],
    Widget? versions,
  }) {
    final strings = appStrings(context);
    final selected = _modelSource == value;
    final enabled = !_picking && !_saving;
    void select() => setState(() => _modelSource = value);
    return Card(
      color: selected ? Theme.of(context).colorScheme.secondaryContainer : null,
      child: Column(
        children: [
          Semantics(
            key: Key('model_source_${_choiceKey(name ?? value)}'),
            container: true,
            label: [title, ?description, ...pills].join(', '),
            selected: selected,
            button: true,
            enabled: enabled,
            onTap: enabled ? select : null,
            child: ExcludeSemantics(
              child: ListTile(
                title: Text(title),
                subtitle: description != null
                    ? Text(description)
                    : Padding(
                        padding: const EdgeInsets.only(top: 6),
                        child: Wrap(
                          spacing: 6,
                          runSpacing: 6,
                          children: [for (final pill in pills) _Pill(pill)],
                        ),
                      ),
                trailing: selected
                    ? const Icon(Icons.check_circle)
                    : const Icon(Icons.circle_outlined),
                onTap: enabled ? select : null,
              ),
            ),
          ),
          // With other versions to choose from, the list is among them.
          if (selected && versions == null && languages.length > 2)
            ExpansionTile(
              key: ValueKey('model_languages_$value'),
              shape: const Border(),
              dense: true,
              minTileHeight: 48,
              title: Text(
                strings.modelListedSummary(
                  languages.length,
                  languages[0],
                  languages[1],
                ),
                style: Theme.of(context).textTheme.bodyMedium,
              ),
              childrenPadding: const EdgeInsets.fromLTRB(16, 0, 16, 16),
              expandedCrossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  strings.modelListedHeading,
                  style: Theme.of(context).textTheme.labelMedium,
                ),
                const SizedBox(height: 4),
                Text(languages.join(' · ')),
              ],
            ),
          ?versions,
        ],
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
    // A typed value can be a choice to decide on, or not valid.
    for (final field in [
      _model,
      _codec,
      _voice,
      _threads,
      _flowSteps,
      _flowGuidance,
      _prebuffer,
      _adaptiveWait,
      _cache,
      _codecLitert,
    ]) {
      field.addListener(_typed);
    }
    _load();
  }

  void _typed() {
    if (mounted && _openedChoices != null) setState(() {});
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
        if (_update case (:final older, :final newer)?
            when _modelSource == newer.id) {
          _modelSource = older.id;
        }
        _openedWith = _modelSource;
        _threads.text = load['threads']?.toString() ?? '';
        _flowSteps.text = load['flow_steps']?.toString() ?? '';
        _flowGuidance.text = load['flow_guidance']?.toString() ?? '';
        final output = doc['output'];
        _prebuffer.text = output is Map
            ? output['playback_prebuffer_ms']?.toString() ?? ''
            : '';
        _cache.text = load['cache_dir'] as String? ?? '';
        _adaptiveWait.text = output is Map
            ? output['adaptive_buffer_ms']?.toString() ?? ''
            : '';
        _advancedSet =
            _device != null ||
            _codecRuntime != null ||
            _scheduler != null ||
            [
              _threads,
              _flowSteps,
              _flowGuidance,
              _prebuffer,
              _adaptiveWait,
              _cache,
              _codecLitert,
            ].any((field) => field.text.trim().isNotEmpty);
        _openedChoices = _choices();
      });
    } catch (_) {
      if (mounted) {
        setState(() => _error = appStrings(context).settingsLoadFailed);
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
        if (mounted) setState(() => _checking = true);
        try {
          await widget.checkFile(selected, _models);
        } catch (_) {
          // An unsaved document's access is given back when the page closes.
          if (_uncommittedImports.remove(selected)) _discardImport(selected);
          rethrow;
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
    } on ModelFileMismatch catch (error) {
      if (mounted) {
        setState(
          () => _error = appStrings(context).settingsPickMismatch(error.name),
        );
      }
    } catch (_) {
      if (mounted) {
        setState(() => _error = appStrings(context).settingsPickFailed);
      }
    } finally {
      if (mounted) setState(() => _picking = _checking = false);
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
          tooltip: switch (kind) {
            'model' => appStrings(context).settingsChooseModel,
            'codec' => appStrings(context).settingsChooseCodec,
            _ => appStrings(context).settingsChooseVoice,
          },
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
    decoration: InputDecoration(labelText: appStrings(context).settingsDevice),
    items: [
      DropdownMenuItem(
        value: null,
        child: Text(appStrings(context).settingsDefault),
      ),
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
    // A catalog model never binds a LiteRT file the CPU runtime can use, so
    // litert-cpu can only be refused until the reader names one (#1269).
    final cpuUnusable = litertCpuUnavailable(
      catalogModel: _publishedSource,
      codecLitert: _codecLitert.text,
    );
    return DropdownButtonFormField<String>(
      key: const Key('codec_runtime'),
      initialValue: _codecRuntime,
      isExpanded: true,
      decoration: InputDecoration(
        labelText: appStrings(context).settingsDecoderRuntime,
        helperText: widget.codecRuntimes.isEmpty
            ? appStrings(context).settingsDecoderRuntimeHelp
            : null,
      ),
      items: [
        for (final runtime in choices)
          DropdownMenuItem(
            value: runtime == fastestCodecRuntime ? null : runtime,
            enabled: !(cpuUnusable && runtime == 'litert-cpu'),
            child: Text(
              runtime == fastestCodecRuntime
                  ? appStrings(context).settingsFastestDefault
                  : cpuUnusable && runtime == 'litert-cpu'
                  ? appStrings(context).settingsNeedsLiteRtCpuFile(runtime)
                  : runtime == 'ggml' || widget.codecRuntimes.contains(runtime)
                  ? runtime
                  : appStrings(context).settingsSavedChoice(runtime),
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
        labelText: appStrings(context).settingsScheduler,
        helperText: widget.schedulers.isEmpty
            ? appStrings(context).settingsSchedulerHelp
            : appStrings(context).settingsSchedulerDescription,
      ),
      items: [
        for (final scheduler in choices)
          DropdownMenuItem(
            value: scheduler == fastestScheduler ? null : scheduler,
            child: Text(
              scheduler == fastestScheduler
                  ? appStrings(context).settingsFastestDefault
                  : widget.schedulers.contains(scheduler)
                  ? scheduler
                  : appStrings(context).settingsSavedChoice(scheduler),
            ),
          ),
      ],
      onChanged: (value) {
        setState(() => _scheduler = value);
        unawaited(_keep());
      },
    );
  }

  /// Whether the flow settings apply: the loaded engine declares a flow, and
  /// the model chosen here is that engine's (or leaves the engine open).
  bool get _flowShown {
    if (widget.flow == null) return false;
    final engine = _publishedSource ? _selectedModel?.engine : _engine;
    return engine == null || engine == 'auto' || engine == widget.flowEngine;
  }

  List<Widget> _flowFields() {
    final flow = widget.flow!;
    final strings = appStrings(context);
    String number(double v) =>
        v == v.roundToDouble() ? v.toStringAsFixed(0) : v.toString();
    return [
      TextField(
        key: const Key('flow_steps'),
        controller: _flowSteps,
        keyboardType: TextInputType.number,
        decoration: InputDecoration(
          errorText: _flowStepsProblem,
          labelText: strings.settingsFlowSteps(
            flow.minSteps,
            flow.maxSteps,
            flow.defaultSteps,
          ),
          helperText: strings.settingsFlowStepsHelp,
        ),
      ),
      TextField(
        key: const Key('flow_guidance'),
        controller: _flowGuidance,
        keyboardType: const TextInputType.numberWithOptions(decimal: true),
        decoration: InputDecoration(
          errorText: _flowGuidanceProblem,
          labelText: strings.settingsFlowGuidance(
            number(flow.minGuidance),
            number(flow.maxGuidance),
            number(flow.defaultGuidance),
          ),
          helperText: strings.settingsFlowGuidanceHelp,
        ),
      ),
    ];
  }

  /// A wait in milliseconds, kept when the person leaves the field.
  Widget _keptField(
    Key key,
    TextEditingController field, {
    required String label,
    required String help,
    required String problem,
  }) => Focus(
    canRequestFocus: false,
    skipTraversal: true,
    onFocusChange: (focused) {
      if (!focused) unawaited(_keep());
    },
    child: TextField(
      key: key,
      controller: field,
      keyboardType: TextInputType.number,
      onSubmitted: (_) => unawaited(_keep()),
      decoration: InputDecoration(
        labelText: label,
        helperMaxLines: 5,
        helperText: help,
        errorMaxLines: 3,
        errorText: _waitProblem(field, problem),
      ),
    ),
  );

  Widget _threadsField() => TextField(
    controller: _threads,
    keyboardType: TextInputType.number,
    decoration: InputDecoration(
      labelText: appStrings(context).settingsThreads,
      errorText: _threadsProblem,
    ),
  );

  /// [agreed] is the model whose download the person said yes to just now.
  Future<void> _save({bool update = false, String? agreed}) async {
    if (_saving || _picking) return;
    setState(() => _saving = true);
    try {
      await _keep();
      if (!mounted) return;
      final doc = Map<String, Object?>.from(_document!);
      final load = Map<String, Object?>.from((doc['load'] as Map?) ?? {});
      final inUse = _update;
      // The older release in a newer one's place is what the stored name means
      // here, so that name stays.
      final selectedModel = !_publishedSource
          ? null
          : _modelSource == inUse?.older.id
          ? inUse!.newer
          : _models.firstWhere((m) => m.id == _modelSource);
      final chosen = update
          ? inUse?.newer
          : selectedModel?.updates != null &&
                _modelSource == selectedModel!.id &&
                _modelSource != _openedWith
          ? selectedModel
          : null;
      if (selectedModel?.requiresVoice == true && _voice.text.trim().isEmpty) {
        throw FormatException(appStrings(context).settingsNeedVoice);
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
        if (_threadsProblem case final problem?) throw FormatException(problem);
        load['threads'] = int.parse(_threads.text.trim());
      }
      // The flow settings are values of two load options. They are kept only
      // for the engine that declares them: another engine refuses them.
      final flow = widget.flow;
      if (flow == null || !_flowShown) {
        load.remove('flow_steps');
        load.remove('flow_guidance');
      } else {
        final steps = _flowSteps.text.trim();
        if (steps.isEmpty) {
          load.remove('flow_steps');
        } else {
          if (_flowStepsProblem case final problem?) {
            throw FormatException(problem);
          }
          load['flow_steps'] = int.parse(steps);
        }
        final guidance = _flowGuidance.text.trim();
        if (guidance.isEmpty) {
          load.remove('flow_guidance');
        } else {
          if (_flowGuidanceProblem case final problem?) {
            throw FormatException(problem);
          }
          load['flow_guidance'] = double.parse(guidance);
        }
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
      if (chosen == null && mapEquals(previousLoad, load)) {
        _uncommittedImports.removeAll(
          [load['model'], load['codec'], load['voice']].whereType<String>(),
        );
        if (mounted) Navigator.of(context).pop(_kept);
        return;
      }

      final committedPaths = [
        load['model'],
        load['codec'],
        load['voice'],
      ].whereType<String>().toSet();
      await widget.store.save(doc);
      _uncommittedImports.removeAll(committedPaths);
      _retainedDocuments = {
        ...committedPaths.where((value) => value.startsWith('content://')),
        // The published model may still have to be downloaded, and a no to that
        // goes back to these.
        if (_publishedSource) ..._retainedDocuments,
      };
      await _settleDocumentGrants();
      if (chosen != null) widget.onChosen?.call(chosen.id, update: update);
      if (agreed != null) widget.onDownloadAgreed?.call(agreed);
      if (mounted) Navigator.of(context).pop(true);
    } catch (error) {
      if (mounted) {
        setState(
          () => _error = error is FormatException
              ? error.message
              : error is UnsupportedError
              ? error.message
              : appStrings(context).settingsSaveFailed,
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
    _flowSteps.dispose();
    _flowGuidance.dispose();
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
  Widget build(BuildContext context) => PopScope<bool>(
    canPop: false,
    onPopInvokedWithResult: (didPop, _) {
      if (!didPop) unawaited(_leave());
    },
    child: Scaffold(
      appBar: AppBar(title: Text(appStrings(context).settingsTitle)),
      // Only where there is something to decide or to say.
      bottomNavigationBar: _document == null || (!_reloads && _error == null)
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
                                      color: Theme.of(context)
                                          .colorScheme
                                          .error,
                                    ),
                                  ),
                                ),
                              ),
                            ),
                            const SizedBox(height: 8),
                          ],
                          if (_reloads) ...[
                            Text(appStrings(context).settingsReloads),
                            const SizedBox(height: 8),
                            Align(
                              alignment: Alignment.centerRight,
                              child: FilledButton(
                                key: const Key('apply_settings'),
                                onPressed: _picking || _saving ? null : _save,
                                child: Text(
                                  appStrings(context).settingsSave,
                                  textAlign: TextAlign.center,
                                ),
                              ),
                            ),
                          ],
                        ],
                      ),
                    ),
                  ),
                ),
              ),
            ),
      body: _document == null
          ? Center(child: Text(_error ?? appStrings(context).settingsLoading))
          : SingleChildScrollView(
              child: Center(
                child: ConstrainedBox(
                  constraints: const BoxConstraints(maxWidth: 800),
                  child: Padding(
                    padding: const EdgeInsets.all(16),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: [
                        if (DisplayLanguageScope.maybeOf(context)
                            case final displayLanguage?) ...[
                          _displayLanguageField(displayLanguage),
                          const SizedBox(height: 24),
                        ],
                        if (widget.appUpdates case final updates?
                            when _updateFirst)
                          AppUpdateSection(updates: updates),
                        Text(
                          appStrings(context).settingsModels,
                          style: Theme.of(context).textTheme.titleLarge,
                        ),
                        Text(appStrings(context).settingsModelsHelp),
                        const SizedBox(height: 8),
                        if (_families.length > 6) ...[
                          TextField(
                            key: const Key('model_search'),
                            decoration: InputDecoration(
                              prefixIcon: const Icon(Icons.search),
                              labelText: appStrings(context)
                                  .settingsModelSearch,
                            ),
                            onChanged: (value) => setState(() {
                              _modelQuery = value.trim().toLowerCase();
                              _modelLimit = 12;
                            }),
                          ),
                          const SizedBox(height: 8),
                        ],
                        if (_selectedModel != null &&
                            !_shownFamilies.any(
                              (family) => family.contains(_selectedModel),
                            ))
                          Text(
                            appStrings(context).settingsModelSelected(
                              _selectedModel!.displayTitle(appStrings(context)),
                            ),
                          ),
                        if (_update case (:final older, :final newer)?)
                          _updateOffer(older, newer),
                        for (final family in _shownFamilies)
                          _publishedChoice(family),
                        if (_modelQuery.isNotEmpty && _matchingFamilies.isEmpty)
                          Padding(
                            padding: const EdgeInsets.symmetric(vertical: 8),
                            child: Text(appStrings(context).settingsNoModels),
                          ),
                        if (_matchingFamilies.length > _modelLimit)
                          Align(
                            alignment: Alignment.centerLeft,
                            child: TextButton(
                              key: const Key('more_models'),
                              onPressed: () =>
                                  setState(() => _modelLimit += 12),
                              child: Text(
                                appStrings(context).settingsMoreModels,
                              ),
                            ),
                          ),
                        _modelChoice(
                          'manual',
                          appStrings(context).settingsManualModel,
                          description: appStrings(context)
                              .settingsManualModelHelp,
                        ),
                        if (_selectedModel?.requiresVoice == true) ...[
                          Text(appStrings(context).settingsPreparedVoiceHelp),
                          if (_selectedModel?.engine == 'kitten-tts-2')
                            Text(appStrings(context).settingsKittenLicense),
                          _fileField(
                            'voice',
                            appStrings(context).settingsPreparedVoicePath,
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
                            decoration: InputDecoration(
                              labelText: appStrings(context).settingsEngine,
                            ),
                            items: [
                              DropdownMenuItem(
                                value: null,
                                child: Text(
                                  appStrings(context).settingsAutomatic,
                                ),
                              ),
                              for (final engine in {
                                ...widget.engines,
                                if (_engine != null && _engine != 'fake')
                                  _engine!,
                              })
                                DropdownMenuItem(
                                  value: engine,
                                  child: Text(engineLabel(engine)),
                                ),
                              if (_engine == 'fake')
                                DropdownMenuItem(
                                  value: 'fake',
                                  child: Text(
                                    appStrings(context).settingsFakeSaved,
                                  ),
                                ),
                            ],
                            onChanged: (value) =>
                                setState(() => _engine = value),
                          ),
                          Text(appStrings(context).settingsFilePickerHelp),
                          _fileField(
                            'model',
                            appStrings(context).settingsModelPath,
                            'model_path',
                            _model,
                          ),
                          _fileField(
                            'codec',
                            appStrings(context).settingsCodecPath,
                            'codec_path',
                            _codec,
                          ),
                          _fileField(
                            'voice',
                            appStrings(context).settingsVoicePath,
                            'voice_path',
                            _voice,
                          ),
                        ],
                        if (_picking)
                          Text(
                            _checking
                                ? appStrings(context).settingsChecking
                                : appStrings(context).settingsPicking,
                          ),
                        const SizedBox(height: 24),
                        if (widget.appUpdates case final updates?
                            when !_updateFirst)
                          AppUpdateSection(updates: updates),
                        ExpansionTile(
                          key: const Key('advanced_settings'),
                          tilePadding: EdgeInsets.zero,
                          shape: const Border(),
                          // A value that is set is never hidden.
                          initiallyExpanded: _advancedSet,
                          title: Text(
                            appStrings(context).settingsRuntime,
                            style: Theme.of(context).textTheme.titleLarge,
                          ),
                          subtitle: Text(
                            appStrings(context).settingsRuntimeHelp,
                          ),
                          children: [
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
                                      children: [
                                        _deviceField(),
                                        _threadsField(),
                                      ],
                                    ),
                            ),
                            _codecRuntimeField(),
                            _schedulerField(),
                            if (_flowShown) ..._flowFields(),
                            if (_codecRuntime != 'ggml')
                              TextField(
                                key: const Key('codec_litert_path'),
                                controller: _codecLitert,
                                onChanged: (_) => setState(() {}),
                                decoration: InputDecoration(
                                  labelText: appStrings(context)
                                      .settingsLiteRtPath,
                                  helperMaxLines: 5,
                                  helperText: _codecRuntime == null
                                      ? appStrings(context)
                                            .settingsLiteRtOptional
                                      : appStrings(context)
                                            .settingsLiteRtRequired,
                                ),
                              ),
                            _keptField(
                              const Key('adaptive_buffer_ms'),
                              _adaptiveWait,
                              label: appStrings(context).settingsAdaptiveWait,
                              help: appStrings(context).settingsAdaptiveWaitHelp,
                              problem: appStrings(context)
                                  .settingsAdaptiveNumber,
                            ),
                            _keptField(
                              const Key('playback_prebuffer_ms'),
                              _prebuffer,
                              label: appStrings(context).settingsPrebuffer,
                              help: appStrings(context).settingsPrebufferHelp,
                              problem: appStrings(context)
                                  .settingsPrebufferNumber,
                            ),
                            ExpansionTile(
                              key: const Key('cache_override'),
                              tilePadding: EdgeInsets.zero,
                              initiallyExpanded: _cache.text.trim().isNotEmpty,
                              title: Text(appStrings(context).settingsCache),
                              subtitle: Text(
                                _cache.text.trim().isEmpty
                                    ? appStrings(context).settingsCacheDefault
                                    : appStrings(context).settingsCacheCustom,
                              ),
                              children: [
                                if (Platform.isAndroid)
                                  Text(
                                    appStrings(context).settingsCacheSharedHelp,
                                  ),
                                TextField(
                                  controller: _cache,
                                  onChanged: (_) => setState(() {}),
                                  decoration: InputDecoration(
                                    labelText: appStrings(context)
                                        .settingsCachePath,
                                  ),
                                ),
                              ],
                            ),
                          ],
                        ),
                        const SizedBox(height: 24),
                        Semantics(
                          header: true,
                          child: Text(
                            appStrings(context).settingsTools,
                            key: const Key('tools_section'),
                            style: Theme.of(context).textTheme.titleMedium,
                          ),
                        ),
                        if (widget.tools case final tools?) ...[
                          SwitchListTile(
                            key: const Key('playback_diagnostics'),
                            secondary: const Icon(Icons.timeline),
                            title: Text(appStrings(context).readerDiagnostics),
                            value: _diagnostics,
                            onChanged: (on) {
                              setState(() => _diagnostics = on);
                              tools.onDiagnostics(on);
                            },
                          ),
                          ListTile(
                            key: const Key('open_benchmark'),
                            leading: const Icon(Icons.speed),
                            title: Text(
                              appStrings(context).readerBenchmarkTooltip,
                            ),
                            enabled:
                                tools.benchmarkReady && !_saving && !_picking,
                            onTap: () => unawaited(_leaveForBenchmark(tools)),
                          ),
                          ListTile(
                            key: const Key('open_listening'),
                            leading: const Icon(Icons.hearing),
                            title: Text(appStrings(context).readerListening),
                            onTap: () => Navigator.of(context).push(
                              MaterialPageRoute<void>(
                                builder: (_) => const ListeningPage(),
                              ),
                            ),
                          ),
                        ],
                        ListTile(
                          key: const Key('open_about'),
                          leading: const Icon(Icons.info_outline),
                          title: Text(appStrings(context).readerAbout),
                          onTap: () => Navigator.of(context).push(
                            MaterialPageRoute(
                              builder: (_) => LicencePage(models: _models),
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
  );
}

/// Whether `litert-cpu` is offered only to fail: a catalog model (whose LiteRT
/// export is the GPU one, which litert-cpu is never given) with no LiteRT file
/// named by the reader.
bool litertCpuUnavailable({
  required bool catalogModel,
  required String codecLitert,
}) => catalogModel && codecLitert.trim().isEmpty;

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

/// One short fact on a model's card.
class _Pill extends StatelessWidget {
  const _Pill(this.text);
  final String text;

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    return DecoratedBox(
      decoration: BoxDecoration(
        color: colors.surfaceContainerHighest,
        borderRadius: BorderRadius.circular(12),
      ),
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
        child: Text(
          text,
          style: Theme.of(context).textTheme.labelMedium
              ?.copyWith(color: colors.onSurfaceVariant),
        ),
      ),
    );
  }
}
