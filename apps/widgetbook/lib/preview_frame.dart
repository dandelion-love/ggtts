import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/reader_app_bar.dart';

/// The one notice above every story: what is on the page is the app's own, and
/// what it does is not.
class PreviewFrame extends StatelessWidget {
  const PreviewFrame({super.key, this.hint, required this.child});

  /// What to try in this story.
  final String? hint;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final hk = Localizations.localeOf(context).languageCode == 'zh';
    final type = Theme.of(context).textTheme;
    return Material(
      child: SafeArea(
        child: Column(
          children: [
            Padding(
              padding: const EdgeInsets.all(8),
              child: Column(
                children: [
                  Text(
                    hk ? '模擬示範 · 沒有模型、錄音或聲音' : 'Simulation · No model, recording or sound',
                    key: const Key('preview_notice'),
                    textAlign: TextAlign.center,
                    style: type.labelMedium,
                  ),
                  if (hint case final hint?)
                    Text(
                      hint,
                      textAlign: TextAlign.center,
                      style: type.bodySmall,
                    ),
                ],
              ),
            ),
            Expanded(child: ScaffoldMessenger(child: child)),
          ],
        ),
      ),
    );
  }
}

/// The app's top bar. Its buttons lead to other stories, so they do nothing.
ReaderAppBar previewAppBar() =>
    ReaderAppBar(onSavedReads: () {}, onSettings: () {});

/// A page that the app opens over the reader, so it has its Back button. Back
/// leads to a top bar with nothing under it.
class PreviewPage extends StatelessWidget {
  const PreviewPage({super.key, required this.child});
  final Widget child;

  @override
  Widget build(BuildContext context) => Navigator(
    onGenerateInitialRoutes: (_, _) => [
      MaterialPageRoute<void>(builder: (_) => Scaffold(appBar: previewAppBar())),
      MaterialPageRoute<void>(builder: (_) => child),
    ],
  );
}
