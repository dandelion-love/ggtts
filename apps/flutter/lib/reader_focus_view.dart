import 'package:material_ui/material_ui.dart';

import 'app_strings.dart';

/// Full screen (#1300): the text, and one compact bar under it. The bar's close
/// button, or Back, leaves.
class ReaderFocusView extends StatelessWidget {
  const ReaderFocusView({
    super.key,
    required this.text,
    this.notices = const [],
    this.controls,
    required this.position,
    this.chapters,
    required this.onLeave,
  });
  final Widget text;

  /// The finished read's player, and what went wrong.
  final List<Widget> notices;

  /// Null where the chapter's own player takes their place (#1520).
  final Widget? controls;

  /// How far the read is, beside [controls].
  final Widget position;

  /// The open book's chapter bar.
  final Widget? chapters;
  final VoidCallback onLeave;

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    final exit = IconButton(
      key: const Key('leave_focus'),
      tooltip: appStrings(context).readerLeaveFocus,
      onPressed: onLeave,
      icon: const Icon(Icons.fullscreen_exit),
    );
    return PopScope(
      canPop: false,
      onPopInvokedWithResult: (didPop, _) {
        if (!didPop) onLeave();
      },
      child: Scaffold(
        key: const Key('focus_mode'),
        backgroundColor: colors.surface,
        body: SafeArea(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Expanded(
                child: Padding(
                  key: const Key('focus_text'),
                  padding: const EdgeInsets.fromLTRB(16, 12, 16, 8),
                  child: text,
                ),
              ),
              DecoratedBox(
                decoration: BoxDecoration(
                  color: colors.surfaceContainerHigh,
                  border: Border(top: BorderSide(color: colors.outlineVariant)),
                ),
                child: Padding(
                  padding: const EdgeInsets.fromLTRB(8, 4, 4, 4),
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      ...notices,
                      if (controls case final controls?)
                        Row(
                          children: [
                            controls,
                            const SizedBox(width: 8),
                            Expanded(child: position),
                            if (chapters == null) exit,
                          ],
                        ),
                      if (chapters case final chapters?)
                        Row(
                          children: [
                            Expanded(child: chapters),
                            exit,
                          ],
                        ),
                    ],
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// The bar's buttons: Speak and Render, or Pause and Stop of a read at work.
class FocusControls extends StatelessWidget {
  const FocusControls({
    super.key = const Key('focus_bar'),
    required this.idle,
    this.playLeads = false,
    this.onSpeak,
    this.onRender,
    this.pauses = false,
    this.paused = false,
    this.onPause,
    this.stops = false,
    this.onStop,
    this.onStopReplay,
  });

  /// Nothing is read, so a read can be started.
  final bool idle;

  /// The text has a recording, so its Play is the filled button (#1559).
  final bool playLeads;

  /// Whether the read at work can be paused, and stopped. A null callback turns
  /// that button off.
  final bool pauses, stops;
  final bool paused;
  final VoidCallback? onSpeak, onRender, onPause, onStop;

  /// Set while a saved read is played again.
  final VoidCallback? onStopReplay;

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    final colors = Theme.of(context).colorScheme;
    return Wrap(
      spacing: 4,
      crossAxisAlignment: WrapCrossAlignment.center,
      children: [
        if (idle) ...[
          FilledButton.icon(
            key: const Key('focus_speak'),
            style: playLeads
                ? FilledButton.styleFrom(
                    backgroundColor: colors.secondaryContainer,
                    foregroundColor: colors.onSecondaryContainer,
                  )
                : null,
            onPressed: onSpeak,
            icon: const Icon(Icons.volume_up_outlined),
            label: Text(strings.readerSpeak),
          ),
          IconButton(
            key: const Key('focus_render'),
            tooltip: strings.readerRender,
            onPressed: onRender,
            icon: const Icon(Icons.multitrack_audio),
          ),
        ],
        if (pauses)
          IconButton(
            key: const Key('focus_pause'),
            tooltip: paused ? strings.readerResume : strings.readerPause,
            onPressed: onPause,
            icon: Icon(paused ? Icons.play_arrow : Icons.pause),
          ),
        if (stops)
          IconButton(
            key: const Key('focus_stop'),
            tooltip: strings.readerStop,
            onPressed: onStop,
            icon: const Icon(Icons.stop),
          ),
        if (onStopReplay case final stop?)
          IconButton(
            key: const Key('focus_stop_replay'),
            tooltip: strings.readerStop,
            onPressed: stop,
            icon: const Icon(Icons.stop),
          ),
      ],
    );
  }
}

/// How far a read is, in one line.
class FocusPosition extends StatelessWidget {
  const FocusPosition(this.text, {super.key});
  final String text;

  @override
  Widget build(BuildContext context) => Text(
    text,
    key: const Key('focus_position'),
    maxLines: 1,
    overflow: TextOverflow.ellipsis,
    style: Theme.of(context).textTheme.bodySmall,
  );
}
