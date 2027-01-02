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
