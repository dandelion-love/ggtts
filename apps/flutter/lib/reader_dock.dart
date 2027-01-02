import 'package:material_ui/material_ui.dart';

import 'app_strings.dart';

/// The play area at the bottom of the reader. It gives its content the whole
/// width [folded] to one row, and otherwise a readable one and at most 45% of
/// the screen.
class ReaderDock extends StatelessWidget {
  const ReaderDock({super.key, this.folded = false, required this.child});
  final bool folded;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    return SafeArea(
      child: DecoratedBox(
        decoration: BoxDecoration(
          color: colors.surfaceContainerHigh,
          border: Border(top: BorderSide(color: colors.outlineVariant)),
        ),
        child: folded
            ? child
            : Align(
                alignment: Alignment.topCenter,
                heightFactor: 1,
                child: ConstrainedBox(
                  constraints: BoxConstraints(
                    maxWidth: 960,
                    maxHeight: MediaQuery.sizeOf(context).height * .45,
                  ),
                  child: child,
                ),
              ),
      ),
    );
  }
}

/// Speak, Render and the reading language: equal halves and a button of the
/// same height beside them, or wrapped where the words need more room.
class ReaderPlayButtons extends StatelessWidget {
  const ReaderPlayButtons({
    super.key,
    this.onSpeak,
    this.onRender,
    this.playLeads = false,
    this.language,
  });
  final VoidCallback? onSpeak, onRender;

  /// The page's text has a recording, so its Play is the filled button (#1559).
  final bool playLeads;
  final Widget? language;

  /// Both words and the language fit one line of a 360 dp phone with this.
  static const _padding = EdgeInsetsDirectional.fromSTEB(12, 0, 16, 0);

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    final colors = Theme.of(context).colorScheme;
    const size = Size(64, 48);
    final speak = Tooltip(
      message: strings.readerSpeakHint,
      child: FilledButton.icon(
        style: !playLeads
            ? FilledButton.styleFrom(padding: _padding, minimumSize: size)
            : FilledButton.styleFrom(
                padding: _padding,
                minimumSize: size,
                backgroundColor: colors.secondaryContainer,
                foregroundColor: colors.onSecondaryContainer,
              ),
        onPressed: onSpeak,
        icon: const Icon(Icons.volume_up_outlined),
        label: Text(strings.readerSpeak),
      ),
    );
    final render = Tooltip(
      message: strings.readerRenderHint,
      child: OutlinedButton.icon(
        style: OutlinedButton.styleFrom(padding: _padding, minimumSize: size),
        onPressed: onRender,
        icon: const Icon(Icons.multitrack_audio),
        label: Text(strings.readerRender),
      ),
    );
    return LayoutBuilder(
      builder: (context, constraints) {
        // Two labels and the code fit one row from 300 dp, in larger text from
        // as much more.
        if (constraints.maxWidth / MediaQuery.textScalerOf(context).scale(1) <
            300) {
          return Wrap(
            spacing: 8,
            runSpacing: 8,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [speak, render, ?language],
          );
        }
        return Align(
          heightFactor: 1,
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 560),
            child: Row(
              children: [
                Expanded(child: speak),
                const SizedBox(width: 12),
                Expanded(child: render),
                if (language case final language?) ...[
                  const SizedBox(width: 12),
                  language,
                ],
              ],
            ),
          ),
        );
      },
    );
  }
}

/// A read at work: Stop, and Pause or Resume where it is heard.
class ReadControls extends StatelessWidget {
  const ReadControls({
    super.key,
    this.onStop,
    this.cancellable = true,
    this.heard = false,
    this.paused = false,
    this.onPause,
  });

  /// A null callback turns its button off.
  final VoidCallback? onStop, onPause;

  /// Whether the engine can stop at all.
  final bool cancellable;
  final bool heard, paused;

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    return Wrap(
      spacing: 8,
      runSpacing: 8,
      crossAxisAlignment: WrapCrossAlignment.center,
      children: [
        if (cancellable)
          FilledButton.tonalIcon(
            icon: const Icon(Icons.stop),
            onPressed: onStop,
            label: Text(strings.readerStop),
          ),
        if (heard)
          TextButton(
            onPressed: onPause,
            child: Text(paused ? strings.readerResume : strings.readerPause),
          ),
        if (!cancellable)
          Tooltip(
            message: strings.readerStopUnsupported,
            child: Text(strings.readerStopUnavailable),
          ),
      ],
    );
  }
}

/// What becomes of a finished read that is not in Saved reads yet.
class KeepReadButtons extends StatelessWidget {
  const KeepReadButtons({
    super.key,
    this.lost = false,
    this.onSave,
    this.onDiscard,
  });

  /// Its recording is gone, so there is nothing to save.
  final bool lost;
  final VoidCallback? onSave, onDiscard;

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    return Wrap(
      spacing: 8,
      runSpacing: 8,
      crossAxisAlignment: WrapCrossAlignment.center,
      children: [
        // Play leads, in the player below.
        if (!lost)
          FilledButton.tonal(
            onPressed: onSave,
            child: Text(strings.readerSaveRead),
          ),
        TextButton(
          onPressed: onDiscard,
          child: Text(strings.readerDiscardRead),
        ),
      ],
    );
  }
}

/// What the reader is doing or has done, in words that are also spoken.
class ReaderStatus extends StatelessWidget {
  const ReaderStatus(this.text, {super.key, this.busy = false});
  final String text;
  final bool busy;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Wrap(
      spacing: 8,
      runSpacing: 8,
      crossAxisAlignment: WrapCrossAlignment.center,
      children: [
        if (busy)
          Icon(Icons.graphic_eq, size: 20, color: theme.colorScheme.primary),
        Semantics(
          key: const Key('status'),
          container: true,
          liveRegion: true,
          child: Text(text, style: theme.textTheme.titleSmall),
        ),
      ],
    );
  }
}

/// The buttons that start a read, and under them a row with what goes on and
/// the arrow that folds the play area.
class ReaderActivity extends StatelessWidget {
  const ReaderActivity({
    super.key = const Key('activity_controls'),
    this.buttons,
    this.row = true,
    this.children = const [],
    this.fold,
  });
  final Widget? buttons, fold;

  /// Whether there is a second row.
  final bool row;
  final List<Widget> children;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      ?buttons,
      if (row)
        Row(
          children: [
            Expanded(
              child: Padding(
                padding: const EdgeInsets.only(top: 8),
                child: Wrap(
                  spacing: 8,
                  runSpacing: 8,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: children,
                ),
              ),
            ),
            ?fold,
          ],
        ),
    ],
  );
}

/// The arrow that folds the play area to one row.
class FoldPlayerButton extends StatelessWidget {
  const FoldPlayerButton({
    super.key = const Key('player_collapse'),
    required this.onPressed,
  });
  final VoidCallback onPressed;

  @override
  Widget build(BuildContext context) => IconButton(
    tooltip: appStrings(context).playerCollapse,
    onPressed: onPressed,
    icon: const Icon(Icons.expand_more),
  );
}

/// How far the work is, or that it goes on where that is not known.
class ReaderProgressBar extends StatelessWidget {
  const ReaderProgressBar({super.key, this.share, required this.label});
  final double? share;
  final String label;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.only(top: 10),
    child: LinearProgressIndicator(
      key: const Key('activity_progress'),
      value: share,
      semanticsLabel: label,
    ),
  );
}
