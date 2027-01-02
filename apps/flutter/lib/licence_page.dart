import 'package:material_ui/material_ui.dart';

import 'app_build.dart';
import 'app_strings.dart';
import 'model_catalog.dart';
import 'model_labels.dart';

class LicencePage extends StatelessWidget {
  const LicencePage({
    super.key,
    required this.models,
    this.loadBuild = loadAppBuild,
  });

  final List<PublishedModel> models;
  final Future<AppBuild> Function() loadBuild;

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    return Scaffold(
      appBar: AppBar(title: Text(strings.readerAbout)),
      body: SafeArea(
        child: ListView(
          padding: const EdgeInsets.all(16),
          children: [
            AppBuildHeader(load: loadBuild),
            const _Notice(title: 'ggtts · MIT', file: 'LICENSE'),
            const _Notice(title: 'Apache-2.0', file: 'Apache-2.0.txt'),
            const _Notice(
              title: 'Chiron GoRound TC · OFL-1.1',
              file: 'chiron-go-round-tc-OFL-1.1.txt',
            ),
            _Notice(title: strings.licenceThirdParty, file: 'THIRD_PARTY.md'),
            ListTile(
              title: Text(strings.licencePackages),
              trailing: const Icon(Icons.chevron_right),
              onTap: () =>
                  showLicensePage(context: context, applicationName: 'ggtts'),
            ),
            const Divider(),
            Text(
              strings.licenceModels,
              style: Theme.of(context).textTheme.titleLarge,
            ),
            const SizedBox(height: 8),
            Text(strings.licenceVoices),
            if (models.isEmpty) Text(strings.licenceMissing),
            for (final model in models)
              ExpansionTile(
                title: Text(model.displayTitle(strings)),
                subtitle: Text(
                  model.files?.isNotEmpty == true
                      ? model.files!
                            .map((file) => file.licence)
                            .toSet()
                            .join(', ')
                      : strings.licenceMissing,
                ),
                children: [
                  if (model.engine == 'kitten-tts-2')
                    ListTile(title: Text(strings.settingsKittenLicense)),
                  for (final file
                      in model.files ?? const <PublishedModelFile>[])
                    ListTile(
                      title: Text(file.filename),
                      subtitle: SelectableText('${file.licence}\n${file.url}'),
                    ),
                ],
              ),
          ],
        ),
      ),
    );
  }
}

class _Notice extends StatelessWidget {
  const _Notice({required this.title, required this.file});
  final String title, file;

  @override
  Widget build(BuildContext context) => ListTile(
    title: Text(title),
    trailing: const Icon(Icons.chevron_right),
    onTap: () {
      final text = DefaultAssetBundle.of(context)
          .loadString('assets/licences/$file');
      Navigator.of(context).push(
        MaterialPageRoute<void>(
          builder: (context) => Scaffold(
            appBar: AppBar(title: Text(title)),
            body: SafeArea(
              child: SingleChildScrollView(
                padding: const EdgeInsets.all(16),
                child: FutureBuilder<String>(
                  future: text,
                  builder: (context, snapshot) {
                    if (snapshot.hasError) {
                      return Text(appStrings(context).licenceReadError);
                    }
                    if (!snapshot.hasData) {
                      return const CircularProgressIndicator();
                    }
                    return SelectableText(snapshot.requireData);
                  },
                ),
              ),
            ),
          ),
        ),
      );
    },
  );
}
