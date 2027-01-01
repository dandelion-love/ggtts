import 'dart:async';

import 'package:material_ui/material_ui.dart';

import 'app_strings.dart';
import 'app_update.dart';
import 'l10n/app_localizations.dart';

/// Settings' section on the app's own version: the installed one, a check, the
/// newer one's download and install, and the daily check, which is off until
/// the person turns it on. Nothing where the app cannot be updated.
class AppUpdateSection extends StatelessWidget {
  const AppUpdateSection({super.key, required this.updates});
  final AppUpdateController updates;

  static String _mb(int bytes) => (bytes / 1000000).round().toString();

  static String? _status(AppLocalizations text, AppUpdateController updates) {
    final update = updates.update;
    return switch (updates.phase) {
      AppUpdatePhase.idle => null,
      AppUpdatePhase.checking => text.appUpdateChecking,
      AppUpdatePhase.current => text.appUpdateCurrent,
      AppUpdatePhase.available => text.appUpdateAvailable(
        '${update!.version}',
        _mb(update.sizeBytes),
      ),
      AppUpdatePhase.downloading => text.appUpdateDownloading(
        _mb(updates.received),
        _mb(update!.sizeBytes),
      ),
      AppUpdatePhase.ready => text.appUpdateReady('${update!.version}'),
      AppUpdatePhase.preparing => text.appUpdatePreparing,
      AppUpdatePhase.installing => text.appUpdateInstalling,
    };
  }

  static String _problem(AppLocalizations text, AppUpdateProblem problem) =>
      switch (problem) {
        AppUpdateProblem.check => text.appUpdateCheckFailed,
        AppUpdateProblem.download => text.appUpdateDownloadFailed,
        AppUpdateProblem.unverified => text.appUpdateUnverified,
        AppUpdateProblem.storage => text.appUpdateStorage,
        AppUpdateProblem.busy => text.appUpdateBusy,
        AppUpdateProblem.permission => text.appUpdatePermission,
        AppUpdateProblem.conflict => text.appUpdateConflict,
        AppUpdateProblem.install => text.appUpdateInstallFailed,
      };

  Widget _action(AppLocalizations text) {
    if (updates.problem == AppUpdateProblem.permission) {
      return FilledButton(
        key: const Key('app_update_allow'),
        onPressed: () => unawaited(updates.askToInstall()),
        child: Text(text.appUpdateAllow),
      );
    }
    return switch (updates.phase) {
      AppUpdatePhase.available => FilledButton(
        key: const Key('app_update_download'),
        onPressed: () => unawaited(updates.download()),
        child: Text(text.settingsUpdateModel),
      ),
      AppUpdatePhase.downloading => OutlinedButton(
        key: const Key('app_update_stop'),
        onPressed: updates.cancelDownload,
        child: Text(text.appUpdateStop),
      ),
      AppUpdatePhase.ready ||
      AppUpdatePhase.preparing ||
      AppUpdatePhase.installing => FilledButton(
        key: const Key('app_update_install'),
        onPressed: updates.phase == AppUpdatePhase.preparing
            ? null
            : () => unawaited(updates.install()),
        child: Text(text.appUpdateInstall),
      ),
      AppUpdatePhase.idle ||
      AppUpdatePhase.checking ||
      AppUpdatePhase.current => _check(text),
    };
  }

  Widget _check(AppLocalizations text) => OutlinedButton(
    key: const Key('app_update_check'),
    onPressed: updates.phase == AppUpdatePhase.checking
        ? null
        : () => unawaited(updates.check()),
    child: Text(text.appUpdateCheck),
  );

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: updates,
    builder: (context, _) {
      if (!updates.updatable) return const SizedBox.shrink();
      final text = appStrings(context);
      final theme = Theme.of(context);
      final status = _status(text, updates);
      final problem = updates.problem;
      return Column(
        key: const Key('app_update'),
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(text.appUpdateTitle, style: theme.textTheme.titleLarge),
          Text(text.appUpdateVersion('${updates.installed}')),
          if (updates.build case final build?) Text(text.appBuildNumber(build)),
          if (status != null || problem != null)
            Semantics(
              liveRegion: updates.phase != AppUpdatePhase.downloading,
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  if (status != null) Text(status),
                  if (problem != null)
                    Text(
                      _problem(text, problem),
                      style: TextStyle(color: theme.colorScheme.error),
                    ),
                ],
              ),
            ),
          if (updates.phase == AppUpdatePhase.downloading)
            Padding(
              padding: const EdgeInsets.symmetric(vertical: 8),
              child: LinearProgressIndicator(
                value: updates.received / updates.update!.sizeBytes,
              ),
            ),
          const SizedBox(height: 8),
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              _action(text),
              // An offer can be overtaken by a newer release, or withdrawn.
              if (updates.phase == AppUpdatePhase.available ||
                  updates.phase == AppUpdatePhase.ready)
                _check(text),
            ],
          ),
          SwitchListTile(
            key: const Key('app_update_automatic'),
            contentPadding: EdgeInsets.zero,
            title: Text(text.appUpdateAutomatic),
            subtitle: Text(text.appUpdateAutomaticHelp),
            value: updates.automatic,
            onChanged: (value) => unawaited(updates.setAutomatic(value)),
          ),
          const SizedBox(height: 24),
        ],
      );
    },
  );
}
