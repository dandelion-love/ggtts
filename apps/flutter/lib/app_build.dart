import 'dart:async';
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'app_strings.dart';

/// The app's own version and build number. Both null for a build that was not
/// made from a release tag.
typedef AppBuild = ({String? version, String? build});

const _unknown = (version: null, build: null);

/// On Android, what the installed package says of itself. Elsewhere, what the
/// release script compiled in (tool/release_windows.ps1).
Future<AppBuild> loadAppBuild({
  bool? android,
  MethodChannel channel = const MethodChannel('ggtts/app_update'),
}) async {
  if (!(android ?? Platform.isAndroid)) {
    const version = String.fromEnvironment('GGTTS_APP_VERSION');
    const build = String.fromEnvironment('GGTTS_APP_BUILD');
    return version.isEmpty
        ? _unknown
        : (version: version, build: build.isEmpty ? null : build);
  }
  try {
    final info = await channel.invokeMapMethod<String, Object?>('info');
    return (
      version: info?['version'] as String?,
      build: info?['build'] as String?,
    );
  } on PlatformException {
    return _unknown;
  } on MissingPluginException {
    return _unknown;
  }
}

/// The version and build number at the top of the information page. The text
/// can be selected, to paste into a report.
class AppBuildHeader extends StatefulWidget {
  const AppBuildHeader({super.key, this.load = loadAppBuild});
  final Future<AppBuild> Function() load;

  @override
  State<AppBuildHeader> createState() => _AppBuildHeaderState();
}

class _AppBuildHeaderState extends State<AppBuildHeader> {
  late final Future<AppBuild> _build = widget.load();

  @override
  Widget build(BuildContext context) => FutureBuilder<AppBuild>(
    future: _build,
    builder: (context, snapshot) {
      final text = appStrings(context);
      final type = Theme.of(context).textTheme;
      final app = snapshot.data;
      final version = app?.version, build = app?.build;
      return Padding(
        key: const Key('app_build'),
        padding: const EdgeInsets.fromLTRB(16, 0, 16, 8),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            SelectableText(
              version == null ? 'ggtts' : text.appUpdateVersion(version),
              style: type.headlineSmall,
            ),
            if (build != null)
              SelectableText(
                text.appBuildNumber(build),
                style: type.bodyLarge,
              )
            else if (app != null && version == null)
              Text(text.appBuildUnreleased, style: type.bodyLarge),
          ],
        ),
      );
    },
  );
}
