import 'package:material_ui/material_ui.dart';

import 'app_strings.dart';

/// What a download or a preparation has done so far.
typedef SetupProgress = ({
  String status,

  /// The share that is done, or null where that is not known.
  double? share,
  String? percent,
  String? size,
  String? speed,
});

/// The reader before its first model (#1560): what it needs, and one way to get
/// it. It holds no state, so the Widgetbook can show it too.
class ModelOnboardingCard extends StatelessWidget {
  const ModelOnboardingCard({
    super.key,
    this.model,
    this.size,
    this.notice,
    this.failed = false,
    this.details,
    this.progress,
    this.stopLabel,
    this.onStop,
    this.inFolder = true,
    this.textWaits = false,
    this.refusedText,
    this.onDismissRefusal,
    required this.actionLabel,
    this.onAction,
    this.onUseFolder,
    this.onChooseModel,
  });

  /// The voice's name and its largest download, once they are known.
  final String? model, size;

  /// Why there is still no model, in place of what the download is for.
  final String? notice;

  /// [notice] is about a failure, and [details] are its technical details.
  final bool failed;
  final String? details;

  /// While this is set, the card shows it and Stop in place of the actions.
  final SetupProgress? progress;
  final String? stopLabel;
  final VoidCallback? onStop;

  /// The files go into a folder that the person chooses, which may have them
  /// already. Without one, the card does not speak of folders.
  final bool inFolder;

  /// Another app shared text, which is offered once a voice is ready.
  final bool textWaits;

  /// Why something that another app shared was refused, and what hides it.
  final String? refusedText;
  final VoidCallback? onDismissRefusal;

  /// The one filled button. A null callback turns a button off.
  final String actionLabel;
  final VoidCallback? onAction, onUseFolder, onChooseModel;

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    final colors = Theme.of(context).colorScheme;
    final type = Theme.of(context).textTheme;
    final quiet = type.bodyMedium?.copyWith(color: colors.onSurfaceVariant);
    final working = progress;
    return Card.filled(
      margin: EdgeInsets.zero,
      color: colors.surfaceContainer,
      child: Padding(
        padding: const EdgeInsets.all(20),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Semantics(
              header: true,
              child: Text(strings.readerSetupTitle, style: type.headlineSmall),
            ),
            const SizedBox(height: 16),
            if (refusedText case final refused?) ...[
              Semantics(
                container: true,
                liveRegion: true,
                child: Text(
                  refused,
                  key: const Key('shared_text_refused'),
                  style: TextStyle(color: colors.error),
                ),
              ),
              Align(
                alignment: AlignmentDirectional.centerStart,
                child: TextButton(
                  onPressed: onDismissRefusal,
                  child: Text(strings.readerSharedDismiss),
                ),
              ),
            ],
            if (model case final name?) Text(name, style: type.titleMedium),
            if (size case final size?)
              Text(size, key: const Key('model_state'), style: quiet),
            const SizedBox(height: 12),
            if (working != null)
              ..._progress(working, type)
            else ...[
              if (notice case final notice?)
                Semantics(
                  key: const Key('setup_notice'),
                  container: true,
                  liveRegion: true,
                  child: Text(
                    notice,
                    style: failed ? TextStyle(color: colors.error) : null,
                  ),
                )
              else
                Text(
                  inFolder ? strings.readerDownloadWhy : strings.readerSetupWhy,
                  key: const Key('download_why'),
                ),
              if (details case final details?)
                ExpansionTile(
                  key: const Key('setup_details'),
                  tilePadding: EdgeInsets.zero,
                  shape: const Border(),
                  collapsedShape: const Border(),
                  title: Text(strings.readerTechnicalDetails),
                  children: [SelectableText(details)],
                ),
              if (textWaits) ...[
                const SizedBox(height: 12),
                Text(
                  strings.readerSetupTextWaits,
                  key: const Key('setup_text_waits'),
                ),
              ],
              const SizedBox(height: 20),
              FilledButton(
                key: const Key('setup_action'),
                onPressed: onAction,
                child: Text(actionLabel, textAlign: TextAlign.center),
              ),
              const SizedBox(height: 8),
              if (inFolder)
                TextButton(
                  onPressed: onUseFolder,
                  child: Text(
                    strings.readerUseFolder,
                    textAlign: TextAlign.center,
                  ),
                ),
              TextButton(
                onPressed: onChooseModel,
                child: Text(
                  strings.readerChooseModel,
                  textAlign: TextAlign.center,
                ),
              ),
            ],
          ],
        ),
      ),
    );
  }

  List<Widget> _progress(SetupProgress working, TextTheme type) => [
    Wrap(
      spacing: 8,
      runSpacing: 4,
      crossAxisAlignment: WrapCrossAlignment.center,
      children: [
        Semantics(
          key: const Key('status'),
          container: true,
          liveRegion: true,
          child: Text(working.status, style: type.titleSmall),
        ),
        if (working.percent case final percent?)
          Text(
            percent,
            key: const Key('download_percent'),
            style: type.titleSmall,
          ),
        if (working.size case final size?) Text(size, style: type.bodySmall),
        if (working.speed case final speed?) Text(speed, style: type.bodySmall),
      ],
    ),
    const SizedBox(height: 12),
    LinearProgressIndicator(
      key: const Key('activity_progress'),
      value: working.share,
      semanticsLabel: working.status,
    ),
    if (stopLabel case final label?) ...[
      const SizedBox(height: 12),
      TextButton(
        key: const Key('stop_preparation'),
        onPressed: onStop,
        child: Text(label),
      ),
    ],
  ];
}
