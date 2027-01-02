import 'package:material_ui/material_ui.dart';

import 'app_strings.dart';
import 'app_title.dart';

/// The reader's top bar: its name, Saved reads and Settings. The Widgetbook
/// shows the same one.
class ReaderAppBar extends StatelessWidget implements PreferredSizeWidget {
  const ReaderAppBar({
    super.key,
    this.onSavedReads,
    this.onSettings,
    this.settingsIcon = const Icon(Icons.settings),
  });
  final VoidCallback? onSavedReads, onSettings;
  final Widget settingsIcon;

  @override
  Size get preferredSize => const Size.fromHeight(kToolbarHeight);

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    return AppBar(
      backgroundColor: Theme.of(context).colorScheme.surfaceContainer,
      title: const AppTitle(),
      actions: [
        IconButton(
          tooltip: strings.readerSavedReads,
          onPressed: onSavedReads,
          icon: const Icon(Icons.library_music),
        ),
        IconButton(
          tooltip: strings.readerSettings,
          onPressed: onSettings,
          icon: settingsIcon,
        ),
      ],
    );
  }
}
