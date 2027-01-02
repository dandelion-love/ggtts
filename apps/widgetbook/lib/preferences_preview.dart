import 'dart:io';

import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/app_strings.dart';
import 'package:ggtts_app/model_catalog.dart';
import 'package:ggtts_app/settings_page.dart';
import 'package:ggtts_app/settings_store.dart';

import 'preview_frame.dart';

part 'preferences.g.dart';

/// Settings that are kept until the story is left.
class _Settings extends SettingsStore {
  _Settings() : super(File('/preview/options.json'), allowDocumentUris: false);
  Map<String, Object?> _kept = {};

  @override
  Future<Map<String, Object?>> load() async => {..._kept};
  @override
  Future<void> save(Map<String, Object?> document) async => _kept = document;
}

/// The app's own Settings, with its list of models. Leaving it opens it again.
class PreferencesPreview extends StatefulWidget {
  const PreferencesPreview({super.key, required this.scenario});
  final PreferencesScenario scenario;

  @override
  State<PreferencesPreview> createState() => _PreferencesPreviewState();
}

class _PreferencesPreviewState extends State<PreferencesPreview> {
  final _store = _Settings();
  bool _diagnostics = false;

  Widget _settings(BuildContext context) => SettingsPage(
    store: _store,
    loadModels: () async => legacyModels,
    pickFile: (_) async => null,
    pickedFilesAreOwned: false,
    settleDocumentGrants: (_) async {},
    tools: (
      diagnostics: _diagnostics,
      onDiagnostics: (on) => _diagnostics = on,
      benchmarkReady: false,
      onBenchmark: (_) {},
    ),
  );

  @override
  Widget build(BuildContext context) => PreviewFrame(
    child: Navigator(
      onGenerateInitialRoutes: (_, _) => [
        MaterialPageRoute<void>(
          builder: (context) => Scaffold(
            appBar: previewAppBar(),
            body: Center(
              child: TextButton(
                onPressed: () => Navigator.of(context).push(
                  MaterialPageRoute<void>(builder: _settings),
                ),
                child: Text(appStrings(context).readerSettings),
              ),
            ),
          ),
        ),
        MaterialPageRoute<void>(builder: _settings),
      ],
    ),
  );
}
